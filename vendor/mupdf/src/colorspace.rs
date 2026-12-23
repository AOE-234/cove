use mupdf_sys::*;

use crate::{context, ColorParams, Error};

#[derive(Debug)]
pub struct Colorspace {
    pub(crate) inner: *mut fz_colorspace,
}

impl Colorspace {
    pub(crate) unsafe fn from_raw(inner: *mut fz_colorspace) -> Self {
        Self { inner }
    }

    pub fn device_rgb() -> Self {
        let inner = unsafe { fz_device_rgb(context()) };
        Self { inner }
    }

    /// How many numbers make a colour. 0 when MuPDF gave no color space.
    pub fn n(&self) -> u32 {
        unsafe { fz_colorspace_n(context(), self.inner) as u32 }
    }

    /// `color` holds [`self.n()`](Self::n) numbers, and the answer three.
    pub fn to_rgb(&self, color: &[f32], params: ColorParams) -> Result<[f32; 3], Error> {
        if self.inner.is_null() || color.len() < self.n() as usize {
            return Err(Error::InvalidArgument("color without a color space".into()));
        }
        let mut rgb = [0.0; 3];
        unsafe {
            ffi_try!(mupdf_convert_color(
                context(),
                self.inner,
                color.as_ptr(),
                Self::device_rgb().inner,
                rgb.as_mut_ptr(),
                params.into()
            ))
        }?;
        Ok(rgb)
    }
}
