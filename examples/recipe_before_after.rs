//! Recipe: compare before and after an effect. A 4th-order Butterworth
//! high-pass filter at 120 Hz removes the 50 Hz mains hum from a recording; the page shows both versions
//! side by side, with the hum visible in the spectrum before and gone after.
//!
//! ```bash
//! cargo run --example recipe_before_after
//! ```

#[path = "support/plots.rs"]
mod plots;

use std::time::Duration;

use audio_samples::operations::traits::AudioIirFiltering;
use audio_samples::utils::generation::{ExampleClip, example_clip};
use audio_samples::{nzu, sample_rate};
use audio_samples_plotting::{
    AudioPlotting, CompositeLayout, CompositePlot, MagnitudeSpectrumParams, TimeOverlays,
    WaveformPlotParams,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let before = example_clip::<f64>(
        ExampleClip::NoisyRecording,
        Duration::from_secs(4),
        sample_rate!(16000),
    )?;
    let after = before.butterworth_highpass(nzu!(4), 120.0)?;

    let waveform = |title: &str| WaveformPlotParams::new().title(title);
    // The same axis range for both spectra, so they compare directly.
    let spectrum = |title: &str| {
        MagnitudeSpectrumParams::db()
            .title(title)
            .log_freq(true)
            .freq_range(20.0, 8000.0)
            .top_db(100.0)
    };

    let page = CompositePlot::new()
        .title("High-pass filter at 120 Hz")
        .layout(CompositeLayout::Grid { rows: 2, cols: 2 })
        .add_plot(
            before
                .plot_waveform_with(&waveform("Before"))?
                .add_vline(1.0, Some("1 s")),
        )
        .add_plot(
            after
                .plot_waveform_with(&waveform("After"))?
                .add_vline(1.0, Some("1 s")),
        )
        .add_plot(before.plot_magnitude_spectrum_with(&spectrum("Spectrum before: hum at 50 Hz"))?)
        .add_plot(after.plot_magnitude_spectrum_with(&spectrum("Spectrum after"))?)
        .build()?;
    plots::keep("recipe_before_after", &page)?;
    Ok(())
}
