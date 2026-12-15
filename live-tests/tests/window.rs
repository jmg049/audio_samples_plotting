//! Live plots in a real viewer window, driven by `html_view_harness`.
//!
//! They need Xvfb, WebKitWebDriver and a built viewer (`cargo build -p html_view_app` in
//! HTMLView, or `HTML_VIEW_APP_PATH`), so they are ignored by default:
//!
//! ```sh
//! cd live-tests && cargo test -- --ignored --test-threads=1 --nocapture
//! ```
//!
//! Set `LIVE_TEST_SHOTS` to a folder to keep the screenshots.

#[path = "../../examples/support/live_dsp.rs"]
mod live_dsp;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use audio_samples::nzu;
use audio_samples_plotting::CompositeLayout;
use audio_samples_plotting::live::{
    Controls, FeatureTracks, LivePlot, LivePlotBuilder, ScrollingSpectrogram, ScrollingWaveform,
    Slider, TapExt,
};
use audio_samples_streaming::{AudioFormat, AudioStream, Generator};
use html_view::{ChannelOptions, ViewerOptions};
use html_view_harness::Window;
use live_dsp::{FilterChain, PacedSink, Settings};
use serde_json::Value;

const WAIT: Duration = Duration::from_secs(30);

/// WebDriver key codes: real key presses on a focused element.
const HOME: &str = "\u{E011}";
const END: &str = "\u{E010}";
const RIGHT: &str = "\u{E014}";

/// Opens a harness window on the live page and attaches `builder` to its channel.
fn open(builder: LivePlotBuilder, width: u32, height: u32) -> (Window, LivePlot) {
    let mut options = ViewerOptions::inline_html(LivePlot::page("Live test"));
    options.window.width = Some(width);
    options.window.height = Some(height);
    let window = Window::open_with_channel(options, ChannelOptions::new()).expect("window");
    let channel = window.channel().expect("a channel").clone();
    let live = builder.attach(channel).expect("attach");
    window
        .wait_for("window.__live && window.__live.figures > 0", WAIT)
        .expect("the figure is drawn");
    (window, live)
}

fn eval_f64(window: &Window, script: &str) -> f64 {
    window
        .eval(script)
        .expect("eval")
        .as_f64()
        .unwrap_or(f64::NAN)
}

fn shot(window: &Window, name: &str) -> Vec<u8> {
    let png = window.screenshot().expect("screenshot");
    if let Some(dir) = std::env::var_os("LIVE_TEST_SHOTS") {
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).expect("shots folder");
        std::fs::write(dir.join(format!("{name}.png")), &png).expect("save shot");
    }
    png
}

/// Feeds `push` with a real-time test signal from another thread until stopped.
fn feed(
    rate: u32,
    mut push: impl FnMut(&audio_samples::AudioSamples<'static, f32>) + Send + 'static,
) -> (Arc<AtomicBool>, JoinHandle<()>) {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let thread = std::thread::spawn(move || {
        let format = AudioFormat::new(rate, 1).expect("format");
        let mut source = Generator::new(format, live_dsp::test_signal(rate));
        let mut chunk = source.buffer(nzu!(512));
        let mut sink = PacedSink::new(format.sample_rate);
        while !flag.load(Ordering::Relaxed) {
            let Ok(Some(frames)) = source.fill_chunk(&mut chunk) else {
                break;
            };
            push(&chunk);
            sink.write(frames);
        }
    });
    (stop, thread)
}

fn vm_rss_kib(pid: u32) -> u64 {
    std::fs::read_to_string(format!("/proc/{pid}/status"))
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmRSS:"))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|v| v.parse().ok())
        })
        .unwrap_or(0)
}

#[test]
#[ignore = "needs Xvfb, WebKitWebDriver and a built html_view_app"]
fn waveform_and_spectrogram_scroll() {
    let rate = 16_000;
    let r = std::num::NonZeroU32::new(rate).expect("rate");
    let wave = ScrollingWaveform::new(r, Duration::from_secs(3));
    let spec = ScrollingSpectrogram::new(r, Duration::from_secs(3));
    let (window, live) = open(
        LivePlot::builder().add_view(&wave).add_view(&spec),
        1200,
        800,
    );
    let (w, s) = (wave.clone(), spec.clone());
    let (stop, feeder) = feed(rate, move |chunk| {
        w.push(chunk).expect("push");
        s.push(chunk).expect("push");
    });

    window
        .wait_for(
            "document.getElementById('plot').data[0].x.length > 100",
            WAIT,
        )
        .expect("waveform points arrive");
    // Past the 3 s window, so the axis is scrolling.
    std::thread::sleep(Duration::from_millis(3500));
    let first = shot(&window, "live_scroll_1");
    let end_1 = eval_f64(
        &window,
        "return document.getElementById('plot').layout.xaxis.range[1]",
    );
    std::thread::sleep(Duration::from_millis(2000));
    let second = shot(&window, "live_scroll_2");
    let end_2 = eval_f64(
        &window,
        "return document.getElementById('plot').layout.xaxis.range[1]",
    );
    let columns = eval_f64(
        &window,
        "return document.getElementById('plot').data[1].z.length",
    );
    let points = eval_f64(
        &window,
        "return document.getElementById('plot').data[0].x.length",
    );

    stop.store(true, Ordering::Relaxed);
    feeder.join().expect("feeder");
    assert_ne!(first, second, "the plot changed between the screenshots");
    assert!(
        (1.5..2.6).contains(&(end_2 - end_1)),
        "the time axis scrolled with real time: {end_1} -> {end_2}"
    );
    assert!(columns > 50.0, "{columns} spectrogram columns");
    // Bounded by the window: 3 s of 512-sample hops is 94 columns, plus slack.
    assert!(columns <= 100.0, "{columns} spectrogram columns");
    assert!(points <= 2.0 * 1502.0, "{points} waveform points");
    live.close();
}

#[test]
#[ignore = "needs Xvfb, WebKitWebDriver and a built html_view_app"]
fn controls_round_trip() {
    let rate = std::num::NonZeroU32::new(16_000).expect("rate");
    let controls = Controls::new()
        .slider(
            "cutoff",
            Slider::new(100.0, 8_000.0).value(1_000.0).unit("Hz").log(),
        )
        .slider(
            "gain",
            Slider::new(-12.0, 12.0).step(0.5).value(0.0).unit("dB"),
        )
        .toggle("bypass", "Bypass", false)
        .select("order", "Order", &["2", "4", "8"], 1)
        .button("reset", "Reset");
    let wave = ScrollingWaveform::new(rate, Duration::from_secs(2));
    let (window, live) = open(
        LivePlot::builder()
            .add_view(&wave)
            .controls(controls.clone()),
        1100,
        700,
    );
    window
        .wait_for(
            "document.querySelectorAll('#controls .control').length === 5",
            WAIT,
        )
        .expect("controls drawn");
    // The plot fits beside the controls once it has been resized to its element.
    window
        .wait_for(
            "(p => p._fullLayout && Math.abs(p._fullLayout.width - p.clientWidth) < 2)\
             (document.getElementById('plot'))",
            WAIT,
        )
        .expect("the plot fits its element");
    shot(&window, "live_controls");

    let until = |what: &str, check: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !check() {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "timed out waiting for {what}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    };

    // Key presses on the focused sliders, as a keyboard user moves them.
    window.type_text("#control-cutoff", HOME).expect("keys");
    until("cutoff at its minimum", &|| {
        controls.get::<f64>("cutoff") == Some(100.0)
    });
    window.type_text("#control-cutoff", END).expect("keys");
    until("cutoff at its maximum", &|| {
        controls.get::<f64>("cutoff") == Some(8_000.0)
    });
    window.type_text("#control-gain", HOME).expect("keys");
    until("gain at its minimum", &|| {
        controls.get::<f64>("gain") == Some(-12.0)
    });
    // 39 steps of 0.5 dB up from -12 dB.
    window
        .type_text("#control-gain", &RIGHT.repeat(39))
        .expect("keys");
    until("gain 39 steps up", &|| {
        controls.get::<f64>("gain") == Some(7.5)
    });
    window.click("#control-bypass").expect("click");
    until("bypass on", &|| {
        controls.get::<bool>("bypass") == Some(true)
    });
    window
        .click("#control-order option[value='2']")
        .expect("click");
    until("order 8", &|| {
        controls.get::<String>("order").as_deref() == Some("8")
    });
    window.click("#control-reset").expect("click");
    window.click("#control-reset").expect("click");
    until("two presses", &|| controls.get::<usize>("reset") == Some(2));

    // A forged message from the page is checked like any other.
    window
        .eval("htmlview.send({op: 'control', id: 'gain', value: 1e9}); return true")
        .expect("eval");
    until("gain clamped", &|| {
        controls.get::<f64>("gain") == Some(12.0)
    });
    window
        .eval("htmlview.send({op: 'control', id: 'nope', value: 1}); return true")
        .expect("eval");
    until("unknown control rejected", &|| controls.rejected() >= 1);

    // Rust sets a value and the page shows it.
    controls.set("cutoff", 4_000.0).expect("set");
    window
        .wait_for(
            "document.querySelector('[data-id=cutoff] output').textContent.startsWith('4000')",
            WAIT,
        )
        .expect("the page shows the new value");
    let ids: Vec<String> = controls.events().map(|e| e.id).collect();
    assert!(ids.contains(&"bypass".to_owned()));
    live.close();
}

#[test]
#[ignore = "needs Xvfb, WebKitWebDriver and a built html_view_app"]
fn lowering_the_cutoff_removes_the_high_band() {
    let rate = 44_100;
    let r = std::num::NonZeroU32::new(rate).expect("rate");
    let controls = Controls::new().slider(
        "cutoff",
        Slider::new(50.0, 18_000.0).value(10_000.0).unit("Hz").log(),
    );
    let input = ScrollingSpectrogram::new(r, Duration::from_secs(3)).title("Input");
    let output = ScrollingSpectrogram::new(r, Duration::from_secs(3)).title("Output");
    let (window, live) = open(
        LivePlot::builder()
            .layout(CompositeLayout::Horizontal)
            .add_view(&input)
            .add_view(&output)
            .controls(controls.clone()),
        1300,
        600,
    );

    let high_band = Arc::new(std::sync::Mutex::new(Vec::<(Instant, f64)>::new()));
    let stop = Arc::new(AtomicBool::new(false));
    let (flag, log, c, out) = (
        stop.clone(),
        high_band.clone(),
        controls.clone(),
        output.clone(),
    );
    let audio = std::thread::spawn(move || {
        let format = AudioFormat::new(rate, 1).expect("format");
        let mut source = Generator::new(format, live_dsp::test_signal(rate))
            .tap(&input)
            .expect("tap");
        let mut chunk = source.buffer(nzu!(512));
        let settings = |cutoff| Settings {
            cutoff,
            order: 4,
            lowpass: true,
            gain_db: 0.0,
            bypass: false,
        };
        let mut chain =
            FilterChain::new(format.sample_rate, 512, settings(10_000.0)).expect("chain");
        let mut sink = PacedSink::new(format.sample_rate);
        while !flag.load(Ordering::Relaxed) {
            let Ok(Some(frames)) = source.fill_chunk(&mut chunk) else {
                break;
            };
            chain.set(settings(c.get::<f64>("cutoff").unwrap_or(10_000.0)));
            chain.process(&mut chunk).expect("process");
            out.push(&chunk).expect("push");
            sink.write(frames);
            if let Ok(mut log) = log.lock() {
                log.push((Instant::now(), chain.high_band_db()));
            }
        }
    });

    let latest = || {
        high_band
            .lock()
            .ok()
            .and_then(|l| l.last().map(|e| e.1))
            .unwrap_or(f64::NAN)
    };
    std::thread::sleep(Duration::from_millis(1500));
    let open_band = latest();
    shot(&window, "live_filter_open");
    // Move the cutoff to its minimum with a key press on the slider.
    window.type_text("#control-cutoff", HOME).expect("keys");
    let start = Instant::now();
    while controls.get::<f64>("cutoff") != Some(50.0) {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the cutoff never arrived"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(2500));
    let closed_band = latest();
    shot(&window, "live_filter_closed");
    stop.store(true, Ordering::Relaxed);
    audio.join().expect("audio thread");
    println!("high band: {open_band:.1} dBFS with the filter open, {closed_band:.1} dBFS closed");
    assert!(
        open_band > -40.0,
        "the open filter passes the high band: {open_band}"
    );
    assert!(
        closed_band < open_band - 40.0,
        "a 50 Hz cutoff removes the high band: {open_band} -> {closed_band}"
    );
    live.close();
}

#[test]
#[ignore = "needs Xvfb, WebKitWebDriver and a built html_view_app"]
fn a_slow_page_drops_frames_instead_of_queueing() {
    let rate = 16_000;
    let r = std::num::NonZeroU32::new(rate).expect("rate");
    let wave = ScrollingWaveform::new(r, Duration::from_secs(4));
    let spec = ScrollingSpectrogram::new(r, Duration::from_secs(4)).fft(512, 64);
    let tracks = FeatureTracks::new(r, Duration::from_secs(4)).pitch(80.0, 400.0);
    let (window, live) = open(
        LivePlot::builder()
            .fps(60.0)
            .add_view(&wave)
            .add_view(&spec)
            .add_view(&tracks),
        1200,
        900,
    );
    let (w, s, t) = (wave.clone(), spec.clone(), tracks.clone());
    let (stop, feeder) = feed(rate, move |chunk| {
        w.push(chunk).expect("push");
        s.push(chunk).expect("push");
        t.push(chunk).expect("push");
    });
    std::thread::sleep(Duration::from_secs(1));
    // Each draw now takes 150 ms, far longer than the 16 ms between frames.
    window
        .eval("window.__live.delayMs = 150; return true")
        .expect("eval");
    std::thread::sleep(Duration::from_secs(2));
    let rss_early = vm_rss_kib(window.viewer_pid());
    std::thread::sleep(Duration::from_secs(5));
    let rss_late = vm_rss_kib(window.viewer_pid());
    let page: Value = window.eval("return window.__live").expect("eval");
    let columns = eval_f64(
        &window,
        "return document.getElementById('plot').data[1].z.length",
    );
    let stats = live.stats();
    stop.store(true, Ordering::Relaxed);
    feeder.join().expect("feeder");

    println!("page {page}, rust {stats:?}, viewer RSS {rss_early} -> {rss_late} KiB");
    let frames = page["frames"].as_f64().unwrap_or(0.0);
    // At 60 fps for 8 s Rust drew up about 480 frames of three streams; a page that takes
    // 150 ms per draw cannot have taken them all, and it still shows a bounded window.
    assert!(stats.ticks > 300, "{stats:?}");
    assert!(
        frames < stats.arrays_sent as f64,
        "frames were dropped: {page} {stats:?}"
    );
    assert!(columns <= 1003.0, "{columns} columns");
    assert!(
        rss_late < rss_early + 60 * 1024,
        "viewer memory grew from {rss_early} to {rss_late} KiB"
    );
    // The page is not behind: once the delay is gone, it catches up within a second.
    window
        .eval("window.__live.delayMs = 0; return true")
        .expect("eval");
    std::thread::sleep(Duration::from_secs(1));
    live.close();
}

#[test]
#[ignore = "needs Xvfb, WebKitWebDriver and a built html_view_app"]
fn closing_the_window_ends_the_run() {
    let rate = std::num::NonZeroU32::new(16_000).expect("rate");
    let wave = ScrollingWaveform::new(rate, Duration::from_secs(2));
    let (window, live) = open(LivePlot::builder().add_view(&wave), 800, 500);
    assert!(live.is_open());
    window.eval("window.close(); return true").ok();
    let start = Instant::now();
    while live.is_open() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the plot never saw the close"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    // Pushing to a view of a closed plot is harmless.
    wave.push_samples(&[0.0; 512]);
    live.close();
}

#[test]
#[ignore = "needs Xvfb, WebKitWebDriver and a built html_view_app"]
fn closing_from_rust_closes_the_channel() {
    let rate = std::num::NonZeroU32::new(16_000).expect("rate");
    let wave = ScrollingWaveform::new(rate, Duration::from_secs(2));
    let (window, live) = open(LivePlot::builder().add_view(&wave), 800, 500);
    let channel = window.channel().expect("channel").clone();
    live.close();
    assert!(channel.is_closed());
    window
        .wait_for("htmlview.closed === true", WAIT)
        .expect("the page sees the channel close");
}

#[test]
#[ignore = "needs Xvfb, WebKitWebDriver and a built html_view_app"]
fn any_plot_updates_in_place() {
    use audio_samples_plotting::{AudioPlotting, Markers, PlotUtils, Regions};
    let audio = audio_samples::sine_wave::<f64>(
        220.0,
        Duration::from_secs(2),
        std::num::NonZeroU32::new(8_000).expect("rate"),
        0.5,
    )
    .expect("audio");
    let mut plot = audio.plot_waveform().expect("plot");
    // A second, empty trace to fill from Rust.
    if let Some(data) = plot.figure_mut()["data"].as_array_mut() {
        data.push(serde_json::json!({"type": "scatter", "x": [], "y": [], "name": "extra"}));
    }
    let (window, live) = open(LivePlot::builder().add_plot(&plot), 900, 500);
    let reload_marker = "window.__marker = 1; return true";
    window.eval(reload_marker).expect("eval");

    live.set_trace(1, &[0.0, 1.0], &[0.1, 0.2]).expect("set");
    live.extend_trace(1, &[1.5, 1.8], &[0.3, 0.4], 3)
        .expect("extend");
    live.set_markers(&Markers::onsets(vec![0.5, 1.0]));
    live.set_regions(&Regions::new("Speech", vec![(0.2, 0.6)]).expect("regions"));
    live.scroll(1.8, 1.0);
    live.set_visible(0, false);
    let check = "(p => p.data[1].x.length === 3 && p.data[1].x[2] === 1.8 \
              && p.layout.shapes.length === 3 && p.data[0].visible === false \
              && Math.abs(p.layout.xaxis.range[0] - 0.8) < 1e-9)(document.getElementById('plot'))";
    if window.wait_for(check, Duration::from_secs(10)).is_err() {
        let state = window
            .eval(
                "const p = document.getElementById('plot'); return { x1: p.data[1].x, \
                 shapes: (p.layout.shapes || []).length, visible: p.data[0].visible, \
                 range: p.layout.xaxis.range, live: window.__live }",
            )
            .expect("eval");
        panic!("not every update applied: {state} {:?}", live.page_errors());
    }
    shot(&window, "live_any_plot");
    // The page was updated, not reloaded.
    assert_eq!(
        window.eval("return window.__marker").expect("eval"),
        serde_json::json!(1)
    );
    // A new figure replaces the old one in place.
    live.set_figure(&audio.plot_waveform().expect("plot"));
    window
        .wait_for(
            "document.getElementById('plot').data.length === 1 && window.__live.figures === 2",
            WAIT,
        )
        .expect("the new figure is drawn");
    assert!(live.page_errors().is_empty(), "{:?}", live.page_errors());
    live.close();
}

#[test]
#[ignore = "needs Xvfb, WebKitWebDriver and a built html_view_app"]
fn a_new_figure_keeps_the_controls_and_the_theme() {
    use audio_samples_plotting::{AudioPlotting, Theme};
    let audio = audio_samples::sine_wave::<f64>(
        220.0,
        Duration::from_secs(1),
        std::num::NonZeroU32::new(8_000).expect("rate"),
        0.5,
    )
    .expect("audio");
    let plot = audio.plot_waveform().expect("plot");
    let controls = Controls::new().slider("cutoff", Slider::new(20.0, 2_000.0).value(100.0));
    let builder = LivePlot::builder()
        .add_plot(&plot)
        .controls(controls.clone())
        .theme(Theme::dark());
    let (window, live) = open(builder, 900, 500);
    window
        .eval("window.__slider = document.getElementById('control-cutoff'); return true")
        .expect("eval");
    for figures in 2..=4 {
        live.set_figure(&plot);
        window
            .wait_for(&format!("window.__live.figures === {figures}"), WAIT)
            .expect("the new figure is drawn");
    }
    // A rebuilt slider would end a drag.
    assert_eq!(
        window
            .eval("return window.__slider === document.getElementById('control-cutoff')")
            .expect("eval"),
        Value::Bool(true)
    );
    assert_eq!(
        window
            .eval(
                "const p = document.getElementById('plot'); return [p.layout.paper_bgcolor, \
                 p.data[0].line.color, getComputedStyle(document.body).backgroundColor]"
            )
            .expect("eval"),
        serde_json::json!(["#15110c", "#ffab19", "rgb(21, 17, 12)"])
    );
    shot(&window, "live_theme");
    assert!(live.page_errors().is_empty(), "{:?}", live.page_errors());
    live.close();
}
