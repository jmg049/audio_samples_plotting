//! The processing chain of the live examples, also used by the window tests.
//!
//! - [`test_signal`]: a buzzy tone with noise, so filter changes are easy to see and hear.
//! - [`FilterChain`]: a Butterworth filter, a gain and a bypass switch whose settings can
//!   change while audio runs, without clicks.
//! - [`PacedSink`]: stands in for a sound card when there is none, by taking audio no
//!   faster than real time.
//!
//! The filter design and the filtering come from `audio_samples`.

#![allow(dead_code)]

use std::num::NonZeroU32;
use std::time::{Duration, Instant};

use audio_samples::operations::types::IirFilterDesign;
use audio_samples::{AudioSampleResult, AudioSamples, MultiChannelSosFilter, nzu};

/// Samples of input history used to warm up a newly designed filter.
const WARM_UP: usize = 2048;

/// A 110 Hz sawtooth made of 40 harmonics, with a little white noise, at half scale.
///
/// Returns a function for `audio_samples_streaming::Generator::new` on mono audio at
/// `rate` Hz.
pub fn test_signal(rate: u32) -> impl FnMut(u64, usize, &mut [f32]) + Send + 'static {
    let rate = f64::from(rate);
    let mut noise_state: u32 = 0x1234_5678;
    move |first, _channels, samples: &mut [f32]| {
        for (i, s) in samples.iter_mut().enumerate() {
            let t = (first + i as u64) as f64 / rate;
            let mut v = 0.0;
            for k in 1..=40 {
                let f = 110.0 * f64::from(k);
                if f >= rate / 2.0 {
                    break;
                }
                v += (std::f64::consts::TAU * f * t).sin() / f64::from(k);
            }
            // xorshift noise, from -1 to 1
            noise_state ^= noise_state << 13;
            noise_state ^= noise_state >> 17;
            noise_state ^= noise_state << 5;
            let noise = f64::from(noise_state) / f64::from(u32::MAX) * 2.0 - 1.0;
            *s = (0.3 * v + 0.05 * noise) as f32;
        }
    }
}

/// The settings of a [`FilterChain`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    /// Cutoff frequency in Hz.
    pub cutoff: f64,
    /// Filter order: 2, 4 or 8.
    pub order: usize,
    /// Low-pass when true, high-pass when false.
    pub lowpass: bool,
    /// Output gain in dB.
    pub gain_db: f64,
    /// Pass the input through unfiltered.
    pub bypass: bool,
}

impl Settings {
    fn design(&self) -> IirFilterDesign {
        let order = std::num::NonZeroUsize::new(self.order.max(1)).unwrap_or(nzu!(2));
        if self.lowpass {
            IirFilterDesign::butterworth_lowpass(order, self.cutoff)
        } else {
            IirFilterDesign::butterworth_highpass(order, self.cutoff)
        }
    }

    fn same_filter(&self, other: &Self) -> bool {
        self.cutoff == other.cutoff && self.order == other.order && self.lowpass == other.lowpass
    }
}

/// A mono filter, gain and bypass switch for audio in chunks.
///
/// When the filter settings change, a new filter is designed, warmed up on the last 2048
/// input samples so it starts from the state the signal would have given it, and faded in
/// over one chunk while the old one fades out. Gain and bypass move smoothly, about 5 ms
/// to settle. Only designing a new filter allocates; steady running does not.
pub struct FilterChain {
    rate: f64,
    settings: Settings,
    filter: MultiChannelSosFilter,
    old: Option<MultiChannelSosFilter>,
    history: Vec<f32>,
    history_at: usize,
    warm: AudioSamples<'static, f32>,
    dry: Vec<f32>,
    old_out: AudioSamples<'static, f32>,
    gain: f64,
    wet: f64,
    smoothing: f64,
    /// A fixed high-pass at 4 kHz used only to measure the output's high band.
    meter: MultiChannelSosFilter,
    meter_buf: AudioSamples<'static, f32>,
    high_band: f64,
}

impl FilterChain {
    /// A chain for mono audio at `rate` Hz in chunks of up to `chunk` frames.
    pub fn new(rate: NonZeroU32, chunk: usize, settings: Settings) -> AudioSampleResult<Self> {
        let rate_hz = f64::from(rate.get());
        let channels = audio_samples::channels!(1);
        let filter = MultiChannelSosFilter::from_design(&settings.design(), rate_hz, channels)?;
        let meter_design =
            IirFilterDesign::butterworth_highpass(nzu!(4), 4_000.0_f64.min(rate_hz * 0.4));
        let meter = MultiChannelSosFilter::from_design(&meter_design, rate_hz, channels)?;
        let silent =
            |n: usize| AudioSamples::new_mono(ndarray::Array1::<f32>::zeros(n.max(1)), rate);
        Ok(Self {
            rate: rate_hz,
            settings,
            filter,
            old: None,
            history: vec![0.0; WARM_UP],
            history_at: 0,
            warm: silent(WARM_UP)?,
            dry: vec![0.0; chunk],
            old_out: silent(chunk)?,
            gain: db_to_gain(settings.gain_db),
            wet: if settings.bypass { 0.0 } else { 1.0 },
            smoothing: (-1.0 / (0.005 * rate_hz / 5.0)).exp(),
            meter,
            meter_buf: silent(chunk)?,
            high_band: 0.0,
        })
    }

    /// The settings in use.
    pub fn settings(&self) -> Settings {
        self.settings
    }

    /// The RMS of the output above 4 kHz, smoothed over about a quarter of a second, in
    /// dBFS.
    pub fn high_band_db(&self) -> f64 {
        20.0 * self.high_band.sqrt().max(1e-10).log10()
    }

    /// Changes the settings. A new cutoff, order or type designs a new filter and fades to
    /// it over the next chunk; a cutoff the design rejects keeps the old filter.
    pub fn set(&mut self, settings: Settings) {
        let nyquist_safe = settings.cutoff.clamp(10.0, self.rate * 0.45);
        let settings = Settings {
            cutoff: nyquist_safe,
            ..settings
        };
        if !settings.same_filter(&self.settings) {
            if let Ok(mut new) = MultiChannelSosFilter::from_design(
                &settings.design(),
                self.rate,
                audio_samples::channels!(1),
            ) {
                self.warm_up(&mut new);
                self.old = Some(std::mem::replace(&mut self.filter, new));
            } else {
                return;
            }
        }
        self.settings = settings;
    }

    /// Runs the last input samples through `filter`, oldest first, so its state matches
    /// the signal.
    fn warm_up(&mut self, filter: &mut MultiChannelSosFilter) {
        if let Some(buf) = self.warm.as_slice_mut() {
            let (newer, older) = self.history.split_at(self.history_at);
            for (dst, &src) in buf.iter_mut().zip(older.iter().chain(newer)) {
                *dst = src;
            }
        }
        let _ = filter.process_in_place(&mut self.warm);
    }

    /// Processes `chunk` in place. Chunks longer than the size given to [`new`](Self::new)
    /// are an error.
    pub fn process(&mut self, chunk: &mut AudioSamples<'static, f32>) -> AudioSampleResult<()> {
        let n = chunk.samples_per_channel().get();
        let Some(samples) = chunk.as_slice_mut() else {
            return Err(
                audio_samples::ParameterError::invalid_value("chunk", "not contiguous").into(),
            );
        };
        if n > self.dry.len() {
            return Err(audio_samples::ParameterError::invalid_value(
                "chunk",
                "longer than the chain was made for",
            )
            .into());
        }
        // Keep the dry input for bypass and for warming up later filters.
        self.dry[..n].copy_from_slice(samples);
        for &s in samples.iter() {
            self.history[self.history_at] = s;
            self.history_at = (self.history_at + 1) % self.history.len();
        }

        // The old filter, if fading out, runs on its own copy of the input.
        let fading = if let Some(old) = &mut self.old {
            if let Some(out) = self.old_out.as_slice_mut() {
                out[..n].copy_from_slice(&self.dry[..n]);
                out[n..].fill(0.0);
            }
            old.process_in_place(&mut self.old_out)?;
            true
        } else {
            false
        };
        self.filter.process_in_place(chunk)?;

        let Some(samples) = chunk.as_slice_mut() else {
            return Ok(());
        };
        let old_out = self.old_out.as_slice();
        let target_gain = db_to_gain(self.settings.gain_db);
        let target_wet = if self.settings.bypass { 0.0 } else { 1.0 };
        let a = self.smoothing;
        for (i, s) in samples.iter_mut().enumerate() {
            let mut filtered = f64::from(*s);
            if fading {
                let fade_in = (i + 1) as f64 / n as f64;
                let old = old_out.map_or(0.0, |o| f64::from(o[i]));
                filtered = fade_in * filtered + (1.0 - fade_in) * old;
            }
            self.gain = a * self.gain + (1.0 - a) * target_gain;
            self.wet = a * self.wet + (1.0 - a) * target_wet;
            let dry = f64::from(self.dry[i]);
            *s = (self.gain * (self.wet * filtered + (1.0 - self.wet) * dry)) as f32;
        }
        self.old = None;

        // Measure the high band of the output.
        if let (Some(m), Some(out)) = (self.meter_buf.as_slice_mut(), chunk.as_slice()) {
            m[..n].copy_from_slice(out);
            m[n..].fill(0.0);
        }
        self.meter.process_in_place(&mut self.meter_buf)?;
        if let Some(m) = self.meter_buf.as_slice() {
            let power = m[..n]
                .iter()
                .map(|&v| f64::from(v) * f64::from(v))
                .sum::<f64>()
                / n as f64;
            let k = (-(n as f64) / (0.25 * self.rate)).exp();
            self.high_band = k * self.high_band + (1.0 - k) * power;
        }
        Ok(())
    }
}

fn db_to_gain(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

/// A sink that keeps audio at real-time pace and throws it away: each write returns
/// once the audio written so far would have finished playing.
pub struct PacedSink {
    start: Option<Instant>,
    frames: u64,
    rate: f64,
}

impl PacedSink {
    /// A sink for audio at `rate` Hz.
    pub fn new(rate: NonZeroU32) -> Self {
        Self {
            start: None,
            frames: 0,
            rate: f64::from(rate.get()),
        }
    }

    /// Takes `frames` frames, waiting until they are due.
    pub fn write(&mut self, frames: usize) {
        let start = *self.start.get_or_insert_with(Instant::now);
        self.frames += frames as u64;
        let due = start + Duration::from_secs_f64(self.frames as f64 / self.rate);
        let now = Instant::now();
        if due > now {
            std::thread::sleep(due - now);
        }
    }
}
