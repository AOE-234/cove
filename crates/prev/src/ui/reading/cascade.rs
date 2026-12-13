//! Hover opens a branch, a click pins it, and following its child keeps
//! the parent open. Open File and Markup both have two such levels.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event<T> {
    Hover(Option<T>),
    Pin(Option<T>),
    Leave(Option<T>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cascade<T> {
    pub root_open: bool,
    pub root_pinned: bool,
    pub target: Option<T>,
    pub target_pinned: bool,
}

impl<T> Default for Cascade<T> {
    fn default() -> Self {
        Self {
            root_open: false,
            root_pinned: false,
            target: None,
            target_pinned: false,
        }
    }
}

impl<T: PartialEq> Cascade<T> {
    pub fn close(&mut self) {
        *self = Self::default();
    }

    pub fn is_open(&self) -> bool {
        self.root_open
    }

    pub fn update(&mut self, event: Event<T>) {
        use Event::*;
        match event {
            Hover(None) => self.root_open = true,
            Pin(None) if self.root_pinned => self.close(),
            Pin(None) => {
                self.root_open = true;
                self.root_pinned = true;
            }
            Leave(None) if !self.root_pinned && self.target.is_none() => self.close(),
            Hover(child @ Some(_)) => {
                self.root_open = true;
                if self.target != child {
                    self.target = child;
                    self.target_pinned = false;
                }
            }
            Pin(child @ Some(_)) if self.target == child && self.target_pinned => {
                self.target = None;
                self.target_pinned = false;
            }
            Pin(child @ Some(_)) => {
                self.root_open = true;
                self.root_pinned = true;
                self.target = child;
                self.target_pinned = true;
            }
            Leave(child @ Some(_)) if self.target == child && !self.target_pinned => {
                self.target = None;
            }
            Leave(_) => {}
        }
    }
}
