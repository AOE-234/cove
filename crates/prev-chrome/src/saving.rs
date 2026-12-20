//! How far a document window is from having every edit it shows in its
//! file, for closing, quitting and sharing, which wait for the writes to
//! finish.

use std::path::Path;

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

/// Guarded photo saves and picture exports, including rendered Markdown.
pub mod picture {
    use crate::i18n::Describe;
    use prev_image::ImageFormat;
    use prev_image::decode::Frame;
    use prev_image::encode::{self, SaveFormat};
    use prev_store::versions::VersionStore;
    use std::path::Path;
    use std::sync::Arc;

    /// Guarded writes for a decoded image share the revision they last put on disk.
    #[derive(Debug, Clone)]
    pub struct Revision(Arc<std::sync::Mutex<prev_store::atomic::FileIdentity>>);

    impl Revision {
        pub fn new(identity: prev_store::atomic::FileIdentity) -> Self {
            Self(Arc::new(std::sync::Mutex::new(identity)))
        }

        pub fn snapshot(&self) -> Option<prev_store::atomic::FileIdentity> {
            self.0.try_lock().ok().map(|identity| identity.clone())
        }

        pub fn matches(&self, path: &Path) -> bool {
            self.0
                .try_lock()
                .is_ok_and(|identity| identity.require_at(path).is_ok())
        }

        pub fn write(
            &self,
            path: &Path,
            keep_original: bool,
            edit: impl FnOnce(Vec<u8>) -> Result<Vec<u8>, String>,
        ) -> Result<(), String> {
            let mut identity = self.0.lock().map_err(|error| save_failed(path, error))?;
            identity
                .require_at(path)
                .map_err(|error| save_failed(path, error))?;
            let original = std::fs::read(path).map_err(|error| read_failed(path, error))?;
            let bytes = edit(original)?;
            identity
                .require_at(path)
                .map_err(|error| save_failed(path, error))?;
            keep_version(path, keep_original)?;
            *identity = prev_store::atomic::write_if_unchanged(path, &bytes, Some(&identity))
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
                        save_failed(path, error)
                    }
                })?;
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
            return revision.write(path, keep_original, |original| {
                let bytes = prev_image::apple::encode_heic(frame, Some(original))
                    .map_err(|error| error.describe())?;
                check_picture(&bytes, format, frame)?;
                Ok(bytes)
            });
        }
        let encoded = encode::encode(frame, format).map_err(|error| error.describe())?;
        revision.write(path, keep_original, |original| {
            Ok(encode::carry_metadata(&original, encoded))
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

    /// Writes `frame` to `target` in `format`, with the details (caption,
    /// keywords, location) of the file at `original`. The copy is made whole
    /// first and must read back as a picture of the same size; then it is
    /// written beside `target`, read back, and only then put in its place, so
    /// a copy that cannot be made leaves a file already at `target` as it was.
    /// Writes `frame` to `target` in `format`, compositing onto `matte` if the
    /// destination format does not store transparency (such as JPEG).
    pub fn export_with_matte(
        original: &Path,
        frame: &Frame,
        target: &Path,
        format: SaveFormat,
        matte: [u8; 3],
    ) -> Result<(), String> {
        let same = crate::saving::same_file(target, original);
        let encoded =
            encode::encode_with_matte(frame, format, matte).map_err(|error| error.describe())?;
        let bytes = match std::fs::read(original) {
            Ok(original) => encode::carry_metadata(&original, encoded),
            Err(_) => encoded,
        };
        check_picture(&bytes, format, frame)?;
        if same {
            keep_version(target, true)?;
        }
        prev_store::atomic::write_checked(target, &bytes)
            .map_err(|error| crate::fl!("export-failed", error = error.to_string()))
    }

    pub fn export(
        original: &Path,
        frame: &Frame,
        target: &Path,
        format: SaveFormat,
    ) -> Result<(), String> {
        export_revision(original, frame, target, format, None)
    }

    pub fn export_revision(
        original: &Path,
        frame: &Frame,
        target: &Path,
        format: SaveFormat,
        revision: Option<&Revision>,
    ) -> Result<(), String> {
        let same = crate::saving::same_file(target, original);
        let encoded = encode::encode(frame, format).map_err(|error| error.describe())?;
        if same && let Some(revision) = revision {
            return revision.write(target, true, |original| {
                let bytes = encode::carry_metadata(&original, encoded);
                check_picture(&bytes, format, frame)?;
                Ok(bytes)
            });
        }
        let bytes = match std::fs::read(original) {
            Ok(original) => encode::carry_metadata(&original, encoded),
            Err(_) => encoded,
        };
        check_picture(&bytes, format, frame)?;
        if same {
            keep_version(target, true)?;
        }
        prev_store::atomic::write_checked(target, &bytes)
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
}
