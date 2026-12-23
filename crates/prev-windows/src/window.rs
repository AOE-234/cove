//! A window whose own content runs up behind the title bar: which parts
//! move it, and its Menu, Minimize, Maximize and Close buttons, which the
//! app draws and Windows works.

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, Win32WindowHandle, WindowHandle,
};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::num::NonZeroIsize;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_CLOAKED, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DwmGetWindowAttribute, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{RDW_INTERNALPAINT, RedrawWindow, ScreenToClient};
use windows::Win32::System::LibraryLoader::GetProcAddress;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent, VK_DOWN, VK_F10,
    VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCSTR, w};

/// How wide each button is, in the window's own units.
pub const BUTTON_WIDTH: f32 = 46.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Menu,
    Minimize,
    Maximize,
    Close,
}

/// How the buttons look now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Buttons {
    /// The one under the pointer.
    pub over: Option<Button>,
    /// The one held down.
    pub down: Option<Button>,
    /// Whether the window is the one in use.
    pub active: bool,
    pub maximized: bool,
    /// Whether the document has edits not yet written, marked on Close.
    pub edited: bool,
}

/// What the top of a window is made of, as last drawn.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Bar {
    /// Whether empty parts of it move the window.
    pub moves: bool,
    pub height: f32,
    /// Controls in it, which do not: left, top, width, height.
    pub controls: Vec<[f32; 4]>,
    /// Whether the window fills the screen. Only Menu is there then.
    pub fullscreen: bool,
}

struct State {
    bar: Bar,
    buttons: Buttons,
    /// The app keeps the window still while its toolbar is arranged.
    held: bool,
}

/// Opens the menu under the Menu button of a window, at a point in it.
type OpenMenu = fn(usize, (f64, f64));

thread_local! {
    static WINDOWS: RefCell<HashMap<isize, State>> = RefCell::new(HashMap::new());
    static OPEN_MENU: Cell<Option<OpenMenu>> = const { Cell::new(None) };
    static SETTINGS_CHANGED: Cell<Option<fn()>> = const { Cell::new(None) };
    static LATER: RefCell<VecDeque<Box<dyn FnOnce()>>> = const { RefCell::new(VecDeque::new()) };
}

const ID: usize = 0x434f_5645;
/// Tells a window of ours to run the next piece of work put off.
const RUN_LATER: u32 = WM_APP + 0x43;

/// What opens the menu, for every window.
pub fn on_menu(open: OpenMenu) {
    OPEN_MENU.set(Some(open));
}

/// Called when the accent colour, the keyboard or a desktop setting
/// changes.
pub fn on_settings(changed: fn()) {
    SETTINGS_CHANGED.set(Some(changed));
}

/// Takes over the title bar of a window made on this thread. More calls
/// for the same window do nothing.
pub fn take_over(window: usize) {
    let key = window as isize;
    if WINDOWS.with_borrow(|windows| windows.contains_key(&key)) {
        return;
    }
    let window = HWND(window as *mut _);
    // SAFETY: a live window of this thread; the procedure is taken off
    // again when the window goes.
    unsafe {
        if !SetWindowSubclass(window, Some(procedure), ID, 0).as_bool() {
            return;
        }
        let buttons = Buttons {
            active: GetForegroundWindow() == window,
            maximized: IsZoomed(window).as_bool(),
            ..Buttons::default()
        };
        WINDOWS.with_borrow_mut(|windows| {
            windows.insert(
                key,
                State {
                    bar: Bar::default(),
                    buttons,
                    held: false,
                },
            )
        });
        // Measure the frame again now that part of it is ours.
        let _ = SetWindowPos(
            window,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// The bar as it was just drawn.
pub fn set_bar(window: usize, bar: Bar) {
    WINDOWS.with_borrow_mut(|windows| {
        if let Some(state) = windows.get_mut(&(window as isize)) {
            state.bar = bar;
        }
    });
}

pub fn set_movable(window: usize, movable: bool) {
    WINDOWS.with_borrow_mut(|windows| {
        if let Some(state) = windows.get_mut(&(window as isize)) {
            state.held = !movable;
        }
    });
}

/// Runs `work` on this thread once it is done with what it is doing now.
/// A menu or box shown from inside the app's own event handling would keep
/// every window from being drawn while it is up.
pub fn later(window: usize, work: impl FnOnce() + 'static) {
    LATER.with_borrow_mut(|list| list.push_back(Box::new(work)));
    // SAFETY: posts a message of our own, without pointers.
    if unsafe {
        PostMessageW(
            Some(HWND(window as *mut _)),
            RUN_LATER,
            WPARAM(ID),
            LPARAM(0),
        )
    }
    .is_err()
    {
        LATER.with_borrow_mut(|list| list.pop_back());
    }
}

/// Marks the window as holding edits not yet written, or no longer.
pub fn set_edited(window: usize, edited: bool) {
    change(HWND(window as *mut _), |buttons| buttons.edited = edited);
}

pub fn buttons(window: usize) -> Buttons {
    WINDOWS.with_borrow(|windows| {
        windows
            .get(&(window as isize))
            .map(|state| state.buttons)
            .unwrap_or_default()
    })
}

fn change(window: HWND, change: impl FnOnce(&mut Buttons)) {
    let changed = WINDOWS.with_borrow_mut(|windows| {
        let Some(state) = windows.get_mut(&(window.0 as isize)) else {
            return false;
        };
        let before = state.buttons;
        change(&mut state.buttons);
        state.buttons != before
    });
    if changed {
        // SAFETY: a live window; asks for one drawing.
        let _ = unsafe { RedrawWindow(Some(window), None, None, RDW_INTERNALPAINT) };
    }
}

fn scale(window: HWND) -> f32 {
    // SAFETY: reads a number.
    unsafe { GetDpiForWindow(window).max(96) as f32 / 96. }
}

/// How far in from its edges a window is resized.
fn frame(window: HWND) -> i32 {
    // SAFETY: reads numbers.
    unsafe {
        let dpi = GetDpiForWindow(window).max(96);
        GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    }
}

/// What is at a point of a bar `width` wide: a button, something that moves
/// the window, or nothing of the bar's.
fn part(bar: &Bar, held: bool, width: f32, (x, y): (f32, f32)) -> Option<Result<Button, ()>> {
    if y >= bar.height || y < 0. {
        return None;
    }
    let from_right = ((width - x) / BUTTON_WIDTH).floor();
    let button = if x < BUTTON_WIDTH {
        Some(Button::Menu)
    } else if bar.fullscreen {
        None
    } else if from_right < 1. {
        Some(Button::Close)
    } else if from_right < 2. {
        Some(Button::Maximize)
    } else if from_right < 3. {
        Some(Button::Minimize)
    } else {
        None
    };
    if let Some(button) = button {
        return Some(Ok(button));
    }
    let inside = |&[left, top, w, h]: &[f32; 4]| {
        x >= left.floor() && x < (left + w).ceil() && y >= top.floor() && y < (top + h).ceil()
    };
    (bar.moves && !held && !bar.controls.iter().any(inside)).then_some(Err(()))
}

/// Windows' numbers for the buttons, so it offers Snap layouts over
/// Maximize and a screen reader names them.
fn code(button: Button) -> u32 {
    match button {
        Button::Menu => HTSYSMENU,
        Button::Minimize => HTMINBUTTON,
        Button::Maximize => HTMAXBUTTON,
        Button::Close => HTCLOSE,
    }
}

fn button_of(code: WPARAM) -> Option<Button> {
    [
        Button::Menu,
        Button::Minimize,
        Button::Maximize,
        Button::Close,
    ]
    .into_iter()
    .find(|button| self::code(*button) as usize == code.0)
}

unsafe fn hit(window: HWND, words: LPARAM) -> Option<u32> {
    let mut at = POINT {
        x: i32::from(words.0 as i16),
        y: i32::from((words.0 >> 16) as i16),
    };
    let mut area = RECT::default();
    // SAFETY: both are valid for the calls.
    unsafe {
        let _ = ScreenToClient(window, &mut at);
        GetClientRect(window, &mut area).ok()?;
    }
    let scale = scale(window);
    let point = (at.x as f32 / scale, at.y as f32 / scale);
    let part = WINDOWS.with_borrow(|windows| {
        let state = windows.get(&(window.0 as isize))?;
        part(&state.bar, state.held, area.right as f32 / scale, point)
    });
    // SAFETY: reads the window's style and size.
    let (resizes, zoomed) = unsafe {
        let style = GetWindowLongPtrW(window, GWL_STYLE) as u32;
        (
            style & WS_THICKFRAME.0 != 0 && style & WS_CAPTION.0 != 0,
            IsZoomed(window).as_bool(),
        )
    };
    // The top edge is under the bar, so it is told apart here. It resizes
    // over the buttons too, all but Maximize.
    let edge = frame(window);
    if resizes && !zoomed && at.y < edge && !matches!(part, Some(Ok(Button::Maximize))) {
        return Some(if at.x < edge {
            HTTOPLEFT
        } else if at.x >= area.right - edge {
            HTTOPRIGHT
        } else {
            HTTOP
        });
    }
    match part? {
        Ok(button) => Some(code(button)),
        Err(()) => Some(HTCAPTION),
    }
}

fn open_menu(window: HWND) {
    if let Some(open) = OPEN_MENU.get() {
        let height = WINDOWS.with_borrow(|windows| {
            windows
                .get(&(window.0 as isize))
                .map_or(0., |state| state.bar.height)
        });
        change(window, |buttons| buttons.down = Some(Button::Menu));
        open(window.0 as usize, (0., f64::from(height)));
        change(window, |buttons| buttons.down = None);
    }
}

thread_local! {
    /// Alt or F10 while it is held and nothing else has been pressed.
    static ALONE: Cell<usize> = const { Cell::new(0) };
}

/// Whether this message lets go of Alt or F10 pressed by itself, which is
/// how Windows' programs open their menu. Windows sees to that itself only
/// where a window has a menu of its own.
fn asks_for_menu(message: u32, first: WPARAM, second: LPARAM) -> bool {
    const HELD_ALREADY: isize = 1 << 30;
    let opens =
        OPEN_MENU.get().is_some() && [VK_MENU, VK_F10].iter().any(|key| first.0 == key.0.into());
    match message {
        WM_SYSKEYDOWN if opens && second.0 & HELD_ALREADY != 0 => {}
        // SAFETY: takes no pointers.
        WM_SYSKEYDOWN if opens && unsafe { GetKeyState(VK_SHIFT.0.into()) } >= 0 => {
            ALONE.set(first.0);
        }
        WM_KEYUP | WM_SYSKEYUP => return ALONE.replace(0) == first.0 && opens,
        WM_KEYDOWN | WM_SYSKEYDOWN | WM_KILLFOCUS | WM_LBUTTONDOWN | WM_RBUTTONDOWN
        | WM_MBUTTONDOWN | WM_XBUTTONDOWN | WM_NCLBUTTONDOWN | WM_NCRBUTTONDOWN | WM_MOUSEWHEEL
        | WM_MOUSEHWHEEL => ALONE.set(0),
        _ => {}
    }
    false
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    first: WPARAM,
    second: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: every call passes on what Windows gave for this window.
    unsafe {
        let default = || DefSubclassProc(window, message, first, second);
        if asks_for_menu(message, first, second) {
            let done = default();
            // The first item is chosen, as whoever opens it has their hands
            // on the keys.
            let down = WPARAM(VK_DOWN.0.into());
            let _ = PostMessageW(
                Some(window),
                WM_SYSCOMMAND,
                WPARAM(SC_KEYMENU as usize),
                LPARAM(0),
            );
            let _ = PostMessageW(Some(window), WM_KEYDOWN, down, LPARAM(0));
            return done;
        }
        match message {
            WM_NCHITTEST => {
                let found = default();
                if found.0 == HTCLIENT as isize
                    && let Some(code) = hit(window, second)
                {
                    return LRESULT(code as isize);
                }
                return found;
            }
            WM_NCMOUSEMOVE => {
                let over = button_of(first);
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE | TME_NONCLIENT,
                    hwndTrack: window,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut track);
                change(window, |buttons| buttons.over = over);
            }
            WM_NCMOUSELEAVE | WM_MOUSEMOVE | WM_MOUSELEAVE => {
                change(window, |buttons| {
                    (buttons.over, buttons.down) = (None, None)
                });
            }
            // Windows would draw and track its own old buttons.
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if button_of(first).is_some() => {
                let button = button_of(first);
                if button == Some(Button::Menu) {
                    open_menu(window);
                } else {
                    change(window, |buttons| buttons.down = button);
                }
                return LRESULT(0);
            }
            // Let go beside the button it was pressed on, it does nothing.
            WM_NCLBUTTONUP
                if button_of(first).is_some() || buttons(window.0 as usize).down.is_some() =>
            {
                let was = buttons(window.0 as usize).down;
                change(window, |buttons| buttons.down = None);
                let command = match button_of(first).filter(|button| Some(*button) == was) {
                    Some(Button::Minimize) => SC_MINIMIZE,
                    Some(Button::Maximize) if IsZoomed(window).as_bool() => SC_RESTORE,
                    Some(Button::Maximize) => SC_MAXIMIZE,
                    Some(Button::Close) => SC_CLOSE,
                    _ => return LRESULT(0),
                };
                let _ = PostMessageW(
                    Some(window),
                    WM_SYSCOMMAND,
                    WPARAM(command as usize),
                    second,
                );
                return LRESULT(0);
            }
            // From [`asks_for_menu`]. Alt-Space still asks for the system's
            // own menu, with a space as the letter.
            WM_SYSCOMMAND if first.0 & 0xfff0 == SC_KEYMENU as usize && second.0 == 0 => {
                open_menu(window);
                return LRESULT(0);
            }
            RUN_LATER if first.0 == ID => {
                if let Some(work) = LATER.with_borrow_mut(VecDeque::pop_front) {
                    work();
                }
                return LRESULT(0);
            }
            WM_QUERYENDSESSION => return LRESULT(crate::session::may_end(window).into()),
            WM_ENDSESSION if first.0 == 0 => crate::session::stays(),
            WM_NCACTIVATE => change(window, |buttons| buttons.active = first.0 != 0),
            WM_SIZE if first.0 != SIZE_MINIMIZED as usize => {
                change(window, |buttons| {
                    buttons.maximized = first.0 == SIZE_MAXIMIZED as usize
                });
            }
            WM_SETTINGCHANGE | WM_INPUTLANGCHANGE | WM_DWMCOLORIZATIONCOLORCHANGED => {
                if let Some(changed) = SETTINGS_CHANGED.get() {
                    changed();
                }
            }
            WM_NCDESTROY => {
                WINDOWS.with_borrow_mut(|windows| windows.remove(&(window.0 as isize)));
                let _ = RemoveWindowSubclass(window, Some(procedure), ID);
            }
            _ => {}
        }
        default()
    }
}

/// Colours what Windows still draws of the window: its edge, and the strip
/// it shows for a moment while the window grows.
pub fn paint(window: usize, [r, g, b]: [u8; 3], dark: bool) {
    let window = HWND(window as *mut _);
    let color = COLORREF(u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16);
    let dark = BOOL::from(dark);
    // SAFETY: each value is of the kind and size its attribute takes. The
    // colours are refused before Windows 11, which is fine.
    unsafe {
        let _ = DwmSetWindowAttribute(
            window,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const dark).cast(),
            size_of::<BOOL>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            window,
            DWMWA_CAPTION_COLOR,
            (&raw const color).cast(),
            size_of::<COLORREF>() as u32,
        );
        // The edge follows the theme, a little apart from the paper.
        let _ = if dark.as_bool() {
            DwmSetWindowAttribute(
                window,
                DWMWA_BORDER_COLOR,
                (&raw const color).cast(),
                size_of::<COLORREF>() as u32,
            )
        } else {
            Ok(())
        };
    }
    menus(dark.as_bool());
}

/// Makes this program's pop-up menus dark or light. Windows has the call
/// but gives it no name, only a number that has stayed since 2019; without
/// it the menus are light.
fn menus(dark: bool) {
    thread_local! {
        static NOW: Cell<Option<bool>> = const { Cell::new(None) };
    }
    if NOW.replace(Some(dark)) == Some(dark) {
        return;
    }
    type SetPreferredAppMode = unsafe extern "system" fn(i32) -> i32;
    type FlushMenuThemes = unsafe extern "system" fn();
    const FORCE_DARK: i32 = 2;
    const FORCE_LIGHT: i32 = 3;
    // SAFETY: the two numbers name these calls since Windows 10 1903, the
    // oldest Cove runs on.
    unsafe {
        let Ok(library) = crate::system_library(w!("uxtheme.dll")) else {
            return;
        };
        if let Some(set) = GetProcAddress(library, PCSTR(135 as *const u8)) {
            let set: SetPreferredAppMode = std::mem::transmute(set);
            set(if dark { FORCE_DARK } else { FORCE_LIGHT });
        }
        if let Some(flush) = GetProcAddress(library, PCSTR(136 as *const u8)) {
            let flush: FlushMenuThemes = std::mem::transmute(flush);
            flush();
        }
    }
}

/// How solid the whole window is, from 0 to 1.
pub fn set_opacity(window: usize, opacity: f64) {
    let window = HWND(window as *mut _);
    let level = (opacity.clamp(0., 1.) * 255.).round() as u8;
    // SAFETY: a live window; only its style and one number change.
    unsafe {
        let style = GetWindowLongPtrW(window, GWL_EXSTYLE);
        let layered = WS_EX_LAYERED.0 as isize;
        if level == 255 {
            if style & layered != 0 {
                SetWindowLongPtrW(window, GWL_EXSTYLE, style & !layered);
            }
            return;
        }
        if style & layered == 0 {
            SetWindowLongPtrW(window, GWL_EXSTYLE, style | layered);
        }
        let _ = SetLayeredWindowAttributes(window, COLORREF(0), level, LWA_ALPHA);
    }
}

/// Whether the window fills the screen, with no frame or buttons.
pub fn fills_screen(window: usize) -> bool {
    // SAFETY: reads the style of a live window.
    let style = unsafe { GetWindowLongPtrW(HWND(window as *mut _), GWL_STYLE) } as u32;
    style & WS_CAPTION.0 != WS_CAPTION.0
}

/// Whether Windows hides a window that calls itself visible: on another
/// desktop, or an app asleep.
pub(crate) fn is_cloaked(window: HWND) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: one number to write.
    let read = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
    };
    read.is_ok() && cloaked != 0
}

/// The window in use, when it is one of this program's.
pub fn in_use() -> Option<usize> {
    let mut process = 0;
    // SAFETY: reads which window is in front and whose it is.
    unsafe {
        let window = GetForegroundWindow();
        GetWindowThreadProcessId(window, Some(&mut process));
        (process == std::process::id()).then_some(window.0 as usize)
    }
}

/// The window in use, for a file box to belong to: the box opens over it, and
/// neither goes behind it nor leaves it open to clicks.
pub struct Owner(NonZeroIsize);

impl Owner {
    pub fn in_use() -> Option<Self> {
        NonZeroIsize::new(in_use()? as isize).map(Self)
    }

    /// The one behind all others, there before Cove has any of its own.
    pub fn desktop() -> Option<Self> {
        // SAFETY: takes nothing.
        NonZeroIsize::new(unsafe { GetDesktopWindow() }.0 as isize).map(Self)
    }
}

impl HasWindowHandle for Owner {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let window = Win32WindowHandle::new(self.0).into();
        // SAFETY: Windows refuses a number whose window has closed.
        Ok(unsafe { WindowHandle::borrow_raw(window) })
    }
}

impl HasDisplayHandle for Owner {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}

/// A window of this program, the one in use before any other.
pub fn own() -> Option<usize> {
    unsafe extern "system" fn found(window: HWND, answer: LPARAM) -> BOOL {
        let mut process = 0;
        // SAFETY: the system passes a live window, and the address given below.
        unsafe {
            GetWindowThreadProcessId(window, Some(&mut process));
            if process != std::process::id() || !IsWindowVisible(window).as_bool() {
                return true.into();
            }
            *(answer.0 as *mut usize) = window.0 as usize;
        }
        false.into()
    }
    in_use().or_else(|| {
        let mut answer = 0usize;
        // SAFETY: the answer outlives the call, which ends before it returns.
        let _ = unsafe { EnumWindows(Some(found), LPARAM((&raw mut answer) as isize)) };
        (answer != 0).then_some(answer)
    })
}

/// Brings a window forward, out of the taskbar if it is there.
pub fn bring_forward(window: usize) {
    let window = HWND(window as *mut _);
    // SAFETY: a live window.
    unsafe {
        if IsIconic(window).as_bool() {
            let _ = ShowWindow(window, SW_RESTORE);
        }
        let _ = SetForegroundWindow(window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_tells_buttons_controls_and_empty_paper_apart() {
        let bar = Bar {
            moves: true,
            height: 54.,
            controls: vec![[100., 10., 40., 34.]],
            fullscreen: false,
        };
        let at = |x, y| part(&bar, false, 1000., (x, y));
        assert_eq!(at(0., 0.), Some(Ok(Button::Menu)));
        assert_eq!(at(999., 0.), Some(Ok(Button::Close)));
        assert_eq!(at(953., 53.), Some(Ok(Button::Maximize)));
        assert_eq!(at(863., 20.), Some(Ok(Button::Minimize)));
        assert_eq!(at(500., 20.), Some(Err(())));
        assert_eq!(at(120., 20.), None);
        assert_eq!(at(500., 54.), None);
        // While the toolbar is arranged nothing moves, but the buttons work.
        assert_eq!(part(&bar, true, 1000., (500., 20.)), None);
        assert_eq!(
            part(&bar, true, 1000., (999., 20.)),
            Some(Ok(Button::Close))
        );
        // Filling the screen there is only Menu.
        let full = Bar {
            fullscreen: true,
            moves: false,
            ..bar
        };
        assert_eq!(part(&full, false, 1000., (0., 0.)), Some(Ok(Button::Menu)));
        assert_eq!(part(&full, false, 1000., (999., 0.)), None);
    }
}
