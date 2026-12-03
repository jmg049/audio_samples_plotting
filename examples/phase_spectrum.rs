//! Phase spectrum plots: wrapped phase, and unwrapped phase that shows a delay.
//!
//! ```bash
//! cargo run --example phase_spectrum
//! ```

#[path = "support/plots.rs"]
mod plots;

use audio_samples::{AudioSamples, sample_rate};
use audio_samples_plotting::{AudioPlotting, PhaseSpectrumParams};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // A click 20 samples into a 512-sample buffer. A delay of d samples gives
    // a phase that falls in a straight line, by 2π·d over the full sample rate.
    let mut samples = vec![0.0f64; 512];
    samples[20] = 1.0;
    let click = AudioSamples::new_mono(ndarray::Array1::from_vec(samples), sample_rate!(8000))?;

    let wrapped = PhaseSpectrumParams::new().title("Click after 20 samples, wrapped phase");
    plots::keep("phase_spectrum", &click.plot_phase_spectrum_with(&wrapped)?)?;

    let unwrapped = PhaseSpectrumParams::new()
        .title("Click after 20 samples, unwrapped phase")
        .unwrap(true);
    plots::keep(
        "phase_spectrum_unwrapped",
        &click.plot_phase_spectrum_with(&unwrapped)?,
    )?;
    Ok(())
}
