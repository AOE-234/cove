//! The platform's drag and drop, with the same types everywhere. On Linux
//! it is the vendored smithay-clipboard's Wayland drag and drop, on
//! Windows OLE's (`dnd_windows`), and on macOS AppKit's, through the
//! vendored winit's drag hook (`dnd_macos`).

#[cfg(target_os = "linux")]
pub use smithay_clipboard::dnd::*;

#[cfg(not(target_os = "linux"))]
pub use other::*;

/// Control sends a drop to the sidebar. On Mac, Control with Command
/// also forms the clipboard screenshot shortcuts.
pub fn sidebar_shortcut(modifiers: iced::keyboard::Modifiers) -> bool {
    modifiers.control() && !(cfg!(target_os = "macos") && modifiers.logo())
}

/// Whether Ctrl is held, which sends a drop to the sidebar, when the app
/// cannot tell from its own key events. Wayland gives windows no way to
/// ask; there the app's key events are all there is.
#[cfg(target_os = "linux")]
pub fn control_held() -> bool {
    false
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

#[cfg(not(target_os = "macos"))]
pub fn dragging_file_count() -> usize {
    0
}

#[cfg(not(target_os = "macos"))]
pub fn dragging_info_for(_surface: usize) -> DragPayloadInfo {
    DragPayloadInfo::default()
}

#[cfg(not(target_os = "macos"))]
pub fn clear_surface_drag(_surface: usize) {}

/// Wish 275: only macOS draws a plus for the drop under the pointer.
#[cfg(not(target_os = "macos"))]
pub fn set_surface_takes_drop(_surface: usize, _takes: bool) {}

/// Stops the clipboard worker, which outlives windows, while the Wayland
/// connection is still open; call it just before the app exits.
pub fn shutdown_clipboard() {
    #[cfg(target_os = "linux")]
    smithay_clipboard::shutdown();
}

#[cfg(not(target_os = "linux"))]
mod other {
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
    /// started, as on Linux.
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
        #[cfg(target_os = "macos")]
        pub count: Option<usize>,
        #[cfg(target_os = "macos")]
        pub(crate) page: Option<PageDragAppearance>,
    }

    #[cfg(target_os = "macos")]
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
    }

    #[cfg(windows)]
    pub use crate::dnd_windows::{
        control_held, register, set_accepted_mimes, set_drag_handler, set_prefer_move, start_drag,
    };

    #[cfg(target_os = "macos")]
    pub use crate::dnd_macos::{
        clear_surface_drag, control_held, dragging_file_count, dragging_info_for,
        is_surface_blocked, register, set_accepted_mimes, set_drag_handler, set_prefer_move,
        set_surface_blocked, set_surface_takes_drop, start_drag, surface_takes_drop,
    };

    /// Parses a `text/uri-list` body: one URI per line, `#` lines are
    /// comments.
    pub fn parse_uri_list(body: &str) -> Vec<String> {
        body.lines()
            .map(|line| line.trim_end_matches('\r').trim())
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(str::to_owned)
            .collect()
    }
}
