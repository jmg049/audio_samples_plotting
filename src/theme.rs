//! Colours and fonts for a whole plot.
//!
//! A [`Theme`] restyles a finished plot of any type: the background, text, grid, line
//! colours and colour scale. Apply it last, with
//! [`PlotUtils::theme`](crate::PlotUtils::theme).
//!
//! ```rust
//! use audio_samples::{sample_rate, sine_wave};
//! use audio_samples_plotting::{AudioPlotting, PlotUtils, Theme};
//! use std::time::Duration;
//!
//! let audio = sine_wave::<f64>(440.0, Duration::from_millis(50), sample_rate!(8000), 0.5)?;
//! let plot = audio.plot_waveform()?.theme(&Theme::dark());
//! assert_eq!(plot.figure()["layout"]["paper_bgcolor"], "#15110c");
//! # Ok::<(), audio_samples::AudioSampleError>(())
//! ```

use serde_json::{Map, Value, json};

use crate::figure::{axis_number_of_key, merge};
use crate::{Colormap, PALETTE};

/// The colour of unlabelled marker lines on a waveform, which a theme replaces with its
/// text colour.
pub(crate) const LINE_COLOR: &str = "#444444";

/// Colours and fonts for a whole plot. See the [module docs](self).
///
/// A theme replaces default colours only. A line colour you set yourself, or a colour map
/// other than [`Colormap::Viridis`], stays as it is, unless the line colour is one of
/// Plotly's ten default colours.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Theme {
    /// Page and plot background.
    pub background: String,
    /// Background of the controls beside a live plot.
    pub panel: String,
    /// Titles, axis labels and legend.
    pub text: String,
    /// Grid and zero lines.
    pub grid: String,
    /// Line colours, in the order the plot types use them: the first is the colour of a
    /// waveform or spectrum. Used in turn when a plot needs more.
    pub colors: Vec<String>,
    /// Colours of the spectrogram scale from quiet to loud, as positions in thousandths
    /// and CSS colours. The first position is 0 and the last is 1000. Empty keeps the
    /// plot's own scale.
    pub scale: Vec<(u16, String)>,
    /// CSS font family.
    pub font: String,
}

impl Theme {
    /// Amber on near black, with a colour scale that rises from the background, so that
    /// quiet parts of a spectrogram recede.
    #[must_use]
    pub fn dark() -> Self {
        Self {
            background: "#15110c".into(),
            panel: "#1e1811".into(),
            text: "#d9cdb8".into(),
            grid: "rgba(255, 226, 178, 0.09)".into(),
            colors: strings(&[
                "#ffab19", "#7fd1c7", "#ff7a59", "#f2d8a7", "#c79bf2", "#8fb8ff", "#f29ac0",
                "#a8d672", "#d9a066", "#b9a988",
            ]),
            scale: scale(&[
                (0, "#15110c"),
                (550, "#1d1216"),
                (670, "#48132c"),
                (770, "#a82a2c"),
                (870, "#f2761b"),
                (945, "#ffbf3d"),
                (1000, "#fff3c9"),
            ]),
            font: FONT.into(),
        }
    }

    /// Deep blue and orange on white, with a colour scale that rises from white, for
    /// documents and print.
    #[must_use]
    pub fn light() -> Self {
        Self {
            background: "#ffffff".into(),
            panel: "#f5f6f8".into(),
            text: "#262b33".into(),
            grid: "rgba(38, 43, 51, 0.10)".into(),
            colors: strings(&[
                "#1d4e89", "#d9580d", "#12806a", "#b3261e", "#6b3fa0", "#80591f", "#b03a78",
                "#5c6470", "#7d7a00", "#0b7285",
            ]),
            scale: scale(&[
                (0, "#ffffff"),
                (550, "#f1f3f8"),
                (700, "#b9cbe3"),
                (820, "#5b87bb"),
                (920, "#1d4e89"),
                (1000, "#0a1f3d"),
            ]),
            font: FONT.into(),
        }
    }

    /// Sets the page and plot background, any CSS colour.
    #[must_use]
    pub fn background(mut self, color: impl Into<String>) -> Self {
        self.background = color.into();
        self
    }

    /// Sets the line colours. An empty list keeps the plot's own colours.
    #[must_use]
    pub fn colors<S: Into<String>>(mut self, colors: impl IntoIterator<Item = S>) -> Self {
        self.colors = colors.into_iter().map(Into::into).collect();
        self
    }

    /// Sets the CSS font family.
    #[must_use]
    pub fn font(mut self, family: impl Into<String>) -> Self {
        self.font = family.into();
        self
    }

    /// Restyles `figure`.
    pub(crate) fn apply(&self, figure: &mut Value) {
        if let Some(traces) = figure.get_mut("data").and_then(Value::as_array_mut) {
            for trace in traces {
                self.recolor(trace);
                self.rescale(trace);
            }
        }
        let Some(layout) = figure.get_mut("layout").and_then(Value::as_object_mut) else {
            return;
        };
        for (key, value) in layout.iter_mut() {
            if key.starts_with("coloraxis") {
                self.rescale(value);
            } else if axis_number_of_key(key, 'x').is_some()
                || axis_number_of_key(key, 'y').is_some()
            {
                if let Some(axis) = value.as_object_mut() {
                    merge(
                        axis,
                        json!({"gridcolor": self.grid, "zerolinecolor": self.grid, "linecolor": self.grid}),
                    );
                }
            } else if key == "shapes" || key == "annotations" {
                for item in value.as_array_mut().into_iter().flatten() {
                    self.recolor(item);
                }
            }
        }
        merge(
            layout,
            json!({
                "paper_bgcolor": self.background,
                "plot_bgcolor": self.background,
                "font": {"color": self.text, "family": self.font},
                "legend": {"bgcolor": "rgba(0, 0, 0, 0)"},
                "hoverlabel": {
                    "bgcolor": self.panel,
                    "bordercolor": self.grid,
                    "font": {"color": self.text, "family": self.font},
                },
                "meta": {"theme": {
                    "background": self.background,
                    "panel": self.panel,
                    "text": self.text,
                    "grid": self.grid,
                    "accent": self.colors.first().map_or(PALETTE[0], String::as_str),
                }},
            }),
        );
    }

    /// Replaces the default colours of a trace, shape or annotation.
    pub(crate) fn recolor(&self, item: &mut Value) {
        let Some(item) = item.as_object_mut() else {
            return;
        };
        for key in ["color", "fillcolor"] {
            self.replace(item, key);
        }
        for key in ["line", "marker", "font"] {
            if let Some(part) = item.get_mut(key).and_then(Value::as_object_mut) {
                self.replace(part, "color");
            }
        }
    }

    fn replace(&self, part: &mut Map<String, Value>, key: &str) {
        match part.get_mut(key) {
            Some(Value::Array(colors)) => {
                for color in colors {
                    if let Some(new) = color.as_str().and_then(|c| self.themed(c)) {
                        *color = json!(new);
                    }
                }
            }
            Some(color) => {
                if let Some(new) = color.as_str().and_then(|c| self.themed(c)) {
                    *color = json!(new);
                }
            }
            None => {}
        }
    }

    /// This theme's colour in place of the default `color`.
    fn themed(&self, color: &str) -> Option<&str> {
        if color == LINE_COLOR {
            return Some(&self.text);
        }
        let index = PALETTE.iter().position(|p| *p == color)?;
        self.colors.iter().cycle().nth(index).map(String::as_str)
    }

    /// Replaces the default colour scale of a heatmap trace or colour axis.
    fn rescale(&self, part: &mut Value) {
        if !self.scale.is_empty() && part["colorscale"] == Colormap::Viridis.plotly_name() {
            let stops: Vec<Value> = self
                .scale
                .iter()
                .map(|(at, color)| json!([f64::from(*at) / 1000.0, color]))
                .collect();
            part["colorscale"] = Value::Array(stops);
        }
    }
}

const FONT: &str = "Inter, Cantarell, \"Segoe UI\", system-ui, sans-serif";

fn strings(colors: &[&str]) -> Vec<String> {
    colors.iter().map(|c| (*c).to_owned()).collect()
}

fn scale(stops: &[(u16, &str)]) -> Vec<(u16, String)> {
    stops.iter().map(|(at, c)| (*at, (*c).to_owned())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        AudioPlotting, CompositePlot, Markers, PlotUtils, SpectrogramPlotParams, TimeOverlays,
        WaveformPlotParams,
    };
    use audio_samples::{AudioSamples, sample_rate, sine_wave};
    use std::time::Duration;

    fn tone() -> AudioSamples<'static, f64> {
        sine_wave::<f64>(440.0, Duration::from_millis(500), sample_rate!(16000), 0.5).unwrap()
    }

    #[test]
    fn restyles_every_part_of_a_composite() {
        let theme = Theme::dark();
        let audio = tone();
        let page = CompositePlot::new()
            .add_plot(audio.plot_waveform().unwrap().add_vline(0.1, Some("here")))
            .add_plot(audio.plot_spectrogram().unwrap())
            .build()
            .unwrap()
            .theme(&theme);
        let fig = page.figure();
        assert_eq!(fig["data"][0]["line"]["color"], theme.colors[0].as_str());
        let layout = &fig["layout"];
        assert_eq!(layout["plot_bgcolor"], theme.background.as_str());
        assert_eq!(layout["xaxis2"]["gridcolor"], theme.grid.as_str());
        assert_eq!(layout["xaxis2"]["matches"], "x"); // the structure is untouched
        assert_eq!(
            layout["coloraxis"]["colorscale"][0],
            json!([0.0, "#15110c"])
        );
        assert_eq!(layout["shapes"][0]["line"]["color"], theme.text.as_str());
        assert!(page.html().contains("background: #15110c"));
    }

    #[test]
    fn keeps_colours_that_were_chosen() {
        let audio = tone();
        let wave = audio
            .plot_waveform_with(&WaveformPlotParams::new().color("hotpink"))
            .unwrap()
            .add_markers(Markers::onsets(vec![0.1]).color("teal"))
            .theme(&Theme::light());
        assert_eq!(wave.figure()["data"][0]["line"]["color"], "hotpink");
        assert_eq!(
            wave.figure()["layout"]["shapes"][0]["line"]["color"],
            "teal"
        );
        let spec = audio
            .plot_spectrogram_with(&SpectrogramPlotParams::linear_db().colormap(Colormap::Greys))
            .unwrap()
            .theme(&Theme::light());
        assert_eq!(spec.figure()["layout"]["coloraxis"]["colorscale"], "Greys");
    }

    #[test]
    fn applying_a_theme_twice_changes_nothing() {
        let once = tone().plot_spectrogram().unwrap().theme(&Theme::dark());
        let twice = once.clone().theme(&Theme::dark());
        assert_eq!(once.figure(), twice.figure());
    }

    #[test]
    fn scales_cover_the_whole_range_in_order() {
        for theme in [Theme::dark(), Theme::light()] {
            assert_eq!(theme.scale.first().map(|s| s.0), Some(0));
            assert_eq!(theme.scale.last().map(|s| s.0), Some(1000));
            assert!(theme.scale.windows(2).all(|w| w[0].0 < w[1].0));
            assert_eq!(theme.colors.len(), PALETTE.len());
        }
    }
}
