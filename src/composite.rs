//! Several plots in one page: [`CompositePlot`] puts plots into one Plotly
//! figure, stacked, side by side or in a grid ([`CompositeLayout`]).
//!
//! Plots with a time axis (waveforms and spectrograms) share it: zooming one
//! zooms them all, so a waveform stays lined up with its spectrogram.
//!
//! ```rust
//! use audio_samples::{sample_rate, sine_wave};
//! use audio_samples_plotting::{AudioPlotting, CompositePlot, PlotUtils};
//! use std::time::Duration;
//!
//! let audio = sine_wave::<f64>(440.0, Duration::from_millis(500), sample_rate!(16000), 0.5)?;
//! let page = CompositePlot::new()
//!     .title("A4")
//!     .add_plot(audio.plot_waveform()?)
//!     .add_plot(audio.plot_spectrogram()?)
//!     .build()?;
//!
//! let layout = &page.figure()["layout"];
//! assert_eq!(layout["xaxis2"]["matches"], "x"); // the time axes are linked
//! # Ok::<(), audio_samples::AudioSampleError>(())
//! ```

use audio_samples::{AudioSampleResult, ParameterError};
use serde_json::{Map, Value, json};

use crate::figure::{
    Figure, axis_id, axis_key, axis_number, axis_number_of_key, impl_plot_utils, merge,
};

/// Space between rows, as a fraction of the page height. It holds the time
/// axis labels of one row and the title of the next.
const ROW_GAP: f64 = 0.14;
/// Space between rows of a [`compact`](CompositePlot::compact) composite, which holds
/// the title of the next row only.
const COMPACT_ROW_GAP: f64 = 0.05;
/// Space between columns, as a fraction of the page width.
const COLUMN_GAP: f64 = 0.08;
/// Width kept free at the right of a cell for a colour bar.
const COLORBAR_ROOM: f64 = 0.07;
/// Extra width kept free for a second vertical axis on the right.
const SECONDARY_AXIS_ROOM: f64 = 0.06;

/// How [`CompositePlot`] arranges its plots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum CompositeLayout {
    /// One column, top to bottom. The default.
    #[default]
    Vertical,
    /// One row, left to right.
    Horizontal,
    /// A grid filled row by row, left to right.
    Grid {
        /// Number of rows.
        rows: usize,
        /// Number of columns.
        cols: usize,
    },
}

/// Several plots in one page and one Plotly figure.
///
/// Add plots with [`add_plot`](Self::add_plot), then call [`build`](Self::build),
/// which checks the plots fit the layout. Output it with
/// [`PlotUtils`](crate::PlotUtils).
#[derive(Debug, Clone)]
pub struct CompositePlot {
    parts: Vec<Value>,
    layout: CompositeLayout,
    title: Option<String>,
    link_time_axes: bool,
    compact: bool,
    row_heights: Vec<f64>,
    figure: Figure,
}

impl_plot_utils!(CompositePlot);

impl Default for CompositePlot {
    fn default() -> Self {
        Self::new()
    }
}

impl CompositePlot {
    /// An empty composite with the vertical layout.
    ///
    /// ```rust
    /// use audio_samples_plotting::CompositePlot;
    ///
    /// // An empty composite cannot be built.
    /// assert!(CompositePlot::new().build().is_err());
    /// ```
    #[must_use]
    pub fn new() -> Self {
        Self {
            parts: Vec::new(),
            layout: CompositeLayout::Vertical,
            title: None,
            link_time_axes: true,
            compact: false,
            row_heights: Vec::new(),
            figure: Figure::new(),
        }
    }

    /// Adds a plot. Plots appear in the order they are added.
    #[must_use]
    pub fn add_plot<P: crate::PlotUtils>(mut self, plot: P) -> Self {
        self.parts.push(plot.figure().clone());
        self.rebuild();
        self
    }

    /// Sets the arrangement.
    #[must_use]
    pub fn layout(mut self, layout: CompositeLayout) -> Self {
        self.layout = layout;
        self.rebuild();
        self
    }

    /// Sets the page title.
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self.rebuild();
        self
    }

    /// Links the time axes of the plots that have one, so they zoom and pan
    /// together. Default `true`.
    #[must_use]
    pub fn link_time_axes(mut self, link: bool) -> Self {
        self.link_time_axes = link;
        self.rebuild();
        self
    }

    /// Shows the time axis only under the lowest plot of each column, and closes the gap
    /// between rows. It applies while the time axes are linked. Default `false`.
    #[must_use]
    pub fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self.rebuild();
        self
    }

    /// Sets the heights of the rows from the top, relative to each other: `[1.0, 2.0]`
    /// makes the second row twice as high as the first. Rows without a value have
    /// height 1. Default: all the same.
    #[must_use]
    pub fn row_heights(mut self, heights: impl Into<Vec<f64>>) -> Self {
        self.row_heights = heights.into();
        self.rebuild();
        self
    }

    /// Checks the composite and returns it.
    ///
    /// # Errors
    ///
    /// A parameter error if no plot was added, a grid has no cells or fewer
    /// cells than plots, or a row height is not a positive number.
    pub fn build(self) -> AudioSampleResult<Self> {
        if self.parts.is_empty() {
            return Err(ParameterError::invalid_value(
                "plots",
                "a composite plot needs at least one plot",
            )
            .into());
        }
        if let CompositeLayout::Grid { rows, cols } = self.layout {
            if rows * cols < self.parts.len() {
                return Err(ParameterError::invalid_value(
                    "layout",
                    format!(
                        "a {rows} by {cols} grid has {} cells for {} plots",
                        rows * cols,
                        self.parts.len()
                    ),
                )
                .into());
            }
        }
        if let Some(bad) = self.row_heights.iter().find(|h| !is_height(**h)) {
            return Err(ParameterError::invalid_value(
                "row_heights",
                format!("a row height must be a positive number, not {bad}"),
            )
            .into());
        }
        Ok(self)
    }

    /// The number of rows and columns of the grid.
    fn grid(&self) -> (usize, usize) {
        let n = self.parts.len().max(1);
        match self.layout {
            CompositeLayout::Vertical => (n, 1),
            CompositeLayout::Horizontal => (1, n),
            CompositeLayout::Grid { rows, cols } => (rows.max(1), cols.max(1)),
        }
    }

    fn rebuild(&mut self) {
        let (rows, cols) = self.grid();
        let mut figure = Figure::new();
        let mut next = Offsets::default();
        let mut time_axes: Vec<String> = Vec::new();
        // Every plot in a column keeps the same room on the right, so stacked
        // plot areas have the same width and linked time axes line up even
        // when only some plots have a colour bar or a second vertical axis.
        let mut column_room = vec![0.0_f64; cols];
        for (index, part) in self.parts.iter().enumerate().take(rows * cols) {
            let room = &mut column_room[index % cols];
            *room = room.max(right_room(part));
        }
        let compact = self.compact && self.link_time_axes;
        let row_gap = if compact { COMPACT_ROW_GAP } else { ROW_GAP };
        let heights: Vec<f64> = (0..rows)
            .map(|r| self.row_heights.get(r).copied().filter(|h| is_height(*h)))
            .map(|h| h.unwrap_or(1.0))
            .collect();
        for (index, part) in self.parts.iter().enumerate() {
            let (row, col) = (index / cols, index % cols);
            if row >= rows {
                break;
            }
            let cell = Cell {
                x: span(col, cols),
                y: row_span(row, &heights, row_gap),
            };
            let room = column_room[col];
            add_part(
                &mut figure,
                part,
                cell,
                room,
                index,
                &mut next,
                &mut time_axes,
            );
            // With another plot below, its time axis serves this one too.
            let below = index + cols < self.parts.len() && row + 1 < rows;
            if compact && below {
                let first = next.x - x_axes(part) + 1;
                for n in first..=next.x {
                    figure.set_axis(
                        &axis_id('x', n),
                        json!({"showticklabels": false, "title": {"text": ""}}),
                    );
                }
            }
        }
        if self.link_time_axes {
            if let Some((first, rest)) = time_axes.split_first() {
                for id in rest {
                    figure.set_axis(id, json!({"matches": first}));
                }
            }
        }
        if let Some(title) = &self.title {
            figure.set_layout(json!({"title": {"text": title}}));
        }
        // Each part's own title becomes a label over its cell, so the figure
        // has room for those at the top. The legend sits above the plots on
        // the right, clear of colour bars.
        figure.set_layout(json!({
            "margin": {"t": if self.title.is_some() { 100 } else { 70 }},
            "legend": {"orientation": "h", "x": 1, "xanchor": "right", "y": 0.99, "yanchor": "top", "yref": "container"},
        }));
        self.figure = figure;
    }
}

/// A cell of the grid in page fractions.
#[derive(Debug, Clone, Copy)]
struct Cell {
    x: [f64; 2],
    y: [f64; 2],
}

/// The next free axis and colour axis numbers.
#[derive(Debug, Default)]
struct Offsets {
    x: usize,
    y: usize,
    coloraxis: usize,
}

/// The span of column `index` of `count`, from the left.
fn span(index: usize, count: usize) -> [f64; 2] {
    let size = (1.0 - COLUMN_GAP * (count as f64 - 1.0)) / count as f64;
    let start = index as f64 * (size + COLUMN_GAP);
    [start, start + size]
}

/// The span of row `index`, from the top, of rows with the relative `heights`.
fn row_span(index: usize, heights: &[f64], gap: f64) -> [f64; 2] {
    let unit = (1.0 - gap * (heights.len() as f64 - 1.0)) / heights.iter().sum::<f64>();
    let start = heights[..index].iter().sum::<f64>() * unit + index as f64 * gap;
    [1.0 - start - heights[index] * unit, 1.0 - start]
}

fn is_height(height: f64) -> bool {
    height.is_finite() && height > 0.0
}

/// The number of horizontal axes `part` uses.
fn x_axes(part: &Value) -> usize {
    axis_count(part, 'x')
}

/// The highest axis number `part` uses for `letter`; at least 1.
fn axis_count(part: &Value, letter: char) -> usize {
    let layout = part["layout"].as_object();
    let from_layout = layout
        .into_iter()
        .flat_map(Map::keys)
        .filter_map(|k| axis_number_of_key(k, letter));
    let traces = part["data"].as_array().map_or(&[][..], Vec::as_slice);
    let from_traces = traces.iter().filter_map(|t| {
        t.get(format!("{letter}axis"))
            .and_then(Value::as_str)
            .and_then(|id| axis_number(id, letter))
    });
    from_layout.chain(from_traces).max().unwrap_or(1)
}

/// Maps `value` in `[0, 1]` into `range`.
fn into_range(value: f64, range: [f64; 2]) -> f64 {
    range[0] + value * (range[1] - range[0])
}

/// Maps an axis reference such as `"x2"` or `"y domain"` to the new numbering;
/// `"paper"` and other values are returned unchanged.
fn map_ref(reference: &str, offsets: (usize, usize)) -> String {
    let (base, suffix) = reference
        .split_once(' ')
        .map_or((reference, ""), |(b, s)| (b, s));
    let mapped = if let Some(n) = axis_number(base, 'x') {
        axis_id('x', n + offsets.0)
    } else if let Some(n) = axis_number(base, 'y') {
        axis_id('y', n + offsets.1)
    } else {
        return reference.to_owned();
    };
    if suffix.is_empty() {
        mapped
    } else {
        format!("{mapped} {suffix}")
    }
}

/// Maps the paper coordinates `keys` of an overlay object into `cell`.
fn map_paper(object: &mut Value, keys: &[&str], range: [f64; 2]) {
    for key in keys {
        if let Some(v) = object.get(*key).and_then(Value::as_f64) {
            object[*key] = json!(into_range(v, range));
        }
    }
}

/// Whether a plot has a colour bar, and whether it has a second vertical axis.
fn right_side(part: &Value) -> (bool, bool) {
    let layout = &part["layout"];
    let has_colorbar = layout.get("coloraxis").is_some()
        || part["data"].as_array().is_some_and(|traces| {
            traces
                .iter()
                .any(|t| t["type"] == "heatmap" && t.get("coloraxis").is_none())
        });
    let has_secondary = layout
        .get("meta")
        .and_then(|m| m.get("secondary_y"))
        .is_some();
    (has_colorbar, has_secondary)
}

/// The width a plot needs at the right of its cell for a colour bar and a
/// second vertical axis.
fn right_room(part: &Value) -> f64 {
    let (has_colorbar, has_secondary) = right_side(part);
    let mut room = 0.0;
    if has_secondary {
        room += SECONDARY_AXIS_ROOM;
    }
    if has_colorbar {
        room += COLORBAR_ROOM;
    }
    room
}

/// Copies one plot's figure into `figure`, inside `cell`, keeping `room` free
/// at the right of the cell.
fn add_part(
    figure: &mut Figure,
    part: &Value,
    cell: Cell,
    room: f64,
    index: usize,
    next: &mut Offsets,
    time_axes: &mut Vec<String>,
) {
    let layout = part["layout"].as_object().cloned().unwrap_or_default();
    let traces = part["data"].as_array().cloned().unwrap_or_default();

    // Room on the right for colour bars and a second vertical axis, the same
    // for every plot in the column.
    let plot_x = [cell.x[0], cell.x[1] - room];
    let colorbar = json!({
        "x": cell.x[1] - COLORBAR_ROOM + 0.01,
        "xanchor": "left",
        "y": (cell.y[0] + cell.y[1]) / 2.0,
        "yanchor": "middle",
        "len": cell.y[1] - cell.y[0],
        "thickness": 14,
    });

    // Axis numbers in this part, and their new numbers.
    let (x_count, y_count) = (x_axes(part), axis_count(part, 'y'));
    let offsets = (next.x, next.y);
    next.x += x_count;
    next.y += y_count;

    // Colour axes get names of their own.
    let mut coloraxis_names: Map<String, Value> = Map::new();
    for key in layout.keys().filter(|k| k.starts_with("coloraxis")) {
        next.coloraxis += 1;
        let name = if next.coloraxis == 1 {
            "coloraxis".to_owned()
        } else {
            format!("coloraxis{}", next.coloraxis)
        };
        coloraxis_names.insert(key.clone(), json!(name));
        let mut axis = layout[key].clone();
        merge(
            axis.as_object_mut().get_or_insert(&mut Map::new()),
            json!({"colorbar": colorbar}),
        );
        figure.set_layout(json!({ name: axis }));
    }

    for mut trace in traces {
        for letter in ['x', 'y'] {
            let key = format!("{letter}axis");
            let id = trace
                .get(&key)
                .and_then(Value::as_str)
                .unwrap_or(if letter == 'x' { "x" } else { "y" })
                .to_owned();
            trace[&key] = json!(map_ref(&id, offsets));
        }
        if let Some(name) = trace.get("coloraxis").and_then(Value::as_str) {
            if let Some(new) = coloraxis_names.get(name) {
                trace["coloraxis"] = new.clone();
            }
        } else if trace["type"] == "heatmap" {
            trace["colorbar"] = colorbar.clone();
        }
        // A plot's own data is named by the cell title; the legend lists overlays.
        if trace["meta"]["role"] == "plot" {
            trace["showlegend"] = json!(false);
        }
        figure.add_trace(trace);
    }

    // Axes, with their domains moved into the cell and references renumbered.
    for letter in ['x', 'y'] {
        let count = if letter == 'x' { x_count } else { y_count };
        let range = if letter == 'x' { plot_x } else { cell.y };
        for n in 1..=count {
            let old = axis_id(letter, n);
            let mut axis = layout
                .get(&axis_key(&old))
                .cloned()
                .unwrap_or_else(|| json!({}));
            let domain = axis["domain"]
                .as_array()
                .and_then(|d| Some([d.first()?.as_f64()?, d.get(1)?.as_f64()?]))
                .unwrap_or([0.0, 1.0]);
            axis["domain"] = json!([into_range(domain[0], range), into_range(domain[1], range)]);
            for key in ["anchor", "overlaying", "matches", "scaleanchor"] {
                if let Some(r) = axis.get(key).and_then(Value::as_str) {
                    axis[key] = json!(map_ref(r, offsets));
                }
            }
            if axis.get("anchor").is_none() {
                let other = if letter == 'x' { 'y' } else { 'x' };
                axis["anchor"] = json!(map_ref(&other.to_string(), offsets));
            }
            figure.set_axis(&map_ref(&old, offsets), axis);
        }
    }

    // Shapes and annotations follow their axes; paper positions move into the cell.
    for (key, x_keys, y_keys) in [
        ("shapes", &["x0", "x1"][..], &["y0", "y1"][..]),
        ("annotations", &["x"][..], &["y"][..]),
    ] {
        for mut item in layout
            .get(key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
        {
            for (ref_key, keys, range) in [("xref", x_keys, plot_x), ("yref", y_keys, cell.y)] {
                let reference = item
                    .get(ref_key)
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                if reference == "paper" {
                    map_paper(&mut item, keys, range);
                } else if !reference.is_empty() {
                    item[ref_key] = json!(map_ref(&reference, offsets));
                } else {
                    let letter = &ref_key[..1];
                    item[ref_key] = json!(map_ref(letter, offsets));
                }
            }
            if key == "shapes" {
                figure.add_shape(item);
            } else {
                figure.add_annotation(item);
            }
        }
    }

    if let Some(title) = layout
        .get("title")
        .and_then(|t| t.get("text"))
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
    {
        figure.add_annotation(json!({
            "xref": "paper",
            "yref": "paper",
            "x": (plot_x[0] + plot_x[1]) / 2.0,
            "y": cell.y[1],
            "yanchor": "bottom",
            "yshift": 8,
            "text": title,
            "showarrow": false,
            "font": {"size": 14},
            "name": format!("title {}", index + 1),
        }));
    }

    if let Some(axes) = layout
        .get("meta")
        .and_then(|m| m.get("time_axes"))
        .and_then(Value::as_array)
    {
        for id in axes.iter().filter_map(Value::as_str) {
            let mapped = map_ref(id, offsets);
            // An axis that already follows another part's axis stays as it is.
            let follows = figure.layout()[axis_key(&mapped)].get("matches").is_some();
            if !follows {
                time_axes.push(mapped.clone());
            }
            figure.mark_time_axis(&mapped);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AudioPlotting, PlotUtils, TimeOverlays, Track};
    use audio_samples::{nzu, sample_rate, sine_wave, stereo_sine_wave};
    use std::time::Duration;

    #[test]
    fn waveform_over_spectrogram_shares_time() {
        let audio =
            sine_wave::<f64>(440.0, Duration::from_millis(500), sample_rate!(16000), 0.5).unwrap();
        let waveform = audio
            .plot_waveform()
            .unwrap()
            .add_track(Track::zero_crossing_rate(&audio, nzu!(512), nzu!(128)));
        let page = CompositePlot::new()
            .add_plot(waveform)
            .add_plot(audio.plot_spectrogram().unwrap())
            .build()
            .unwrap();
        let fig = page.figure();
        let data = fig["data"].as_array().unwrap();
        assert_eq!(data.len(), 3);
        // The waveform's zero-crossing axis was y2; the spectrogram moves to x2/y3.
        assert_eq!(data[1]["yaxis"], "y2");
        assert_eq!(data[2]["xaxis"], "x2");
        assert_eq!(data[2]["yaxis"], "y3");
        assert_eq!(fig["layout"]["yaxis2"]["overlaying"], "y");
        assert_eq!(fig["layout"]["xaxis2"]["matches"], "x");
        assert_eq!(fig["layout"]["xaxis2"]["anchor"], "y3");
        // The waveform is above the spectrogram.
        let top = fig["layout"]["yaxis"]["domain"][0].as_f64().unwrap();
        let bottom = fig["layout"]["yaxis3"]["domain"][1].as_f64().unwrap();
        assert!(top > bottom);
    }

    #[test]
    fn compact_rows_share_the_lowest_time_axis() {
        let audio =
            sine_wave::<f64>(440.0, Duration::from_millis(500), sample_rate!(16000), 0.5).unwrap();
        let page = CompositePlot::new()
            .add_plot(audio.plot_waveform().unwrap())
            .add_plot(audio.plot_spectrogram().unwrap())
            .compact(true)
            .row_heights([1.0, 3.0])
            .build()
            .unwrap();
        let layout = &page.figure()["layout"];
        assert_eq!(layout["xaxis"]["showticklabels"], false);
        assert_eq!(layout["xaxis"]["title"]["text"], "");
        assert_eq!(layout["xaxis2"]["title"]["text"], "Time (s)");
        let height = |key: &str| {
            let d = &layout[key]["domain"];
            d[1].as_f64().unwrap() - d[0].as_f64().unwrap()
        };
        assert!((height("yaxis2") - 3.0 * height("yaxis")).abs() < 1e-9);
    }

    #[test]
    fn row_heights_must_be_positive() {
        let audio =
            sine_wave::<f64>(440.0, Duration::from_millis(50), sample_rate!(8000), 0.5).unwrap();
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            let page = CompositePlot::new().add_plot(audio.plot_waveform().unwrap());
            assert!(page.row_heights([bad]).build().is_err());
        }
    }

    #[test]
    fn panels_and_paper_shapes_move_into_their_cell() {
        let audio =
            stereo_sine_wave::<f64>(440.0, Duration::from_millis(200), sample_rate!(8000), 0.5)
                .unwrap();
        let waveform = audio.plot_waveform().unwrap().add_vline(0.1, Some("here"));
        let page = CompositePlot::new()
            .add_plot(audio.plot_waveform().unwrap())
            .add_plot(waveform)
            .build()
            .unwrap();
        let fig = page.figure();
        // Second part: two panels, renumbered to y3 and y4, inside the lower cell.
        let cell = row_span(1, &[1.0, 1.0], ROW_GAP);
        for key in ["yaxis3", "yaxis4"] {
            let d = &fig["layout"][key]["domain"];
            assert!(d[0].as_f64().unwrap() >= cell[0] - 1e-9);
            assert!(d[1].as_f64().unwrap() <= cell[1] + 1e-9);
        }
        let shape = &fig["layout"]["shapes"][0];
        assert_eq!(shape["xref"], "x2");
        assert!((shape["y0"].as_f64().unwrap() - cell[0]).abs() < 1e-9);
        assert!((shape["y1"].as_f64().unwrap() - cell[1]).abs() < 1e-9);
    }

    #[test]
    fn stacked_plots_have_the_same_width() {
        let audio =
            sine_wave::<f64>(440.0, Duration::from_millis(300), sample_rate!(16000), 0.5).unwrap();
        let page = CompositePlot::new()
            .add_plot(audio.plot_waveform().unwrap())
            .add_plot(audio.plot_spectrogram().unwrap())
            .build()
            .unwrap();
        let fig = page.figure();
        // The spectrogram has a colour bar and the waveform does not; both
        // plot areas still end at the same place, left of the colour bar.
        assert_eq!(
            fig["layout"]["xaxis"]["domain"],
            fig["layout"]["xaxis2"]["domain"]
        );
        let end = fig["layout"]["xaxis"]["domain"][1].as_f64().unwrap();
        let bar = fig["layout"]["coloraxis"]["colorbar"]["x"]
            .as_f64()
            .unwrap();
        assert!(end < bar);
    }

    #[test]
    fn grid_must_hold_every_plot() {
        let audio =
            sine_wave::<f64>(440.0, Duration::from_millis(100), sample_rate!(8000), 0.5).unwrap();
        let make = || audio.plot_magnitude_spectrum().unwrap();
        let too_small = CompositePlot::new()
            .layout(CompositeLayout::Grid { rows: 1, cols: 1 })
            .add_plot(make())
            .add_plot(make());
        assert!(too_small.build().is_err());
        let fits = CompositePlot::new()
            .layout(CompositeLayout::Grid { rows: 1, cols: 2 })
            .add_plot(make())
            .add_plot(make())
            .build()
            .unwrap();
        let fig = fits.figure();
        let left = fig["layout"]["xaxis"]["domain"][1].as_f64().unwrap();
        let right = fig["layout"]["xaxis2"]["domain"][0].as_f64().unwrap();
        assert!(left < right);
    }
}
