//! Checks the figures the plot types build: trace counts, axes, ranges and
//! where overlays land. Nothing is written to disk.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented,
    reason = "tests may unwrap and panic"
)]

use std::time::Duration;

use audio_samples::{AudioSamples, nzu, sample_rate, sine_wave, stereo_sine_wave};
use audio_samples_plotting::{
    AudioPlotting, CompositePlot, Markers, PlotUtils, Regions, SpectrogramPlotParams, TimeOverlays,
    Track,
};
use serde_json::Value;

fn mono() -> AudioSamples<'static, f64> {
    sine_wave::<f64>(440.0, Duration::from_millis(500), sample_rate!(16000), 0.5).unwrap()
}

fn numbers(value: &Value) -> Vec<f64> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap_or(f64::NAN))
        .collect()
}

#[test]
fn every_default_plot_renders() {
    let audio = mono();
    let stereo =
        stereo_sine_wave::<f64>(440.0, Duration::from_millis(250), sample_rate!(16000), 0.5)
            .unwrap();
    let pages = [
        audio.plot_waveform().unwrap().html(),
        audio.plot_spectrogram().unwrap().html(),
        audio.plot_magnitude_spectrum().unwrap().html(),
        audio.plot_phase_spectrum().unwrap().html(),
        stereo.plot_lissajous().unwrap().html(),
    ];
    for page in pages {
        assert!(page.contains("Plotly.newPlot"));
        assert!(page.contains("id=\"plot\""));
    }
}

/// Overlay times are seconds on the same axis as the waveform samples.
#[test]
fn waveform_overlays_line_up_in_time() {
    let audio = mono();
    let plot = audio
        .plot_waveform()
        .unwrap()
        .add_track(Track::rms(&audio, nzu!(1024), nzu!(256)))
        .add_markers(Markers::onsets(vec![0.1, 0.2]))
        .add_regions(Regions::new("Speech", vec![(0.05, 0.3)]).unwrap());
    let fig = plot.figure();
    let data = fig["data"].as_array().unwrap();
    assert_eq!(data.len(), 2, "waveform and RMS");
    let wave_x = numbers(&data[0]["x"]);
    let rms_x = numbers(&data[1]["x"]);
    assert_eq!(data[1]["xaxis"], data[0]["xaxis"]);
    assert_eq!(data[1]["yaxis"], "y");
    // The RMS track lies inside the waveform's time span, centred on its windows.
    let half = 512.0 / 16000.0;
    assert!((rms_x[0] - half).abs() < 1e-12);
    assert!(*rms_x.last().unwrap() <= *wave_x.last().unwrap() - half + 1e-9);
    // Two onset lines and one region, with one legend entry each.
    let shapes = fig["layout"]["shapes"].as_array().unwrap();
    assert_eq!(shapes.len(), 3);
    assert_eq!(shapes[0]["x0"], 0.1);
    assert_eq!(shapes[0]["showlegend"], true);
    assert_eq!(shapes[1]["showlegend"], false);
    assert_eq!(shapes[2]["type"], "rect");
    assert_eq!(shapes[2]["x1"], 0.3);
}

/// Frequencies in Hz are converted to the spectrogram's kHz axis.
#[test]
fn spectrogram_overlays_follow_the_axis_unit() {
    let audio =
        sine_wave::<f64>(1500.0, Duration::from_millis(500), sample_rate!(16000), 0.5).unwrap();
    let plot = audio
        .plot_spectrogram_with(&SpectrogramPlotParams::linear_db())
        .unwrap()
        .add_track(Track::spectral_centroid(&audio, nzu!(1024), nzu!(256)))
        .add_hline(1500.0, None);
    assert!(plot.frequency_in_khz());
    let fig = plot.figure();
    assert_eq!(fig["layout"]["yaxis"]["title"]["text"], "Frequency (kHz)");
    let centroid = numbers(&fig["data"][1]["y"]);
    assert!(
        centroid.iter().all(|c| (c - 1.5).abs() < 0.1),
        "{centroid:?}"
    );
    assert_eq!(fig["layout"]["shapes"][0]["y0"], 1.5);
    // The automatic range holds the tone.
    let range = numbers(&fig["layout"]["yaxis"]["range"]);
    assert!(range[0] < 1.5 && range[1] > 1.5);
}

/// The automatic zoom can show less than 1 kHz; the label still matches the data.
#[test]
fn spectrogram_zoomed_below_1khz_is_labelled_in_khz() {
    let audio = sine_wave::<f64>(220.0, Duration::from_secs(1), sample_rate!(44100), 0.5).unwrap();
    let plot = audio
        .plot_spectrogram_with(&SpectrogramPlotParams::linear_db())
        .unwrap();
    assert_eq!(
        plot.figure()["layout"]["yaxis"]["title"]["text"],
        "Frequency (kHz)"
    );
}

/// Spectrogram columns and waveform samples are on the same time scale.
#[test]
fn spectrogram_time_axis_matches_the_audio() {
    let audio = mono();
    let plot = audio.plot_spectrogram().unwrap();
    let times = numbers(&plot.figure()["data"][0]["x"]);
    assert_eq!(times[0], 0.0);
    let last = *times.last().unwrap();
    assert!(
        (last - 0.5).abs() <= 512.0 / 16000.0,
        "last column at {last} s"
    );
}

/// On the default mel axis, a 1 kHz line lands at 15 mel, where the "1k" tick is.
#[test]
fn mel_axis_places_overlays_on_the_mel_scale() {
    let audio = mono();
    let plot = audio
        .plot_spectrogram()
        .unwrap()
        .add_hline(1000.0, Some("1 kHz"));
    let fig = plot.figure();
    assert!(!plot.frequency_in_khz());
    assert_eq!(fig["layout"]["yaxis"]["title"]["text"], "Frequency (Hz)");
    assert_eq!(fig["layout"]["shapes"][0]["y0"], 15.0);
    let ticks = fig["layout"]["yaxis"]["ticktext"].as_array().unwrap();
    let at = ticks.iter().position(|t| t == "1k").unwrap();
    assert_eq!(fig["layout"]["yaxis"]["tickvals"][at], 15.0);
}

/// On a log axis, traces stay in Hz but lines and ranges are in log10 units.
#[test]
fn log_axis_places_lines_in_log_units() {
    use spectrograms::{LogHzParams, LogParams};
    let params = SpectrogramPlotParams::new()
        .spectrogram_type(audio_samples_plotting::SpectrogramType::LogFreqDb {
            loghz_params: LogHzParams::new(nzu!(64), 50.0, 8000.0).unwrap(),
            db_params: LogParams::new(-80.0).unwrap(),
        })
        .auto_zoom_freq(false);
    let plot = mono()
        .plot_spectrogram_with(&params)
        .unwrap()
        .add_hline(1000.0, None)
        .add_track(Track::pitch([(0.1, Some(440.0))]));
    let fig = plot.figure();
    assert_eq!(fig["layout"]["yaxis"]["type"], "log");
    assert!((fig["layout"]["shapes"][0]["y0"].as_f64().unwrap() - 3.0).abs() < 1e-12);
    assert_eq!(fig["data"][1]["y"][0], 440.0);
}

#[test]
fn a_pitch_track_has_gaps_where_unvoiced() {
    let audio = mono();
    let plot = audio.plot_spectrogram().unwrap().add_track(Track::pitch([
        (0.1, Some(440.0)),
        (0.2, None),
        (0.3, Some(440.0)),
    ]));
    let y = &plot.figure()["data"][1]["y"];
    assert!(
        y[1].is_null(),
        "NaN is written as null, which Plotly draws as a gap"
    );
}

#[test]
fn the_secondary_axis_is_shared() {
    let audio = mono();
    let plot = audio
        .plot_waveform()
        .unwrap()
        .add_track(Track::energy(&audio, nzu!(1024), nzu!(256)))
        .add_track(Track::zero_crossing_rate(&audio, nzu!(1024), nzu!(256)));
    let fig = plot.figure();
    assert_eq!(fig["data"][1]["yaxis"], "y2");
    assert_eq!(fig["data"][2]["yaxis"], "y2");
    assert_eq!(
        fig["layout"]["yaxis2"]["title"]["text"],
        "Energy / Zero crossings per second"
    );
}

#[test]
fn composite_links_time_axes_and_keeps_spectra_free() {
    let audio = mono();
    let page = CompositePlot::new()
        .add_plot(audio.plot_waveform().unwrap())
        .add_plot(audio.plot_magnitude_spectrum().unwrap())
        .add_plot(audio.plot_spectrogram().unwrap())
        .build()
        .unwrap();
    let layout = &page.figure()["layout"];
    // Waveform x, spectrum x2, spectrogram x3: only the time axes are linked.
    assert!(layout["xaxis2"].get("matches").is_none());
    assert_eq!(layout["xaxis3"]["matches"], "x");
    assert_eq!(layout["meta"]["time_axes"], serde_json::json!(["x", "x3"]));
}

#[test]
fn json_and_html_files_are_written() {
    let dir = std::env::temp_dir().join("audio_samples_plotting_integration");
    std::fs::create_dir_all(&dir).unwrap();
    let plot = mono().plot_waveform().unwrap();
    let json_path = dir.join("plot.json");
    plot.save(&json_path).unwrap();
    let parsed: Value =
        serde_json::from_str(&std::fs::read_to_string(&json_path).unwrap()).unwrap();
    assert_eq!(parsed["data"][0]["name"], "Waveform");
    assert_eq!(parsed["layout"], plot.figure()["layout"]);
    let html_path = dir.join("plot.HTML");
    plot.save(&html_path).unwrap();
    assert!(
        std::fs::read_to_string(&html_path)
            .unwrap()
            .contains("Plotly.newPlot")
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn spectrogram_window_hop_and_smoothing() {
    let audio = sine_wave::<f64>(440.0, Duration::from_secs(1), sample_rate!(16000), 0.5).unwrap();
    let frames = |params: &SpectrogramPlotParams| {
        let plot = audio.plot_spectrogram_with(params).unwrap();
        let trace = plot.figure()["data"][0].clone();
        (
            trace["x"].as_array().unwrap().len(),
            trace["zsmooth"].clone(),
        )
    };
    let (coarse, blocks) = frames(&SpectrogramPlotParams::mel_db());
    assert_eq!(blocks, false);
    let fine = SpectrogramPlotParams::mel_db()
        .fft(nzu!(1024), nzu!(128))
        .smooth(true);
    let (count, smooth) = frames(&fine);
    assert_eq!(smooth, "fast");
    assert!(count > 3 * coarse, "{count} frames, {coarse} before");
    // A hop longer than the window is cut to its length.
    let (count, _) = frames(&SpectrogramPlotParams::linear_db().fft(nzu!(512), nzu!(4096)));
    assert!((31..=33).contains(&count), "{count}");
}
