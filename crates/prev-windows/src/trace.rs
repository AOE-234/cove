//! For trying Cove out: when each part of starting was done, and how long
//! the window went without a new picture. Only the `trials` feature writes
//! anything; the program people install holds none of it.

#[cfg(not(feature = "trials"))]
pub fn mark(_what: &str) {}

#[cfg(not(feature = "trials"))]
pub fn picture() {}

#[cfg(feature = "trials")]
pub use on::{crash_in, mark, picture};

#[cfg(feature = "trials")]
mod on {
    use std::sync::atomic::{AtomicU32, Ordering};
    use windows::Win32::Foundation::{FILETIME, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, GWLP_WNDPROC, SetTimer, SetWindowLongPtrW,
        WINDOW_EX_STYLE, WINDOW_STYLE, WM_TIMER,
    };
    use windows::core::w;

    /// Pictures noted from the start on; after that there are too many.
    const PICTURES: u32 = 4;

    fn count(time: FILETIME) -> u64 {
        u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime)
    }

    /// Notes `what` with the milliseconds since Windows made this process.
    pub fn mark(what: &str) {
        let [mut made, mut ended, mut system, mut own] = [FILETIME::default(); 4];
        // SAFETY: four records to write, of this process.
        let known = unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut made,
                &mut ended,
                &mut system,
                &mut own,
            )
        };
        if known.is_ok() {
            // SAFETY: takes nothing.
            let now = count(unsafe { GetSystemTimePreciseAsFileTime() });
            eprintln!(
                "{:8.1} ms  {what}",
                now.saturating_sub(count(made)) as f64 / 10_000.
            );
        }
    }

    /// Crashes outside Rust's checks while Windows hands a window of this
    /// thread a message, and first says who hears of it last. This thread
    /// has to run its windows' messages.
    pub fn crash_in(seconds: u32) {
        unsafe extern "system" fn now(at: HWND, what: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            if what == WM_TIMER {
                eprintln!("crash heard last by {}", crate::crash::heard_by());
                // SAFETY: none; the crash is the point.
                unsafe { std::hint::black_box(8 as *mut u8).write_volatile(1) };
            }
            // SAFETY: passes on what Windows sent.
            unsafe { DefWindowProcW(at, what, w, l) }
        }
        let (none, style) = (WINDOW_EX_STYLE(0), WINDOW_STYLE(0));
        // SAFETY: a window nobody sees, with a function that stays for as
        // long as the program.
        unsafe {
            let window = CreateWindowExW(
                none,
                w!("STATIC"),
                None,
                style,
                0,
                0,
                0,
                0,
                None,
                None,
                None,
                None,
            );
            let window = window.expect("a window to crash in");
            SetWindowLongPtrW(window, GWLP_WNDPROC, now as *const () as isize);
            SetTimer(Some(window), 1, seconds * 1000, None);
        }
    }

    /// A picture was handed to Windows.
    pub fn picture() {
        static SHOWN: AtomicU32 = AtomicU32::new(0);
        let number = SHOWN.fetch_add(1, Ordering::Relaxed) + 1;
        if number <= PICTURES {
            mark(&format!("picture {number}"));
        }
    }
}
