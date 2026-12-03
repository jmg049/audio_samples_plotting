//! A feature dashboard: waveform, spectrogram, level and pitch, with sound regions and
//! onsets marked across all panels.
//!
//! ```sh
//! # a finished recording, all at once
//! cargo run --example live_dashboard --features live
//! # the same recording arriving in real time
//! cargo run --example live_dashboard --features live -- --live
//! # either way, close the window after 10 seconds
//! cargo run --example live_dashboard --features live -- --seconds 10
//! ```

use std::time::{Duration, Instant};

use audio_samples::utils::generation::{ExampleClip, example_clip};
use audio_samples::{AudioSamples, sample_rate};
use audio_samples_plotting::live::Dashboard;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let live_mode = args.iter().any(|a| a == "--live");
    let seconds = args
        .iter()
        .skip_while(|a| *a != "--seconds")
        .nth(1)
        .map(|s| s.parse::<f64>())
        .transpose()?;

    // Stand-in for a file read with audio_samples_io: speech with noise and hum.
    let rate = sample_rate!(16000);
    let audio = example_clip::<f32>(ExampleClip::NoisyRecording, Duration::from_secs(8), rate)?;

    let started = Instant::now();
    let over = || seconds.is_some_and(|s| started.elapsed().as_secs_f64() >= s);

    if !live_mode {
        let live = Dashboard::recording(&audio)?
            .builder()
            .title("Recording")
            .open()?;
        while live.is_open() && !over() {
            std::thread::sleep(Duration::from_millis(50));
        }
        live.close();
        return Ok(());
    }

    // The recording again, 20 ms at a time at real-time pace, in a 5 s window.
    let dashboard = Dashboard::new(rate, Duration::from_secs(5));
    let live = dashboard.builder().title("Live").open()?;
    let Some(samples) = audio.as_slice() else {
        return Err("the clip is not contiguous".into());
    };
    let chunk = 320;
    for (n, part) in samples.chunks(chunk).cycle().enumerate() {
        if !live.is_open() || over() {
            break;
        }
        let piece = AudioSamples::new_mono(ndarray::Array1::from(part.to_vec()), rate)?;
        dashboard.push(&piece)?;
        let due = started + Duration::from_millis(20) * (n as u32 + 1);
        if let Some(wait) = due.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
    }
    live.close();
    Ok(())
}
