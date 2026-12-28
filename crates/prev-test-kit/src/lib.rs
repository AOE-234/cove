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

/// Settings that read no words from pictures: blank test pages look scanned.
/// Turn it on where a test reads some.
pub fn settings() -> prev_store::settings::Settings {
    prev_store::settings::Settings {
        live_text_ocr: false,
        ..Default::default()
    }
}

/// Runs a test program that needs the process's main thread, and tells
/// `cargo nextest`, which asks for the names first, that it holds one test.
pub fn on_main_thread(run: impl FnOnce()) {
    let asked = |word| std::env::args().any(|given| given == word);
    if !asked("--list") {
        run();
    } else if !asked("--ignored") {
        println!("on_main_thread: test");
    }
}

pub const EVERY_READER: [&str; 4] = ["pdf", "png", "svg", "md"];

/// Common vocabulary for the five headless app test binaries.
pub mod prelude {
    pub struct OnDrop(pub fn());

    impl Drop for OnDrop {
        fn drop(&mut self) {
            (self.0)();
        }
    }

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
