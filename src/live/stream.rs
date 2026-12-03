//! How numbers reach a trace in the page.
//!
//! A stream is a named array that updates one trace. Two shapes exist:
//!
//! - Append streams keep a bounded ring of items in Rust. Each frame sends the items the
//!   page has not seen, numbered, so the page can append them with `Plotly.extendTraces`.
//!   When the page misses a frame (a newer one replaced it in the channel), it sees a gap in
//!   the numbers and asks for the whole ring again. A slow page therefore drops frames and
//!   catches up, and nothing queues.
//! - Replace streams hold only their newest data, such as a spectrum. Each frame replaces
//!   the trace's data.
//!
//! An append frame is `[first item number, 1 if it replaces everything else 0, items...]`,
//! each item `width` numbers long.

use std::collections::VecDeque;

use serde_json::{Value, json};

/// How the page turns a stream's frames into trace data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamKind {
    /// Items `(t, value)`: one point each.
    Track,
    /// Items `(t0, a, t1, b)`: two points each, the low and high of a waveform bin in time
    /// order.
    Wave,
    /// Items `(t, v0, v1, ...)`: one heatmap column each.
    Columns,
    /// The whole `y` of the trace; `x` stays as it is.
    ReplaceY,
    /// The whole `x` then the whole `y` of the trace, the same length each.
    ReplaceXy,
}

impl StreamKind {
    fn name(self) -> &'static str {
        match self {
            Self::Track => "track",
            Self::Wave => "wave",
            Self::Columns => "columns",
            Self::ReplaceY => "replace_y",
            Self::ReplaceXy => "replace_xy",
        }
    }

    /// Points one item adds to the trace.
    fn points_per_item(self) -> usize {
        match self {
            Self::Wave => 2,
            _ => 1,
        }
    }
}

/// Which trace a stream updates.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// The trace whose `meta.live` is this tag. Tags survive composition into a composite.
    Tag(String),
    /// The trace at this index in the figure.
    Index(usize),
}

/// What the page needs to know about a stream before its first frame.
#[derive(Debug, Clone, PartialEq)]
pub struct StreamSpec {
    pub name: String,
    pub target: Target,
    pub kind: StreamKind,
    /// Numbers per item (append streams).
    pub width: usize,
    /// Items the page keeps (append streams).
    pub capacity: usize,
    /// Seconds of time axis to show, ending at the newest point, or none to leave the axis.
    pub follow: Option<f64>,
}

impl StreamSpec {
    /// The message that tells the page about the stream.
    pub fn message(&self) -> Value {
        let target = match &self.target {
            Target::Tag(tag) => json!({ "tag": tag }),
            Target::Index(index) => json!({ "index": index }),
        };
        json!({
            "op": "stream",
            "name": self.name,
            "target": target,
            "kind": self.kind.name(),
            "width": self.width,
            "max_points": self.capacity * self.kind.points_per_item(),
            "follow": self.follow,
        })
    }
}

/// A bounded ring of numbered items, and how many of them the page has been sent.
#[derive(Debug, Clone)]
pub struct AppendRing {
    width: usize,
    capacity: usize,
    data: VecDeque<f64>,
    /// Number of the oldest item held.
    first: u64,
    /// Number of the first item not yet sent.
    sent: u64,
    /// The next frame must replace everything the page has.
    full: bool,
}

impl AppendRing {
    /// A ring of at most `capacity` items of `width` numbers each.
    pub fn new(width: usize, capacity: usize) -> Self {
        let width = width.max(1);
        let capacity = capacity.max(1);
        Self {
            width,
            capacity,
            data: VecDeque::with_capacity(width * capacity),
            first: 0,
            sent: 0,
            full: true,
        }
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Items held.
    pub fn len(&self) -> usize {
        self.data.len() / self.width
    }

    /// Number of the next item to be pushed.
    pub fn end(&self) -> u64 {
        self.first + self.len() as u64
    }

    /// Adds an item, dropping the oldest when full. `item` must be `width` numbers; extra
    /// numbers are ignored and missing ones are NaN.
    pub fn push(&mut self, item: &[f64]) {
        if self.len() == self.capacity {
            self.data.drain(..self.width);
            self.first += 1;
        }
        for i in 0..self.width {
            self.data
                .push_back(item.get(i).copied().unwrap_or(f64::NAN));
        }
    }

    /// Makes the next frame send every item held, replacing the page's copy.
    pub fn request_full(&mut self) {
        self.full = true;
    }

    /// Writes the next frame into `frame` and returns `true`, or returns `false` when the
    /// page already has every item.
    pub fn frame(&mut self, frame: &mut Vec<f64>) -> bool {
        frame.clear();
        let end = self.end();
        // Items the page has not seen were dropped from the ring: send it all again.
        let full = self.full || self.sent < self.first;
        if full {
            frame.push(self.first as f64);
            frame.push(1.0);
            frame.extend(self.data.iter());
        } else if end > self.sent {
            let skip = ((self.sent - self.first) as usize) * self.width;
            frame.push(self.sent as f64);
            frame.push(0.0);
            frame.extend(self.data.iter().skip(skip));
        } else {
            return false;
        }
        self.sent = end;
        self.full = false;
        true
    }
}

/// The newest data of a replace stream, and whether the page has it.
#[derive(Debug, Clone, Default)]
pub struct Latest {
    data: Vec<f64>,
    dirty: bool,
}

impl Latest {
    /// Replaces the data. Reuses the buffer, so steady use does not allocate.
    pub fn set(&mut self, data: impl IntoIterator<Item = f64>) {
        self.data.clear();
        self.data.extend(data);
        self.dirty = true;
    }

    /// Makes the next frame send the data again.
    pub fn request_full(&mut self) {
        self.dirty = !self.data.is_empty() || self.dirty;
    }

    /// The data to send, once per change.
    pub fn frame(&mut self) -> Option<&[f64]> {
        if self.dirty {
            self.dirty = false;
            Some(&self.data)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(frame: &[f64]) -> (u64, bool, &[f64]) {
        (frame[0] as u64, frame[1] == 1.0, &frame[2..])
    }

    #[test]
    fn first_frame_replaces_then_frames_append() {
        let mut ring = AppendRing::new(2, 4);
        let mut frame = Vec::new();
        ring.push(&[0.0, 1.0]);
        ring.push(&[0.1, 2.0]);
        assert!(ring.frame(&mut frame));
        assert_eq!(items(&frame), (0, true, &[0.0, 1.0, 0.1, 2.0][..]));
        assert!(!ring.frame(&mut frame), "nothing new");
        ring.push(&[0.2, 3.0]);
        assert!(ring.frame(&mut frame));
        assert_eq!(items(&frame), (2, false, &[0.2, 3.0][..]));
    }

    #[test]
    fn ring_keeps_only_its_capacity() {
        let mut ring = AppendRing::new(1, 3);
        for i in 0..10 {
            ring.push(&[f64::from(i)]);
        }
        assert_eq!(ring.len(), 3);
        assert_eq!(ring.end(), 10);
        let mut frame = Vec::new();
        assert!(ring.frame(&mut frame));
        assert_eq!(items(&frame), (7, true, &[7.0, 8.0, 9.0][..]));
    }

    #[test]
    fn items_dropped_before_sending_force_a_full_frame() {
        let mut ring = AppendRing::new(1, 2);
        let mut frame = Vec::new();
        ring.push(&[0.0]);
        assert!(ring.frame(&mut frame));
        // Three more items overflow the ring before the next frame: item 1 is gone.
        for i in 1..4 {
            ring.push(&[f64::from(i)]);
        }
        assert!(ring.frame(&mut frame));
        assert_eq!(items(&frame), (2, true, &[2.0, 3.0][..]));
    }

    #[test]
    fn a_page_request_resends_everything() {
        let mut ring = AppendRing::new(1, 8);
        let mut frame = Vec::new();
        ring.push(&[1.0]);
        ring.frame(&mut frame);
        ring.push(&[2.0]);
        ring.request_full();
        assert!(ring.frame(&mut frame));
        assert_eq!(items(&frame), (0, true, &[1.0, 2.0][..]));
    }

    #[test]
    fn short_items_are_padded_with_nan() {
        let mut ring = AppendRing::new(3, 2);
        ring.push(&[1.0]);
        let mut frame = Vec::new();
        ring.frame(&mut frame);
        assert_eq!(frame[2], 1.0);
        assert!(frame[3].is_nan() && frame[4].is_nan());
    }

    #[test]
    fn latest_sends_once_per_change() {
        let mut latest = Latest::default();
        assert!(latest.frame().is_none());
        latest.set([1.0, 2.0]);
        assert_eq!(latest.frame(), Some(&[1.0, 2.0][..]));
        assert!(latest.frame().is_none());
        latest.request_full();
        assert_eq!(latest.frame(), Some(&[1.0, 2.0][..]));
    }

    #[test]
    fn spec_message_names_the_target() {
        let spec = StreamSpec {
            name: "v1.wave".into(),
            target: Target::Tag("v1.wave".into()),
            kind: StreamKind::Wave,
            width: 4,
            capacity: 100,
            follow: Some(5.0),
        };
        let m = spec.message();
        assert_eq!(m["target"]["tag"], "v1.wave");
        assert_eq!(m["max_points"], 200);
        assert_eq!(m["kind"], "wave");
    }
}
