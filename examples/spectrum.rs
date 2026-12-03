//! Magnitude spectrum plots: decibels, a logarithmic frequency axis and magnitudes.
//!
//! ```bash
//! cargo run --example spectrum
//! ```

#[path = "support/plots.rs"]
mod plots;

use std::time::Duration;

use audio_samples::utils::generation::{ExampleClip, example_clip};
use audio_samples::{sample_rate, square_wave_bandlimited};
use audio_samples_plotting::{AudioPlotting, MagnitudeSpectrumParams};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // A band-limited square wave: odd harmonics falling as 1/n.
    let square =
        square_wave_bandlimited::<f64>(220.0, Duration::from_secs(1), sample_rate!(22050), 0.5)?;

    // The default: decibels on a linear frequency axis.
    plots::keep("spectrum", &square.plot_magnitude_spectrum()?)?;

    // Magnitudes up to 3 kHz: the harmonics at 1, 1/3, 1/5, ... of the fundamental.
    let linear = MagnitudeSpectrumParams::linear()
        .title("Square wave, 220 Hz")
        .freq_range(0.0, 3000.0);
    plots::keep(
        "spectrum_linear",
        &square.plot_magnitude_spectrum_with(&linear)?,
    )?;

    // A chord progression on a logarithmic frequency axis.
    let chords = example_clip::<f64>(
        ExampleClip::Chords,
        Duration::from_secs(4),
        sample_rate!(22050),
    )?;
    let log = MagnitudeSpectrumParams::db()
        .title("Chords, logarithmic frequency")
        .log_freq(true)
        .freq_range(50.0, 8000.0)
        .top_db(80.0);
    plots::keep("spectrum_log", &chords.plot_magnitude_spectrum_with(&log)?)?;
    Ok(())
}
