//! The input waiting for one document's display link. A packet retains the
//! native phase and its derived events. Numeric summation here would lose
//! intermediate clamps, scroll direction reversals or a change in zoom anchor.
use std::time::{Duration, Instant};

use crate::event::{MacScrollSample, WindowEvent};

#[derive(Debug, Default)]
pub struct ScrollQueue {
    deadline: Option<Instant>,
    samples: Vec<MacScrollSample>,
}

impl ScrollQueue {
    pub fn arm(&mut self, now: Instant) {
        self.deadline = now.checked_add(Duration::from_secs(1));
    }

    pub fn push(&mut self, sample: MacScrollSample) {
        self.samples.push(sample);
    }

    pub fn remaining(&self, now: Instant) -> Duration {
        self.deadline
            .map_or(Duration::ZERO, |end| end.saturating_duration_since(now))
    }

    pub fn needs_tick(&self, now: Instant) -> bool {
        !self.samples.is_empty() || self.deadline.is_some_and(|end| now < end)
    }

    pub fn stop(&mut self) {
        self.deadline = None;
    }

    /// Both a display tick and an immediate command take the same FIFO.
    pub fn drain(&mut self) -> Vec<MacScrollSample> {
        std::mem::take(&mut self.samples)
    }
}

/// Iced supplies a single cursor to each widget dispatch. Keep the exact event
/// order and split only at changes of anchor, before the shared app update.
pub struct WidgetInput {
    pub event: WindowEvent,
    /// Synthetic Command modifiers wrap a pinch for the widget only. Broadcasting
    /// them as physical key changes would wake windows through app subscriptions.
    pub broadcast: bool,
    /// Whether this scroll sample is allowed to trigger Command-scroll zoom
    /// (false during trackpad momentum or gestures that started without Command).
    pub allows_command_zoom: bool,
    /// Whether this scroll sample originated from a native macOS trackpad pinch
    /// gesture (which always bypasses plain-scroll zoom cooldowns).
    pub is_pinch: bool,
}

pub fn ordered_groups(samples: Vec<MacScrollSample>) -> Vec<Vec<WidgetInput>> {
    let mut result = Vec::new();
    let mut events = Vec::new();
    let mut anchor = None;
    let mut group_allows_zoom: Option<bool> = None;
    for sample in samples {
        let position = sample.events.iter().find_map(|event| match event {
            WindowEvent::CursorMoved { position, .. } => Some(*position),
            _ => None,
        });
        let sample_is_pinch = sample.magnification.is_some();
        let sample_allows_zoom =
            sample_is_pinch || (sample.allows_command_zoom && sample.momentum_phase == 0);
        if !events.is_empty()
            && (position != anchor || group_allows_zoom != Some(sample_allows_zoom))
        {
            result.push(std::mem::take(&mut events));
        }
        anchor = position;
        group_allows_zoom = Some(sample_allows_zoom);
        let mut compatibility = false;
        for event in sample.events {
            compatibility |= matches!(event, WindowEvent::PinchGesture { .. });
            let broadcast = !(compatibility && matches!(event, WindowEvent::ModifiersChanged(_)));
            events.push(WidgetInput {
                event,
                broadcast,
                allows_command_zoom: sample_allows_zoom,
                is_pinch: sample_is_pinch,
            });
        }
    }
    if !events.is_empty() {
        result.push(events);
    }
    result
}
