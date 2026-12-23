//! A window, and what the application asks of it.

use std::io;
use std::num::NonZeroIsize;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::{cell::Cell, mem, ptr};

pub use cursor_icon::CursorIcon;
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, Win32WindowHandle, WindowHandle,
};
use windows_sys::Win32::Foundation::{BOOL, HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::{RDW_INTERNALPAINT, RedrawWindow};
use windows_sys::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetActiveWindow, INPUT, INPUT_MOUSE, SendInput,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, CreateWindowExW, FLASHW_ALL, FLASHW_STOP,
    FLASHW_TIMERNOFG, FLASHWINFO, FlashWindowEx, GetClientRect, GetForegroundWindow,
    GetWindowPlacement, GetWindowRect, IDC_APPSTARTING, IDC_ARROW, IDC_CROSS, IDC_HAND, IDC_HELP,
    IDC_IBEAM, IDC_NO, IDC_SIZEALL, IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE, IDC_WAIT,
    IsIconic, LoadCursorW, PostMessageW, RegisterClassExW, SW_RESTORE, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SetCursor, SetForegroundWindow, SetWindowPlacement, SetWindowPos,
    SetWindowTextW, ShowWindow, WINDOWPLACEMENT, WNDCLASSEXW,
};
use windows_sys::core::{GUID, HRESULT, PCWSTR};

use crate::dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize};
use crate::ime::ImeContext;
use crate::keyboard::Keys;
use crate::messages::{self, WindowData};
use crate::runner::Runner;
use crate::state::{Shape, WindowState, lock, outer_size, reshape};
use crate::{monitor, theme, wide};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    Light,
    Dark,
}

/// Windows' number for a window, which no other has while it is there.
#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WindowId(pub(crate) HWND);

impl From<WindowId> for usize {
    fn from(id: WindowId) -> Self {
        id.0 as usize
    }
}

/// What a new window is like. It is made hidden.
#[derive(Debug, Clone)]
pub struct WindowAttributes {
    pub title: String,
    /// The size of the content.
    pub inner_size: LogicalSize<f64>,
    pub min_inner_size: Option<LogicalSize<f64>>,
    /// The top left corner. Windows chooses one if none is given.
    pub position: Option<PhysicalPosition<i32>>,
}

/// A window, gone when this is dropped. Only [`request_redraw`] and dropping
/// it work on every thread; everything else is for the loop's own.
///
/// [`request_redraw`]: Self::request_redraw
pub struct Window {
    handle: HWND,
    state: Arc<Mutex<WindowState>>,
}

impl Window {
    pub(crate) fn new(runner: &Rc<Runner>, attributes: &WindowAttributes) -> io::Result<Self> {
        let state = Arc::new(Mutex::new(WindowState::new(
            theme::system(),
            attributes.min_inner_size,
        )));
        let mut data = Some(Box::new(WindowData {
            state: state.clone(),
            runner: runner.clone(),
            keys: Keys::default(),
            depth: Cell::new(0),
            gone: Cell::new(false),
        }));
        let class = wide("Cove");
        let title = wide(&attributes.title);
        // SAFETY: the names outlive the calls, and so does the data, which
        // the window takes over as it is made.
        let handle = unsafe {
            let instance = GetModuleHandleW(ptr::null());
            // Refused for every window but the first, which is fine.
            RegisterClassExW(&WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(messages::procedure),
                hInstance: instance,
                lpszClassName: class.as_ptr(),
                ..mem::zeroed()
            });
            CreateWindowExW(
                Shape::EX_STYLE,
                class.as_ptr(),
                title.as_ptr(),
                Shape::default().style(),
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                0,
                0,
                instance,
                (&raw mut data).cast(),
            )
        };
        if handle == 0 {
            return Err(io::Error::last_os_error());
        }
        let window = Self { handle, state };
        ImeContext::allow(handle, false);
        let size = attributes.inner_size.to_physical(window.scale_factor());
        window.request_inner_size(size);
        if let Some(position) = attributes.position {
            window.set_outer_position(position);
        }
        Ok(window)
    }

    fn lock(&self) -> MutexGuard<'_, WindowState> {
        lock(&self.state)
    }

    fn reshape(&self, change: impl FnOnce(&mut Shape)) {
        reshape(&self.state, self.handle, change);
    }

    pub fn id(&self) -> WindowId {
        WindowId(self.handle)
    }

    pub fn set_title(&self, title: &str) {
        let title = wide(title);
        // SAFETY: the text outlives the call.
        unsafe { SetWindowTextW(self.handle, title.as_ptr()) };
    }

    /// How much larger than its smallest the window's screen shows things.
    pub fn scale_factor(&self) -> f64 {
        self.lock().scale_factor
    }

    /// Has the window drawn once Windows has nothing else to tell. Works from
    /// any thread, and while the window is being drawn.
    pub fn request_redraw(&self) {
        self.lock().redraw_requested = true;
        // SAFETY: takes numbers.
        unsafe { RedrawWindow(self.handle, ptr::null(), 0, RDW_INTERNALPAINT) };
    }

    pub fn set_visible(&self, visible: bool) {
        self.reshape(|shape| shape.visible = visible);
    }

    pub fn is_visible(&self) -> bool {
        self.lock().shape.visible
    }

    pub fn is_minimized(&self) -> bool {
        // SAFETY: takes a number.
        unsafe { IsIconic(self.handle) != 0 }
    }

    /// The top left corner. A minimized window has none.
    pub fn outer_position(&self) -> Option<PhysicalPosition<i32>> {
        if self.is_minimized() {
            return None;
        }
        // SAFETY: a rectangle to write.
        unsafe {
            let mut area: RECT = mem::zeroed();
            (GetWindowRect(self.handle, &mut area) != 0)
                .then_some(PhysicalPosition::new(area.left, area.top))
        }
    }

    pub fn set_outer_position(&self, position: PhysicalPosition<i32>) {
        self.reshape(|shape| shape.maximized = false);
        let flags = SWP_NOZORDER | SWP_NOSIZE | SWP_NOACTIVATE;
        // SAFETY: takes numbers.
        unsafe { SetWindowPos(self.handle, 0, position.x, position.y, 0, 0, flags) };
    }

    /// The size of the content. A minimized window has none.
    pub fn inner_size(&self) -> PhysicalSize<u32> {
        // SAFETY: a rectangle to write, which starts at zero.
        unsafe {
            let mut content: RECT = mem::zeroed();
            GetClientRect(self.handle, &mut content);
            PhysicalSize::new(content.right as u32, content.bottom as u32)
        }
    }

    pub fn request_inner_size(&self, size: PhysicalSize<u32>) {
        self.reshape(|shape| shape.maximized = false);
        let (width, height) = outer_size(self.handle, size);
        let flags = SWP_NOZORDER | SWP_NOMOVE | SWP_NOACTIVATE;
        // SAFETY: takes numbers.
        unsafe { SetWindowPos(self.handle, 0, 0, 0, width, height, flags) };
    }

    pub fn set_min_inner_size(&self, size: Option<LogicalSize<f64>>) {
        let shape = {
            let mut state = self.lock();
            state.min_size = size;
            state.shape
        };
        // Windows looks at it again only as the size is set. One that the
        // screen gives the window stays.
        if !shape.maximized && !shape.fills_screen && !self.is_minimized() {
            self.request_inner_size(self.inner_size());
        }
    }

    /// The size of the screen the window is on.
    pub fn monitor_size(&self) -> Option<PhysicalSize<u32>> {
        let area = monitor::area(monitor::of(self.handle))?;
        Some(PhysicalSize::new(
            (area.right - area.left) as u32,
            (area.bottom - area.top) as u32,
        ))
    }

    pub fn fills_screen(&self) -> bool {
        self.lock().shape.fills_screen
    }

    /// Has the window fill the screen it is on, or be as it was before.
    pub fn set_fills_screen(&self, fills: bool) {
        if fills == self.fills_screen() {
            return;
        }
        let window = self.handle;
        let screen = monitor::of(window);
        self.lock().fills = fills.then_some(screen);
        self.reshape(|shape| shape.fills_screen = fills);
        mark_fills_screen(window, fills);
        // SAFETY: a record that says its own size, and numbers.
        unsafe {
            if fills {
                let mut before = WINDOWPLACEMENT {
                    length: size_of::<WINDOWPLACEMENT>() as u32,
                    ..mem::zeroed()
                };
                if GetWindowPlacement(window, &mut before) != 0 {
                    self.lock().before = Some(before);
                }
                if let Some(area) = monitor::area(screen) {
                    let (width, height) = (area.right - area.left, area.bottom - area.top);
                    SetWindowPos(window, 0, area.left, area.top, width, height, SWP_NOZORDER);
                }
            } else {
                let before = self.lock().before.take();
                if let Some(before) = before {
                    SetWindowPlacement(window, &before);
                }
            }
        }
    }

    /// Brings the window forward, out of the taskbar if it is there, and
    /// gives it the keys.
    pub fn focus_window(&self) {
        if !self.is_visible() {
            return;
        }
        // SAFETY: takes numbers, and a record of a mouse that does nothing.
        unsafe {
            if self.is_minimized() {
                ShowWindow(self.handle, SW_RESTORE);
            }
            if GetForegroundWindow() != self.handle {
                // Windows lets a program come forward that had the last
                // word from the mouse or the keys. Any key would do
                // something, here or in the program in front.
                let nothing = INPUT {
                    r#type: INPUT_MOUSE,
                    ..mem::zeroed()
                };
                SendInput(1, &nothing, size_of::<INPUT>() as i32);
                SetForegroundWindow(self.handle);
            }
        }
    }

    /// Flashes the window and its button on the taskbar until it is used, or
    /// stops that.
    pub fn request_user_attention(&self, wanted: bool) {
        // SAFETY: a record that says its own size.
        unsafe {
            if GetActiveWindow() == self.handle {
                return;
            }
            FlashWindowEx(&FLASHWINFO {
                cbSize: size_of::<FLASHWINFO>() as u32,
                hwnd: self.handle,
                dwFlags: if wanted {
                    FLASHW_ALL | FLASHW_TIMERNOFG
                } else {
                    FLASHW_STOP
                },
                uCount: if wanted { u32::MAX } else { 0 },
                dwTimeout: 0,
            });
        }
    }

    /// What Windows was set to when the application last heard.
    pub fn system_theme(&self) -> Theme {
        self.lock().theme
    }

    /// Draws what Windows draws of the window light or dark, or as Windows is
    /// set to.
    pub fn set_theme(&self, theme: Option<Theme>) {
        theme::set_frame(self.handle, theme.unwrap_or_else(|| self.system_theme()));
    }

    pub fn set_cursor(&self, cursor: CursorIcon) {
        let cursor = shown_cursor(cursor);
        let ours = {
            let mut state = self.lock();
            state.cursor = cursor;
            // Over another window it is not this one's to change. Windows
            // asks again as the pointer comes back.
            state.cursor_inside || state.held > 0
        };
        if ours {
            // SAFETY: one of Windows' own cursors.
            unsafe { SetCursor(LoadCursorW(0, cursor_name(cursor))) };
        }
    }

    pub fn set_cursor_visible(&self, visible: bool) {
        let mut state = self.lock();
        state.cursor_hidden = !visible;
        state.show_cursor();
    }

    /// Whether text can be composed in the window. Where it cannot, each key
    /// is a key, for shortcuts.
    pub fn set_ime_allowed(&self, allowed: bool) {
        self.lock().ime_allowed = allowed;
        ImeContext::allow(self.handle, allowed);
    }

    /// Where the caret is, for Windows' list of suggestions to keep clear of.
    pub fn set_ime_cursor_area(&self, at: LogicalPosition<f64>, size: LogicalSize<f64>) {
        let scale = self.scale_factor();
        let at = at.to_physical::<i32>(scale);
        let size = size.to_physical::<i32>(scale);
        ImeContext::of(self.handle).keep_clear(RECT {
            left: at.x,
            top: at.y,
            right: at.x + size.width,
            bottom: at.y + size.height,
        });
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: a number for a window, whose own thread does the rest.
        unsafe { PostMessageW(self.handle, messages::DESTROY, 0, 0) };
    }
}

impl HasWindowHandle for Window {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let handle = NonZeroIsize::new(self.handle).ok_or(HandleError::Unavailable)?;
        // SAFETY: there is a window for as long as this lives.
        Ok(unsafe { WindowHandle::borrow_raw(Win32WindowHandle::new(handle).into()) })
    }
}

impl HasDisplayHandle for Window {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}

/// The cursor Cove shows for the one a widget asks for: the standard arrow
/// where a widget asks for a pointing hand; the open and closed hands are
/// for panning. Links in a PDF ask for the alias cursor, which no widget
/// uses, to get the hand.
fn shown_cursor(cursor: CursorIcon) -> CursorIcon {
    match cursor {
        CursorIcon::Pointer => CursorIcon::Default,
        CursorIcon::Alias => CursorIcon::Pointer,
        cursor => cursor,
    }
}

/// Windows' name for a cursor, or the arrow where it has none.
pub(crate) fn cursor_name(cursor: CursorIcon) -> PCWSTR {
    match cursor {
        CursorIcon::Pointer => IDC_HAND,
        CursorIcon::Crosshair => IDC_CROSS,
        CursorIcon::Text => IDC_IBEAM,
        CursorIcon::NotAllowed | CursorIcon::NoDrop => IDC_NO,
        CursorIcon::Grab | CursorIcon::Grabbing | CursorIcon::Move | CursorIcon::AllScroll => {
            IDC_SIZEALL
        }
        CursorIcon::EwResize | CursorIcon::ColResize => IDC_SIZEWE,
        CursorIcon::NsResize | CursorIcon::RowResize => IDC_SIZENS,
        CursorIcon::NeswResize => IDC_SIZENESW,
        CursorIcon::NwseResize => IDC_SIZENWSE,
        CursorIcon::Wait => IDC_WAIT,
        CursorIcon::Progress => IDC_APPSTARTING,
        CursorIcon::Help => IDC_HELP,
        _ => IDC_ARROW,
    }
}

/// The part of the taskbar's `ITaskbarList2` in use.
#[repr(C)]
struct TaskbarCalls {
    query_interface: usize,
    add_ref: usize,
    release: usize,
    start: unsafe extern "system" fn(*mut Taskbar) -> HRESULT,
    /// Four that show, hide and choose a window's button.
    buttons: [usize; 4],
    mark_fills_screen: unsafe extern "system" fn(*mut Taskbar, HWND, BOOL) -> HRESULT,
}

#[repr(C)]
struct Taskbar {
    calls: *const TaskbarCalls,
}

/// Tells the taskbar that the window fills the screen, so that it goes behind
/// it. Left to itself it guesses, and can stay in front.
fn mark_fills_screen(window: HWND, fills: bool) {
    const TASKBAR: GUID = GUID::from_u128(0x56fdf344_fd6d_11d0_958a_006097c9a090);
    const CALLS: GUID = GUID::from_u128(0x602d4995_b13a_429b_a66e_1935e44f4317);
    thread_local! {
        static OPENED: Cell<*mut Taskbar> = const { Cell::new(ptr::null_mut()) };
    }
    // SAFETY: the object is of the kind asked for, used on the thread that
    // made it, and kept for as long as the program runs.
    unsafe {
        let mut taskbar = OPENED.get();
        if taskbar.is_null() {
            CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED as u32);
            let made = CoCreateInstance(
                &TASKBAR,
                ptr::null_mut(),
                CLSCTX_INPROC_SERVER,
                &CALLS,
                (&raw mut taskbar).cast(),
            );
            if made < 0 || ((*(*taskbar).calls).start)(taskbar) < 0 {
                return;
            }
            OPENED.set(taskbar);
        }
        ((*(*taskbar).calls).mark_fills_screen)(taskbar, window, fills.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_get_the_pointing_hand() {
        assert_eq!(shown_cursor(CursorIcon::Alias), CursorIcon::Pointer);
    }

    #[test]
    fn widgets_keep_the_arrow() {
        assert_eq!(shown_cursor(CursorIcon::Pointer), CursorIcon::Default);
    }

    #[test]
    fn other_cursors_show_as_they_are() {
        for icon in [
            CursorIcon::Text,
            CursorIcon::Grab,
            CursorIcon::Grabbing,
            CursorIcon::Default,
        ] {
            assert_eq!(shown_cursor(icon), icon);
        }
    }
}
