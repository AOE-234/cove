//! How far a document window is from having every edit it shows in its
//! file, for closing, quitting and sharing, which wait for the writes to
//! finish.

use prev_pdf::worker::FileStamp;
use prev_store::atomic::FileIdentity;
use std::path::Path;

pub fn pdf_file_identity(stamp: FileStamp) -> FileIdentity {
    FileIdentity {
        len: stamp.len,
        dev: stamp.dev,
        ino: stamp.ino,
        mtime_sec: stamp.mtime_sec,
        mtime_nsec: stamp.mtime_nsec,
    }
}

pub fn pdf_file_stamp(file: FileIdentity) -> FileStamp {
    FileStamp {
        len: file.len,
        dev: file.dev,
        ino: file.ino,
        mtime_sec: file.mtime_sec,
        mtime_nsec: file.mtime_nsec,
    }
}

/// What a window's file lacks of what the window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveState {
    /// Nothing, as far as the window can tell.
    Saved,
    /// Edits wait for a save that has not been asked for yet.
    Owed,
    /// A save is under way.
    Saving,
    /// The last save failed: the edits are only in the window.
    Failed,
}

pub fn save_error(path: &Path, error: std::io::Error) -> String {
    if error.kind() == std::io::ErrorKind::NotFound
        && path
            .parent()
            .is_some_and(|p| matches!(p.try_exists(), Ok(false)))
    {
        crate::fl!("save-missing-folder")
    } else {
        error.to_string()
    }
}

/// Whether `a` and `b` name the same file, however spelt: through a
/// link, another name for a folder, or a second name for the file.
pub fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(a), Ok(b)) => {
            use std::os::unix::fs::MetadataExt;
            (a.dev(), a.ino()) == (b.dev(), b.ino())
        }
        _ => false,
    }
}

/// Whether `path` is locked in Finder (Get Info > Locked), which no app
/// may write over: a save refused for that says so.
pub fn locked_in_finder(path: &Path) -> bool {
    use std::os::darwin::fs::MetadataExt;
    std::fs::metadata(path)
        .is_ok_and(|metadata| metadata.st_flags() & (libc::UF_IMMUTABLE | libc::SF_IMMUTABLE) != 0)
}

/// Whether writing `path` failed with `error` because the file is locked
/// in Finder.
pub fn refused_as_locked(path: &Path, error: &std::io::Error) -> bool {
    error.kind() == std::io::ErrorKind::PermissionDenied && locked_in_finder(path)
}

/// A file opened in multiple independent readers may have one pending edit
/// session at a time. Keep ownership through asynchronous saves and recovery.
/// Closing the writer drops its ticket. Peers consume a successful save before
/// they can start editing the next revision.
pub struct SharedFile<T> {
    group: std::rc::Rc<std::cell::RefCell<SharedState<T>>>,
    ticket: std::rc::Rc<()>,
    seen: u64,
}

struct SharedState<T> {
    writer: std::rc::Weak<()>,
    revision: u64,
    saved: Option<T>,
}

impl<T> Default for SharedFile<T> {
    fn default() -> Self {
        Self {
            group: std::rc::Rc::new(std::cell::RefCell::new(SharedState {
                writer: Default::default(),
                revision: 0,
                saved: None,
            })),
            ticket: Default::default(),
            seen: 0,
        }
    }
}

impl<T> SharedFile<T> {
    pub fn shared(&self) -> bool {
        std::rc::Rc::strong_count(&self.group) > 1
    }

    pub fn another_view(&self) -> Self {
        Self {
            group: self.group.clone(),
            ticket: Default::default(),
            seen: self.seen,
        }
    }

    pub fn acquire(&self) -> bool {
        let mut state = self.group.borrow_mut();
        if state.revision != self.seen {
            return false;
        }
        if let Some(writer) = state.writer.upgrade() {
            return std::rc::Rc::ptr_eq(&writer, &self.ticket);
        }
        state.writer = std::rc::Rc::downgrade(&self.ticket);
        true
    }

    pub fn release(&self) {
        let mut state = self.group.borrow_mut();
        if state.writer.ptr_eq(&std::rc::Rc::downgrade(&self.ticket)) {
            state.writer = Default::default();
        }
    }

    pub fn another_writer(&self) -> bool {
        let state = self.group.borrow();
        state.revision != self.seen
            || state
                .writer
                .upgrade()
                .is_some_and(|owner| !std::rc::Rc::ptr_eq(&owner, &self.ticket))
    }

    pub fn publish(&mut self, saved: T) {
        let mut state = self.group.borrow_mut();
        state.revision += 1;
        state.saved = Some(saved);
        self.seen = state.revision;
    }

    pub fn update(&mut self) -> Option<T>
    where
        T: Clone,
    {
        let state = self.group.borrow();
        if state.revision == self.seen {
            return None;
        }
        self.seen = state.revision;
        state.saved.clone()
    }
}

/// Tells the versions of `path` that Cove's own save replaced its file. One
/// that cannot be told only stops being offered.
pub fn follow_versions(
    path: &Path,
    before: &prev_store::atomic::FileIdentity,
    after: &prev_store::atomic::FileIdentity,
) {
    if let Some(store) = prev_store::versions::VersionStore::default_location() {
        let _ = store.wrote(path, before, after);
    }
}

/// Guarded photo saves and picture exports, including rendered Markdown.
pub mod picture {
    use crate::i18n::Describe;
    use prev_image::ImageFormat;
    use prev_image::decode::Frame;
    use prev_image::encode::{self, SaveFormat};
    use prev_store::atomic::{ExportTarget, FileIdentity};
    use prev_store::versions::VersionStore;
    use std::path::Path;
    use std::sync::Arc;

    /// Guarded writes for a decoded image share the revision they last put on disk.
    #[derive(Debug, Clone)]
    pub struct Revision(Arc<std::sync::Mutex<prev_store::atomic::FileIdentity>>);

    /// What stands at a photo's path now, against the file it was read from.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum OnDisk {
        Same,
        Changed,
        /// Cove is reading or writing it, so nobody can tell yet.
        Busy,
    }

    impl Revision {
        pub fn new(identity: prev_store::atomic::FileIdentity) -> Self {
            Self(Arc::new(std::sync::Mutex::new(identity)))
        }

        pub fn snapshot(&self) -> Option<prev_store::atomic::FileIdentity> {
            self.0.try_lock().ok().map(|identity| identity.clone())
        }

        pub fn on_disk(&self, path: &Path) -> OnDisk {
            match self.0.try_lock() {
                Ok(identity) if identity.require_at(path).is_ok() => OnDisk::Same,
                Err(std::sync::TryLockError::WouldBlock) => OnDisk::Busy,
                _ => OnDisk::Changed,
            }
        }

        /// A guard asks this. It must not go on before the file is known.
        pub fn matches(&self, path: &Path) -> bool {
            self.on_disk(path) == OnDisk::Same
        }

        /// Read metadata only from the file the pixels came from, even
        /// when a sync client changes the name between lookup and open.
        pub fn read(&self, path: &Path) -> Option<Vec<u8>> {
            self.0.lock().ok()?.read_current(path).ok()
        }

        /// `chosen` is what the reader agreed to replace, when a picker asked.
        pub fn write(
            &self,
            path: &Path,
            keep_original: bool,
            chosen: Option<&FileIdentity>,
            edit: impl FnOnce(Vec<u8>) -> Result<Vec<u8>, String>,
        ) -> Result<(), String> {
            let mut identity = self.0.lock().map_err(|error| save_failed(path, error))?;
            if chosen.is_some_and(|picked| *picked != *identity) {
                return Err(crate::fl!("rename-changed"));
            }
            let original = identity
                .read_current(path)
                .map_err(|error| save_failed(path, super::save_error(path, error)))?;
            let bytes = edit(original)?;
            identity
                .require_at(path)
                .map_err(|error| save_failed(path, super::save_error(path, error)))?;
            keep_version(path, keep_original)?;
            let written = prev_store::atomic::write_if_unchanged(path, &bytes, Some(&identity))
                .map_err(|error| {
                    // A photo locked in Finder. The window tries
                    // again at the next save, so unlocking it is the way on.
                    if crate::saving::refused_as_locked(path, &error) {
                        let name = path.file_name().unwrap_or(path.as_os_str());
                        crate::fl!(
                            "image-save-failed-locked",
                            name = name.to_string_lossy().into_owned()
                        )
                    } else {
                        save_failed(path, super::save_error(path, error))
                    }
                })?;
            crate::saving::follow_versions(path, &identity, &written);
            *identity = written;
            Ok(())
        }
    }

    /// Writes an edited image over its file: keeps the original as a version
    /// first (once per session), carries the metadata over, writes atomically.
    pub fn save_in_place(
        path: &Path,
        frame: &Frame,
        format: SaveFormat,
        keep_original: bool,
    ) -> Result<(), String> {
        let identity = prev_store::atomic::FileIdentity::of_path(path)
            .map_err(|error| read_failed(path, error))?;
        save_revision(&Revision::new(identity), path, frame, format, keep_original)
    }

    pub fn save_revision(
        revision: &Revision,
        path: &Path,
        frame: &Frame,
        format: SaveFormat,
        keep_original: bool,
    ) -> Result<(), String> {
        if format == SaveFormat::Heic {
            return revision.write(path, keep_original, None, |original| {
                let bytes = prev_image::apple::encode_heic(frame, Some(original))
                    .map_err(|error| error.describe())?;
                check_picture(&bytes, format, frame)?;
                Ok(bytes)
            });
        }
        let encoded = encode::encode(frame, format).map_err(|error| error.describe())?;
        revision.write(path, keep_original, None, |original| {
            let bytes = encode::carry_metadata(&original, encoded);
            #[cfg(test)]
            let bytes = tests::written(bytes);
            check_picture(&bytes, format, frame)?;
            Ok(bytes)
        })
    }

    fn read_failed(path: &Path, error: impl std::fmt::Display) -> String {
        crate::fl!(
            "image-read-failed",
            path = path.display().to_string(),
            error = error.to_string()
        )
    }

    fn save_failed(path: &Path, error: impl std::fmt::Display) -> String {
        crate::fl!(
            "image-save-failed",
            path = path.display().to_string(),
            error = error.to_string()
        )
    }

    /// Keeps the file at `path` as a version first, when `keep_original`.
    fn keep_version(path: &Path, keep_original: bool) -> Result<(), String> {
        if keep_original && let Some(store) = VersionStore::default_location() {
            store.keep(path).map_err(|error| {
                crate::fl!("image-keep-original-failed", error = error.to_string())
            })?;
        }
        Ok(())
    }

    /// Writes a drawing, which has no photo details to copy, onto `matte`
    /// if the format does not store transparency (such as JPEG).
    pub fn export_with_matte(
        frame: &Frame,
        target: &ExportTarget,
        format: SaveFormat,
        matte: [u8; 3],
    ) -> Result<(), String> {
        let bytes =
            encode::encode_with_matte(frame, format, matte).map_err(|error| error.describe())?;
        check_picture(&bytes, format, frame)?;
        target
            .write(&bytes)
            .map_err(|error| crate::fl!("export-failed", error = error.to_string()))
    }

    /// Writes a copy with the details (caption, keywords, location) of the
    /// loaded photo, or without them once another file has its name.
    pub fn export_revision(
        original: &Path,
        frame: &Frame,
        target: &ExportTarget,
        format: SaveFormat,
        revision: Option<&Revision>,
    ) -> Result<(), String> {
        let encoded = encode::encode(frame, format).map_err(|error| error.describe())?;
        if crate::saving::same_file(target, original) || &**target == original {
            let revision = revision.ok_or_else(|| crate::fl!("rename-changed"))?;
            let chosen = target
                .expected()
                .map_err(|e| e.to_string())?
                .ok_or_else(|| crate::fl!("rename-changed"))?;
            return revision.write(target, true, Some(chosen), |original| {
                let bytes = encode::carry_metadata(&original, encoded);
                check_picture(&bytes, format, frame)?;
                Ok(bytes)
            });
        }
        let bytes = match revision.and_then(|r| r.read(original)) {
            Some(source) => encode::carry_metadata(&source, encoded),
            None => encoded,
        };
        check_picture(&bytes, format, frame)?;
        target
            .write(&bytes)
            .map_err(|error| crate::fl!("export-failed", error = error.to_string()))
    }

    /// Whether `bytes`, written in `format`, read back as a picture the size
    /// of `frame`.
    fn check_picture(bytes: &[u8], format: SaveFormat, frame: &Frame) -> Result<(), String> {
        let read_as = match format {
            SaveFormat::Png => ImageFormat::Png,
            SaveFormat::Jpeg { .. } => ImageFormat::Jpeg,
            SaveFormat::WebP => ImageFormat::WebP,
            SaveFormat::Tiff => ImageFormat::Tiff,
            SaveFormat::Bmp => ImageFormat::Bmp,
            SaveFormat::Heic => ImageFormat::Heif,
        };
        let failed = |why: String| crate::fl!("export-failed", error = why);
        let decoded =
            prev_image::decode::decode(bytes, read_as).map_err(|error| failed(error.describe()))?;
        if (decoded.width(), decoded.height()) != (frame.width, frame.height) {
            return Err(failed(
                "the copy did not come out the size of the picture".into(),
            ));
        }
        Ok(())
    }
    #[cfg(test)]
    mod tests {
        use super::*;

        thread_local! {
            static CUT_SHORT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        }

        pub(super) fn written(mut bytes: Vec<u8>) -> Vec<u8> {
            if CUT_SHORT.get() {
                bytes.truncate(bytes.len() / 3);
            }
            bytes
        }

        /// A picture that came out damaged never takes the place of the photo.
        #[test]
        fn a_photo_written_badly_leaves_the_original_alone() {
            let dir = tempfile::tempdir().unwrap();
            let frame = |shade| Frame {
                width: 40,
                height: 30,
                pixels: (0..40 * 30)
                    .flat_map(|at: u32| [shade, at as u8, (at / 7) as u8, 255])
                    .collect(),
                delay: std::time::Duration::ZERO,
            };
            for (name, format) in [
                ("a.png", SaveFormat::Png),
                ("b.jpg", SaveFormat::Jpeg { quality: 90 }),
                ("c.webp", SaveFormat::WebP),
                ("d.tiff", SaveFormat::Tiff),
                ("e.bmp", SaveFormat::Bmp),
            ] {
                let path = dir.path().join(name);
                std::fs::write(&path, encode::encode(&frame(20), format).unwrap()).unwrap();
                let original = std::fs::read(&path).unwrap();
                CUT_SHORT.set(true);
                let refused = save_in_place(&path, &frame(200), format, false);
                CUT_SHORT.set(false);
                assert!(refused.is_err(), "{name}");
                assert_eq!(std::fs::read(&path).unwrap(), original, "{name}");
                save_in_place(&path, &frame(200), format, false).unwrap();
                assert_ne!(std::fs::read(&path).unwrap(), original, "{name}");
            }
        }
    }
}
