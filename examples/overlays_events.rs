//! Event overlays: onsets and beats from core, speech regions from core's voice
//! activity detector, and single lines and spans.
//!
//! ```bash
//! cargo run --example overlays_events
//! ```

#[path = "support/plots.rs"]
mod plots;

use std::time::Duration;

use audio_samples::operations::beat::BeatTrackingConfig;
use audio_samples::operations::onset::OnsetDetectionConfig;
use audio_samples::operations::traits::{
    AudioBeatTracking, AudioOnsetDetection, AudioVoiceActivityDetection,
};
use audio_samples::operations::types::VadConfig;
use audio_samples::sample_rate;
use audio_samples::utils::generation::{ExampleClip, example_clip};
use audio_samples_plotting::{AudioPlotting, Markers, Regions, TimeOverlays, WaveformPlotParams};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Onsets and beats of a drum loop at 110 BPM.
    let drums = example_clip::<f64>(
        ExampleClip::DrumLoop,
        Duration::from_secs(4),
        sample_rate!(22050),
    )?;
    let onsets = drums.detect_onsets(&OnsetDetectionConfig::default())?;
    let beats = drums.detect_beats(&BeatTrackingConfig::new(
        110.0,
        None,
        OnsetDetectionConfig::default(),
    ))?;
    let plot = drums
        .plot_waveform_with(&WaveformPlotParams::new().title("Detected onsets and beats"))?
        .add_markers(Markers::onsets(onsets))
        .add_markers(Markers::beats(beats.beat_times));
    plots::keep("overlays_onsets_beats", &plot)?;

    // Speech regions found by voice activity detection, shaded.
    let speech = example_clip::<f64>(
        ExampleClip::NoisyRecording,
        Duration::from_secs(6),
        sample_rate!(16000),
    )?;
    // The noise sits near -35 dBFS, so the threshold goes above it.
    let mut vad = VadConfig::default();
    vad.energy_threshold_db = -28.0;
    let regions = speech.speech_regions(&vad)?;
    let speech_regions = Regions::from_sample_ranges("Speech", &regions, speech.sample_rate_hz())?;
    let plot = speech
        .plot_waveform_with(
            &WaveformPlotParams::new().title("Voice activity in a noisy recording"),
        )?
        .add_regions(speech_regions);
    plots::keep("overlays_vad", &plot)?;

    // Single lines and spans, labelled.
    let plot = drums
        .plot_waveform_with(&WaveformPlotParams::new().title("Hand-placed lines and spans"))?
        .add_vline(0.545, Some("snare"))
        .add_hline(0.5, Some("half scale"))
        .add_region(1.0, 1.5, Some("bar 2"));
    plots::keep("overlays_lines", &plot)?;
    Ok(())
}
