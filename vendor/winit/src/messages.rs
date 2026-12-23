//! What Windows tells a window, and what the application hears of it.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use std::{mem, ptr};

use iced_core::keyboard::Modifiers;
use iced_core::mouse::Button;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    HMONITOR, MONITOR_DEFAULTTONULL, MonitorFromRect, MonitorFromWindow, RDW_INTERNALPAINT,
    RedrawWindow, SC_SCREENSAVE, ScreenToClient,
};
use windows_sys::Win32::System::Ole::RevokeDragDrop;
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows_sys::Win32::System::SystemServices::{MK_CONTROL, MK_SHIFT};
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::Input::Ime::{GCS_COMPSTR, GCS_RESULTSTR, ISC_SHOWUICOMPOSITIONWINDOW};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
    VK_CONTROL,
};
use windows_sys::Win32::UI::Input::Pointer::{
    GetPointerDeviceRects, GetPointerFrameInfoHistory, GetPointerType, POINTER_FLAG_CANCELED,
    POINTER_FLAG_DOWN, POINTER_FLAG_INCONTACT, POINTER_FLAG_SECONDBUTTON, POINTER_FLAG_UP,
    POINTER_FLAG_UPDATE, POINTER_INFO, SkipPointerFrameMessages,
};
use windows_sys::Win32::UI::Shell::{
    ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_GETAUTOHIDEBAREX, ABM_GETSTATE, ABS_AUTOHIDE,
    APPBARDATA, SHAppBarMessage,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::dpi::{PhysicalPosition, PhysicalSize};
use crate::event::{Event, Ime, MouseScrollDelta, Touch, TouchPhase, WindowEvent};
use crate::ime::ImeContext;
use crate::keyboard::Keys;
use crate::layout;
use crate::platform::pinch;
use crate::runner::Runner;
use crate::state::{ImeState, WindowState, frame_around, lock, outer_size, reshape};
use crate::wheel::{Meaning, Turn, lines};
use crate::window::{WindowId, cursor_name};
use crate::{monitor, theme};

/// Asks a window to close itself, which only its own thread can do.
pub(crate) const DESTROY: u32 = WM_USER;

/// What a window's procedure works with, for as long as there is a window.
pub(crate) struct WindowData {
    pub state: Arc<Mutex<WindowState>>,
    pub runner: Rc<Runner>,
    pub keys: Keys,
    /// Calls of the procedure under way, one within another.
    pub depth: Cell<u32>,
    /// Whether Windows has let go of the window.
    pub gone: Cell<bool>,
}

impl WindowData {
    fn lock(&self) -> MutexGuard<'_, WindowState> {
        lock(&self.state)
    }
}

/// The procedure of every window. `CreateWindowExW` is given an
/// `Option<Box<WindowData>>`, taken as soon as there is a window.
pub(crate) unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: the window's own number is its data from its first message but
    // one until the last call of this ends, or zero.
    unsafe {
        let data = GetWindowLongPtrW(window, GWLP_USERDATA) as *const WindowData;
        let Some(now) = data.as_ref() else {
            if message == WM_NCCREATE {
                let about = &*(lparam as *const CREATESTRUCTW);
                let given = &mut *(about.lpCreateParams as *mut Option<Box<WindowData>>);
                if let Some(data) = given.take() {
                    data.lock().scale_factor = scale_of(GetDpiForWindow(window));
                    SetWindowLongPtrW(window, GWLP_USERDATA, Box::into_raw(data) as isize);
                }
            }
            return DefWindowProcW(window, message, wparam, lparam);
        };

        now.depth.set(now.depth.get() + 1);
        let answer = now
            .runner
            .catch(|| answer(window, message, wparam, lparam, now))
            .unwrap_or(Some(-1));
        let answer = answer.unwrap_or_else(|| DefWindowProcW(window, message, wparam, lparam));
        now.depth.set(now.depth.get() - 1);
        if now.gone.get() && now.depth.get() == 0 {
            drop(Box::from_raw(data.cast_mut()));
        }
        answer
    }
}

fn scale_of(dpi: u32) -> f64 {
    f64::from(dpi.max(96)) / 96.0
}

fn low(word: usize) -> u16 {
    word as u16
}

fn high(word: usize) -> u16 {
    (word >> 16) as u16
}

/// Two numbers that may be below zero, as the mouse messages carry a point.
fn point(lparam: LPARAM) -> (i32, i32) {
    (
        i32::from(low(lparam as usize) as i16),
        i32::from(high(lparam as usize) as i16),
    )
}

/// What the procedure gives back, or nothing for what Windows itself does
/// with the message.
///
/// # Safety
/// The message is one Windows sent this window, with what it came with. The
/// state is unlocked before anything that can lead to another message.
unsafe fn answer(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    data: &WindowData,
) -> Option<LRESULT> {
    let send = |event| {
        data.runner.send(Event::WindowEvent {
            window_id: WindowId(window),
            event,
        });
    };
    // SAFETY: as above, for all of it.
    unsafe {
        match message {
            // The content runs up behind the title bar to the window's top
            // edge. Windows still keeps the other three edges, the shadow and
            // the round corners. `frame_around` sizes windows to match.
            WM_NCCALCSIZE => {
                if GetWindowLongW(window, GWL_STYLE) as u32 & WS_CAPTION != WS_CAPTION {
                    return None;
                }
                // Either way the message comes, its first rectangle is the
                // window.
                let area = &mut *(lparam as *mut RECT);
                let top = area.top;
                let answer = DefWindowProcW(window, message, wparam, lparam);
                area.top = top;
                if IsZoomed(window) != 0 {
                    // It reaches past the screen by the width of its frame.
                    let dpi = GetDpiForWindow(window);
                    area.top += GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi)
                        + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
                    leave_room_for_taskbar(window, area);
                }
                Some(answer)
            }
            WM_ENTERSIZEMOVE | WM_EXITSIZEMOVE => {
                data.lock().in_hand = message == WM_ENTERSIZEMOVE;
                Some(0)
            }
            WM_NCLBUTTONDOWN if wparam == HTCAPTION as usize => {
                // Windows waits half a second here to see whether the window
                // is being dragged, unless the mouse moves. It never passes
                // this move on.
                PostMessageW(window, WM_MOUSEMOVE, 0, 0);
                None
            }
            WM_GETMINMAXINFO => {
                let state = data.lock();
                let least = state
                    .min_size
                    .map(|size| size.to_physical::<u32>(state.scale_factor));
                drop(state);
                if let Some(least) = least {
                    let (x, y) = outer_size(window, least);
                    (*(lparam as *mut MINMAXINFO)).ptMinTrackSize = POINT { x, y };
                }
                Some(0)
            }
            WM_WINDOWPOSCHANGING => {
                stay_on_one_screen(window, &mut *(lparam as *mut WINDOWPOS), data);
                Some(0)
            }
            // `WM_MOVE` tells where the content is instead.
            WM_WINDOWPOSCHANGED => {
                let about = &*(lparam as *const WINDOWPOS);
                // Windows puts a minimized window far off the desktop.
                if about.flags & SWP_NOMOVE == 0 && IsIconic(window) == 0 {
                    send(WindowEvent::Moved(PhysicalPosition::new(about.x, about.y)));
                }
                // Windows sends `WM_SIZE` from here.
                None
            }
            WM_SIZE => {
                let mut state = data.lock();
                if !state.changing_shape {
                    state.shape.maximized = wparam == SIZE_MAXIMIZED as usize;
                }
                drop(state);
                // A minimized window has no content, and is back at the size
                // it had when it returns.
                if wparam != SIZE_MINIMIZED as usize {
                    let (width, height) = (low(lparam as usize), high(lparam as usize));
                    send(WindowEvent::Resized(PhysicalSize::new(
                        width.into(),
                        height.into(),
                    )));
                }
                Some(0)
            }
            WM_DPICHANGED => {
                rescaled(window, wparam, &*(lparam as *const RECT), data);
                Some(0)
            }

            WM_PAINT => {
                // Windows may ask in the middle of an event, where nothing can
                // be drawn: once more afterwards.
                let busy = data.runner.is_busy();
                data.lock().redraw_requested = busy;
                if !busy {
                    send(WindowEvent::RedrawRequested);
                }
                // This ends the message, and with it a drawing asked for
                // meanwhile, which is asked for again.
                let answer = DefWindowProcW(window, message, wparam, lparam);
                if mem::take(&mut data.lock().redraw_requested) {
                    RedrawWindow(window, ptr::null(), 0, RDW_INTERNALPAINT);
                }
                Some(answer)
            }
            WM_SETTINGCHANGE => {
                let now = theme::system();
                if mem::replace(&mut data.lock().theme, now) != now {
                    send(WindowEvent::ThemeChanged(now));
                }
                None
            }
            // No screen saver over a window that fills the screen. The last
            // four bits are Windows' own.
            WM_SYSCOMMAND if wparam & 0xfff0 == SC_SCREENSAVE as usize => {
                data.lock().shape.fills_screen.then_some(0)
            }

            WM_CLOSE => {
                send(WindowEvent::CloseRequested);
                Some(0)
            }
            DESTROY => {
                DestroyWindow(window);
                Some(0)
            }
            WM_DESTROY => {
                // Cove's own, if the window took drags.
                RevokeDragDrop(window);
                Some(0)
            }
            WM_NCDESTROY => {
                SetWindowLongPtrW(window, GWLP_USERDATA, 0);
                data.gone.set(true);
                // Windows lets go of what it kept for the window.
                None
            }

            WM_NCACTIVATE => {
                focus(data, &send, |state| state.active = wparam != 0);
                None
            }
            WM_SETFOCUS | WM_KILLFOCUS => {
                focus(data, &send, |state| state.has_keys = message == WM_SETFOCUS);
                Some(0)
            }
            WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP | WM_CHAR | WM_SYSCHAR
            | WM_DEADCHAR | WM_SYSDEADCHAR => {
                let is_key = matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP);
                if is_key {
                    update_modifiers(data, &send);
                }
                let events = data.keys.take(window, message, wparam, lparam);
                let ours = is_key || events.is_some();
                for event in events.unwrap_or_default() {
                    send(WindowEvent::KeyboardInput(event));
                }
                // Alt-F4 and Alt-Space are Windows' own.
                (ours && message != WM_SYSKEYDOWN).then_some(0)
            }
            WM_INPUTLANGCHANGE => {
                layout::learn();
                None
            }
            // Windows beeps at Alt with a letter that opens no menu.
            WM_MENUCHAR => Some((MNC_CLOSE << 16) as isize),

            WM_IME_STARTCOMPOSITION | WM_IME_COMPOSITION | WM_IME_ENDCOMPOSITION => {
                compose(window, message, lparam as u32, data, &send);
                // The application shows the text being composed itself.
                (message == WM_IME_COMPOSITION).then_some(0)
            }
            WM_IME_SETCONTEXT => {
                let shown = lparam & !(ISC_SHOWUICOMPOSITIONWINDOW as isize);
                Some(DefWindowProcW(window, message, wparam, shown))
            }

            WM_MOUSEMOVE => {
                moved(window, point(lparam), data, &send);
                Some(0)
            }
            WM_MOUSELEAVE => {
                let mut state = data.lock();
                state.cursor_inside = false;
                state.show_cursor();
                drop(state);
                send(WindowEvent::CursorLeft);
                Some(0)
            }
            WM_SETCURSOR if u32::from(low(lparam as usize)) == HTCLIENT => {
                let cursor = data.lock().cursor;
                SetCursor(LoadCursorW(0, cursor_name(cursor)));
                Some(0)
            }
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                update_modifiers(data, &send);
                turned(message == WM_MOUSEHWHEEL, wparam, lparam, data, &send);
                Some(0)
            }
            WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MBUTTONDOWN
            | WM_MBUTTONUP | WM_XBUTTONDOWN | WM_XBUTTONUP => {
                let button = match message {
                    WM_LBUTTONDOWN | WM_LBUTTONUP => Button::Left,
                    WM_RBUTTONDOWN | WM_RBUTTONUP => Button::Right,
                    WM_MBUTTONDOWN | WM_MBUTTONUP => Button::Middle,
                    _ if high(wparam) == XBUTTON1 => Button::Back,
                    _ => Button::Forward,
                };
                let pressed = matches!(
                    message,
                    WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN
                );
                hold_mouse(window, pressed, data);
                update_modifiers(data, &send);
                send(WindowEvent::MouseInput { pressed, button });
                Some(0)
            }
            WM_CAPTURECHANGED => {
                // Told too when the window takes the mouse it already has.
                if lparam != window {
                    data.lock().held = 0;
                }
                Some(0)
            }
            WM_POINTERDOWN
            | WM_POINTERUPDATE
            | WM_POINTERUP
            | WM_POINTERLEAVE
            | WM_POINTERCAPTURECHANGED => {
                let id = u32::from(low(wparam));
                let mut kind = 0;
                if GetPointerType(id, &mut kind) == 0 || !matches!(kind, PT_TOUCH | PT_PEN) {
                    return None;
                }
                match message {
                    // One that is down goes on past the window's edge.
                    WM_POINTERLEAVE
                        if kind == PT_TOUCH
                            || u32::from(high(wparam)) & POINTER_FLAG_INCONTACT != 0 => {}
                    WM_POINTERLEAVE | WM_POINTERCAPTURECHANGED => {
                        send(WindowEvent::Touch(Touch {
                            id: id.into(),
                            phase: TouchPhase::Cancelled,
                            location: PhysicalPosition::default(),
                            at: Instant::now(),
                            pen: (kind == PT_PEN).then_some(Button::Left),
                        }));
                    }
                    _ => touched(window, id, kind == PT_PEN, &send),
                }
                Some(0)
            }
            _ => None,
        }
    }
}

/// A maximized window that covers all of the screen keeps a taskbar that
/// hides itself from ever coming up: two pixels along its edge stay free, as
/// in Windows' own programs.
fn leave_room_for_taskbar(window: HWND, area: &mut RECT) {
    const ROOM: i32 = 2;
    // SAFETY: records of numbers that say their own size.
    unsafe {
        let mut about = APPBARDATA {
            cbSize: size_of::<APPBARDATA>() as u32,
            ..mem::zeroed()
        };
        if SHAppBarMessage(ABM_GETSTATE, &mut about) as u32 & ABS_AUTOHIDE == 0 {
            return;
        }
        let Some(screen) = monitor::area(monitor::of(window)) else {
            return;
        };
        for edge in [ABE_LEFT, ABE_TOP, ABE_RIGHT, ABE_BOTTOM] {
            let mut bar = APPBARDATA {
                uEdge: edge,
                rc: screen,
                ..about
            };
            if SHAppBarMessage(ABM_GETAUTOHIDEBAREX, &mut bar) != 0 {
                match edge {
                    ABE_LEFT => area.left += ROOM,
                    ABE_TOP => area.top += ROOM,
                    ABE_RIGHT => area.right -= ROOM,
                    _ => area.bottom -= ROOM,
                }
            }
        }
    }
}

/// A window that fills the screen and is moved to another, by Windows' keys
/// for that, fills that one.
fn stay_on_one_screen(window: HWND, next: &mut WINDOWPOS, data: &WindowData) {
    let Some(filled) = data.lock().fills else {
        return;
    };
    let (moves, sizes) = (next.flags & SWP_NOMOVE == 0, next.flags & SWP_NOSIZE == 0);
    if !moves && !sizes {
        return;
    }
    // SAFETY: a rectangle to write, and numbers.
    unsafe {
        let mut now: RECT = mem::zeroed();
        if GetWindowRect(window, &mut now) == 0 {
            return;
        }
        let (left, top) = if moves {
            (next.x, next.y)
        } else {
            (now.left, now.top)
        };
        let (width, height) = if sizes {
            (next.cx, next.cy)
        } else {
            (now.right - now.left, now.bottom - now.top)
        };
        let area = RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        };
        let screen: HMONITOR = MonitorFromRect(&area, MONITOR_DEFAULTTONULL);
        if screen == 0 || screen == filled {
            return;
        }
        if let Some(area) = monitor::area(screen) {
            (next.x, next.y) = (area.left, area.top);
            (next.cx, next.cy) = (area.right - area.left, area.bottom - area.top);
        }
        data.lock().fills = Some(screen);
    }
}

/// The window is on a screen of another scale, and gets the size there that
/// looks the same.
fn rescaled(window: HWND, wparam: WPARAM, suggested: &RECT, data: &WindowData) {
    let scale_factor = scale_of(u32::from(low(wparam)));
    let mut state = data.lock();
    let before = mem::replace(&mut state.scale_factor, scale_factor);
    if scale_factor == before {
        return;
    }
    // One that is maximized or fills the screen has its size from the screen,
    // and the size it goes back to is Windows' to change.
    let resizes = !state.shape.maximized && !state.shape.fills_screen;
    let in_hand = state.in_hand;
    drop(state);

    // SAFETY: rectangles and points to write, and numbers.
    unsafe {
        let mut content: RECT = mem::zeroed();
        GetClientRect(window, &mut content);
        let size = PhysicalSize::new(content.right as u32, content.bottom as u32);
        let new_size = if resizes {
            size.to_logical::<f64>(before).to_physical(scale_factor)
        } else {
            size
        };
        data.runner.send(Event::WindowEvent {
            window_id: WindowId(window),
            event: WindowEvent::ScaleFactorChanged(scale_factor),
        });
        if new_size != size {
            reshape(&data.state, window, |shape| shape.maximized = false);
        }

        // The place Windows suggests for the whole window, with the frame
        // taken off it and put around the content again at its new size.
        let around = frame_around(window, *suggested);
        let left = 2 * suggested.left - around.left;
        let top = 2 * suggested.top - around.top;
        let mut area = frame_around(
            window,
            RECT {
                left,
                top,
                right: left + new_size.width as i32,
                bottom: top + new_size.height as i32,
            },
        );

        // The pointer stays at the same part of the title bar it drags.
        if in_hand {
            let mut pointer: POINT = mem::zeroed();
            GetCursorPos(&mut pointer);
            let part = f64::from(pointer.x - suggested.left)
                / f64::from((suggested.right - suggested.left).max(1));
            let along = (part * f64::from(area.right - area.left)) as i32;
            let by = pointer.x - along - area.left;
            area.left += by;
            area.right += by;
        }

        onto_screen(MonitorFromWindow(window, MONITOR_DEFAULTTONULL), &mut area);
        SetWindowPos(
            window,
            0,
            area.left,
            area.top,
            area.right - area.left,
            area.bottom - area.top,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// Moves `area` until most of it is on `screen`. Elsewhere Windows would give
/// the window the other screen's scale back, and so on without end.
fn onto_screen(screen: HMONITOR, area: &mut RECT) {
    // SAFETY: a rectangle to read.
    let on = |area: &RECT| unsafe { MonitorFromRect(area, MONITOR_DEFAULTTONULL) };
    let wrong = on(area);
    if wrong == screen {
        return;
    }
    let (Some(from), Some(to)) = (monitor::area(wrong), monitor::area(screen)) else {
        return;
    };
    // Away from the edge the two share.
    let x = i32::from(from.right == to.left) - i32::from(from.left == to.right);
    let y = i32::from(from.bottom == to.top) - i32::from(from.top == to.bottom);
    if (x, y) == (0, 0) {
        return;
    }
    for _ in 0..(to.right - to.left) + (to.bottom - to.top) {
        area.left += x;
        area.right += x;
        area.top += y;
        area.bottom += y;
        if on(area) == screen {
            break;
        }
    }
}

fn update_modifiers(data: &WindowData, send: &impl Fn(WindowEvent)) {
    let held = layout::modifiers();
    if mem::replace(&mut data.lock().modifiers, held) != held {
        send(WindowEvent::ModifiersChanged(held));
    }
}

/// Changes what Windows said of the window's focus, and passes on whether it
/// has all of it now.
fn focus(data: &WindowData, send: &impl Fn(WindowEvent), change: impl FnOnce(&mut WindowState)) {
    let mut state = data.lock();
    let before = state.has_focus();
    change(&mut state);
    let now = state.has_focus();
    if now == before {
        return;
    }
    if now {
        drop(state);
        layout::learn();
        update_modifiers(data, send);
    } else {
        // Whoever gets the keys hears of those let go of.
        state.modifiers = Modifiers::empty();
        drop(state);
        send(WindowEvent::ModifiersChanged(Modifiers::empty()));
    }
    send(WindowEvent::Focused(now));
}

/// Keeps hearing of the mouse outside the window while a button is held.
fn hold_mouse(window: HWND, pressed: bool, data: &WindowData) {
    let mut state = data.lock();
    if pressed {
        state.held += 1;
        drop(state);
        // SAFETY: a window of this thread.
        unsafe { SetCapture(window) };
    } else {
        state.held = state.held.saturating_sub(1);
        let last = state.held == 0;
        drop(state);
        if last {
            // SAFETY: takes nothing.
            unsafe { ReleaseCapture() };
        }
    }
}

fn moved(window: HWND, (x, y): (i32, i32), data: &WindowData, send: &impl Fn(WindowEvent)) {
    // SAFETY: records to read and write, for a window of this thread.
    let inside = unsafe {
        let mut content: RECT = mem::zeroed();
        GetClientRect(window, &mut content);
        (content.left..content.right).contains(&x) && (content.top..content.bottom).contains(&y)
    };
    let at = PhysicalPosition::new(f64::from(x), f64::from(y));
    let mut state = data.lock();
    let was_inside = mem::replace(&mut state.cursor_inside, inside);
    // Windows says it again whenever a window under the pointer changes.
    let is_new = state.cursor_at.replace(at) != Some(at);
    state.show_cursor();
    drop(state);

    if inside && !was_inside {
        // SAFETY: as above. `WM_MOUSELEAVE` comes once for each call.
        unsafe {
            TrackMouseEvent(&mut TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: window,
                dwHoverTime: 0,
            });
        }
        send(WindowEvent::CursorEntered);
    } else if was_inside && !inside {
        send(WindowEvent::CursorLeft);
    }
    if is_new {
        update_modifiers(data, send);
        send(WindowEvent::CursorMoved(at));
    }
}

/// Passes on what a wheel message means. A pinch on a touchpad goes on as a
/// scroll with Ctrl held, which zooms about the pointer, and only while the
/// application says that the pointer is over something a pinch zooms; lists
/// and sliders stay as they are.
fn turned(
    horizontal: bool,
    wparam: WPARAM,
    lparam: LPARAM,
    data: &WindowData,
    send: &impl Fn(WindowEvent),
) {
    // SAFETY: take numbers.
    let (control, time) = unsafe { (GetKeyState(i32::from(VK_CONTROL)) < 0, GetMessageTime()) };
    let units = i32::from(high(wparam) as i16);
    let held = u32::from(low(wparam));
    let (x, y) = point(lparam);
    let turn = Turn {
        // Tilting it to the right counts as more, and moves the content to
        // the left.
        units: if horizontal { -units } else { units },
        horizontal,
        shift: held & MK_SHIFT != 0,
        zooms: held & MK_CONTROL != 0,
        control,
        // Milliseconds, starting over after 49 days.
        time: f64::from(time as u32) / 1000.0,
        position: (f64::from(x), f64::from(y)),
        lines: lines(horizontal),
    };
    let meaning = data.lock().wheel.turned(turn);
    match meaning {
        Meaning::Scroll(delta) => send(WindowEvent::MouseWheel(delta)),
        Meaning::Pinch(factor) if pinch::zooms() => {
            // A zoom of 1.1 for each 3 points.
            let points = 3.0 * factor.ln() / 1.1f64.ln();
            let held = data.lock().modifiers;
            send(WindowEvent::ModifiersChanged(Modifiers::CTRL));
            send(WindowEvent::MouseWheel(MouseScrollDelta::PixelDelta(
                PhysicalPosition::new(0.0, points),
            )));
            send(WindowEvent::ModifiersChanged(held));
        }
        Meaning::Pinch(_) | Meaning::Nothing => {}
    }
}

/// Passes on where a finger or a pen was since the last message, which may
/// stand for several.
fn touched(window: HWND, id: u32, pen: bool, send: &impl Fn(WindowEvent)) {
    // SAFETY: lists as long as Windows says, zeroed for one that comes back
    // shorter, and rectangles and points to write.
    unsafe {
        let (mut times, mut fingers) = (0, 0);
        if GetPointerFrameInfoHistory(id, &mut times, &mut fingers, ptr::null_mut()) == 0 {
            return;
        }
        let mut list = vec![mem::zeroed::<POINTER_INFO>(); times as usize * fingers as usize];
        if GetPointerFrameInfoHistory(id, &mut times, &mut fingers, list.as_mut_ptr()) == 0 {
            return;
        }
        let (mut count, mut second) = (0, 0);
        QueryPerformanceCounter(&mut count);
        QueryPerformanceFrequency(&mut second);
        let now = Instant::now();
        // The latest comes first.
        for about in list.iter().rev() {
            let (mut device, mut display) = (mem::zeroed::<RECT>(), mem::zeroed::<RECT>());
            if GetPointerDeviceRects(about.sourceDevice, &mut device, &mut display) == 0 {
                continue;
            }
            // The screen's own measure, 100ths of a millimetre, is finer than
            // its pixels.
            let fine = about.ptHimetricLocation;
            let along = |at: i32, device: i32, display: i32| {
                f64::from(at) * f64::from(display) / f64::from(device.max(1))
            };
            let x = f64::from(display.left)
                + along(
                    fine.x,
                    device.right - device.left,
                    display.right - display.left,
                );
            let y = f64::from(display.top)
                + along(
                    fine.y,
                    device.bottom - device.top,
                    display.bottom - display.top,
                );
            let mut whole = POINT {
                x: x.floor() as i32,
                y: y.floor() as i32,
            };
            if ScreenToClient(window, &mut whole) == 0 {
                continue;
            }
            let phase = match about.pointerFlags {
                flags if flags & POINTER_FLAG_CANCELED != 0 => TouchPhase::Cancelled,
                flags if flags & POINTER_FLAG_DOWN != 0 => TouchPhase::Started,
                flags if flags & POINTER_FLAG_UP != 0 => TouchPhase::Ended,
                flags if flags & POINTER_FLAG_UPDATE != 0 => TouchPhase::Moved,
                _ => continue,
            };
            send(WindowEvent::Touch(Touch {
                id: about.pointerId.into(),
                phase,
                location: PhysicalPosition::new(
                    f64::from(whole.x) + x.rem_euclid(1.0),
                    f64::from(whole.y) + y.rem_euclid(1.0),
                ),
                // A driver can leave the time out.
                at: Some(about.PerformanceCount as i64)
                    .filter(|at| *at != 0)
                    .and_then(|at| {
                        let ago = (count - at).max(0) as f64 / second as f64;
                        now.checked_sub(Duration::from_secs_f64(ago))
                    })
                    .unwrap_or(now),
                // The button on its side.
                pen: pen.then_some(if about.pointerFlags & POINTER_FLAG_SECONDBUTTON == 0 {
                    Button::Left
                } else {
                    Button::Right
                }),
            }));
        }
        SkipPointerFrameMessages(id);
    }
}

/// Passes on text being composed.
fn compose(window: HWND, message: u32, news: u32, data: &WindowData, send: &impl Fn(WindowEvent)) {
    let commit = |text| {
        send(WindowEvent::Ime(Ime::Preedit(String::new(), None)));
        send(WindowEvent::Ime(Ime::Commit(text)));
    };
    let (allowed, state) = {
        let state = data.lock();
        (state.ime_allowed, state.ime)
    };
    match message {
        WM_IME_STARTCOMPOSITION if allowed => {
            data.lock().ime = ImeState::Enabled;
            send(WindowEvent::Ime(Ime::Enabled));
        }
        // Korean composition says more after it has ended.
        WM_IME_COMPOSITION if allowed && state != ImeState::Disabled => {
            let context = ImeContext::of(window);
            if news == 0 {
                send(WindowEvent::Ime(Ime::Preedit(String::new(), None)));
            }
            // Some Japanese programs tell of finished text and of the next at
            // once.
            if news & GCS_RESULTSTR != 0
                && let Some(text) = context.finished()
            {
                data.lock().ime = ImeState::Enabled;
                commit(text);
            }
            if news & GCS_COMPSTR != 0
                && let Some((text, part)) = context.composing()
            {
                data.lock().ime = ImeState::Preedit;
                send(WindowEvent::Ime(Ime::Preedit(text, part)));
            }
        }
        WM_IME_ENDCOMPOSITION if allowed || state != ImeState::Disabled => {
            // What Korean composition would only say afterwards.
            if state == ImeState::Preedit
                && let Some(text) = ImeContext::of(window).finished()
            {
                commit(text);
            }
            data.lock().ime = ImeState::Disabled;
            send(WindowEvent::Ime(Ime::Disabled));
        }
        _ => {}
    }
}
