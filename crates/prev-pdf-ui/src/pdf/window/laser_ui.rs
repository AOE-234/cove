//! Bind the shared laser overlay to the visible PDF canvases and menus.

use super::{Message, PdfWindow};
use crate::ui::reading::laser::{self, BarZone, SplitCanvases, bars};
use crate::ui::reading::split::Pointed;
use iced::Element;
use iced::widget::space;

impl PdfWindow {
    /// Whether an interactive menu, popover, or sheet is currently covering the
    /// PDF canvas (so Laser must restore the system pointer and step aside).
    pub(super) fn laser_paused_by_overlay(&self) -> bool {
        if self.reading.split_options {
            return true;
        }
        {
            self.laser.options_open
                || self.menu.is_some()
                || self.overflow.is_some()
                || self.color_picker.is_some()
                || self.name_popover.is_some()
                || self.tips
                || self.customizing.is_some()
                || self.markup_customizing.is_some()
                || self.editing_bookmark.is_some()
        }
    }

    /// Transparent laser drawing overlay over the PDF viewport.
    /// Returns an empty slot when inactive so the canvas tree never shifts.
    pub(super) fn laser_overlay<'a>(&'a self) -> Element<'a, Message> {
        self.page_laser_overlay(None)
    }

    pub(super) fn release_laser_controls(&self) {
        self.laser.release_controls();
    }

    pub(super) fn laser_on_page(&self) -> bool {
        self.laser.active && !self.image_mode && !self.laser_paused_by_overlay()
    }

    pub(super) fn page_laser_overlay<'a>(
        &'a self,
        beside: Option<(&'a Self, &'a Pointed)>,
    ) -> Element<'a, Message> {
        if !self.laser.active || self.image_mode {
            return space().into();
        }
        let split = if self.slideshow.is_some() {
            None
        } else if let Some((other, pointed)) = beside {
            Some(SplitCanvases {
                first: &self.canvas_bounds,
                second: &other.canvas_bounds,
                pointed,
            })
        } else {
            self.split_viewer.as_ref().map(|_| SplitCanvases {
                first: &self.canvas_bounds,
                second: &self.split_canvas_bounds,
                pointed: &self.split_controls.pointed,
            })
        };
        laser::overlay_with_pinch_zoom(
            &self.laser,
            self.laser_paused_by_overlay(),
            true,
            self.laser_bars(beside.is_some()),
            split,
        )
        .map(Message::Laser)
    }

    /// The scroll bars the Laser leaves to the pointer: the
    /// page's, and the split pane's while it is open. None in a slideshow,
    /// which has no bar, or while the Laser is off or paused.
    pub(super) fn laser_bars(&self, paired: bool) -> Vec<BarZone> {
        if !self.laser.active
            || self.image_mode
            || self.slideshow.is_some()
            || self.laser_paused_by_overlay()
        {
            return Vec::new();
        }
        if paired || self.active_split().is_some() {
            Vec::new()
        } else {
            bars(&[&self.main_bars])
        }
    }
}
