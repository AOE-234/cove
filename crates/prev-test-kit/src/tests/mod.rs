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
pub mod numbered;
pub mod reading;

/// Give test documents the same spelling as paths returned by the open
/// worker, even when TMPDIR runs through /var or another directory link.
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

/// An ordinary disposable document in a canonical, private folder.
pub fn file_in_folder(name: &str, bytes: impl AsRef<[u8]>) -> (tempfile::TempDir, PathBuf) {
    let folder = test_folder();
    let path = std::fs::canonicalize(folder.path()).unwrap().join(name);
    std::fs::write(&path, bytes).unwrap();
    (folder, path)
}
