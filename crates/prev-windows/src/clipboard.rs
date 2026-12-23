//! The clipboard, and the forms files and text take there and in a drag.

use crate::{Wide, io_error};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{CF_DIB, CF_HDROP, CF_UNICODETEXT};

/// Windows' number for a kind of data.
pub type Format = u16;

/// A picture: a BMP file without its first 14 bytes.
pub const PICTURE: Format = CF_DIB.0;
/// Files, by their paths.
pub const FILES: Format = CF_HDROP.0;
pub const TEXT: Format = CF_UNICODETEXT.0;

/// The number of a kind of data known by name.
pub fn format(name: &str) -> Format {
    let name = Wide::new(name);
    // SAFETY: the name is zero-ended and outlives the call.
    unsafe { RegisterClipboardFormatW(name.as_ptr()) as Format }
}

/// Whether the clipboard holds this kind. It need not be open.
pub fn offers(format: Format) -> bool {
    // SAFETY: takes a number only.
    unsafe { IsClipboardFormatAvailable(u32::from(format)) }.is_ok()
}

/// The clipboard, kept from other programs until dropped.
pub struct Clipboard(());

impl Clipboard {
    /// Another program may hold it for a moment, so this waits up to a
    /// tenth of a second.
    pub fn open() -> io::Result<Self> {
        // Windows asks for a window to belong to, and tells that window when
        // another program copies something: it has to be one that answers.
        let owner = crate::window::own().map(|window| HWND(window as *mut _));
        let mut tries = 0;
        loop {
            // SAFETY: a window of this program; closed when dropped.
            match unsafe { OpenClipboard(owner) } {
                Ok(()) => return Ok(Self(())),
                Err(error) if tries == 10 => return Err(io_error(error)),
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
            tries += 1;
        }
    }

    pub fn read(&self, format: Format) -> Option<Vec<u8>> {
        // SAFETY: the clipboard is open and owns the memory; it is only read.
        unsafe {
            let data = GetClipboardData(u32::from(format)).ok()?;
            bytes_of(HGLOBAL(data.0))
        }
    }

    /// Replaces what the clipboard held with these forms of one thing, the
    /// fullest first.
    pub fn replace(&self, forms: &[(Format, &[u8])]) -> io::Result<()> {
        // SAFETY: the clipboard is open, and takes over each piece of
        // memory it accepts.
        unsafe {
            EmptyClipboard().map_err(io_error)?;
            for (format, bytes) in forms {
                let memory = memory_of(bytes).map_err(io_error)?;
                if let Err(error) = SetClipboardData(u32::from(*format), Some(HANDLE(memory.0))) {
                    let _ = GlobalFree(Some(memory));
                    return Err(io_error(error));
                }
            }
        }
        Ok(())
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        // SAFETY: opened by this thread.
        let _ = unsafe { CloseClipboard() };
    }
}

/// A copy of what shared memory holds.
///
/// # Safety
/// `memory` is a live movable memory handle.
pub(crate) unsafe fn bytes_of(memory: HGLOBAL) -> Option<Vec<u8>> {
    // SAFETY: locked for as long as it is read; its size is the system's.
    unsafe {
        let start = GlobalLock(memory);
        if start.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(start.cast::<u8>(), GlobalSize(memory)).to_vec();
        let _ = GlobalUnlock(memory);
        Some(bytes)
    }
}

/// `bytes` in memory another program can be given.
pub(crate) fn memory_of(bytes: &[u8]) -> windows::core::Result<HGLOBAL> {
    // SAFETY: the memory is as long as the bytes copied into it.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1))?;
        let start = GlobalLock(memory);
        if start.is_null() {
            let error = windows::core::Error::from_thread();
            let _ = GlobalFree(Some(memory));
            return Err(error);
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), start.cast(), bytes.len());
        let _ = GlobalUnlock(memory);
        Ok(memory)
    }
}

/// The five numbers before the paths in [`FILES`]: where the paths start,
/// a drop point no one reads, and that they are UTF-16.
const FILES_HEADER: [u32; 5] = [20, 0, 0, 0, 1];

/// Paths as [`FILES`] holds them.
pub fn files<P: AsRef<Path>>(paths: &[P]) -> Vec<u8> {
    let mut block: Vec<u8> = FILES_HEADER.iter().flat_map(|n| n.to_le_bytes()).collect();
    for path in paths {
        let path = crate::files::plain(path.as_ref());
        block.extend(
            path.as_os_str()
                .encode_wide()
                .chain([0])
                .flat_map(u16::to_le_bytes),
        );
    }
    block.extend([0, 0]);
    block
}

/// The paths in a [`FILES`] block.
pub fn files_in(block: &[u8]) -> Vec<PathBuf> {
    let number = |at: usize| {
        block
            .get(at..at + 4)
            .map(|bytes| u32::from_le_bytes(bytes.try_into().unwrap()))
    };
    let (Some(start), Some(wide)) = (number(0), number(16)) else {
        return Vec::new();
    };
    // Programs from before Unicode are not met any more.
    if wide == 0 {
        return Vec::new();
    }
    let units = units(block.get(start as usize..).unwrap_or_default());
    units
        .split(|unit| *unit == 0)
        .take_while(|path| !path.is_empty())
        .map(|path| PathBuf::from(std::ffi::OsString::from_wide(path)))
        .collect()
}

fn units(bytes: &[u8]) -> Vec<u16> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect()
}

/// Text as [`TEXT`] holds it.
pub fn text(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

/// The text in a [`TEXT`] block, up to its zero.
pub fn text_in(block: &[u8]) -> String {
    let units = units(block);
    let end = units
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_and_text_read_back_as_written() {
        let paths = [r"C:\Work\Student 1.pdf", r"D:\Ünïcode\二.png"];
        assert_eq!(files_in(&files(&paths)), paths.map(PathBuf::from));
        assert_eq!(files_in(&[]), Vec::<PathBuf>::new());
        assert_eq!(files_in(&[20, 0, 0, 0]), Vec::<PathBuf>::new());
        assert_eq!(text_in(&text("grade: A αβ")), "grade: A αβ");
        assert_eq!(text_in(&[b'h', 0, b'i', 0, 0, 0, b'x', 0]), "hi");
    }
}
