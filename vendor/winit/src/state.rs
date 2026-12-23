//! What is known of a window between two of Windows' messages.

use std::sync::{Mutex, MutexGuard, PoisonError};

use cursor_icon::CursorIcon;
use iced_core::keyboard::Modifiers;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::HMONITOR;
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GWL_STYLE, GetWindowLongW, IsIconic, SW_HIDE, SW_MAXIMIZE, SW_RESTORE, SW_SHOW,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowLongW,
    SetWindowPos, ShowCursor, ShowWindow, WINDOW_EX_STYLE, WINDOW_STYLE, WINDOWPLACEMENT,
    WS_CAPTION, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_APPWINDOW, WS_EX_WINDOWEDGE, WS_MAXIMIZE,
    WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};

use crate::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use crate::wheel::Wheel;
use crate::window::Theme;

pub(crate) struct WindowState {
    pub shape: Shape,
    /// While the shape is being changed, Windows' own account of it is of
    /// steps on the way.
    pub changing_shape: bool,
    /// The screen the window fills.
    pub fills: Option<HMONITOR>,
    /// Where the window was before it filled the screen.
    pub before: Option<WINDOWPLACEMENT>,
    /// Whether the window is being moved or resized by hand.
    pub in_hand: bool,
    pub min_size: Option<LogicalSize<f64>>,
    pub scale_factor: f64,
    /// What Windows was set to when the application last heard.
    pub theme: Theme,

    pub modifiers: Modifiers,
    pub cursor: CursorIcon,
    pub cursor_hidden: bool,
    /// Whether the pointer is over the content.
    pub cursor_inside: bool,
    pub cursor_at: Option<PhysicalPosition<f64>>,
    /// The mouse buttons held since they were pressed in the window.
    pub held: u32,
    pub wheel: Wheel,

    pub ime: ImeState,
    pub ime_allowed: bool,

    /// Windows makes a window active and gives it the keys separately.
    pub active: bool,
    pub has_keys: bool,

    /// Whether the window's drawing was asked for since it last began.
    pub redraw_requested: bool,
}

/// How the window shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Shape {
    pub visible: bool,
    pub maximized: bool,
    pub fills_screen: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ImeState {
    Disabled,
    Enabled,
    /// Text is being composed.
    Preedit,
}

/// The state is whole between any two lines that change it, so a panic
/// elsewhere takes nothing from it.
pub(crate) fn lock(state: &Mutex<WindowState>) -> MutexGuard<'_, WindowState> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl WindowState {
    pub fn new(theme: Theme, min_size: Option<LogicalSize<f64>>) -> Self {
        Self {
            shape: Shape::default(),
            changing_shape: false,
            fills: None,
            before: None,
            in_hand: false,
            min_size,
            scale_factor: 1.0,
            theme,
            modifiers: Modifiers::empty(),
            cursor: CursorIcon::Default,
            cursor_hidden: false,
            cursor_inside: false,
            cursor_at: None,
            held: 0,
            wheel: Wheel::default(),
            ime: ImeState::Disabled,
            ime_allowed: false,
            active: false,
            has_keys: false,
            redraw_requested: false,
        }
    }

    pub fn has_focus(&self) -> bool {
        self.active && self.has_keys
    }

    /// Shows or hides the pointer for all of the program; it is only ever
    /// hidden over the content of a window that asks for it.
    pub fn show_cursor(&self) {
        thread_local! {
            static HIDDEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        }
        let hidden = self.cursor_hidden && self.cursor_inside;
        if HIDDEN.replace(hidden) != hidden {
            // SAFETY: takes a number. Windows counts the calls, so there is
            // one for each change.
            unsafe { ShowCursor((!hidden).into()) };
        }
    }
}

impl Shape {
    pub fn style(self) -> WINDOW_STYLE {
        let mut style = WS_CLIPSIBLINGS | WS_CLIPCHILDREN;
        if !self.fills_screen {
            style |= WS_OVERLAPPEDWINDOW;
        }
        if self.visible {
            style |= WS_VISIBLE;
        }
        if self.maximized {
            style |= WS_MAXIMIZE;
        }
        style
    }

    pub const EX_STYLE: WINDOW_EX_STYLE = WS_EX_WINDOWEDGE | WS_EX_APPWINDOW;
}

/// Changes how the window shows, on the screen too. The state may not be
/// locked: Windows sends messages meanwhile that need it.
pub(crate) fn reshape(state: &Mutex<WindowState>, window: HWND, change: impl FnOnce(&mut Shape)) {
    let (before, shape) = {
        let mut state = lock(state);
        let before = state.shape;
        change(&mut state.shape);
        (before, state.shape)
    };
    if shape == before {
        return;
    }
    // SAFETY: a window of this thread, and numbers.
    unsafe {
        if shape.visible {
            ShowWindow(window, SW_SHOW);
        }
        if shape.maximized || before.maximized {
            let show = if shape.maximized {
                SW_MAXIMIZE
            } else {
                SW_RESTORE
            };
            ShowWindow(window, show);
        }
        if !shape.visible {
            ShowWindow(window, SW_HIDE);
        }

        lock(state).changing_shape = true;
        // A minimized window whose style does not say so cannot be brought
        // back.
        if IsIconic(window) == 0 {
            SetWindowLongW(window, GWL_STYLE, shape.style() as i32);
        }
        let mut flags = SWP_NOZORDER | SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED;
        // One that fills the screen comes forward, or the taskbar would stay
        // in front of it.
        if !shape.fills_screen {
            flags |= SWP_NOACTIVATE;
        }
        SetWindowPos(window, 0, 0, 0, 0, 0, flags);
        lock(state).changing_shape = false;
    }
}

/// The whole window around content at `content`. Its top edge is the
/// content's own; see `WM_NCCALCSIZE`.
pub(crate) fn frame_around(window: HWND, content: RECT) -> RECT {
    let mut frame = content;
    // SAFETY: a rectangle to change, and numbers.
    unsafe {
        let style = GetWindowLongW(window, GWL_STYLE) as u32;
        let ex_style = GetWindowLongW(window, GWL_EXSTYLE) as u32;
        let dpi = GetDpiForWindow(window);
        if AdjustWindowRectExForDpi(&mut frame, style, 0, ex_style, dpi) == 0 {
            return content;
        }
        if style & WS_CAPTION == WS_CAPTION {
            frame.top = content.top;
        }
    }
    frame
}

/// The size of the whole window for content of this size.
pub(crate) fn outer_size(window: HWND, inner: PhysicalSize<u32>) -> (i32, i32) {
    let content = RECT {
        left: 0,
        top: 0,
        right: inner.width as i32,
        bottom: inner.height as i32,
    };
    let frame = frame_around(window, content);
    (frame.right - frame.left, frame.bottom - frame.top)
}
