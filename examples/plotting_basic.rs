#[path = "support/plots.rs"]
mod plots;

fn main() -> audio_samples::AudioSampleResult<()> {
    use audio_samples::{AudioStatistics, sample_rate};
    use audio_samples_plotting::{
        AudioPlotting, PlotParams, PlotUtils, WaveformPlotParams,
        spectrograms::SpectrogramPlotParams,
    };

    println!("Creating test audio signal...");
    let duration = std::time::Duration::from_secs(1);
    let audio = audio_samples::stereo_sine_wave::<f64>(440.0, duration, sample_rate!(44100), 0.5);

    println!(
        "Audio stats: {} channels, {} samples, peak = {}",
        audio.num_channels(),
        audio.len(),
        audio.peak()
    );

    // Test waveform plot
    println!("\nCreating waveform plot...");
    let waveform_params = WaveformPlotParams::new(
        &PlotParams::new(
            Some("Test Waveform".to_string()),
            Some("Time (s)".to_string()),
            Some("Amplitude".to_string()),
            None,
            true,
            Some("Channels".to_string()),
            None,
            true,
        ),
        Some(audio_samples_plotting::ChannelManagementStrategy::Separate(
            audio_samples_plotting::Layout::Vertical,
        )),
        None,
        None,
        None,
        false,
        None,
    );

    let waveform_plot = audio
        .plot_waveform(&waveform_params)
        .expect("Failed to create waveform plot");
    // Render to an in-memory HTML string instead of writing to disk.
    let waveform_html = waveform_plot
        .html()
        .expect("Failed to render waveform plot");
    println!(
        "Rendered waveform plot ({} bytes of HTML)",
        waveform_html.len()
    );
    assert!(
        !waveform_html.is_empty() && waveform_html.contains("plotly"),
        "waveform plot HTML should be a non-empty Plotly document"
    );

    // Test spectrogram plot
    println!("\nCreating spectrogram plot...");
    let spec_params = SpectrogramPlotParams::mel_db();
    let spec_plot = audio
        .plot_spectrogram(&spec_params)
        .expect("Failed to create spectrogram plot");
    let spec_html = spec_plot.html().expect("Failed to render spectrogram plot");
    plots::keep("plotting_basic", &spec_html);
    println!(
        "Rendered spectrogram plot ({} bytes of HTML)",
        spec_html.len()
    );
    assert!(
        !spec_html.is_empty() && spec_html.contains("plotly"),
        "spectrogram plot HTML should be a non-empty Plotly document"
    );
    Ok(())
}
