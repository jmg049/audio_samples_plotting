//! Spectrogram plots: the mel default, linear and logarithmic frequency, a fixed
//! frequency range, and stereo.
//!
//! ```bash
//! cargo run --example spectrogram
//! ```

#[path = "support/plots.rs"]
mod plots;

use std::time::Duration;

use audio_samples::utils::generation::{ExampleClip, example_clip};
use audio_samples::{nzu, sample_rate};
use audio_samples_plotting::{AudioPlotting, Colormap, SpectrogramPlotParams, SpectrogramType};
use spectrograms::{LogHzParams, LogParams};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let speech = example_clip::<f32>(
        ExampleClip::Speech,
        Duration::from_secs(3),
        sample_rate!(16000),
    )?;

    // The default: mel bands in decibels, zoomed to where the energy is.
    plots::keep("spectrogram", &speech.plot_spectrogram()?)?;

    // Linear frequency in decibels over a fixed range, with another colour scale.
    let linear = SpectrogramPlotParams::linear_db()
        .title("Speech, 0 to 4 kHz")
        .freq_range(0.0, 4000.0)
        .colormap(Colormap::Magma);
    plots::keep(
        "spectrogram_linear",
        &speech.plot_spectrogram_with(&linear)?,
    )?;

    // Logarithmic frequency: 96 bins from 50 Hz to 8 kHz.
    let log = SpectrogramPlotParams::new()
        .title("Speech, logarithmic frequency")
        .spectrogram_type(SpectrogramType::LogFreqDb {
            loghz_params: LogHzParams::new(nzu!(96), 50.0, 8000.0)?,
            db_params: LogParams::new(-80.0)?,
        })
        .auto_zoom_freq(false);
    plots::keep("spectrogram_log", &speech.plot_spectrogram_with(&log)?)?;

    // Stereo: one panel per channel, sharing one colour bar.
    let stereo = plots::stereo_clip()?;
    let params = SpectrogramPlotParams::linear_db().freq_range(0.0, 5000.0);
    plots::keep(
        "spectrogram_stereo",
        &stereo.plot_spectrogram_with(&params)?,
    )?;
    Ok(())
}
