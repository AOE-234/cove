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
            clear_seq: 0,
            #[cfg(any(test, feature = "test-support"))]
            demo: None,
            bar_hold: std::cell::Cell::new(None),
            inside: Default::default(),
        }
    }
}

impl LaserState {
    /// Whether `p` is over one of the page's own `bars` or one inside it.
    pub(super) fn over_bar(&self, bars: &[BarZone], p: Point) -> bool {
        bars.iter().any(|zone| zone.over.contains(p)) || self.over_inside(p)
    }

    pub(super) fn over_inside(&self, p: Point) -> bool {
        self.inside.borrow().iter().any(|bar| bar.contains(p))
    }

    pub fn release_controls(&self) {
        self.bar_hold.set(None);
    }

    pub fn trail_lifetime(&self) -> Duration {
        self.duration.duration()
    }

    pub fn dot_radius(&self) -> f32 {
        self.size.dot_radius()
    }

    pub fn deactivate(&mut self) {
        self.active = false;
        self.options_open = false;
        self.clear_trail();
    }

    pub fn clear_trail(&mut self) {
        self.bar_hold.set(None);
        #[cfg(any(test, feature = "test-support"))]
        {
            self.demo = None;
        }
        self.clear_seq = self.clear_seq.wrapping_add(1);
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
            #[cfg(any(test, feature = "test-support"))]
            Event::Press(pos) => {
                self.demo_stroke(pos, true);
                false
            }
            #[cfg(any(test, feature = "test-support"))]
            Event::Move(pos) => {
                self.demo_stroke(pos, false);
                false
            }
            #[cfg(any(test, feature = "test-support"))]
            Event::Release => false,
        }
    }
}
