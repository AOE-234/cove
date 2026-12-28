use std::slice;

use mupdf_sys::*;

use crate::{context, Colorspace, Error, IRect};

/// Pixmaps (pixel maps) are objects at the heart of MuPDF’s rendering capabilities.
///
/// They represent plane rectangular sets of pixels.
/// Each pixel is described by a number of bytes (components) defining its color,
/// plus an optional alpha byte defining its transparency.
#[derive(Debug)]
pub struct Pixmap {
    pub(crate) inner: *mut fz_pixmap,
}

impl Pixmap {
    /// A single coverage plane for a draw device's image clip.
    pub fn new_alpha(w: i32, h: i32) -> Result<Self, Error> {
        Self::new(std::ptr::null_mut(), 0, 0, w, h, true)
    }

    pub(crate) unsafe fn from_raw(pixmap: *mut fz_pixmap) -> Self {
        Self { inner: pixmap }
    }

    fn new(
        cs: *mut fz_colorspace,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        alpha: bool,
    ) -> Result<Self, Error> {
        unsafe { ffi_try!(mupdf_new_pixmap(context(), cs, x, y, w, h, alpha)) }
            .map(|inner| Self { inner })
    }

    /// Create an empty pixmap of size and origin given by the rectangle.
    ///
    /// The samples are whatever the memory held: clear them first.
    pub fn new_with_rect(cs: &Colorspace, rect: IRect, alpha: bool) -> Result<Self, Error> {
        let x = rect.x0;
        let y = rect.y0;
        let w = rect.x1 - rect.x0;
        let h = rect.y1 - rect.y0;
        Self::new(cs.inner, x, y, w, h, alpha)
    }

    /// Create an empty pixmap of size with origin set to `(0, 0)`.
    ///
    /// The samples are whatever the memory held: clear them first.
    pub fn new_with_w_h(cs: &Colorspace, w: i32, h: i32, alpha: bool) -> Result<Self, Error> {
        Self::new(cs.inner, 0, 0, w, h, alpha)
    }

    /// Width of the region in pixels.
    pub fn width(&self) -> u32 {
        unsafe { (*self.inner).w as u32 }
    }

    /// Height of the region in pixels.
    pub fn height(&self) -> u32 {
        unsafe { (*self.inner).h as u32 }
    }

    /// Contains the length of one row of image data in Pixmap samples.
    ///
    /// This is primarily used for calculation purposes. The following expressions are true:
    /// * `samples.len() == height * stride`
    /// * `width * n == stride`
    pub fn stride(&self) -> isize {
        unsafe { (*self.inner).stride }
    }

    /// Number of components per pixel.
    pub fn n(&self) -> u8 {
        unsafe { (*self.inner).n }
    }

    /// Whether its numbers are those of a spot color or Lab, which a picture that
    /// MuPDF adds to a PDF cannot have.
    pub fn has_spot_or_lab_colors(&self) -> bool {
        // SAFETY: a pixmap's color space is valid or null, which has no kind.
        let kind = unsafe { fz_colorspace_type(context(), (*self.inner).colorspace) };
        kind == FZ_COLORSPACE_SEPARATION || kind == FZ_COLORSPACE_LAB
    }

    /// What MuPDF calls the color space, empty without one.
    pub fn color_space_name(&self) -> String {
        // SAFETY: a pixmap's color space is valid or null, and so is its name.
        unsafe {
            let space = (*self.inner).colorspace;
            if space.is_null() {
                return String::new();
            }
            let name = fz_colorspace_name(context(), space);
            if name.is_null() {
                return String::new();
            }
            std::ffi::CStr::from_ptr(name).to_string_lossy().into_owned()
        }
    }

    /// Indicates whether the pixmap contains transparency information.
    pub fn alpha(&self) -> bool {
        unsafe { (*self.inner).alpha > 0 }
    }

    /// Bytes in the samples, `None` when nonsense.
    fn samples_len(&self) -> Option<usize> {
        usize::try_from(self.stride())
            .ok()?
            .checked_mul(self.height() as usize)
    }

    pub fn samples(&self) -> &[u8] {
        let ptr = unsafe { (*self.inner).samples };
        match self.samples_len() {
            Some(len) if !ptr.is_null() => unsafe { slice::from_raw_parts(ptr, len) },
            _ => &[],
        }
    }

    pub fn samples_mut(&mut self) -> &mut [u8] {
        let ptr = unsafe { (*self.inner).samples };
        match self.samples_len() {
            Some(len) if !ptr.is_null() => unsafe { slice::from_raw_parts_mut(ptr, len) },
            _ => &mut [],
        }
    }

    /// Initialize the samples area with 0x00
    pub fn clear(&mut self) -> Result<(), Error> {
        unsafe { ffi_try!(mupdf_clear_pixmap(context(), self.inner)) }
    }

    /// Initialize the samples area
    ///
    /// ## Params
    ///
    /// * `value` - values from 0 to 255 are valid. Each color byte of each pixel will be set to this value, while alpha will be set to 255 (non-transparent) if present
    pub fn clear_with(&mut self, value: i32) -> Result<(), Error> {
        unsafe { ffi_try!(mupdf_clear_pixmap_with_value(context(), self.inner, value)) }
    }
}

impl Drop for Pixmap {
    fn drop(&mut self) {
        unsafe { fz_drop_pixmap(context(), self.inner) };
    }
}
