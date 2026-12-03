//! Several plots in one page: a waveform above its spectrogram with linked time
//! axes, and a grid of four views of one signal.
//!
//! ```bash
//! cargo run --example composite
//! ```

#[path = "support/plots.rs"]
mod plots;

use std::time::Duration;

use audio_samples::utils::generation::{ExampleClip, example_clip};
use audio_samples::{nzu, sample_rate};
use audio_samples_plotting::{
    AudioPlotting, CompositeLayout, CompositePlot, MagnitudeSpectrumParams, Markers,
    SpectrogramPlotParams, TimeOverlays, Track, WaveformPlotParams,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let clip = example_clip::<f64>(
        ExampleClip::ChordsAndDrums,
        Duration::from_secs(4),
        sample_rate!(22050),
    )?;

    // Zooming either plot zooms both, so the hits line up with the spectrogram.
    let waveform = clip
        .plot_waveform_with(&WaveformPlotParams::new().title("Waveform"))?
        .add_track(Track::rms(&clip, nzu!(1024), nzu!(256)));
    let spectrogram = clip
        .plot_spectrogram_with(&SpectrogramPlotParams::mel_db().title("Mel spectrogram"))?
        .add_markers(Markers::beats(
            (0..8).map(|i| f64::from(i) * 60.0 / 110.0).collect(),
        ));
    let page = CompositePlot::new()
        .title("Chords and drums")
        .add_plot(waveform)
        .add_plot(spectrogram)
        .build()?;
    plots::keep("composite", &page)?;

    // A 2 by 2 grid: waveform, spectrum, and linear and mel spectrograms.
    let grid = CompositePlot::new()
        .title("Four views of one clip")
        .layout(CompositeLayout::Grid { rows: 2, cols: 2 })
        .add_plot(clip.plot_waveform_with(&WaveformPlotParams::new().title("Waveform"))?)
        .add_plot(
            clip.plot_magnitude_spectrum_with(
                &MagnitudeSpectrumParams::db()
                    .title("Spectrum")
                    .log_freq(true)
                    .freq_range(40.0, 10000.0),
            )?,
        )
        .add_plot(
            clip.plot_spectrogram_with(&SpectrogramPlotParams::linear_db().title("Spectrogram"))?,
        )
        .add_plot(
            clip.plot_phase_spectrum_with(
                &audio_samples_plotting::PhaseSpectrumParams::new()
                    .title("Phase")
                    .freq_range(0.0, 500.0),
            )?,
        )
        .build()?;
    plots::keep("composite_grid", &grid)?;
    Ok(())
}
