//! Overlays for plots with a time axis: lines that follow a feature over time
//! ([`Track`]), vertical marker lines such as onsets and beats ([`Markers`]),
//! and shaded time spans such as speech regions ([`Regions`]).
//!
//! [`TimeOverlays`] draws them on a [`WaveformPlot`](crate::WaveformPlot) or a
//! [`SpectrogramPlot`](crate::SpectrogramPlot). Times are in seconds from the
//! start of the audio. Each overlay gets a legend entry, so clicking its name in
//! the legend hides or shows it.
//!
//! ```rust
//! use audio_samples::{nzu, sample_rate, sine_wave};
//! use audio_samples_plotting::{AudioPlotting, Markers, PlotUtils, Regions, TimeOverlays, Track};
//! use std::time::Duration;
//!
//! let audio = sine_wave::<f64>(220.0, Duration::from_secs(1), sample_rate!(16000), 0.5)?;
//! let plot = audio
//!     .plot_waveform()?
//!     .add_track(Track::rms(&audio, nzu!(1024), nzu!(256)))
//!     .add_track(Track::zero_crossing_rate(&audio, nzu!(1024), nzu!(256)))
//!     .add_markers(Markers::beats(vec![0.25, 0.5, 0.75]))
//!     .add_regions(Regions::new("Speech", vec![(0.1, 0.4)])?);
//!
//! // The zero-crossing rate has its own axis on the right.
//! let figure = plot.figure();
//! assert_eq!(figure["data"][2]["yaxis"], "y2");
//! assert_eq!(figure["layout"]["yaxis2"]["side"], "right");
//! # Ok::<(), audio_samples::AudioSampleError>(())
//! ```

use std::num::NonZeroUsize;

use audio_samples::{AudioSampleResult, AudioSamples, ParameterError, StandardSample};
use serde_json::{Value, json};

use crate::dsp_overlays;
use crate::figure::{Figure, axis_id, object_mut};

fn invalid<T>(parameter: &str, reason: impl Into<String>) -> AudioSampleResult<T> {
    Err(ParameterError::invalid_value(parameter, reason.into()).into())
}

fn check_sample_rate(sample_rate_hz: f64) -> AudioSampleResult<()> {
    if sample_rate_hz.is_finite() && sample_rate_hz > 0.0 {
        Ok(())
    } else {
        invalid(
            "sample_rate_hz",
            format!("got {sample_rate_hz}; the sample rate must be finite and above 0"),
        )
    }
}

/// Which vertical axis a [`Track`] is drawn against.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum TrackAxis {
    /// The plot's own vertical axis: amplitude on a waveform, frequency on a
    /// spectrogram. The default.
    #[default]
    Main,
    /// A second axis on the right with its own range and this title. A plot has
    /// one second axis; tracks that use it share it.
    Secondary(String),
}

/// A line that follows a value over time, such as an RMS envelope or a pitch track.
///
/// Values that are NaN leave a gap in the line, as for unvoiced frames of a pitch track.
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    name: String,
    times: Vec<f64>,
    values: Vec<f64>,
    color: Option<String>,
    width: f64,
    dashed: bool,
    axis: TrackAxis,
    hertz: bool,
}

impl Track {
    /// A track from times in seconds and one value per time.
    ///
    /// # Errors
    ///
    /// A parameter error if `times` and `values` differ in length or a time is
    /// not finite.
    ///
    /// ```rust
    /// use audio_samples_plotting::Track;
    ///
    /// let track = Track::new("Loudness", vec![0.0, 0.5, 1.0], vec![-30.0, -20.0, -25.0])?
    ///     .secondary_axis("LUFS")
    ///     .color("purple");
    /// assert_eq!(track.values().len(), 3);
    /// assert!(Track::new("Bad", vec![0.0], vec![1.0, 2.0]).is_err());
    /// # Ok::<(), audio_samples::AudioSampleError>(())
    /// ```
    pub fn new(
        name: impl Into<String>,
        times: Vec<f64>,
        values: Vec<f64>,
    ) -> AudioSampleResult<Self> {
        if times.len() != values.len() {
            return invalid(
                "values",
                format!(
                    "got {} times and {} values; a track needs one value per time",
                    times.len(),
                    values.len()
                ),
            );
        }
        if let Some(t) = times.iter().find(|t| !t.is_finite()) {
            return invalid("times", format!("got {t}; times must be finite"));
        }
        Ok(Self::unchecked(name, times, values))
    }

    fn unchecked(name: impl Into<String>, times: Vec<f64>, values: Vec<f64>) -> Self {
        Self {
            name: name.into(),
            times,
            values,
            color: None,
            width: 2.0,
            dashed: false,
            axis: TrackAxis::Main,
            hertz: false,
        }
    }

    /// A track with one value per sample, such as an amplitude envelope from
    /// core. Sample `i` is at `i / sample_rate_hz` seconds. Long tracks are
    /// reduced to the minimum and maximum of short bins, as waveforms are.
    ///
    /// # Errors
    ///
    /// A parameter error if the sample rate is not finite and above 0.
    ///
    /// ```rust
    /// use audio_samples_plotting::Track;
    ///
    /// let envelope = vec![0.0, 0.5, 1.0, 0.5];
    /// let track = Track::from_samples("Envelope", &envelope, 8000.0)?;
    /// assert_eq!(track.times()[1], 1.0 / 8000.0);
    /// # Ok::<(), audio_samples::AudioSampleError>(())
    /// ```
    pub fn from_samples(
        name: impl Into<String>,
        values: &[f64],
        sample_rate_hz: f64,
    ) -> AudioSampleResult<Self> {
        check_sample_rate(sample_rate_hz)?;
        let times: Vec<f64> = (0..values.len())
            .map(|i| i as f64 / sample_rate_hz)
            .collect();
        let (times, values) =
            crate::decimate_waveform(&times, values, crate::DECIMATE_THRESHOLD.get());
        Ok(Self::unchecked(name, times, values))
    }

    /// The RMS of each window, at the window centre. See
    /// [`dsp_overlays::compute_windowed_rms`].
    #[must_use]
    pub fn rms<T: StandardSample>(
        audio: &AudioSamples<'_, T>,
        window_size: NonZeroUsize,
        hop_size: NonZeroUsize,
    ) -> Self {
        let (t, v) = dsp_overlays::compute_windowed_rms(audio, window_size, hop_size);
        Self::unchecked("RMS", t, v).color("#d62728")
    }

    /// The largest absolute sample of each window, at the window centre. See
    /// [`dsp_overlays::compute_windowed_peak`].
    #[must_use]
    pub fn peak<T: StandardSample>(
        audio: &AudioSamples<'_, T>,
        window_size: NonZeroUsize,
        hop_size: NonZeroUsize,
    ) -> Self {
        let (t, v) = dsp_overlays::compute_windowed_peak(audio, window_size, hop_size);
        Self::unchecked("Peak", t, v).color("#ff7f0e")
    }

    /// The energy (mean square) of each window, on a second axis. See
    /// [`dsp_overlays::compute_windowed_energy`].
    #[must_use]
    pub fn energy<T: StandardSample>(
        audio: &AudioSamples<'_, T>,
        window_size: NonZeroUsize,
        hop_size: NonZeroUsize,
    ) -> Self {
        let (t, v) = dsp_overlays::compute_windowed_energy(audio, window_size, hop_size);
        Self::unchecked("Energy", t, v)
            .color("#2ca02c")
            .secondary_axis("Energy")
    }

    /// Zero crossings per second in each window, on a second axis. See
    /// [`dsp_overlays::compute_windowed_zcr`].
    #[must_use]
    pub fn zero_crossing_rate<T: StandardSample>(
        audio: &AudioSamples<'_, T>,
        window_size: NonZeroUsize,
        hop_size: NonZeroUsize,
    ) -> Self {
        let (t, v) = dsp_overlays::compute_windowed_zcr(audio, window_size, hop_size);
        Self::unchecked("Zero-crossing rate", t, v)
            .color("#9467bd")
            .secondary_axis("Zero crossings per second")
    }

    /// The spectral centroid of each window in Hz. See
    /// [`dsp_overlays::compute_windowed_spectral_centroid`].
    #[must_use]
    pub fn spectral_centroid<T: StandardSample>(
        audio: &AudioSamples<'_, T>,
        window_size: NonZeroUsize,
        hop_size: NonZeroUsize,
    ) -> Self {
        let (t, v) = dsp_overlays::compute_windowed_spectral_centroid(audio, window_size, hop_size);
        Self::unchecked("Spectral centroid", t, v)
            .color("#00d5ff")
            .in_hertz()
    }

    /// The frequency in Hz below which `fraction` (for example 0.85) of each
    /// window's power lies. See [`dsp_overlays::compute_windowed_spectral_rolloff`].
    #[must_use]
    pub fn spectral_rolloff<T: StandardSample>(
        audio: &AudioSamples<'_, T>,
        window_size: NonZeroUsize,
        hop_size: NonZeroUsize,
        fraction: f64,
    ) -> Self {
        let (t, v) =
            dsp_overlays::compute_windowed_spectral_rolloff(audio, window_size, hop_size, fraction);
        let name = format!("Spectral rolloff ({:.0}%)", fraction * 100.0);
        Self::unchecked(name, t, v).color("#ffa600").in_hertz()
    }

    /// A pitch track from `(time in seconds, frequency in Hz)` pairs, with
    /// `None` for unvoiced frames, which leave a gap.
    ///
    /// Core's `track_pitch` gives each frame's start time; add half the window
    /// length to place a value at the centre of its frame, where spectrogram
    /// columns are:
    ///
    /// ```rust
    /// use audio_samples_plotting::Track;
    ///
    /// let window_s = 2048.0 / 44100.0;
    /// let frames = [(0.0, Some(220.0)), (0.01, None), (0.02, Some(221.0))];
    /// let track = Track::pitch(frames.iter().map(|&(t, f)| (t + window_s / 2.0, f)));
    /// assert!(track.values()[1].is_nan());
    /// ```
    #[must_use]
    pub fn pitch(frames: impl IntoIterator<Item = (f64, Option<f64>)>) -> Self {
        let (times, values) = frames
            .into_iter()
            .map(|(t, f)| (t, f.unwrap_or(f64::NAN)))
            .unzip();
        Self::unchecked("Pitch", times, values)
            .color("#ff3df2")
            .in_hertz()
    }

    /// Sets the legend name.
    #[must_use]
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    /// Sets the line colour, any CSS colour such as `"red"` or `"#1f77b4"`.
    #[must_use]
    pub fn color(mut self, color: impl Into<String>) -> Self {
        self.color = Some(color.into());
        self
    }

    /// Sets the line width in pixels. Default 2.
    #[must_use]
    pub const fn width(mut self, width: f64) -> Self {
        self.width = width;
        self
    }

    /// Draws the line dashed.
    #[must_use]
    pub const fn dashed(mut self) -> Self {
        self.dashed = true;
        self
    }

    /// Draws the track against a second axis on the right with this title,
    /// for values on a different scale from the plot's own axis.
    #[must_use]
    pub fn secondary_axis(mut self, title: impl Into<String>) -> Self {
        self.axis = TrackAxis::Secondary(title.into());
        self
    }

    /// Marks the values as frequencies in Hz. A spectrogram draws them against
    /// its frequency axis, converting to kHz when its axis is in kHz; a
    /// waveform draws them against a second axis titled "Frequency (Hz)".
    #[must_use]
    pub const fn in_hertz(mut self) -> Self {
        self.hertz = true;
        self
    }

    /// The legend name.
    #[must_use]
    pub fn legend_name(&self) -> &str {
        &self.name
    }

    /// The times in seconds.
    #[must_use]
    pub fn times(&self) -> &[f64] {
        &self.times
    }

    /// The values, one per time.
    #[must_use]
    pub fn values(&self) -> &[f64] {
        &self.values
    }

    /// The axis the track is drawn against.
    #[must_use]
    pub const fn axis(&self) -> &TrackAxis {
        &self.axis
    }

    /// Whether the values are frequencies in Hz.
    #[must_use]
    pub const fn is_hertz(&self) -> bool {
        self.hertz
    }
}

/// How the lines of [`Markers`] are labelled.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
enum MarkerLabels {
    #[default]
    None,
    Numbers,
    Times,
    Text(Vec<String>),
}

/// Vertical lines at given times, such as detected onsets or beats.
#[derive(Debug, Clone, PartialEq)]
pub struct Markers {
    name: String,
    times: Vec<f64>,
    color: Option<String>,
    width: f64,
    dashed: bool,
    labels: MarkerLabels,
}

impl Markers {
    /// Lines at `times` in seconds, with `name` in the legend.
    #[must_use]
    pub fn new(name: impl Into<String>, times: Vec<f64>) -> Self {
        Self {
            name: name.into(),
            times: times.into_iter().filter(|t| t.is_finite()).collect(),
            color: None,
            width: 1.5,
            dashed: false,
            labels: MarkerLabels::None,
        }
    }

    /// Onset times, such as the output of core's `detect_onsets`: red lines
    /// named "Onsets".
    #[must_use]
    pub fn onsets(times: Vec<f64>) -> Self {
        Self::new("Onsets", times).color("#ff3b3b")
    }

    /// Beat times, such as `beat_times` from core's `detect_beats`: dashed blue
    /// lines named "Beats", numbered from 1.
    #[must_use]
    pub fn beats(times: Vec<f64>) -> Self {
        Self::new("Beats", times)
            .color("#1a8cff")
            .dashed()
            .numbered()
    }

    /// Sets the line colour, any CSS colour.
    #[must_use]
    pub fn color(mut self, color: impl Into<String>) -> Self {
        self.color = Some(color.into());
        self
    }

    /// Sets the line width in pixels. Default 1.5.
    #[must_use]
    pub const fn width(mut self, width: f64) -> Self {
        self.width = width;
        self
    }

    /// Draws the lines dashed.
    #[must_use]
    pub const fn dashed(mut self) -> Self {
        self.dashed = true;
        self
    }

    /// Labels the lines 1, 2, 3, ... at their top.
    #[must_use]
    pub fn numbered(mut self) -> Self {
        self.labels = MarkerLabels::Numbers;
        self
    }

    /// Labels each line with its time, such as "0.512 s", at its top.
    #[must_use]
    pub fn labelled_with_times(mut self) -> Self {
        self.labels = MarkerLabels::Times;
        self
    }

    /// Labels the lines with `labels`, in order. Lines past the end of
    /// `labels` have none.
    #[must_use]
    pub fn labels(mut self, labels: Vec<String>) -> Self {
        self.labels = MarkerLabels::Text(labels);
        self
    }

    /// The times in seconds.
    #[must_use]
    pub fn times(&self) -> &[f64] {
        &self.times
    }

    /// The legend name.
    #[must_use]
    pub fn legend_name(&self) -> &str {
        &self.name
    }

    fn label(&self, index: usize) -> Option<String> {
        match &self.labels {
            MarkerLabels::None => None,
            MarkerLabels::Numbers => Some((index + 1).to_string()),
            MarkerLabels::Times => Some(format!("{:.3} s", self.times[index])),
            MarkerLabels::Text(text) => text.get(index).cloned(),
        }
    }
}

/// Shaded time spans, such as the speech regions of a voice activity detector.
#[derive(Debug, Clone, PartialEq)]
pub struct Regions {
    name: String,
    spans: Vec<(f64, f64)>,
    color: Option<String>,
    opacity: f64,
}

impl Regions {
    /// Spans of `(start, end)` in seconds, with `name` in the legend.
    ///
    /// # Errors
    ///
    /// A parameter error if a time is not finite or a span ends before it starts.
    pub fn new(name: impl Into<String>, spans: Vec<(f64, f64)>) -> AudioSampleResult<Self> {
        if let Some((s, e)) = spans
            .iter()
            .find(|(s, e)| !(s.is_finite() && e.is_finite() && s <= e))
        {
            return invalid(
                "spans",
                format!("got ({s}, {e}); a span needs finite times with start <= end"),
            );
        }
        Ok(Self {
            name: name.into(),
            spans,
            color: None,
            opacity: 0.25,
        })
    }

    /// Spans of `(start, end)` sample indices, end exclusive, such as the
    /// output of core's `speech_regions`, converted to seconds.
    ///
    /// # Errors
    ///
    /// A parameter error if the sample rate is not finite and above 0, or a
    /// span ends before it starts.
    ///
    /// ```rust
    /// use audio_samples_plotting::Regions;
    ///
    /// let speech = Regions::from_sample_ranges("Speech", &[(8000, 24000)], 16000.0)?;
    /// assert_eq!(speech.spans(), &[(0.5, 1.5)]);
    /// # Ok::<(), audio_samples::AudioSampleError>(())
    /// ```
    pub fn from_sample_ranges(
        name: impl Into<String>,
        ranges: &[(usize, usize)],
        sample_rate_hz: f64,
    ) -> AudioSampleResult<Self> {
        check_sample_rate(sample_rate_hz)?;
        let spans = ranges
            .iter()
            .map(|&(s, e)| (s as f64 / sample_rate_hz, e as f64 / sample_rate_hz))
            .collect();
        Self::new(name, spans)
    }

    /// Sets the fill colour, any CSS colour. It is drawn with the opacity.
    #[must_use]
    pub fn color(mut self, color: impl Into<String>) -> Self {
        self.color = Some(color.into());
        self
    }

    /// Sets the fill opacity, from 0 (invisible) to 1. Default 0.25.
    #[must_use]
    pub const fn opacity(mut self, opacity: f64) -> Self {
        self.opacity = opacity.clamp(0.0, 1.0);
        self
    }

    /// The legend name.
    #[must_use]
    pub fn legend_name(&self) -> &str {
        &self.name
    }

    /// The spans in seconds.
    #[must_use]
    pub fn spans(&self) -> &[(f64, f64)] {
        &self.spans
    }
}

pub(crate) mod sealed {
    use crate::figure::Figure;

    /// What [`TimeOverlays`](super::TimeOverlays) needs from a plot.
    pub trait OverlayTarget {
        fn overlay_figure(&mut self) -> &mut Figure;
        /// Where a frequency in Hz goes on the main vertical axis, if that axis
        /// shows frequency: the trace value, or with `position` the value for
        /// shapes and annotations (these differ on a log axis).
        fn hertz_to_axis(&self, hz: f64, position: bool) -> Option<f64>;
        /// A colour for plain lines that stands out from the plot background.
        fn line_color(&self) -> &'static str;
        /// The font size of overlay labels.
        fn label_size(&self) -> usize;
    }
}

/// Overlays on a plot whose horizontal axis is time in seconds: implemented by
/// [`WaveformPlot`](crate::WaveformPlot) and
/// [`SpectrogramPlot`](crate::SpectrogramPlot).
///
/// Each method takes the plot and returns it, so calls chain. On plots with one
/// panel per channel, tracks are drawn on the first panel and lines and regions
/// span all panels.
pub trait TimeOverlays: sealed::OverlayTarget + Sized {
    /// Draws a [`Track`].
    #[must_use]
    fn add_track(mut self, track: Track) -> Self {
        let on_frequency_axis = self.hertz_to_axis(1.0, false).is_some();
        let (y_axis, convert) = match (&track.axis, track.hertz) {
            (TrackAxis::Main, true) if on_frequency_axis => ("y".to_owned(), true),
            (TrackAxis::Main, true) => (
                secondary_axis(self.overlay_figure(), "Frequency (Hz)"),
                false,
            ),
            (TrackAxis::Main, false) => ("y".to_owned(), false),
            (TrackAxis::Secondary(title), _) => {
                (secondary_axis(self.overlay_figure(), title), false)
            }
        };
        let values: Vec<f64> = if convert {
            track
                .values
                .iter()
                .map(|v| self.hertz_to_axis(*v, false).unwrap_or(*v))
                .collect()
        } else {
            track.values.clone()
        };
        let mut line = json!({"width": track.width});
        if let Some(color) = &track.color {
            line["color"] = json!(color);
        }
        if track.dashed {
            line["dash"] = json!("dash");
        }
        self.overlay_figure().add_trace(json!({
            "type": "scatter",
            "mode": "lines",
            "name": track.name,
            "x": track.times,
            "y": values,
            "xaxis": "x",
            "yaxis": y_axis,
            "line": line,
            "connectgaps": false,
            "showlegend": true,
        }));
        self
    }

    /// Draws [`Markers`]: one vertical line per time, with optional labels at the top.
    #[must_use]
    fn add_markers(mut self, markers: Markers) -> Self {
        let color = self.line_color();
        let label_size = self.label_size();
        let (shapes, labels) = marker_shapes(&markers, color, label_size);
        let fig = self.overlay_figure();
        for shape in shapes {
            fig.add_shape(shape);
        }
        for label in labels {
            fig.add_annotation(label);
        }
        self
    }

    /// Draws [`Regions`]: one shaded span per region, the full height of the plot.
    #[must_use]
    fn add_regions(mut self, regions: Regions) -> Self {
        for shape in region_shapes(&regions) {
            self.overlay_figure().add_shape(shape);
        }
        self
    }

    /// Draws one vertical line at `time` seconds, with an optional label at its top.
    #[must_use]
    fn add_vline(self, time: f64, label: Option<&str>) -> Self {
        let mut markers = Markers::new(label.unwrap_or("Marker"), vec![time]);
        if let Some(text) = label {
            markers = markers.labels(vec![text.to_owned()]);
        }
        let mut plot = self.add_markers(markers);
        // A single line needs no legend entry; its label names it.
        if let Some(Value::Array(shapes)) = plot.overlay_figure().0["layout"].get_mut("shapes") {
            if let Some(last) = shapes.last_mut() {
                last["showlegend"] = json!(false);
            }
        }
        plot
    }

    /// Draws one horizontal line across the plot at `value`: an amplitude on a
    /// waveform, a frequency in Hz on a spectrogram. The label goes at the right end.
    #[must_use]
    fn add_hline(mut self, value: f64, label: Option<&str>) -> Self {
        let y = self.hertz_to_axis(value, true).unwrap_or(value);
        let color = self.line_color();
        let size = self.label_size();
        let fig = self.overlay_figure();
        fig.add_shape(json!({
            "type": "line",
            "xref": "paper",
            "yref": "y",
            "x0": 0,
            "x1": 1,
            "y0": y,
            "y1": y,
            "line": {"color": color, "width": 1.5, "dash": "dot"},
        }));
        if let Some(text) = label {
            fig.add_annotation(json!({
                "xref": "paper",
                "yref": "y",
                "x": 1,
                "y": y,
                "xanchor": "right",
                "yanchor": "bottom",
                "text": text,
                "showarrow": false,
                "font": {"color": color, "size": size},
            }));
        }
        self
    }

    /// Shades the span from `start` to `end` seconds, with an optional label
    /// at its top.
    #[must_use]
    fn add_region(mut self, start: f64, end: f64, label: Option<&str>) -> Self {
        let color = self.line_color();
        let size = self.label_size();
        let fig = self.overlay_figure();
        fig.add_shape(json!({
            "type": "rect",
            "xref": "x",
            "yref": "paper",
            "x0": start,
            "x1": end,
            "y0": 0,
            "y1": 1,
            "fillcolor": "#888888",
            "opacity": 0.2,
            "line": {"width": 0},
            "layer": "above",
        }));
        if let Some(text) = label {
            fig.add_annotation(label_at(start, text, color, size));
        }
        self
    }
}

/// The shapes of [`Markers`] on the first time axis, one line per time, and their labels.
/// `default_color` is used when the markers have no colour of their own.
pub(crate) fn marker_shapes(
    markers: &Markers,
    default_color: &str,
    label_size: usize,
) -> (Vec<Value>, Vec<Value>) {
    let color = markers.color.as_deref().unwrap_or(default_color);
    let mut shapes = Vec::with_capacity(markers.times.len());
    let mut labels = Vec::new();
    for (i, &t) in markers.times.iter().enumerate() {
        let mut line = json!({"color": color, "width": markers.width});
        if markers.dashed {
            line["dash"] = json!("dash");
        }
        shapes.push(json!({
            "type": "line",
            "xref": "x",
            "yref": "paper",
            "x0": t,
            "x1": t,
            "y0": 0,
            "y1": 1,
            "line": line,
            "name": markers.name,
            "legendgroup": markers.name,
            "showlegend": i == 0,
        }));
        if let Some(text) = markers.label(i) {
            labels.push(label_at(t, &text, color, label_size));
        }
    }
    (shapes, labels)
}

/// The shapes of [`Regions`] on the first time axis: one shaded span per region.
pub(crate) fn region_shapes(regions: &Regions) -> Vec<Value> {
    let color = regions.color.as_deref().unwrap_or("#2ca02c");
    regions
        .spans
        .iter()
        .enumerate()
        .map(|(i, &(start, end))| {
            json!({
                "type": "rect",
                "xref": "x",
                "yref": "paper",
                "x0": start,
                "x1": end,
                "y0": 0,
                "y1": 1,
                "fillcolor": color,
                "opacity": regions.opacity,
                "line": {"width": 0},
                "layer": "above",
                "name": regions.name,
                "legendgroup": regions.name,
                "showlegend": i == 0,
            })
        })
        .collect()
}

/// A label just inside the top of the plot area at time `t`, where it cannot
/// collide with the title.
fn label_at(t: f64, text: &str, color: &str, size: usize) -> Value {
    json!({
        "xref": "x",
        "yref": "paper",
        "x": t,
        "y": 1,
        "xanchor": "left",
        "xshift": 2,
        "yanchor": "top",
        "text": text,
        "showarrow": false,
        "font": {"color": color, "size": size},
    })
}

/// The id of the plot's second vertical axis, created with `title` if it does
/// not exist yet. A heatmap's colour bar moves right to make room for it.
fn secondary_axis(fig: &mut Figure, title: &str) -> String {
    if let Some(id) = fig.layout()["meta"]["secondary_y"].as_str() {
        let id = id.to_owned();
        let axis = fig.axis_mut(&id);
        let existing = axis
            .get("title")
            .and_then(|t| t.get("text"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        if !existing.split(" / ").any(|t| t == title) {
            let joined = if existing.is_empty() {
                title.to_owned()
            } else {
                format!("{existing} / {title}")
            };
            crate::figure::merge(axis, json!({"title": {"text": joined}}));
        }
        return id;
    }
    let id = axis_id('y', fig.last_axis_number('y') + 1);
    fig.set_axis(
        &id,
        json!({
            "title": {"text": title},
            "overlaying": "y",
            "anchor": "x",
            "side": "right",
            "showgrid": false,
            "zeroline": false,
        }),
    );
    object_mut(fig.layout_value_mut(), "meta").insert("secondary_y".into(), json!(id));
    // Colour bars sit just right of the plot by default, where the new axis goes.
    for trace in fig.traces_mut() {
        if trace["type"] == "heatmap" && trace.get("coloraxis").is_none() {
            trace["colorbar"]["x"] = json!(1.12);
        }
    }
    if fig.layout().get("coloraxis").is_some() {
        fig.set_layout(json!({"coloraxis": {"colorbar": {"x": 1.12}}}));
    }
    id
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_rejects_mismatched_lengths() {
        assert!(Track::new("t", vec![0.0, 1.0], vec![1.0]).is_err());
        assert!(Track::new("t", vec![f64::NAN], vec![1.0]).is_err());
        assert!(Track::new("t", vec![0.0], vec![f64::NAN]).is_ok());
    }

    #[test]
    fn regions_reject_reversed_spans() {
        assert!(Regions::new("r", vec![(1.0, 0.5)]).is_err());
        assert!(Regions::from_sample_ranges("r", &[(0, 10)], 0.0).is_err());
    }

    #[test]
    fn marker_labels() {
        let m = Markers::new("m", vec![0.5, 1.0]).numbered();
        assert_eq!(m.label(1).as_deref(), Some("2"));
        let m = Markers::new("m", vec![0.5]).labelled_with_times();
        assert_eq!(m.label(0).as_deref(), Some("0.500 s"));
        let m = Markers::new("m", vec![0.5, 1.0]).labels(vec!["a".into()]);
        assert_eq!(m.label(1), None);
    }
}
