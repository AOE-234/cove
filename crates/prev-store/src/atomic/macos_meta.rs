//! Best-effort copying of metadata that a replacement inode would lose.

#![allow(
    unsafe_code,
    reason = "Calls macOS POSIX/xattr/CoreFoundation FFI to preserve Finder tags and creation dates on save"
)]

use std::ffi::{CStr, CString, c_char, c_int, c_ulong, c_void};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr;

const ATTR_CMN_CRTIME: u32 = 0x200;
const FSOPT_NOFOLLOW: c_ulong = 1;
const XATTR_NOFOLLOW: c_int = 1;

#[repr(C)]
struct AttrList {
    bitmap_count: u16,
    reserved: u16,
    common: u32,
    volume: u32,
    directory: u32,
    file: u32,
    fork: u32,
}

static CREATION_TIME: AttrList = AttrList {
    bitmap_count: 5,
    reserved: 0,
    common: ATTR_CMN_CRTIME,
    volume: 0,
    directory: 0,
    file: 0,
    fork: 0,
};

#[repr(C)]
struct Timespec {
    seconds: i64,
    nanoseconds: i64,
}

// Darwin places each returned attribute on a four-byte boundary, right
// after the four-byte buffer length in this single-attribute request.
#[repr(C, packed(4))]
struct CreationTime {
    length: u32,
    time: Timespec,
}

unsafe extern "C" {
    fn getattrlist(
        path: *const c_char,
        attrs: *const AttrList,
        buffer: *mut c_void,
        size: usize,
        options: c_ulong,
    ) -> c_int;
    fn setattrlist(
        path: *const c_char,
        attrs: *const AttrList,
        buffer: *const c_void,
        size: usize,
        options: c_ulong,
    ) -> c_int;
    fn listxattr(path: *const c_char, buffer: *mut c_char, size: usize, options: c_int) -> isize;
    fn getxattr(
        path: *const c_char,
        name: *const c_char,
        buffer: *mut c_void,
        size: usize,
        position: u32,
        options: c_int,
    ) -> isize;
    fn setxattr(
        path: *const c_char,
        name: *const c_char,
        value: *const c_void,
        size: usize,
        position: u32,
        options: c_int,
    ) -> c_int;
}

fn creation_time(path: &CStr) -> Option<Timespec> {
    let mut buffer = CreationTime {
        length: 0,
        time: Timespec {
            seconds: 0,
            nanoseconds: 0,
        },
    };
    // SAFETY: Both inputs have Darwin's layout for this attribute. The
    // output pointer can hold the reported number of bytes.
    let status = unsafe {
        getattrlist(
            path.as_ptr(),
            &CREATION_TIME,
            ptr::from_mut(&mut buffer).cast(),
            size_of::<CreationTime>(),
            FSOPT_NOFOLLOW,
        )
    };
    (status == 0 && buffer.length as usize == size_of::<CreationTime>()).then_some(buffer.time)
}

fn set_creation_time(path: &CStr, time: &Timespec) -> c_int {
    // SAFETY: The input buffer holds the single requested timespec.
    unsafe {
        setattrlist(
            path.as_ptr(),
            &CREATION_TIME,
            ptr::from_ref(time).cast(),
            size_of::<Timespec>(),
            FSOPT_NOFOLLOW,
        )
    }
}

/// Darwin's xattr readers return the required size for a null buffer.
fn read_xattr(read: impl Fn(*mut u8, usize) -> isize) -> Option<Vec<u8>> {
    let size = usize::try_from(read(ptr::null_mut(), 0)).ok()?;
    if size == 0 {
        return Some(Vec::new());
    }
    let mut bytes = vec![0; size];
    let count = usize::try_from(read(bytes.as_mut_ptr(), bytes.len())).ok()?;
    bytes.truncate(count);
    Some(bytes)
}

fn xattr(path: &CStr, name: &CStr) -> Option<Vec<u8>> {
    // SAFETY: The closure receives a null size query or a valid output
    // buffer, and both C strings outlive the call.
    read_xattr(|buffer, size| unsafe {
        getxattr(
            path.as_ptr(),
            name.as_ptr(),
            buffer.cast(),
            size,
            0,
            XATTR_NOFOLLOW,
        )
    })
}

fn set_xattr(path: &CStr, name: &CStr, value: &[u8]) -> c_int {
    // SAFETY: The C strings and value are valid for the duration of the call.
    unsafe {
        setxattr(
            path.as_ptr(),
            name.as_ptr(),
            value.as_ptr().cast(),
            value.len(),
            0,
            XATTR_NOFOLLOW,
        )
    }
}

pub(super) fn copy(from: &Path, to: &Path) {
    let (Ok(from), Ok(to)) = (
        CString::new(from.as_os_str().as_bytes()),
        CString::new(to.as_os_str().as_bytes()),
    ) else {
        return;
    };
    if let Some(time) = creation_time(&from) {
        set_creation_time(&to, &time);
    }
    // SAFETY: The closure receives a null size query or a valid output
    // buffer, and the path is a C string.
    let Some(names) = read_xattr(|buffer, size| unsafe {
        listxattr(from.as_ptr(), buffer.cast(), size, XATTR_NOFOLLOW)
    }) else {
        return;
    };
    for name in names.split_inclusive(|byte| *byte == 0) {
        if let Ok(name) = CStr::from_bytes_with_nul(name)
            && let Some(value) = xattr(&from, name)
        {
            // Some attributes, such as system provenance, are read-only.
            set_xattr(&to, name, &value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_keeps_finder_tags_and_date_created() {
        use std::os::macos::fs::MetadataExt;

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("tagged.pdf");
        std::fs::write(&path, b"first").unwrap();
        let name = CString::new(path.as_os_str().as_bytes()).unwrap();
        let historical = Timespec {
            seconds: 1_234_567_890,
            nanoseconds: 123_456_789,
        };
        let tag = c"com.apple.metadata:_kMDItemUserTags";
        let value = b"bplist00\xa1\x01\x57Grade\n6\x08\x0a\x00\x00\x00\x00\x00\x00\x01\x01\x00\x00\x00\x00\x00\x00\x00\x02\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x12";
        assert_eq!(set_creation_time(&name, &historical), 0);
        assert_eq!(set_xattr(&name, tag, value), 0);

        super::super::write(&path, b"second").unwrap();

        let metadata = std::fs::metadata(&path).unwrap();
        assert_eq!(metadata.st_birthtime(), historical.seconds);
        assert_eq!(metadata.st_birthtime_nsec(), historical.nanoseconds);
        assert_eq!(xattr(&name, tag).as_deref(), Some(value.as_slice()));
        assert_eq!(std::fs::read(path).unwrap(), b"second");
    }
}
