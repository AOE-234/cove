//! Autosave, version history, settings and the signature library.

pub mod atomic;
pub mod bookmarks;
pub mod note_folders;
pub mod paths;
pub mod places;
pub mod recents;
pub mod session;
pub mod settings;
pub mod signatures;
pub mod trash;
pub mod versions;

#[cfg(all(test, target_os = "macos"))]
mod real_folder_tests;
