//! Magnitude spectrum plots: how strong each frequency is over the whole signal.
//!
//! The signal (the average of its channels) is multiplied by a window and
//! transformed with one FFT. By default magnitudes are scaled so that a sine of
//! amplitude `A` reads `A`, or `20·log10(A)` dB, whatever the window and FFT
//! size ([`SpectrumScaling::Amplitude`]). For the frequency response of a filter,
//! plot its impulse response with [`SpectrumScaling::Unscaled`].
//!
//! ```rust
//! use audio_samples::{sample_rate, sine_wave};
//! use audio_samples_plotting::{AudioPlotting, MagnitudeSpectrumParams, PlotUtils};
//! use std::time::Duration;
//!
//! let audio = sine_wave::<f64>(1000.0, Duration::from_millis(500), sample_rate!(16000), 0.5)?;
//! let plot = audio.plot_magnitude_spectrum()?;
//! let peak = plot.figure()["data"][0]["y"]
//!     .as_array()
//!     .into_iter()
//!     .flatten()
//!     .filter_map(|v| v.as_f64()).fold(f64::MIN, f64::max);
//! assert!((peak - 20.0 * 0.5f64.log10()).abs() < 0.5); // about -6 dB
//! # Ok::<(), audio_samples::AudioSampleError>(())
//! ```

use std::num::NonZeroUsize;

use audio_samples::operations::traits::AudioTransforms;
use audio_samples::{AudioSampleResult, AudioSamples, ParameterError, StandardSample};
use serde_json::json;
use spectrograms::WindowType;

use crate::figure::{Figure, impl_plot_utils};
use crate::freq_axis::FreqAxis;
use crate::waveform::channel_samples;
use crate::{PALETTE, PlotParams, plot_params_setters};

/// Parameters of a magnitude spectrum plot.
///
/// ```rust
/// use audio_samples_plotting::MagnitudeSpectrumParams;
///
/// let params = MagnitudeSpectrumParams::db().log_freq(true).freq_range(20.0, 20000.0);
/// assert!(params.log_freq);
/// ```
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct MagnitudeSpectrumParams {
    /// Title, axis labels, fonts, legend and grid.
    pub plot_params: PlotParams,
    /// Decibels (`20·log10` of the scaled magnitude) instead of the magnitude.
    /// Default `true`.
    pub db_scale: bool,
    /// Frequency range to show, `(low, high)` in Hz. Default: 0 Hz to Nyquist.
    pub freq_range: Option<(f64, f64)>,
    /// Window applied to the whole signal before the FFT. Default Hann;
    /// `None` is the same as rectangular.
    pub window_type: Option<WindowType>,
    /// FFT size. Default: the next power of two at or above the signal length.
    /// A size below the signal length is raised to it; the whole signal is
    /// always transformed.
    pub n_fft: Option<NonZeroUsize>,
    /// With `db_scale`, values more than this many dB below the peak are drawn
    /// at that level, so silence does not stretch the axis. Default 120.
    pub top_db: Option<f64>,
    /// A logarithmic frequency axis. The 0 Hz bin is left out. Default `false`.
    pub log_freq: bool,
    /// How magnitudes are scaled. Default [`SpectrumScaling::Amplitude`].
    pub scaling: SpectrumScaling,
}

/// How a magnitude spectrum scales the FFT magnitudes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum SpectrumScaling {
    /// `2·|X[k]| / sum(window)`: a sine of amplitude `A` reads `A`. The default.
    #[default]
    Amplitude,
    /// `|X[k]|` as the FFT gives it. The spectrum of a filter's impulse
    /// response is then the filter's gain, 0 dB where it passes a frequency
    /// unchanged. Use a rectangular window for that.
    Unscaled,
}

plot_params_setters!(MagnitudeSpectrumParams);

impl MagnitudeSpectrumParams {
    /// Decibels with a Hann window. The default.
    #[must_use]
    pub fn db() -> Self {
        Self {
            plot_params: PlotParams::default(),
            db_scale: true,
            freq_range: None,
            window_type: Some(WindowType::Hanning),
            n_fft: None,
            top_db: Some(120.0),
            log_freq: false,
            scaling: SpectrumScaling::Amplitude,
        }
    }

    /// Magnitudes (not decibels) with a Hann window.
    ///
    /// ```rust
    /// # use audio_samples_plotting::MagnitudeSpectrumParams;
    /// assert!(!MagnitudeSpectrumParams::linear().db_scale);
    /// ```
    #[must_use]
    pub fn linear() -> Self {
        Self {
            db_scale: false,
            ..Self::db()
        }
    }

    /// The default parameters, [`db`](Self::db).
    #[must_use]
    pub fn new() -> Self {
        Self::db()
    }

    /// Shows only frequencies from `low` to `high` Hz.
    #[must_use]
    pub const fn freq_range(mut self, low: f64, high: f64) -> Self {
        self.freq_range = Some((low, high));
        self
    }

    /// Sets the window.
    #[must_use]
    pub fn window(mut self, window: WindowType) -> Self {
        self.window_type = Some(window);
        self
    }

    /// Sets the FFT size.
    #[must_use]
    pub const fn n_fft(mut self, n_fft: NonZeroUsize) -> Self {
        self.n_fft = Some(n_fft);
        self
    }

    /// Sets the range below the peak shown in dB.
    #[must_use]
    pub const fn top_db(mut self, top_db: f64) -> Self {
        self.top_db = Some(top_db);
        self
    }

    /// Uses a logarithmic frequency axis.
    #[must_use]
    pub const fn log_freq(mut self, log: bool) -> Self {
        self.log_freq = log;
        self
    }

    /// Sets how magnitudes are scaled.
    #[must_use]
    pub const fn scaling(mut self, scaling: SpectrumScaling) -> Self {
        self.scaling = scaling;
        self
    }
}

impl Default for MagnitudeSpectrumParams {
    #[inline]
    fn default() -> Self {
        Self::db()
    }
}

/// A magnitude spectrum plot. Made by
/// [`AudioPlotting::plot_magnitude_spectrum`](crate::AudioPlotting::plot_magnitude_spectrum).
#[derive(Debug, Clone)]
pub struct MagnitudeSpectrumPlot {
    figure: Figure,
}

impl_plot_utils!(MagnitudeSpectrumPlot);

/// One FFT of the channel average of `audio`, multiplied by `window`.
///
/// Returns the bin frequencies in Hz, the complex bins (0 Hz to Nyquist) and
/// the sum of the window, which scales magnitudes to amplitudes.
pub(crate) fn whole_signal_fft<T: StandardSample>(
    audio: &AudioSamples<'_, T>,
    n_fft: Option<NonZeroUsize>,
    window: WindowType,
) -> AudioSampleResult<(Vec<f64>, Vec<spectrograms::Complex<f64>>, f64)> {
    let channels = channel_samples(audio);
    let len = channels[0].len();
    let mut samples: Vec<f64> = (0..len)
        .map(|i| channels.iter().map(|c| c[i]).sum::<f64>() / channels.len() as f64)
        .collect();
    let len_nz = NonZeroUsize::new(len).ok_or_else(|| {
        audio_samples::AudioSampleError::Parameter(ParameterError::invalid_value(
            "audio",
            "the audio has no samples",
        ))
    })?;
    let coefficients: Vec<f64> = spectrograms::try_make_window::<f64>(window, len_nz)?.to_vec();
    for (s, w) in samples.iter_mut().zip(&coefficients) {
        *s *= w;
    }
    let window_sum: f64 = coefficients.iter().sum();

    let n_fft = n_fft
        .unwrap_or_else(|| len_nz.checked_next_power_of_two().unwrap_or(len_nz))
        .max(len_nz);
    let windowed = AudioSamples::new_mono(ndarray::Array1::from_vec(samples), audio.sample_rate())?;
    let bins = windowed.fft(n_fft)?.row(0).to_vec();
    let spacing = audio.sample_rate_hz() / n_fft.get() as f64;
    let freqs = (0..bins.len()).map(|k| k as f64 * spacing).collect();
    Ok((freqs, bins, window_sum))
}

/// Keeps the points whose frequency lies in `range`, and above 0 Hz if `log`.
pub(crate) fn select_bins(
    freqs: Vec<f64>,
    values: Vec<f64>,
    range: Option<(f64, f64)>,
    log: bool,
) -> AudioSampleResult<(Vec<f64>, Vec<f64>)> {
    let (low, high) = range.unwrap_or((f64::NEG_INFINITY, f64::INFINITY));
    let (f, v): (Vec<f64>, Vec<f64>) = freqs
        .into_iter()
        .zip(values)
        .filter(|(f, _)| *f >= low && *f <= high && (!log || *f > 0.0))
        .unzip();
    if f.is_empty() {
        return Err(ParameterError::invalid_value(
            "freq_range",
            format!("no FFT bin lies between {low} Hz and {high} Hz"),
        )
        .into());
    }
    Ok((f, v))
}

pub(crate) fn create<T: StandardSample>(
    audio: &AudioSamples<'_, T>,
    params: &MagnitudeSpectrumParams,
) -> AudioSampleResult<MagnitudeSpectrumPlot> {
    let window = params
        .window_type
        .clone()
        .unwrap_or(WindowType::Rectangular);
    let (freqs, bins, window_sum) = whole_signal_fft(audio, params.n_fft, window)?;
    let scale = match params.scaling {
        SpectrumScaling::Amplitude => 2.0 / window_sum.max(f64::MIN_POSITIVE),
        SpectrumScaling::Unscaled => 1.0,
    };
    let mut values: Vec<f64> = bins.iter().map(|c| c.norm() * scale).collect();
    if params.db_scale {
        values = values.iter().map(|a| 20.0 * a.max(1e-12).log10()).collect();
        if let Some(top_db) = params.top_db {
            let peak = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let floor = peak - top_db.abs();
            values.iter_mut().for_each(|v| *v = v.max(floor));
        }
    }
    let (freqs, values) = select_bins(freqs, values, params.freq_range, params.log_freq)?;
    let x_title = params
        .plot_params
        .x_label
        .clone()
        .unwrap_or_else(|| "Frequency (Hz)".to_owned());

    let mut x_axis = json!({"title": {"text": x_title}});
    if params.log_freq {
        let low = freqs.first().copied().unwrap_or(1.0);
        let high = freqs.last().copied().unwrap_or(1.0);
        x_axis = FreqAxis::Log.layout(low, high);
        x_axis["title"] = json!({"text": x_title});
    }

    let mut figure = Figure::new();
    figure.add_trace(json!({
        "type": "scatter",
        "mode": "lines",
        "name": "Magnitude",
        "x": freqs,
        "y": values,
        "line": {"color": PALETTE[0], "width": 1.2},
        "hovertemplate": "%{x:.1f} Hz<br>%{y:.2f}<extra></extra>",
        "meta": {"role": "plot"},
    }));
    let y_title = params.plot_params.y_label.clone().unwrap_or_else(|| {
        if params.db_scale {
            "Magnitude (dB)".to_owned()
        } else {
            "Magnitude".to_owned()
        }
    });
    figure.set_axis("x", x_axis);
    figure.set_axis("y", json!({"title": {"text": y_title}}));
    figure.apply_params(&params.plot_params);
    Ok(MagnitudeSpectrumPlot { figure })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AudioPlotting, PlotUtils};
    use audio_samples::sample_rate;
    use audio_samples::utils::generation::sine_wave;
    use std::time::Duration;

    fn xy(plot: &MagnitudeSpectrumPlot) -> (Vec<f64>, Vec<f64>) {
        let get = |k: &str| -> Vec<f64> {
            plot.figure()["data"][0][k]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_f64().unwrap())
                .collect()
        };
        (get("x"), get("y"))
    }

    /// With `n_fft` smaller than the signal, the FFT uses the signal length,
    /// and so does the frequency axis.
    #[test]
    fn axis_uses_computed_fft_length() {
        // 2000 samples at 8 kHz; 1 kHz sits exactly on bin 250 of a 2000-point DFT.
        let audio =
            sine_wave::<f64>(1000.0, Duration::from_millis(250), sample_rate!(8000), 0.5).unwrap();
        let params = MagnitudeSpectrumParams::linear().n_fft(audio_samples::nzu!(1024));
        let (xs, ys) = xy(&audio.plot_magnitude_spectrum_with(&params).unwrap());
        let peak = ys
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;
        assert!((xs[peak] - 1000.0).abs() < 1e-6, "peak at {} Hz", xs[peak]);
        assert!((xs.last().unwrap() - 4000.0).abs() < 1e-6);
        // Amplitude scaling: the peak reads the sine's amplitude.
        assert!((ys[peak] - 0.5).abs() < 0.01, "peak {}", ys[peak]);
    }

    #[test]
    fn db_floor_is_relative_to_the_peak() {
        let audio =
            sine_wave::<f64>(1000.0, Duration::from_millis(250), sample_rate!(8000), 0.5).unwrap();
        let (_, ys) = xy(&audio
            .plot_magnitude_spectrum_with(&MagnitudeSpectrumParams::db().top_db(60.0))
            .unwrap());
        let peak = ys.iter().copied().fold(f64::MIN, f64::max);
        let low = ys.iter().copied().fold(f64::MAX, f64::min);
        assert!(peak - low <= 60.0 + 1e-9);
    }

    #[test]
    fn log_axis_drops_zero_hertz_and_empty_ranges_fail() {
        let audio =
            sine_wave::<f64>(1000.0, Duration::from_millis(250), sample_rate!(8000), 0.5).unwrap();
        let plot = audio
            .plot_magnitude_spectrum_with(&MagnitudeSpectrumParams::db().log_freq(true))
            .unwrap();
        let (xs, _) = xy(&plot);
        assert!(xs[0] > 0.0);
        assert_eq!(plot.figure()["layout"]["xaxis"]["type"], "log");
        let empty = MagnitudeSpectrumParams::db().freq_range(5000.0, 6000.0);
        assert!(audio.plot_magnitude_spectrum_with(&empty).is_err());
    }
}
