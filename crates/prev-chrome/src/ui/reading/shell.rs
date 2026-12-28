//! Document-independent state owned by each reader. The overflow target is a
//! flag for single bars and an optional toolbar for readers with a markup bar.
use super::{
    controls::{Control, Reading},
    laser,
    open_menu::{OpenMenuEvent, OpenMenuState, OpenRequest},
    split,
};
use crate::ui::resize::Drag;
use iced::{Element, Fill, Task};
use prev_store::settings::{LaserSize, LaserTrailDuration, SplitOrientation};
use std::path::PathBuf;

/// Only an editing surface blocks activation. A toolbar with a separate
/// markup strip manages its own palettes and preserves an existing trail.
pub enum LaserMode {
    Reading,
    Editing,
    MarkupBar,
}

/// What the shared bar shows for a zoom command. Editing and lock
/// controls still belong to the active reader.
#[derive(Clone, Copy, Debug)]
pub struct ZoomState {
    pub locked: bool,
    pub selected: Option<crate::shortcuts::Action>,
    pub percent: u32,
    pub text_size: Option<u8>,
}

pub struct ReaderShell<Overflow = bool> {
    pub folder: super::folder::Folder,
    pub reading: Reading,
    pub peer_zoom: std::cell::Cell<Option<ZoomState>>,
    pub laser: laser::LaserState,
    pub open_menu: OpenMenuState,
    pub recent_files: Vec<(String, PathBuf)>,
    pub overflow: Overflow,
    pub tips: bool,
    /// Cove Tips shows every tip, not only the everyday ones.
    pub tips_more: bool,
    pub fullscreen: bool,
    pub assistant_shown: bool,
    pub typing_in_panel: std::cell::Cell<bool>,
    pub notice: Option<String>,
    pub split_orientation: SplitOrientation,
    pub split_ratio: f32,
    pub split_drag_start: Option<f32>,
    pub split_controls: split::Bounds,
    // The laser yields the pointer over the page's scroll bars.
    pub main_bars: laser::NotedBars,
}

/// Preserve the readers' public field access and inherent methods. In
/// particular, callers can read a window's current laser values in the
/// arguments of a call to its mutable preference setter.
#[macro_export]
macro_rules! reader_shell {
    ($window:ty, $overflow:ty, $local:ident) => {
        impl std::ops::Deref for $window {
            type Target = $crate::ui::reading::shell::ReaderShell<$overflow>;
            fn deref(&self) -> &Self::Target {
                &self.shell
            }
        }

        impl std::ops::DerefMut for $window {
            fn deref_mut(&mut self) -> &mut Self::Target {
                &mut self.shell
            }
        }

        impl $window {
            pub fn set_laser_prefs(
                &mut self,
                color: [u8; 3],
                tail: bool,
                gravity: bool,
                duration: prev_store::settings::LaserTrailDuration,
                size: prev_store::settings::LaserSize,
            ) {
                self.shell
                    .set_laser_prefs(color, tail, gravity, duration, size);
            }

            pub fn active_split(&self) -> Option<prev_store::settings::SplitOrientation> {
                self.shell.active_split(self.$local())
            }

            pub fn set_recent_files(&mut self, recents: Vec<(String, std::path::PathBuf)>) {
                self.shell.recent_files = recents;
            }

            pub fn split_orientation(&self) -> prev_store::settings::SplitOrientation {
                self.shell.split_orientation
            }

            pub fn set_split_orientation_pref(
                &mut self,
                orientation: prev_store::settings::SplitOrientation,
            ) {
                self.shell.split_orientation = orientation;
            }
        }
    };
}
pub use crate::reader_shell;

impl<O: Default> Default for ReaderShell<O> {
    fn default() -> Self {
        Self {
            folder: Default::default(),
            reading: Reading::default(),
            peer_zoom: Default::default(),
            laser: laser::LaserState::default(),
            open_menu: OpenMenuState::default(),
            recent_files: Vec::new(),
            overflow: O::default(),
            tips: false,
            tips_more: false,
            fullscreen: false,
            assistant_shown: false,
            typing_in_panel: Default::default(),
            notice: None,
            split_orientation: SplitOrientation::default(),
            split_ratio: 0.5,
            split_drag_start: None,
            split_controls: split::Bounds::default(),
            main_bars: Default::default(),
        }
    }
}

/// Whether a reader's overflow indicator is currently open.
pub trait OverflowState {
    fn is_open(&self) -> bool;
}

impl OverflowState for bool {
    fn is_open(&self) -> bool {
        *self
    }
}

impl<T> OverflowState for Option<T> {
    fn is_open(&self) -> bool {
        self.is_some()
    }
}

impl<O> ReaderShell<O> {
    /// Suppress background tooltips whenever any reader menu, popover, or dialog is open.
    pub fn view_suppressed<'a, M: 'a>(
        &'a self,
        extra_overlay: bool,
        build: impl FnOnce() -> Element<'a, M>,
    ) -> Element<'a, M>
    where
        O: OverflowState,
    {
        let suppressed = self.reading.split_options
            || self.laser.options_open
            || self.overflow.is_open()
            || self.tips
            || extra_overlay;
        let covered = self.laser.options_open || self.overflow.is_open();
        super::reading_scroll::with_page_bar_covered(covered, || {
            crate::ui::component::with_tooltips_suppressed(suppressed, build)
        })
    }

    pub fn set_laser_prefs(
        &mut self,
        color: [u8; 3],
        tail: bool,
        gravity: bool,
        duration: LaserTrailDuration,
        size: LaserSize,
    ) {
        self.laser.color = color;
        self.laser.tail = tail;
        self.laser.gravity = gravity;
        self.laser.duration = duration;
        self.laser.size = size;
        if !tail {
            self.laser.clear_trail();
        }
    }

    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    pub fn set_notice(&mut self, notice: String) {
        self.notice = Some(notice);
    }

    /// An expired timer must never clear a newer message.
    pub fn dismiss_notice(&mut self, text: &str) {
        if self.notice() == Some(text) {
            self.notice = None;
        }
    }

    pub fn active_split(&self, local: bool) -> Option<SplitOrientation> {
        self.reading
            .comparison
            .or(local.then_some(self.split_orientation))
    }

    pub fn split_menu_rows<'a, M: Clone + 'a>(
        &self,
        local: bool,
        orient: fn(SplitOrientation) -> M,
        swap: Option<M>,
        link: Option<M>,
        send: fn(Control) -> M,
    ) -> iced::widget::Column<'a, M> {
        self.reading.split_rows(
            super::controls::SplitActions {
                active: self.active_split(local),
                orient,
                swap,
                link,
            },
            send,
        )
    }

    pub fn position_reference(
        &mut self,
        action: split::Reference,
        local: bool,
    ) -> Option<SplitOrientation> {
        let orientation = action.apply(
            local,
            &mut self.reading,
            &mut self.split_ratio,
            self.split_orientation,
        )?;
        self.split_drag_start = None;
        self.split_controls.pointed.forget();
        Some(orientation)
    }

    pub fn resize_split(&mut self, drag: Drag, size: iced::Size) {
        match drag {
            Drag::Started => self.split_drag_start = Some(self.split_ratio),
            Drag::Moved(delta) => {
                let start = self.split_drag_start.unwrap_or(self.split_ratio);
                let total = match self.split_orientation {
                    SplitOrientation::Vertical => size.width.max(400.),
                    SplitOrientation::Horizontal => size.height.max(300.),
                };
                self.split_ratio = (start + delta / total).clamp(0.25, 0.75);
            }
            Drag::Ended => self.split_drag_start = None,
        }
    }

    pub fn apply_reading(&mut self, control: Control) -> Task<Control> {
        if control.opens_panel() {
            self.open_menu.close();
        }
        self.reading.update(control)
    }

    pub fn apply_open_menu(&mut self, event: OpenMenuEvent) -> Option<OpenRequest>
    where
        O: Default,
    {
        if event.opens_root() {
            self.reading.close_panel();
        }
        let request = self.open_menu.apply(event)?;
        self.overflow = O::default();
        Some(request)
    }

    /// Return whether a persisted pointer preference changed.
    pub fn apply_laser(&mut self, event: laser::Event, mode: LaserMode) -> bool {
        use laser::Event::*;
        let activate = matches!(event, Toggle | Button | SetActive(true));
        if matches!(mode, LaserMode::MarkupBar) {
            if event == SetActive(true) || (activate && !self.laser.active) {
                self.laser.active = true;
                self.laser.options_open = false;
                return false;
            }
        } else {
            self.open_menu.close();
            if activate && matches!(mode, LaserMode::Editing) {
                return false;
            }
        }
        self.laser.apply(event)
    }
}

impl ReaderShell {
    pub fn laser_layer<'a, M: 'a>(
        &'a self,
        base: Element<'a, M>,
        local_split: bool,
        paused: bool,
        pinch_zoom: bool,
        send: fn(laser::Event) -> M,
    ) -> Element<'a, M> {
        if !self.laser.active {
            return base;
        }
        let paused = paused
            || self.reading.split_options
            || self.laser.options_open
            || self.overflow
            || self.tips;
        let bars = if self.active_split(local_split).is_some() {
            Vec::new()
        } else {
            laser::bars(&[&self.main_bars])
        };
        let split = local_split.then_some(&self.split_controls);
        let overlay = laser::overlay_with_pinch_zoom(
            &self.laser,
            paused,
            pinch_zoom,
            bars.clone(),
            split.map(Into::into),
        );
        let stacked = iced::widget::stack![base, overlay.map(send)]
            .width(Fill)
            .height(Fill);
        laser::veil(
            stacked.into(),
            !paused,
            if paused { Vec::new() } else { bars },
            &self.laser,
            split,
        )
    }
}

impl Reading {
    pub fn wheel_speed(self) -> f32 {
        self.speed.multiplier() * self.linked.factor(self.pane)
    }

    pub fn reference(mut self) -> Self {
        self.pane = self.pane.other();
        self
    }

    pub fn configure<'a, M: 'a>(
        self,
        scroll: iced::widget::Scrollable<'a, M>,
        send: fn(Control) -> M,
    ) -> iced::widget::Scrollable<'a, M> {
        let scroll = scroll
            .wheel_speed(self.wheel_speed())
            .viewport_hand(self.viewport_hand);
        if !self.locks.any() {
            return scroll;
        }
        scroll
            .lock_horizontal(self.locks.horizontal)
            .lock_vertical(self.locks.vertical)
            .lock_zoom(self.locks.zoom)
            .on_blocked(move || send(Control::ZoomBlocked))
    }
}
