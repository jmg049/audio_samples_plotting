//! Shared by the examples. `keep` checks a plot renders and, when the
//! `AUDIO_SAMPLES_EXAMPLE_PLOTS` variable names a folder, writes its page there
//! as `<name>.html`. `scripts/gallery.sh` uses that to build the gallery.

use audio_samples_plotting::PlotUtils;

/// Renders `plot`, checks the page, and writes it to the plot folder if one is set.
pub fn keep(name: &str, plot: &impl PlotUtils) -> std::io::Result<()> {
    let page = plot.html();
    assert!(page.contains("Plotly.newPlot"), "{name} did not render");
    let traces = plot.figure()["data"].as_array().map_or(0, Vec::len);
    println!("{name}: {traces} traces");
    if let Some(dir) = std::env::var_os("AUDIO_SAMPLES_EXAMPLE_PLOTS") {
        std::fs::create_dir_all(&dir)?;
        std::fs::write(
            std::path::Path::new(&dir).join(format!("{name}.html")),
            page,
        )?;
    }
    Ok(())
}

/// Two seconds of stereo test audio with different channels: chords on the
/// left, a drum loop on the right.
#[allow(dead_code)]
pub fn stereo_clip() -> audio_samples::AudioSamples<'static, f32> {
    use audio_samples::utils::generation::{ExampleClip, example_clip};
    let rate = audio_samples::sample_rate!(22050);
    let length = std::time::Duration::from_secs(2);
    let left = example_clip::<f32>(ExampleClip::Chords, length, rate);
    let right = example_clip::<f32>(ExampleClip::DrumLoop, length, rate);
    let channels = ndarray::stack(
        ndarray::Axis(0),
        &[
            left.as_mono().expect("clips are mono").view(),
            right.as_mono().expect("clips are mono").view(),
        ],
    )
    .expect("the clips have the same length");
    audio_samples::AudioSamples::new_multi_channel(channels, rate).expect("valid stereo audio")
}
