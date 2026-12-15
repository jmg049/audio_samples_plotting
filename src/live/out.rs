//! What the render thread writes to: arrays for the page and overlay shapes.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

use html_view::{Channel, ChannelError};
use serde_json::Value;

use crate::Theme;

#[derive(Debug, Default)]
pub struct Counters {
    pub ticks: AtomicU64,
    pub arrays: AtomicU64,
    pub bytes: AtomicU64,
    pub resyncs: AtomicU64,
    pub messages: AtomicU64,
    pub figures: AtomicU64,
}

/// What a view writes to: arrays for the page, and overlay shapes.
pub struct Outbox<'a> {
    pub channel: &'a Channel,
    pub counters: &'a Counters,
    pub overlays: &'a mut Overlays,
    /// Gives overlay shapes their colours.
    pub theme: Option<&'a Theme>,
    pub closed: bool,
}

impl Outbox<'_> {
    /// Sends `data` as array `name`, replacing an older frame of the same name that the
    /// page has not taken yet.
    pub fn array(&mut self, name: &str, data: &[f64]) {
        if self.closed {
            return;
        }
        match self.channel.send_latest(name, data) {
            Ok(()) => {
                self.counters.arrays.fetch_add(1, Ordering::Relaxed);
                self.counters
                    .bytes
                    .fetch_add(std::mem::size_of_val(data) as u64, Ordering::Relaxed);
            }
            Err(ChannelError::Closed(_)) => self.closed = true,
            // A frame too large or a full queue is skipped; the next frame follows.
            Err(_) => {}
        }
    }

    /// Replaces the overlay shapes of group `name`.
    pub fn shapes(&mut self, name: &str, mut shapes: Vec<Value>) {
        if let Some(theme) = self.theme {
            for shape in &mut shapes {
                theme.recolor(shape);
            }
        }
        self.overlays.set(name, shapes);
    }
}

/// Overlay shapes by group, drawn after the figure's own shapes.
#[derive(Debug, Default)]
pub struct Overlays {
    groups: BTreeMap<String, Vec<Value>>,
    pub dirty: bool,
}

impl Overlays {
    pub fn set(&mut self, name: &str, shapes: Vec<Value>) {
        if self.groups.get(name) != Some(&shapes) {
            self.groups.insert(name.to_owned(), shapes);
            self.dirty = true;
        }
    }

    pub fn remove(&mut self, name: &str) {
        if self.groups.remove(name).is_some() {
            self.dirty = true;
        }
    }

    /// The figure's own shapes followed by every group's.
    pub fn all(&self, figure: &Value) -> Vec<Value> {
        let mut shapes = figure["layout"]["shapes"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        for group in self.groups.values() {
            shapes.extend(group.iter().cloned());
        }
        shapes
    }
}
