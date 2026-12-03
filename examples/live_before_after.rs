//! Before and after a filter, with an A/B switch: a noisy recording and the same
//! recording through a 120 Hz high-pass filter. The window shows one waveform panel and
//! one spectrogram panel on linked time axes. The "B: after" toggle swaps both panels
//! between the original (A) and the filtered audio (B), so the difference stands out.
//!
//! ```sh
//! cargo run --example live_before_after --features live
//! cargo run --example live_before_after --features live -- --seconds 10
//! ```

use std::time::{Duration, Instant};

use audio_samples::operations::traits::AudioIirFiltering;
use audio_samples::utils::generation::{ExampleClip, example_clip};
use audio_samples::{nzu, sample_rate};
use audio_samples_plotting::live::{Controls, LivePlot};
use audio_samples_plotting::{
    AudioPlotting, CompositePlot, PlotUtils, SpectrogramPlotParams, WaveformPlotParams,
};
use serde_json::json;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let seconds = std::env::args()
        .skip_while(|a| a != "--seconds")
        .nth(1)
        .map(|s| s.parse::<f64>())
        .transpose()?;

    let before = example_clip::<f64>(
        ExampleClip::NoisyRecording,
        Duration::from_secs(6),
        sample_rate!(16000),
    )?;
    let after = before.butterworth_highpass(nzu!(4), 120.0)?;

    // One waveform panel holding both waveforms, A first.
    let mut waveform = before.plot_waveform_with(&WaveformPlotParams::new().title("Waveform"))?;
    let mut b_wave = after.plot_waveform()?.figure()["data"][0].clone();
    b_wave["name"] = json!("B: after");
    b_wave["line"]["color"] = json!("#d62728");
    b_wave["visible"] = json!(false);
    if let Some(data) = waveform.figure_mut()["data"].as_array_mut() {
        data.push(b_wave);
    }

    // One spectrogram panel holding both spectrograms on one colour scale.
    let params = SpectrogramPlotParams::linear_db()
        .title("Spectrogram")
        .freq_range(0.0, 1000.0);
    let mut spectrogram = before.plot_spectrogram_with(&params)?;
    let mut b_spec = after.plot_spectrogram_with(&params)?.figure()["data"][0].clone();
    b_spec["visible"] = json!(false);
    if let Some(data) = spectrogram.figure_mut()["data"].as_array_mut() {
        data.push(b_spec);
    }

    // Traces 0 and 1 are the A and B waveforms; 2 and 3 the A and B spectrograms.
    let page = CompositePlot::new()
        .add_plot(waveform)
        .add_plot(spectrogram)
        .build()?;
    let controls = Controls::new().toggle("b", "B: after (120 Hz high-pass)", false);
    let live = LivePlot::builder()
        .title("Before and after")
        .add_plot(&page)
        .controls(controls.clone())
        .open()?;

    let started = Instant::now();
    while live.is_open() {
        if seconds.is_some_and(|s| started.elapsed().as_secs_f64() >= s) {
            break;
        }
        for event in controls.events() {
            if event.id == "b" {
                let b = controls.get::<bool>("b").unwrap_or(false);
                live.restyle(json!({ "visible": [!b, b, !b, b] }), &[0, 1, 2, 3]);
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    live.close();
    Ok(())
}
