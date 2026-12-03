//! Controls beside a live plot: sliders, toggles, menus and buttons that are declared in
//! Rust, drawn in the page, and read from Rust while the plot runs.
//!
//! ```rust
//! use audio_samples_plotting::live::{Controls, Slider};
//!
//! let controls = Controls::new()
//!     .slider("cutoff", Slider::new(20.0, 20_000.0).value(1_000.0).unit("Hz").log())
//!     .toggle("bypass", "Bypass", false)
//!     .select("order", "Order", &["2", "4", "8"], 1)
//!     .button("reset", "Reset");
//!
//! // Values can be read from any thread without waiting.
//! assert_eq!(controls.get::<f64>("cutoff"), Some(1_000.0));
//! assert_eq!(controls.get::<bool>("bypass"), Some(false));
//! assert_eq!(controls.get::<String>("order").as_deref(), Some("4"));
//!
//! // Values set from Rust are checked too: this one is clamped to the slider's range.
//! controls.set("cutoff", 50_000.0)?;
//! assert_eq!(controls.get::<f64>("cutoff"), Some(20_000.0));
//! # Ok::<(), audio_samples::AudioSampleError>(())
//! ```
//!
//! The page sends a message when a control changes. Rust checks it against the
//! declaration before it takes effect: an unknown control or a value of the wrong kind is
//! ignored, and a slider value outside its range or between steps is clamped and rounded
//! to a step. Never trust the page.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use audio_samples::{AudioSampleResult, ParameterError};
use serde_json::{Value, json};

/// Change events kept until read; older ones are dropped first.
const EVENT_LIMIT: usize = 256;

/// A slider: a number in a range.
///
/// ```rust
/// use audio_samples_plotting::live::Slider;
///
/// let gain = Slider::new(-24.0, 24.0).step(0.5).unit("dB").label("Gain");
/// assert_eq!(gain.initial(), 0.0); // the middle of the range, rounded to a step
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Slider {
    min: f64,
    max: f64,
    step: Option<f64>,
    value: Option<f64>,
    unit: String,
    label: Option<String>,
    log: bool,
}

impl Slider {
    /// A slider from `min` to `max`. The ends are swapped if given the wrong way round.
    /// The start value is the middle of the range unless [`value`](Self::value) sets one.
    #[must_use]
    pub fn new(min: f64, max: f64) -> Self {
        let (min, max) = if min <= max { (min, max) } else { (max, min) };
        Self {
            min,
            max,
            step: None,
            value: None,
            unit: String::new(),
            label: None,
            log: false,
        }
    }

    /// Rounds values to multiples of `step` from `min`. A step that is not above 0 means
    /// no rounding.
    #[must_use]
    pub fn step(mut self, step: f64) -> Self {
        self.step = (step.is_finite() && step > 0.0).then_some(step);
        self
    }

    /// Sets the start value.
    #[must_use]
    pub fn value(mut self, value: f64) -> Self {
        self.value = Some(value);
        self
    }

    /// Sets the unit shown after the value, such as `"Hz"`.
    #[must_use]
    pub fn unit(mut self, unit: impl Into<String>) -> Self {
        self.unit = unit.into();
        self
    }

    /// Sets the label. Default: the control's id.
    #[must_use]
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Moves on a logarithmic scale, which suits frequencies. Used only when both ends
    /// are above 0.
    #[must_use]
    pub fn log(mut self) -> Self {
        self.log = true;
        self
    }

    /// The start value after checking: in range and on a step.
    #[must_use]
    pub fn initial(&self) -> f64 {
        let middle = if self.is_log() {
            (self.min * self.max).sqrt()
        } else {
            (self.min + self.max) / 2.0
        };
        self.check(self.value.unwrap_or(middle)).unwrap_or(self.min)
    }

    fn is_log(&self) -> bool {
        self.log && self.min > 0.0
    }

    /// Clamps `value` into the range and rounds it to a step; `None` if not finite.
    fn check(&self, value: f64) -> Option<f64> {
        if !value.is_finite() || !self.min.is_finite() || !self.max.is_finite() {
            return None;
        }
        let mut v = value.clamp(self.min, self.max);
        if let Some(step) = self.step {
            v = self.min + ((v - self.min) / step).round() * step;
            v = v.clamp(self.min, self.max);
        }
        Some(v)
    }
}

/// The kinds of control.
#[derive(Debug, Clone, PartialEq)]
enum Kind {
    Slider(Slider),
    Toggle,
    Select(Vec<String>),
    Button,
}

#[derive(Debug)]
struct Entry {
    id: String,
    label: String,
    kind: Kind,
    /// Slider value, toggle as 0 or 1, menu index, or button press count, as `f64` bits.
    value: AtomicU64,
}

impl Entry {
    fn load(&self) -> f64 {
        f64::from_bits(self.value.load(Ordering::Relaxed))
    }

    fn store(&self, v: f64) {
        self.value.store(v.to_bits(), Ordering::Relaxed);
    }

    fn state(&self) -> ControlValue {
        let v = self.load();
        match &self.kind {
            Kind::Slider(_) => ControlValue::Number(v),
            Kind::Toggle => ControlValue::Bool(v != 0.0),
            Kind::Select(options) => {
                let index = v as usize;
                ControlValue::Choice {
                    index,
                    text: options.get(index).cloned().unwrap_or_default(),
                }
            }
            Kind::Button => ControlValue::Pressed(v as u64),
        }
    }

    /// The value `input` asks for, after checking, as stored; `None` if not valid.
    fn check(&self, input: &Value) -> Option<f64> {
        match &self.kind {
            Kind::Slider(slider) => slider.check(input.as_f64()?),
            Kind::Toggle => input.as_bool().map(f64::from),
            Kind::Select(options) => {
                let index = match input {
                    Value::String(text) => options.iter().position(|o| o == text)?,
                    other => {
                        let n = other.as_u64()?;
                        usize::try_from(n).ok().filter(|i| *i < options.len())?
                    }
                };
                Some(index as f64)
            }
            Kind::Button => Some(self.load() + 1.0),
        }
    }

    fn describe(&self) -> Value {
        let mut out = json!({ "id": self.id, "label": self.label });
        match &self.kind {
            Kind::Slider(s) => {
                out["kind"] = json!("slider");
                out["min"] = json!(s.min);
                out["max"] = json!(s.max);
                out["step"] = json!(s.step);
                out["unit"] = json!(s.unit);
                out["log"] = json!(s.is_log());
                out["value"] = json!(self.load());
            }
            Kind::Toggle => {
                out["kind"] = json!("toggle");
                out["value"] = json!(self.load() != 0.0);
            }
            Kind::Select(options) => {
                out["kind"] = json!("select");
                out["options"] = json!(options);
                out["value"] = json!(self.load() as usize);
            }
            Kind::Button => out["kind"] = json!("button"),
        }
        out
    }
}

/// The value of a control.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum ControlValue {
    /// A slider's value.
    Number(f64),
    /// A toggle's state.
    Bool(bool),
    /// A menu's choice.
    Choice {
        /// Position in the options, from 0.
        index: usize,
        /// The option's text.
        text: String,
    },
    /// A button: how many times it has been pressed.
    Pressed(u64),
}

/// A control changed, from the page or from [`Controls::set`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ControlEvent {
    /// The control's id.
    pub id: String,
    /// Its value after checking.
    pub value: ControlValue,
}

/// Types [`Controls::get`] can return.
///
/// - `f64`, `f32`: a slider's value.
/// - `bool`: a toggle's state.
/// - `usize`: a menu's index, or how many times a button was pressed.
/// - `String`: a menu's option text.
pub trait FromControl: Sized {
    /// The value of a control in this type, or `None` for a control of another kind.
    fn from_control(value: &ControlValue) -> Option<Self>;
}

impl FromControl for f64 {
    fn from_control(value: &ControlValue) -> Option<Self> {
        match value {
            ControlValue::Number(v) => Some(*v),
            _ => None,
        }
    }
}

impl FromControl for f32 {
    fn from_control(value: &ControlValue) -> Option<Self> {
        f64::from_control(value).map(|v| v as f32)
    }
}

impl FromControl for bool {
    fn from_control(value: &ControlValue) -> Option<Self> {
        match value {
            ControlValue::Bool(b) => Some(*b),
            _ => None,
        }
    }
}

impl FromControl for usize {
    fn from_control(value: &ControlValue) -> Option<Self> {
        match value {
            ControlValue::Choice { index, .. } => Some(*index),
            ControlValue::Pressed(n) => usize::try_from(*n).ok(),
            _ => None,
        }
    }
}

impl FromControl for String {
    fn from_control(value: &ControlValue) -> Option<Self> {
        match value {
            ControlValue::Choice { text, .. } => Some(text.clone()),
            _ => None,
        }
    }
}

impl FromControl for ControlValue {
    fn from_control(value: &ControlValue) -> Option<Self> {
        Some(value.clone())
    }
}

#[derive(Debug, Default)]
struct Inner {
    entries: Vec<Entry>,
    index: HashMap<String, usize>,
    events: Mutex<VecDeque<ControlEvent>>,
    /// Values set from Rust that the page has not been told about.
    outgoing: Mutex<Vec<Value>>,
    rejected: AtomicU64,
}

/// A set of controls. Build it, give it to
/// [`LivePlotBuilder::controls`](super::LivePlotBuilder::controls), and keep a clone to
/// read the values.
///
/// Clones share the same values, so one can live on the audio thread. Reading a value
/// ([`get`](Self::get)) takes no lock and does not allocate for numbers and booleans.
/// Controls cannot be added once the set is shared.
#[derive(Debug, Clone, Default)]
pub struct Controls {
    inner: Arc<Inner>,
}

impl Controls {
    /// An empty set.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn add(mut self, id: &str, label: Option<String>, kind: Kind, value: f64) -> Self {
        let inner = Arc::make_mut(&mut self.inner);
        let entry = Entry {
            id: id.to_owned(),
            label: label.unwrap_or_else(|| id.to_owned()),
            kind,
            value: AtomicU64::new(value.to_bits()),
        };
        if let Some(&i) = inner.index.get(id) {
            inner.entries[i] = entry;
        } else {
            inner.index.insert(id.to_owned(), inner.entries.len());
            inner.entries.push(entry);
        }
        self
    }

    /// Adds a slider. An id used before replaces that control.
    #[must_use]
    pub fn slider(self, id: &str, slider: Slider) -> Self {
        let value = slider.initial();
        let label = slider.label.clone();
        self.add(id, label, Kind::Slider(slider), value)
    }

    /// Adds an on/off toggle.
    #[must_use]
    pub fn toggle(self, id: &str, label: &str, on: bool) -> Self {
        self.add(id, Some(label.to_owned()), Kind::Toggle, f64::from(on))
    }

    /// Adds a menu of `options`, starting at `selected` (the first option if out of range).
    #[must_use]
    pub fn select(self, id: &str, label: &str, options: &[&str], selected: usize) -> Self {
        let options: Vec<String> = options.iter().map(|o| (*o).to_owned()).collect();
        let selected = if selected < options.len() {
            selected
        } else {
            0
        };
        self.add(
            id,
            Some(label.to_owned()),
            Kind::Select(options),
            selected as f64,
        )
    }

    /// Adds a button. Its value is how many times it has been pressed.
    #[must_use]
    pub fn button(self, id: &str, label: &str) -> Self {
        self.add(id, Some(label.to_owned()), Kind::Button, 0.0)
    }

    /// Whether the set has no controls.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.inner.entries.is_empty()
    }

    /// The ids of the controls, in the order they were added.
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.inner.entries.iter().map(|e| e.id.as_str())
    }

    fn entry(&self, id: &str) -> Option<&Entry> {
        self.inner.index.get(id).map(|&i| &self.inner.entries[i])
    }

    /// The current value of control `id` as `T`, or `None` if there is no such control or
    /// it is of another kind (see [`FromControl`]). Never waits.
    #[must_use]
    pub fn get<T: FromControl>(&self, id: &str) -> Option<T> {
        T::from_control(&self.entry(id)?.state())
    }

    /// Sets control `id` from Rust, checked as a value from the page would be, and shows
    /// the new value in the page. Setting a button counts as a press.
    ///
    /// # Errors
    ///
    /// A parameter error if there is no such control or the value is of the wrong kind or
    /// not finite.
    pub fn set(&self, id: &str, value: impl Into<Value>) -> AudioSampleResult<()> {
        let value = value.into();
        let Some(entry) = self.entry(id) else {
            return Err(
                ParameterError::invalid_value("id", format!("no control named {id:?}")).into(),
            );
        };
        let Some(v) = entry.check(&value) else {
            return Err(ParameterError::invalid_value(
                id,
                format!("{value} is not a valid value for this control"),
            )
            .into());
        };
        entry.store(v);
        lock(&self.inner.outgoing)
            .push(json!({ "op": "control_value", "id": id, "value": entry.describe()["value"] }));
        self.push_event(entry);
        Ok(())
    }

    /// Takes the change events that arrived since the last call, oldest first. Never
    /// waits. At most the newest 256 are kept.
    pub fn events(&self) -> impl Iterator<Item = ControlEvent> + use<> {
        std::mem::take(&mut *lock(&self.inner.events)).into_iter()
    }

    /// Messages from the page that were ignored: unknown controls or invalid values.
    #[must_use]
    pub fn rejected(&self) -> u64 {
        self.inner.rejected.load(Ordering::Relaxed)
    }

    fn push_event(&self, entry: &Entry) {
        let mut events = lock(&self.inner.events);
        if events.len() == EVENT_LIMIT {
            events.pop_front();
        }
        events.push_back(ControlEvent {
            id: entry.id.clone(),
            value: entry.state(),
        });
    }

    /// Applies a `{"op": "control", "id": ..., "value": ...}` message from the page.
    /// Returns whether it was accepted.
    pub(crate) fn apply_message(&self, message: &Value) -> bool {
        let accepted = message["id"]
            .as_str()
            .and_then(|id| self.entry(id))
            .and_then(|entry| Some((entry, entry.check(&message["value"])?)));
        match accepted {
            Some((entry, v)) => {
                entry.store(v);
                self.push_event(entry);
                true
            }
            None => {
                self.inner.rejected.fetch_add(1, Ordering::Relaxed);
                false
            }
        }
    }

    /// The message that draws the controls in the page.
    pub(crate) fn message(&self) -> Value {
        let list: Vec<Value> = self.inner.entries.iter().map(Entry::describe).collect();
        json!({ "op": "controls", "controls": list })
    }

    /// Values set from Rust since the last call, as page messages.
    pub(crate) fn take_outgoing(&self) -> Vec<Value> {
        std::mem::take(&mut *lock(&self.inner.outgoing))
    }
}

/// A copy for the builder methods, made when the set is already shared, so existing
/// clones keep their controls. Change events and pending messages are not copied.
impl Clone for Inner {
    fn clone(&self) -> Self {
        Self {
            entries: self
                .entries
                .iter()
                .map(|e| Entry {
                    id: e.id.clone(),
                    label: e.label.clone(),
                    kind: e.kind.clone(),
                    value: AtomicU64::new(e.value.load(Ordering::Relaxed)),
                })
                .collect(),
            index: self.index.clone(),
            ..Self::default()
        }
    }
}

/// Locks `mutex`, carrying on if another thread panicked while holding it.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn controls() -> Controls {
        Controls::new()
            .slider(
                "cutoff",
                Slider::new(100.0, 10_000.0).step(10.0).value(1_000.0),
            )
            .toggle("bypass", "Bypass", false)
            .select("order", "Order", &["2", "4", "8"], 1)
            .button("reset", "Reset")
    }

    fn message(id: &str, value: Value) -> Value {
        json!({ "op": "control", "id": id, "value": value })
    }

    #[test]
    fn slider_values_are_clamped_and_stepped() {
        let c = controls();
        assert!(c.apply_message(&message("cutoff", json!(123_456.0))));
        assert_eq!(c.get::<f64>("cutoff"), Some(10_000.0));
        assert!(c.apply_message(&message("cutoff", json!(-5.0))));
        assert_eq!(c.get::<f64>("cutoff"), Some(100.0));
        assert!(c.apply_message(&message("cutoff", json!(1_234.0))));
        assert_eq!(c.get::<f64>("cutoff"), Some(1_230.0));
    }

    #[test]
    fn invalid_messages_are_ignored() {
        let c = controls();
        assert!(!c.apply_message(&message("cutoff", json!("loud"))));
        assert!(!c.apply_message(&message("cutoff", Value::Null)));
        assert!(!c.apply_message(&message("nothing", json!(1.0))));
        assert!(!c.apply_message(&message("bypass", json!(1))));
        assert!(!c.apply_message(&message("order", json!(3))));
        assert!(!c.apply_message(&message("order", json!("16"))));
        assert!(!c.apply_message(&json!({ "op": "control" })));
        assert_eq!(c.rejected(), 7);
        assert_eq!(c.get::<f64>("cutoff"), Some(1_000.0));
        assert_eq!(c.get::<usize>("order"), Some(1));
        assert_eq!(c.events().count(), 0);
    }

    #[test]
    fn json_cannot_carry_nan_but_rust_side_rejects_it() {
        let c = controls();
        assert!(c.set("cutoff", f64::NAN).is_err());
        assert!(c.set("cutoff", f64::INFINITY).is_err());
        assert_eq!(c.get::<f64>("cutoff"), Some(1_000.0));
    }

    #[test]
    fn each_kind_reads_as_its_types() {
        let c = controls();
        assert!(c.apply_message(&message("bypass", json!(true))));
        assert!(c.apply_message(&message("order", json!("8"))));
        assert!(c.apply_message(&message("reset", Value::Null)));
        assert!(c.apply_message(&message("reset", Value::Null)));
        assert_eq!(c.get::<bool>("bypass"), Some(true));
        assert_eq!(c.get::<usize>("order"), Some(2));
        assert_eq!(c.get::<String>("order").as_deref(), Some("8"));
        assert_eq!(c.get::<usize>("reset"), Some(2));
        assert_eq!(c.get::<f32>("cutoff"), Some(1_000.0));
        // The wrong type for a kind is None, not a guess.
        assert_eq!(c.get::<bool>("cutoff"), None);
        assert_eq!(c.get::<f64>("bypass"), None);
    }

    #[test]
    fn events_arrive_in_order_and_are_bounded() {
        let c = controls();
        for i in 0..300 {
            c.apply_message(&message("cutoff", json!(100.0 + f64::from(i) * 10.0)));
        }
        let events: Vec<_> = c.events().collect();
        assert_eq!(events.len(), EVENT_LIMIT);
        assert_eq!(events.last().unwrap().value, ControlValue::Number(3_090.0));
        assert_eq!(events[0].value, ControlValue::Number(100.0 + 44.0 * 10.0));
        assert_eq!(c.events().count(), 0);
    }

    #[test]
    fn clones_share_values() {
        let c = controls();
        let reader = c.clone();
        c.set("cutoff", 2_000.0).unwrap();
        assert_eq!(reader.get::<f64>("cutoff"), Some(2_000.0));
        assert_eq!(c.take_outgoing().len(), 1);
    }

    #[test]
    fn adding_to_a_shared_set_leaves_the_clone_alone() {
        let c = controls();
        let before = c.clone();
        let more = c.toggle("extra", "Extra", true);
        assert_eq!(more.get::<bool>("extra"), Some(true));
        assert_eq!(before.get::<bool>("extra"), None);
    }

    #[test]
    fn slider_start_values() {
        assert_eq!(Slider::new(10.0, 0.0).initial(), 5.0);
        assert_eq!(Slider::new(10.0, 1000.0).log().initial(), 100.0);
        assert_eq!(Slider::new(0.0, 1.0).value(7.0).initial(), 1.0);
        assert_eq!(Slider::new(0.0, 1.0).step(0.3).value(0.5).initial(), 0.6);
    }

    #[test]
    fn the_page_message_describes_every_control() {
        let m = controls().message();
        let list = m["controls"].as_array().unwrap();
        assert_eq!(list.len(), 4);
        assert_eq!(list[0]["kind"], "slider");
        assert_eq!(list[0]["value"], 1_000.0);
        assert_eq!(list[2]["options"][2], "8");
        assert_eq!(list[3]["kind"], "button");
    }
}
