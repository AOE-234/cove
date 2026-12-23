use iced::{Task, window};
use prev::app::*;
use prev::filetype::{self, FileKind};
use prev::image::window::{self as image_window, Source};
use prev::pdf::window::{self as pdf_window, PdfWindow};
use prev::saving::SaveState;
use prev::shortcuts::Action;
use prev_store::settings::Settings;
use std::path::{Path, PathBuf};

pub mod save;
pub use save::SaveDriver;
pub mod drop_window;
pub mod place;
pub use place::AppHarness;
pub mod formats;
pub mod reading;

/// Give test documents the same spelling as paths returned by the open
/// worker, even when the temporary folder is reached by a link or a shortened
/// name (`RUNNER~1`).
pub fn test_folder() -> tempfile::TempDir {
    test_folder_in(&std::env::temp_dir())
}

pub fn test_folder_in(parent: &Path) -> tempfile::TempDir {
    tempfile::tempdir_in(prev_store::paths::canonical(parent)).unwrap()
}

/// Loads the app's interface and reading fonts once for the whole test binary
/// so parallel tests never mutate the global `font_system()` mid-frame.
pub fn load_test_fonts() {
    static FONTS: std::sync::Once = std::sync::Once::new();
    FONTS.call_once(|| {
        let mut system = iced::advanced::graphics::text::font_system()
            .write()
            .unwrap();
        for font in prev::ui::font::files().chain(prev::ui::reading::fonts()) {
            system.load_font(font);
        }
    });
}

/// Taken by every test that writes the shared bookmark file, so their saves
/// (load, change, save) never interleave and drop each other's bookmarks.
static BOOKMARK_FILE: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn bookmark_file_lock() -> std::sync::MutexGuard<'static, ()> {
    BOOKMARK_FILE
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
}

mod images;
pub use images::ImageFixture;

/// `path` with its links resolved, written as Cove itself writes it.
pub fn real_path(path: impl AsRef<Path>) -> PathBuf {
    let path = path.as_ref();
    assert!(path.exists(), "{} is missing", path.display());
    prev_store::paths::canonical(path)
}

/// Makes `link` a symbolic link to the file at `original`.
pub fn link(original: &Path, link: &Path) {
    std::os::windows::fs::symlink_file(original, link).unwrap();
}

/// Where the file that was at `original` lies in the Recycle Bin. Beside
/// each file Windows keeps a small note of where it was. Each person has a
/// folder there, except on a stick, which knows of no persons.
pub fn recycled(original: &Path) -> Option<PathBuf> {
    let drive = original.components().next()?;
    let bin = PathBuf::from(format!("{}\\$Recycle.Bin", drive.as_os_str().display()));
    let was: Vec<u8> = original
        .to_str()?
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let persons = std::fs::read_dir(&bin).ok()?.flatten();
    for folder in persons.map(|person| person.path()).chain([bin]) {
        for note in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let name = note.file_name().to_string_lossy().into_owned();
            if let Some(rest) = name.strip_prefix("$I")
                && std::fs::read(note.path())
                    .is_ok_and(|note| note.windows(was.len()).any(|part| part == was))
            {
                return Some(note.path().with_file_name(format!("$R{rest}")));
            }
        }
    }
    None
}

/// The disk's own number for the file at `path`, which a rename keeps and a
/// new file does not have.
pub fn file_number(path: &Path) -> u64 {
    prev_windows::files::at(path).unwrap().0.id
}

/// Whether the disk gives files numbers. A USB stick's format does not.
pub fn numbers_files(path: &Path) -> bool {
    prev_windows::files::at(path).unwrap().0.volume != 0
}

/// An ordinary disposable document in a canonical, private folder.
pub fn file_in_folder(name: &str, bytes: impl AsRef<[u8]>) -> (tempfile::TempDir, PathBuf) {
    let folder = test_folder();
    let path = real_path(folder.path()).join(name);
    std::fs::write(&path, bytes).unwrap();
    (folder, path)
}
