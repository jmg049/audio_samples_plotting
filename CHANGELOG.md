# Changelog

All notable changes to this project are documented here.

## Unreleased

### Added

- First release. The plotting code of `audio_samples` (its `operations::plotting`
  module and the `plotting`, `static-plots` and `html_view` features) is now this
  crate. The plot types, parameters and functions keep their names. Import
  `AudioPlotting`, `PlotUtils` and the plot types from `audio_samples_plotting`
  instead of `audio_samples::operations`.
- The `educational` feature: `educational::install_waveform_panels` draws the before
  and after waveform panels of `audio_samples` explanation documents, which
  `audio_samples` drew itself when its `plotting` feature was on.

### Fixed

- Waveform decimation spreads its bins evenly. The last bin used to take every
  leftover sample, which drew a spike at the end of long waveforms.
- The `dsp_overlays` functions use only windows that lie fully inside the signal.
  Zero-padded windows past the end used to add points after the audio ends, with
  falling RMS and flat peak values. Audio shorter than one window gives one value.
- The `dsp_overlays` functions take `&AudioSamples<'_, T>` with any lifetime; they
  no longer need a `'static` borrow.

- `PlotUtils::save` with `static-plots` chooses the image format without regard to
  letter case: `plot.SVG` is written as SVG, not PNG.
