//! Waveform plots: amplitude against time for each channel.
//!
//! ```rust
//! use audio_samples::{sample_rate, stereo_sine_wave};
//! use audio_samples_plotting::{AudioPlotting, ChannelManagementStrategy, PlotUtils, WaveformPlotParams};
//! use std::time::Duration;
//!
//! let audio = stereo_sine_wave::<f32>(220.0, Duration::from_millis(100), sample_rate!(16000), 0.5)?;
//!
//! // One panel per channel (the default for multi-channel audio).
//! let panels = audio.plot_waveform()?;
//! assert_eq!(panels.figure()["data"].as_array().map(Vec::len), Some(2));
//!
//! // Both channels on one pair of axes.
//! let params = WaveformPlotParams::new().channels(ChannelManagementStrategy::Overlap);
//! let overlap = audio.plot_waveform_with(&params)?;
//! assert!(overlap.figure()["layout"].get("yaxis2").is_none());
//! # Ok::<(), audio_samples::AudioSampleError>(())
//! ```
//!
//! Waveforms take the overlays of [`TimeOverlays`].

use audio_samples::{AudioSampleResult, AudioSamples, AudioTypeConversion, StandardSample};
use serde_json::json;

use crate::figure::{Figure, axis_id, impl_plot_utils};
use crate::overlays::{TimeOverlays, sealed::OverlayTarget};
use crate::{
    ChannelManagementStrategy, DECIMATE_THRESHOLD, Layout, PALETTE, PlotParams,
    check_separate_channels, decimate_waveform, plot_params_setters,
};

/// Space between panels, as a fraction of the plot height or width.
pub(crate) const PANEL_GAP: f64 = 0.06;

/// A waveform plot. Made by [`AudioPlotting::plot_waveform`](crate::AudioPlotting::plot_waveform).
///
/// Output it with [`PlotUtils`](crate::PlotUtils) and draw on it with
/// [`TimeOverlays`].
#[derive(Debug, Clone)]
pub struct WaveformPlot {
    figure: Figure,
    label_size: usize,
}

impl_plot_utils!(WaveformPlot);

impl OverlayTarget for WaveformPlot {
    fn overlay_figure(&mut self) -> &mut Figure {
        &mut self.figure
    }

    fn hertz_to_axis(&self, _hz: f64, _position: bool) -> Option<f64> {
        None
    }

    fn line_color(&self) -> &'static str {
        crate::theme::LINE_COLOR
    }

    fn label_size(&self) -> usize {
        self.label_size
    }
}

impl TimeOverlays for WaveformPlot {}

impl WaveformPlot {
    /// The waveform as an HTML fragment for the explanation documents of
    /// `audio_samples::educational`.
    #[cfg(feature = "educational")]
    pub(crate) fn panel_html(&self, div_id: &str) -> String {
        crate::figure::inline(&self.figure.0, div_id)
    }
}

/// Parameters of a waveform plot.
///
/// ```rust
/// use audio_samples_plotting::{ChannelManagementStrategy, WaveformPlotParams};
///
/// let params = WaveformPlotParams::new()
///     .title("Take 3")
///     .color("#2a6f97")
///     .line_width(1.5)
///     .channels(ChannelManagementStrategy::Average);
/// assert_eq!(params.color.as_deref(), Some("#2a6f97"));
/// ```
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct WaveformPlotParams {
    /// Title, axis labels, fonts, legend and grid.
    pub plot_params: PlotParams,
    /// How to show more than one channel. Default `None`: one panel per channel.
    pub ch_mgmt_strategy: Option<ChannelManagementStrategy>,
    /// Line colour, any CSS colour. Default: Plotly blue, and a different
    /// colour per channel with [`Overlap`](ChannelManagementStrategy::Overlap).
    pub color: Option<String>,
    /// Line width in pixels. Default 1.
    pub line_width: Option<f64>,
    /// Draws a dot per point instead of a line.
    pub markers: bool,
}

plot_params_setters!(WaveformPlotParams);

impl WaveformPlotParams {
    /// The default parameters.
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets how to show more than one channel.
    #[inline]
    #[must_use]
    pub const fn channels(mut self, strategy: ChannelManagementStrategy) -> Self {
        self.ch_mgmt_strategy = Some(strategy);
        self
    }

    /// Sets the line colour, any CSS colour.
    #[inline]
    #[must_use]
    pub fn color(mut self, color: impl Into<String>) -> Self {
        self.color = Some(color.into());
        self
    }

    /// Sets the line width in pixels.
    #[inline]
    #[must_use]
    pub const fn line_width(mut self, width: f64) -> Self {
        self.line_width = Some(width);
        self
    }

    /// Draws a dot per point instead of a line.
    #[inline]
    #[must_use]
    pub const fn markers(mut self, markers: bool) -> Self {
        self.markers = markers;
        self
    }
}

/// The samples of each channel as `f64`, rescaled to `[-1, 1]` for integer types.
pub(crate) fn channel_samples<T: StandardSample>(audio: &AudioSamples<'_, T>) -> Vec<Vec<f64>> {
    let audio = audio.as_f64();
    if let Some(mono) = audio.as_mono() {
        return vec![mono.iter().copied().collect()];
    }
    audio.as_multi_channel().map_or_else(Vec::new, |multi| {
        (0..multi.nrows().get())
            .map(|c| multi.row(c).iter().copied().collect())
            .collect()
    })
}

/// The domain of panel `index` of `count`, from the top or the left.
pub(crate) fn panel_domain(index: usize, count: usize, from_top: bool) -> [f64; 2] {
    let size = (1.0 - PANEL_GAP * (count as f64 - 1.0)) / count as f64;
    let start = index as f64 * (size + PANEL_GAP);
    if from_top {
        [1.0 - start - size, 1.0 - start]
    } else {
        [start, start + size]
    }
}

pub(crate) fn create<T: StandardSample>(
    audio: &AudioSamples<'_, T>,
    params: &WaveformPlotParams,
) -> AudioSampleResult<WaveformPlot> {
    let strategy = params.ch_mgmt_strategy.unwrap_or_default();
    let channels = channel_samples(audio);
    let n_channels = channels.len();
    check_separate_channels(strategy, n_channels)?;

    let sample_rate = audio.sample_rate_hz();
    let mut figure = Figure::new();
    let x_title = params
        .plot_params
        .x_label
        .clone()
        .unwrap_or_else(|| "Time (s)".to_owned());
    let y_title = params
        .plot_params
        .y_label
        .clone()
        .unwrap_or_else(|| "Amplitude".to_owned());

    let trace = |name: &str, samples: &[f64], color: &str, x: &str, y: &str| {
        let times: Vec<f64> = (0..samples.len()).map(|i| i as f64 / sample_rate).collect();
        let (times, values) = decimate_waveform(&times, samples, DECIMATE_THRESHOLD.get());
        let width = params.line_width.unwrap_or(1.0);
        let mut trace = json!({
            "type": "scatter",
            "name": name,
            "x": times,
            "y": values,
            "xaxis": x,
            "yaxis": y,
            "meta": {"role": "plot"},
        });
        if params.markers {
            trace["mode"] = json!("markers");
            trace["marker"] = json!({"color": color, "size": 2.0 + 2.0 * width});
        } else {
            trace["mode"] = json!("lines");
            trace["line"] = json!({"color": color, "width": width});
        }
        trace
    };
    let color = |i: usize| {
        params
            .color
            .clone()
            .unwrap_or_else(|| PALETTE[i % PALETTE.len()].to_owned())
    };

    let single = |name: String, samples: Vec<f64>, figure: &mut Figure| {
        figure.add_trace(trace(&name, &samples, &color(0), "x", "y"));
    };

    match (n_channels, strategy) {
        (1, _) => single("Waveform".to_owned(), channels.concat(), &mut figure),
        (_, ChannelManagementStrategy::Average) => {
            let len = channels[0].len();
            let mean: Vec<f64> = (0..len)
                .map(|i| channels.iter().map(|c| c[i]).sum::<f64>() / n_channels as f64)
                .collect();
            single(
                format!("Average of {n_channels} channels"),
                mean,
                &mut figure,
            );
        }
        (_, ChannelManagementStrategy::First) => {
            single("Channel 1".to_owned(), channels[0].clone(), &mut figure);
        }
        (_, ChannelManagementStrategy::Last) => {
            let last = channels[n_channels - 1].clone();
            single(format!("Channel {n_channels}"), last, &mut figure);
        }
        (_, ChannelManagementStrategy::Overlap) => {
            for (i, samples) in channels.iter().enumerate() {
                let name = format!("Channel {}", i + 1);
                figure.add_trace(trace(&name, samples, &color(i), "x", "y"));
            }
        }
        (_, ChannelManagementStrategy::Separate(Layout::Vertical)) => {
            // One time axis at the bottom, one amplitude axis per panel.
            for (i, samples) in channels.iter().enumerate() {
                let y = axis_id('y', i + 1);
                let mut t = trace(&format!("Channel {}", i + 1), samples, &color(0), "x", &y);
                t["showlegend"] = json!(false);
                figure.add_trace(t);
                figure.set_axis(
                    &y,
                    json!({
                        "domain": panel_domain(i, n_channels, true),
                        "anchor": "x",
                        "title": {"text": format!("Ch {}", i + 1)},
                    }),
                );
            }
            figure.set_axis(
                "x",
                json!({"anchor": axis_id('y', n_channels), "title": {"text": x_title}}),
            );
            figure.mark_time_axis("x");
            figure.apply_params(&params.plot_params);
            return Ok(finish(figure, params));
        }
        (_, ChannelManagementStrategy::Separate(Layout::Horizontal)) => {
            // One amplitude axis on the left, one time axis per panel.
            for (i, samples) in channels.iter().enumerate() {
                let x = axis_id('x', i + 1);
                let mut t = trace(&format!("Channel {}", i + 1), samples, &color(0), &x, "y");
                t["showlegend"] = json!(false);
                figure.add_trace(t);
                let mut axis = json!({
                    "domain": panel_domain(i, n_channels, false),
                    "anchor": "y",
                    "title": {"text": format!("{x_title}, Ch {}", i + 1)},
                });
                if i > 0 {
                    axis["matches"] = json!("x");
                }
                figure.set_axis(&x, axis);
                figure.mark_time_axis(&x);
            }
            figure.set_axis("y", json!({"anchor": "x", "title": {"text": y_title}}));
            figure.apply_params(&params.plot_params);
            return Ok(finish(figure, params));
        }
    }

    figure.set_axis("x", json!({"title": {"text": x_title}}));
    figure.set_axis("y", json!({"title": {"text": y_title}}));
    figure.mark_time_axis("x");
    figure.apply_params(&params.plot_params);
    Ok(finish(figure, params))
}

fn finish(figure: Figure, params: &WaveformPlotParams) -> WaveformPlot {
    WaveformPlot {
        figure,
        label_size: params.plot_params.font_sizes.unwrap_or_default().misc.get(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AudioPlotting, PlotUtils};
    use audio_samples::sample_rate;

    fn stereo() -> AudioSamples<'static, f64> {
        audio_samples::stereo_sine_wave::<f64>(
            440.0,
            std::time::Duration::from_millis(100),
            sample_rate!(8000),
            0.5,
        )
        .unwrap()
    }

    #[test]
    fn separate_rejects_more_channels_than_panels() {
        use crate::MAX_SEPARATE_CHANNELS;
        let data = ndarray::Array2::<f64>::zeros((MAX_SEPARATE_CHANNELS + 1, 64));
        let audio = AudioSamples::new_multi_channel(data, sample_rate!(8000)).unwrap();
        assert!(matches!(
            audio.plot_waveform(),
            Err(audio_samples::AudioSampleError::Parameter(_))
        ));
        let overlap = WaveformPlotParams::new().channels(ChannelManagementStrategy::Overlap);
        assert!(audio.plot_waveform_with(&overlap).is_ok());

        let data = ndarray::Array2::<f64>::zeros((MAX_SEPARATE_CHANNELS, 64));
        let audio = AudioSamples::new_multi_channel(data, sample_rate!(8000)).unwrap();
        assert!(audio.plot_waveform().is_ok());
    }

    #[test]
    fn colour_width_and_title_are_applied() {
        let params = WaveformPlotParams::new()
            .title("Test")
            .color("red")
            .line_width(3.0)
            .grid(false);
        let plot = stereo().plot_waveform_with(&params).unwrap();
        let fig = plot.figure();
        assert_eq!(fig["layout"]["title"]["text"], "Test");
        for trace in fig["data"].as_array().unwrap() {
            assert_eq!(trace["line"]["color"], "red");
            assert_eq!(trace["line"]["width"], 3.0);
        }
        assert_eq!(fig["layout"]["xaxis"]["showgrid"], false);
    }

    #[test]
    fn vertical_panels_share_one_time_axis() {
        let plot = stereo().plot_waveform().unwrap();
        let fig = plot.figure();
        let data = fig["data"].as_array().unwrap();
        assert_eq!(data.len(), 2);
        assert!(data.iter().all(|t| t["xaxis"] == "x"));
        assert_eq!(data[1]["yaxis"], "y2");
        let top = fig["layout"]["yaxis"]["domain"].as_array().unwrap();
        let bottom = fig["layout"]["yaxis2"]["domain"].as_array().unwrap();
        assert!(top[0].as_f64().unwrap() > bottom[1].as_f64().unwrap());
        assert_eq!(fig["layout"]["xaxis"]["anchor"], "y2");
        assert_eq!(fig["layout"]["meta"]["time_axes"][0], "x");
    }

    #[test]
    fn horizontal_panels_link_their_time_axes() {
        let params = WaveformPlotParams::new()
            .channels(ChannelManagementStrategy::Separate(Layout::Horizontal));
        let plot = stereo().plot_waveform_with(&params).unwrap();
        let fig = plot.figure();
        assert_eq!(fig["data"][1]["xaxis"], "x2");
        assert_eq!(fig["layout"]["xaxis2"]["matches"], "x");
    }

    #[test]
    fn time_axis_spans_the_audio() {
        let audio = audio_samples::sine_wave::<f64>(
            100.0,
            std::time::Duration::from_secs(2),
            sample_rate!(44100),
            0.5,
        )
        .unwrap();
        let plot = audio.plot_waveform().unwrap();
        let x = plot.figure()["data"][0]["x"].as_array().unwrap();
        assert!(x.len() <= DECIMATE_THRESHOLD.get());
        assert_eq!(x[0], 0.0);
        let last = x.last().unwrap().as_f64().unwrap();
        assert!(
            (last - (88_199.0 / 44_100.0)).abs() < 1e-3,
            "last point at {last} s"
        );
    }

    #[test]
    fn average_has_one_trace() {
        let params = WaveformPlotParams::new().channels(ChannelManagementStrategy::Average);
        let plot = stereo().plot_waveform_with(&params).unwrap();
        let data = plot.figure()["data"].as_array().unwrap();
        assert_eq!(data.len(), 1);
        assert_eq!(data[0]["name"], "Average of 2 channels");
    }
}
