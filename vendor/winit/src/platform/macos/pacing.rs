//! The input waiting for one document's display link. A packet retains the
//! native phase and its derived events. Numeric summation here would lose
//! intermediate clamps, scroll direction reversals or a change in zoom anchor.
use std::time::{Duration, Instant};

use crate::event::{MacScrollSample, MouseScrollDelta, WindowEvent};

/// One wheel burst per window. Use AppKit timestamps, since a busy frame
/// can deliver several otherwise well-spaced clicks together.
#[derive(Debug, Clone, Copy, Default)]
pub struct WheelAcceleration {
    last: Option<WheelTick>,
    ramp: f64,
}

#[derive(Debug, Clone, Copy)]
struct WheelTick {
    time: f64,
    position: (f64, f64),
    horizontal: bool,
    positive: bool,
    pixels: bool,
}

impl WheelAcceleration {
    pub fn scroll(
        &mut self,
        delta: MouseScrollDelta,
        time: f64,
        position: (f64, f64),
        touch_phase: usize,
        momentum_phase: usize,
        command: bool,
    ) -> MouseScrollDelta {
        // Finger tracking, momentum and Command-wheel zoom keep their
        // original units and break any preceding mouse-wheel burst.
        if touch_phase != 0 || momentum_phase != 0 || command {
            *self = Self::default();
            return delta;
        }
        let (x, y, pixels) = match delta {
            MouseScrollDelta::LineDelta(x, y) => (x as f64, y as f64, false),
            MouseScrollDelta::PixelDelta(p) => (p.x, p.y, true),
        };
        let horizontal = x.abs() > y.abs();
        let distance = if horizontal { x } else { y };
        if distance == 0.0 {
            return delta;
        }
        let positive = distance > 0.0;
        let tick = WheelTick { time, position, horizontal, positive, pixels };
        let previous = self.last.replace(tick);
        let Some(last) = previous.filter(|last| {
            last.horizontal == horizontal
                && last.positive == positive
                && last.pixels == pixels
                && (0.0..0.150).contains(&(time - last.time))
                // A large pointer move may have changed the scroll target.
                && (position.0 - last.position.0).abs() < 32.0
                && (position.1 - last.position.1).abs() < 32.0
        }) else {
            self.ramp = 0.0;
            return delta;
        };
        // Up to 5x after six quick ticks. Smooth wheels may split a tick
        // into many sub-pixel reports, so count travel as well as events.
        let cadence = ((0.150 - (time - last.time)) / 0.105).clamp(0.0, 1.0);
        let step = (distance.abs() / if pixels { 40.0 } else { 1.0 }).min(1.0);
        self.ramp = (self.ramp + step / 6.0).min(1.0) * cadence;
        let gain = 1.0 + 4.0 * self.ramp * self.ramp * (3.0 - 2.0 * self.ramp);
        match delta {
            MouseScrollDelta::LineDelta(x, y) => {
                MouseScrollDelta::LineDelta(x * gain as f32, y * gain as f32)
            }
            MouseScrollDelta::PixelDelta(mut p) => {
                p.x *= gain;
                p.y *= gain;
                MouseScrollDelta::PixelDelta(p)
            }
        }
    }
}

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
