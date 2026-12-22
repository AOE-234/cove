//! Safe macOS file renaming on the document worker thread:
//! 1. Open old path `O_RDONLY | O_NOFOLLOW` and compare `fstat` identity.
//! 2. Inside `NSFileCoordinator` (off the main thread, 15-second cancel),
//!    move with `renamex_np(..., RENAME_EXCL)`.
//! 3. Verify the moved source under a temporary name before publishing it.
//! 4. Never roll back from a destination another app may already own.
//! 5. Tell `NSFileCoordinator` the item moved and return the new identity.

#![allow(
    unsafe_code,
    reason = "Calls macOS POSIX openat/fstat/fcntl and Foundation FFI for identity-checked renames"
)]

use std::cell::RefCell;
use std::ffi::CString;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use block2::StackBlock;
use objc2::rc::Retained;
use objc2_foundation::{NSError, NSFileCoordinator, NSFileCoordinatorWritingOptions, NSURL};
use prev_pdf::worker::FileStamp;
pub use prev_pdf::worker::RenameMove;

use crate::native_macos::file_url;

/// `<sys/stat.h>`: file is an evicted dataless iCloud/File Provider object.
const SF_DATALESS: u32 = 0x4000_0000;
/// `NSCocoaErrorDomain` `NSUserCancelledError`.
const NS_USER_CANCELLED_ERROR: isize = 3072;
const COORDINATION_TIMEOUT: Duration = Duration::from_secs(15);

static TEMP_COUNTER: AtomicU32 = AtomicU32::new(0);

/// Moves `old_path` to `new_path` on the document's worker thread, verifying
/// `expected` identity before moving and checking the revision afterward.
pub fn rename_file(old_path: &Path, new_path: &Path, expected: Option<FileStamp>) -> RenameMove {
    rename_file_impl(old_path, new_path, expected, COORDINATION_TIMEOUT, None)
}

type AfterMoveHook<'a> = Option<&'a dyn Fn(&Path, &Path)>;

fn rename_file_impl(
    old_path: &Path,
    new_path: &Path,
    expected: Option<FileStamp>,
    timeout: Duration,
    after_move: AfterMoveHook<'_>,
) -> RenameMove {
    prev_store::paths::refuse_real_folder_in_tests(old_path);
    prev_store::paths::refuse_real_folder_in_tests(new_path);
    let Some(old_c) = path_cstring(old_path) else {
        return RenameMove::Refused(crate::fl!("rename-not-allowed"));
    };
    let Some(new_c) = path_cstring(new_path) else {
        return RenameMove::Refused(crate::fl!("rename-not-allowed"));
    };

    // Check dataless status via lstat before open so we never materialize an
    // evicted iCloud file as a side effect of inspecting it.
    match lstat_raw(&old_c) {
        Ok(st) if (st.st_flags & SF_DATALESS) != 0 => {
            return RenameMove::Refused(crate::fl!("rename-icloud-evicted"));
        }
        Err(err) if err == libc::ENOENT => {
            return RenameMove::Stopped(crate::fl!("rename-missing"));
        }
        _ => {}
    }

    // Step 1: Open the old path read-only without following a final link and
    // fstat it, keeping the handle open until after the move.
    let fd = match open_nofollow_readonly(&old_c) {
        Ok(fd) => fd,
        Err(libc::ENOENT) => return RenameMove::Stopped(crate::fl!("rename-missing")),
        Err(libc::ELOOP) => return RenameMove::Stopped(crate::fl!("rename-changed")),
        Err(libc::EACCES | libc::EPERM) => {
            return RenameMove::Refused(crate::fl!("rename-folder-readonly"));
        }
        Err(_) => return RenameMove::Refused(crate::fl!("rename-failed")),
    };

    let Ok(open_st) = fstat_raw(fd.as_raw_fd()) else {
        return RenameMove::Refused(crate::fl!("rename-failed"));
    };
    let open_identity = identity_from_stat(&open_st);
    if expected != Some(open_identity) {
        return RenameMove::Stopped(crate::fl!("rename-changed"));
    }
    if is_immutable(open_st.st_flags) {
        return RenameMove::Refused(crate::fl!("rename-locked"));
    }

    let case_only = is_same_entry_case_only(fd.as_raw_fd(), old_path, new_path, &open_st);

    let Some(old_url) = file_url(old_path) else {
        return RenameMove::Refused(crate::fl!("rename-not-allowed"));
    };
    let Some(new_url) = file_url(new_path) else {
        return RenameMove::Refused(crate::fl!("rename-not-allowed"));
    };

    // Step 2/3/4/5 inside NSFileCoordinator off the main thread, with a
    // bounded cancel timer so a stalled cloud provider cannot hang forever.
    let coordinator = NSFileCoordinator::new();
    let watchdog = Watchdog::start(&coordinator, timeout);
    let outcome: RefCell<Option<RenameMove>> = RefCell::new(None);
    let mut coord_error: Option<Retained<NSError>> = None;

    let run_move = || {
        // Re-check source identity right before the move to narrow any race
        // while coordination waited.
        match lstat_raw(&old_c) {
            Ok(st) if identity_from_stat(&st) == open_identity => {
                if is_immutable(st.st_flags) {
                    return RenameMove::Refused(crate::fl!("rename-locked"));
                }
            }
            Err(libc::ENOENT) => return RenameMove::Stopped(crate::fl!("rename-missing")),
            _ => return RenameMove::Stopped(crate::fl!("rename-changed")),
        }

        if let Err(result) =
            move_exclusive(old_path, &old_c, &new_c, open_identity, open_st.st_flags)
        {
            return result;
        }

        if let Some(hook) = after_move {
            hook(old_path, new_path);
        }

        // Verify the new entry still holds the revision we opened, including
        // against an in-place change while the name was moving.
        match lstat_raw(&new_c) {
            Ok(post_st) if identity_from_stat(&post_st) == open_identity => {
                // Step 5: notify coordinator and sync folder.
                coordinator.itemAtURL_didMoveToURL(&old_url, &new_url);
                if let Some(parent) = new_path.parent() {
                    let _ = sync_folder(parent);
                }
                RenameMove::Moved {
                    path: new_path.to_path_buf(),
                    identity: Some(identity_from_stat(&post_st)),
                }
            }
            _ => RenameMove::Stopped(crate::fl!("rename-unsafe")),
        }
    };

    if case_only {
        // Single-URL coordination avoids self-contention when both URLs
        // resolve to the same entry on a case-insensitive volume.
        let accessor = StackBlock::new(|_url: NonNull<NSURL>| {
            *outcome.borrow_mut() = Some(run_move());
        });
        coordinator.coordinateWritingItemAtURL_options_error_byAccessor(
            &old_url,
            NSFileCoordinatorWritingOptions::ForMoving,
            Some(&mut coord_error),
            &accessor,
        );
    } else {
        let accessor = StackBlock::new(|_from: NonNull<NSURL>, _to: NonNull<NSURL>| {
            *outcome.borrow_mut() = Some(run_move());
        });
        coordinator.coordinateWritingItemAtURL_options_writingItemAtURL_options_error_byAccessor(
            &old_url,
            NSFileCoordinatorWritingOptions::ForMoving,
            &new_url,
            NSFileCoordinatorWritingOptions::ForReplacing,
            Some(&mut coord_error),
            &accessor,
        );
    }

    let timed_out = watchdog.finish();
    drop(fd);

    if let Some(result) = outcome.into_inner() {
        return result;
    }
    if timed_out
        || coord_error
            .as_ref()
            .is_some_and(|err| err.code() == NS_USER_CANCELLED_ERROR)
    {
        return RenameMove::Refused(crate::fl!("rename-icloud-busy"));
    }
    RenameMove::Refused(crate::fl!("rename-failed"))
}

/// Only the temporary name can safely be returned to the source. A
/// replacement arriving at the public destination belongs there.
fn move_exclusive(
    old_path: &Path,
    old_c: &CString,
    new_c: &CString,
    expected: FileStamp,
    old_flags: u32,
) -> Result<(), RenameMove> {
    let Some(parent) = old_path.parent() else {
        return Err(RenameMove::Refused(crate::fl!("rename-failed")));
    };
    let mut temp_c = None;
    for _ in 0..64 {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".prev-rename-{}-{seq}.tmp", std::process::id()));
        let Some(candidate_c) = path_cstring(&candidate) else {
            return Err(RenameMove::Refused(crate::fl!("rename-failed")));
        };
        match rename_excl(old_c, &candidate_c) {
            Ok(()) => {
                temp_c = Some(candidate_c);
                break;
            }
            Err(libc::EEXIST) => continue,
            Err(err) => return Err(RenameMove::Refused(map_move_errno(err, old_flags))),
        }
    }
    let Some(temp_c) = temp_c else {
        return Err(RenameMove::Refused(crate::fl!("rename-failed")));
    };

    if !lstat_raw(&temp_c).is_ok_and(|st| identity_from_stat(&st) == expected) {
        let _ = rename_excl(&temp_c, old_c);
        return Err(RenameMove::Stopped(crate::fl!("rename-unsafe")));
    }
    match rename_excl(&temp_c, new_c) {
        Ok(()) => Ok(()),
        Err(err) => {
            // Second step failed: try to put it back at the old name exclusively.
            if !lstat_raw(&temp_c).is_ok_and(|st| identity_from_stat(&st) == expected) {
                return Err(RenameMove::Stopped(crate::fl!("rename-unsafe")));
            }
            match rename_excl(&temp_c, old_c) {
                Ok(()) => Err(RenameMove::Refused(map_move_errno(err, old_flags))),
                Err(_) => Err(RenameMove::Stopped(crate::fl!("rename-unsafe"))),
            }
        }
    }
}

fn map_move_errno(errno: i32, old_flags: u32) -> String {
    match errno {
        libc::EEXIST => crate::fl!("rename-taken"),
        libc::ENOENT => crate::fl!("rename-missing"),
        libc::ENAMETOOLONG => crate::fl!("rename-too-long"),
        libc::EROFS => crate::fl!("rename-disk-readonly"),
        libc::EPERM if is_immutable(old_flags) => crate::fl!("rename-locked"),
        libc::EACCES | libc::EPERM => crate::fl!("rename-folder-readonly"),
        _ => crate::fl!("rename-failed"),
    }
}

fn is_immutable(flags: u32) -> bool {
    (flags & (libc::UF_IMMUTABLE | libc::SF_IMMUTABLE)) != 0
}

fn identity_from_stat(st: &libc::stat) -> FileStamp {
    FileStamp {
        dev: st.st_dev as u64,
        ino: st.st_ino,
        len: st.st_size as u64,
        mtime_sec: st.st_mtime,
        mtime_nsec: st.st_mtime_nsec,
    }
}

fn path_cstring(path: &Path) -> Option<CString> {
    CString::new(path.as_os_str().as_bytes()).ok()
}

fn last_errno() -> i32 {
    io::Error::last_os_error()
        .raw_os_error()
        .unwrap_or(libc::EIO)
}

fn open_nofollow_readonly(path: &CString) -> Result<OwnedFd, i32> {
    // SAFETY: `path` is a valid NUL-terminated C string.
    let fd = unsafe {
        libc::open(
            path.as_ptr(),
            libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        Err(last_errno())
    } else {
        // SAFETY: `fd` is a freshly opened owned file descriptor.
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    }
}

fn fstat_raw(fd: i32) -> Result<libc::stat, i32> {
    let mut st = std::mem::MaybeUninit::<libc::stat>::uninit();
    // SAFETY: `fd` is valid and `st` points to writable `libc::stat` storage.
    if unsafe { libc::fstat(fd, st.as_mut_ptr()) } == 0 {
        // SAFETY: `fstat` initialized `st`.
        Ok(unsafe { st.assume_init() })
    } else {
        Err(last_errno())
    }
}

fn lstat_raw(path: &CString) -> Result<libc::stat, i32> {
    let mut st = std::mem::MaybeUninit::<libc::stat>::uninit();
    // SAFETY: `path` is NUL-terminated and `st` points to writable storage.
    if unsafe { libc::lstat(path.as_ptr(), st.as_mut_ptr()) } == 0 {
        // SAFETY: `lstat` initialized `st`.
        Ok(unsafe { st.assume_init() })
    } else {
        Err(last_errno())
    }
}

fn rename_excl(from: &CString, to: &CString) -> Result<(), i32> {
    // SAFETY: `from` and `to` are valid NUL-terminated C strings.
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) } == 0 {
        Ok(())
    } else {
        Err(last_errno())
    }
}

/// Proves that `new_path` resolves to the exact same directory entry as
/// `old_path` on a case-insensitive volume (ruling out separate files and hard
/// links to the same inode).
fn is_same_entry_case_only(
    open_fd: i32,
    old_path: &Path,
    new_path: &Path,
    open_st: &libc::stat,
) -> bool {
    if old_path.parent() != new_path.parent() || old_path.file_name() == new_path.file_name() {
        return false;
    }
    // SAFETY: `open_fd` is an open descriptor on the file's volume.
    if unsafe { libc::fpathconf(open_fd, libc::_PC_CASE_SENSITIVE) } != 0 {
        return false;
    }
    let Some(old_c) = path_cstring(old_path) else {
        return false;
    };
    let Some(new_c) = path_cstring(new_path) else {
        return false;
    };
    let Ok(new_st) = lstat_raw(&new_c) else {
        return false;
    };
    if new_st.st_dev != open_st.st_dev || new_st.st_ino != open_st.st_ino {
        return false;
    }
    let Some(old_disk_name) = disk_entry_name(&old_c) else {
        return false;
    };
    let Some(new_disk_name) = disk_entry_name(&new_c) else {
        return false;
    };
    old_disk_name == new_disk_name
}

/// Reads the exact on-disk directory entry name (`ATTR_CMN_NAME`) without
/// following a final symlink.
fn disk_entry_name(path: &CString) -> Option<Vec<u8>> {
    #[repr(C)]
    struct NameAttrBuf {
        length: u32,
        name_ref: libc::attrreference_t,
        data: [u8; 1024],
    }

    let mut attrs = libc::attrlist {
        bitmapcount: libc::ATTR_BIT_MAP_COUNT,
        reserved: 0,
        commonattr: libc::ATTR_CMN_NAME,
        volattr: 0,
        dirattr: 0,
        fileattr: 0,
        forkattr: 0,
    };
    let mut buf = NameAttrBuf {
        length: 0,
        name_ref: libc::attrreference_t {
            attr_dataoffset: 0,
            attr_length: 0,
        },
        data: [0; 1024],
    };
    let buf_size = std::mem::size_of::<NameAttrBuf>();
    // SAFETY: `path` is NUL-terminated, `attrs` requests only `ATTR_CMN_NAME`,
    // and `buf` provides `buf_size` writable bytes.
    let rc = unsafe {
        libc::getattrlist(
            path.as_ptr(),
            std::ptr::from_mut(&mut attrs).cast(),
            std::ptr::from_mut(&mut buf).cast(),
            buf_size,
            libc::FSOPT_NOFOLLOW,
        )
    };
    if rc != 0 {
        return None;
    }
    let ref_offset = std::mem::offset_of!(NameAttrBuf, name_ref);
    let start = ref_offset.checked_add_signed(buf.name_ref.attr_dataoffset as isize)?;
    let len = buf.name_ref.attr_length as usize;
    let total = (buf.length as usize).min(buf_size);
    let end = start.checked_add(len)?;
    if end > total {
        return None;
    }
    // SAFETY: `buf` is a `#[repr(C)]` struct of plain integer/byte fields with
    // no padding after `name_ref`, and `[start..end]` is within `buf_size`.
    let raw =
        unsafe { std::slice::from_raw_parts(std::ptr::from_ref(&buf).cast::<u8>(), buf_size) };
    let bytes = &raw[start..end];
    let bytes = bytes.strip_suffix(&[0]).unwrap_or(bytes);
    Some(bytes.to_vec())
}

fn sync_folder(folder: &Path) -> io::Result<()> {
    match std::fs::File::open(folder) {
        Ok(dir) => dir.sync_all(),
        // macOS TCC can allow renaming a file inside Documents/Desktop while
        // denying opening the parent directory itself.
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => Ok(()),
        Err(error) => Err(error),
    }
}

/// Calls `-[NSFileCoordinator cancel]` from a helper thread if coordination
/// does not finish within `timeout`, and always joins that thread before drop.
struct CancelHandle(usize);

// SAFETY: Apple documents `-[NSFileCoordinator cancel]` as safe to invoke from
// any thread. `Watchdog` joins the thread before the coordinator is dropped.
unsafe impl Send for CancelHandle {}

impl CancelHandle {
    fn new(coordinator: &NSFileCoordinator) -> Self {
        Self(std::ptr::from_ref(coordinator) as usize)
    }

    fn cancel(&self) {
        // SAFETY: `Watchdog` keeps the coordinator alive until joined.
        let coordinator = unsafe { &*(self.0 as *const NSFileCoordinator) };
        coordinator.cancel();
    }
}

struct Watchdog {
    done: Arc<(Mutex<bool>, Condvar)>,
    cancelled: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Watchdog {
    fn start(coordinator: &NSFileCoordinator, timeout: Duration) -> Self {
        let done = Arc::new((Mutex::new(false), Condvar::new()));
        let cancelled = Arc::new(AtomicBool::new(false));
        let done_bg = Arc::clone(&done);
        let cancelled_bg = Arc::clone(&cancelled);
        let handle = CancelHandle::new(coordinator);
        let thread = std::thread::Builder::new()
            .name("prev-rename-timeout".into())
            .spawn(move || {
                let (lock, cvar) = &*done_bg;
                let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                let (guard, wait) = cvar
                    .wait_timeout_while(guard, timeout, |finished| !*finished)
                    .unwrap_or_else(|e| e.into_inner());
                if !*guard && wait.timed_out() {
                    cancelled_bg.store(true, Ordering::SeqCst);
                    handle.cancel();
                }
            })
            .ok();
        Self {
            done,
            cancelled,
            thread,
        }
    }

    fn finish(mut self) -> bool {
        self.stop_and_join();
        self.cancelled.load(Ordering::SeqCst)
    }

    fn stop_and_join(&mut self) {
        let (lock, cvar) = &*self.done;
        *lock.lock().unwrap_or_else(|e| e.into_inner()) = true;
        cvar.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        self.stop_and_join();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::path::PathBuf;

    fn canonical_temp() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        (dir, root)
    }

    #[test]
    fn renames_clean_file_preserving_inode_and_updating_identity() {
        let (_dir, root) = canonical_temp();
        let old = root.join("paper.pdf");
        let new = root.join("Blue Cove.pdf");
        std::fs::write(&old, b"%PDF-1.7 test").unwrap();
        let before = FileStamp::of_path(&old).unwrap();

        let result = rename_file(&old, &new, Some(before));
        let RenameMove::Moved { path, identity } = result else {
            panic!("expected Moved, got {result:?}");
        };
        assert_eq!(path, new);
        assert!(!old.exists());
        assert_eq!(std::fs::read(&new).unwrap(), b"%PDF-1.7 test");
        let after = FileStamp::of_path(&new).unwrap();
        assert_eq!(identity, Some(after));
        assert_eq!((after.dev, after.ino), (before.dev, before.ino));
    }

    #[test]
    fn refuses_taken_file_directory_and_hard_link_without_touching_either() {
        let (_dir, root) = canonical_temp();
        let old = root.join("student_a.pdf");
        let other = root.join("student_b.pdf");
        let folder = root.join("taken.pdf");
        let hardlink = root.join("link.pdf");
        std::fs::write(&old, b"student A").unwrap();
        std::fs::write(&other, b"student B").unwrap();
        std::fs::create_dir(&folder).unwrap();
        std::fs::hard_link(&old, &hardlink).unwrap();

        let before = FileStamp::of_path(&old).unwrap();
        let other_ino = std::fs::symlink_metadata(&other).unwrap().ino();

        for target in [&other, &folder, &hardlink, &root.join("LINK.PDF")] {
            let result = rename_file(&old, target, Some(before));
            assert_eq!(
                result,
                RenameMove::Refused(crate::fl!("rename-taken")),
                "target {}",
                target.display()
            );
        }
        assert_eq!(std::fs::read(&old).unwrap(), b"student A");
        assert_eq!(std::fs::read(&other).unwrap(), b"student B");
        assert_eq!(std::fs::symlink_metadata(&other).unwrap().ino(), other_ino);
        assert!(folder.is_dir());
        assert!(hardlink.is_file());
    }

    #[test]
    fn refuses_when_external_app_replaced_rewrote_symlinked_or_deleted_file() {
        let (_dir, root) = canonical_temp();
        let old = root.join("student.pdf");
        let new = root.join("graded.pdf");
        std::fs::write(&old, b"original paper").unwrap();
        let before = FileStamp::of_path(&old).unwrap();

        // Wholesale replacement (different inode).
        let incoming = root.join("incoming.pdf");
        std::fs::write(&incoming, b"other student").unwrap();
        std::fs::rename(&incoming, &old).unwrap();
        let ext_ino = std::fs::symlink_metadata(&old).unwrap().ino();
        assert_eq!(
            rename_file(&old, &new, Some(before)),
            RenameMove::Stopped(crate::fl!("rename-changed"))
        );
        assert!(!new.exists());
        assert_eq!(std::fs::read(&old).unwrap(), b"other student");
        assert_eq!(std::fs::symlink_metadata(&old).unwrap().ino(), ext_ino);

        // Symlink swap (O_NOFOLLOW -> ELOOP).
        let real = root.join("target.pdf");
        std::fs::write(&real, b"symlink target").unwrap();
        std::fs::remove_file(&old).unwrap();
        std::os::unix::fs::symlink(&real, &old).unwrap();
        assert_eq!(
            rename_file(&old, &new, Some(before)),
            RenameMove::Stopped(crate::fl!("rename-changed"))
        );
        assert!(!new.exists());

        // Missing file (ENOENT).
        std::fs::remove_file(&old).unwrap();
        assert_eq!(
            rename_file(&old, &new, Some(before)),
            RenameMove::Stopped(crate::fl!("rename-missing"))
        );
        assert!(!new.exists());
    }

    #[test]
    fn case_only_rename_on_case_insensitive_apfs_updates_exact_spelling() {
        let (_dir, root) = canonical_temp();
        let old = root.join("quiz.pdf");
        let new = root.join("Quiz.pdf");
        std::fs::write(&old, b"quiz bytes").unwrap();
        let before = FileStamp::of_path(&old).unwrap();

        let result = rename_file(&old, &new, Some(before));
        let RenameMove::Moved { path, identity } = result else {
            panic!("expected Moved, got {result:?}");
        };
        assert_eq!(path, new);
        let names: Vec<String> = std::fs::read_dir(&root)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["Quiz.pdf"]);
        let after = FileStamp::of_path(&new).unwrap();
        assert_eq!(identity, Some(after));
        assert_eq!((after.dev, after.ino), (before.dev, before.ino));
    }

    #[test]
    fn refuses_finder_locked_and_readonly_folder() {
        let (_dir, root) = canonical_temp();
        let old = root.join("locked.pdf");
        let new = root.join("renamed.pdf");
        std::fs::write(&old, b"locked bytes").unwrap();
        let old_c = path_cstring(&old).unwrap();
        assert_eq!(
            unsafe { libc::chflags(old_c.as_ptr(), libc::UF_IMMUTABLE) },
            0
        );
        let before = FileStamp::of_path(&old).unwrap();

        let locked = rename_file(&old, &new, Some(before));
        assert_eq!(unsafe { libc::chflags(old_c.as_ptr(), 0) }, 0);
        assert_eq!(locked, RenameMove::Refused(crate::fl!("rename-locked")));
        assert!(!new.exists());
        assert_eq!(std::fs::read(&old).unwrap(), b"locked bytes");

        // Read-only folder.
        let before = FileStamp::of_path(&old).unwrap();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o555)).unwrap();
        let ro = rename_file(&old, &new, Some(before));
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            ro,
            RenameMove::Refused(crate::fl!("rename-folder-readonly"))
        );
        assert!(!new.exists());
        assert_eq!(std::fs::read(&old).unwrap(), b"locked bytes");
    }

    #[test]
    fn source_replaced_after_check_returns_to_its_original_name() {
        let (_dir, root) = canonical_temp();
        let old = root.join("orig.pdf");
        let saved = root.join("kept.pdf");
        let new = root.join("dest.pdf");
        std::fs::write(&old, b"original").unwrap();
        let before = FileStamp::of_path(&old).unwrap();
        std::fs::rename(&old, &saved).unwrap();
        std::fs::write(&old, b"other").unwrap();
        let result = move_exclusive(
            &old,
            &path_cstring(&old).unwrap(),
            &path_cstring(&new).unwrap(),
            before,
            0,
        );
        assert!(matches!(result, Err(RenameMove::Stopped(_))));
        assert_eq!(std::fs::read(old).unwrap(), b"other");
        assert_eq!(std::fs::read(saved).unwrap(), b"original");
        assert!(!new.exists());
    }

    #[test]
    fn replacement_after_move_stays_at_its_own_name_and_stops_writes() {
        let (_dir, root) = canonical_temp();
        let old = root.join("orig.pdf");
        let new = root.join("dest.pdf");
        std::fs::write(&old, b"original").unwrap();
        let before = FileStamp::of_path(&old).unwrap();

        let hook = |_old: &Path, moved_to: &Path| {
            std::fs::rename(moved_to, root.join("kept.pdf")).unwrap();
            let rogue = moved_to.with_file_name("rogue.pdf");
            std::fs::write(&rogue, b"swapped in").unwrap();
            std::fs::rename(&rogue, moved_to).unwrap();
        };
        let result = rename_file_impl(&old, &new, Some(before), COORDINATION_TIMEOUT, Some(&hook));
        assert_eq!(result, RenameMove::Stopped(crate::fl!("rename-unsafe")));
        assert_eq!(std::fs::read(root.join("kept.pdf")).unwrap(), b"original");
        assert_eq!(std::fs::read(new).unwrap(), b"swapped in");
        assert!(!old.exists());
    }

    #[test]
    fn concurrent_racer_cannot_be_overwritten_by_rename_excl() {
        let (_dir, root) = canonical_temp();
        let old = root.join("a.pdf");
        let target = root.join("race.pdf");
        std::fs::write(&old, b"from A").unwrap();
        let before = FileStamp::of_path(&old).unwrap();

        // Pre-create from another thread right before moving.
        let target_bg = target.clone();
        let handle = std::thread::spawn(move || {
            std::fs::write(&target_bg, b"from racer").unwrap();
        });
        handle.join().unwrap();

        let result = rename_file(&old, &target, Some(before));
        assert_eq!(result, RenameMove::Refused(crate::fl!("rename-taken")));
        assert_eq!(std::fs::read(&target).unwrap(), b"from racer");
        assert_eq!(std::fs::read(&old).unwrap(), b"from A");
    }
}
