//! Picks a colour from anywhere on the screens, through a magnifier that
//! follows the pointer.

use std::cell::RefCell;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{SetCapture, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

/// How many screen pixels the magnifier shows across, and how large each.
const SHOWN: i32 = 15;
const EACH: i32 = 11;
const ACROSS: i32 = SHOWN * EACH;
const APART: i32 = 24;

/// The screens as they were when picking began.
struct Picking {
    memory: HDC,
    size: (i32, i32),
    at: (i32, i32),
    picked: Option<[u8; 3]>,
}

thread_local! {
    static PICKING: RefCell<Option<Picking>> = const { RefCell::new(None) };
}

/// Shows the magnifier until a click or Escape, which gives nothing. It
/// keeps its thread busy, so call it on one of its own.
pub fn pick() -> Option<[u8; 3]> {
    // SAFETY: the thread sees real pixels; each object made is given back.
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let left = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let top = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let size = (
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        );
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, size.0, size.1);
        let before = SelectObject(memory, bitmap.into());
        let copied = BitBlt(
            memory,
            0,
            0,
            size.0,
            size.1,
            Some(screen),
            left,
            top,
            SRCCOPY,
        )
        .is_ok();
        ReleaseDC(None, screen);
        let picked = copied.then(|| show(memory, (left, top), size)).flatten();
        SelectObject(memory, before);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(memory);
        picked
    }
}

unsafe fn show(memory: HDC, (left, top): (i32, i32), size: (i32, i32)) -> Option<[u8; 3]> {
    let start = crate::pointer::on_screen().unwrap_or_default();
    PICKING.set(Some(Picking {
        memory,
        size,
        at: (start.0 - left, start.1 - top),
        picked: None,
    }));
    // SAFETY: the window lives and dies on this thread, and the screens'
    // copy outlives it.
    unsafe {
        let module: HINSTANCE = GetModuleHandleW(None).ok()?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: module,
            hCursor: LoadCursorW(None, IDC_CROSS).ok()?,
            lpszClassName: w!("CoveColorPicker"),
            ..Default::default()
        };
        // Already there the second time.
        RegisterClassW(&class);
        let window = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class.lpszClassName,
            w!("Cove"),
            WS_POPUP,
            left,
            top,
            size.0,
            size.1,
            None,
            None,
            Some(module),
            None,
        )
        .ok()?;
        let _ = ShowWindow(window, SW_SHOW);
        let _ = SetForegroundWindow(window);
        SetCapture(window);
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    PICKING.take().and_then(|picking| picking.picked)
}

/// Where the magnifier goes for a pointer: beside it, on the screens.
fn beside((x, y): (i32, i32), (width, height): (i32, i32)) -> RECT {
    let place = |at: i32, room: i32| {
        if at + APART + ACROSS + 2 < room {
            at + APART
        } else {
            at - APART - ACROSS
        }
    };
    let (left, top) = (place(x, width), place(y, height));
    RECT {
        left,
        top,
        right: left + ACROSS,
        bottom: top + ACROSS,
    }
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    first: WPARAM,
    second: LPARAM,
) -> LRESULT {
    let point = || {
        (
            i32::from(second.0 as i16),
            i32::from((second.0 >> 16) as i16),
        )
    };
    // SAFETY: drawing goes to this window between its own begin and end.
    unsafe {
        match message {
            WM_MOUSEMOVE => {
                PICKING.with_borrow_mut(|picking| {
                    if let Some(picking) = picking {
                        let moved = |area: RECT| {
                            let mut area = area;
                            let _ = InflateRect(&mut area, 2, 2);
                            let _ = InvalidateRect(Some(window), Some(&area), false);
                        };
                        moved(beside(picking.at, picking.size));
                        picking.at = point();
                        moved(beside(picking.at, picking.size));
                    }
                });
                let _ = UpdateWindow(window);
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                PICKING.with_borrow_mut(|picking| {
                    if let Some(picking) = picking {
                        let (x, y) = point();
                        let color = GetPixel(picking.memory, x, y);
                        let [r, g, b, _] = color.0.to_le_bytes();
                        picking.picked = (color.0 != CLR_INVALID).then_some([r, g, b]);
                    }
                });
                let _ = DestroyWindow(window);
                LRESULT(0)
            }
            WM_RBUTTONDOWN | WM_KILLFOCUS => {
                let _ = DestroyWindow(window);
                LRESULT(0)
            }
            WM_KEYDOWN if first.0 == usize::from(VK_ESCAPE.0) => {
                let _ = DestroyWindow(window);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let canvas = BeginPaint(window, &mut paint);
                PICKING.with_borrow(|picking| {
                    if let Some(picking) = picking {
                        draw(canvas, &paint.rcPaint, picking);
                    }
                });
                let _ = EndPaint(window, &paint);
                LRESULT(0)
            }
            _ => DefWindowProcW(window, message, first, second),
        }
    }
}

/// The screens as they were, and the magnifier over them, drawn aside
/// first so nothing flickers.
unsafe fn draw(canvas: HDC, dirty: &RECT, picking: &Picking) {
    let (width, height) = (dirty.right - dirty.left, dirty.bottom - dirty.top);
    // SAFETY: every object made here is given back below.
    unsafe {
        let aside = CreateCompatibleDC(Some(canvas));
        let bitmap = CreateCompatibleBitmap(canvas, width, height);
        let before = SelectObject(aside, bitmap.into());
        let _ = SetViewportOrgEx(aside, -dirty.left, -dirty.top, None);
        let _ = BitBlt(
            aside,
            dirty.left,
            dirty.top,
            width,
            height,
            Some(picking.memory),
            dirty.left,
            dirty.top,
            SRCCOPY,
        );
        let glass = beside(picking.at, picking.size);
        SetStretchBltMode(aside, COLORONCOLOR);
        let _ = StretchBlt(
            aside,
            glass.left,
            glass.top,
            ACROSS,
            ACROSS,
            Some(picking.memory),
            picking.at.0 - SHOWN / 2,
            picking.at.1 - SHOWN / 2,
            SHOWN,
            SHOWN,
            SRCCOPY,
        );
        let edge = |area: RECT, color: u32| {
            let brush = CreateSolidBrush(COLORREF(color));
            FrameRect(aside, &area, brush);
            let _ = DeleteObject(brush.into());
        };
        let around = |by: i32| RECT {
            left: glass.left - by,
            top: glass.top - by,
            right: glass.right + by,
            bottom: glass.bottom + by,
        };
        edge(around(1), 0x00ff_ffff);
        edge(around(2), 0x0060_6060);
        let middle = glass.left + SHOWN / 2 * EACH;
        let center = glass.top + SHOWN / 2 * EACH;
        let one = |by: i32| RECT {
            left: middle - by,
            top: center - by,
            right: middle + EACH + by,
            bottom: center + EACH + by,
        };
        edge(one(0), 0x00ff_ffff);
        edge(one(1), 0x0000_0000);
        let _ = SetViewportOrgEx(aside, 0, 0, None);
        let _ = BitBlt(
            canvas,
            dirty.left,
            dirty.top,
            width,
            height,
            Some(aside),
            0,
            0,
            SRCCOPY,
        );
        SelectObject(aside, before);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(aside);
    }
}
