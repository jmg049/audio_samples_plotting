//! Recipe: inspect a recording. One page with the waveform, where speech is,
//! how loud it is, and the spectrogram with the pitch track, on one time axis.
//!
//! ```bash
//! cargo run --example recipe_inspect_recording
//! ```

#[path = "support/plots.rs"]
mod plots;

use std::time::Duration;

use audio_samples::operations::traits::{AudioPitchAnalysis, AudioVoiceActivityDetection};
use audio_samples::operations::types::{PitchDetectionMethod, VadConfig};
use audio_samples::utils::generation::{ExampleClip, example_clip};
use audio_samples::{nzu, sample_rate};
use audio_samples_plotting::{
    AudioPlotting, CompositePlot, Regions, SpectrogramPlotParams, TimeOverlays, Track,
    WaveformPlotParams,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Stand-in for a file read with audio_samples_io: speech with noise and hum.
    let audio = example_clip::<f64>(
        ExampleClip::NoisyRecording,
        Duration::from_secs(6),
        sample_rate!(16000),
    )?;
    let rate = audio.sample_rate_hz();

    // Core does the analysis.
    let mut vad = VadConfig::default();
    vad.energy_threshold_db = -28.0; // above the noise floor of this recording
    let speech = audio.speech_regions(&vad)?;
    let (window, hop) = (nzu!(1024), nzu!(256));
    let contour = audio.track_pitch(window, hop, PitchDetectionMethod::Yin, 0.15, 80.0, 500.0)?;
    let half_window = window.get() as f64 / 2.0 / rate;

    // This crate draws it.
    let waveform = audio
        .plot_waveform_with(&WaveformPlotParams::new().title("Waveform, speech regions and RMS"))?
        .add_regions(Regions::from_sample_ranges("Speech", &speech, rate)?)
        .add_track(Track::rms(&audio, window, hop));
    let spectrogram = audio
        .plot_spectrogram_with(
            &SpectrogramPlotParams::linear_db()
                .title("Spectrogram and pitch")
                .freq_range(0.0, 2000.0),
        )?
        .add_track(Track::pitch(
            contour
                .frames()
                .iter()
                .map(|f| (f.time + half_window, f.frequency)),
        ));

    let page = CompositePlot::new()
        .title("Noisy recording")
        .add_plot(waveform)
        .add_plot(spectrogram)
        .build()?;
    plots::keep("recipe_inspect_recording", &page)?;
    Ok(())
}
