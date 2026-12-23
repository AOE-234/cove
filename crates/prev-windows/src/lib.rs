//! What Cove asks of Windows. Each module wraps one part of the system in
//! safe functions of plain data, so the other crates hold no unsafe code
//! and no Windows types.

pub mod associations;
mod bitmap;
pub mod clipboard;
mod com;
pub mod crash;
pub mod dialog;
pub mod display;
pub mod drag;
pub mod files;
pub mod fonts;
pub mod graphics;
pub mod http;
pub mod ocr;
pub mod overlay;
pub mod pacing;
pub mod picture;
pub mod pipe;
pub mod pointer;
pub mod print;
pub mod registry;
pub mod sampler;
pub mod session;
pub mod share;
pub mod shell;
pub mod system;
pub mod text;
pub mod trace;
pub mod window;

use std::os::windows::ffi::OsStrExt;
use std::path::{Component, Path, Prefix};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::LibraryLoader::{
    LOAD_LIBRARY_SEARCH_SYSTEM32, LOAD_LIBRARY_SEARCH_USER_DIRS, LoadLibraryExW,
    SetDefaultDllDirectories,
};
use windows::core::PCWSTR;

/// A string as Windows reads it: UTF-16 with a zero at the end.
pub(crate) struct Wide(Vec<u16>);

impl Wide {
    pub(crate) fn new(text: impl AsRef<std::ffi::OsStr>) -> Self {
        Self(text.as_ref().encode_wide().chain([0]).collect())
    }

    /// A path, for a call that stops at 260 letters unless told in Windows'
    /// own way that more may come. The standard library does so by itself.
    pub(crate) fn path(path: &Path) -> Self {
        if path.as_os_str().len() < 248 {
            return Self::new(path);
        }
        let whole = std::path::absolute(path).unwrap_or_else(|_| path.into());
        let (start, skipped) = match whole.components().next() {
            Some(Component::Prefix(drive)) => match drive.kind() {
                Prefix::Disk(_) => (r"\\?\", 0),
                // `\\server` keeps one of its slashes.
                Prefix::UNC(..) => (r"\\?\UNC", 1),
                _ => ("", 0),
            },
            _ => ("", 0),
        };
        let rest = whole.as_os_str().encode_wide().skip(skipped);
        Self(start.encode_utf16().chain(rest).chain([0]).collect())
    }

    pub(crate) fn from_units(units: &[u16]) -> Self {
        Self(units.iter().copied().chain([0]).collect())
    }

    /// Without the zero.
    pub(crate) fn units(&self) -> &[u16] {
        &self.0[..self.0.len() - 1]
    }

    pub(crate) fn as_ptr(&self) -> PCWSTR {
        PCWSTR(self.0.as_ptr())
    }
}

/// Has every library loaded from now on come from Windows' own folder, or
/// from one a driver names, and never from beside the program: Setup is
/// started from Downloads, where anything can lie. `build.rs` of `prev` has
/// the same said of those loaded before this runs.
pub fn trust_only_system_libraries() {
    // SAFETY: a setting of this program alone.
    let _ = unsafe {
        SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32 | LOAD_LIBRARY_SEARCH_USER_DIRS)
    };
}

/// Opens a library of Windows' own.
pub(crate) fn system_library(name: PCWSTR) -> windows::core::Result<HMODULE> {
    // SAFETY: every name given is written in the source.
    unsafe { LoadLibraryExW(name, None, LOAD_LIBRARY_SEARCH_SYSTEM32) }
}

/// What a refused Windows call says, as the standard library's error, with
/// the system's own number so callers can tell the refusals apart.
pub(crate) fn io_error(error: windows::core::Error) -> std::io::Error {
    const FACILITY_WIN32: i32 = 0x8007_0000_u32 as i32;
    let code = error.code().0;
    if code & 0xffff_0000_u32 as i32 == FACILITY_WIN32 {
        std::io::Error::from_raw_os_error(code & 0xffff)
    } else {
        std::io::Error::other(error.message())
    }
}

#[cfg(test)]
#[test]
fn a_long_path_is_given_in_the_way_windows_takes_it() {
    let long = "a".repeat(250);
    for (path, given) in [
        (r"C:\x.pdf".to_owned(), r"C:\x.pdf".to_owned()),
        (format!(r"C:\{long}"), format!(r"\\?\C:\{long}")),
        (format!(r"\\pc\s\{long}"), format!(r"\\?\UNC\pc\s\{long}")),
        (format!(r"\\?\C:\{long}"), format!(r"\\?\C:\{long}")),
    ] {
        let path = Wide::path(Path::new(&path));
        assert_eq!(String::from_utf16_lossy(path.units()), given);
    }
}
