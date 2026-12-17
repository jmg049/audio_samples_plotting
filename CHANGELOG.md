# Changelog

All notable changes to this project are documented here.

## [0.1.0] - 2026-12-17

### Added

- First release. The plotting code of `audio_samples` (its `operations::plotting`
  module and the `plotting`, `static-plots` and `html_view` features) is now this
  crate. Import `AudioPlotting`, `PlotUtils` and the plot types from
  `audio_samples_plotting` instead of `audio_samples::operations`. The changes
  from that module are listed below.
- The `educational` feature: `educational::install_waveform_panels` draws the before
  and after waveform panels of `audio_samples` explanation documents, which
  `audio_samples` drew itself when its `plotting` feature was on.
- One-line plots: `audio.plot_waveform()`, `plot_spectrogram()`,
  `plot_magnitude_spectrum()`, `plot_phase_spectrum()` and `plot_lissajous()` use
  default parameters.
- Overlays for any plot with a time axis (waveforms and spectrograms) through the
  `TimeOverlays` trait: `add_track` draws a `Track` (RMS, peak, energy,
  zero-crossing rate, spectral centroid and rolloff, pitch, or any values over
  time), `add_markers` draws `Markers` (onsets, beats), `add_regions` draws
  `Regions` (such as speech regions from voice activity detection), and
  `add_vline`, `add_hline` and `add_region` draw single lines and spans. Each
  overlay has a legend entry. Tracks with other units go on a second axis.
- `PlotUtils::figure` and `figure_mut` give the Plotly figure as JSON, to change
  anything Plotly supports. `inline_html` gives a fragment for a larger page.
  `save` also writes `.json`.
- Every parameter type has `new()` and chainable setters, including the shared
  ones: `title`, `x_label`, `y_label`, `font_sizes`, `show_legend`,
  `legend_title` and `grid`.
- `SpectrogramPlotParams::linear_db`, and setters for every spectrogram setting.
- `MagnitudeSpectrumParams`: `top_db`, `log_freq` and `scaling`
  (`SpectrumScaling::Unscaled` gives a filter's gain from its impulse response).
- `Colormap`, the colour scales for spectrograms.
- `CompositePlot::title` and `link_time_axes`.
- `Theme`: colours and fonts for a whole plot, applied with `PlotUtils::theme` or
  `LivePlotBuilder::theme`. `Theme::dark` and `Theme::light` are built in. Colours you
  set yourself are kept.
- `SpectrogramPlotParams::fft` sets the window and hop in samples, and `smooth` blends
  between values instead of drawing blocks.
- `CompositePlot::compact` shows the time axis once under stacked plots, and
  `row_heights` sets how high each row is.
- Examples for every plot type and overlay family, three recipes (inspect a
  recording, before and after an effect, a filter design view), and
  `scripts/gallery.sh`, which runs them all and builds a gallery page.
- The `live` feature: `live::LivePlot` opens any plot, or several in one page, in a
  window and updates it while the program runs. It can replace or extend trace data,
  move markers and regions, scroll the time axis, and swap in a new figure. Live
  views take audio as it arrives: `ScrollingWaveform`, `ScrollingSpectrogram`,
  `LiveSpectrum`, `FeatureTracks` (RMS, peak and pitch) and `LevelMeter`.
  `live::Controls` puts sliders, toggles, menus and buttons beside the plot. Rust
  checks every value the page sends and can read the values at any time without
  waiting.
- The `live-streaming` feature: `live::TapExt::tap` feeds live views from an
  `audio_samples_streaming` source as it is read. The `live-device` feature lets
  the live examples play through the default output device.
- `live::Dashboard`: waveform, spectrogram, level and pitch on linked axes, with
  sound regions and onsets marked across them, for live audio or a whole
  recording. `FeatureTracks::speech` and `onsets` add the regions and onsets to
  any feature tracks.
- `LivePlot::restyle` and `set_visible` change trace properties in place.
  `LivePlot::page_errors` and `page_stats` report what the page sees.
- Examples `live_waveform`, `live_filter`, `live_before_after` and
  `live_dashboard`. In `live_filter`, sliders tune a filter while the audio
  plays, and the window shows the input and output. In `live_before_after`, one
  toggle switches between a recording and its filtered version.
- `Markers::legend_name` and `Regions::legend_name`.

### Changed

- The `plot_*` methods take no parameters; `plot_*_with(&params)` takes them.
  The `create_*_plot` functions are removed; use the trait methods.
- `PlotUtils::html` returns the page as a `String`; it cannot fail. The page
  fills the browser window and resizes with it.
- `PlotComponent` is removed: `PlotUtils` covers it, and `CompositePlot::add_plot`
  takes any plot.
- `CompositePlot` draws one Plotly figure instead of a page of frames. Plots with
  a time axis share it, so zooming one zooms all, and `CompositeLayout::Grid`
  places plots in its rows and columns.
- The overlay methods `add_rms_envelope`, `add_peak_envelope`, `add_zcr_overlay`,
  `add_energy_overlay`, `add_onset_markers`, `add_beat_markers`, `add_marker`,
  `add_shaded_region`, `overlay_contour`, `add_spectral_centroid` and
  `add_spectral_rolloff` are replaced by the `TimeOverlays` methods.
- `WaveformPlotParamsBuilder` is removed: the setters are on `WaveformPlotParams`
  (`channel_strategy` is now `channels`). The `with_*` setters of
  `PhaseSpectrumParams` and `LissajousParams` drop the `with_` prefix.
- `PlotParams::show_legend` is an `Option<bool>`: by default Plotly shows the
  legend when there is more than one named trace. `grid` defaults to `true`.
- `SpectrogramPlotParams::colormap` is a `Colormap`.
- Mel spectrograms have a mel-spaced frequency axis and log-frequency and
  gammatone spectrograms a log axis, all labelled in Hz. The colour bar names the
  value type, such as "Power (dB)".
- The magnitude spectrum applies a Hann window by default (`window_type` was
  ignored before), scales magnitudes so a sine of amplitude `A` reads `A`, and
  draws values more than `top_db` (120) dB below the peak at that level.
- `LissajousParams::max_points` defaults to 50 000. The plot draws a line from
  sample to sample (dots when it skips samples), with equal axis scales and
  guides for identical and opposite channels.
- `plotly` and `base64` are no longer dependencies.

### Removed

- Options that had no effect: `WaveformPlotParams::line_style` and `save_path`,
  `PlotParams::super_title`, `FontSizes::super_title`,
  `MagnitudeSpectrumParams::frame_position`, and the `PlotType` enum.

### Fixed

- A slider beside a live plot can be dragged while each value calls
  `LivePlot::set_figure`. Each new figure rebuilt the controls, which ended the drag.
- Waveform `color` and `line_width` are applied, and so are the grid and font
  size settings of every plot.
- Spectrogram overlays given in Hz land on the frequency axis in its unit; on a
  kHz axis they used to be drawn far off the plot.
- Waveform decimation spreads its bins evenly. The last bin used to take every
  leftover sample, which drew a spike at the end of long waveforms.
- The `dsp_overlays` functions use only windows that lie fully inside the signal.
  Zero-padded windows past the end used to add points after the audio ends, with
  falling RMS and flat peak values. Audio shorter than one window gives one value.
- The `dsp_overlays` functions take `&AudioSamples<'_, T>` with any lifetime; they
  no longer need a `'static` borrow.
- `PlotUtils::save` chooses the format without regard to letter case, the same
  way for every plot type: `plot.SVG` is written as SVG.
- `matrix` plots and composite plots save as images with `static-plots`.
- Stacked plots in a `CompositePlot` have plot areas of the same width. A colour
  bar on one plot used to narrow only that plot, so linked time axes did not line up.
