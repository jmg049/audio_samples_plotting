//! A scrolling waveform, feature tracks and a level meter, fed by a generator in chunks.
//!
//! ```sh
//! cargo run --example live_waveform --features live
//! cargo run --example live_waveform --features live -- --seconds 10
//! ```
//!
//! The signal is a tone that glides up and down with a slow tremolo. The window shows
//! the last five seconds, the RMS and peak level, the pitch, and a meter of the level now.

use std::time::{Duration, Instant};

use audio_samples::{AudioSamples, sample_rate};
use audio_samples_plotting::live::{FeatureTracks, LevelMeter, LivePlot, ScrollingWaveform};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let seconds = std::env::args()
        .skip_while(|a| a != "--seconds")
        .nth(1)
        .map(|s| s.parse::<f64>())
        .transpose()?;

    let rate = sample_rate!(16000);
    let window = Duration::from_secs(5);
    let waveform = ScrollingWaveform::new(rate, window).title("Waveform");
    let tracks = FeatureTracks::new(rate, window)
        .pitch(80.0, 600.0)
        .title("Level and pitch");
    let meter = LevelMeter::new(rate).title("Level now");

    let live = LivePlot::builder()
        .title("Live waveform")
        .add_view(&waveform)
        .add_view(&tracks)
        .add_view(&meter)
        .open()?;

    let chunk = Duration::from_millis(20);
    let frames = 320; // 20 ms at 16 kHz
    let started = Instant::now();
    let mut n = 0_u32;
    let mut phase = 0.0_f64;
    while live.is_open() {
        let t = started.elapsed().as_secs_f64();
        if seconds.is_some_and(|s| t >= s) {
            break;
        }
        // A tone gliding between 150 and 450 Hz, with a tremolo every 2 seconds.
        let pitch = 300.0 + 150.0 * (t * 0.7).sin();
        let level = 0.1 + 0.6 * (0.5 + 0.5 * (t * std::f64::consts::PI).sin());
        // The phase carries on from chunk to chunk, so the tone has no jumps.
        let step = std::f64::consts::TAU * pitch / f64::from(rate.get());
        let samples: Vec<f32> = (0..frames)
            .map(|_| {
                phase = (phase + step) % std::f64::consts::TAU;
                (level * phase.sin()) as f32
            })
            .collect();
        let audio = AudioSamples::new_mono(ndarray::Array1::from(samples), rate)?;
        waveform.push(&audio)?;
        tracks.push(&audio)?;
        meter.push(&audio)?;
        n += 1;
        // Real-time pace: each chunk is due at n * 20 ms.
        let due = started + chunk * n;
        if let Some(wait) = due.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
    }
    let stats = live.stats();
    println!(
        "{} frames drawn, {} arrays, {} bytes, {} resyncs",
        stats.ticks, stats.arrays_sent, stats.bytes_sent, stats.resyncs
    );
    live.close();
    Ok(())
}
