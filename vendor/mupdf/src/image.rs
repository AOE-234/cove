use mupdf_sys::*;

use crate::{context, Buffer, Error, Pixmap};

#[derive(Debug)]
pub struct Image {
    pub(crate) inner: *mut fz_image,
}

impl Image {
    /// Compare retained references to a draw resource, including its mask.
    pub fn same_resource(&self, other: &Self) -> bool {
        self.inner == other.inner
    }

    pub(crate) unsafe fn from_raw(image: *mut fz_image) -> Self {
        Self { inner: image }
    }

    pub fn width(&self) -> u32 {
        unsafe { (*self.inner).w as u32 }
    }

    pub fn height(&self) -> u32 {
        unsafe { (*self.inner).h as u32 }
    }

    pub fn n(&self) -> u8 {
        unsafe { (*self.inner).n }
    }

    pub fn mask(&self) -> Option<Self> {
        unsafe {
            let mask = (*self.inner).mask;
            if mask.is_null() {
                return None;
            }
            Some(Self::from_raw(fz_keep_image(context(), mask)))
        }
    }

    pub fn to_pixmap(&self) -> Result<Pixmap, Error> {
        unsafe { ffi_try!(mupdf_get_pixmap_from_image(context(), self.inner)) }
            .map(|inner| unsafe { Pixmap::from_raw(inner) })
    }

    /// Color keys and JPEG 2000 can supply alpha in the actual samples
    /// instead of the separate mask drawn by the PDF interpreter.
    pub fn may_have_alpha(&self) -> bool {
        unsafe {
            mupdf_image_uses_colorkey(self.inner) != 0
                || fz_compressed_image_type(context(), self.inner) == FZ_IMAGE_JPX as i32
        }
    }

    /// Build a PDF-style draw with an optional separate soft mask. The
    /// planes stay independent so faint ink is never premultiplied.
    pub fn from_samples(pixmap: &Pixmap, mask: Option<&Pixmap>) -> Result<Self, Error> {
        if mask.is_some_and(|m| m.n() != 1 || !m.alpha()) || pixmap.alpha() || pixmap.n() != 3 {
            return Err(Error::InvalidArgument("Invalid soft mask planes".into()));
        }
        let plane = mask.map_or(std::ptr::null_mut(), |m| m.inner);
        unsafe { ffi_try!(mupdf_new_sampled_image(context(), pixmap.inner, plane)) }
            .map(|inner| unsafe { Self::from_raw(inner) })
    }

    pub fn from_pixmap(pixmap: &Pixmap) -> Result<Self, Error> {
        unsafe { ffi_try!(mupdf_new_image_from_pixmap(context(), pixmap.inner)) }
            .map(|inner| unsafe { Self::from_raw(inner) })
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
        let buffer = Buffer::from_bytes(bytes)?;
        unsafe { ffi_try!(mupdf_new_image_from_buffer(context(), buffer.inner)) }
            .map(|inner| unsafe { Self::from_raw(inner) })
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        unsafe { fz_drop_image(context(), self.inner) };
    }
}

impl Clone for Image {
    fn clone(&self) -> Self {
        unsafe { Self::from_raw(fz_keep_image(context(), self.inner)) }
    }
}
