//! The Plotly figure behind every plot, and [`PlotUtils`], the output methods
//! every plot shares.
//!
//! A plot is a [Plotly figure](https://plotly.com/javascript/reference/): a JSON
//! object with `data` (the traces), `layout` and `config`. [`PlotUtils::figure`]
//! returns it, so anything Plotly supports can be changed after a plot is made.

use std::path::Path;

use audio_samples::{AudioSampleError, AudioSampleResult, ParameterError};
use serde_json::{Map, Value, json};

use crate::{FontSizes, PlotParams};

/// The Plotly.js build the HTML pages load.
pub(crate) const PLOTLY_JS: &str = "https://cdn.plot.ly/plotly-3.0.1.min.js";

/// Width and height in pixels of saved images.
#[cfg(feature = "static-plots")]
const IMAGE_SIZE: (usize, usize) = (1920, 1080);

/// Output methods shared by every plot: HTML, files, and a native window.
///
/// Every plot type implements this trait. Import it to call the methods:
///
/// ```rust
/// use audio_samples::{sample_rate, sine_wave};
/// use audio_samples_plotting::{AudioPlotting, PlotUtils};
/// use std::time::Duration;
///
/// let audio = sine_wave::<f64>(440.0, Duration::from_millis(50), sample_rate!(8000), 0.5)?;
/// let plot = audio.plot_waveform()?;
/// let page = plot.html();
/// assert!(page.contains("Plotly.newPlot"));
/// assert_eq!(plot.figure()["data"].as_array().map(Vec::len), Some(1));
/// # Ok::<(), audio_samples::AudioSampleError>(())
/// ```
pub trait PlotUtils {
    /// The Plotly figure: a JSON object with `data`, `layout` and `config`.
    fn figure(&self) -> &Value;

    /// The Plotly figure, to change it before output. The plot's own methods
    /// expect the figure they built: keep the existing traces and axes in place.
    fn figure_mut(&mut self) -> &mut Value;

    /// Restyles the plot with `theme`: background, text, grid, line colours and colour
    /// scale. Apply it after everything else, since it changes what is there now.
    /// Colours you chose yourself stay; see [`Theme`](crate::Theme).
    #[must_use]
    fn theme(mut self, theme: &crate::Theme) -> Self
    where
        Self: Sized,
    {
        theme.apply(self.figure_mut());
        self
    }

    /// A complete HTML page that draws the plot and fills the browser window.
    ///
    /// The page loads Plotly.js from its CDN, so it needs network access when
    /// opened. The plot is drawn in the element with id `plot`.
    #[must_use]
    fn html(&self) -> String {
        page(self.figure())
    }

    /// An HTML fragment, a `<div>` and a `<script>`, that draws the plot into
    /// an element with id `div_id`. The page around it must load Plotly.js
    /// first.
    #[must_use]
    fn inline_html(&self, div_id: &str) -> String {
        inline(self.figure(), div_id)
    }

    /// Writes the plot to a file. The extension chooses the format, in any letter case:
    ///
    /// - `html`: the page from [`html`](Self::html).
    /// - `json`: the Plotly figure.
    /// - `png`, `svg`, `jpeg`, `jpg`, `webp`: an image of 1920 by 1080 pixels,
    ///   with the `static-plots` feature.
    ///
    /// # Errors
    ///
    /// - [`AudioSampleError::Feature`] for an image format without `static-plots`.
    /// - [`AudioSampleError::Parameter`] for any other extension, or none.
    /// - An I/O error if the file cannot be written, or a processing error if
    ///   the image export fails.
    fn save<P: AsRef<Path>>(&self, path: P) -> AudioSampleResult<()> {
        save(self.figure(), path.as_ref())
    }

    /// Opens the plot in a native window through [`html_view`](https://docs.rs/html_view)
    /// and returns once the window is open.
    ///
    /// # Errors
    ///
    /// A processing error if the window cannot be opened.
    #[cfg(feature = "html_view")]
    fn show(&self) -> AudioSampleResult<()> {
        html_view::show(self.html()).map_err(|e| {
            AudioSampleError::Processing(audio_samples::ProcessingError::external_dependency(
                "html_view",
                "show",
                e.to_string(),
            ))
        })?;
        Ok(())
    }
}

/// Implements [`PlotUtils`] for a struct with a `figure: Figure` field.
macro_rules! impl_plot_utils {
    ($($ty:ty),+ $(,)?) => {$(
        impl $crate::PlotUtils for $ty {
            #[inline]
            fn figure(&self) -> &serde_json::Value {
                &self.figure.0
            }

            #[inline]
            fn figure_mut(&mut self) -> &mut serde_json::Value {
                &mut self.figure.0
            }
        }
    )+};
}
pub(crate) use impl_plot_utils;

/// A Plotly figure under construction, with helpers for the parts the plot
/// types change.
#[derive(Debug, Clone)]
pub struct Figure(pub(crate) Value);

impl Figure {
    /// An empty figure that resizes with its container.
    pub(crate) fn new() -> Self {
        Self(json!({
            "data": [],
            "layout": {},
            "config": {"responsive": true, "displaylogo": false},
        }))
    }

    pub(crate) fn traces(&self) -> &[Value] {
        self.0["data"].as_array().map_or(&[], Vec::as_slice)
    }

    pub(crate) fn traces_mut(&mut self) -> &mut Vec<Value> {
        array_mut(&mut self.0, "data")
    }

    pub(crate) fn add_trace(&mut self, trace: Value) {
        self.traces_mut().push(trace);
    }

    pub(crate) fn layout_mut(&mut self) -> &mut Map<String, Value> {
        object_mut(&mut self.0, "layout")
    }

    pub(crate) fn layout(&self) -> &Value {
        &self.0["layout"]
    }

    pub(crate) fn add_shape(&mut self, shape: Value) {
        array_mut(self.layout_value_mut(), "shapes").push(shape);
    }

    pub(crate) fn add_annotation(&mut self, annotation: Value) {
        array_mut(self.layout_value_mut(), "annotations").push(annotation);
    }

    pub(crate) fn layout_value_mut(&mut self) -> &mut Value {
        self.layout_mut();
        &mut self.0["layout"]
    }

    /// The layout object of axis `id` (`"x"`, `"y2"`, ...), created if missing.
    pub(crate) fn axis_mut(&mut self, id: &str) -> &mut Map<String, Value> {
        object_mut(self.layout_value_mut(), &axis_key(id))
    }

    /// Merges `fields` into the layout object of axis `id`.
    pub(crate) fn set_axis(&mut self, id: &str, fields: Value) {
        merge(self.axis_mut(id), fields);
    }

    /// Merges `fields` into the layout.
    pub(crate) fn set_layout(&mut self, fields: Value) {
        merge(self.layout_mut(), fields);
    }

    /// The highest axis number used for `letter` (`'x'` or `'y'`) in the layout
    /// or the traces; 1 for `x`/`y`.
    pub(crate) fn last_axis_number(&self, letter: char) -> usize {
        let from_layout = self
            .layout()
            .as_object()
            .into_iter()
            .flat_map(|m| m.keys())
            .filter_map(|k| axis_number_of_key(k, letter));
        let from_traces = self.traces().iter().filter_map(|t| {
            t.get(format!("{letter}axis"))
                .and_then(Value::as_str)
                .and_then(|id| axis_number(id, letter))
        });
        from_layout.chain(from_traces).max().unwrap_or(1)
    }

    /// Records `x_axis` as an axis that shows time in seconds. Composite plots
    /// link the time axes of their parts.
    pub(crate) fn mark_time_axis(&mut self, x_axis: &str) {
        let meta = object_mut(self.layout_value_mut(), "meta");
        let list = meta
            .entry("time_axes")
            .or_insert_with(|| Value::Array(Vec::new()));
        if let Value::Array(list) = list {
            list.push(Value::from(x_axis));
        }
    }

    /// Applies the shared styling of [`PlotParams`]: title, fonts, legend and grid.
    pub(crate) fn apply_params(&mut self, params: &PlotParams) {
        let fonts = params.font_sizes.unwrap_or_default();
        if let Some(title) = &params.title {
            self.set_layout(json!({"title": {"text": title, "font": {"size": fonts.title.get()}}}));
        }
        if let Some(show) = params.show_legend {
            self.set_layout(json!({"showlegend": show}));
        }
        self.set_layout(json!({"legend": {"font": {"size": fonts.legend.get()}}}));
        if let Some(title) = &params.legend_title {
            self.set_layout(json!({"legend": {"title": {"text": title}}}));
        }
        self.style_axes(&fonts, params.grid);
    }

    /// Sets tick and title font sizes and grid visibility on every axis in the layout.
    fn style_axes(&mut self, fonts: &FontSizes, grid: bool) {
        let keys: Vec<String> = self
            .layout()
            .as_object()
            .into_iter()
            .flat_map(|m| m.keys())
            .filter(|k| {
                axis_number_of_key(k, 'x').is_some() || axis_number_of_key(k, 'y').is_some()
            })
            .cloned()
            .collect();
        for key in keys {
            let axis = object_mut(self.layout_value_mut(), &key);
            merge(
                axis,
                json!({
                    "tickfont": {"size": fonts.ticks.get()},
                    "title": {"font": {"size": fonts.axis_labels.get()}},
                }),
            );
            // A secondary axis keeps its own grid setting, so its lines do not
            // cross those of the main axis.
            if !axis.contains_key("overlaying") {
                axis.insert("showgrid".into(), Value::Bool(grid));
            }
        }
    }
}

/// `"x"` -> `"xaxis"`, `"y3"` -> `"yaxis3"`.
pub(crate) fn axis_key(id: &str) -> String {
    let (letter, number) = id.split_at(1);
    format!("{letter}axis{number}")
}

/// The axis id for a 1-based axis number: 1 -> `"x"`, 3 -> `"x3"`.
pub(crate) fn axis_id(letter: char, number: usize) -> String {
    if number <= 1 {
        letter.to_string()
    } else {
        format!("{letter}{number}")
    }
}

/// `"y3"` -> `Some(3)`, `"y"` -> `Some(1)`, anything else -> `None`.
pub(crate) fn axis_number(id: &str, letter: char) -> Option<usize> {
    let rest = id.strip_prefix(letter)?;
    if rest.is_empty() {
        Some(1)
    } else {
        rest.parse().ok().filter(|n| *n >= 1)
    }
}

/// `"yaxis3"` -> `Some(3)` for `'y'`.
pub(crate) fn axis_number_of_key(key: &str, letter: char) -> Option<usize> {
    let rest = key.strip_prefix(letter)?.strip_prefix("axis")?;
    if rest.is_empty() {
        Some(1)
    } else {
        rest.parse().ok().filter(|n| *n >= 1)
    }
}

/// Merges `fields` into `target`: objects merge key by key, anything else replaces.
pub(crate) fn merge(target: &mut Map<String, Value>, fields: Value) {
    if let Value::Object(fields) = fields {
        for (key, value) in fields {
            match (target.get_mut(&key), value) {
                (Some(Value::Object(existing)), Value::Object(new)) => {
                    merge(existing, Value::Object(new));
                }
                (_, value) => {
                    target.insert(key, value);
                }
            }
        }
    }
}

/// `value` as an object, replacing it with an empty one when it is another kind of value.
fn as_map(value: &mut Value) -> &mut Map<String, Value> {
    match value {
        Value::Object(map) => map,
        other => {
            *other = Value::Object(Map::new());
            as_map(other)
        }
    }
}

/// `value` as an array, replacing it with an empty one when it is another kind of value.
fn as_vec(value: &mut Value) -> &mut Vec<Value> {
    match value {
        Value::Array(list) => list,
        other => {
            *other = Value::Array(Vec::new());
            as_vec(other)
        }
    }
}

/// The object at `key` in `value`, created if missing or not an object.
pub(crate) fn object_mut<'v>(value: &'v mut Value, key: &str) -> &'v mut Map<String, Value> {
    let entry = as_map(value)
        .entry(key.to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    as_map(entry)
}

/// The array at `key` in `value`, created if missing or not an array.
pub(crate) fn array_mut<'v>(value: &'v mut Value, key: &str) -> &'v mut Vec<Value> {
    let entry = as_map(value)
        .entry(key.to_owned())
        .or_insert_with(|| Value::Array(Vec::new()));
    as_vec(entry)
}

/// Escapes text for an HTML element body.
fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// The figure as JSON that is safe inside a `<script>` element.
fn script_json(figure: &Value) -> String {
    figure.to_string().replace("</", "<\\/")
}

/// The page title: the plot title, or "Plot".
fn page_title(figure: &Value) -> String {
    figure["layout"]["title"]["text"]
        .as_str()
        .filter(|t| !t.is_empty())
        .unwrap_or("Plot")
        .to_owned()
}

/// `value` without the characters that could end a CSS declaration or a style element.
fn css_value(value: &str) -> String {
    value
        .chars()
        .filter(|c| !matches!(c, '<' | '>' | '{' | '}' | ';'))
        .collect()
}

/// A complete page that draws `figure` into a full-window element with id `plot`.
pub(crate) fn page(figure: &Value) -> String {
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>{title}</title>
<script src="{PLOTLY_JS}"></script>
<style>html, body {{ margin: 0; height: 100%; background: {background}; }} #plot {{ width: 100vw; height: 100vh; }}</style>
</head>
<body>
<div id="plot"></div>
<script>
const figure = {json};
Plotly.newPlot("plot", figure.data, figure.layout, figure.config);
</script>
</body>
</html>
"#,
        title = escape_html(&page_title(figure)),
        background = css_value(figure["layout"]["paper_bgcolor"].as_str().unwrap_or("#fff")),
        json = script_json(figure),
    )
}

/// A `<div>` with id `div_id` and a script that draws `figure` into it.
pub(crate) fn inline(figure: &Value, div_id: &str) -> String {
    let id = escape_html(div_id).replace('"', "&quot;");
    let id_json = Value::from(div_id).to_string().replace("</", "<\\/");
    format!(
        r#"<div id="{id}" style="width: 100%; height: 100%; min-height: 360px;"></div>
<script>
(function () {{
  const figure = {json};
  Plotly.newPlot({id_json}, figure.data, figure.layout, figure.config);
}})();
</script>
"#,
        json = script_json(figure),
    )
}

fn save(figure: &Value, path: &Path) -> AudioSampleResult<()> {
    let extension = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    let write = |contents: String| {
        std::fs::write(path, contents).map_err(|e| AudioSampleError::io("save", &e))
    };
    match extension.as_str() {
        "html" => write(page(figure)),
        "json" => write(figure.to_string()),
        "png" | "svg" | "jpeg" | "jpg" | "webp" => save_image(figure, path, &extension),
        other => Err(AudioSampleError::Parameter(ParameterError::invalid_value(
            "path",
            format!(
                "extension {other:?} is not supported; use html, json, png, svg, jpeg, jpg or webp"
            ),
        ))),
    }
}

#[cfg(feature = "static-plots")]
fn save_image(figure: &Value, path: &Path, extension: &str) -> AudioSampleResult<()> {
    use plotly_static::StaticExporterBuilder;
    let failed = |e: String| {
        AudioSampleError::Processing(audio_samples::ProcessingError::external_dependency(
            "plotly_static",
            "save",
            e,
        ))
    };
    let mut exporter = StaticExporterBuilder::default()
        .build()
        .map_err(|e| failed(e.to_string()))?;
    let (width, height) = IMAGE_SIZE;
    exporter
        .write_fig(path, figure, image_format(extension), width, height, 1.0)
        .map_err(|e| failed(e.to_string()))
}

#[cfg(not(feature = "static-plots"))]
fn save_image(_figure: &Value, _path: &Path, extension: &str) -> AudioSampleResult<()> {
    Err(AudioSampleError::Feature(
        audio_samples::FeatureError::NotEnabled {
            feature: "static-plots".to_string(),
            operation: format!("save a plot as {extension}"),
        },
    ))
}

/// The static image format for an image extension that [`PlotUtils::save`]
/// accepts, given in lower case.
#[cfg(feature = "static-plots")]
fn image_format(extension: &str) -> plotly_static::ImageFormat {
    use plotly_static::ImageFormat;
    match extension {
        "svg" => ImageFormat::SVG,
        "jpeg" | "jpg" => ImageFormat::JPEG,
        "webp" => ImageFormat::WEBP,
        _ => ImageFormat::PNG,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axis_names_round_trip() {
        assert_eq!(axis_key("x"), "xaxis");
        assert_eq!(axis_key("y12"), "yaxis12");
        assert_eq!(axis_id('y', 1), "y");
        assert_eq!(axis_id('y', 4), "y4");
        assert_eq!(axis_number("x3", 'x'), Some(3));
        assert_eq!(axis_number("x", 'x'), Some(1));
        assert_eq!(axis_number("y3", 'x'), None);
        assert_eq!(axis_number_of_key("yaxis2", 'y'), Some(2));
        assert_eq!(axis_number_of_key("yaxis", 'y'), Some(1));
        assert_eq!(axis_number_of_key("legend", 'y'), None);
    }

    #[test]
    fn merge_keeps_unrelated_keys() {
        let mut fig = Figure::new();
        fig.set_axis("x", json!({"title": {"text": "Time (s)"}}));
        fig.set_axis(
            "x",
            json!({"title": {"font": {"size": 12}}, "showgrid": true}),
        );
        assert_eq!(fig.0["layout"]["xaxis"]["title"]["text"], "Time (s)");
        assert_eq!(fig.0["layout"]["xaxis"]["title"]["font"]["size"], 12);
        assert_eq!(fig.0["layout"]["xaxis"]["showgrid"], true);
    }

    #[test]
    fn page_escapes_script_end_tags() {
        let mut fig = Figure::new();
        fig.set_layout(json!({"title": {"text": "</script><b>"}}));
        let html = page(&fig.0);
        assert_eq!(html.matches("</script>").count(), 2);
        assert!(html.contains("<title>&lt;/script&gt;&lt;b&gt;</title>"));
    }

    #[test]
    fn save_rejects_unknown_extensions() {
        let fig = Figure::new();
        let path = std::env::temp_dir().join("audio_samples_plotting_test.txt");
        assert!(matches!(
            save(&fig.0, &path),
            Err(AudioSampleError::Parameter(_))
        ));
        let path = std::env::temp_dir().join("audio_samples_plotting_test");
        assert!(matches!(
            save(&fig.0, &path),
            Err(AudioSampleError::Parameter(_))
        ));
    }

    #[cfg(not(feature = "static-plots"))]
    #[test]
    fn images_need_the_feature() {
        let fig = Figure::new();
        let path = std::env::temp_dir().join("audio_samples_plotting_test.PNG");
        assert!(matches!(
            save(&fig.0, &path),
            Err(AudioSampleError::Feature(_))
        ));
    }

    #[cfg(feature = "static-plots")]
    #[test]
    fn image_format_by_extension() {
        use plotly_static::ImageFormat;
        assert!(matches!(image_format("svg"), ImageFormat::SVG));
        assert!(matches!(image_format("jpg"), ImageFormat::JPEG));
        assert!(matches!(image_format("webp"), ImageFormat::WEBP));
        assert!(matches!(image_format("png"), ImageFormat::PNG));
    }
}
