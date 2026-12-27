//! PDF engine interface and its MuPDF implementation.

pub mod annotation;
pub mod banded;
pub mod engine;
pub mod find;
pub mod geometry;
mod kernels;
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
