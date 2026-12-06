//! Lissajous plots (stereo X-Y plots, vectorscopes): the left channel across,
//! the right channel up, drawn as a line from sample to sample. When the signal
//! has more samples than `max_points`, every n-th sample is drawn as a dot.
//!
//! Identical channels give a diagonal line from bottom left to top right;
//! opposite channels give the other diagonal; unrelated channels fill the square.
//!
//! ```rust
//! use audio_samples::{sample_rate, stereo_sine_wave};
//! use audio_samples_plotting::{AudioPlotting, LissajousParams, PlotUtils};
//! use std::time::Duration;
//!
//! let audio = stereo_sine_wave::<f32>(440.0, Duration::from_millis(100), sample_rate!(16000), 0.5)?;
//! let plot = audio.plot_lissajous_with(&LissajousParams::new().max_points(500))?;
//! assert!(plot.figure()["data"][0]["x"].as_array().map_or(usize::MAX, Vec::len) <= 500);
//! assert!(audio_samples::sine_wave::<f32>(440.0, Duration::from_millis(10), sample_rate!(16000), 0.5)?
//!     .plot_lissajous()
//!     .is_err());
//! # Ok::<(), audio_samples::AudioSampleError>(())
//! ```

use audio_samples::{AudioSampleResult, AudioSamples, StandardSample};
use serde_json::json;

use crate::figure::{Figure, impl_plot_utils};
use crate::waveform::channel_samples;
use crate::{PALETTE, PlotParams, plot_params_setters};

/// Parameters of a Lissajous plot.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct LissajousParams {
    /// Title, axis labels, fonts, legend and grid.
    pub plot_params: PlotParams,
    /// The most points to draw. Longer signals use every n-th sample, spread
    /// over the whole signal, drawn as dots. Default 50 000; `None` draws
    /// every sample.
    pub max_points: Option<usize>,
}

impl Default for LissajousParams {
    fn default() -> Self {
        Self {
            plot_params: PlotParams::default(),
            max_points: Some(50_000),
        }
    }
}

plot_params_setters!(LissajousParams);

impl LissajousParams {
    /// The default parameters.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the most points to draw.
    #[must_use]
    pub const fn max_points(mut self, max_points: usize) -> Self {
        self.max_points = Some(max_points);
        self
    }
}

/// A Lissajous plot. Made by
/// [`AudioPlotting::plot_lissajous`](crate::AudioPlotting::plot_lissajous).
#[derive(Debug, Clone)]
pub struct LissajousPlot {
    figure: Figure,
}

impl_plot_utils!(LissajousPlot);

pub(crate) fn create<T: StandardSample>(
    audio: &AudioSamples<'_, T>,
    params: &LissajousParams,
) -> AudioSampleResult<LissajousPlot> {
    let n_channels = audio.num_channels().get();
    if n_channels != 2 {
        return Err(audio_samples::LayoutError::channel_count_unsupported(
            "Lissajous plot",
            audio_samples::ChannelRequirement::Stereo,
            n_channels,
        )
        .into());
    }
    let channels = channel_samples(audio);
    let total = channels[0].len();
    let stride = match params.max_points {
        Some(cap) if cap > 0 && total > cap => total.div_ceil(cap),
        _ => 1,
    };
    let left: Vec<f64> = channels[0].iter().step_by(stride).copied().collect();
    let right: Vec<f64> = channels[1].iter().step_by(stride).copied().collect();
    let extent = left
        .iter()
        .chain(&right)
        .fold(0.0_f64, |m, v| m.max(v.abs()))
        .max(1e-9)
        * 1.05;

    let mut figure = Figure::new();
    let mut trace = json!({
        "type": "scatter",
        "name": "Left against right",
        "x": left,
        "y": right,
        "meta": {"role": "plot"},
    });
    if stride == 1 {
        trace["mode"] = json!("lines");
        trace["line"] = json!({"color": PALETTE[0], "width": 1});
        trace["opacity"] = json!(0.7);
    } else {
        // A line between samples that are not neighbours would draw strokes
        // the signal never makes, so skipped samples give dots instead.
        trace["mode"] = json!("markers");
        trace["marker"] = json!({"color": PALETTE[0], "size": 2, "opacity": 0.4});
    }
    figure.add_trace(trace);
    // Guides: the diagonals for identical and opposite channels.
    for (name, sign) in [("L = R", 1.0), ("L = -R", -1.0)] {
        figure.add_shape(json!({
            "type": "line",
            "x0": -extent, "x1": extent,
            "y0": -extent * sign, "y1": extent * sign,
            "line": {"color": "#999999", "width": 1, "dash": "dot"},
            "layer": "below",
            "name": name,
        }));
    }
    let x_title = params
        .plot_params
        .x_label
        .clone()
        .unwrap_or_else(|| "Left".to_owned());
    let y_title = params
        .plot_params
        .y_label
        .clone()
        .unwrap_or_else(|| "Right".to_owned());
    // Equal scales on both axes, so a circle looks like a circle.
    figure.set_axis(
        "x",
        json!({"title": {"text": x_title}, "range": [-extent, extent], "constrain": "domain"}),
    );
    figure.set_axis(
        "y",
        json!({
            "title": {"text": y_title},
            "range": [-extent, extent],
            "scaleanchor": "x",
            "scaleratio": 1,
            "constrain": "domain",
        }),
    );
    figure.apply_params(&params.plot_params);
    Ok(LissajousPlot { figure })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AudioPlotting, PlotUtils};
    use audio_samples::sample_rate;
    use ndarray::array;

    #[test]
    fn points_are_left_against_right() {
        let audio = AudioSamples::new_multi_channel(
            array![[0.0f32, 0.25, 0.5], [0.0f32, -0.25, -0.5]],
            sample_rate!(44100),
        )
        .unwrap();
        let plot = audio.plot_lissajous().unwrap();
        let fig = plot.figure();
        assert_eq!(fig["data"][0]["x"], json!([0.0, 0.25, 0.5]));
        assert_eq!(fig["data"][0]["y"], json!([0.0, -0.25, -0.5]));
        assert_eq!(fig["layout"]["yaxis"]["scaleanchor"], "x");
    }

    #[test]
    fn max_points_strides_over_the_whole_signal() {
        let audio = AudioSamples::new_multi_channel(
            array![
                [0.0f32, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9],
                [0.9f32, 0.8, 0.7, 0.6, 0.5, 0.4, 0.3, 0.2, 0.1, 0.0]
            ],
            sample_rate!(44100),
        )
        .unwrap();
        let plot = audio
            .plot_lissajous_with(&LissajousParams::new().max_points(3))
            .unwrap();
        let xs = plot.figure()["data"][0]["x"].as_array().unwrap();
        assert!(xs.len() <= 3);
        assert!(xs.last().unwrap().as_f64().unwrap() >= 0.5);
    }

    #[test]
    fn needs_two_channels() {
        let mono = AudioSamples::new_mono(array![0.0f32, 0.5, 1.0], sample_rate!(44100)).unwrap();
        assert!(mono.plot_lissajous().is_err());
        let three = AudioSamples::new_multi_channel(
            array![[0.0f32, 0.5], [0.5f32, 1.0], [1.0f32, 0.0]],
            sample_rate!(44100),
        )
        .unwrap();
        assert!(three.plot_lissajous().is_err());
    }
}
