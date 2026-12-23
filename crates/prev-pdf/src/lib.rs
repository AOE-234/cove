//! PDF engine interface and its MuPDF implementation.

pub mod annotation;
pub mod engine;
pub mod find;
pub mod geometry;
mod mupdf_annotations;
pub mod mupdf_engine;
mod mupdf_pages;
mod mupdf_visibility;

pub use mupdf_pages::{
    PictureDocument, image_document, image_page_document, markup_document, select_pages,
};
pub mod pages;
pub mod preview;
pub mod rich;
mod text_box;
pub use text_box::{NEW_TEXT_WIDTH, PlacedLetter, missing_symbol};
pub mod sharpen;
pub mod text;
pub mod worker;

#[cfg(test)]
#[path = "../../test_rng.rs"]
mod random;

/// Pages are drawn in the colours of this display profile. Call it once,
/// before any page is drawn.
pub fn use_screen_profile(profile: &[u8]) -> Result<(), String> {
    mupdf::display_list::set_screen_profile(profile).map_err(|error| error.to_string())
}
