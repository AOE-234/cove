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
    active_sec: f64,
    regripped: bool,
    stroke_start: f64,
    stroke_pt: f64,
    traveled_pt: f64,
    travel_ready: f64,
    recent_pt_per_sec: f64,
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
    // Use the same logical distance as iced_widget::scrollable::wheel_distance,
    // before the reader's speed setting or any boost.
    const POINTS_PER_LINE: f64 = 15.0;
    const RUNWAY_PT: f64 = 500.0;
    const RUNWAY_SEC: f64 = 0.55;
    const RAMP_SEC: f64 = 1.2;
    const TOP_GEAR_GAIN: f64 = 12.0;
    const TOP_GEAR_AT_SEC: f64 = 5.0;
    const READING_PT_PER_SEC: f64 = 350.0;
    const FULL_SPEED_PT_PER_SEC: f64 = 550.0;
    const REGRIP_SEC: f64 = 0.150;
    const STOP_SEC: f64 = 0.350;

    fn start(tick: WheelTick, points: f64) -> Self {
        Self {
            last: Some(tick),
            traveled_pt: points,
            stroke_start: tick.time,
            stroke_pt: points,
            ..Self::default()
        }
    }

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
        if touch_phase != 0 || momentum_phase != 0 || command || !time.is_finite() || time < 0.0 {
            *self = Self::default();
            return delta;
        }
        let (x, y, pixels) = match delta {
            MouseScrollDelta::LineDelta(x, y) => (x as f64, y as f64, false),
            MouseScrollDelta::PixelDelta(p) => (p.x, p.y, true),
        };
        let horizontal = x.abs() > y.abs();
        let distance = if horizontal { x } else { y };
        if distance == 0.0 || !distance.is_finite() {
            *self = Self::default();
            return delta;
        }
        let points = distance.abs() * if pixels { 1.0 } else { Self::POINTS_PER_LINE };
        let positive = distance > 0.0;
        let tick = WheelTick { time, position, horizontal, positive, pixels };
        let previous = self.last.replace(tick);
        let Some(last) = previous.filter(|last| {
            last.horizontal == horizontal
                && last.positive == positive
                && last.pixels == pixels
                && time > last.time
                && time <= last.time + Self::STOP_SEC
                && !(self.regripped && time >= last.time + Self::REGRIP_SEC)
                // A large pointer move may have changed the scroll target.
                && (position.0 - last.position.0).hypot(position.1 - last.position.1) < 32.0
        }) else {
            *self = Self::start(tick, points);
            return delta;
        };

        // A re-gripping finger is still spinning: its gap advances the ramp
        // but not the speed estimate. Two such gaps in a row are spaced
        // clicks, not a continuing spin.
        self.regripped = time >= last.time + Self::REGRIP_SEC;
        let dt = time - last.time;
        if self.regripped {
            // Judge the stroke by its pace including the lift: small reading
            // nudges move slowly overall even when each stroke is quick.
            if self.stroke_pt / (time - self.stroke_start) <= Self::READING_PT_PER_SEC {
                *self = Self::start(tick, points);
                return delta;
            }
            self.stroke_start = time;
            self.stroke_pt = points;
        } else {
            self.stroke_pt += points;
            let speed = points / dt;
            // Smooth speed in time, not ticks. A driver splitting a movement into
            // many small reports should have the same influence over 180 ms.
            let weight = -(-dt / 0.180).exp_m1();
            self.recent_pt_per_sec += weight * (speed - self.recent_pt_per_sec);
            if speed <= Self::READING_PT_PER_SEC
                && self.recent_pt_per_sec <= Self::READING_PT_PER_SEC
            {
                // Time spent reading must not prime a later short flick.
                self.active_sec = 0.0;
                self.traveled_pt = points;
                self.travel_ready = 0.0;
                return delta;
            }
            let before = self.traveled_pt;
            self.traveled_pt += points;
            if before < Self::RUNWAY_PT && self.traveled_pt >= Self::RUNWAY_PT {
                // Interpolate the point crossing in active scrolling time.
                self.travel_ready = self.active_sec + dt * (Self::RUNWAY_PT - before) / points;
            }
        }
        self.active_sec += dt;
        let elapsed = self.active_sec - Self::RUNWAY_SEC.max(self.travel_ready);
        if self.traveled_pt < Self::RUNWAY_PT || elapsed <= 0.0 {
            return delta;
        }
        let smoothstep = |t: f64| {
            let t = t.clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let ramp = smoothstep(elapsed / Self::RAMP_SEC);
        let climb_sec = Self::TOP_GEAR_AT_SEC - Self::RUNWAY_SEC - Self::RAMP_SEC;
        let climb = smoothstep((elapsed - Self::RAMP_SEC) / climb_sec);
        // Ease out as the wheel slows, with no boost at reading pace.
        let cadence = smoothstep(
            (self.recent_pt_per_sec - Self::READING_PT_PER_SEC)
                / (Self::FULL_SPEED_PT_PER_SEC - Self::READING_PT_PER_SEC),
        );
        let gain = 1.0 + (2.0 * ramp + (Self::TOP_GEAR_GAIN - 3.0) * climb) * cadence;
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
    /// Fingers, their glide or a wheel; a document stretches at its ends
    /// only under the first two.
    pub touch: crate::platform::scroll_touch::Touch,
}

pub fn ordered_groups(samples: Vec<MacScrollSample>) -> Vec<Vec<WidgetInput>> {
    let mut result = Vec::new();
    let mut events = Vec::new();
    let mut anchor = None;
    let mut group_allows_zoom: Option<bool> = None;
    let mut group_touch = None;
    for sample in samples {
        let position = sample.events.iter().find_map(|event| match event {
            WindowEvent::CursorMoved { position, .. } => Some(*position),
            _ => None,
        });
        let sample_is_pinch = sample.magnification.is_some();
        let sample_allows_zoom =
            sample_is_pinch || (sample.allows_command_zoom && sample.momentum_phase == 0);
        let touch =
            crate::platform::scroll_touch::from_phases(sample.touch_phase, sample.momentum_phase);
        if !events.is_empty()
            && (position != anchor
                || group_allows_zoom != Some(sample_allows_zoom)
                || group_touch != Some(touch))
        {
            result.push(std::mem::take(&mut events));
        }
        anchor = position;
        group_allows_zoom = Some(sample_allows_zoom);
        group_touch = Some(touch);
        let mut compatibility = false;
        for event in sample.events {
            compatibility |= matches!(event, WindowEvent::PinchGesture { .. });
            let broadcast = !(compatibility && matches!(event, WindowEvent::ModifiersChanged(_)));
            events.push(WidgetInput {
                event,
                broadcast,
                allows_command_zoom: sample_allows_zoom,
                is_pinch: sample_is_pinch,
                touch,
            });
        }
    }
    if !events.is_empty() {
        result.push(events);
    }
    result
}
