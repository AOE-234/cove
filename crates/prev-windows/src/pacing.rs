//! Drawing each frame at the last moment. The screen takes a new picture
//! from a window a set number of times a second. DirectX says when it is
//! ready for the next one; until then what the reader does is only
//! gathered, so the picture drawn next shows where the mouse and the page
//! are now, not a frame ago.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{
    CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_TIMEOUT,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, RegisterWaitForSingleObject, UnregisterWaitEx, WT_EXECUTEINWAITTHREAD,
    WT_EXECUTEONLYONCE, WaitForSingleObject,
};

/// A window nobody sees may never be asked for a picture; it is drawn
/// after this long all the same, in milliseconds.
const LONGEST: u32 = 100;
/// How often to wait that long again while its last picture is still being
/// drawn. A PC without a graphics card can need longer than that for one, and
/// pictures handed over meanwhile would pile up and be shown seconds late.
const AGAIN: u8 = 20;

/// Whether the screen takes the next picture.
const WAITING: u8 = 0;
const READY: u8 = 1;
/// It has not said so within `LONGEST`.
const LATE: u8 = 2;

/// What the waiting thread reads and writes.
struct Waiting {
    state: Arc<AtomicU8>,
    /// Asks for the window's drawing again.
    again: Box<dyn Fn() + Send + Sync>,
}

struct Surface {
    /// Counts the pictures the screen will take: taking one waits for it.
    free: HANDLE,
    /// Whether the last picture is still being drawn.
    busy: Box<dyn Fn() -> bool + Send>,
    /// `READY` stays so until a picture is sent.
    state: Arc<AtomicU8>,
    late: u8,
    /// A wait under way, and what it was given.
    wait: Option<(HANDLE, *mut Waiting)>,
}

// SAFETY: handles are numbers for the whole program, and `Waiting` is made
// of parts that threads may share.
unsafe impl Send for Surface {}

static SURFACES: Mutex<Option<HashMap<usize, Surface>>> = Mutex::new(None);

fn with<T>(work: impl FnOnce(&mut HashMap<usize, Surface>) -> T) -> T {
    let mut surfaces = SURFACES.lock().unwrap_or_else(|error| error.into_inner());
    work(surfaces.get_or_insert_default())
}

impl Surface {
    /// Takes every picture the screen would take now; whether there was one.
    /// One drawn without waiting any longer leaves a spare behind, and with
    /// spares pictures would be drawn faster than they are shown.
    fn take(&self) -> bool {
        // SAFETY: our own handle; no time is spent waiting here.
        let taken = || unsafe { WaitForSingleObject(self.free, 0) } != WAIT_TIMEOUT;
        (0..16).take_while(|_| taken()).count() > 0
    }

    fn stop_waiting(&mut self) {
        if let Some((wait, given)) = self.wait.take() {
            // SAFETY: waits until the callback is over, if it runs now, and
            // only then takes back what it was given.
            unsafe {
                let _ = UnregisterWaitEx(wait, Some(INVALID_HANDLE_VALUE));
                drop(Box::from_raw(given));
            }
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        self.stop_waiting();
        // SAFETY: our own copy of the handle, closed once.
        let _ = unsafe { CloseHandle(self.free) };
    }
}

/// The window has a new surface to draw on, and `free` is DirectX's handle
/// that counts the pictures it takes. `busy` tells whether the graphics card
/// still draws one.
pub fn surface(window: usize, free: *mut c_void, busy: impl Fn() -> bool + Send + 'static) {
    let mut copy = HANDLE::default();
    // SAFETY: a live handle; the copy outlives the surface it belongs to.
    let copied = unsafe {
        let own = GetCurrentProcess();
        DuplicateHandle(
            own,
            HANDLE(free),
            own,
            &mut copy,
            0,
            false,
            DUPLICATE_SAME_ACCESS,
        )
    };
    with(|surfaces| {
        surfaces.remove(&window);
        if copied.is_ok() {
            let busy = Box::new(busy);
            surfaces.insert(
                window,
                Surface {
                    free: copy,
                    busy,
                    state: Arc::default(),
                    late: 0,
                    wait: None,
                },
            );
        }
    });
}

/// The window is gone.
pub fn forget(window: usize) {
    with(|surfaces| surfaces.remove(&window));
}

/// Whether to draw the window now. When not, `again` is called as soon as the
/// screen is ready for it, on a thread of its own. It has to ask in the
/// window's own way (winit's `request_redraw`): the screen is often ready
/// while Windows' last request is still being answered, and a bare
/// `RedrawWindow` made then is wiped away with that request, which left the
/// window as it was until something else asked for its drawing.
pub fn ready(window: usize, again: impl Fn() + Send + Sync + 'static) -> bool {
    with(|surfaces| {
        let Some(surface) = surfaces.get_mut(&window) else {
            return true;
        };
        let state = surface.state.load(Ordering::Acquire);
        if state == WAITING && surface.wait.is_some() {
            return false;
        }
        surface.stop_waiting();
        let taken = surface.take();
        let late = state == LATE && !(surface.late < AGAIN && (surface.busy)());
        if state == READY || taken || late {
            surface.state.store(READY, Ordering::Release);
            return true;
        }
        surface.late += u8::from(state == LATE);
        surface.state.store(WAITING, Ordering::Release);
        let given = Box::into_raw(Box::new(Waiting {
            state: surface.state.clone(),
            again: Box::new(again),
        }));
        let mut wait = HANDLE::default();
        // SAFETY: `given` lives until the wait is taken back.
        let waits = unsafe {
            RegisterWaitForSingleObject(
                &mut wait,
                surface.free,
                Some(free),
                Some(given.cast()),
                LONGEST,
                WT_EXECUTEONLYONCE | WT_EXECUTEINWAITTHREAD,
            )
        };
        if waits.is_err() {
            // SAFETY: never handed over.
            drop(unsafe { Box::from_raw(given) });
            return true;
        }
        surface.wait = Some((wait, given));
        false
    })
}

/// Whether the screen is being waited for, and `again` still to be called.
pub fn waits(window: usize) -> bool {
    with(|surfaces| {
        surfaces.get(&window).is_some_and(|surface| {
            surface.wait.is_some() && surface.state.load(Ordering::Acquire) == WAITING
        })
    })
}

/// The screen is ready, or has not been for long.
unsafe extern "system" fn free(given: *mut c_void, late: bool) {
    // SAFETY: lives until this wait is taken back, which waits for this call.
    let waiting = unsafe { &*given.cast::<Waiting>() };
    waiting
        .state
        .store(if late { LATE } else { READY }, Ordering::Release);
    (waiting.again)();
}

/// A picture of the window was sent to the screen.
pub fn presented(window: usize) {
    with(|surfaces| {
        if let Some(surface) = surfaces.get_mut(&window) {
            surface.stop_waiting();
            surface.state.store(WAITING, Ordering::Release);
            surface.late = 0;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    use std::time::{Duration, Instant};
    use windows::Win32::System::Threading::{CreateSemaphoreW, ReleaseSemaphore};

    #[test]
    fn a_frame_is_drawn_once_for_each_time_the_screen_is_ready() {
        // Stands for DirectX's handle: one picture taken at first.
        // SAFETY: made, used and closed here.
        let free = unsafe { CreateSemaphoreW(None, 1, 8, None) }.unwrap();
        const WINDOW: usize = 0x7fff_1234;
        let asked = Arc::new(AtomicUsize::new(0));
        let ask = || {
            let asked = asked.clone();
            ready(WINDOW, move || {
                asked.fetch_add(1, Ordering::SeqCst);
            })
        };
        assert!(ask(), "a window without a surface is never held up");
        let busy = Arc::new(AtomicBool::new(false));
        let drawing = busy.clone();
        surface(WINDOW, free.0, move || drawing.load(Ordering::SeqCst));
        assert!(ask() && ask(), "ready until a picture is sent");
        presented(WINDOW);
        assert!(!waits(WINDOW), "nobody has asked");
        assert!(!ask() && waits(WINDOW));
        assert_eq!(asked.load(Ordering::SeqCst), 0);
        // The drawing is asked for again by itself, and once.
        let asked_again = |times: usize, within: Duration| {
            let began = Instant::now();
            while asked.load(Ordering::SeqCst) < times {
                assert!(began.elapsed() < within, "never asked for again");
                std::thread::sleep(Duration::from_millis(1));
            }
            began.elapsed()
        };
        // SAFETY: as above.
        unsafe { ReleaseSemaphore(free, 1, None) }.unwrap();
        asked_again(1, Duration::from_millis(80));
        assert!(!waits(WINDOW));
        assert!(ask(), "ready by the time it is asked for");
        // Nobody takes pictures of a hidden window; it is still drawn.
        presented(WINDOW);
        assert!(!ask());
        assert!(asked_again(2, Duration::from_secs(2)) > Duration::from_millis(60));
        assert!(ask());
        assert_eq!(asked.load(Ordering::SeqCst), 2);
        // It was only slow: what it takes late does not add up.
        // SAFETY: as above.
        unsafe { ReleaseSemaphore(free, 2, None) }.unwrap();
        assert!(ask());
        presented(WINDOW);
        assert!(!ask());
        // Nothing is added while the last picture is still being drawn.
        busy.store(true, Ordering::SeqCst);
        asked_again(3, Duration::from_secs(2));
        assert!(!ask());
        asked_again(4, Duration::from_secs(2));
        busy.store(false, Ordering::SeqCst);
        assert!(ask());
        forget(WINDOW);
        // SAFETY: as above.
        unsafe { CloseHandle(free) }.unwrap();
    }
}
