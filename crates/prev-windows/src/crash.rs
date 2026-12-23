//! Where a crash outside Rust's own checks happened: a bad memory access in
//! the PDF engine, a graphics driver or Windows. Rust never hears of those.

use std::fmt::{self, Write};
use std::sync::OnceLock;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::Diagnostics::Debug::{
    CONTEXT, EXCEPTION_POINTERS, RtlLookupFunctionEntry, RtlVirtualUnwind,
    SetUnhandledExceptionFilter, UNW_FLAG_NHANDLER,
};
use windows::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    GetModuleFileNameW, GetModuleHandleExW,
};

/// How many calls back a note goes.
const CALLS: usize = 24;

type Note = Box<dyn Fn(&dyn fmt::Display) + Send + Sync>;
static NOTE: OnceLock<Note> = OnceLock::new();

/// Has `note` told of a crash no code caught, once, just before the program
/// ends as it would have. It may not take locks or memory.
pub fn watch(note: impl Fn(&dyn fmt::Display) + Send + Sync + 'static) {
    if NOTE.set(Box::new(note)).is_ok() {
        // SAFETY: the function stays for as long as the program.
        unsafe { SetUnhandledExceptionFilter(Some(crashed)) };
    }
}

unsafe extern "system" fn crashed(told: *const EXCEPTION_POINTERS) -> i32 {
    // SAFETY: Windows hands over its own record of the crash.
    if let (Some(told), Some(note)) = (unsafe { told.as_ref() }, NOTE.get()) {
        note(&Crash(told));
    }
    // Go on as if nobody had looked.
    0
}

/// The program or library that is told last of a crash.
#[cfg(feature = "trials")]
pub fn heard_by() -> String {
    struct At(u64);
    impl fmt::Display for At {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            place(f, self.0)
        }
    }
    // SAFETY: takes the function out and puts it back.
    let last = unsafe {
        let last = SetUnhandledExceptionFilter(None);
        SetUnhandledExceptionFilter(last);
        last
    };
    format!(
        "{}, Cove's own is {}",
        At(last.map_or(0, |last| last as usize as u64)),
        At(crashed as *const () as usize as u64)
    )
}

/// Windows reads and writes these only where they start on 16 bytes, which
/// their own type leaves out. Without it the note itself crashes.
#[repr(C, align(16))]
struct Registers(CONTEXT);

struct Crash<'a>(&'a EXCEPTION_POINTERS);

impl fmt::Display for Crash<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // SAFETY: both live until the filter returns.
        let (Some(record), Some(state)) = (unsafe {
            (
                self.0.ExceptionRecord.as_ref(),
                self.0.ContextRecord.as_ref(),
            )
        }) else {
            return f.write_str("unknown");
        };
        write!(f, "{:#x} at ", record.ExceptionCode.0)?;
        let mut state = Registers(*state);
        for call in 0..CALLS {
            if call > 0 {
                f.write_str(" < ")?;
            }
            place(f, state.0.Rip)?;
            if !step_out(&mut state) {
                break;
            }
        }
        Ok(())
    }
}

/// From a function to the one that called it.
fn step_out(Registers(state): &mut Registers) -> bool {
    let (before, mut base) = (state.Rsp, 0);
    // SAFETY: reads the tables every program carries for this, and the
    // stack they describe, which is all still there.
    unsafe {
        let function = RtlLookupFunctionEntry(state.Rip, &mut base, None);
        if function.is_null() {
            // It keeps nothing on the stack but the way back.
            if state.Rsp % 8 != 0 || module(state.Rip).is_none() && state.Rip != 0 {
                return false;
            }
            state.Rip = *(state.Rsp as *const u64);
            state.Rsp += 8;
        } else {
            let (mut data, mut frame) = (std::ptr::null_mut(), 0);
            RtlVirtualUnwind(
                UNW_FLAG_NHANDLER,
                base,
                state.Rip,
                function,
                state,
                &mut data,
                &mut frame,
                None,
            );
        }
    }
    state.Rip != 0 && state.Rsp > before
}

fn module(at: u64) -> Option<HMODULE> {
    let mut module = HMODULE::default();
    // SAFETY: asks whose code is at `at`, and holds on to nothing.
    unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            windows::core::PCWSTR(at as *const u16),
            &mut module,
        )
    }
    .is_ok()
    .then_some(module)
}

/// `Cove.exe+0x1234`: a program's or library's name, never its folder.
fn place(f: &mut fmt::Formatter<'_>, at: u64) -> fmt::Result {
    let Some(module) = module(at) else {
        return write!(f, "{at:#x}");
    };
    let mut path = [0; 520];
    // SAFETY: writes at most the array's length.
    let length = unsafe { GetModuleFileNameW(Some(module), &mut path) } as usize;
    let path = &path[..length];
    let slash = u16::from(b'\\');
    let name = path
        .rsplit(|unit| *unit == slash)
        .next()
        .unwrap_or_default();
    for letter in char::decode_utf16(name.iter().copied()) {
        f.write_char(letter.unwrap_or('?'))?;
    }
    write!(f, "+{:#x}", at - module.0 as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GWLP_WNDPROC, GetMessageW, MSG,
        PostMessageW, SetWindowLongPtrW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP,
    };
    use windows::core::w;

    fn crash() {
        // SAFETY: none; the crash is the point.
        unsafe { std::hint::black_box(8 as *mut u8).write_volatile(1) };
    }

    /// Crashes while Windows is handing this thread's window a message.
    fn crash_in_a_window() {
        unsafe extern "system" fn told(at: HWND, what: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            if what == WM_APP {
                crash();
            }
            // SAFETY: passes on what Windows sent.
            unsafe { DefWindowProcW(at, what, w, l) }
        }
        // SAFETY: a window of this thread's own, with a function that stays.
        unsafe {
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                None,
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            SetWindowLongPtrW(window, GWLP_WNDPROC, told as *const () as isize);
            PostMessageW(Some(window), WM_APP, WPARAM(0), LPARAM(0)).unwrap();
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).as_bool() {
                DispatchMessageW(&message);
            }
        }
    }

    /// Crashes in a copy of this test program, which says what it was told.
    #[test]
    fn a_bad_memory_access_is_told_with_its_calls() {
        const NAME: &str = "crash::tests::a_bad_memory_access_is_told_with_its_calls";
        if let Ok(way) = std::env::var("CRASH") {
            watch(|crash| eprintln!("told: {crash}"));
            match way.as_str() {
                "worker" => std::thread::spawn(crash).join().unwrap(),
                "window" => crash_in_a_window(),
                _ => crash(),
            }
        }
        let own = std::env::current_exe().unwrap();
        for way in ["plain", "worker", "window"] {
            let ended = std::process::Command::new(&own)
                .args(["--exact", NAME, "--nocapture", "--test-threads=1"])
                .env("CRASH", way)
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&ended.stderr);
            let told = said
                .lines()
                .find_map(|line| line.strip_prefix("told: "))
                .unwrap_or_else(|| panic!("{way}: {:?} {said}", ended.status));
            assert_eq!(ended.status.code(), Some(0xC000_0005_u32 as i32), "{way}");
            let name = own.file_name().unwrap().to_string_lossy();
            assert!(
                told.starts_with(&format!("0xc0000005 at {name}+0x")),
                "{way}: {told}"
            );
            assert!(told.matches(" < ").count() > 3, "{way}: {told}");
            assert!(
                told.to_lowercase().contains("ntdll.dll+0x"),
                "{way}: {told}"
            );
            assert!(!told.contains('\\'), "{way}: {told}");
        }
    }
}
