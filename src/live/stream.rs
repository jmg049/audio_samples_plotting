//! How numbers reach a trace in the page.
//!
//! A stream is a named array that updates one trace. Two shapes exist:
//!
//! - Append streams keep a bounded ring of numbered items in Rust. The page tells Rust,
//!   a few times a second, how far it has got (an ack). Each frame carries every item
//!   since the last ack, so the page can append the ones it lacks with
//!   `Plotly.extendTraces` and skip the ones it has. A frame that a newer one replaced in
//!   the channel therefore loses nothing, and a slow page catches up from the newest
//!   frame instead of queueing old ones. If the page's copy is too old to patch, Rust
//!   sends the whole ring.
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

/// Frames without new items after which unacked items are sent again, in case the
/// frame that carried them was replaced.
const RESEND_AFTER: u32 = 10;

/// A bounded ring of numbered items, and what the page has of them.
#[derive(Debug, Clone)]
pub struct AppendRing {
    width: usize,
    capacity: usize,
    data: VecDeque<f64>,
    /// Number of the oldest item held.
    first: u64,
    /// Number of the first item not yet sent.
    sent: u64,
    /// Number of the first item the page has not confirmed.
    acked: u64,
    /// End of the last full frame: the page is taken to have everything before it.
    full_end: u64,
    /// Frames since the last one sent.
    idle: u32,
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
            acked: 0,
            full_end: 0,
            idle: 0,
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

    /// The page has every item before number `seq`. Numbers outside what was sent are
    /// clamped: the page is not trusted.
    pub fn ack(&mut self, seq: u64) {
        self.acked = self.acked.max(seq.min(self.sent));
    }

    /// Writes the next frame into `frame` and returns `true`, or returns `false` when
    /// there is nothing to send.
    pub fn frame(&mut self, frame: &mut Vec<f64>) -> bool {
        frame.clear();
        let end = self.end();
        let from = self.acked.max(self.full_end);
        // The page lacks items that were dropped from the ring: send it all again.
        if self.full || from < self.first {
            frame.push(self.first as f64);
            frame.push(1.0);
            frame.extend(self.data.iter());
            self.full_end = end;
            self.full = false;
        } else if end > self.sent || (from < end && self.idle >= RESEND_AFTER) {
            let skip = ((from - self.first) as usize) * self.width;
            frame.push(from as f64);
            frame.push(0.0);
            frame.extend(self.data.iter().skip(skip));
        } else {
            self.idle += 1;
            return false;
        }
        self.sent = end;
        self.idle = 0;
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

    /// The newest data.
    pub fn data(&self) -> &[f64] {
        &self.data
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
    fn frames_carry_everything_since_the_last_ack() {
        let mut ring = AppendRing::new(1, 16);
        let mut frame = Vec::new();
        ring.push(&[0.0]);
        ring.frame(&mut frame); // full: item 0
        ring.push(&[1.0]);
        ring.frame(&mut frame); // items 1..
        ring.push(&[2.0]);
        // The frame with item 1 was replaced in the channel; the next one still has it.
        assert!(ring.frame(&mut frame));
        assert_eq!(items(&frame), (1, false, &[1.0, 2.0][..]));
        ring.ack(3);
        ring.push(&[3.0]);
        assert!(ring.frame(&mut frame));
        assert_eq!(items(&frame), (3, false, &[3.0][..]));
    }

    #[test]
    fn acks_past_what_was_sent_are_clamped() {
        let mut ring = AppendRing::new(1, 16);
        let mut frame = Vec::new();
        ring.push(&[0.0]);
        ring.frame(&mut frame);
        ring.ack(1_000);
        ring.push(&[1.0]);
        ring.push(&[2.0]);
        assert!(ring.frame(&mut frame));
        assert_eq!(items(&frame), (1, false, &[1.0, 2.0][..]));
    }

    #[test]
    fn unacked_items_are_sent_again_when_idle() {
        let mut ring = AppendRing::new(1, 16);
        let mut frame = Vec::new();
        ring.push(&[0.0]);
        ring.frame(&mut frame);
        ring.push(&[1.0]);
        ring.frame(&mut frame);
        for _ in 0..RESEND_AFTER {
            assert!(!ring.frame(&mut frame));
        }
        assert!(ring.frame(&mut frame));
        assert_eq!(items(&frame), (1, false, &[1.0][..]));
        ring.ack(2);
        for _ in 0..=RESEND_AFTER {
            assert!(
                !ring.frame(&mut frame),
                "everything acked: nothing to resend"
            );
        }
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
        // Three more items overflow the ring before the page acks item 1: it is gone.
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
