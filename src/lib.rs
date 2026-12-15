//! Interactive plots of [`audio_samples`] audio, drawn with
//! [Plotly](https://plotly.com/javascript/) as self-contained HTML pages.
//!
//! # Quick start
//!
//! Import [`AudioPlotting`] to add the plot methods to
//! [`AudioSamples`], and [`PlotUtils`] for the output
//! methods. Each plot method has a default form and a `_with` form that takes
//! parameters:
//!
//! ```rust
//! use audio_samples::{sample_rate, sine_wave};
//! use audio_samples_plotting::{AudioPlotting, PlotUtils, WaveformPlotParams};
//! use std::time::Duration;
//!
//! let audio = sine_wave::<f64>(440.0, Duration::from_millis(100), sample_rate!(44100), 0.8)?;
//!
//! let plot = audio.plot_waveform()?;
//! let page: String = plot.html();
//! assert!(page.contains("Plotly.newPlot"));
//!
//! let params = WaveformPlotParams::new().title("A4").color("darkred");
//! let plot = audio.plot_waveform_with(&params)?;
//! // plot.save("a4.html")?;   // or .png with the `static-plots` feature
//! // plot.show()?;            // a native window, with the `html_view` feature
//! # Ok::<(), audio_samples::AudioSampleError>(())
//! ```
//!
//! # Plot types
//!
//! | Plot | Method | Parameters | Example |
//! |---|---|---|---|
//! | Waveform | [`plot_waveform`](AudioPlotting::plot_waveform) | [`WaveformPlotParams`] | `waveform` |
//! | Spectrogram (linear, log, mel, gammatone) | [`plot_spectrogram`](AudioPlotting::plot_spectrogram) | [`SpectrogramPlotParams`] | `spectrogram` |
//! | Magnitude spectrum | [`plot_magnitude_spectrum`](AudioPlotting::plot_magnitude_spectrum) | [`MagnitudeSpectrumParams`] | `spectrum` |
//! | Phase spectrum | [`plot_phase_spectrum`](AudioPlotting::plot_phase_spectrum) | [`PhaseSpectrumParams`] | `phase_spectrum` |
//! | Lissajous (stereo X-Y) | [`plot_lissajous`](AudioPlotting::plot_lissajous) | [`LissajousParams`] | `lissajous` |
//! | Any feature matrix | [`matrix::plot_matrix`] | [`matrix::MatrixPlotParams`] | `matrix` |
//! | Several plots in one page | [`CompositePlot`] | [`CompositeLayout`] | `composite` |
//!
//! The examples are in the `examples/` folder: `cargo run --example waveform`.
//!
//! # Overlays
//!
//! Waveforms and spectrograms share a time axis in seconds, and [`TimeOverlays`]
//! draws on either one. Core computes the features; this crate draws them.
//!
//! | Overlay | How | Core source of the data |
//! |---|---|---|
//! | RMS, peak, energy, zero-crossing rate | [`Track::rms`], [`Track::peak`], [`Track::energy`], [`Track::zero_crossing_rate`] | per-window statistics |
//! | Spectral centroid and rolloff | [`Track::spectral_centroid`], [`Track::spectral_rolloff`] | per-window statistics |
//! | Pitch track | [`Track::pitch`] | `track_pitch`, `pyin`, `yin` |
//! | Any envelope or feature | [`Track::new`], [`Track::from_samples`] | `amplitude_envelope`, `analytic_envelope`, ... |
//! | Onsets and beats | [`Markers::onsets`], [`Markers::beats`] | `detect_onsets`, `detect_beats` |
//! | Speech (VAD) regions | [`Regions::from_sample_ranges`] | `speech_regions` |
//! | Single lines and spans | [`add_vline`](TimeOverlays::add_vline), [`add_hline`](TimeOverlays::add_hline), [`add_region`](TimeOverlays::add_region) | |
//!
//! ```rust
//! use audio_samples::{nzu, sample_rate, sine_wave};
//! use audio_samples_plotting::{AudioPlotting, Markers, PlotUtils, TimeOverlays, Track};
//! use std::time::Duration;
//!
//! let audio = sine_wave::<f64>(440.0, Duration::from_millis(500), sample_rate!(16000), 0.5)?;
//! let plot = audio
//!     .plot_waveform()?
//!     .add_track(Track::rms(&audio, nzu!(1024), nzu!(256)))
//!     .add_markers(Markers::onsets(vec![0.1, 0.3]));
//!
//! let spectrogram = audio
//!     .plot_spectrogram()?
//!     .add_track(Track::spectral_centroid(&audio, nzu!(1024), nzu!(256)));
//! # assert_eq!(plot.figure()["data"].as_array().map(Vec::len), Some(2));
//! # assert_eq!(spectrogram.figure()["data"].as_array().map(Vec::len), Some(2));
//! # Ok::<(), audio_samples::AudioSampleError>(())
//! ```
//!
//! # The figure
//!
//! Every plot is a Plotly figure, a JSON object that [`PlotUtils::figure`] returns
//! and [`PlotUtils::figure_mut`] lets you change. Anything in the
//! [Plotly reference](https://plotly.com/javascript/reference/) can be set there.
//!
//! # Features
//!
//! - `html_view`: [`PlotUtils::show`] opens a plot in a native window.
//! - `static-plots`: [`PlotUtils::save`] also writes PNG, SVG, JPEG and WebP. Its
//!   build script needs a browser and a WebDriver; see `PLOTTING.md`.
//! - `educational`: [`educational::install_waveform_panels`] adds waveform panels
//!   to the explanation documents of `audio_samples::educational`.
//! - `live`: the [`live`] module. A [`live::LivePlot`] updates a plot in a window
//!   while the program runs, live views draw audio as it arrives, and
//!   [`live::Controls`] put sliders and buttons beside the plot. The module docs
//!   describe the lifecycle and the threads.
//! - `live-streaming`: `live::TapExt::tap` feeds live views from an
//!   `audio_samples_streaming` source as it is read.
//! - `live-device`: the live examples play through the default output device.
pub mod composite;
pub mod dsp_overlays;
#[cfg(feature = "educational")]
pub mod educational;
mod figure;
mod freq_axis;
pub mod lissajous;
#[cfg(feature = "live")]
pub mod live;
pub mod matrix;
pub mod overlays;
pub mod phase_spectrum;
pub mod spectrograms;
pub mod spectrum;
pub mod theme;
pub mod waveform;

pub use composite::{CompositeLayout, CompositePlot};
pub use figure::PlotUtils;
pub use lissajous::{LissajousParams, LissajousPlot};
pub use overlays::{Markers, Regions, TimeOverlays, Track};
pub use phase_spectrum::{PhaseSpectrumParams, PhaseSpectrumPlot};
pub use spectrograms::{SpectrogramPlot, SpectrogramPlotParams, SpectrogramType};
pub use spectrum::{MagnitudeSpectrumParams, MagnitudeSpectrumPlot, SpectrumScaling};
pub use theme::Theme;
pub use waveform::{WaveformPlot, WaveformPlotParams};

use core::num::NonZeroUsize;

use audio_samples::operations::traits::AudioTransforms;
use audio_samples::{AudioSampleResult, AudioSamples, StandardSample};

/// Waveforms with more samples than this are drawn from the minimum and maximum
/// of short bins (see `decimate_waveform`), which keeps the page small.
pub(crate) const DECIMATE_THRESHOLD: NonZeroUsize = audio_samples::nzu!(25000);

/// Colours given to the traces of a plot in turn (Plotly's default sequence).
pub(crate) const PALETTE: [&str; 10] = [
    "#1f77b4", "#ff7f0e", "#2ca02c", "#d62728", "#9467bd", "#8c564b", "#e377c2", "#7f7f7f",
    "#bcbd22", "#17becf",
];

/// Reduces a long waveform to the minimum and maximum of each of
/// `target_points / 2` equal bins, in time order.
///
/// Drawing every sample of a long signal gives a solid block and a large page.
/// The minimum and maximum of each bin keep the outline the eye sees. Input of
/// `target_points` samples or fewer is returned unchanged.
pub(crate) fn decimate_waveform(
    time_data: &[f64],
    amplitude_data: &[f64],
    target_points: usize,
) -> (Vec<f64>, Vec<f64>) {
    let n_samples = time_data.len();
    if n_samples <= target_points {
        return (time_data.to_vec(), amplitude_data.to_vec());
    }

    // Two points per bin (min and max). Bin edges are spread evenly over the
    // input, so every bin covers `n_samples / n_bins` samples, give or take one.
    let n_bins = (target_points / 2).max(1);
    let mut decimated_time = Vec::with_capacity(n_bins * 2);
    let mut decimated_amplitude = Vec::with_capacity(n_bins * 2);

    for bin_idx in 0..n_bins {
        let start_idx = bin_idx * n_samples / n_bins;
        let end_idx = (bin_idx + 1) * n_samples / n_bins;
        if start_idx >= end_idx {
            continue;
        }

        let mut min_idx = start_idx;
        let mut max_idx = start_idx;
        for i in start_idx..end_idx {
            if amplitude_data[i] < amplitude_data[min_idx] {
                min_idx = i;
            }
            if amplitude_data[i] > amplitude_data[max_idx] {
                max_idx = i;
            }
        }

        // Time order keeps the line from doubling back.
        let (first, second) = if min_idx < max_idx {
            (min_idx, max_idx)
        } else {
            (max_idx, min_idx)
        };
        decimated_time.extend([time_data[first], time_data[second]]);
        decimated_amplitude.extend([amplitude_data[first], amplitude_data[second]]);
    }

    (decimated_time, decimated_amplitude)
}

/// Font sizes in points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct FontSizes {
    /// Plot title. Default 16.
    pub title: NonZeroUsize,
    /// Axis titles. Default 12.
    pub axis_labels: NonZeroUsize,
    /// Tick labels. Default 10.
    pub ticks: NonZeroUsize,
    /// Legend text. Default 12.
    pub legend: NonZeroUsize,
    /// Overlay labels, such as the text by a marker line. Default 10.
    pub misc: NonZeroUsize,
}

impl FontSizes {
    /// Font sizes with every value given.
    #[inline]
    #[must_use]
    pub const fn new(
        title: NonZeroUsize,
        axis_labels: NonZeroUsize,
        ticks: NonZeroUsize,
        legend: NonZeroUsize,
        misc: NonZeroUsize,
    ) -> Self {
        Self {
            title,
            axis_labels,
            ticks,
            legend,
            misc,
        }
    }
}

impl Default for FontSizes {
    #[inline]
    fn default() -> Self {
        Self {
            title: audio_samples::nzu!(16),
            axis_labels: audio_samples::nzu!(12),
            ticks: audio_samples::nzu!(10),
            legend: audio_samples::nzu!(12),
            misc: audio_samples::nzu!(10),
        }
    }
}

/// Styling shared by every plot type: title, axis labels, fonts, legend and grid.
///
/// Each parameter type holds one in its `plot_params` field and has setters for
/// these values (`title`, `x_label`, `y_label`, `font_sizes`, `show_legend`,
/// `legend_title`, `grid`), so they are rarely built directly.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PlotParams {
    /// Plot title. Default: none.
    pub title: Option<String>,
    /// Horizontal axis title. Default: chosen by the plot type, such as "Time (s)".
    pub x_label: Option<String>,
    /// Vertical axis title. Default: chosen by the plot type, such as "Amplitude".
    pub y_label: Option<String>,
    /// Font sizes. Default: [`FontSizes::default`].
    pub font_sizes: Option<FontSizes>,
    /// Whether to show the legend. Default `None`: Plotly shows it when the
    /// plot has more than one named trace, such as a waveform with an overlay.
    pub show_legend: Option<bool>,
    /// Legend title. Default: none.
    pub legend_title: Option<String>,
    /// Whether to draw grid lines. Default `true`.
    pub grid: bool,
}

impl Default for PlotParams {
    #[inline]
    fn default() -> Self {
        Self {
            title: None,
            x_label: None,
            y_label: None,
            font_sizes: None,
            show_legend: None,
            legend_title: None,
            grid: true,
        }
    }
}

/// Adds the [`PlotParams`] setters to a parameter type with a `plot_params` field.
macro_rules! plot_params_setters {
    ($ty:ty) => {
        impl $ty {
            /// Sets the plot title.
            #[inline]
            #[must_use]
            pub fn title(mut self, title: impl Into<String>) -> Self {
                self.plot_params.title = Some(title.into());
                self
            }

            /// Sets the horizontal axis title, replacing the default.
            #[inline]
            #[must_use]
            pub fn x_label(mut self, label: impl Into<String>) -> Self {
                self.plot_params.x_label = Some(label.into());
                self
            }

            /// Sets the vertical axis title, replacing the default.
            #[inline]
            #[must_use]
            pub fn y_label(mut self, label: impl Into<String>) -> Self {
                self.plot_params.y_label = Some(label.into());
                self
            }

            /// Sets the font sizes.
            #[inline]
            #[must_use]
            pub const fn font_sizes(mut self, sizes: $crate::FontSizes) -> Self {
                self.plot_params.font_sizes = Some(sizes);
                self
            }

            /// Shows or hides the legend. Without this call Plotly shows it
            /// when there is more than one named trace.
            #[inline]
            #[must_use]
            pub const fn show_legend(mut self, show: bool) -> Self {
                self.plot_params.show_legend = Some(show);
                self
            }

            /// Sets the legend title.
            #[inline]
            #[must_use]
            pub fn legend_title(mut self, title: impl Into<String>) -> Self {
                self.plot_params.legend_title = Some(title.into());
                self
            }

            /// Shows or hides grid lines. Default: shown.
            #[inline]
            #[must_use]
            pub const fn grid(mut self, show: bool) -> Self {
                self.plot_params.grid = show;
                self
            }

            /// Replaces all shared styling at once.
            #[inline]
            #[must_use]
            pub fn plot_params(mut self, params: $crate::PlotParams) -> Self {
                self.plot_params = params;
                self
            }
        }
    };
}
pub(crate) use plot_params_setters;

/// Colour scales for heatmaps such as spectrograms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Colormap {
    /// Dark blue to yellow, even in brightness. The default.
    #[default]
    Viridis,
    /// Black through purple to pale yellow.
    Magma,
    /// Black through red to yellow.
    Inferno,
    /// Blue through purple to yellow.
    Plasma,
    /// Blue to yellow, readable with colour blindness.
    Cividis,
    /// Black to white.
    Greys,
    /// Black through red and yellow to white.
    Hot,
    /// Blue through cyan and yellow to red.
    Jet,
    /// Red to blue, for values on both sides of zero.
    RdBu,
}

impl Colormap {
    /// The Plotly name of the colour scale.
    #[must_use]
    pub const fn plotly_name(self) -> &'static str {
        match self {
            Self::Viridis => "Viridis",
            Self::Magma => "Magma",
            Self::Inferno => "Inferno",
            Self::Plasma => "Plasma",
            Self::Cividis => "Cividis",
            Self::Greys => "Greys",
            Self::Hot => "Hot",
            Self::Jet => "Jet",
            Self::RdBu => "RdBu",
        }
    }
}

/// How a waveform or spectrogram plot shows audio with more than one channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ChannelManagementStrategy {
    /// The average of all channels, as one trace.
    Average,
    /// Each channel in its own panel, stacked or side by side.
    ///
    /// At most [`MAX_SEPARATE_CHANNELS`] panels; audio with more channels is
    /// rejected with an error.
    Separate(Layout),
    /// Only the first channel.
    First,
    /// Only the last channel.
    Last,
    /// All channels on the same axes, in different colours. Waveforms only.
    Overlap,
}

/// The most channels a waveform or spectrogram plot draws in separate panels
/// ([`ChannelManagementStrategy::Separate`]).
pub const MAX_SEPARATE_CHANNELS: usize = 8;

/// Rejects [`ChannelManagementStrategy::Separate`] for audio with more than
/// [`MAX_SEPARATE_CHANNELS`] channels.
pub(crate) fn check_separate_channels(
    strategy: ChannelManagementStrategy,
    num_channels: usize,
) -> AudioSampleResult<()> {
    if matches!(strategy, ChannelManagementStrategy::Separate(_))
        && num_channels > MAX_SEPARATE_CHANNELS
    {
        return Err(audio_samples::AudioSampleError::Parameter(
            audio_samples::ParameterError::invalid_value(
                "ch_mgmt_strategy",
                format!(
                    "Separate draws at most {MAX_SEPARATE_CHANNELS} panels, but the audio has \
                     {num_channels} channels; use Average, First, Last or Overlap, or select \
                     channels first"
                ),
            ),
        ));
    }
    Ok(())
}

impl Default for ChannelManagementStrategy {
    #[inline]
    fn default() -> Self {
        Self::Separate(Layout::default())
    }
}

/// How separate panels are arranged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Layout {
    /// One column, panels top to bottom, sharing the time axis. The default.
    #[default]
    Vertical,
    /// One row, panels left to right, sharing the vertical axis.
    Horizontal,
}

/// The plot methods for audio. Implemented for every
/// [`AudioSamples`].
///
/// Each plot has two methods: `plot_x()` draws with default parameters and
/// `plot_x_with(&params)` with the given ones. Plotting never changes the audio.
///
/// ```rust
/// use audio_samples::{sample_rate, stereo_sine_wave};
/// use audio_samples_plotting::{AudioPlotting, PlotUtils, SpectrogramPlotParams};
/// use std::time::Duration;
///
/// let audio = stereo_sine_wave::<f32>(440.0, Duration::from_millis(200), sample_rate!(16000), 0.5)?;
/// let waveform = audio.plot_waveform()?;
/// let spectrogram = audio.plot_spectrogram_with(&SpectrogramPlotParams::linear_db())?;
/// let lissajous = audio.plot_lissajous()?;
/// # Ok::<(), audio_samples::AudioSampleError>(())
/// ```
pub trait AudioPlotting: AudioTransforms
where
    Self::Sample: StandardSample,
{
    /// Amplitude against time, with [`WaveformPlotParams::default`].
    ///
    /// # Errors
    ///
    /// See [`plot_waveform_with`](Self::plot_waveform_with).
    fn plot_waveform(&self) -> AudioSampleResult<WaveformPlot> {
        self.plot_waveform_with(&WaveformPlotParams::default())
    }

    /// Amplitude against time.
    ///
    /// # Errors
    ///
    /// A parameter error if the strategy is
    /// [`Separate`](ChannelManagementStrategy::Separate) and the audio has more
    /// than [`MAX_SEPARATE_CHANNELS`] channels.
    fn plot_waveform_with(&self, params: &WaveformPlotParams) -> AudioSampleResult<WaveformPlot>;

    /// A mel spectrogram in decibels, with [`SpectrogramPlotParams::default`].
    ///
    /// # Errors
    ///
    /// See [`plot_spectrogram_with`](Self::plot_spectrogram_with).
    fn plot_spectrogram(&self) -> AudioSampleResult<SpectrogramPlot> {
        self.plot_spectrogram_with(&SpectrogramPlotParams::default())
    }

    /// A spectrogram: time across, frequency up, level as colour.
    ///
    /// # Errors
    ///
    /// - A parameter error if `stft_params` is `None`, the strategy is
    ///   [`Overlap`](ChannelManagementStrategy::Overlap), or the strategy is
    ///   `Separate` with more than [`MAX_SEPARATE_CHANNELS`] channels.
    /// - The error of the spectrogram computation, for example when a mel
    ///   range lies above the Nyquist frequency.
    fn plot_spectrogram_with(
        &self,
        params: &SpectrogramPlotParams,
    ) -> AudioSampleResult<SpectrogramPlot>;

    /// The magnitude spectrum of the whole signal in decibels, with
    /// [`MagnitudeSpectrumParams::default`].
    ///
    /// # Errors
    ///
    /// See [`plot_magnitude_spectrum_with`](Self::plot_magnitude_spectrum_with).
    fn plot_magnitude_spectrum(&self) -> AudioSampleResult<MagnitudeSpectrumPlot> {
        self.plot_magnitude_spectrum_with(&MagnitudeSpectrumParams::default())
    }

    /// The magnitude spectrum of the whole signal.
    ///
    /// # Errors
    ///
    /// The error of the FFT, or a parameter error for an empty frequency range.
    fn plot_magnitude_spectrum_with(
        &self,
        params: &MagnitudeSpectrumParams,
    ) -> AudioSampleResult<MagnitudeSpectrumPlot>;

    /// The phase spectrum of the whole signal, with [`PhaseSpectrumParams::default`].
    ///
    /// # Errors
    ///
    /// See [`plot_phase_spectrum_with`](Self::plot_phase_spectrum_with).
    fn plot_phase_spectrum(&self) -> AudioSampleResult<PhaseSpectrumPlot> {
        self.plot_phase_spectrum_with(&PhaseSpectrumParams::default())
    }

    /// The phase of each frequency bin of the whole signal, in radians.
    ///
    /// # Errors
    ///
    /// The error of the FFT, or a parameter error for an empty frequency range.
    fn plot_phase_spectrum_with(
        &self,
        params: &PhaseSpectrumParams,
    ) -> AudioSampleResult<PhaseSpectrumPlot>;

    /// The left channel against the right, with [`LissajousParams::default`].
    ///
    /// # Errors
    ///
    /// See [`plot_lissajous_with`](Self::plot_lissajous_with).
    fn plot_lissajous(&self) -> AudioSampleResult<LissajousPlot> {
        self.plot_lissajous_with(&LissajousParams::default())
    }

    /// The left channel against the right, drawn as a line from sample to
    /// sample: a stereo X-Y plot, also called a vectorscope.
    ///
    /// # Errors
    ///
    /// A layout error if the audio does not have exactly two channels.
    fn plot_lissajous_with(&self, params: &LissajousParams) -> AudioSampleResult<LissajousPlot>;
}

impl<T> AudioPlotting for AudioSamples<'_, T>
where
    T: StandardSample,
{
    #[inline]
    fn plot_waveform_with(&self, params: &WaveformPlotParams) -> AudioSampleResult<WaveformPlot> {
        waveform::create(self, params)
    }

    #[inline]
    fn plot_spectrogram_with(
        &self,
        params: &SpectrogramPlotParams,
    ) -> AudioSampleResult<SpectrogramPlot> {
        spectrograms::create(self, params)
    }

    #[inline]
    fn plot_magnitude_spectrum_with(
        &self,
        params: &MagnitudeSpectrumParams,
    ) -> AudioSampleResult<MagnitudeSpectrumPlot> {
        spectrum::create(self, params)
    }

    #[inline]
    fn plot_phase_spectrum_with(
        &self,
        params: &PhaseSpectrumParams,
    ) -> AudioSampleResult<PhaseSpectrumPlot> {
        phase_spectrum::create(self, params)
    }

    #[inline]
    fn plot_lissajous_with(&self, params: &LissajousParams) -> AudioSampleResult<LissajousPlot> {
        lissajous::create(self, params)
    }
}

#[cfg(test)]
mod decimate_tests {
    use super::decimate_waveform;

    /// Every bin covers about the same number of samples, so the time between
    /// one bin's points and the next stays near one bin's length, also at the end.
    #[test]
    fn last_bin_is_no_wider_than_the_others() {
        let n: usize = 88_200;
        let time: Vec<f64> = (0..n).map(|i| i as f64 / 44_100.0).collect();
        let amp: Vec<f64> = (0..n).map(|i| (i as f64 * 0.1).sin()).collect();
        let (t, a) = decimate_waveform(&time, &amp, 25_000);
        assert_eq!(t.len(), a.len());
        let n_bins = 25_000 / 2;
        let bin_len = n.div_ceil(n_bins) as f64 / 44_100.0;
        let widest_gap = t.windows(2).map(|w| w[1] - w[0]).fold(0.0, f64::max);
        assert!(
            widest_gap <= 2.0 * bin_len,
            "gap {widest_gap} s is wider than two bins ({bin_len} s each)"
        );
        assert!(*t.last().unwrap() <= time[n - 1]);
        assert!(t.last().unwrap() > &(time[n - 1] - 2.0 * bin_len));
    }

    #[test]
    fn short_input_is_returned_unchanged() {
        let time = [0.0, 1.0, 2.0];
        let amp = [0.5, -0.5, 0.25];
        assert_eq!(
            decimate_waveform(&time, &amp, 10),
            (time.to_vec(), amp.to_vec())
        );
    }
}
