//! AppKit drag and drop, through the vendored winit's drag hook (`dnd_macos`).

#[cfg(feature = "test-support")]
pub use crate::dnd_macos::{TEST_DRAGS, drop_moves_pages, is_cove_only, set_surface_drag};
pub use crate::dnd_macos::{
    clear_file_badge, clear_surface_drag, control_held, dragging_file_count, dragging_info_for,
    is_surface_blocked, register, set_accepted_mimes, set_cove_only, set_drag_handler,
    set_file_badge, set_surface_blocked, set_surface_takes_drop, start_drag, surface_badge_at,
    surface_takes_drop,
};

/// Control sends a drop to the sidebar. On Mac, Control with Command
/// also forms the clipboard screenshot shortcuts.
pub fn sidebar_shortcut(modifiers: iced::keyboard::Modifiers) -> bool {
    modifiers.control() && !modifiers.logo()
}

/// Summary of an active OS drag's file payload over a window surface.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DragPayloadInfo {
    /// Number of local files carried by the drag (0 for non-file drags).
    pub file_count: usize,
    /// True only when the drag carries a single local raster image file
    /// (so Markup mode can still stamp a dropped photo onto the page).
    pub is_single_image: bool,
}

/// The mime type of file lists.
pub const URI_LIST_MIME: &str = "text/uri-list";

/// What a drop does with the data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Copy,
    /// The source removes what was dragged once it is dropped.
    Move,
}

/// A drag over one of the application's windows, or the end of one it
/// started.
#[derive(Debug, Clone, PartialEq)]
pub enum DragEvent {
    Entered {
        surface: usize,
        x: f64,
        y: f64,
        accepted: bool,
    },
    Moved {
        surface: usize,
        x: f64,
        y: f64,
    },
    Left {
        surface: usize,
    },
    Dropped {
        surface: usize,
        x: f64,
        y: f64,
        mime: String,
        data: Vec<u8>,
        action: Action,
    },
    SourceEnded {
        action: Option<Action>,
    },
}

/// An image shown under the pointer while dragging.
#[derive(Debug, Clone)]
pub struct Icon {
    pub width: u32,
    pub height: u32,
    /// RGBA, 8 bits per channel, not premultiplied.
    pub rgba: Vec<u8>,
    /// Where the pointer sits in the image.
    pub hotspot: (i32, i32),
    pub count: Option<usize>,
    pub(crate) page: Option<PageDragAppearance>,
}

#[derive(Debug, Clone)]
pub(crate) struct PageDragAppearance {
    pub colors: crate::ui::reading::GhostColors,
    pub label: Option<String>,
    pub hint: iced::Color,
}

/// A drag to start from the window the pointer button is held on.
#[derive(Debug, Clone)]
pub struct Drag {
    pub data: Vec<(String, Vec<u8>)>,
    pub icon: Option<Icon>,
    pub allow_move: bool,
    /// Only Cove's own windows may take it.
    pub cove_only: bool,
}

/// Parses a `text/uri-list` body: one URI per line, `#` lines are
/// comments.
pub fn parse_uri_list(body: &str) -> Vec<String> {
    body.lines()
        .map(|line| line.trim_end_matches('\r').trim())
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
        .collect()
}
