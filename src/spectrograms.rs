//! Spectrogram plots: time across, frequency up, level as colour.
//!
//! The frequency axis is linear, logarithmic, mel or gammatone, and the values
//! are magnitude, power or decibels ([`SpectrogramType`]). The axis matches the
//! scale: mel bands are evenly spaced on a mel axis, log and gammatone bins on a
//! log axis, both labelled in Hz. A linear axis is in kHz when it reaches above 1 kHz.
//!
//! ```rust
//! use audio_samples::{nzu, sample_rate, sine_wave};
//! use audio_samples_plotting::{AudioPlotting, PlotUtils, SpectrogramPlotParams, TimeOverlays, Track};
//! use std::time::Duration;
//!
//! let audio = sine_wave::<f64>(1000.0, Duration::from_millis(500), sample_rate!(16000), 0.5)?;
//! let params = SpectrogramPlotParams::linear_db().title("1 kHz tone").freq_range(0.0, 4000.0);
//! let plot = audio
//!     .plot_spectrogram_with(&params)?
//!     .add_track(Track::spectral_centroid(&audio, nzu!(1024), nzu!(256)))
//!     .add_hline(1000.0, Some("1 kHz"));
//!
//! // The axis is in kHz, so the track is too.
//! let centroid = plot.figure()["data"][1]["y"][0].as_f64().unwrap_or(f64::NAN);
//! assert!((centroid - 1.0).abs() < 0.1);
//! # Ok::<(), audio_samples::AudioSampleError>(())
//! ```
//!
//! Spectrograms take the overlays of [`TimeOverlays`].

use core::num::NonZeroUsize;

use serde_json::{Value, json};
use spectrograms::{GammatoneParams, LogHzParams, LogParams, MelParams, SpectrogramParams};

use audio_samples::{AudioSampleResult, AudioSamples, AudioTransforms, StandardSample, nzu};

use crate::figure::{Figure, axis_id, impl_plot_utils};
use crate::freq_axis::FreqAxis;
use crate::overlays::{TimeOverlays, sealed::OverlayTarget};
use crate::waveform::panel_domain;
use crate::{
    ChannelManagementStrategy, Colormap, Layout, PlotParams, check_separate_channels,
    plot_params_setters,
};

/// Padding added on each side of an automatically found frequency range, as a
/// fraction of that range.
const DEFAULT_FREQ_PADDING: f64 = 0.4;

/// A spectrogram plot. Made by
/// [`AudioPlotting::plot_spectrogram`](crate::AudioPlotting::plot_spectrogram).
///
/// Output it with [`PlotUtils`](crate::PlotUtils) and draw on it with
/// [`TimeOverlays`]. Overlay frequencies are given in Hz
/// and converted to the axis unit.
#[derive(Debug, Clone)]
pub struct SpectrogramPlot {
    figure: Figure,
    axis: FreqAxis,
    label_size: usize,
}

impl_plot_utils!(SpectrogramPlot);

impl OverlayTarget for SpectrogramPlot {
    fn overlay_figure(&mut self) -> &mut Figure {
        &mut self.figure
    }

    fn hertz_to_axis(&self, hz: f64, position: bool) -> Option<f64> {
        Some(if position {
            self.axis.position(hz)
        } else {
            self.axis.data(hz)
        })
    }

    fn line_color(&self) -> &'static str {
        "white"
    }

    fn label_size(&self) -> usize {
        self.label_size
    }
}

impl TimeOverlays for SpectrogramPlot {}

impl SpectrogramPlot {
    /// Whether the frequency axis is linear and in kHz. Mel, log and
    /// gammatone axes are labelled in Hz.
    #[must_use]
    pub fn frequency_in_khz(&self) -> bool {
        self.axis.unit() == "kHz"
    }
}

/// Parameters of a spectrogram plot.
///
/// Start from a preset ([`mel_db`](Self::mel_db), the default,
/// [`linear_db`](Self::linear_db) or [`linear_magnitude`](Self::linear_magnitude))
/// and change what you need:
///
/// ```rust
/// use audio_samples_plotting::{Colormap, SpectrogramPlotParams};
///
/// let params = SpectrogramPlotParams::linear_db()
///     .title("Speech")
///     .colormap(Colormap::Magma)
///     .freq_range(0.0, 4000.0);
/// assert_eq!(params.freq_range, Some((0.0, 4000.0)));
/// ```
///
/// The STFT presets use a 2048-sample Hann window with a 512-sample hop,
/// centred frames, and the signal's own sample rate.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct SpectrogramPlotParams {
    /// Title, axis labels, fonts, legend and grid.
    pub plot_params: PlotParams,
    /// How to show more than one channel. Default `None`: one panel per channel.
    /// [`Overlap`](ChannelManagementStrategy::Overlap) is not supported.
    pub ch_mgmt_strategy: Option<ChannelManagementStrategy>,
    /// Frequency scale and value type.
    pub spectrogram_type: SpectrogramType,
    /// STFT window, FFT size and hop. Its sample rate is replaced by the
    /// signal's. Must be `Some`.
    pub stft_params: Option<SpectrogramParams>,
    /// Colour scale. Default: [`Colormap::Viridis`].
    pub colormap: Option<Colormap>,
    /// Colour bar title. Default: chosen by the value type, such as "Power (dB)".
    pub colorbar_label: Option<String>,
    /// Frequency range to show, `(low, high)` in Hz. Default: found from the
    /// signal when `auto_zoom_freq` is on, otherwise the full range.
    pub freq_range: Option<(f64, f64)>,
    /// Time range to show, `(start, end)` in seconds. Default: the whole signal.
    pub time_range: Option<(f64, f64)>,
    /// Without a `freq_range`, show only the band that holds the signal's energy
    /// (bins with more than 0.1% of the total), plus padding.
    pub auto_zoom_freq: bool,
    /// Padding on each side of the automatic range, as a fraction of it.
    /// Default 0.4.
    pub freq_range_padding: Option<f64>,
    /// Blends between neighbouring values instead of drawing each as a block. Default
    /// `false`.
    pub smooth: bool,
}

plot_params_setters!(SpectrogramPlotParams);

/// The STFT of the presets: 2048-sample Hann window, 512-sample hop, centred frames.
fn preset_stft() -> SpectrogramParams {
    stft(nzu!(2048), nzu!(512))
}

/// An STFT with a Hann window and centred frames. `hop` is at most `n_fft`.
fn stft(n_fft: NonZeroUsize, hop: NonZeroUsize) -> SpectrogramParams {
    // SAFETY: sample_rate, n_fft and hop_size, the fields `build_unchecked`
    // needs, are all set, and the hop is not longer than the window.
    unsafe {
        SpectrogramParams::builder()
            .sample_rate(44100.0)
            .n_fft(n_fft)
            .hop_size(hop.min(n_fft))
            .window(spectrograms::WindowType::Hanning)
            .centre(true)
            .build_unchecked()
    }
}

/// The decibel conversion of the presets: an absolute floor of -80 dB.
fn preset_db() -> LogParams {
    // SAFETY: -80.0 is finite.
    #[allow(unused_unsafe)]
    unsafe {
        LogParams::new_unchecked(-80.0)
    }
}

impl SpectrogramPlotParams {
    fn preset(spectrogram_type: SpectrogramType) -> Self {
        Self {
            plot_params: PlotParams::default(),
            ch_mgmt_strategy: None,
            spectrogram_type,
            stft_params: Some(preset_stft()),
            colormap: None,
            colorbar_label: None,
            freq_range: None,
            time_range: None,
            auto_zoom_freq: true,
            freq_range_padding: None,
            smooth: false,
        }
    }

    /// A mel spectrogram in decibels: 128 mel bands from 0 to 8000 Hz, power
    /// in dB with an absolute floor of -80 dB (dB re 1, not relative to the
    /// peak). The default. The 8000 Hz top needs a sample rate of at least 16 kHz.
    ///
    /// ```rust
    /// # use audio_samples_plotting::{SpectrogramPlotParams, SpectrogramType};
    /// let params = SpectrogramPlotParams::mel_db();
    /// assert!(matches!(params.spectrogram_type, SpectrogramType::MelDb { .. }));
    /// ```
    #[must_use]
    pub fn mel_db() -> Self {
        // SAFETY: 128 bands over 0..8000 Hz are valid mel parameters.
        let mel_params = unsafe { MelParams::new_unchecked(nzu!(128), 0.0, 8000.0) };
        Self::preset(SpectrogramType::MelDb {
            mel_params,
            db_params: preset_db(),
        })
    }

    /// A linear-frequency spectrogram in decibels, with an absolute floor of -80 dB.
    #[must_use]
    pub fn linear_db() -> Self {
        Self::preset(SpectrogramType::LinearDb {
            db_params: preset_db(),
        })
    }

    /// A linear-frequency spectrogram of magnitudes.
    ///
    /// ```rust
    /// # use audio_samples_plotting::{SpectrogramPlotParams, SpectrogramType};
    /// let params = SpectrogramPlotParams::linear_magnitude();
    /// assert!(matches!(params.spectrogram_type, SpectrogramType::LinearMagnitude));
    /// ```
    #[must_use]
    pub fn linear_magnitude() -> Self {
        Self::preset(SpectrogramType::LinearMagnitude)
    }

    /// The default parameters, [`mel_db`](Self::mel_db).
    #[must_use]
    pub fn new() -> Self {
        Self::mel_db()
    }

    /// Sets how to show more than one channel.
    #[must_use]
    pub const fn channels(mut self, strategy: ChannelManagementStrategy) -> Self {
        self.ch_mgmt_strategy = Some(strategy);
        self
    }

    /// Sets the frequency scale and value type.
    #[must_use]
    pub fn spectrogram_type(mut self, spectrogram_type: SpectrogramType) -> Self {
        self.spectrogram_type = spectrogram_type;
        self
    }

    /// Sets the STFT window, FFT size and hop.
    #[must_use]
    pub fn stft_params(mut self, stft_params: SpectrogramParams) -> Self {
        self.stft_params = Some(stft_params);
        self
    }

    /// Sets the STFT to a Hann window of `n_fft` samples that moves `hop` samples at a
    /// time. A longer window separates close frequencies, a shorter hop follows fast
    /// changes. A hop longer than the window is cut to its length. Default: 2048 and 512.
    #[must_use]
    pub fn fft(self, n_fft: NonZeroUsize, hop: NonZeroUsize) -> Self {
        self.stft_params(stft(n_fft, hop))
    }

    /// Blends between neighbouring values instead of drawing each as a block.
    #[must_use]
    pub const fn smooth(mut self, smooth: bool) -> Self {
        self.smooth = smooth;
        self
    }

    /// Sets the colour scale.
    #[must_use]
    pub const fn colormap(mut self, colormap: Colormap) -> Self {
        self.colormap = Some(colormap);
        self
    }

    /// Sets the colour bar title.
    #[must_use]
    pub fn colorbar_label(mut self, label: impl Into<String>) -> Self {
        self.colorbar_label = Some(label.into());
        self
    }

    /// Shows only frequencies from `low` to `high` Hz.
    #[must_use]
    pub const fn freq_range(mut self, low: f64, high: f64) -> Self {
        self.freq_range = Some((low, high));
        self
    }

    /// Shows only times from `start` to `end` seconds.
    #[must_use]
    pub const fn time_range(mut self, start: f64, end: f64) -> Self {
        self.time_range = Some((start, end));
        self
    }

    /// Turns the automatic frequency range on or off.
    #[must_use]
    pub const fn auto_zoom_freq(mut self, on: bool) -> Self {
        self.auto_zoom_freq = on;
        self
    }

    /// Sets the padding around the automatic frequency range, as a fraction of it.
    #[must_use]
    pub const fn freq_range_padding(mut self, fraction: f64) -> Self {
        self.freq_range_padding = Some(fraction);
        self
    }
}

impl Default for SpectrogramPlotParams {
    #[inline]
    fn default() -> Self {
        Self::mel_db()
    }
}

/// The frequency scale and the value type of a spectrogram.
///
/// The frequency scale is linear, logarithmic, mel or gammatone. The values are
/// magnitude, power (magnitude squared) or power in decibels. Each variant uses
/// the matching method of [`audio_samples::AudioTransforms`].
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum SpectrogramType {
    /// Linear-frequency STFT with magnitude values (non-negative real amplitudes).
    LinearMagnitude,
    /// Linear-frequency STFT with power values (magnitude squared).
    LinearPower,
    /// Linear-frequency STFT in decibels, 10·log10(max(|X|², 10^(floor_db/10))) re 1.
    /// `db_params` sets the absolute floor `floor_db`; it is not a range below the peak.
    LinearDb {
        /// Decibel conversion parameters: the absolute power floor `floor_db`
        /// (dB = 10·log10(max(P, 10^(floor_db/10))) re 1; there is no reference level).
        db_params: LogParams,
    },
    /// Logarithmic-frequency STFT with magnitude values.
    /// `loghz_params` controls the number of bins and frequency range for log scaling.
    LogFreqMagnitude {
        /// Logarithmic frequency scale parameters (bin count, range).
        loghz_params: LogHzParams,
    },
    /// Logarithmic-frequency STFT with power values.
    /// `loghz_params` controls the number of bins and frequency range for log scaling.
    LogFreqPower {
        /// Logarithmic frequency scale parameters (bin count, range).
        loghz_params: LogHzParams,
    },
    /// Logarithmic-frequency STFT with power in decibels (10·log10 of power, absolute floor).
    /// `loghz_params` controls frequency binning, `db_params` controls dB conversion.
    LogFreqDb {
        /// Logarithmic frequency scale parameters (bin count, range).
        loghz_params: LogHzParams,
        /// Decibel conversion parameters: the absolute power floor `floor_db`
        /// (dB = 10·log10(max(P, 10^(floor_db/10))) re 1; there is no reference level).
        db_params: LogParams,
    },
    /// Mel-scaled STFT with magnitude values.
    /// `mel_params` controls the number of mel bands and frequency range.
    MelMagnitude {
        /// Mel-scale parameters (number of bands, frequency range).
        mel_params: MelParams,
    },
    /// Mel-scaled STFT with power values.
    /// `mel_params` controls the number of mel bands and frequency range.
    MelPower {
        /// Mel-scale parameters (number of bands, frequency range).
        mel_params: MelParams,
    },
    /// Mel-scaled STFT with power in decibels (10·log10 of power, absolute floor).
    /// `mel_params` controls mel binning, `db_params` controls dB conversion.
    /// This is the default spectrogram type.
    MelDb {
        /// Mel-scale parameters (number of bands, frequency range).
        mel_params: MelParams,
        /// Decibel conversion parameters: the absolute power floor `floor_db`
        /// (dB = 10·log10(max(P, 10^(floor_db/10))) re 1; there is no reference level).
        db_params: LogParams,
    },
    /// Gammatone filterbank with magnitude values.
    /// `gammatone_params` controls the number of filters, frequency range, and filter shape.
    Gammatone {
        /// Gammatone filterbank parameters (filter count, range, shape).
        gammatone_params: GammatoneParams,
    },
    /// Gammatone filterbank with power values.
    /// `gammatone_params` controls the number of filters, frequency range, and filter shape.
    GammatonePower {
        /// Gammatone filterbank parameters (filter count, range, shape).
        gammatone_params: GammatoneParams,
    },
    /// Gammatone filterbank with power in decibels (10·log10 of power, absolute floor).
    /// `gammatone_params` controls filterbank design, `db_params` controls dB conversion.
    GammatoneDb {
        /// Gammatone filterbank parameters (filter count, range, shape).
        gammatone_params: GammatoneParams,
        /// Decibel conversion parameters: the absolute power floor `floor_db`
        /// (dB = 10·log10(max(P, 10^(floor_db/10))) re 1; there is no reference level).
        db_params: LogParams,
    },
}

impl SpectrogramType {
    /// The axis for the frequency scale, given the highest bin in Hz.
    fn freq_axis(&self, top_hz: f64) -> FreqAxis {
        match self {
            Self::MelMagnitude { .. } | Self::MelPower { .. } | Self::MelDb { .. } => FreqAxis::Mel,
            Self::LogFreqMagnitude { .. }
            | Self::LogFreqPower { .. }
            | Self::LogFreqDb { .. }
            | Self::Gammatone { .. }
            | Self::GammatonePower { .. }
            | Self::GammatoneDb { .. } => FreqAxis::Log,
            Self::LinearMagnitude | Self::LinearPower | Self::LinearDb { .. } => FreqAxis::Linear {
                scale: if top_hz > 1000.0 { 0.001 } else { 1.0 },
            },
        }
    }

    /// The colour bar title for the value type.
    fn value_label(&self) -> &'static str {
        match self {
            Self::LinearMagnitude
            | Self::LogFreqMagnitude { .. }
            | Self::MelMagnitude { .. }
            | Self::Gammatone { .. } => "Magnitude",
            Self::LinearPower
            | Self::LogFreqPower { .. }
            | Self::MelPower { .. }
            | Self::GammatonePower { .. } => "Power",
            Self::LinearDb { .. }
            | Self::LogFreqDb { .. }
            | Self::MelDb { .. }
            | Self::GammatoneDb { .. } => "Power (dB)",
        }
    }
}

pub(crate) fn create<T: StandardSample>(
    audio: &AudioSamples<'_, T>,
    params: &SpectrogramPlotParams,
) -> AudioSampleResult<SpectrogramPlot> {
    use audio_samples::{
        AudioChannelOps, AudioTypeConversion, operations::types::MonoConversionMethod,
    };

    let strategy = params.ch_mgmt_strategy.unwrap_or_default();
    let n_channels = audio.num_channels().get() as usize;
    check_separate_channels(strategy, n_channels)?;
    if n_channels > 1 && strategy == ChannelManagementStrategy::Overlap {
        return Err(audio_samples::AudioSampleError::Parameter(
            audio_samples::ParameterError::invalid_value(
                "ch_mgmt_strategy",
                "Overlap is not supported for spectrograms; use Average, First, Last or Separate",
            ),
        ));
    }

    // The spectrograms to draw, one per panel.
    let audio = audio.as_f64();
    let mut panels: Vec<SpectrogramData> = Vec::new();
    if n_channels == 1 {
        panels.push(compute_spectrogram_data(&audio, params)?);
    } else {
        match strategy {
            ChannelManagementStrategy::Average => {
                let mono = audio.to_mono(MonoConversionMethod::Average)?;
                panels.push(compute_spectrogram_data(&mono, params)?);
            }
            ChannelManagementStrategy::First => {
                let mono = audio.extract_channel(0)?;
                panels.push(compute_spectrogram_data(&mono, params)?);
            }
            ChannelManagementStrategy::Last => {
                let mono = audio.extract_channel(n_channels - 1)?;
                panels.push(compute_spectrogram_data(&mono, params)?);
            }
            ChannelManagementStrategy::Separate(_) | ChannelManagementStrategy::Overlap => {
                for channel in audio.channels() {
                    panels.push(compute_spectrogram_data(&channel, params)?);
                }
            }
        }
    }

    // Mel bands on a mel axis, log and gammatone bins on a log axis, linear
    // bins on a linear axis in kHz once it reaches above 1 kHz.
    let freqs = &panels[0].freq_axis;
    let top = freqs.iter().copied().fold(0.0, f64::max);
    let bottom = freqs.iter().copied().fold(f64::INFINITY, f64::min);
    let axis = params.spectrogram_type.freq_axis(top);
    let unit = axis.unit();

    let freq_range = match params.freq_range {
        Some(range) => Some(range),
        None if params.auto_zoom_freq => Some(detect_frequency_range(
            &panels[0],
            params.freq_range_padding.unwrap_or(DEFAULT_FREQ_PADDING),
        )),
        None => None,
    };
    let (shown_low, shown_high) = freq_range.unwrap_or((bottom, top));
    // A log axis cannot reach 0 Hz; it starts at the lowest bin above 0.
    let lowest_positive = freqs
        .iter()
        .copied()
        .filter(|f| *f > 0.0)
        .fold(f64::INFINITY, f64::min);
    let freq_range = freq_range.map(|(low, high)| {
        let low = if axis == FreqAxis::Log {
            low.max(lowest_positive)
        } else {
            low
        };
        [axis.position(low), axis.position(high)]
    });

    let mut figure = Figure::new();
    let x_title = params
        .plot_params
        .x_label
        .clone()
        .unwrap_or_else(|| "Time (s)".to_owned());
    let y_title = params
        .plot_params
        .y_label
        .clone()
        .unwrap_or_else(|| format!("Frequency ({unit})"));
    let colorbar_title = params
        .colorbar_label
        .clone()
        .unwrap_or_else(|| params.spectrogram_type.value_label().to_owned());

    // All panels share one colour scale and one colour bar.
    figure.set_layout(json!({
        "coloraxis": {
            "colorscale": params.colormap.unwrap_or_default().plotly_name(),
            "colorbar": {"title": {"text": colorbar_title, "side": "right"}},
        },
    }));

    let count = panels.len();
    let layout = match strategy {
        ChannelManagementStrategy::Separate(layout) if count > 1 => Some(layout),
        _ => None,
    };
    // Plotly's "fast" smoothing is done by the browser while it scales the image, but
    // needs evenly spaced values, which a logarithmic axis does not have.
    let zsmooth = match (params.smooth, axis) {
        (false, _) => Value::Bool(false),
        (true, FreqAxis::Log) => json!("best"),
        (true, _) => json!("fast"),
    };
    for (i, data) in panels.iter().enumerate() {
        let (x, y) = match layout {
            Some(Layout::Horizontal) => (axis_id('x', i + 1), "y".to_owned()),
            Some(Layout::Vertical) => ("x".to_owned(), axis_id('y', i + 1)),
            None => ("x".to_owned(), "y".to_owned()),
        };
        let freqs: Vec<f64> = data.freq_axis.iter().map(|f| axis.data(*f)).collect();
        let hover = if axis == FreqAxis::Mel {
            // The axis values are mels; the hover shows time and level only.
            "%{x:.3f} s<br>%{z:.2f}<extra></extra>".to_owned()
        } else {
            format!("%{{x:.3f}} s<br>%{{y:.3f}} {unit}<br>%{{z:.2f}}<extra></extra>")
        };
        figure.add_trace(json!({
            "type": "heatmap",
            "name": if count > 1 { format!("Channel {}", i + 1) } else { "Spectrogram".to_owned() },
            "x": data.time_axis,
            "y": freqs,
            "z": data.data,
            "coloraxis": "coloraxis",
            "zsmooth": zsmooth,
            "xaxis": x,
            "yaxis": y,
            "hovertemplate": hover,
            "meta": {"role": "plot"},
        }));
    }

    let mut y_axis = axis.layout(shown_low, shown_high);
    if let Some(range) = freq_range {
        y_axis["range"] = json!(range);
    }
    let mut x_axis = json!({});
    if let Some((start, end)) = params.time_range {
        x_axis["range"] = json!([start, end]);
    }

    match layout {
        Some(Layout::Vertical) => {
            for i in 0..count {
                let mut axis = y_axis.clone();
                axis["domain"] = json!(panel_domain(i, count, true));
                axis["anchor"] = json!("x");
                axis["title"] = json!({"text": format!("Ch {}, {unit}", i + 1)});
                figure.set_axis(&axis_id('y', i + 1), axis);
            }
            x_axis["anchor"] = json!(axis_id('y', count));
            x_axis["title"] = json!({"text": x_title});
            figure.set_axis("x", x_axis);
            figure.mark_time_axis("x");
        }
        Some(Layout::Horizontal) => {
            for i in 0..count {
                let id = axis_id('x', i + 1);
                let mut axis = x_axis.clone();
                axis["domain"] = json!(panel_domain(i, count, false));
                axis["anchor"] = json!("y");
                axis["title"] = json!({"text": format!("{x_title}, Ch {}", i + 1)});
                if i > 0 {
                    axis["matches"] = json!("x");
                }
                figure.set_axis(&id, axis);
                figure.mark_time_axis(&id);
            }
            y_axis["title"] = json!({"text": y_title});
            figure.set_axis("y", y_axis);
        }
        None => {
            x_axis["title"] = json!({"text": x_title});
            y_axis["title"] = json!({"text": y_title});
            figure.set_axis("x", x_axis);
            figure.set_axis("y", y_axis);
            figure.mark_time_axis("x");
        }
    }

    figure.apply_params(&params.plot_params);
    // The legend goes above the plot, clear of the colour bar.
    figure.set_layout(json!({"legend": {"orientation": "h", "x": 1, "xanchor": "right", "y": 1.02, "yanchor": "bottom"}}));

    Ok(SpectrogramPlot {
        figure,
        axis,
        label_size: params.plot_params.font_sizes.unwrap_or_default().misc.get(),
    })
}

#[derive(Clone)]
struct SpectrogramData {
    time_axis: Vec<f64>,
    freq_axis: Vec<f64>,
    data: Vec<Vec<f64>>,
}

/// Detect the frequency range containing significant energy
///
/// Returns (min_freq, max_freq) with the specified padding
///
/// # Arguments
/// * `spec_data` - The spectrogram data to analyse
/// * `padding_fraction` - Padding to add on each side (e.g., 0.1 = 10%)
fn detect_frequency_range(spec_data: &SpectrogramData, padding_fraction: f64) -> (f64, f64) {
    let n_freq_bins = spec_data.freq_axis.len();
    let n_time_bins = spec_data.data.first().map_or(0, std::vec::Vec::len);

    if n_freq_bins == 0 || n_time_bins == 0 {
        return (0.0, spec_data.freq_axis.last().copied().unwrap_or(22050.0));
    }

    // Compute total energy per frequency bin (sum across time)
    let mut freq_energy: Vec<f64> = vec![0.0; n_freq_bins];
    for (freq_idx, bin_energy) in freq_energy.iter_mut().enumerate().take(n_freq_bins) {
        for time_idx in 0..n_time_bins {
            let val = spec_data.data[freq_idx][time_idx];
            // For dB values, convert back to linear scale for energy calculation
            let energy = if val < 0.0 {
                // Assume dB scale: dB = 20*log10(amplitude), so amplitude = 10^(dB/20)
                // Energy proportional to amplitude^2 = 10^(dB/10)
                10_f64.powf(val / 10.0)
            } else {
                // Assume linear scale
                val * val
            };
            *bin_energy += energy;
        }
    }

    let total_energy: f64 = freq_energy.iter().sum();
    if total_energy == 0.0 {
        return (0.0, spec_data.freq_axis.last().copied().unwrap_or(22050.0));
    }

    // Find frequency range containing bins with significant energy
    let mut min_freq_idx = 0;
    let mut max_freq_idx = n_freq_bins - 1;

    // Find min frequency (first bin with significant energy)
    for (idx, &energy) in freq_energy.iter().enumerate() {
        if energy > total_energy * 0.001 {
            // More than 0.1% of total energy
            min_freq_idx = idx;
            break;
        }
    }

    // Find max frequency (last bin with significant energy)
    for (idx, &energy) in freq_energy.iter().enumerate().rev() {
        if energy > total_energy * 0.001 {
            max_freq_idx = idx;
            break;
        }
    }

    // Add padding on each side
    let range_size = max_freq_idx.saturating_sub(min_freq_idx);
    let padding = (range_size as f64 * padding_fraction) as usize;
    min_freq_idx = min_freq_idx.saturating_sub(padding);
    max_freq_idx = (max_freq_idx + padding).min(n_freq_bins - 1);

    let min_freq = spec_data.freq_axis[min_freq_idx];
    let max_freq = spec_data.freq_axis[max_freq_idx];

    (min_freq, max_freq)
}

fn compute_spectrogram_data<T>(
    audio: &AudioSamples<'_, T>,
    params: &SpectrogramPlotParams,
) -> AudioSampleResult<SpectrogramData>
where
    T: StandardSample,
{
    let spec_params = params.stft_params.as_ref().ok_or_else(|| {
        audio_samples::AudioSampleError::Parameter(audio_samples::ParameterError::Missing {
            parameter: "stft_params".to_string(),
        })
    })?;
    // The presets store a nominal 44.1 kHz sample rate; the frequency axis, mel/gammatone
    // filterbanks and time axis must use the signal's actual sample rate instead.
    let spec_params = &SpectrogramParams::new(spec_params.stft().clone(), audio.sample_rate_hz())?;

    // Compute the appropriate spectrogram type
    let (time_axis, freq_axis, data_2d) = match &params.spectrogram_type {
        SpectrogramType::LinearMagnitude => {
            let spec = audio.linear_magnitude_spectrogram(spec_params)?;
            extract_spectrogram_data(spec)
        }
        SpectrogramType::LinearPower => {
            let spec = audio.linear_power_spectrogram(spec_params)?;
            extract_spectrogram_data(spec)
        }
        SpectrogramType::LinearDb { db_params } => {
            let spec = audio.linear_db_spectrogram(spec_params, db_params)?;
            extract_spectrogram_data(spec)
        }
        SpectrogramType::LogFreqMagnitude { loghz_params } => {
            let spec = audio.loghz_magnitude_spectrogram(spec_params, loghz_params)?;
            extract_spectrogram_data(spec)
        }
        SpectrogramType::LogFreqPower { loghz_params } => {
            let spec = audio.loghz_power_spectrogram(spec_params, loghz_params)?;
            extract_spectrogram_data(spec)
        }
        SpectrogramType::LogFreqDb {
            loghz_params,
            db_params,
        } => {
            let spec = audio.loghz_db_spectrogram(spec_params, loghz_params, db_params)?;
            extract_spectrogram_data(spec)
        }
        SpectrogramType::MelMagnitude { mel_params } => {
            let spec = audio.mel_mag_spectrogram(spec_params, mel_params)?;
            extract_spectrogram_data(spec)
        }
        SpectrogramType::MelPower { mel_params } => {
            let spec = audio.mel_power_spectrogram(spec_params, mel_params)?;
            extract_spectrogram_data(spec)
        }
        SpectrogramType::MelDb {
            mel_params,
            db_params,
        } => {
            let spec = audio.mel_db_spectrogram(spec_params, mel_params, db_params)?;
            extract_spectrogram_data(spec)
        }
        SpectrogramType::Gammatone { gammatone_params } => {
            let spec = audio.gammatone_magnitude_spectrogram(spec_params, gammatone_params)?;
            extract_spectrogram_data(spec)
        }
        SpectrogramType::GammatonePower { gammatone_params } => {
            let spec = audio.gammatone_power_spectrogram(spec_params, gammatone_params)?;
            extract_spectrogram_data(spec)
        }
        SpectrogramType::GammatoneDb {
            gammatone_params,
            db_params,
        } => {
            let spec = audio.gammatone_db_spectrogram(spec_params, gammatone_params, db_params)?;
            extract_spectrogram_data(spec)
        }
    };

    // Convert Array2 to Vec<Vec<f64>> for Plotly
    let (n_freq, n_time) = data_2d.dim();
    let mut z_data: Vec<Vec<f64>> = Vec::with_capacity(n_freq);
    for freq_idx in 0..n_freq {
        let mut row: Vec<f64> = Vec::with_capacity(n_time);
        for time_idx in 0..n_time {
            row.push(data_2d[[freq_idx, time_idx]]);
        }
        z_data.push(row);
    }

    Ok(SpectrogramData {
        time_axis,
        freq_axis,
        data: z_data,
    })
}

fn extract_spectrogram_data<FreqScale, AmpScale>(
    spec: spectrograms::Spectrogram<FreqScale, AmpScale>,
) -> (Vec<f64>, Vec<f64>, ndarray::Array2<f64>)
where
    FreqScale: Copy + Clone + 'static,
    AmpScale: spectrograms::AmpScaleSpec,
{
    let time_axis = spec.times().to_vec();
    let freq_axis = spec.frequencies().to_vec();
    let data = spec.data().clone();

    (time_axis, freq_axis, data)
}

#[cfg(test)]
mod mel_axis_tests {
    use super::*;
    use audio_samples::sample_rate;
    use audio_samples::utils::generation::sine_wave;
    use std::time::Duration;

    /// The mel axis must follow `MelParams::f_min/f_max`. Reference values: the
    /// interior 40 of 42 Slaney mel frequencies from 300 Hz to 6000 Hz.
    #[test]
    fn mel_axis_band_centres() {
        let audio =
            sine_wave::<f64>(1000.0, Duration::from_millis(500), sample_rate!(16000), 0.5).unwrap();
        let mut params = SpectrogramPlotParams::mel_db();
        let mel = MelParams::new(audio_samples::nzu!(40), 300.0, 6000.0).unwrap();
        if let SpectrogramType::MelDb { mel_params, .. } = &mut params.spectrogram_type {
            *mel_params = mel;
        } else {
            panic!("mel_db preset is not a mel dB spectrogram");
        }
        let centres = compute_spectrogram_data(&audio, &params).unwrap().freq_axis;
        assert_eq!(centres.len(), 40);
        for (got, want) in [
            (centres[0], 359.449_239_257_6),
            (centres[19], 1_655.790_596_642_2),
            (centres[39], 5_643.197_605_868_3),
        ] {
            assert!((got - want).abs() < 1e-6, "got {got}, expected {want}");
        }
    }

    /// The presets store a nominal 44.1 kHz rate; a 16 kHz signal must still get a
    /// 0-8 kHz axis.
    #[test]
    fn plot_uses_signal_sample_rate() {
        let audio =
            sine_wave::<f64>(1000.0, Duration::from_millis(500), sample_rate!(16000), 0.5).unwrap();
        let params = SpectrogramPlotParams::linear_magnitude();
        let data = compute_spectrogram_data(&audio, &params).unwrap();
        assert!((data.freq_axis.last().unwrap() - 8000.0).abs() < 1e-6);
        let params = SpectrogramPlotParams::mel_db();
        let data = compute_spectrogram_data(&audio, &params).unwrap();
        assert_eq!(data.freq_axis.len(), 128);
        assert!(*data.freq_axis.last().unwrap() < 8000.0);
    }
}
