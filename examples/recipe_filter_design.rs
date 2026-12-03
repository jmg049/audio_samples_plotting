//! Recipe: a filter design view. The frequency response of a 4th-order
//! Butterworth low-pass at 1 kHz, measured from its impulse response, and the
//! filter applied to white noise.
//!
//! ```bash
//! cargo run --example recipe_filter_design
//! ```

#[path = "support/plots.rs"]
mod plots;

use std::time::Duration;

use audio_samples::operations::traits::AudioIirFiltering;
use audio_samples::{AudioSamples, nzu, sample_rate, white_noise};
use audio_samples_plotting::{
    AudioPlotting, CompositeLayout, CompositePlot, MagnitudeSpectrumParams, PhaseSpectrumParams,
    SpectrogramPlotParams, SpectrumScaling, TimeOverlays,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let rate = sample_rate!(16000);
    let (order, cutoff) = (nzu!(4), 1000.0);

    // The impulse response: a single 1 followed by silence, through the filter.
    let mut impulse = vec![0.0f64; 4096];
    impulse[0] = 1.0;
    let impulse = AudioSamples::new_mono(ndarray::Array1::from_vec(impulse), rate)?;
    let response = impulse.butterworth_lowpass(order, cutoff)?;

    // An impulse has every frequency at the same level, so the unscaled
    // spectrum of the response is the filter's gain. A rectangular window
    // keeps it exact.
    let gain = MagnitudeSpectrumParams::db()
        .title("Gain")
        .scaling(SpectrumScaling::Unscaled)
        .window(spectrograms::WindowType::Rectangular)
        .top_db(80.0)
        .log_freq(true)
        .freq_range(20.0, 8000.0)
        .y_label("Gain (dB)");
    let phase = PhaseSpectrumParams::new()
        .title("Phase")
        .unwrap(true)
        .freq_range(0.0, 4000.0);

    // White noise before and after, as spectrograms with a line at the cut-off.
    let noise = white_noise::<f64>(Duration::from_secs(2), rate, 0.3, Some(7))?;
    let filtered = noise.butterworth_lowpass(order, cutoff)?;
    let spectrogram = |title: &str| {
        SpectrogramPlotParams::linear_db()
            .title(title)
            .auto_zoom_freq(false)
    };

    let page = CompositePlot::new()
        .title("Butterworth low-pass, order 4, 1 kHz")
        .layout(CompositeLayout::Grid { rows: 2, cols: 2 })
        .add_plot(response.plot_magnitude_spectrum_with(&gain)?)
        .add_plot(response.plot_phase_spectrum_with(&phase)?)
        .add_plot(
            noise
                .plot_spectrogram_with(&spectrogram("White noise"))?
                .add_hline(cutoff, Some("1 kHz")),
        )
        .add_plot(
            filtered
                .plot_spectrogram_with(&spectrogram("Filtered noise"))?
                .add_hline(cutoff, Some("1 kHz")),
        )
        .build()?;
    plots::keep("recipe_filter_design", &page)?;
    Ok(())
}
