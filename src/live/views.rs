//! Live views: plots that take audio as it arrives.
//!
//! Each view has a time window or an FFT size, takes audio through `push`, and does its
//! analysis on the render thread of the [`LivePlot`](super::LivePlot) that shows it. Views
//! show the mean of the channels of multi-channel audio.
//!
//! Set a view's options before cloning it: the options methods make a new view.

use std::collections::VecDeque;
use std::num::{NonZeroU32, NonZeroUsize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use audio_samples::operations::OnsetDetectionConfig;
use audio_samples::operations::traits::{
    AudioOnsetDetection, AudioPitchAnalysis, AudioStatistics, AudioVoiceActivityDetection,
};
use audio_samples::operations::types::VadConfig;
use audio_samples::{
    AudioData, AudioSampleResult, AudioSamples, ConvertTo, ParameterError, StandardSample,
};
use non_empty_slice::NonEmptySlice;
use serde_json::{Value, json};
use spectrograms::{FftPlanner, WindowType};

use super::LiveView;
use super::controls::lock;
use super::out::Outbox;
use super::sealed::Feed;
use super::stream::{AppendRing, Latest, StreamKind, StreamSpec, Target};
use crate::PALETTE;
use crate::figure::Figure;
use crate::overlays::{Markers, Regions, marker_shapes, region_shapes};

/// Seconds of audio a view holds at least before its render thread takes it. Audio past
/// this, or past the view's window plus a second, is dropped oldest first.
const INPUT_SECONDS: f64 = 4.0;

static NEXT_VIEW: AtomicU64 = AtomicU64::new(1);

/// A tag unique to this process, for the traces of one view.
fn new_tag(kind: &str) -> String {
    format!("live{}.{kind}", NEXT_VIEW.fetch_add(1, Ordering::Relaxed))
}

/// Mono samples waiting for the render thread, numbered from the first sample pushed.
#[derive(Debug)]
struct Input {
    samples: VecDeque<f32>,
    limit: usize,
    /// Number of the sample at the front.
    first: u64,
}

impl Input {
    /// A buffer of `INPUT_SECONDS`, or of `window` plus a second if that is longer, so a
    /// whole recording that fits the window can be pushed at once.
    fn new(rate: NonZeroU32, window: Option<Duration>) -> Self {
        let rate = f64::from(rate.get());
        let seconds = window.map_or(INPUT_SECONDS, |w| {
            (w.as_secs_f64() + 1.0).max(INPUT_SECONDS)
        });
        let limit = ((rate * seconds) as usize).max(1);
        Self {
            samples: VecDeque::with_capacity(limit.min((rate * INPUT_SECONDS) as usize)),
            limit,
            first: 0,
        }
    }

    fn push(&mut self, sample: f32) {
        if self.samples.len() == self.limit {
            self.samples.pop_front();
            self.first += 1;
        }
        self.samples.push_back(sample);
    }

    /// Moves every waiting sample into `out` and returns the number of the first.
    fn take(&mut self, out: &mut Vec<f32>) -> u64 {
        let first = self.first;
        out.clear();
        out.extend(self.samples.drain(..));
        self.first += out.len() as u64;
        first
    }
}

/// Copies `audio`, mixed to mono, into `input`.
fn feed<T>(
    input: &Mutex<Input>,
    rate: NonZeroU32,
    audio: &AudioSamples<'_, T>,
) -> AudioSampleResult<()>
where
    T: StandardSample + ConvertTo<f32>,
{
    if audio.sample_rate() != rate {
        return Err(ParameterError::invalid_value(
            "audio",
            format!(
                "the view is for {} Hz audio and this audio is {} Hz; resample it first",
                rate,
                audio.sample_rate()
            ),
        )
        .into());
    }
    let mut input = lock(input);
    match audio.data() {
        AudioData::Mono(m) => {
            for &s in m.iter() {
                input.push(s.convert_to());
            }
        }
        AudioData::Multi(m) => {
            let view = m.as_view();
            let channels = view.nrows().max(1) as f32;
            for frame in view.columns() {
                let sum: f32 = frame.iter().map(|&s| ConvertTo::<f32>::convert_to(s)).sum();
                input.push(sum / channels);
            }
        }
    }
    Ok(())
}

/// Copies mono `samples` into `input`, as values from -1 to 1.
fn feed_slice(input: &Mutex<Input>, samples: &[f32]) {
    let mut input = lock(input);
    for &s in samples {
        input.push(s);
    }
}

/// A zero window would show nothing; one millisecond is the smallest one used.
fn check_duration(d: Duration) -> Duration {
    d.max(Duration::from_millis(1))
}

/// `10 log10(power)`, with silence at -200 dB instead of minus infinity.
fn power_db(power: f64) -> f64 {
    10.0 * power.max(1e-20).log10()
}

/// `20 log10(amplitude)`, with silence at -200 dB.
fn amplitude_db(amplitude: f64) -> f64 {
    20.0 * amplitude.abs().max(1e-10).log10()
}

/// The time axis shared by the scrolling views.
fn time_axis(figure: &mut Figure, window: f64) {
    figure.set_axis(
        "x",
        json!({"title": {"text": "Time (s)"}, "range": [0.0, window], "showgrid": true}),
    );
    figure.mark_time_axis("x");
}

fn base_layout(figure: &mut Figure, title: Option<&str>) {
    figure.set_layout(json!({
        "margin": {"l": 70, "r": 30, "t": 50, "b": 50},
        "uirevision": "live",
        "showlegend": false,
    }));
    if let Some(title) = title {
        figure.set_layout(json!({"title": {"text": title}}));
    }
}

/// Splits a waveform into bins of `len` samples and keeps each bin's lowest and highest
/// sample, so drawing costs depend on the number of bins, not samples.
#[derive(Debug, Clone)]
pub(crate) struct MinMaxBins {
    len: usize,
    count: usize,
    low: (u64, f32),
    high: (u64, f32),
}

impl MinMaxBins {
    pub(crate) fn new(len: usize) -> Self {
        Self {
            len: len.max(1),
            count: 0,
            low: (0, 0.0),
            high: (0, 0.0),
        }
    }

    /// Adds sample number `index`. Returns the bin's low and high points in time order
    /// once the bin is full.
    pub(crate) fn push(&mut self, index: u64, value: f32) -> Option<[(u64, f32); 2]> {
        if self.count == 0 || value < self.low.1 {
            self.low = (index, value);
        }
        if self.count == 0 || value > self.high.1 {
            self.high = (index, value);
        }
        self.count += 1;
        if self.count < self.len {
            return None;
        }
        self.count = 0;
        Some(if self.low.0 <= self.high.0 {
            [self.low, self.high]
        } else {
            [self.high, self.low]
        })
    }
}

// ---------------------------------------------------------------- waveform

#[derive(Debug, Clone)]
struct WaveSettings {
    rate: NonZeroU32,
    window: Duration,
    points: usize,
    color: String,
    title: Option<String>,
}

#[derive(Debug)]
struct WaveWork {
    buf: Vec<f32>,
    bins: MinMaxBins,
    ring: AppendRing,
    frame: Vec<f64>,
}

#[derive(Debug)]
struct WaveInner {
    settings: WaveSettings,
    tag: String,
    input: Mutex<Input>,
    work: Mutex<WaveWork>,
}

/// A waveform that scrolls: the last `window` of audio, newest at the right.
///
/// The audio is drawn as the lowest and highest sample of each of about 1500 bins
/// ([`points`](Self::points)), so the cost of drawing does not grow with the sample rate
/// or the window.
///
/// ```rust
/// use audio_samples::{sample_rate, sine_wave};
/// use audio_samples_plotting::live::ScrollingWaveform;
/// use std::time::Duration;
///
/// let waveform = ScrollingWaveform::new(sample_rate!(16000), Duration::from_secs(5))
///     .color("#2a6f97");
/// let chunk = sine_wave::<f32>(220.0, Duration::from_millis(10), sample_rate!(16000), 0.5)?;
/// waveform.push(&chunk)?;
/// # Ok::<(), audio_samples::AudioSampleError>(())
/// ```
#[derive(Debug, Clone)]
pub struct ScrollingWaveform {
    inner: Arc<WaveInner>,
}

impl ScrollingWaveform {
    /// A waveform of audio at `rate` that shows the last `window`.
    #[must_use]
    pub fn new(rate: NonZeroU32, window: Duration) -> Self {
        Self::with(WaveSettings {
            rate,
            window: check_duration(window),
            points: 1500,
            color: PALETTE[0].to_owned(),
            title: None,
        })
    }

    fn with(settings: WaveSettings) -> Self {
        let window_samples = settings.window.as_secs_f64() * f64::from(settings.rate.get());
        let bin = (window_samples / settings.points as f64).round().max(1.0) as usize;
        let capacity = (window_samples / bin as f64).ceil() as usize + 2;
        Self {
            inner: Arc::new(WaveInner {
                tag: new_tag("wave"),
                input: Mutex::new(Input::new(settings.rate, Some(settings.window))),
                work: Mutex::new(WaveWork {
                    buf: Vec::new(),
                    bins: MinMaxBins::new(bin),
                    ring: AppendRing::new(4, capacity),
                    frame: Vec::new(),
                }),
                settings,
            }),
        }
    }

    /// Sets the number of bins across the window, from 10 to 20 000. Default 1500, about
    /// one per pixel column of a wide window.
    #[must_use]
    pub fn points(&self, points: usize) -> Self {
        let mut settings = self.inner.settings.clone();
        settings.points = points.clamp(10, 20_000);
        Self::with(settings)
    }

    /// Sets the line colour, any CSS colour.
    #[must_use]
    pub fn color(&self, color: impl Into<String>) -> Self {
        let mut settings = self.inner.settings.clone();
        settings.color = color.into();
        Self::with(settings)
    }

    /// Sets the title.
    #[must_use]
    pub fn title(&self, title: impl Into<String>) -> Self {
        let mut settings = self.inner.settings.clone();
        settings.title = Some(title.into());
        Self::with(settings)
    }

    /// The sample rate the view expects.
    #[must_use]
    pub fn sample_rate(&self) -> NonZeroU32 {
        self.inner.settings.rate
    }

    /// Adds `audio`, mixed to mono. Returns at once.
    ///
    /// # Errors
    ///
    /// A parameter error if `audio` has another sample rate than the view.
    pub fn push<T>(&self, audio: &AudioSamples<'_, T>) -> AudioSampleResult<()>
    where
        T: StandardSample + ConvertTo<f32>,
    {
        feed(&self.inner.input, self.inner.settings.rate, audio)
    }

    /// Adds mono samples from -1 to 1 at the view's sample rate. Returns at once.
    pub fn push_samples(&self, samples: &[f32]) {
        feed_slice(&self.inner.input, samples);
    }
}

impl Feed for ScrollingWaveform {
    fn part(&self) -> Value {
        let s = &self.inner.settings;
        let mut figure = Figure::new();
        figure.add_trace(json!({
            "type": "scatter",
            "mode": "lines",
            "x": [],
            "y": [],
            "name": "Waveform",
            "line": {"color": s.color, "width": 1},
            "hovertemplate": "%{x:.3f} s<br>%{y:.3f}<extra></extra>",
            "meta": {"role": "plot", "live": self.inner.tag},
        }));
        base_layout(&mut figure, s.title.as_deref());
        time_axis(&mut figure, s.window.as_secs_f64());
        figure.set_axis(
            "y",
            json!({"title": {"text": "Amplitude"}, "range": [-1.05, 1.05], "zeroline": true}),
        );
        figure.0
    }

    fn streams(&self) -> Vec<StreamSpec> {
        let work = lock(&self.inner.work);
        vec![StreamSpec {
            name: self.inner.tag.clone(),
            target: Target::Tag(self.inner.tag.clone()),
            kind: StreamKind::Wave,
            width: work.ring.width(),
            capacity: work.ring.capacity(),
            follow: Some(self.inner.settings.window.as_secs_f64()),
        }]
    }

    fn update(&self, out: &mut Outbox<'_>) {
        self.analyse();
        let mut work = lock(&self.inner.work);
        let WaveWork { ring, frame, .. } = &mut *work;
        if ring.frame(frame) {
            out.array(&self.inner.tag, frame);
        }
    }

    fn resync(&self, name: &str) -> bool {
        let hit = name == self.inner.tag;
        if hit {
            lock(&self.inner.work).ring.request_full();
        }
        hit
    }

    fn ack(&self, name: &str, seq: u64) -> bool {
        let hit = name == self.inner.tag;
        if hit {
            lock(&self.inner.work).ring.ack(seq);
        }
        hit
    }

    fn reset(&self) {
        lock(&self.inner.work).ring.request_full();
    }
}

impl ScrollingWaveform {
    /// Turns the waiting samples into bins.
    fn analyse(&self) {
        let mut work = lock(&self.inner.work);
        let WaveWork {
            buf, bins, ring, ..
        } = &mut *work;
        let first = lock(&self.inner.input).take(buf);
        let rate = f64::from(self.inner.settings.rate.get());
        for (i, &v) in buf.iter().enumerate() {
            if let Some([a, b]) = bins.push(first + i as u64, v) {
                ring.push(&[
                    a.0 as f64 / rate,
                    f64::from(a.1),
                    b.0 as f64 / rate,
                    f64::from(b.1),
                ]);
            }
        }
    }
}

impl LiveView for ScrollingWaveform {}

#[cfg(test)]
impl ScrollingWaveform {
    pub(crate) fn waiting_samples(&self) -> usize {
        lock(&self.inner.input).samples.len()
    }
}

// ------------------------------------------------------------- spectrogram

#[derive(Debug, Clone)]
struct SpecSettings {
    rate: NonZeroU32,
    window: Duration,
    n_fft: usize,
    hop: usize,
    max_frequency: Option<f64>,
    max_rows: usize,
    db_range: (f64, f64),
    colorscale: String,
    title: Option<String>,
}

impl SpecSettings {
    /// FFT bins shown, up to the highest frequency.
    fn bins(&self) -> usize {
        let bins = self.n_fft / 2 + 1;
        match self.max_frequency {
            Some(f) => {
                let step = f64::from(self.rate.get()) / self.n_fft as f64;
                ((f / step).floor() as usize + 1).clamp(2, bins)
            }
            None => bins,
        }
    }

    /// The rows of the heatmap as ranges of FFT bins: one bin each, or bands of
    /// neighbouring bins when there are more bins than `max_rows`.
    fn bands(&self) -> Vec<(usize, usize)> {
        let bins = self.bins();
        let rows = bins.min(self.max_rows.max(2));
        (0..rows)
            .map(|r| {
                (
                    r * bins / rows,
                    ((r + 1) * bins / rows).max(r * bins / rows + 1),
                )
            })
            .collect()
    }
}

struct SpecWork {
    buf: Vec<f32>,
    pending: Vec<f32>,
    /// Number of the sample at `pending[0]`.
    pending_first: u64,
    planner: FftPlanner,
    frame: Vec<f64>,
    item: Vec<f64>,
    ring: AppendRing,
    out: Vec<f64>,
}

impl std::fmt::Debug for SpecWork {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpecWork").finish_non_exhaustive()
    }
}

#[derive(Debug)]
struct SpecInner {
    settings: SpecSettings,
    bands: Vec<(usize, usize)>,
    tag: String,
    input: Mutex<Input>,
    work: Mutex<SpecWork>,
}

/// A spectrogram that scrolls: the last `window` of audio, newest at the right, in dB.
///
/// Each FFT frame becomes one column. Only new columns go to the page, which appends them
/// to the heatmap, so the data sent per frame does not grow with the window. The page's
/// drawing cost grows with the number of cells, columns times rows: at most 256 rows
/// ([`max_rows`](Self::max_rows)), where neighbouring FFT bins are averaged into bands.
///
/// The level is in dB relative to a full-scale sine, so a sine of amplitude 1 peaks near
/// 0 dB. Default FFT size 1024 with a hop of 512 samples and a Hann window; colours from
/// -90 to 0 dB.
#[derive(Debug, Clone)]
pub struct ScrollingSpectrogram {
    inner: Arc<SpecInner>,
}

impl ScrollingSpectrogram {
    /// A spectrogram of audio at `rate` that shows the last `window`.
    #[must_use]
    pub fn new(rate: NonZeroU32, window: Duration) -> Self {
        Self::with(SpecSettings {
            rate,
            window: check_duration(window),
            n_fft: 1024,
            hop: 512,
            max_frequency: None,
            max_rows: 256,
            db_range: (-90.0, 0.0),
            colorscale: "Viridis".to_owned(),
            title: None,
        })
    }

    fn with(settings: SpecSettings) -> Self {
        let bands = settings.bands();
        let rows = bands.len();
        let hop_seconds = settings.hop as f64 / f64::from(settings.rate.get());
        let columns = (settings.window.as_secs_f64() / hop_seconds).ceil() as usize + 2;
        Self {
            inner: Arc::new(SpecInner {
                tag: new_tag("spectrogram"),
                input: Mutex::new(Input::new(settings.rate, Some(settings.window))),
                work: Mutex::new(SpecWork {
                    buf: Vec::new(),
                    pending: Vec::with_capacity(settings.n_fft * 4),
                    pending_first: 0,
                    planner: FftPlanner::new(),
                    frame: vec![0.0; settings.n_fft],
                    item: Vec::with_capacity(rows + 1),
                    ring: AppendRing::new(rows + 1, columns),
                    out: Vec::new(),
                }),
                bands,
                settings,
            }),
        }
    }

    fn change(&self, f: impl FnOnce(&mut SpecSettings)) -> Self {
        let mut settings = self.inner.settings.clone();
        f(&mut settings);
        Self::with(settings)
    }

    /// Sets the FFT size, from 64 to 16384 samples, and the hop between frames, from 1
    /// sample to the FFT size. Values outside are clamped.
    #[must_use]
    pub fn fft(&self, n_fft: usize, hop: usize) -> Self {
        self.change(|s| {
            s.n_fft = n_fft.clamp(64, 16_384);
            s.hop = hop.clamp(1, s.n_fft);
        })
    }

    /// Sets the most heatmap rows, from 2 to 4096. Default 256. With more FFT bins than
    /// rows, neighbouring bins are averaged into bands.
    #[must_use]
    pub fn max_rows(&self, rows: usize) -> Self {
        self.change(|s| s.max_rows = rows.clamp(2, 4096))
    }

    /// Shows frequencies up to `hz` only.
    #[must_use]
    pub fn max_frequency(&self, hz: f64) -> Self {
        self.change(|s| s.max_frequency = (hz.is_finite() && hz > 0.0).then_some(hz))
    }

    /// Sets the levels at the two ends of the colour scale, in dB. Default -90 to 0.
    #[must_use]
    pub fn db_range(&self, low: f64, high: f64) -> Self {
        self.change(|s| {
            if low.is_finite() && high.is_finite() && low < high {
                s.db_range = (low, high);
            }
        })
    }

    /// Sets the Plotly colour scale by name, such as `"Viridis"`, `"Magma"` or `"Greys"`.
    #[must_use]
    pub fn colorscale(&self, name: impl Into<String>) -> Self {
        self.change(|s| s.colorscale = name.into())
    }

    /// Sets the title.
    #[must_use]
    pub fn title(&self, title: impl Into<String>) -> Self {
        self.change(|s| s.title = Some(title.into()))
    }

    /// The sample rate the view expects.
    #[must_use]
    pub fn sample_rate(&self) -> NonZeroU32 {
        self.inner.settings.rate
    }

    /// Adds `audio`, mixed to mono. Returns at once.
    ///
    /// # Errors
    ///
    /// A parameter error if `audio` has another sample rate than the view.
    pub fn push<T>(&self, audio: &AudioSamples<'_, T>) -> AudioSampleResult<()>
    where
        T: StandardSample + ConvertTo<f32>,
    {
        feed(&self.inner.input, self.inner.settings.rate, audio)
    }

    /// Adds mono samples from -1 to 1 at the view's sample rate. Returns at once.
    pub fn push_samples(&self, samples: &[f32]) {
        feed_slice(&self.inner.input, samples);
    }
}

/// The power spectrum of `frame` with a Hann window, scaled so a sine of amplitude 1 has
/// power 1 at its bin, or `None` if the FFT fails.
fn scaled_power(planner: &mut FftPlanner, frame: &[f64]) -> Option<Vec<f64>> {
    let samples = NonEmptySlice::new(frame)?;
    let n_fft = NonZeroUsize::new(frame.len())?;
    let power = planner
        .power_spectrum(samples, n_fft, Some(WindowType::Hanning))
        .ok()?;
    // A Hann window sums to n/2, so a sine of amplitude 1 has |X| = n/4 at its bin.
    let reference = (frame.len() as f64 / 4.0).powi(2);
    Some(power.iter().map(|p| p / reference).collect())
}

/// The power spectrum of `frame` in dB relative to a full-scale sine, `rows` values.
fn spectrum_db(planner: &mut FftPlanner, frame: &[f64], rows: usize, out: &mut Vec<f64>) -> bool {
    let Some(power) = scaled_power(planner, frame) else {
        return false;
    };
    out.clear();
    out.extend(power.iter().take(rows).map(|&p| power_db(p)));
    true
}

/// The mean power of each band of bins of `frame`, in dB relative to a full-scale sine.
fn bands_db(
    planner: &mut FftPlanner,
    frame: &[f64],
    bands: &[(usize, usize)],
    out: &mut Vec<f64>,
) -> bool {
    let Some(power) = scaled_power(planner, frame) else {
        return false;
    };
    out.clear();
    for &(start, end) in bands {
        let band = power.get(start..end.min(power.len())).unwrap_or(&[]);
        let mean = band.iter().sum::<f64>() / band.len().max(1) as f64;
        out.push(power_db(mean));
    }
    true
}

impl Feed for ScrollingSpectrogram {
    fn part(&self) -> Value {
        let s = &self.inner.settings;
        let step = f64::from(s.rate.get()) / s.n_fft as f64;
        // Each row at the centre frequency of its band.
        let freqs: Vec<f64> = self
            .inner
            .bands
            .iter()
            .map(|&(start, end)| (start + end - 1) as f64 / 2.0 * step)
            .collect();
        let mut figure = Figure::new();
        figure.add_trace(json!({
            "type": "heatmap",
            "transpose": true,
            "x": [],
            "y": freqs,
            "z": [],
            "coloraxis": "coloraxis",
            "hovertemplate": "%{x:.2f} s<br>%{y:.0f} Hz<br>%{z:.1f} dB<extra></extra>",
            "meta": {"role": "plot", "live": self.inner.tag},
        }));
        base_layout(&mut figure, s.title.as_deref());
        time_axis(&mut figure, s.window.as_secs_f64());
        figure.set_axis("y", json!({"title": {"text": "Frequency (Hz)"}}));
        figure.set_layout(json!({"coloraxis": {
            "colorscale": s.colorscale,
            "cmin": s.db_range.0,
            "cmax": s.db_range.1,
            "colorbar": {"title": {"text": "dB"}},
        }}));
        figure.0
    }

    fn streams(&self) -> Vec<StreamSpec> {
        let work = lock(&self.inner.work);
        vec![StreamSpec {
            name: self.inner.tag.clone(),
            target: Target::Tag(self.inner.tag.clone()),
            kind: StreamKind::Columns,
            width: work.ring.width(),
            capacity: work.ring.capacity(),
            follow: Some(self.inner.settings.window.as_secs_f64()),
        }]
    }

    fn update(&self, out: &mut Outbox<'_>) {
        self.analyse();
        let mut work = lock(&self.inner.work);
        let SpecWork {
            ring, out: frame, ..
        } = &mut *work;
        if ring.frame(frame) {
            out.array(&self.inner.tag, frame);
        }
    }

    fn resync(&self, name: &str) -> bool {
        let hit = name == self.inner.tag;
        if hit {
            lock(&self.inner.work).ring.request_full();
        }
        hit
    }

    fn ack(&self, name: &str, seq: u64) -> bool {
        let hit = name == self.inner.tag;
        if hit {
            lock(&self.inner.work).ring.ack(seq);
        }
        hit
    }

    fn reset(&self) {
        lock(&self.inner.work).ring.request_full();
    }
}

impl ScrollingSpectrogram {
    /// Turns the waiting samples into spectrogram columns, one per hop.
    fn analyse(&self) {
        let s = &self.inner.settings;
        let rate = f64::from(s.rate.get());
        let bands = &self.inner.bands;
        let mut work = lock(&self.inner.work);
        let SpecWork {
            buf,
            pending,
            pending_first,
            planner,
            frame,
            item,
            ring,
            ..
        } = &mut *work;
        let first = lock(&self.inner.input).take(buf);
        // Samples were dropped while the render thread was away: start a new run of frames.
        if first != *pending_first + pending.len() as u64 {
            pending.clear();
            *pending_first = first;
        }
        pending.extend_from_slice(buf);
        let mut start = 0;
        while pending.len() - start >= s.n_fft {
            for (dst, &src) in frame.iter_mut().zip(&pending[start..start + s.n_fft]) {
                *dst = f64::from(src);
            }
            let centre = (*pending_first + (start + s.n_fft / 2) as u64) as f64 / rate;
            let mut column = std::mem::take(item);
            if bands_db(planner, frame, bands, &mut column) {
                column.insert(0, centre);
                ring.push(&column);
            }
            *item = column;
            start += s.hop;
        }
        pending.drain(..start);
        *pending_first += start as u64;
    }
}

impl LiveView for ScrollingSpectrogram {}

#[cfg(all(test, feature = "live-streaming"))]
impl ScrollingSpectrogram {
    pub(crate) fn waiting_samples(&self) -> usize {
        lock(&self.inner.input).samples.len()
    }
}

// ---------------------------------------------------------------- spectrum

#[derive(Debug, Clone)]
struct SpectrumSettings {
    rate: NonZeroU32,
    n_fft: usize,
    smoothing: f64,
    db_range: (f64, f64),
    log_frequency: bool,
    color: String,
    title: Option<String>,
}

struct SpectrumWork {
    buf: Vec<f32>,
    history: VecDeque<f32>,
    planner: FftPlanner,
    frame: Vec<f64>,
    db: Vec<f64>,
    smoothed: Vec<f64>,
    latest: Latest,
}

impl std::fmt::Debug for SpectrumWork {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpectrumWork").finish_non_exhaustive()
    }
}

#[derive(Debug)]
struct SpectrumInner {
    settings: SpectrumSettings,
    tag: String,
    input: Mutex<Input>,
    work: Mutex<SpectrumWork>,
}

/// The magnitude spectrum of the newest audio, redrawn every frame.
///
/// Default FFT size 2048 with a Hann window, a logarithmic frequency axis, levels from
/// -100 to 0 dB relative to a full-scale sine, and smoothing of 0.5 between frames.
#[derive(Debug, Clone)]
pub struct LiveSpectrum {
    inner: Arc<SpectrumInner>,
}

impl LiveSpectrum {
    /// A spectrum of audio at `rate`.
    #[must_use]
    pub fn new(rate: NonZeroU32) -> Self {
        Self::with(SpectrumSettings {
            rate,
            n_fft: 2048,
            smoothing: 0.5,
            db_range: (-100.0, 0.0),
            log_frequency: true,
            color: PALETTE[1].to_owned(),
            title: None,
        })
    }

    fn with(settings: SpectrumSettings) -> Self {
        let bins = settings.n_fft / 2 + 1;
        Self {
            inner: Arc::new(SpectrumInner {
                tag: new_tag("spectrum"),
                input: Mutex::new(Input::new(settings.rate, None)),
                work: Mutex::new(SpectrumWork {
                    buf: Vec::new(),
                    history: VecDeque::with_capacity(settings.n_fft),
                    planner: FftPlanner::new(),
                    frame: vec![0.0; settings.n_fft],
                    db: Vec::with_capacity(bins),
                    smoothed: Vec::new(),
                    latest: Latest::default(),
                }),
                settings,
            }),
        }
    }

    fn change(&self, f: impl FnOnce(&mut SpectrumSettings)) -> Self {
        let mut settings = self.inner.settings.clone();
        f(&mut settings);
        Self::with(settings)
    }

    /// Sets the FFT size, from 64 to 32768 samples.
    #[must_use]
    pub fn fft(&self, n_fft: usize) -> Self {
        self.change(|s| s.n_fft = n_fft.clamp(64, 32_768))
    }

    /// Sets how much of the previous frame's level is kept, from 0 (none) to 0.99.
    #[must_use]
    pub fn smoothing(&self, amount: f64) -> Self {
        self.change(|s| {
            s.smoothing = if amount.is_finite() {
                amount.clamp(0.0, 0.99)
            } else {
                0.0
            }
        })
    }

    /// Sets the level axis range in dB.
    #[must_use]
    pub fn db_range(&self, low: f64, high: f64) -> Self {
        self.change(|s| {
            if low.is_finite() && high.is_finite() && low < high {
                s.db_range = (low, high);
            }
        })
    }

    /// Uses a linear frequency axis instead of a logarithmic one.
    #[must_use]
    pub fn linear_frequency(&self) -> Self {
        self.change(|s| s.log_frequency = false)
    }

    /// Sets the line colour, any CSS colour.
    #[must_use]
    pub fn color(&self, color: impl Into<String>) -> Self {
        self.change(|s| s.color = color.into())
    }

    /// Sets the title.
    #[must_use]
    pub fn title(&self, title: impl Into<String>) -> Self {
        self.change(|s| s.title = Some(title.into()))
    }

    /// The sample rate the view expects.
    #[must_use]
    pub fn sample_rate(&self) -> NonZeroU32 {
        self.inner.settings.rate
    }

    /// Adds `audio`, mixed to mono. Returns at once.
    ///
    /// # Errors
    ///
    /// A parameter error if `audio` has another sample rate than the view.
    pub fn push<T>(&self, audio: &AudioSamples<'_, T>) -> AudioSampleResult<()>
    where
        T: StandardSample + ConvertTo<f32>,
    {
        feed(&self.inner.input, self.inner.settings.rate, audio)
    }

    /// Adds mono samples from -1 to 1 at the view's sample rate. Returns at once.
    pub fn push_samples(&self, samples: &[f32]) {
        feed_slice(&self.inner.input, samples);
    }

    /// The first FFT bin drawn: the DC bin has no place on a log axis.
    fn first_bin(&self) -> usize {
        usize::from(self.inner.settings.log_frequency)
    }
}

impl Feed for LiveSpectrum {
    fn part(&self) -> Value {
        let s = &self.inner.settings;
        let step = f64::from(s.rate.get()) / s.n_fft as f64;
        let freqs: Vec<f64> = (self.first_bin()..=s.n_fft / 2)
            .map(|k| k as f64 * step)
            .collect();
        let floor = vec![s.db_range.0; freqs.len()];
        let mut figure = Figure::new();
        figure.add_trace(json!({
            "type": "scatter",
            "mode": "lines",
            "x": freqs,
            "y": floor,
            "name": "Spectrum",
            "line": {"color": s.color, "width": 1.25},
            "hovertemplate": "%{x:.0f} Hz<br>%{y:.1f} dB<extra></extra>",
            "meta": {"role": "plot", "live": self.inner.tag},
        }));
        base_layout(&mut figure, s.title.as_deref());
        let mut x = json!({"title": {"text": "Frequency (Hz)"}});
        if s.log_frequency {
            x["type"] = json!("log");
            x["range"] = json!([
                step.max(10.0).log10(),
                (f64::from(s.rate.get()) / 2.0).log10()
            ]);
        }
        figure.set_axis("x", x);
        figure.set_axis(
            "y",
            json!({"title": {"text": "Level (dB)"}, "range": [s.db_range.0, s.db_range.1]}),
        );
        figure.0
    }

    fn streams(&self) -> Vec<StreamSpec> {
        vec![StreamSpec {
            name: self.inner.tag.clone(),
            target: Target::Tag(self.inner.tag.clone()),
            kind: StreamKind::ReplaceY,
            width: 1,
            capacity: 1,
            follow: None,
        }]
    }

    fn update(&self, out: &mut Outbox<'_>) {
        let s = &self.inner.settings;
        let first_bin = self.first_bin();
        let mut work = lock(&self.inner.work);
        let SpectrumWork {
            buf,
            history,
            planner,
            frame,
            db,
            smoothed,
            latest,
        } = &mut *work;
        lock(&self.inner.input).take(buf);
        if !buf.is_empty() {
            for &v in buf.iter() {
                if history.len() == s.n_fft {
                    history.pop_front();
                }
                history.push_back(v);
            }
            // The newest samples at the end; zeros before them until the history fills.
            let offset = s.n_fft - history.len();
            frame.iter_mut().for_each(|v| *v = 0.0);
            for (dst, &src) in frame[offset..].iter_mut().zip(history.iter()) {
                *dst = f64::from(src);
            }
            if spectrum_db(planner, frame, s.n_fft / 2 + 1, db) {
                if smoothed.len() != db.len() {
                    smoothed.clone_from(db);
                } else {
                    let a = s.smoothing;
                    for (old, &new) in smoothed.iter_mut().zip(db.iter()) {
                        *old = a * *old + (1.0 - a) * new;
                    }
                }
                latest.set(smoothed.iter().skip(first_bin).copied());
            }
        }
        if let Some(data) = latest.frame() {
            out.array(&self.inner.tag, data);
        }
    }

    fn resync(&self, name: &str) -> bool {
        let hit = name == self.inner.tag;
        if hit {
            lock(&self.inner.work).latest.request_full();
        }
        hit
    }

    fn ack(&self, name: &str, _seq: u64) -> bool {
        name == self.inner.tag
    }

    fn reset(&self) {
        lock(&self.inner.work).latest.request_full();
    }
}

impl LiveView for LiveSpectrum {}

// ---------------------------------------------------------- feature tracks

#[derive(Debug, Clone)]
struct TrackSettings {
    rate: NonZeroU32,
    window: Duration,
    hop: usize,
    rms: bool,
    peak: bool,
    pitch: Option<(f64, f64)>,
    pitch_frame: usize,
    level_floor: f64,
    speech: Option<f64>,
    onsets: bool,
    title: Option<String>,
}

/// Speech regions and onsets found so far, as times in seconds.
#[derive(Debug, Default)]
struct Events {
    regions: VecDeque<(f64, f64)>,
    /// Start of the speech region still going on.
    open: Option<f64>,
    /// The last two seconds of audio, for onset detection.
    history: VecDeque<f32>,
    /// Number of the sample at the front of `history`.
    history_first: u64,
    /// Samples since onsets were last looked for.
    since_onsets: usize,
    onsets: VecDeque<f64>,
    /// The overlay shapes need sending again.
    dirty: bool,
}

struct TrackWork {
    buf: Vec<f32>,
    block: Vec<f32>,
    block_first: u64,
    history: VecDeque<f32>,
    rms: AppendRing,
    peak: AppendRing,
    pitch: AppendRing,
    frame: Vec<f64>,
    events: Events,
}

impl std::fmt::Debug for TrackWork {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TrackWork").finish_non_exhaustive()
    }
}

#[derive(Debug)]
struct TrackInner {
    settings: TrackSettings,
    /// The sound threshold in dBFS as `f64` bits, read on every hop so it can change.
    speech_threshold: AtomicU64,
    tag: String,
    input: Mutex<Input>,
    work: Mutex<TrackWork>,
}

/// Feature tracks that scroll: RMS and peak level in dBFS, and pitch in Hz on a second
/// axis, over the last `window`.
///
/// Levels and pitch come from `audio_samples` (`rms_and_peak` and `detect_pitch_yin`),
/// one value per hop of 20 ms by default. Unvoiced hops leave a gap in the pitch line.
///
/// ```rust
/// use audio_samples::sample_rate;
/// use audio_samples_plotting::live::FeatureTracks;
/// use std::time::Duration;
///
/// let tracks = FeatureTracks::new(sample_rate!(16000), Duration::from_secs(5))
///     .pitch(60.0, 500.0);
/// tracks.push_samples(&[0.0; 320]);
/// ```
#[derive(Debug, Clone)]
pub struct FeatureTracks {
    inner: Arc<TrackInner>,
}

impl FeatureTracks {
    /// RMS and peak tracks of audio at `rate` over the last `window`. Add pitch with
    /// [`pitch`](Self::pitch).
    #[must_use]
    pub fn new(rate: NonZeroU32, window: Duration) -> Self {
        let hop = (f64::from(rate.get()) * 0.02).round().max(1.0) as usize;
        Self::with(TrackSettings {
            rate,
            window: check_duration(window),
            hop,
            rms: true,
            peak: true,
            pitch: None,
            pitch_frame: (f64::from(rate.get()) * 0.04).round().max(64.0) as usize,
            level_floor: -80.0,
            speech: None,
            onsets: false,
            title: None,
        })
    }

    fn with(settings: TrackSettings) -> Self {
        let hop_seconds = settings.hop as f64 / f64::from(settings.rate.get());
        let capacity = (settings.window.as_secs_f64() / hop_seconds).ceil() as usize + 2;
        let threshold = settings.speech.unwrap_or(f64::NAN);
        Self {
            inner: Arc::new(TrackInner {
                speech_threshold: AtomicU64::new(threshold.to_bits()),
                tag: new_tag("tracks"),
                input: Mutex::new(Input::new(settings.rate, Some(settings.window))),
                work: Mutex::new(TrackWork {
                    buf: Vec::new(),
                    block: Vec::with_capacity(settings.hop),
                    block_first: 0,
                    history: VecDeque::with_capacity(settings.pitch_frame),
                    rms: AppendRing::new(2, capacity),
                    peak: AppendRing::new(2, capacity),
                    pitch: AppendRing::new(2, capacity),
                    frame: Vec::new(),
                    events: Events::default(),
                }),
                settings,
            }),
        }
    }

    fn change(&self, f: impl FnOnce(&mut TrackSettings)) -> Self {
        let mut settings = self.inner.settings.clone();
        f(&mut settings);
        Self::with(settings)
    }

    /// Adds a pitch track searched from `min_hz` to `max_hz`, with frames of 40 ms. The
    /// ends are swapped if given the wrong way round; values that are not finite and
    /// above 1 Hz turn pitch off.
    #[must_use]
    pub fn pitch(&self, min_hz: f64, max_hz: f64) -> Self {
        let (lo, hi) = if min_hz <= max_hz {
            (min_hz, max_hz)
        } else {
            (max_hz, min_hz)
        };
        self.change(|s| {
            s.pitch = (lo.is_finite() && hi.is_finite() && lo > 1.0 && hi > lo).then_some((lo, hi));
            // A frame must hold at least two periods of the lowest pitch.
            if let Some((lo, _)) = s.pitch {
                let needed = (2.5 * f64::from(s.rate.get()) / lo).ceil() as usize;
                s.pitch_frame = s.pitch_frame.max(needed);
            }
        })
    }

    /// Shades the regions where `audio_samples`' voice activity detector hears sound,
    /// across the whole page. It uses the energy method, one decision per hop, and
    /// counts a hop as sound when its level is above `threshold_db` dBFS. Set the
    /// threshold above the recording's noise floor: about -30 for a noisy recording,
    /// -50 for a quiet one. A threshold that is not finite turns the regions off.
    #[must_use]
    pub fn speech(&self, threshold_db: f64) -> Self {
        self.change(|s| s.speech = threshold_db.is_finite().then_some(threshold_db))
    }

    /// Changes the sound threshold of [`speech`](Self::speech) in place, keeping the audio
    /// and tracks so far. It applies from the next hop analysed; regions already shaded
    /// stay. Does nothing if the regions are off or `threshold_db` is not finite.
    pub fn set_speech_threshold(&self, threshold_db: f64) {
        if threshold_db.is_finite() && self.inner.settings.speech.is_some() {
            self.inner
                .speech_threshold
                .store(threshold_db.to_bits(), Ordering::Relaxed);
        }
    }

    /// Marks onsets found by `audio_samples`' onset detector, across the whole page. The
    /// detector runs on the last two seconds of audio twice a second, so marks appear
    /// up to half a second late.
    #[must_use]
    pub fn onsets(&self) -> Self {
        self.change(|s| s.onsets = true)
    }

    /// Shows or hides the RMS and peak tracks.
    #[must_use]
    pub fn levels(&self, rms: bool, peak: bool) -> Self {
        self.change(|s| {
            s.rms = rms;
            s.peak = peak;
        })
    }

    /// Sets the time between values, from 1 ms to 1 s.
    #[must_use]
    pub fn hop(&self, hop: Duration) -> Self {
        self.change(|s| {
            let seconds = hop.as_secs_f64().clamp(0.001, 1.0);
            s.hop = (seconds * f64::from(s.rate.get())).round().max(1.0) as usize;
        })
    }

    /// Sets the title.
    #[must_use]
    pub fn title(&self, title: impl Into<String>) -> Self {
        self.change(|s| s.title = Some(title.into()))
    }

    /// The sample rate the view expects.
    #[must_use]
    pub fn sample_rate(&self) -> NonZeroU32 {
        self.inner.settings.rate
    }

    /// Adds `audio`, mixed to mono. Returns at once.
    ///
    /// # Errors
    ///
    /// A parameter error if `audio` has another sample rate than the view.
    pub fn push<T>(&self, audio: &AudioSamples<'_, T>) -> AudioSampleResult<()>
    where
        T: StandardSample + ConvertTo<f32>,
    {
        feed(&self.inner.input, self.inner.settings.rate, audio)
    }

    /// Adds mono samples from -1 to 1 at the view's sample rate. Returns at once.
    pub fn push_samples(&self, samples: &[f32]) {
        feed_slice(&self.inner.input, samples);
    }

    fn names(&self) -> [String; 3] {
        let t = &self.inner.tag;
        [
            format!("{t}.rms"),
            format!("{t}.peak"),
            format!("{t}.pitch"),
        ]
    }
}

/// RMS and peak of `block` in dBFS, from `audio_samples`.
fn levels_db(block: &[f32], rate: NonZeroU32) -> Option<(f64, f64)> {
    let audio = AudioSamples::new_mono(ndarray::Array1::from(block.to_vec()), rate).ok()?;
    let (rms, peak) = audio.rms_and_peak();
    Some((amplitude_db(rms), amplitude_db(f64::from(peak))))
}

/// The pitch of `frame` in Hz, or NaN when unvoiced, from `audio_samples`.
fn pitch_hz(frame: &VecDeque<f32>, rate: NonZeroU32, range: (f64, f64)) -> f64 {
    let samples: Vec<f32> = frame.iter().copied().collect();
    AudioSamples::new_mono(ndarray::Array1::from(samples), rate)
        .ok()
        .and_then(|audio| {
            audio
                .detect_pitch_yin(0.15, range.0, range.1)
                .ok()
                .flatten()
        })
        .unwrap_or(f64::NAN)
}

/// Whether `block` holds sound, from `audio_samples`' voice activity detector with one
/// frame the length of the block.
fn speech_decision(block: &[f32], rate: NonZeroU32, threshold_db: f64) -> bool {
    let Some(frame) = NonZeroUsize::new(block.len()) else {
        return false;
    };
    let Ok(audio) = AudioSamples::new_mono(ndarray::Array1::from(block.to_vec()), rate) else {
        return false;
    };
    let mut config = VadConfig::energy_only();
    config.frame_size = frame;
    config.hop_size = frame;
    config.pad_end = true;
    config.min_speech_frames = 1;
    config.min_silence_frames = 1;
    config.hangover_frames = NonZeroUsize::MIN;
    config.smooth_frames = NonZeroUsize::MIN;
    config.energy_threshold_db = threshold_db;
    audio
        .voice_activity_mask(&config)
        .is_ok_and(|mask| mask.iter().any(|&v| v))
}

/// Onset times in seconds from the start of `history`, from `audio_samples`.
fn onset_times(history: &VecDeque<f32>, rate: NonZeroU32) -> Vec<f64> {
    let samples: Vec<f32> = history.iter().copied().collect();
    AudioSamples::new_mono(ndarray::Array1::from(samples), rate)
        .ok()
        .and_then(|audio| audio.detect_onsets(&OnsetDetectionConfig::default()).ok())
        .unwrap_or_default()
}

impl Events {
    /// Records the speech decision for the hop from `start` to `end` seconds.
    fn speech(&mut self, start: f64, end: f64, voiced: bool) {
        match (self.open, voiced) {
            (None, true) => {
                self.open = Some(start);
                self.regions.push_back((start, end));
                self.dirty = true;
            }
            (Some(_), true) => {
                if let Some(last) = self.regions.back_mut() {
                    last.1 = end;
                    self.dirty = true;
                }
            }
            (Some(_), false) => self.open = None,
            (None, false) => {}
        }
    }

    /// Adds sample `v` for onset detection, and looks for onsets twice a second.
    fn onset_sample(&mut self, v: f32, rate: NonZeroU32) {
        let rate_hz = rate.get() as usize;
        if self.history.len() == 2 * rate_hz {
            self.history.pop_front();
            self.history_first += 1;
        }
        self.history.push_back(v);
        self.since_onsets += 1;
        if self.since_onsets < rate_hz / 2 || self.history.len() < 2 * rate_hz {
            return;
        }
        self.since_onsets = 0;
        let start = self.history_first as f64 / f64::from(rate.get());
        let end = start + 2.0;
        let last = self.onsets.back().copied().unwrap_or(f64::MIN);
        for t in onset_times(&self.history, rate) {
            let t = start + t;
            // Skip onsets already found, and those at the very end, which the next
            // look sees with the audio after them.
            if t > last + 0.05 && t < end - 0.1 {
                self.onsets.push_back(t);
                self.dirty = true;
            }
        }
    }

    /// Drops what ended before `oldest` seconds.
    fn prune(&mut self, oldest: f64) {
        while self.regions.front().is_some_and(|r| r.1 < oldest) {
            self.regions.pop_front();
            self.dirty = true;
        }
        while self.onsets.front().is_some_and(|&t| t < oldest) {
            self.onsets.pop_front();
            self.dirty = true;
        }
    }
}

impl Feed for FeatureTracks {
    fn part(&self) -> Value {
        let s = &self.inner.settings;
        let [rms, peak, pitch] = self.names();
        let mut figure = Figure::new();
        if s.rms {
            figure.add_trace(json!({
                "type": "scatter", "mode": "lines", "x": [], "y": [], "name": "RMS",
                "line": {"color": PALETTE[0], "width": 1.5},
                "hovertemplate": "%{x:.2f} s<br>RMS %{y:.1f} dBFS<extra></extra>",
                "meta": {"live": rms},
            }));
        }
        if s.peak {
            figure.add_trace(json!({
                "type": "scatter", "mode": "lines", "x": [], "y": [], "name": "Peak",
                "line": {"color": PALETTE[1], "width": 1},
                "hovertemplate": "%{x:.2f} s<br>Peak %{y:.1f} dBFS<extra></extra>",
                "meta": {"live": peak},
            }));
        }
        base_layout(&mut figure, s.title.as_deref());
        figure.set_layout(json!({"showlegend": true}));
        time_axis(&mut figure, s.window.as_secs_f64());
        figure.set_axis(
            "y",
            json!({"title": {"text": "Level (dBFS)"}, "range": [s.level_floor, 3.0]}),
        );
        if let Some((lo, hi)) = s.pitch {
            figure.add_trace(json!({
                "type": "scatter", "mode": "lines", "x": [], "y": [], "name": "Pitch",
                "yaxis": "y2", "connectgaps": false,
                "line": {"color": PALETTE[2], "width": 2},
                "hovertemplate": "%{x:.2f} s<br>%{y:.0f} Hz<extra></extra>",
                "meta": {"live": pitch},
            }));
            figure.set_axis(
                "y2",
                json!({
                    "title": {"text": "Pitch (Hz)"}, "overlaying": "y", "side": "right",
                    "range": [lo * 0.8, hi * 1.1], "showgrid": false,
                }),
            );
            figure.set_layout(json!({"meta": {"secondary_y": "y2"}}));
        }
        figure.0
    }

    fn streams(&self) -> Vec<StreamSpec> {
        let s = &self.inner.settings;
        let work = lock(&self.inner.work);
        let window = Some(s.window.as_secs_f64());
        let [rms, peak, pitch] = self.names();
        let spec = |name: String, on: bool| {
            on.then(|| StreamSpec {
                target: Target::Tag(name.clone()),
                name,
                kind: StreamKind::Track,
                width: 2,
                capacity: work.rms.capacity(),
                follow: window,
            })
        };
        [
            spec(rms, s.rms),
            spec(peak, s.peak),
            spec(pitch, s.pitch.is_some()),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    fn update(&self, out: &mut Outbox<'_>) {
        let s = &self.inner.settings;
        let rate = f64::from(s.rate.get());
        let [rms_name, peak_name, pitch_name] = self.names();
        let mut work = lock(&self.inner.work);
        let TrackWork {
            buf,
            block,
            block_first,
            history,
            rms,
            peak,
            pitch,
            frame,
            events,
        } = &mut *work;
        let first = lock(&self.inner.input).take(buf);
        if first != *block_first + block.len() as u64 {
            block.clear();
            *block_first = first;
        }
        for &v in buf.iter() {
            block.push(v);
            if history.len() == s.pitch_frame {
                history.pop_front();
            }
            history.push_back(v);
            if s.onsets {
                events.onset_sample(v, s.rate);
            }
            if block.len() < s.hop {
                continue;
            }
            let t = (*block_first + s.hop as u64) as f64 / rate;
            if s.speech.is_some() {
                let threshold = f64::from_bits(self.inner.speech_threshold.load(Ordering::Relaxed));
                let start = *block_first as f64 / rate;
                events.speech(start, t, speech_decision(block, s.rate, threshold));
            }
            if let Some((r, p)) = levels_db(block, s.rate) {
                rms.push(&[t, r.max(s.level_floor - 20.0)]);
                peak.push(&[t, p.max(s.level_floor - 20.0)]);
            }
            if let Some(range) = s.pitch {
                let hz = if history.len() == s.pitch_frame {
                    pitch_hz(history, s.rate, range)
                } else {
                    f64::NAN
                };
                pitch.push(&[t, hz]);
            }
            block.clear();
            *block_first += s.hop as u64;
        }
        for (on, ring, name) in [
            (s.rms, rms, &rms_name),
            (s.peak, peak, &peak_name),
            (s.pitch.is_some(), pitch, &pitch_name),
        ] {
            if on && ring.frame(frame) {
                out.array(name, frame);
            }
        }
        let newest = (*block_first as f64) / rate;
        events.prune(newest - s.window.as_secs_f64());
        if events.dirty {
            events.dirty = false;
            let tag = &self.inner.tag;
            if s.speech.is_some() {
                let spans: Vec<(f64, f64)> = events.regions.iter().copied().collect();
                if let Ok(regions) = Regions::new("Sound", spans) {
                    out.shapes(&format!("{tag}.speech"), region_shapes(&regions));
                }
            }
            if s.onsets {
                let markers = Markers::onsets(events.onsets.iter().copied().collect());
                out.shapes(
                    &format!("{tag}.onsets"),
                    marker_shapes(&markers, crate::theme::LINE_COLOR, 10).0,
                );
            }
        }
    }

    fn resync(&self, name: &str) -> bool {
        let [rms, peak, pitch] = self.names();
        let mut work = lock(&self.inner.work);
        let ring = if name == rms {
            &mut work.rms
        } else if name == peak {
            &mut work.peak
        } else if name == pitch {
            &mut work.pitch
        } else {
            return false;
        };
        ring.request_full();
        true
    }

    fn ack(&self, name: &str, seq: u64) -> bool {
        let [rms, peak, pitch] = self.names();
        let mut work = lock(&self.inner.work);
        let ring = if name == rms {
            &mut work.rms
        } else if name == peak {
            &mut work.peak
        } else if name == pitch {
            &mut work.pitch
        } else {
            return false;
        };
        ring.ack(seq);
        true
    }

    fn reset(&self) {
        let mut work = lock(&self.inner.work);
        work.rms.request_full();
        work.peak.request_full();
        work.pitch.request_full();
        work.events.dirty = true;
    }
}

impl LiveView for FeatureTracks {}

// ------------------------------------------------------------- level meter

#[derive(Debug)]
struct MeterWork {
    buf: Vec<f32>,
    latest: Latest,
}

#[derive(Debug)]
struct MeterInner {
    rate: NonZeroU32,
    floor: f64,
    title: Option<String>,
    tag: String,
    input: Mutex<Input>,
    work: Mutex<MeterWork>,
}

/// Two bars, RMS and peak level in dBFS of the audio that arrived since the last frame.
#[derive(Debug, Clone)]
pub struct LevelMeter {
    inner: Arc<MeterInner>,
}

impl LevelMeter {
    /// A meter for audio at `rate`, from -60 dBFS.
    #[must_use]
    pub fn new(rate: NonZeroU32) -> Self {
        Self::with(rate, -60.0, None)
    }

    fn with(rate: NonZeroU32, floor: f64, title: Option<String>) -> Self {
        Self {
            inner: Arc::new(MeterInner {
                rate,
                floor,
                title,
                tag: new_tag("meter"),
                input: Mutex::new(Input::new(rate, None)),
                work: Mutex::new(MeterWork {
                    buf: Vec::new(),
                    latest: Latest::default(),
                }),
            }),
        }
    }

    /// Sets the lowest level shown, below 0 dBFS.
    #[must_use]
    pub fn floor(&self, db: f64) -> Self {
        let floor = if db.is_finite() && db < 0.0 {
            db
        } else {
            self.inner.floor
        };
        Self::with(self.inner.rate, floor, self.inner.title.clone())
    }

    /// Sets the title.
    #[must_use]
    pub fn title(&self, title: impl Into<String>) -> Self {
        Self::with(self.inner.rate, self.inner.floor, Some(title.into()))
    }

    /// The sample rate the view expects.
    #[must_use]
    pub fn sample_rate(&self) -> NonZeroU32 {
        self.inner.rate
    }

    /// Adds `audio`, mixed to mono. Returns at once.
    ///
    /// # Errors
    ///
    /// A parameter error if `audio` has another sample rate than the view.
    pub fn push<T>(&self, audio: &AudioSamples<'_, T>) -> AudioSampleResult<()>
    where
        T: StandardSample + ConvertTo<f32>,
    {
        feed(&self.inner.input, self.inner.rate, audio)
    }

    /// Adds mono samples from -1 to 1 at the view's sample rate. Returns at once.
    pub fn push_samples(&self, samples: &[f32]) {
        feed_slice(&self.inner.input, samples);
    }
}

impl Feed for LevelMeter {
    fn part(&self) -> Value {
        let floor = self.inner.floor;
        let mut figure = Figure::new();
        figure.add_trace(json!({
            "type": "bar",
            "x": ["RMS", "Peak"],
            "y": [0.0, 0.0],
            "base": floor,
            "marker": {"color": [PALETTE[2], PALETTE[1]]},
            "hoverinfo": "skip",
            "meta": {"role": "plot", "live": self.inner.tag},
        }));
        base_layout(&mut figure, self.inner.title.as_deref());
        figure.set_axis(
            "y",
            json!({"title": {"text": "Level (dBFS)"}, "range": [floor, 0.0]}),
        );
        figure.0
    }

    fn streams(&self) -> Vec<StreamSpec> {
        vec![StreamSpec {
            name: self.inner.tag.clone(),
            target: Target::Tag(self.inner.tag.clone()),
            kind: StreamKind::ReplaceY,
            width: 1,
            capacity: 1,
            follow: None,
        }]
    }

    fn update(&self, out: &mut Outbox<'_>) {
        let floor = self.inner.floor;
        let mut work = lock(&self.inner.work);
        let MeterWork { buf, latest } = &mut *work;
        lock(&self.inner.input).take(buf);
        if !buf.is_empty() {
            if let Some((rms, peak)) = levels_db(buf, self.inner.rate) {
                // Bars start at the floor, so their length is the level above it.
                latest.set([(rms - floor).max(0.0), (peak - floor).max(0.0)]);
            }
        }
        if let Some(data) = latest.frame() {
            out.array(&self.inner.tag, data);
        }
    }

    fn resync(&self, name: &str) -> bool {
        let hit = name == self.inner.tag;
        if hit {
            lock(&self.inner.work).latest.request_full();
        }
        hit
    }

    fn ack(&self, name: &str, _seq: u64) -> bool {
        name == self.inner.tag
    }

    fn reset(&self) {
        lock(&self.inner.work).latest.request_full();
    }
}

impl LiveView for LevelMeter {}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_samples::sample_rate;

    #[test]
    fn min_max_bins_keep_the_extremes_in_time_order() {
        let mut bins = MinMaxBins::new(4);
        let samples = [0.1, -0.5, 0.9, 0.0, 0.3, 0.2, -0.1, 0.0];
        let out: Vec<_> = samples
            .iter()
            .enumerate()
            .filter_map(|(i, &v)| bins.push(i as u64, v))
            .collect();
        assert_eq!(out, vec![[(1, -0.5), (2, 0.9)], [(4, 0.3), (6, -0.1)]]);
    }

    #[test]
    fn waveform_cost_is_bounded_by_its_points() {
        let rate = sample_rate!(48000);
        let wave = ScrollingWaveform::new(rate, Duration::from_secs(2)).points(500);
        let capacity = lock(&wave.inner.work).ring.capacity();
        assert!(capacity <= 510, "{capacity}");
        // Ten seconds of audio, far more than the two-second window.
        let chunk: Vec<f32> = (0..48_000).map(|i| ((i as f32) * 0.01).sin()).collect();
        for _ in 0..10 {
            wave.push_samples(&chunk);
            wave.analyse();
        }
        let work = lock(&wave.inner.work);
        assert_eq!(work.ring.len(), capacity);
        // The newest bin ends near ten seconds.
        let mut ring = work.ring.clone();
        let mut frame = Vec::new();
        assert!(ring.frame(&mut frame));
        let last_time = frame[frame.len() - 2];
        assert!((last_time - 10.0).abs() < 0.01, "{last_time}");
    }

    #[test]
    fn input_drops_the_oldest_when_full() {
        let mut input = Input::new(sample_rate!(10), None);
        for i in 0..100 {
            input.push(i as f32);
        }
        let mut out = Vec::new();
        let first = input.take(&mut out);
        assert_eq!(out.len(), 40);
        assert_eq!(first, 60);
        assert_eq!(out[0], 60.0);
        assert_eq!(input.take(&mut out), 100);
    }

    #[test]
    fn push_rejects_another_sample_rate() {
        let wave = ScrollingWaveform::new(sample_rate!(16000), Duration::from_secs(1));
        let audio = audio_samples::sine_wave::<f32>(
            440.0,
            Duration::from_millis(10),
            sample_rate!(8000),
            0.5,
        )
        .unwrap();
        assert!(wave.push(&audio).is_err());
    }

    #[test]
    fn spectrum_of_a_full_scale_sine_peaks_near_zero_db() {
        let n = 1024;
        let rate = 16000.0;
        // A sine exactly on bin 64 (1000 Hz).
        let frame: Vec<f64> = (0..n)
            .map(|i| (2.0 * std::f64::consts::PI * 1000.0 * i as f64 / rate).sin())
            .collect();
        let mut planner = FftPlanner::new();
        let mut db = Vec::new();
        assert!(spectrum_db(&mut planner, &frame, n / 2 + 1, &mut db));
        let (peak_bin, peak) =
            db.iter().enumerate().fold(
                (0, f64::MIN),
                |acc, (i, &v)| if v > acc.1 { (i, v) } else { acc },
            );
        assert_eq!(peak_bin, 64);
        assert!((-1.0..=0.5).contains(&peak), "peak {peak} dB");
    }

    #[test]
    fn spectrogram_columns_arrive_once_per_hop() {
        let rate = sample_rate!(16000);
        let spec = ScrollingSpectrogram::new(rate, Duration::from_secs(1)).fft(512, 128);
        // In two pieces: the second frame needs samples from both.
        spec.push_samples(&vec![0.1; 600]);
        spec.analyse();
        spec.push_samples(&vec![0.1; 512 + 128 * 9 - 600]);
        spec.analyse();
        let work = lock(&spec.inner.work);
        assert_eq!(work.ring.len(), 10);
        // 257 bins in at most 256 rows.
        assert_eq!(work.ring.width(), 256 + 1);
        // Left over: what the next frame needs beyond the samples already used.
        assert_eq!(work.pending.len(), 512 - 128);
    }

    #[test]
    fn bands_cover_every_bin_once() {
        let rate = sample_rate!(44100);
        let spec = ScrollingSpectrogram::new(rate, Duration::from_secs(1)).fft(4096, 2048);
        let bands = &spec.inner.bands;
        assert_eq!(bands.len(), 256);
        assert_eq!(bands[0].0, 0);
        assert_eq!(bands.last().unwrap().1, 2049);
        for pair in bands.windows(2) {
            assert_eq!(pair[0].1, pair[1].0);
            assert!(pair[0].0 < pair[0].1);
        }
        let few = ScrollingSpectrogram::new(rate, Duration::from_secs(1)).fft(256, 128);
        assert_eq!(
            few.inner.bands.len(),
            129,
            "fewer bins than rows: one bin a row"
        );
    }

    #[test]
    fn speech_regions_open_extend_and_close() {
        let mut events = Events::default();
        events.speech(0.0, 0.02, false);
        events.speech(0.02, 0.04, true);
        events.speech(0.04, 0.06, true);
        events.speech(0.06, 0.08, false);
        events.speech(0.08, 0.10, true);
        assert_eq!(events.regions, VecDeque::from([(0.02, 0.06), (0.08, 0.10)]));
        events.prune(0.07);
        assert_eq!(events.regions, VecDeque::from([(0.08, 0.10)]));
    }

    #[test]
    fn the_detector_hears_a_tone_and_not_silence() {
        let rate = sample_rate!(16000);
        let tone: Vec<f32> = (0..320).map(|i| 0.5 * (i as f32 * 0.2).sin()).collect();
        assert!(speech_decision(&tone, rate, -40.0));
        assert!(!speech_decision(&[0.0; 320], rate, -40.0));
        // A tone at -26 dBFS (RMS) is below a -20 dBFS threshold.
        let quiet: Vec<f32> = tone.iter().map(|v| v * 0.1).collect();
        assert!(!speech_decision(&quiet, rate, -20.0));
    }

    #[test]
    fn onsets_of_clicks_are_found_once() {
        let rate = sample_rate!(8000);
        let mut events = Events::default();
        // Four seconds with a burst of noise every half second.
        let mut noise: u32 = 1;
        for i in 0..32_000 {
            let in_burst = i % 4_000 < 400;
            noise ^= noise << 13;
            noise ^= noise >> 17;
            noise ^= noise << 5;
            let v = if in_burst {
                (noise as f32 / u32::MAX as f32) - 0.5
            } else {
                0.0
            };
            events.onset_sample(v, rate);
        }
        let onsets: Vec<f64> = events.onsets.iter().copied().collect();
        assert!(onsets.len() >= 3, "{onsets:?}");
        for pair in onsets.windows(2) {
            assert!(pair[1] - pair[0] > 0.3, "duplicates in {onsets:?}");
        }
    }

    #[test]
    fn feature_track_levels_of_a_sine() {
        let (rms, peak) = levels_db(&[1.0, -1.0, 1.0, -1.0], sample_rate!(8000)).unwrap();
        assert!(rms.abs() < 1e-6);
        assert!(peak.abs() < 1e-6);
    }

    #[test]
    fn pitch_of_a_tone() {
        let rate = sample_rate!(16000);
        let frame: VecDeque<f32> = (0..1024)
            .map(|i| (2.0 * std::f32::consts::PI * 200.0 * i as f32 / 16000.0).sin())
            .collect();
        let hz = pitch_hz(&frame, rate, (60.0, 500.0));
        assert!((hz - 200.0).abs() < 3.0, "{hz}");
    }

    #[test]
    fn parts_tag_their_traces() {
        let rate = sample_rate!(16000);
        let tracks = FeatureTracks::new(rate, Duration::from_secs(2)).pitch(60.0, 400.0);
        let part = tracks.part();
        let data = part["data"].as_array().unwrap();
        assert_eq!(data.len(), 3);
        assert_eq!(data[2]["yaxis"], "y2");
        let names: Vec<String> = tracks.streams().into_iter().map(|s| s.name).collect();
        for (trace, name) in data.iter().zip(&names) {
            assert_eq!(trace["meta"]["live"].as_str(), Some(name.as_str()));
        }
        let spectrum = LiveSpectrum::new(rate).fft(256);
        let part = spectrum.part();
        assert_eq!(part["data"][0]["x"].as_array().unwrap().len(), 128);
        assert_eq!(part["layout"]["xaxis"]["type"], "log");
    }
}
