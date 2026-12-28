#![allow(clippy::unnecessary_cast)]

#[rustfmt::skip] #[macro_use] mod error;
mod buffer;
pub mod color;
mod color_params;
mod colorspace;
mod context;
pub mod device;
pub mod display_list;
mod font;
mod image;
pub mod link;
mod matrix;
mod page;
pub mod path;
pub mod pdf;
mod pixmap;
mod point;
mod quad;
mod rect;
mod shade;
mod stroke_state;
mod system_font;
pub mod text;
pub mod text_page;

pub use buffer::Buffer;
pub use color_params::ColorParams;
pub use colorspace::Colorspace;
pub(crate) use context::context;
pub use device::{BlendMode, Device, Function, NativeDevice};
pub use display_list::DisplayList;
pub(crate) use error::ffi_error;
pub use error::Error;
pub use font::Font;
pub use image::Image;
pub use link::{Link, Outline};
pub use matrix::Matrix;
pub use page::Page;
pub use path::{Path, PathWalker};
pub use pdf::document::MetadataName;
pub use pixmap::Pixmap;
pub use point::Point;
pub use quad::Quad;
pub use rect::{IRect, Rect};
pub use shade::Shade;
pub use stroke_state::StrokeState;
pub use text::Text;
pub use text_page::TextPage;

use core::ptr::NonNull;

/// The cores of this Mac for heavy work, without its efficiency cores.
pub fn fast_cores() -> usize {
    unsafe { mupdf_sys::mupdf_fast_cores() }.max(1) as usize
}

/// Readies the graphics processor for the kernels in `mupdf/fitz/cove.h`, which
/// do without if it cannot be used.
pub fn prepare_gpu() {
    unsafe { mupdf_sys::mupdf_prepare_gpu() };
}

/// Asks macOS for a font. Its first answer takes some milliseconds.
pub fn prepare_fonts() {
    let _ = font_kit::source::SystemSource::new().select_by_postscript_name("Symbol");
}

/// Gives this thread its context now, not when it first draws.
pub fn prepare_thread() {
    context();
}

/// Converts both ways between a struct here and MuPDF's, field by field.
macro_rules! same_fields {
    ($ours:ident, $theirs:ident, $($field:ident),+) => {
        impl From<$theirs> for $ours {
            fn from(from: $theirs) -> Self {
                Self { $($field: from.$field.into()),+ }
            }
        }

        impl From<$ours> for $theirs {
            fn from(from: $ours) -> Self {
                Self { $($field: from.$field.into()),+ }
            }
        }
    };
}
pub(crate) use same_fields;

/// Converts a raw pointer to [`NonNull`], returning [`Error::UnexpectedNullPtr`] for null.
///
/// This only checks for nullness; callers remain responsible for validity, alignment, ownership,
/// provenance, initialization, and lifetime invariants before dereferencing the pointer.
pub(crate) fn non_null<T>(ptr: *mut T) -> Result<NonNull<T>, Error> {
    NonNull::new(ptr).ok_or(Error::UnexpectedNullPtr)
}

macro_rules! from_enum {
    (
        $c_type_from:ty => $c_type_to:ty,
        $(#[$($attr:tt)*])*
        pub enum $name:ident {
            $(
                $(#[$($field_attr:tt)*])*
                $field:ident = $value:tt,
            )*
        }
    ) => {
        $(#[$($attr)*])*
        pub enum $name {
            $(
                $(#[$($field_attr)*])*
                $field = $value as isize,
            )*
        }

        impl TryFrom<$c_type_from> for $name {
            type Error = $crate::error::Error;

            #[allow(non_upper_case_globals)]
            fn try_from(value: $c_type_from) -> Result<Self, Self::Error> {
                match value as _ {
                    $($value => Ok(Self::$field),)*
                    _ => Err(Self::Error::UnknownEnumVariant)
                }
            }
        }

        const _: () = {
            $(
                // have to use the highest available signed value so that we can compare all values
                // to each other, even if the constants we're provided are `c_uint` while the
                // `c_type_to` we need to use is `c_int` (which is often the case)
                assert!((<$c_type_to>::MAX as i64) >= ($value as i64));
            )*
        };

        impl From<$name> for $c_type_to {
            fn from(value: $name) -> Self {
                // Validated that this won't cause truncation by the const block above this
                value as $c_type_to
            }
        }
    };
}
pub(crate) use from_enum;
