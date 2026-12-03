//! Interactive plots of audio and analysis results, rendered with [`plotly`] as
//! self-contained HTML.
//!
//! [`AudioPlotting`] draws waveforms, spectrograms (linear, log-frequency, mel, gammatone),
//! magnitude and phase spectra and Lissajous (stereo X-Y) plots of an
//! [`AudioSamples`]. [`matrix`] draws any feature matrix with labelled axes, and
//! [`CompositePlot`] arranges several plots in one document. Every plot type
//! implements [`PlotUtils`]: `html()` returns the document, `save()` writes it
//! (PNG and SVG need the `static-plots` feature), and with the `html_view` feature
//! `show()` opens it in a browser.
//!
//! ```rust
//! use audio_samples_plotting::PlotUtils;
//! use audio_samples_plotting::waveform::WaveformPlotParams;
//! use audio_samples_plotting::AudioPlotting;
//! use audio_samples::{sample_rate, sine_wave};
//! use std::time::Duration;
//!
//! let audio = sine_wave::<f64>(440.0, Duration::from_millis(100), sample_rate!(44100), 0.8);
//! let plot = audio.plot_waveform(&WaveformPlotParams::default()).unwrap();
//! let html = plot.html().unwrap();
//! assert!(html.contains("<html"));
//! ```
//!
//! Plots take overlays by method chaining: envelopes, onset and beat markers,
//! lines and shaded regions on waveforms ([`dsp_overlays`] computes the feature
//! tracks), and contours such as a pitch track on spectrograms.
//!
//! [`AudioSamples`]: audio_samples::AudioSamples
pub mod composite;
pub mod dsp_overlays;
#[cfg(feature = "educational")]
pub mod educational;
pub mod lissajous;

pub mod matrix;
pub mod phase_spectrum;
pub mod spectrograms;
pub mod spectrum;
pub mod waveform;

pub use composite::{CompositeLayout, CompositePlot, PlotComponent};
pub use lissajous::{LissajousParams, LissajousPlot, create_lissajous_plot};
pub use phase_spectrum::{PhaseSpectrumParams, PhaseSpectrumPlot, create_phase_spectrum_plot};
pub use spectrograms::{
    SpectrogramPlot, SpectrogramPlotParams, SpectrogramType, create_spectrogram_plot,
};
pub use spectrum::{
    MagnitudeSpectrumParams, MagnitudeSpectrumPlot, create_magnitude_spectrum_plot,
};
pub use waveform::{WaveformPlot, WaveformPlotParams, create_waveform_plot};

use core::num::NonZeroUsize;
use std::path::Path;

use audio_samples::operations::traits::AudioTransforms;
use audio_samples::{AudioSampleResult, AudioSamples, StandardSample};
pub(crate) const DECIMATE_THRESHOLD: NonZeroUsize = audio_samples::nzu!(25000); // If more than this many samples, apply decimation for plotting

/// Common operations for plot output and rendering.
///
/// # Purpose
///
/// Abstracts the output pipeline for all plot types: generating interactive HTML,
/// saving to disk, and (when `html_view` is enabled) opening in a browser window.
///
/// # Intended Usage
///
/// This trait is implemented by `WaveformPlot`, `SpectrogramPlot`, and
/// `MagnitudeSpectrumPlot`. Users call these methods after creating a plot to
/// render or persist it.
///
/// # Invariants
///
/// The `html()` method always succeeds for valid plots; file I/O failures in
/// `save()` are reported as [`AudioSampleError`].
///
/// [`AudioSampleError`]: audio_samples::AudioSampleError
pub trait PlotUtils {
    /// Generates an interactive HTML string from the plot.
    ///
    /// # Returns
    ///
    /// A `String` containing a complete, self-contained HTML document with
    /// embedded Plotly.js and plot data.
    ///
    /// # Errors
    ///
    /// Returns [`AudioSampleError`] if the internal Plotly rendering fails
    /// (rare; indicates a malformed plot structure).
    ///
    /// [`AudioSampleError`]: audio_samples::AudioSampleError
    fn html(&self) -> AudioSampleResult<String>;

    /// Opens the plot in a browser window using [`html_view`].
    ///
    /// Only available when `feature = "html_view"` is enabled.
    ///
    /// # Returns
    ///
    /// `Ok(())` if the browser was launched successfully.
    ///
    /// # Errors
    ///
    /// Returns [`AudioSampleError`] if the browser cannot be opened or if
    /// the HTML generation fails.
    ///
    /// [`html_view`]: https://docs.rs/html_view
    /// [`AudioSampleError`]: audio_samples::AudioSampleError
    #[cfg(feature = "html_view")]
    fn show(&self) -> AudioSampleResult<()>;

    /// Saves the plot to a file.
    ///
    /// The file extension determines the output format:
    /// - `.html` - interactive HTML (always available).
    /// - `.png`, `.svg`, `.jpeg`, `.jpg`, `.webp` - static images
    ///   (requires `feature = "static-plots"`).
    ///
    /// # Arguments
    ///
    /// - `path` - Output file path. The extension is inspected to determine
    ///   the format.
    ///
    /// # Returns
    ///
    /// `Ok(())` if the file was written successfully.
    ///
    /// # Errors
    ///
    /// - [audio_samples::AudioSampleError::Feature] if the extension requires `static-plots`
    ///   but the feature is not enabled.
    /// - [audio_samples::AudioSampleError::Parameter] if the extension is unsupported.
    /// - [`AudioSampleError`] (unsupported variant) if file I/O fails.
    ///
    /// [audio_samples::AudioSampleError::Feature]: audio_samples::AudioSampleError::Feature
    /// [audio_samples::AudioSampleError::Parameter]: audio_samples::AudioSampleError::Parameter
    /// [`AudioSampleError`]: audio_samples::AudioSampleError
    fn save<P: AsRef<Path>>(&self, path: P) -> AudioSampleResult<()>;
}

/// The static image format for a file extension that `PlotUtils::save` accepts
/// (`png`, `svg`, `jpeg`, `jpg` or `webp`), in any letter case.
#[cfg(feature = "static-plots")]
fn image_format(extension: &str) -> plotly_static::ImageFormat {
    use plotly_static::ImageFormat;
    match extension.to_lowercase().as_str() {
        "svg" => ImageFormat::SVG,
        "jpeg" | "jpg" => ImageFormat::JPEG,
        "webp" => ImageFormat::WEBP,
        // Only "png" is left among the extensions `save` accepts.
        _ => ImageFormat::PNG,
    }
}

/// Applies min-max decimation to waveform data for visual clarity.
///
/// When plotting dense waveforms, displaying every sample can result in visual
/// artifacts where high-frequency oscillations appear as solid blocks. This function
/// downsamples by dividing the input into bins and emitting the minimum and maximum
/// sample from each bin in time order, preserving the visual envelope without
/// storing every point.
///
/// This is the standard technique used by professional audio software (Audacity,
/// Pro Tools, etc.) for waveform visualisation.
///
/// # Arguments
///
/// - `time_data` - Time values in seconds.
/// - `amplitude_data` - Corresponding amplitude values.
/// - `target_points` - Target number of output points. The actual output may contain
///   up to `2 × target_points` values (two per bin: min + max).
///
/// # Returns
///
/// A `(decimated_time, decimated_amplitude)` tuple. If `time_data.len() ≤ target_points`,
/// the input is returned unchanged.
fn decimate_waveform(
    time_data: &[f64],
    amplitude_data: &[f64],
    target_points: usize,
) -> (Vec<f64>, Vec<f64>) {
    let n_samples = time_data.len();

    // If we already have fewer samples than target, return as-is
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

        // Find min and max in this bin
        let mut min_idx = start_idx;
        let mut max_idx = start_idx;
        let mut min_val = amplitude_data[start_idx];
        let mut max_val = amplitude_data[start_idx];

        for (i, &val) in amplitude_data
            .iter()
            .enumerate()
            .take(end_idx)
            .skip(start_idx)
        {
            if val < min_val {
                min_val = val;
                min_idx = i;
            }
            if val > max_val {
                max_val = val;
                max_idx = i;
            }
        }

        // Add min and max in time order (important for proper line rendering)
        if min_idx < max_idx {
            decimated_time.push(time_data[min_idx]);
            decimated_amplitude.push(min_val);
            decimated_time.push(time_data[max_idx]);
            decimated_amplitude.push(max_val);
        } else {
            decimated_time.push(time_data[max_idx]);
            decimated_amplitude.push(max_val);
            decimated_time.push(time_data[min_idx]);
            decimated_amplitude.push(min_val);
        }
    }

    (decimated_time, decimated_amplitude)
}

/// Configures an axis for time display with seconds formatting.
///
/// Applies a tick format of `.2f` (two decimal places) and appends `" (s)"` to
/// the title unless the title already contains parentheses.
///
/// # Arguments
///
/// - `axis` - The Plotly axis to configure.
/// - `title` - Optional title string. If `None`, defaults to `"Time (s)"`.
///   If provided without parentheses, `" (s)"` is auto-appended.
///
/// # Returns
///
/// The configured `Axis` with time formatting applied.
pub(crate) fn configure_time_axis(
    mut axis: plotly::layout::Axis,
    title: Option<String>,
) -> plotly::layout::Axis {
    let title_text = title.map_or_else(
        || "Time (s)".to_string(),
        |t| {
            if t.contains('(') {
                t
            } else {
                format!("{t} (s)")
            }
        },
    );

    axis = axis.title(title_text);

    // Use 2 decimal places for seconds
    axis = axis.tick_format(".2f");

    axis
}

/// Configures an axis for frequency display in Hz or kHz.
///
/// # Arguments
///
/// - `axis` - The Plotly axis to configure.
/// - `title` - Optional title string. If `None`, defaults to `"Frequency (Hz)"` or
///   `"Frequency (kHz)"`. If provided without parentheses, the unit is appended.
/// - `use_khz` - Whether the plotted values are in kHz.
/// - `max_freq_hz` - The top of the visible range in Hz, which sets the tick decimals.
///
/// # Returns
///
/// The configured `Axis` with frequency formatting applied.
///
/// # Note
///
/// The caller scales the trace data; this function only adjusts axis display settings.
pub(crate) fn configure_frequency_axis(
    mut axis: plotly::layout::Axis,
    title: Option<String>,
    use_khz: bool,
    max_freq_hz: f64,
) -> plotly::layout::Axis {
    // `use_khz` is the unit of the plotted values, which the caller chose from
    // the whole frequency axis; the visible range can be narrower.
    let title_text = title.map_or_else(
        || {
            if use_khz {
                "Frequency (kHz)".to_string()
            } else {
                "Frequency (Hz)".to_string()
            }
        },
        |t| {
            if t.contains('(') {
                t
            } else if use_khz {
                format!("{t} (kHz)")
            } else {
                format!("{t} (Hz)")
            }
        },
    );
    axis = axis.title(title_text);

    // Enough decimals that ticks stay distinct when zoomed in on low frequencies.
    axis = if !use_khz {
        axis.tick_format(".0f")
    } else if max_freq_hz < 2000.0 {
        axis.tick_format(".2f")
    } else {
        axis.tick_format(".1f")
    };

    axis
}

/// Font size configuration for plot elements.
///
/// # Purpose
///
/// Encapsulates all font sizes used in a plot - title, axis labels, tick labels,
/// legend text, super-title (for multi-panel plots), and miscellaneous annotations.
/// Provides a single structure for consistent typography across plots.
///
/// # Intended Usage
///
/// Pass a `FontSizes` instance to [`PlotParams`] to override the default sizes.
/// Use [`Default::default()`] for sensible sizes (title: 16, axis labels: 12, etc.).
///
/// # Invariants
///
/// All fields are `NonZeroUsize` - font sizes must be positive integers.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct FontSizes {
    /// Title font size in points.
    pub title: NonZeroUsize,
    /// Axis label font size in points.
    pub axis_labels: NonZeroUsize,
    /// Tick label font size in points.
    pub ticks: NonZeroUsize,
    /// Legend text font size in points.
    pub legend: NonZeroUsize,
    /// Super-title font size in points (used for multi-panel plots).
    pub super_title: NonZeroUsize,
    /// Miscellaneous text (annotations, etc.) font size in points.
    pub misc: NonZeroUsize,
}

impl FontSizes {
    /// Constructs a `FontSizes` with explicit values for all fields.
    ///
    /// # Arguments
    ///
    /// - `title` - Title font size in points.
    /// - `axis_labels` - Axis label font size in points.
    /// - `ticks` - Tick label font size in points.
    /// - `legend` - Legend text font size in points.
    /// - `super_title` - Super-title font size in points.
    /// - `misc` - Miscellaneous text font size in points.
    ///
    /// # Returns
    ///
    /// A new `FontSizes` instance.
    #[inline]
    #[must_use]
    pub const fn new(
        title: NonZeroUsize,
        axis_labels: NonZeroUsize,
        ticks: NonZeroUsize,
        legend: NonZeroUsize,
        super_title: NonZeroUsize,
        misc: NonZeroUsize,
    ) -> Self {
        Self {
            title,
            axis_labels,
            ticks,
            legend,
            super_title,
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
            super_title: audio_samples::nzu!(18),
            misc: audio_samples::nzu!(10),
        }
    }
}

/// Common parameters for plotting operations.
///
/// # Purpose
///
/// Aggregates visual styling options shared by all plot types: titles, axis labels,
/// font sizes, legend display, and grid visibility. Plot-specific parameters
/// (e.g. waveform color, spectrogram colormap) are defined in the respective
/// `*PlotParams` structs.
///
/// # Intended Usage
///
/// Embedded as a field in [`WaveformPlotParams`], [`SpectrogramPlotParams`], and
/// [`MagnitudeSpectrumParams`]. Set fields directly or use the builder pattern
/// on the containing struct.
///
/// # Invariants
///
/// All `Option<String>` fields default to `None`; the plot renderer supplies
/// sensible defaults (e.g. `"Time (s)"` for waveform x-axis) when fields are unset.
///
/// [`WaveformPlotParams`]: waveform::WaveformPlotParams
/// [`SpectrogramPlotParams`]: spectrograms::SpectrogramPlotParams
/// [`MagnitudeSpectrumParams`]: spectrum::MagnitudeSpectrumParams
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct PlotParams {
    /// Main plot title.
    pub title: Option<String>,
    /// X-axis label.
    pub x_label: Option<String>,
    /// Y-axis label.
    pub y_label: Option<String>,
    /// Font size overrides. If `None`, defaults are used.
    pub font_sizes: Option<FontSizes>,
    /// Whether to show the legend.
    pub show_legend: bool,
    /// Legend title text.
    pub legend_title: Option<String>,
    /// Super-title for multi-panel plots.
    pub super_title: Option<String>,
    /// Whether to show grid lines.
    pub grid: bool,
}

impl PlotParams {
    /// Constructs a `PlotParams` with explicit values for all fields.
    ///
    /// # Arguments
    ///
    /// - `title` - Main plot title.
    /// - `x_label` - X-axis label.
    /// - `y_label` - Y-axis label.
    /// - `font_sizes` - Font size configuration. If `None`, defaults are used.
    /// - `show_legend` - Whether to display the legend.
    /// - `legend_title` - Legend title text.
    /// - `super_title` - Super-title for multi-panel plots.
    /// - `grid` - Whether to show grid lines.
    ///
    /// # Returns
    ///
    /// A new `PlotParams` instance.
    #[inline]
    #[must_use]
    pub const fn new(
        title: Option<String>,
        x_label: Option<String>,
        y_label: Option<String>,
        font_sizes: Option<FontSizes>,
        show_legend: bool,
        legend_title: Option<String>,
        super_title: Option<String>,
        grid: bool,
    ) -> Self {
        Self {
            title,
            x_label,
            y_label,
            font_sizes,
            show_legend,
            legend_title,
            super_title,
            grid,
        }
    }
}

/// Plot type discriminator with associated parameters.
///
/// # Purpose
///
/// Tagged union for composite plotting scenarios where multiple plot types
/// may be combined. Currently supports waveform and spectrogram types.
///
/// # Intended Usage
///
/// Used by composite plot builders that need to distinguish and configure
/// multiple plot types in a single layout.
///
/// # Invariants
///
/// Marked `#[non_exhaustive]` - new plot types may be added in future versions.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum PlotType {
    /// Waveform plot with the given parameters.
    Waveform(Box<WaveformPlotParams>),
    /// Spectrogram plot (parameters are separate).
    Spectrogram,
}

/// Strategy for rendering multi-channel audio in a single plot.
///
/// # Purpose
///
/// Defines how to collapse or lay out multiple channels when plotting: averaging
/// into mono, displaying each channel separately in a grid, selecting a single
/// channel, or overlapping all channels on the same axes.
///
/// # Intended Usage
///
/// Pass this as a field in `*PlotParams` structs. The plot rendering code
/// queries the strategy to determine the subplot layout and trace configuration.
///
/// # Invariants
///
/// The `Separate` variant carries a [`Layout`] value that specifies whether
/// separate subplots are arranged vertically or horizontally.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ChannelManagementStrategy {
    /// Average all channels into a single mono trace.
    Average,
    /// Display each channel in a separate subplot using the specified layout.
    ///
    /// Waveform and spectrogram plots draw at most [`MAX_SEPARATE_CHANNELS`]
    /// subplots; audio with more channels is rejected with an error.
    Separate(Layout),
    /// Display only the first channel.
    First,
    /// Display only the last channel.
    Last,
    /// Overlay all channels on the same axes with distinct colors.
    Overlap,
}

/// The most channels a waveform or spectrogram plot draws as separate subplots
/// ([`ChannelManagementStrategy::Separate`]); each subplot has its own pair of axes.
pub const MAX_SEPARATE_CHANNELS: usize = 8;

/// Rejects [`ChannelManagementStrategy::Separate`] for audio with more than
/// [`MAX_SEPARATE_CHANNELS`] channels.
pub(crate) fn check_separate_channels(
    strategy: ChannelManagementStrategy,
    num_channels: usize,
) -> audio_samples::AudioSampleResult<()> {
    if matches!(strategy, ChannelManagementStrategy::Separate(_))
        && num_channels > MAX_SEPARATE_CHANNELS
    {
        return Err(audio_samples::AudioSampleError::Parameter(
            audio_samples::ParameterError::invalid_value(
                "ch_mgmt_strategy",
                format!(
                    "Separate draws at most {MAX_SEPARATE_CHANNELS} subplots, but the audio has \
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

/// Subplot grid orientation for multi-element plots.
///
/// # Purpose
///
/// Specifies whether separate subplots are stacked vertically (one column) or
/// arranged horizontally (one row).
///
/// # Intended Usage
///
/// Embedded in [`ChannelManagementStrategy::Separate`]. The default is `Vertical`,
/// which stacks channels top-to-bottom with a shared time axis.
///
/// # Invariants
///
/// This enum is exhaustive - only two layout directions are supported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Layout {
    /// Stack subplots vertically (one column, multiple rows).
    #[default]
    Vertical,
    /// Arrange subplots horizontally (one row, multiple columns).
    Horizontal,
}

/// Audio visualisation operations.
///
/// # Purpose
///
/// Produces interactive plots of audio signals in three representations:
/// time-domain waveform, time-frequency spectrogram, and single-frame
/// magnitude spectrum.  All plots are rendered via the `plotly` crate.
///
/// # Intended Usage
///
/// Use this trait during exploratory analysis or for generating report
/// artefacts.  Each method returns an opaque plot object that can be
/// rendered to HTML or saved to a file - consult the `WaveformPlot`,
/// `SpectrogramPlot`, and `MagnitudeSpectrumPlot` types for output
/// options.
///
/// # Invariants
///
/// The trait is implemented for every [`AudioSamples`]; import it to call the
/// methods:
///
/// ```rust
/// use audio_samples::{sample_rate, sine_wave};
/// use audio_samples_plotting::{AudioPlotting, PlotUtils, WaveformPlotParams};
/// use std::time::Duration;
///
/// let audio = sine_wave::<f64>(440.0, Duration::from_millis(50), sample_rate!(8000), 0.5);
/// let html = audio.plot_waveform(&WaveformPlotParams::default()).unwrap().html().unwrap();
/// assert!(html.contains("<html"));
/// ```
///
/// Plot methods do not modify the audio signal.  Errors are only returned
/// when the underlying spectrogram or FFT computation fails (e.g. if the
/// signal is too short for the requested window size).
pub trait AudioPlotting: AudioTransforms
where
    Self::Sample: StandardSample,
{
    /// Renders a time-domain waveform plot.
    ///
    /// Draws the amplitude of each sample against time, one trace per channel.
    ///
    /// # Arguments
    ///
    /// - `params` - Visual parameters: title, axis labels, colour scheme,
    ///   and time range.
    ///
    /// # Returns
    ///
    /// A [`WaveformPlot`] that can be rendered to HTML or saved to a file.
    ///
    /// # Errors
    ///
    /// Returns [audio_samples::AudioSampleError::Processing] if the internal rendering
    /// pipeline fails.
    fn plot_waveform(&self, params: &WaveformPlotParams) -> AudioSampleResult<WaveformPlot>;

    /// Renders a time-frequency spectrogram plot.
    ///
    /// Computes an STFT and displays the resulting magnitude (or log-magnitude)
    /// as a heat-map with time on the x-axis and frequency on the y-axis.
    ///
    /// # Arguments
    ///
    /// - `params` - Spectrogram and visual parameters: STFT window size, hop
    ///   size, frequency range, colour scale, and title.
    ///
    /// # Returns
    ///
    /// A [`SpectrogramPlot`] that can be rendered to HTML or saved to a file.
    ///
    /// # Errors
    ///
    /// Returns [audio_samples::AudioSampleError::Processing] if the STFT computation fails
    /// (e.g. signal shorter than the STFT window).
    fn plot_spectrogram(
        &self,
        params: &SpectrogramPlotParams,
    ) -> AudioSampleResult<SpectrogramPlot>;

    /// Renders a magnitude spectrum plot for a single frame.
    ///
    /// Applies an FFT to the audio and displays the per-bin magnitudes on
    /// a frequency axis, optionally on a logarithmic scale.
    ///
    /// # Arguments
    ///
    /// - `params` - Spectrum and visual parameters: FFT size, frequency range,
    ///   amplitude scale, and title.
    ///
    /// # Returns
    ///
    /// A [`MagnitudeSpectrumPlot`] that can be rendered to HTML or saved to a file.
    ///
    /// # Errors
    ///
    /// Returns [audio_samples::AudioSampleError::Processing] if the FFT computation fails.
    fn plot_magnitude_spectrum(
        &self,
        params: &MagnitudeSpectrumParams,
    ) -> AudioSampleResult<MagnitudeSpectrumPlot>;

    /// Renders a phase spectrum plot for a single frame.
    ///
    /// Applies an FFT to the audio and displays the per-bin phase angle
    /// (`Complex::arg()`, in radians) on a frequency axis, optionally unwrapped.
    ///
    /// # Arguments
    ///
    /// - `params` - Phase-spectrum and visual parameters: FFT size, unwrapping,
    ///   frequency range, and title.
    ///
    /// # Returns
    ///
    /// A [`PhaseSpectrumPlot`] that can be rendered to HTML or saved to a file.
    ///
    /// # Errors
    ///
    /// Returns [audio_samples::AudioSampleError::Processing] if the FFT computation fails,
    /// or [audio_samples::AudioSampleError::Feature] if the `transforms` feature is disabled.
    fn plot_phase_spectrum(
        &self,
        params: &PhaseSpectrumParams,
    ) -> AudioSampleResult<PhaseSpectrumPlot>;

    /// Renders a Lissajous (stereo X-Y) plot.
    ///
    /// Scatters channel 0 (x) against channel 1 (y) for a 2-channel signal - the
    /// standard stereo correlation / phase visualization.
    ///
    /// # Arguments
    ///
    /// - `params` - Visual parameters and an optional point cap.
    ///
    /// # Returns
    ///
    /// A [`LissajousPlot`] that can be rendered to HTML or saved to a file.
    ///
    /// # Errors
    ///
    /// Returns [audio_samples::AudioSampleError::Parameter] if the audio does not have
    /// exactly two channels.
    fn plot_lissajous(&self, params: &LissajousParams) -> AudioSampleResult<LissajousPlot>;
}

impl<T> AudioPlotting for AudioSamples<'_, T>
where
    T: StandardSample,
{
    #[inline]
    fn plot_waveform(&self, params: &WaveformPlotParams) -> AudioSampleResult<WaveformPlot> {
        create_waveform_plot(self, params)
    }

    #[inline]
    fn plot_spectrogram(
        &self,
        params: &SpectrogramPlotParams,
    ) -> AudioSampleResult<SpectrogramPlot> {
        spectrograms::create_spectrogram_plot(self, params)
    }

    #[inline]
    fn plot_magnitude_spectrum(
        &self,
        params: &spectrum::MagnitudeSpectrumParams,
    ) -> AudioSampleResult<spectrum::MagnitudeSpectrumPlot> {
        spectrum::create_magnitude_spectrum_plot(self, params)
    }

    #[inline]
    fn plot_phase_spectrum(
        &self,
        params: &phase_spectrum::PhaseSpectrumParams,
    ) -> AudioSampleResult<phase_spectrum::PhaseSpectrumPlot> {
        phase_spectrum::create_phase_spectrum_plot(self, params)
    }

    #[inline]
    fn plot_lissajous(
        &self,
        params: &lissajous::LissajousParams,
    ) -> AudioSampleResult<lissajous::LissajousPlot> {
        lissajous::create_lissajous_plot(self, params)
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

#[cfg(all(test, feature = "static-plots"))]
mod tests {
    use plotly_static::ImageFormat;

    #[test]
    fn image_format_ignores_letter_case() {
        assert!(matches!(super::image_format("SVG"), ImageFormat::SVG));
        assert!(matches!(super::image_format("Jpg"), ImageFormat::JPEG));
        assert!(matches!(super::image_format("WEBP"), ImageFormat::WEBP));
        assert!(matches!(super::image_format("png"), ImageFormat::PNG));
    }
}
