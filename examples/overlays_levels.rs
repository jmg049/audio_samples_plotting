//! Level overlays on a waveform: RMS, peak, energy, zero-crossing rate, and an
//! envelope computed by core.
//!
//! ```bash
//! cargo run --example overlays_levels
//! ```

#[path = "support/plots.rs"]
mod plots;

use std::time::Duration;

use audio_samples::operations::traits::AudioEnvelopes;
use audio_samples::utils::generation::{ExampleClip, example_clip};
use audio_samples::{NdResult, nzu, sample_rate};
use audio_samples_plotting::{AudioPlotting, TimeOverlays, Track, WaveformPlotParams};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let drums = example_clip::<f64>(
        ExampleClip::DrumLoop,
        Duration::from_secs(3),
        sample_rate!(22050),
    )?;
    let (window, hop) = (nzu!(1024), nzu!(256));
    let title = |t: &str| WaveformPlotParams::new().title(t);

    // RMS and peak share the amplitude axis.
    let plot = drums
        .plot_waveform_with(&title("RMS and peak of each 46 ms window"))?
        .add_track(Track::rms(&drums, window, hop))
        .add_track(Track::peak(&drums, window, hop));
    plots::keep("overlays_rms_peak", &plot)?;

    // Energy and zero-crossing rate are on other scales, so they get the
    // second axis on the right.
    let plot = drums
        .plot_waveform_with(&title(
            "Zero-crossing rate: high for the hi-hat, low for the kick",
        ))?
        .add_track(Track::zero_crossing_rate(&drums, window, hop));
    plots::keep("overlays_zcr", &plot)?;
    let plot = drums
        .plot_waveform_with(&title("Energy of each window"))?
        .add_track(Track::energy(&drums, window, hop));
    plots::keep("overlays_energy", &plot)?;

    // Any envelope from core: the analytic (Hilbert) envelope, one value per sample.
    if let NdResult::Mono(envelope) = drums.analytic_envelope() {
        let track = Track::from_samples(
            "Analytic envelope",
            &envelope.to_vec(),
            drums.sample_rate_hz(),
        )?
        .color("#d62728")
        .width(1.0);
        let plot = drums
            .plot_waveform_with(&title("Analytic envelope"))?
            .add_track(track);
        plots::keep("overlays_envelope", &plot)?;
    }

    // Short windows follow the hits closely; long windows smooth them out.
    let plot = drums
        .plot_waveform_with(&title("RMS with short and long windows"))?
        .add_track(
            Track::rms(&drums, nzu!(256), nzu!(64))
                .name("RMS, 12 ms")
                .width(1.0),
        )
        .add_track(
            Track::rms(&drums, nzu!(4096), nzu!(512))
                .name("RMS, 186 ms")
                .color("#8b0000")
                .width(3.0),
        );
    plots::keep("overlays_window_sizes", &plot)?;
    Ok(())
}
