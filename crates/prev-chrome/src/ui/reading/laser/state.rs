use super::*;

impl Default for LaserState {
    fn default() -> Self {
        Self {
            active: false,
            options_open: false,
            color: DEFAULT_COLOR,
            tail: true,
            gravity: true,
            duration: LaserTrailDuration::default(),
            size: LaserSize::default(),
            cursor: None,
            dragging: false,
            trail: Trail::default(),
            demo_wake: Vec::new(),
            clear_seq: 0,
            frozen_now: None,
            bar_hold: std::cell::Cell::new(None),
        }
    }
}

impl LaserState {
    pub fn release_controls(&self) {
        self.bar_hold.set(None);
    }

    pub fn trail_lifetime(&self) -> Duration {
        self.duration.duration()
    }

    pub fn dot_radius(&self) -> f32 {
        self.size.dot_radius()
    }

    /// Only request app-level frames when programmatic trail entries exist.
    /// Interactive pointer trails drive their own 120 Hz frames inside
    /// `LaserOverlay::update` with zero `Prev::view()` rebuilds.
    pub fn wants_frames(&self) -> bool {
        self.active && !self.trail.is_empty() && self.frozen_now.is_none()
    }

    pub fn prune(&mut self, now: Instant) {
        if self.frozen_now.is_some() {
            return;
        }
        let lifetime = self.trail_lifetime();
        self.trail.prune(now, lifetime);
    }

    pub fn deactivate(&mut self) {
        self.active = false;
        self.bar_hold.set(None);
        self.options_open = false;
        self.dragging = false;
        self.cursor = None;
        self.trail.clear();
        self.demo_wake.clear();
        self.frozen_now = None;
        self.clear_seq = self.clear_seq.wrapping_add(1);
    }

    pub fn clear_trail(&mut self) {
        self.bar_hold.set(None);
        self.dragging = false;
        self.trail.clear();
        self.demo_wake.clear();
        self.frozen_now = None;
        self.clear_seq = self.clear_seq.wrapping_add(1);
    }

    pub fn trail_len(&self) -> usize {
        self.trail.len()
    }

    /// Sets a realistic tapered curve plus a frozen moving orb wake for
    /// deterministic screenshot captures and tests.
    pub fn set_demo_trail(&mut self, points: Vec<Point>) {
        self.active = true;
        self.tail = true;
        self.dragging = false;
        self.trail.clear();
        self.demo_wake.clear();
        self.clear_seq = self.clear_seq.wrapping_add(1);
        let now = Instant::now();
        self.frozen_now = Some(now);
        let count = points.len();
        if count == 0 {
            self.cursor = None;
            return;
        }
        let span_ms = (self.trail_lifetime().as_millis() as f32 * 0.72).max(200.0);
        let mut stroke = Vec::with_capacity(count.min(MAX_TRAIL_POINTS));
        for (i, pt) in points
            .iter()
            .copied()
            .enumerate()
            .skip(count.saturating_sub(MAX_TRAIL_POINTS))
        {
            let frac = if count <= 1 {
                0.0
            } else {
                1.0 - (i as f32 / (count - 1) as f32)
            };
            let age_ms = (frac * span_ms).round() as u64;
            let ts = now
                .checked_sub(Duration::from_millis(age_ms))
                .unwrap_or(now);
            stroke.push((pt, ts));
        }
        self.trail.strokes.push_back(stroke);
        let wake_start = count.saturating_sub(8);
        let wake_slice = &points[wake_start..];
        let wake_n = wake_slice.len();
        for (i, pt) in wake_slice.iter().copied().enumerate() {
            let frac = if wake_n <= 1 {
                0.0
            } else {
                1.0 - (i as f32 / (wake_n - 1) as f32)
            };
            let age_ms = (frac * 140.0).round() as u64;
            let ts = now
                .checked_sub(Duration::from_millis(age_ms))
                .unwrap_or(now);
            self.demo_wake.push((pt, ts));
        }
        self.cursor = points.last().copied();
    }

    /// Sets a deterministic Dot-mode laser pointer (stationary when `wake_points`
    /// is empty, or with a moving orb wake) for offscreen rendering tests.
    pub fn set_demo_dot(&mut self, pos: Point, wake_points: Vec<Point>) {
        self.active = true;
        self.tail = false;
        self.dragging = false;
        self.trail.clear();
        self.demo_wake.clear();
        self.clear_seq = self.clear_seq.wrapping_add(1);
        let now = Instant::now();
        self.frozen_now = Some(now);
        self.cursor = Some(pos);
        let wake_n = wake_points.len();
        for (i, pt) in wake_points.into_iter().enumerate() {
            let frac = if wake_n <= 1 {
                0.0
            } else {
                1.0 - (i as f32 / (wake_n - 1) as f32)
            };
            let age_ms = (frac * 140.0).round() as u64;
            let ts = now
                .checked_sub(Duration::from_millis(age_ms))
                .unwrap_or(now);
            self.demo_wake.push((pt, ts));
        }
    }

    /// Applies a `laser::Event` to `self`, returning `true` when persisted
    /// laser preferences (color, tail, gravity, duration, or size) changed.
    pub fn apply(&mut self, event: Event) -> bool {
        match event {
            Event::Toggle => {
                if self.active {
                    self.deactivate();
                } else {
                    self.active = true;
                    self.options_open = false;
                    self.clear_trail();
                }
                false
            }
            Event::Button => {
                if self.active {
                    self.options_open = !self.options_open;
                } else {
                    self.active = true;
                    self.options_open = false;
                    self.clear_trail();
                }
                false
            }
            Event::CloseOptions => {
                self.options_open = false;
                false
            }
            Event::SetActive(active) => {
                if active {
                    self.active = true;
                    self.options_open = false;
                    self.clear_trail();
                } else {
                    self.deactivate();
                }
                false
            }
            Event::SetColor(rgb) => {
                self.color = rgb;
                true
            }
            Event::SetGravity(enabled) => {
                self.gravity = enabled;
                true
            }
            Event::SetTail(tail) => {
                self.tail = tail;
                if !tail {
                    self.clear_trail();
                }
                true
            }
            Event::SetDuration(duration) => {
                self.duration = duration;
                true
            }
            Event::SetSize(size) => {
                self.size = size;
                true
            }
            Event::Press(pos) => {
                let now = Instant::now();
                self.cursor = Some(pos);
                self.dragging = true;
                self.frozen_now = None;
                if self.tail {
                    self.trail.push(pos, now, true);
                }
                false
            }
            Event::Move(pos) => {
                let now = Instant::now();
                self.cursor = Some(pos);
                if self.dragging && self.tail {
                    self.trail.push(pos, now, false);
                }
                self.prune(now);
                false
            }
            Event::Release => {
                self.dragging = false;
                false
            }
            Event::Leave => {
                self.cursor = None;
                self.dragging = false;
                false
            }
        }
    }

    pub(super) fn effective_now(&self) -> Instant {
        self.frozen_now.unwrap_or_else(Instant::now)
    }
}
