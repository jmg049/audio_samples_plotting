//! A filter you tune while it plays: a test signal runs through a Butterworth filter in
//! chunks, the window shows input and output side by side (waveforms and spectrograms) with
//! the output spectrum, and sliders change the filter as it runs.
//!
//! ```sh
//! cargo run --example live_filter --features live-streaming
//! # through the speakers, when there is an output device:
//! cargo run --example live_filter --features live-device
//! # stop by itself after 10 seconds:
//! cargo run --example live_filter --features live-streaming -- --seconds 10
//! ```
//!
//! The audio thread never waits for the window: it pushes each chunk to the views and
//! reads the controls with atomic loads. Changing the cutoff, order or type fades from
//! the old filter to a new one over one chunk, so there is no click.

#[path = "support/live_dsp.rs"]
mod live_dsp;

use std::time::{Duration, Instant};

use audio_samples::nzu;
use audio_samples_plotting::CompositeLayout;
use audio_samples_plotting::live::{
    Controls, LivePlot, LiveSpectrum, ScrollingSpectrogram, ScrollingWaveform, Slider, TapExt,
};
use audio_samples_streaming::{AudioFormat, AudioStream, Generator};
use live_dsp::{FilterChain, PacedSink, Settings};

/// Frames per chunk: about 11 ms at 44.1 kHz.
const CHUNK: usize = 512;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let seconds = std::env::args()
        .skip_while(|a| a != "--seconds")
        .nth(1)
        .map(|s| s.parse::<f64>())
        .transpose()?;

    let mut output = Output::open()?;
    let format = AudioFormat::new(output.sample_rate(), 1)?;
    let rate = format.sample_rate;
    let nyquist = f64::from(rate.get()) / 2.0;

    let controls = Controls::new()
        .slider(
            "cutoff",
            Slider::new(50.0, (nyquist * 0.9).floor())
                .value(2_000.0)
                .unit("Hz")
                .log()
                .label("Cutoff"),
        )
        .select("order", "Order", &["2", "4", "8"], 1)
        .select("type", "Type", &["Low-pass", "High-pass"], 0)
        .slider(
            "gain",
            Slider::new(-24.0, 12.0)
                .value(0.0)
                .step(0.5)
                .unit("dB")
                .label("Gain"),
        )
        .toggle("bypass", "Bypass (A/B)", false);

    let window = Duration::from_secs(4);
    let input_wave = ScrollingWaveform::new(rate, window).title("Input");
    let output_wave = ScrollingWaveform::new(rate, window)
        .title("Output")
        .color("#d62728");
    let input_spec = ScrollingSpectrogram::new(rate, window)
        .fft(1024, 512)
        .title("Input spectrogram");
    let output_spec = ScrollingSpectrogram::new(rate, window)
        .fft(1024, 512)
        .title("Output spectrogram");
    let spectrum = LiveSpectrum::new(rate).title("Output spectrum");

    let live = LivePlot::builder()
        .title("Live filter")
        .layout(CompositeLayout::Grid { rows: 3, cols: 2 })
        .add_view(&input_wave)
        .add_view(&output_wave)
        .add_view(&input_spec)
        .add_view(&output_spec)
        .add_view(&spectrum)
        .controls(controls.clone())
        .open()?;

    // The input views are fed as the source is read.
    let mut source = Generator::new(format, live_dsp::test_signal(rate.get()))
        .tap(&input_wave)?
        .tap(&input_spec)?;
    let mut chunk = source.buffer(nzu!(CHUNK));
    let mut chain = FilterChain::new(rate, CHUNK, read_settings(&controls))?;

    let started = Instant::now();
    while live.is_open() {
        if seconds.is_some_and(|s| started.elapsed().as_secs_f64() >= s) {
            break;
        }
        let Some(frames) = source.fill_chunk(&mut chunk)? else {
            break;
        };
        chain.set(read_settings(&controls));
        chain.process(&mut chunk)?;
        output_wave.push(&chunk)?;
        output_spec.push(&chunk)?;
        spectrum.push(&chunk)?;
        output.write(&chunk, frames)?;
    }
    let stats = live.stats();
    println!(
        "{:.1} s, {} frames drawn, {} arrays sent, {} resyncs, high band {:.1} dBFS",
        started.elapsed().as_secs_f64(),
        stats.ticks,
        stats.arrays_sent,
        stats.resyncs,
        chain.high_band_db()
    );
    if std::env::var_os("LIVE_DEBUG").is_some() {
        println!("page: {}", live.page_stats());
    }
    for error in live.page_errors() {
        println!("page error: {error}");
    }
    live.close();
    Ok(())
}

/// The chain settings from the controls. Missing values keep the defaults.
fn read_settings(controls: &Controls) -> Settings {
    Settings {
        cutoff: controls.get::<f64>("cutoff").unwrap_or(2_000.0),
        order: [2, 4, 8][controls.get::<usize>("order").unwrap_or(1).min(2)],
        lowpass: controls.get::<usize>("type").unwrap_or(0) == 0,
        gain_db: controls.get::<f64>("gain").unwrap_or(0.0),
        bypass: controls.get::<bool>("bypass").unwrap_or(false),
    }
}

/// Where the processed audio goes: the default output device when the `live-device`
/// feature is on and a device opens, otherwise a sink that only keeps real-time pace.
enum Output {
    #[cfg(feature = "live-device")]
    Device(audio_samples_streaming::DevicePlayback),
    Paced(PacedSink, u32),
}

impl Output {
    fn open() -> Result<Self, Box<dyn std::error::Error>> {
        #[cfg(feature = "live-device")]
        {
            match audio_samples_streaming::DevicePlayback::from_default_output(None) {
                Ok(device) => {
                    println!("playing on the default output device");
                    return Ok(Self::Device(device));
                }
                Err(e) => println!("no output device ({e}); running silently in real time"),
            }
        }
        Ok(Self::Paced(PacedSink::new(nzu32(44_100)), 44_100))
    }

    fn sample_rate(&self) -> u32 {
        match self {
            #[cfg(feature = "live-device")]
            Self::Device(device) => device.sample_rate(),
            Self::Paced(_, rate) => *rate,
        }
    }

    fn write(
        &mut self,
        chunk: &audio_samples::AudioSamples<'static, f32>,
        frames: usize,
    ) -> Result<(), Box<dyn std::error::Error>> {
        match self {
            #[cfg(feature = "live-device")]
            Self::Device(device) => {
                use audio_samples_streaming::AudioSink;
                device.write_chunk(chunk)?;
            }
            Self::Paced(sink, _) => {
                let _ = chunk;
                sink.write(frames);
            }
        }
        Ok(())
    }
}

fn nzu32(n: u32) -> std::num::NonZeroU32 {
    std::num::NonZeroU32::new(n).unwrap_or(std::num::NonZeroU32::MIN)
}
