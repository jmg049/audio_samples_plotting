# audio_samples_plotting

Interactive plots of [`audio_samples`](https://docs.rs/audio_samples) audio, drawn with
[Plotly](https://docs.rs/plotly) as self-contained HTML pages.

It draws:

- waveforms, with overlays such as envelopes, onset and beat markers, lines and shaded regions;
- spectrograms on linear, log-frequency, mel and gammatone scales, with contours such as a pitch track;
- magnitude and phase spectra;
- Lissajous (stereo X-Y) plots;
- any feature matrix with labelled axes (`matrix`);
- several plots together in one page (`CompositePlot`).

`dsp_overlays` computes the feature tracks for the overlays: windowed RMS, peak,
zero-crossing rate, energy, spectral centroid and rolloff.

## Installation

```bash
cargo add audio_samples audio_samples_plotting
```

## Example

```rust
use audio_samples::{sample_rate, sine_wave};
use audio_samples_plotting::{AudioPlotting, PlotUtils, WaveformPlotParams};
use std::time::Duration;

let audio = sine_wave::<f64>(440.0, Duration::from_millis(100), sample_rate!(44100), 0.8);
let plot = audio.plot_waveform(&WaveformPlotParams::default())?;
plot.save("waveform.html")?;
```

`AudioPlotting` adds the plot methods to `AudioSamples`; import it to use them. Every
plot implements `PlotUtils`: `html()` returns the page and `save()` writes it to a file.

## Features

| Feature | What it adds |
|---|---|
| `html_view` | `PlotUtils::show` opens a plot in a native window through [`html_view`](https://docs.rs/html_view) |
| `static-plots` | `save` also writes PNG, SVG, JPEG and WebP. Needs a browser and WebDriver at build time; see [PLOTTING.md](PLOTTING.md) |
| `educational` | `educational::install_waveform_panels` adds before and after waveform panels to the explanation documents of `audio_samples::educational` |

## Examples

The `examples/` folder has one program per plot type. Run one with:

```bash
cargo run --example plotting_basic
```

Set `AUDIO_SAMPLES_EXAMPLE_PLOTS` to a folder to keep the HTML they draw.

## Licence

MIT
