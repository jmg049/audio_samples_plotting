//! Live plots: a plot in a window that changes while your program runs.
//!
//! Needs the `live` feature.
//!
//! A [`LivePlot`] opens any plot from this crate, or several in one page, in a native
//! window. Your program can then change it without reloading the page: replace or extend
//! trace data, move markers and regions, scroll the time axis, or swap in a new figure.
//! Live views ([`ScrollingWaveform`], [`ScrollingSpectrogram`], [`LiveSpectrum`],
//! [`FeatureTracks`], [`LevelMeter`], and the [`Dashboard`] that combines them) take
//! audio as it arrives and draw it.
//! [`Controls`] put sliders, toggles, menus and buttons beside the plot, and your program
//! reads their values while it runs.
//!
//! ```no_run
//! use audio_samples::{sample_rate, sine_wave};
//! use audio_samples_plotting::live::{Controls, LivePlot, ScrollingWaveform, Slider};
//! use std::time::Duration;
//!
//! let rate = sample_rate!(16000);
//! let waveform = ScrollingWaveform::new(rate, Duration::from_secs(3));
//! let controls = Controls::new().slider("gain", Slider::new(0.0, 1.0).value(0.5));
//! let live = LivePlot::builder()
//!     .title("Live")
//!     .add_view(&waveform)
//!     .controls(controls.clone())
//!     .open()?;
//!
//! while live.is_open() {
//!     let gain = controls.get::<f64>("gain").unwrap_or(0.5);
//!     let chunk = sine_wave::<f32>(220.0, Duration::from_millis(20), rate, gain)?;
//!     waveform.push(&chunk)?;
//!     std::thread::sleep(Duration::from_millis(20));
//! }
//! # Ok::<(), audio_samples::AudioSampleError>(())
//! ```
//!
//! # Lifecycle
//!
//! 1. Build: [`LivePlot::builder`] collects plots, views, controls and options.
//! 2. Open: [`LivePlotBuilder::open`] starts the viewer window and a render thread, and
//!    returns at once. The page loads; the render thread sends it the figure, the
//!    controls and the streams.
//! 3. Run: your program feeds views ([`ScrollingWaveform::push`] and the like), calls the
//!    update methods of [`LivePlot`], and reads [`Controls`]. All of these return at once.
//! 4. End: the user closes the window, or you call [`LivePlot::close`] or drop the
//!    [`LivePlot`]. [`LivePlot::is_open`] turns `false`, the render thread stops, and
//!    later updates are ignored. [`LivePlot::wait`] blocks until the user closes the
//!    window.
//!
//! # Threads and timing
//!
//! Three parties take part:
//!
//! - Your threads, often an audio thread. Feeding a view copies the samples into a
//!   bounded buffer under a short lock and returns. Reading a control is a single atomic
//!   load. Neither waits for the page, and neither allocates once the buffers are full
//!   size, except reading a menu choice as a `String`.
//! - The render thread, one per [`LivePlot`]. At a fixed rate (30 frames a second by
//!   default, [`LivePlotBuilder::fps`]) it takes the new samples from each view, does the
//!   analysis (min and max per pixel column, FFT frames, levels, pitch), and sends what
//!   changed. It also reads messages from the page: control changes and requests to
//!   resend.
//! - The page. It queues what arrives and draws once per screen refresh, with
//!   `Plotly.extendTraces` for new points, `Plotly.restyle` for replaced data and
//!   `Plotly.react` for a new figure.
//!
//! Numbers travel as binary arrays, never as JSON text. A view keeps only what its time
//! window shows, so memory is bounded however long it runs. If the page falls behind, a
//! newer frame replaces one it has not taken yet; the page notices the gap and asks for a
//! full copy. A slow page therefore skips frames instead of building a backlog.
//!
//! # Without a window of its own
//!
//! [`LivePlotBuilder::attach`] runs the same live plot over a [`html_view::Channel`] that
//! you opened, with the page from [`LivePlot::page`]. Tests use this to drive the window
//! with a harness.

mod controls;
mod dashboard;
mod out;
mod page;
mod stream;
#[cfg(feature = "live-streaming")]
mod tap;
mod views;

pub use controls::{ControlEvent, ControlValue, Controls, FromControl, Slider};
pub use dashboard::Dashboard;
#[cfg(feature = "live-streaming")]
pub use tap::{Tap, TapExt, TapTarget};
pub use views::{FeatureTracks, LevelMeter, LiveSpectrum, ScrollingSpectrogram, ScrollingWaveform};

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use audio_samples::{AudioSampleError, AudioSampleResult, ParameterError, ProcessingError};
use html_view::{Channel, ChannelError, ChannelOptions, ViewerHandle, ViewerOptions};
use serde_json::{Map, Value, json};

use crate::PlotUtils;
use crate::Theme;
use crate::composite::{CompositeLayout, CompositePlot};
use crate::figure::{Figure, axis_key, impl_plot_utils, merge};
use crate::overlays::{Markers, Regions, marker_shapes, region_shapes};
use crate::theme::LINE_COLOR;
use controls::lock;
use out::{Counters, Outbox, Overlays};
use stream::{AppendRing, Latest, StreamKind, StreamSpec, Target};

/// Frames per second when none is set.
const DEFAULT_FPS: f64 = 30.0;

/// A figure held as JSON, so views and plots can go into a composite.
#[derive(Debug, Clone)]
pub(crate) struct RawPlot {
    figure: Figure,
}

impl_plot_utils!(RawPlot);

impl RawPlot {
    pub(crate) fn new(figure: Value) -> Self {
        Self {
            figure: Figure(figure),
        }
    }
}

mod sealed {
    use super::out::Outbox;
    use super::stream::StreamSpec;
    use serde_json::Value;

    /// What a live view gives the render thread.
    pub trait Feed: Send + Sync {
        /// The view's figure, with its traces tagged in `meta.live`.
        fn part(&self) -> Value;
        /// The streams that update its traces.
        fn streams(&self) -> Vec<StreamSpec>;
        /// Takes new input, analyses it, and sends what changed.
        fn update(&self, out: &mut Outbox<'_>);
        /// The page asked for stream `name` in full. Returns whether it was this view's.
        fn resync(&self, name: &str) -> bool;
        /// The page has the items of stream `name` before number `seq`. Returns whether
        /// it was this view's.
        fn ack(&self, name: &str, seq: u64) -> bool;
        /// The page has a new figure: the next frames must send everything.
        fn reset(&self);
    }
}

/// A view that a [`LivePlot`] can show: [`ScrollingWaveform`], [`ScrollingSpectrogram`],
/// [`LiveSpectrum`], [`FeatureTracks`] and [`LevelMeter`].
///
/// Views are cheap to clone, and clones share their data: keep one to feed and give
/// another to [`LivePlotBuilder::add_view`].
pub trait LiveView: sealed::Feed + Clone + 'static {}

/// Counters of a running [`LivePlot`], from [`LivePlot::stats`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct LiveStats {
    /// Frames the render thread has drawn up.
    pub ticks: u64,
    /// Arrays sent to the page.
    pub arrays_sent: u64,
    /// Bytes of array data sent to the page.
    pub bytes_sent: u64,
    /// Times the page asked for a full copy of a stream because it missed frames.
    pub resyncs: u64,
    /// Messages received from the page.
    pub messages: u64,
    /// Figures sent to the page.
    pub figures: u64,
}

/// Updates waiting for the render thread.
#[derive(Debug)]
struct Pending {
    figure: Value,
    figure_changed: bool,
    relayout: Map<String, Value>,
    sets: BTreeMap<usize, Latest>,
    ys: BTreeMap<usize, Latest>,
    extends: BTreeMap<usize, AppendRing>,
    /// Streams of the update methods, to announce to the page.
    new_specs: Vec<StreamSpec>,
    specs: Vec<StreamSpec>,
    overlays: Overlays,
    /// When overlay shapes were last sent; they go at most five times a second.
    overlays_sent: Option<Instant>,
    /// Restyle messages waiting to be sent, oldest first.
    restyles: std::collections::VecDeque<Value>,
}

/// Page errors kept for [`LivePlot::page_errors`].
const ERROR_LIMIT: usize = 16;

struct Shared {
    channel: Channel,
    errors: Mutex<std::collections::VecDeque<String>>,
    page_stats: Mutex<Value>,
    controls: Controls,
    views: Vec<Arc<dyn sealed::Feed>>,
    pending: Mutex<Pending>,
    counters: Counters,
    stop: AtomicBool,
    frame_time: Duration,
    theme: Option<Theme>,
}

/// One part of the page: a finished plot or a live view.
#[derive(Clone)]
enum Part {
    Plot(Value),
    View(Arc<dyn sealed::Feed>),
}

/// Builds a [`LivePlot`]. Made by [`LivePlot::builder`].
#[derive(Clone)]
pub struct LivePlotBuilder {
    parts: Vec<Part>,
    controls: Controls,
    title: Option<String>,
    fps: f64,
    size: (u32, u32),
    layout: CompositeLayout,
    theme: Option<Theme>,
}

impl std::fmt::Debug for LivePlotBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LivePlotBuilder")
            .field("parts", &self.parts.len())
            .field("controls", &self.controls)
            .field("title", &self.title)
            .field("fps", &self.fps)
            .field("size", &self.size)
            .field("layout", &self.layout)
            .field("theme", &self.theme)
            .finish()
    }
}

impl LivePlotBuilder {
    /// Adds a finished plot, such as a waveform or a composite. Its traces keep their
    /// order, so the update methods of [`LivePlot`] can name them by index.
    #[must_use]
    pub fn add_plot(mut self, plot: &impl PlotUtils) -> Self {
        self.parts.push(Part::Plot(plot.figure().clone()));
        self
    }

    /// Adds a live view. Keep a clone of the view to feed it.
    #[must_use]
    pub fn add_view<V: LiveView>(mut self, view: &V) -> Self {
        self.parts.push(Part::View(Arc::new(view.clone())));
        self
    }

    /// Sets the controls shown beside the plot. Keep a clone to read them.
    #[must_use]
    pub fn controls(mut self, controls: Controls) -> Self {
        self.controls = controls;
        self
    }

    /// Sets the window and page title.
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Sets how often the render thread sends updates, from 1 to 120 a second. Default
    /// 30. Values outside the range are clamped.
    #[must_use]
    pub fn fps(mut self, fps: f64) -> Self {
        self.fps = if fps.is_finite() {
            fps.clamp(1.0, 120.0)
        } else {
            DEFAULT_FPS
        };
        self
    }

    /// Sets the window size in pixels. Default 1280 by 800.
    #[must_use]
    pub fn size(mut self, width: u32, height: u32) -> Self {
        self.size = (width.max(200), height.max(150));
        self
    }

    /// Sets how several parts are arranged. Default: one column.
    #[must_use]
    pub fn layout(mut self, layout: CompositeLayout) -> Self {
        self.layout = layout;
        self
    }

    /// Sets the colours and fonts of the plots and the controls, also for a figure set
    /// later with [`LivePlot::set_figure`].
    #[must_use]
    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = Some(theme);
        self
    }

    /// The figure the page starts with.
    ///
    /// # Errors
    ///
    /// A parameter error if nothing was added, or the layout cannot hold every part.
    pub fn figure(&self) -> AudioSampleResult<Value> {
        let figures: Vec<Value> = self
            .parts
            .iter()
            .map(|p| match p {
                Part::Plot(f) => f.clone(),
                Part::View(v) => v.part(),
            })
            .collect();
        let mut figure = match figures.len() {
            0 => {
                return Err(ParameterError::invalid_value(
                    "parts",
                    "a live plot needs at least one plot or view",
                )
                .into());
            }
            1 => figures.into_iter().next().unwrap_or(Value::Null),
            _ => {
                let mut composite = CompositePlot::new().layout(self.layout);
                for f in figures {
                    composite = composite.add_plot(RawPlot::new(f));
                }
                composite.build()?.figure().clone()
            }
        };
        if let Some(title) = &self.title {
            if let Some(layout) = figure.get_mut("layout").and_then(Value::as_object_mut) {
                merge(layout, json!({"title": {"text": title}}));
            }
        }
        if let Some(theme) = &self.theme {
            theme.apply(&mut figure);
        }
        Ok(figure)
    }

    /// Opens the window and starts the render thread. Returns once the window has been
    /// started; the page draws a moment later.
    ///
    /// # Errors
    ///
    /// - A parameter error as for [`figure`](Self::figure).
    /// - A processing error if the viewer cannot be started (`html_view_app` missing or
    ///   of another version).
    pub fn open(self) -> AudioSampleResult<LivePlot> {
        let figure = self.figure()?;
        let title = self.title.clone().unwrap_or_else(|| "Live plot".to_owned());
        let mut options = ViewerOptions::inline_html(page::page(&title));
        options.window.title = Some(title);
        options.window.width = Some(self.size.0);
        options.window.height = Some(self.size.1);
        let (handle, channel) = html_view::open_with_channel(options, ChannelOptions::new())
            .map_err(|e| viewer_error("open", e))?;
        Ok(self.start(figure, channel, Some(handle)))
    }

    /// Runs the live plot over `channel`, whose page you show yourself with
    /// [`LivePlot::page`]. The returned plot does not own a window: closing it closes the
    /// channel.
    ///
    /// # Errors
    ///
    /// A parameter error as for [`figure`](Self::figure).
    pub fn attach(self, channel: Channel) -> AudioSampleResult<LivePlot> {
        let figure = self.figure()?;
        Ok(self.start(figure, channel, None))
    }

    fn start(self, figure: Value, channel: Channel, handle: Option<ViewerHandle>) -> LivePlot {
        let views: Vec<Arc<dyn sealed::Feed>> = self
            .parts
            .iter()
            .filter_map(|p| match p {
                Part::View(v) => Some(v.clone()),
                Part::Plot(_) => None,
            })
            .collect();
        let shared = Arc::new(Shared {
            channel,
            errors: Mutex::new(std::collections::VecDeque::new()),
            page_stats: Mutex::new(Value::Null),
            controls: self.controls.clone(),
            views,
            pending: Mutex::new(Pending {
                figure,
                figure_changed: false,
                relayout: Map::new(),
                sets: BTreeMap::new(),
                ys: BTreeMap::new(),
                extends: BTreeMap::new(),
                new_specs: Vec::new(),
                specs: Vec::new(),
                overlays: Overlays::default(),
                overlays_sent: None,
                restyles: std::collections::VecDeque::new(),
            }),
            counters: Counters::default(),
            stop: AtomicBool::new(false),
            frame_time: Duration::from_secs_f64(1.0 / self.fps),
            theme: self.theme,
        });
        let thread_shared = shared.clone();
        let thread = std::thread::Builder::new()
            .name("live-plot".into())
            .spawn(move || render(&thread_shared))
            .ok();
        LivePlot {
            shared,
            handle: Mutex::new(handle),
            thread,
            controls: self.controls,
        }
    }
}

/// A plot in a window that changes while the program runs. See the
/// [module docs](self) for the lifecycle and threading model.
///
/// Every method returns at once: updates are kept and sent by the render thread on its
/// next frame, where newer updates replace older ones that were not sent yet. Updates
/// after the window closed are ignored.
///
/// Dropping a `LivePlot` closes its window.
pub struct LivePlot {
    shared: Arc<Shared>,
    handle: Mutex<Option<ViewerHandle>>,
    thread: Option<JoinHandle<()>>,
    controls: Controls,
}

impl std::fmt::Debug for LivePlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LivePlot")
            .field("open", &self.is_open())
            .field("stats", &self.stats())
            .finish_non_exhaustive()
    }
}

impl LivePlot {
    /// A builder with nothing added, a 1280 by 800 window and 30 frames a second.
    #[must_use]
    pub fn builder() -> LivePlotBuilder {
        LivePlotBuilder {
            parts: Vec::new(),
            controls: Controls::new(),
            title: None,
            fps: DEFAULT_FPS,
            size: (1280, 800),
            layout: CompositeLayout::Vertical,
            theme: None,
        }
    }

    /// Opens `plot` in a window to update it in place.
    ///
    /// # Errors
    ///
    /// As for [`LivePlotBuilder::open`].
    pub fn open(plot: &impl PlotUtils) -> AudioSampleResult<Self> {
        Self::builder().add_plot(plot).open()
    }

    /// The page a live plot runs in, for [`LivePlotBuilder::attach`]. The plot is drawn
    /// in the element with id `plot` and the controls in the element with id `controls`.
    #[must_use]
    pub fn page(title: &str) -> String {
        page::page(title)
    }

    /// The controls, to read their values.
    #[must_use]
    pub fn controls(&self) -> &Controls {
        &self.controls
    }

    /// Whether the window is still open.
    #[must_use]
    pub fn is_open(&self) -> bool {
        !self.shared.channel.is_closed() && !self.shared.stop.load(Ordering::Relaxed)
    }

    /// Counters for monitoring and tests.
    #[must_use]
    pub fn stats(&self) -> LiveStats {
        let c = &self.shared.counters;
        LiveStats {
            ticks: c.ticks.load(Ordering::Relaxed),
            arrays_sent: c.arrays.load(Ordering::Relaxed),
            bytes_sent: c.bytes.load(Ordering::Relaxed),
            resyncs: c.resyncs.load(Ordering::Relaxed),
            messages: c.messages.load(Ordering::Relaxed),
            figures: c.figures.load(Ordering::Relaxed),
        }
    }

    /// The last errors the page reported while drawing, oldest first, at most 16. An
    /// error stops only the update that caused it; the page carries on.
    #[must_use]
    pub fn page_errors(&self) -> Vec<String> {
        lock(&self.shared.errors).iter().cloned().collect()
    }

    /// What the page last reported about itself, once a second: counters of frames
    /// received and applied, resync requests, the slowest draw of the last second in
    /// milliseconds (`maxDrawMs`), and the newest time each stream has drawn (`newest`).
    /// `null` until the first report. For monitoring and tests; the fields may change.
    #[must_use]
    pub fn page_stats(&self) -> Value {
        lock(&self.shared.page_stats).clone()
    }

    fn pending(&self) -> std::sync::MutexGuard<'_, Pending> {
        lock(&self.shared.pending)
    }

    /// Replaces the `x` and `y` data of trace `trace`.
    ///
    /// # Errors
    ///
    /// A parameter error if `x` and `y` differ in length.
    pub fn set_trace(&self, trace: usize, x: &[f64], y: &[f64]) -> AudioSampleResult<()> {
        same_length(x, y)?;
        let mut p = self.pending();
        // A trace that is being extended keeps all its data in its ring.
        if let Some(ring) = p.extends.get_mut(&trace) {
            let mut fresh = AppendRing::new(2, ring.capacity());
            for (&xi, &yi) in x.iter().zip(y) {
                fresh.push(&[xi, yi]);
            }
            *ring = fresh;
            return Ok(());
        }
        if !p.sets.contains_key(&trace) {
            p.new_specs.push(replace_spec(trace, StreamKind::ReplaceXy));
        }
        p.sets
            .entry(trace)
            .or_default()
            .set(x.iter().chain(y.iter()).copied());
        Ok(())
    }

    /// Replaces the `y` data of trace `trace`, keeping its `x`. Suits a spectrum whose
    /// frequencies stay the same.
    pub fn set_y(&self, trace: usize, y: &[f64]) {
        let mut p = self.pending();
        if !p.ys.contains_key(&trace) {
            p.new_specs.push(replace_spec(trace, StreamKind::ReplaceY));
        }
        p.ys.entry(trace).or_default().set(y.iter().copied());
    }

    /// Appends points to trace `trace`, keeping at most its last `max_points` points,
    /// counting the points it had before.
    ///
    /// # Errors
    ///
    /// A parameter error if `x` and `y` differ in length or `max_points` is 0.
    pub fn extend_trace(
        &self,
        trace: usize,
        x: &[f64],
        y: &[f64],
        max_points: usize,
    ) -> AudioSampleResult<()> {
        same_length(x, y)?;
        if max_points == 0 {
            return Err(ParameterError::invalid_value("max_points", "must be at least 1").into());
        }
        let mut p = self.pending();
        let fresh = p
            .extends
            .get(&trace)
            .is_none_or(|ring| ring.capacity() != max_points);
        if fresh {
            // Start from the data the trace has, so appending keeps it.
            let mut ring = AppendRing::new(2, max_points);
            let (old_x, old_y) = trace_data(&p, trace);
            for (xi, yi) in old_x.into_iter().zip(old_y) {
                ring.push(&[xi, yi]);
            }
            p.extends.insert(trace, ring);
            p.new_specs.push(extend_spec(trace, max_points));
        }
        if let Some(ring) = p.extends.get_mut(&trace) {
            for (&xi, &yi) in x.iter().zip(y) {
                ring.push(&[xi, yi]);
            }
        }
        Ok(())
    }

    /// Shows the time span from `end - window` to `end` seconds on the time axes.
    pub fn scroll(&self, end: f64, window: f64) {
        if !(end.is_finite() && window.is_finite() && window > 0.0) {
            return;
        }
        let mut p = self.pending();
        let axes = time_axes(&p.figure);
        for id in axes {
            p.relayout.insert(
                format!("{}.range", axis_key(&id)),
                json!([end - window, end]),
            );
        }
    }

    /// Merges `update` into the layout, as `Plotly.relayout` does: keys like
    /// `"yaxis.range"` or `"title.text"`.
    pub fn relayout(&self, update: Value) {
        if let Value::Object(update) = update {
            let mut p = self.pending();
            for (k, v) in update {
                p.relayout.insert(k, v);
            }
        }
    }

    /// Changes trace properties, as `Plotly.restyle` does: `update` maps a property to
    /// a value for every trace in `traces`, or to an array with one value per trace.
    ///
    /// ```no_run
    /// # fn f(live: &audio_samples_plotting::live::LivePlot) {
    /// // Show trace 0 and hide trace 1.
    /// live.restyle(serde_json::json!({"visible": [true, false]}), &[0, 1]);
    /// # }
    /// ```
    ///
    /// At most 64 restyles wait for the render thread; past that the oldest is dropped.
    pub fn restyle(&self, update: Value, traces: &[usize]) {
        let mut p = self.pending();
        if p.restyles.len() == 64 {
            p.restyles.pop_front();
        }
        p.restyles
            .push_back(json!({"op": "restyle", "update": update, "traces": traces}));
    }

    /// Shows or hides trace `trace`.
    pub fn set_visible(&self, trace: usize, visible: bool) {
        self.restyle(json!({ "visible": visible }), &[trace]);
    }

    /// Shows `markers` in place of earlier markers with the same legend name.
    pub fn set_markers(&self, markers: &Markers) {
        let (mut shapes, _) = marker_shapes(markers, LINE_COLOR, 10);
        self.recolor(&mut shapes);
        self.pending()
            .overlays
            .set(&format!("markers:{}", markers.legend_name()), shapes);
    }

    /// Shows `regions` in place of earlier regions with the same legend name.
    pub fn set_regions(&self, regions: &Regions) {
        let mut shapes = region_shapes(regions);
        self.recolor(&mut shapes);
        self.pending()
            .overlays
            .set(&format!("regions:{}", regions.legend_name()), shapes);
    }

    /// Gives overlay shapes the colours of the theme.
    fn recolor(&self, shapes: &mut [Value]) {
        if let Some(theme) = &self.shared.theme {
            for shape in shapes {
                theme.recolor(shape);
            }
        }
    }

    /// Removes the markers or regions with legend name `name`.
    pub fn clear_overlay(&self, name: &str) {
        let mut p = self.pending();
        p.overlays.remove(&format!("markers:{name}"));
        p.overlays.remove(&format!("regions:{name}"));
    }

    /// Replaces the whole figure, for a change of structure such as a new trace or panel.
    /// Live views keep feeding traces whose tags they find in the new figure, and the
    /// update methods keep naming traces by index. The controls stay as they are, so a
    /// slider can be dragged while each value draws a new figure.
    pub fn set_figure(&self, plot: &impl PlotUtils) {
        let mut figure = plot.figure().clone();
        if let Some(theme) = &self.shared.theme {
            theme.apply(&mut figure);
        }
        let mut p = self.pending();
        p.figure = figure;
        p.figure_changed = true;
    }

    /// Closes the window, or the channel for an attached plot, and stops the render
    /// thread.
    pub fn close(mut self) {
        self.shutdown();
    }

    /// Blocks until the user closes the window, then stops the render thread.
    pub fn wait(mut self) {
        while !self.shared.channel.is_closed() {
            std::thread::sleep(Duration::from_millis(50));
        }
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        self.shared.channel.close();
        if let Some(mut handle) = lock(&self.handle).take() {
            if handle.try_wait().ok().flatten().is_none() {
                let _ = handle.terminate();
            }
        }
    }
}

impl Drop for LivePlot {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn viewer_error(operation: &str, e: impl std::fmt::Display) -> AudioSampleError {
    AudioSampleError::Processing(ProcessingError::external_dependency(
        "html_view",
        operation,
        e.to_string(),
    ))
}

fn same_length(x: &[f64], y: &[f64]) -> AudioSampleResult<()> {
    if x.len() == y.len() {
        Ok(())
    } else {
        Err(ParameterError::invalid_value(
            "y",
            format!("x has {} values and y has {}", x.len(), y.len()),
        )
        .into())
    }
}

/// The `x` and `y` data trace `trace` has now: from `set_trace` if it was called, otherwise
/// from the figure. Values that are not numbers read as NaN.
fn trace_data(p: &Pending, trace: usize) -> (Vec<f64>, Vec<f64>) {
    if let Some(latest) = p.sets.get(&trace) {
        let data = latest.data();
        let (x, y) = data.split_at(data.len() / 2);
        return (x.to_vec(), y.to_vec());
    }
    let numbers = |key: &str| -> Vec<f64> {
        p.figure["data"][trace][key]
            .as_array()
            .map(|a| a.iter().map(|v| v.as_f64().unwrap_or(f64::NAN)).collect())
            .unwrap_or_default()
    };
    (numbers("x"), numbers("y"))
}

fn replace_spec(trace: usize, kind: StreamKind) -> StreamSpec {
    let suffix = if kind == StreamKind::ReplaceY {
        "y"
    } else {
        "xy"
    };
    StreamSpec {
        name: format!("trace{trace}.{suffix}"),
        target: Target::Index(trace),
        kind,
        width: 1,
        capacity: 1,
        follow: None,
    }
}

fn extend_spec(trace: usize, max_points: usize) -> StreamSpec {
    StreamSpec {
        name: format!("trace{trace}.extend"),
        target: Target::Index(trace),
        kind: StreamKind::Track,
        width: 2,
        capacity: max_points,
        follow: None,
    }
}

/// The time axes of `figure` that do not follow another axis.
fn time_axes(figure: &Value) -> Vec<String> {
    let layout = &figure["layout"];
    let mut axes: Vec<String> = layout["meta"]["time_axes"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    axes.retain(|id| layout[axis_key(id)].get("matches").is_none());
    axes.dedup();
    if axes.is_empty() {
        axes.push("x".to_owned());
    }
    axes
}

/// Sends everything a newly loaded page needs: the controls, the figure and the streams.
fn send_all(shared: &Shared, p: &mut Pending) -> Result<(), ChannelError> {
    if !shared.controls.is_empty() {
        shared.channel.send(&shared.controls.message())?;
    }
    send_figure(shared, p)
}

/// Sends the figure and every stream. The page rebuilds its controls when they are sent,
/// which would end a drag, so a new figure goes without them.
fn send_figure(shared: &Shared, p: &mut Pending) -> Result<(), ChannelError> {
    shared
        .channel
        .send(&json!({"op": "figure", "figure": p.figure}))?;
    shared.counters.figures.fetch_add(1, Ordering::Relaxed);
    for view in &shared.views {
        for spec in view.streams() {
            shared.channel.send(&spec.message())?;
        }
        view.reset();
    }
    p.specs.append(&mut p.new_specs);
    for spec in &p.specs {
        shared.channel.send(&spec.message())?;
    }
    for ring in p.extends.values_mut() {
        ring.request_full();
    }
    for latest in p.sets.values_mut().chain(p.ys.values_mut()) {
        latest.request_full();
    }
    p.overlays.dirty = true;
    p.figure_changed = false;
    Ok(())
}

/// The render thread: sends what changed once per frame until the window closes or the
/// plot is closed.
fn render(shared: &Shared) {
    let mut hellos = 0_u32;
    let mut frame = Vec::new();
    if send_all(shared, &mut lock(&shared.pending)).is_err() {
        return;
    }
    let mut next = Instant::now();
    loop {
        if shared.stop.load(Ordering::Relaxed) || shared.channel.is_closed() {
            break;
        }
        if tick(shared, &mut hellos, &mut frame).is_err() {
            break;
        }
        shared.counters.ticks.fetch_add(1, Ordering::Relaxed);
        next += shared.frame_time;
        let now = Instant::now();
        if next > now {
            std::thread::sleep(next - now);
        } else {
            // Behind by more than a frame: start again from now rather than catch up.
            next = now;
        }
    }
}

fn tick(shared: &Shared, hellos: &mut u32, frame: &mut Vec<f64>) -> Result<(), ChannelError> {
    // Messages from the page.
    let mut resend = false;
    while let Some(message) = shared.channel.try_recv()? {
        shared.counters.messages.fetch_add(1, Ordering::Relaxed);
        match message["op"].as_str() {
            Some("control") => {
                shared.controls.apply_message(&message);
            }
            Some("resync") => {
                shared.counters.resyncs.fetch_add(1, Ordering::Relaxed);
                let name = message["name"].as_str().unwrap_or("");
                if !shared.views.iter().any(|v| v.resync(name)) {
                    let mut p = lock(&shared.pending);
                    for (trace, ring) in &mut p.extends {
                        if name == format!("trace{trace}.extend") {
                            ring.request_full();
                        }
                    }
                }
            }
            Some("page_stats") => {
                *lock(&shared.page_stats) = message["stats"].clone();
            }
            Some("error") => {
                let text = message["message"].as_str().unwrap_or("unknown error");
                let mut errors = lock(&shared.errors);
                if errors.len() == ERROR_LIMIT {
                    errors.pop_front();
                }
                // The page's text is kept short: it is not trusted.
                errors.push_back(text.chars().take(500).collect());
            }
            Some("ack") => {
                let name = message["name"].as_str().unwrap_or("");
                // Item numbers from the page are clamped by the ring; junk reads as 0.
                let seq = message["seq"]
                    .as_f64()
                    .filter(|v| v.is_finite() && *v >= 0.0);
                if let Some(seq) = seq.map(|v| v as u64) {
                    if !shared.views.iter().any(|v| v.ack(name, seq)) {
                        let mut p = lock(&shared.pending);
                        for (trace, ring) in &mut p.extends {
                            if name == format!("trace{trace}.extend") {
                                ring.ack(seq);
                            }
                        }
                    }
                }
            }
            // A page that loads again (a reload) needs everything again.
            Some("hello") => {
                *hellos += 1;
                resend |= *hellos > 1;
            }
            _ => {}
        }
    }
    for message in shared.controls.take_outgoing() {
        shared.channel.send(&message)?;
    }

    let mut p = lock(&shared.pending);
    if resend {
        send_all(shared, &mut p)?;
    } else if p.figure_changed {
        send_figure(shared, &mut p)?;
    }
    for spec in std::mem::take(&mut p.new_specs) {
        shared.channel.send(&spec.message())?;
        p.specs.push(spec);
    }
    while let Some(message) = p.restyles.pop_front() {
        shared.channel.send(&message)?;
    }

    let mut out = Outbox {
        channel: &shared.channel,
        counters: &shared.counters,
        theme: shared.theme.as_ref(),
        overlays: &mut p.overlays,
        closed: false,
    };
    for view in &shared.views {
        view.update(&mut out);
    }
    let mut closed = out.closed;

    let Pending {
        sets, ys, extends, ..
    } = &mut *p;
    let mut out = Outbox {
        channel: &shared.channel,
        counters: &shared.counters,
        theme: shared.theme.as_ref(),
        overlays: &mut Overlays::default(),
        closed,
    };
    for (trace, latest) in sets.iter_mut() {
        if let Some(data) = latest.frame() {
            out.array(&format!("trace{trace}.xy"), data);
        }
    }
    for (trace, latest) in ys.iter_mut() {
        if let Some(data) = latest.frame() {
            out.array(&format!("trace{trace}.y"), data);
        }
    }
    for (trace, ring) in extends.iter_mut() {
        if ring.frame(frame) {
            out.array(&format!("trace{trace}.extend"), frame);
        }
    }
    closed |= out.closed;

    let overlays_due = p
        .overlays_sent
        .is_none_or(|at| at.elapsed() >= Duration::from_millis(200));
    if p.overlays.dirty && overlays_due {
        p.overlays.dirty = false;
        p.overlays_sent = Some(Instant::now());
        let shapes = p.overlays.all(&p.figure);
        shared
            .channel
            .send(&json!({"op": "relayout", "update": {"shapes": shapes}}))?;
    }
    if !p.relayout.is_empty() {
        let update = std::mem::take(&mut p.relayout);
        shared
            .channel
            .send(&json!({"op": "relayout", "update": update}))?;
    }
    drop(p);
    if closed {
        return Err(ChannelError::Closed("the page went away".into()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AudioPlotting;
    use audio_samples::{sample_rate, sine_wave};

    #[test]
    fn one_plot_keeps_its_figure_and_title() {
        let audio =
            sine_wave::<f64>(440.0, Duration::from_millis(50), sample_rate!(8000), 0.5).unwrap();
        let plot = audio.plot_waveform().unwrap();
        let figure = LivePlot::builder()
            .title("Now")
            .add_plot(&plot)
            .figure()
            .unwrap();
        assert_eq!(figure["data"], plot.figure()["data"]);
        assert_eq!(figure["layout"]["title"]["text"], "Now");
    }

    #[test]
    fn views_and_plots_share_one_composite() {
        let rate = sample_rate!(16000);
        let wave = ScrollingWaveform::new(rate, Duration::from_secs(2));
        let spec = ScrollingSpectrogram::new(rate, Duration::from_secs(2));
        let figure = LivePlot::builder()
            .add_view(&wave)
            .add_view(&spec)
            .figure()
            .unwrap();
        let data = figure["data"].as_array().unwrap();
        assert_eq!(data.len(), 2);
        assert!(data[0]["meta"]["live"].as_str().unwrap().ends_with("wave"));
        assert_eq!(data[1]["type"], "heatmap");
        // Linked time axes, so the pair scrolls together.
        assert_eq!(figure["layout"]["xaxis2"]["matches"], "x");
        assert_eq!(time_axes(&figure), vec!["x".to_owned()]);
    }

    #[test]
    fn an_empty_builder_is_an_error() {
        assert!(LivePlot::builder().figure().is_err());
    }

    #[test]
    fn overlays_follow_the_figure_shapes() {
        let mut overlays = Overlays::default();
        let figure = json!({"layout": {"shapes": [{"type": "line"}]}});
        overlays.set("a", vec![json!({"type": "rect"})]);
        assert!(overlays.dirty);
        assert_eq!(overlays.all(&figure).len(), 2);
        overlays.dirty = false;
        overlays.set("a", vec![json!({"type": "rect"})]);
        assert!(!overlays.dirty, "the same shapes again change nothing");
        overlays.remove("a");
        assert_eq!(overlays.all(&figure).len(), 1);
    }
}
