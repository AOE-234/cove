use std::ffi::{CStr, CString};

use mupdf_sys::*;

use crate::{context, Buffer, Error};

#[derive(Debug)]
pub struct Font {
    pub(crate) inner: *mut fz_font,
}

impl Font {
    /// One of the 14 fonts every PDF reader has, by its exact name.
    pub fn new(name: &str) -> Result<Self, Error> {
        let name = CString::new(name)?;
        unsafe { ffi_try!(mupdf_new_base14_font(context(), name.as_ptr())) }
            .map(|inner| Self { inner })
    }

    /// The font keeps the buffer, and reads it for as long as it lives.
    pub(crate) fn from_buffer(name: &CStr, index: i32, buffer: &Buffer) -> Result<Self, Error> {
        unsafe {
            ffi_try!(mupdf_new_font_from_buffer(
                context(),
                name.as_ptr(),
                index,
                buffer.inner
            ))
        }
        .map(|inner| Self { inner })
    }

    /// Uses `font_data` where it is, without a copy.
    pub(crate) fn from_static(
        name: &CStr,
        index: i32,
        font_data: &'static [u8],
    ) -> Result<Self, Error> {
        unsafe {
            ffi_try!(mupdf_new_font_from_memory(
                context(),
                name.as_ptr(),
                index,
                font_data.as_ptr(),
                font_data.len().try_into()?
            ))
        }
        .map(|inner| Self { inner })
    }

    /// Whether this is what the font calls itself, by its PostScript name.
    pub(crate) fn is_named(&self, name: &CStr) -> bool {
        unsafe { fz_cove_font_is(context(), self.inner, name.as_ptr()) != 0 }
    }

    pub(crate) fn is_bold(&self) -> bool {
        unsafe { fz_font_is_bold(context(), self.inner) > 0 }
    }

    pub(crate) fn is_italic(&self) -> bool {
        unsafe { fz_font_is_italic(context(), self.inner) > 0 }
    }

    pub fn has_drawing(&self, ch: char) -> Result<bool, Error> {
        // SAFETY: the font outlives the synchronous, exception-guarded lookup.
        unsafe { ffi_try!(mupdf_has_drawing(context(), self.inner, ch as i32)) }.map(|gid| gid > 0)
    }

    pub fn encode_character(&self, unicode: i32) -> Result<i32, Error> {
        unsafe { ffi_try!(mupdf_encode_character(context(), self.inner, unicode)) }
    }

    pub fn advance_glyph(&self, glyph: i32) -> Result<f32, Error> {
        unsafe { ffi_try!(mupdf_advance_glyph(context(), self.inner, glyph)) }
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        unsafe { fz_drop_font(context(), self.inner) };
    }
}
