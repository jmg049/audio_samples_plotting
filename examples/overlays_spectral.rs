//! Spectral overlays on a spectrogram: spectral centroid and rolloff, and a
//! pitch track from core.
//!
//! ```bash
//! cargo run --example overlays_spectral
//! ```

#[path = "support/plots.rs"]
mod plots;

use std::time::Duration;

use audio_samples::operations::traits::AudioPitchAnalysis;
use audio_samples::operations::types::PitchDetectionMethod;
use audio_samples::utils::generation::{ExampleClip, example_clip};
use audio_samples::{chirp, nzu, sample_rate};
use audio_samples_plotting::{AudioPlotting, SpectrogramPlotParams, TimeOverlays, Track};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // A rising tone with its centroid and 85% rolloff: both follow the tone.
    let sweep = chirp::<f64>(
        200.0,
        2000.0,
        Duration::from_secs(3),
        sample_rate!(16000),
        0.5,
    )?;
    let (window, hop) = (nzu!(2048), nzu!(512));
    let params = SpectrogramPlotParams::linear_db().title("Chirp from 200 Hz to 2 kHz");
    let plot = sweep
        .plot_spectrogram_with(&params)?
        .add_track(Track::spectral_centroid(&sweep, window, hop))
        .add_track(Track::spectral_rolloff(&sweep, window, hop, 0.85));
    plots::keep("overlays_centroid_rolloff", &plot)?;

    // A pitch track over the speech clip. `track_pitch` gives each frame's
    // start time; half a window later is the frame centre, where the
    // spectrogram column for that time is.
    let speech = example_clip::<f64>(
        ExampleClip::Speech,
        Duration::from_secs(3),
        sample_rate!(16000),
    )?;
    let (window, hop) = (nzu!(1024), nzu!(256));
    let contour = speech.track_pitch(window, hop, PitchDetectionMethod::Yin, 0.15, 80.0, 500.0)?;
    let half_window = window.get() as f64 / 2.0 / speech.sample_rate_hz();
    let pitch = Track::pitch(
        contour
            .frames()
            .iter()
            .map(|f| (f.time + half_window, f.frequency)),
    );
    let params = SpectrogramPlotParams::linear_db()
        .title("Speech with its pitch track")
        .freq_range(0.0, 1500.0);
    let plot = speech.plot_spectrogram_with(&params)?.add_track(pitch);
    plots::keep("overlays_pitch", &plot)?;
    Ok(())
}
