//! Waveform plots: the one-line default, styling, and the ways to show stereo.
//!
//! ```bash
//! cargo run --example waveform
//! ```

#[path = "support/plots.rs"]
mod plots;

use std::time::Duration;

use audio_samples::sample_rate;
use audio_samples::utils::generation::{ExampleClip, example_clip};
use audio_samples_plotting::{
    AudioPlotting, ChannelManagementStrategy, Layout, WaveformPlotParams,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // A drum loop: sharp hits that decay.
    let drums = example_clip::<f32>(
        ExampleClip::DrumLoop,
        Duration::from_secs(4),
        sample_rate!(22050),
    )?;

    // The default plot.
    plots::keep("waveform", &drums.plot_waveform()?)?;

    // Title, colour and line width.
    let params = WaveformPlotParams::new()
        .title("Drum loop, 110 BPM")
        .color("#2a6f97")
        .line_width(0.8);
    plots::keep("waveform_styled", &drums.plot_waveform_with(&params)?)?;

    // Stereo with chords on the left and drums on the right: one panel per
    // channel (the default), panels side by side, or both on one pair of axes.
    let stereo = plots::stereo_clip()?;
    plots::keep("waveform_stereo_panels", &stereo.plot_waveform()?)?;
    let side_by_side =
        WaveformPlotParams::new().channels(ChannelManagementStrategy::Separate(Layout::Horizontal));
    plots::keep(
        "waveform_stereo_side_by_side",
        &stereo.plot_waveform_with(&side_by_side)?,
    )?;
    let overlap = WaveformPlotParams::new().channels(ChannelManagementStrategy::Overlap);
    plots::keep(
        "waveform_stereo_overlap",
        &stereo.plot_waveform_with(&overlap)?,
    )?;
    Ok(())
}
