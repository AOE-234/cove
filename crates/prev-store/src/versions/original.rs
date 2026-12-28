//! Copies a document as it is, before Cove changes it.
//!
//! On a Mac's own drive the copy and the document share what is on the disk
//! until either is written to, so a large file takes no longer than a small
//! one. Marks that say nothing about where the contents are, such as locked,
//! append only and hidden, are cleared from the copy: a lock would keep it
//! from being named now and deleted later. A file with any other mark, such
//! as one the system compressed or left in iCloud, is read instead, as is one
//! that changes meanwhile or lies on a drive that cannot clone. The version
//! list, written next beside the copy, syncs the folder of both.

use std::ffi::{CString, c_char, c_int};
use std::fs::{self, File, Permissions};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::macos::fs::MetadataExt;
use std::os::unix::{ffi::OsStrExt, fs::PermissionsExt};
use std::path::Path;

use crate::atomic::{self, FileIdentity};

const HARMLESS_FLAGS: u32 = 0x0000_8047;
const CURRENT_FOLDER: c_int = -2;

/// Copies the open `document` to the new file `kept` and returns its size.
pub(super) fn copy(mut document: File, kept: &Path) -> io::Result<u64> {
    if let Ok(size) = clone(&document, kept) {
        return Ok(size);
    }
    let found = FileIdentity::from_metadata(&document.metadata()?);
    let mut contents = Vec::new();
    document.read_to_end(&mut contents)?;
    #[cfg(test)]
    if let Some(change) = tests::WHILE_READING.take() {
        change();
    }
    if FileIdentity::from_metadata(&document.metadata()?) != found
        || contents.len() as u64 != found.len
    {
        return Err(changed());
    }
    atomic::write_private(kept, &contents)?;
    Ok(found.len)
}

fn changed() -> io::Error {
    io::Error::other("the document changed as it was copied")
}

#[expect(unsafe_code, reason = "macOS copy-on-write files")]
fn clone(document: &File, kept: &Path) -> io::Result<u64> {
    unsafe extern "C" {
        fn fclonefileat(from: c_int, folder: c_int, to: *const c_char, flags: u32) -> c_int;
        fn chflags(path: *const c_char, flags: u32) -> c_int;
    }
    #[cfg(test)]
    if tests::NO_CLONE.get() {
        return Err(io::Error::from_raw_os_error(45));
    }
    let found = document.metadata()?;
    if !found.is_file() || found.st_flags() & !HARMLESS_FLAGS != 0 {
        return Err(io::ErrorKind::Unsupported.into());
    }
    let staged = atomic::temp_sibling(kept);
    let name = CString::new(staged.as_os_str().as_bytes())?;
    // SAFETY: the file is open and the name lives through the call.
    if unsafe { fclonefileat(document.as_raw_fd(), CURRENT_FOLDER, name.as_ptr(), 0) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let result = (|| {
        // SAFETY: the name lives through the call.
        if unsafe { chflags(name.as_ptr(), 0) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let copy = File::open(&staged)?;
        copy.set_permissions(Permissions::from_mode(atomic::PRIVATE))?;
        atomic::flush(&copy)?;
        let [copied, now] = [copy.metadata()?, document.metadata()?];
        let copied = FileIdentity::from_metadata(&copied);
        let same = FileIdentity::from_metadata(&found);
        let as_found = (same.len, same.mtime_sec, same.mtime_nsec);
        if FileIdentity::from_metadata(&now) != same
            || (copied.len, copied.mtime_sec, copied.mtime_nsec) != as_found
        {
            return Err(changed());
        }
        fs::rename(&staged, kept)?;
        Ok(copied.len)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&staged);
    }
    result
}

#[cfg(test)]
mod tests;
