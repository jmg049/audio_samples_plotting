# audio_samples_plotting

Interactive plots of [`audio_samples`](https://docs.rs/audio_samples) audio, drawn with
[Plotly](https://plotly.com/javascript/) as self-contained HTML pages.

## Installation

```bash
cargo add audio_samples audio_samples_plotting
```

## Example

```rust
use audio_samples::{nzu, sample_rate, sine_wave};
use audio_samples_plotting::{AudioPlotting, Markers, PlotUtils, TimeOverlays, Track};
use std::time::Duration;

let audio = sine_wave::<f64>(440.0, Duration::from_secs(1), sample_rate!(44100), 0.8)?;

// One line: a waveform with default settings.
audio.plot_waveform()?.save("waveform.html")?;

// Overlays: an RMS track and two onset markers.
let plot = audio
    .plot_waveform()?
    .add_track(Track::rms(&audio, nzu!(2048), nzu!(512)))
    .add_markers(Markers::onsets(vec![0.25, 0.5]));
plot.save("waveform_rms.html")?;
```

`AudioPlotting` adds the plot methods to `AudioSamples`. Each has a default form,
such as `plot_spectrogram()`, and a form that takes parameters, such as
`plot_spectrogram_with(&params)`. Every plot implements `PlotUtils`: `html()` returns
the page, `save()` writes it to a file, and `figure()` gives the Plotly figure as
JSON so you can change anything Plotly supports.

## What it draws

| Plot | Method | Example |
|---|---|---|
| Waveform | `plot_waveform` | `waveform` |
| Spectrogram: linear, log, mel, gammatone | `plot_spectrogram` | `spectrogram` |
| Magnitude spectrum | `plot_magnitude_spectrum` | `spectrum` |
| Phase spectrum | `plot_phase_spectrum` | `phase_spectrum` |
| Lissajous (stereo X-Y) | `plot_lissajous` | `lissajous` |
| Any feature matrix, with labelled axes | `matrix::plot_matrix` | `matrix` |
| Several plots in one page, time axes linked | `CompositePlot` | `composite` |

Waveforms and spectrograms take overlays (the `TimeOverlays` trait). Core computes the
features; this crate draws them.

| Overlay | Example |
|---|---|
| RMS, peak, energy, zero-crossing rate, any envelope | `overlays_levels` |
| Onsets, beats, speech regions, single lines and spans | `overlays_events` |
| Spectral centroid and rolloff, pitch track | `overlays_spectral` |

Three recipes put these together:

- `recipe_inspect_recording`: waveform with speech regions and RMS, above a
  spectrogram with the pitch track.
- `recipe_before_after`: a recording before and after a high-pass filter, with
  waveforms and spectra side by side.
- `recipe_filter_design`: a filter's gain and phase, and the filter applied to noise.

## Themes

`theme` restyles any finished plot: background, text, grid, line colours and colour
scale. Colours you chose yourself stay as they are. `compact` and `row_heights` arrange
stacked plots around one time axis.

```rust
use audio_samples::{sample_rate, sine_wave};
use audio_samples_plotting::{AudioPlotting, CompositePlot, PlotUtils, Theme};
use std::time::Duration;

let audio = sine_wave::<f64>(440.0, Duration::from_secs(1), sample_rate!(44100), 0.8)?;
let page = CompositePlot::new()
    .add_plot(audio.plot_waveform()?)
    .add_plot(audio.plot_spectrogram()?)
    .compact(true)
    .row_heights([1.0, 2.0])
    .build()?
    .theme(&Theme::dark());
page.save("recording.html")?;
```

`Theme::light()` suits documents and print. Every field of a `Theme` can be changed.
Live plots take one through `LivePlotBuilder::theme`, which also colours the controls.

## Live plots

With the `live` feature, a plot can change while your program runs. `LivePlot` opens
any plot in a window and updates it in place: new data, markers, scrolling, or a whole
new figure. Live views take audio as it arrives and draw it: a scrolling waveform and
spectrogram, a spectrum, level and pitch tracks, a level meter, and a dashboard of
all of these. Sliders, toggles, menus and buttons sit beside the plot, and your
program reads their values while it runs.

```rust
use audio_samples_plotting::live::{Controls, LivePlot, ScrollingWaveform, Slider};
use std::time::Duration;

let rate = audio_samples::sample_rate!(16000);
let waveform = ScrollingWaveform::new(rate, Duration::from_secs(3));
let controls = Controls::new().slider("gain", Slider::new(0.0, 1.0).value(0.5));
let live = LivePlot::builder()
    .add_view(&waveform)
    .controls(controls.clone())
    .open()?;

while live.is_open() {
    let gain = controls.get::<f64>("gain").unwrap_or(0.5);
    // ... make or read the next chunk of audio, then:
    // waveform.push(&chunk)?;
}
```

Feeding a view or reading a control never waits for the window, so both are safe on
an audio thread. The window gets only what changed, as binary arrays. If it falls
behind, it skips frames instead of building a backlog.

| Example | What it shows | Features |
|---|---|---|
| `live_waveform` | A scrolling waveform, level and pitch tracks, and a level meter | `live` |
| `live_filter` | A filter tuned with sliders while the audio plays: input and output waveforms and spectrograms, and the output spectrum | `live-streaming`, or `live-device` to hear it |
| `live_before_after` | A recording before and after a filter, with an A/B switch | `live` |
| `live_dashboard` | Waveform, spectrogram, level, pitch, sound regions and onsets, for a whole recording or live (`-- --live`) | `live` |

Run one with `cargo run --example live_filter --features live-streaming`.

## Gallery

Run one example with `cargo run --example waveform`. To see every plot, build the
gallery:

```bash
scripts/gallery.sh
# then open target/gallery/index.html
```

It runs all the examples except the live ones and writes one page per plot, with
an index page that shows them all. The pages load Plotly.js from its CDN, so viewing them needs
network access.

## Features

| Feature | What it adds |
|---|---|
| `html_view` | `PlotUtils::show` opens a plot in a native window through [`html_view`](https://docs.rs/html_view) |
| `static-plots` | `save` also writes PNG, SVG, JPEG and WebP. Needs a browser and WebDriver at build time; see [PLOTTING.md](PLOTTING.md) |
| `educational` | `educational::install_waveform_panels` adds before and after waveform panels to the explanation documents of `audio_samples::educational` |
| `live` | `live::LivePlot`, the live views and the controls; see [Live plots](#live-plots) |
| `live-streaming` | `live::TapExt::tap` feeds live views from an `audio_samples_streaming` source as it is read |
| `live-device` | The live examples play through the default output device |

## Licence

MIT
