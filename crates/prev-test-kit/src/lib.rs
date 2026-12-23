//! Test-only drivers for the prev-app integration binaries.
#![cfg(headless)]
#![allow(clippy::disallowed_methods, reason = "Only disposable test files")]

extern crate prev_app as prev;

const _: () = assert!(prev_store::paths::ISOLATED_FOR_TESTS);

#[path = "../../prev-pdf/tests/common/mod.rs"]
pub mod fixture;
mod pdf;
pub use pdf::PdfBuilder;
mod tests;
pub use tests::*;

/// Common vocabulary for the headless app test binaries.
pub mod prelude {
    pub use std::path::{Path, PathBuf};

    pub use iced::keyboard::{self, Key, Modifiers};
    pub use iced::window;
    pub use prev::filetype::{self, FileKind};
    pub use prev::image::window::{self as image_window, ImageWindow, Source};
    pub use prev::pdf::window::{self as pdf_window, PdfWindow};
    pub use prev::saving::SaveState;

    pub use prev::External;
    pub use prev::ui::tabs;
    pub use prev_app::app::*;

    pub use crate::{ImageFixture, test_folder, test_folder_in};
}

mod probe;
pub use probe::UiProbe;

pub mod rgba;

/// The colour profiles that phones and cameras put in photos.
pub const DISPLAY_P3: &[u8] = include_bytes!("profiles/display-p3.icc");
pub const ADOBE_RGB: &[u8] = include_bytes!("profiles/adobe-rgb.icc");
