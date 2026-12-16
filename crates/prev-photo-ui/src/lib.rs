//! Photo and SVG readers, including PDF-backed photo markup.

#![cfg_attr(not(test), deny(clippy::disallowed_methods))]
#![cfg_attr(test, allow(clippy::disallowed_methods))]

use prev_chrome::*;
use prev_pdf_ui::pdf;

pub mod image;
#[cfg(test)]
mod share_tests;
