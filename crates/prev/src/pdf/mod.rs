//! The PDF viewer.

pub mod bench;
pub mod canvas;
pub mod combine;
#[cfg(target_os = "macos")]
pub(crate) mod context_macos;
pub mod export;
pub mod history;
pub mod layout;
pub mod markup;
pub mod ocr;
pub mod overlay;
mod paper;
pub use paper::PaperMode;
pub mod rich_editor;
pub mod signature;
pub mod signature_pad;
pub mod tile_budget;
pub mod viewer;
pub mod window;

#[cfg(test)]
#[path = "../../../prev-pdf/tests/common/mod.rs"]
pub(super) mod test_fixtures;
