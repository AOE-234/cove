use std::ffi::CString;

use mupdf_sys::*;

use crate::{
    context, ColorParams, Colorspace, DisplayList, Error, Image, Matrix, Path, Pixmap, Rect, Shade,
    StrokeState, Text,
};

mod native;
pub use native::NativeDevice;

/// How a group's colors mix with what is under it: one of MuPDF's `FZ_BLEND_*`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlendMode(std::ffi::c_int);

impl BlendMode {
    pub const NORMAL: Self = Self(FZ_BLEND_NORMAL as _);
    pub const MULTIPLY: Self = Self(FZ_BLEND_MULTIPLY as _);
}

/// MuPDF's `FZ_DEVFLAG_*` bits.
#[derive(Debug, Clone, Copy)]
pub struct DeviceFlags(std::ffi::c_int);

impl DeviceFlags {
    /// The drawing commands of a pattern small enough to be drawn once.
    pub fn pattern_content(self) -> bool {
        self.0 & FZ_DEVFLAG_PATTERN_CONTENT as std::ffi::c_int != 0
    }
}

/// What a tagged part of the page is, such as a heading: one of MuPDF's `FZ_STRUCTURE_*`.
#[derive(Debug, Clone, Copy)]
pub struct Structure(fz_structure);

/// What a hidden note about the page is, such as alternate text: one of MuPDF's `FZ_METATEXT_*`.
#[derive(Debug, Clone, Copy)]
pub struct Metatext(fz_metatext);

impl Metatext {
    /// Words to read out and copy instead of the letters shown.
    pub fn replaces_letters(self) -> bool {
        self.0 == FZ_METATEXT_ACTUALTEXT
    }
}

/// Borrowed from MuPDF while it calls a [`NativeDevice`].
pub struct DefaultColorspaces {
    inner: *mut fz_default_colorspaces,
}

/// Borrowed from MuPDF while it calls a [`NativeDevice`]. Null when a mask has none.
pub struct Function {
    inner: *mut fz_function,
}

/// Where drawing commands go.
#[derive(Debug)]
pub struct Device {
    pub(crate) dev: *mut fz_device,
    /// What a [`Device::recording`] fills. Nobody can read it before the
    /// recording is finished.
    list: Option<DisplayList>,
}

/// Where `color` starts, when it has the numbers MuPDF will read there.
fn enough(color: &[f32], cs: &Colorspace) -> Result<*const f32, Error> {
    if color.len() < cs.n() as usize {
        return Err(Error::InvalidArgument(
            "color too short for its color space".into(),
        ));
    }
    Ok(color.as_ptr())
}

impl Device {
    pub fn from_pixmap(pixmap: &Pixmap) -> Result<Self, Error> {
        unsafe { ffi_try!(mupdf_new_draw_device(context(), pixmap.inner)) }
            .map(|dev| Self { dev, list: None })
    }

    /// Records the drawing commands into a new display list.
    pub fn recording(bounds: Rect) -> Result<Self, Error> {
        let list = DisplayList::new(bounds)?;
        let dev = unsafe { ffi_try!(mupdf_new_display_list_device(context(), list.as_ptr())) }?;
        Ok(Self {
            dev,
            list: Some(list),
        })
    }

    pub fn finish_recording(mut self) -> Result<DisplayList, Error> {
        self.close()?;
        self.list.take().ok_or(Error::UnexpectedNullPtr)
    }

    /// MuPDF raises an error here when a drawing stopped partway and left
    /// clips behind. Unguarded, that error ends the whole program.
    fn close(&mut self) -> Result<(), Error> {
        unsafe { ffi_try!(mupdf_close_device(context(), self.dev)) }
    }

    /// As many numbers in `color` as the colorspace `cs` has, see
    /// [`Colorspace::n`]
    #[allow(clippy::too_many_arguments)]
    pub fn fill_path(
        &self,
        path: &Path,
        even_odd: bool,
        ctm: &Matrix,
        cs: &Colorspace,
        color: &[f32],
        alpha: f32,
        cp: ColorParams,
    ) -> Result<(), Error> {
        let color = enough(color, cs)?;
        unsafe {
            ffi_try!(mupdf_fill_path(
                context(),
                self.dev,
                path.inner,
                even_odd,
                ctm.into(),
                cs.inner,
                color,
                alpha,
                cp.into()
            ))
        }
    }

    /// As many numbers in `color` as the colorspace `cs` has, see
    /// [`Colorspace::n`]
    #[allow(clippy::too_many_arguments)]
    pub fn stroke_path(
        &self,
        path: &Path,
        stroke: &StrokeState,
        ctm: &Matrix,
        cs: &Colorspace,
        color: &[f32],
        alpha: f32,
        cp: ColorParams,
    ) -> Result<(), Error> {
        let color = enough(color, cs)?;
        unsafe {
            ffi_try!(mupdf_stroke_path(
                context(),
                self.dev,
                path.inner,
                stroke.inner,
                ctm.into(),
                cs.inner,
                color,
                alpha,
                cp.into()
            ))
        }
    }

    pub fn clip_path(&self, path: &Path, even_odd: bool, ctm: &Matrix) -> Result<(), Error> {
        unsafe {
            ffi_try!(mupdf_clip_path(
                context(),
                self.dev,
                path.inner,
                even_odd,
                ctm.into()
            ))
        }
    }

    pub fn clip_stroke_path(
        &self,
        path: &Path,
        stroke: &StrokeState,
        ctm: &Matrix,
    ) -> Result<(), Error> {
        unsafe {
            ffi_try!(mupdf_clip_stroke_path(
                context(),
                self.dev,
                path.inner,
                stroke.inner,
                ctm.into()
            ))
        }
    }

    /// As many numbers in `color` as the colorspace `cs` has, see
    /// [`Colorspace::n`]
    pub fn fill_text(
        &self,
        text: &Text,
        ctm: &Matrix,
        cs: &Colorspace,
        color: &[f32],
        alpha: f32,
        cp: ColorParams,
    ) -> Result<(), Error> {
        let color = enough(color, cs)?;
        unsafe {
            ffi_try!(mupdf_fill_text(
                context(),
                self.dev,
                text.inner,
                ctm.into(),
                cs.inner,
                color,
                alpha,
                cp.into()
            ))
        }
    }

    /// As many numbers in `color` as the colorspace `cs` has, see
    /// [`Colorspace::n`]
    #[allow(clippy::too_many_arguments)]
    pub fn stroke_text(
        &self,
        text: &Text,
        stroke: &StrokeState,
        ctm: &Matrix,
        cs: &Colorspace,
        color: &[f32],
        alpha: f32,
        cp: ColorParams,
    ) -> Result<(), Error> {
        let color = enough(color, cs)?;
        unsafe {
            ffi_try!(mupdf_stroke_text(
                context(),
                self.dev,
                text.inner,
                stroke.inner,
                ctm.into(),
                cs.inner,
                color,
                alpha,
                cp.into()
            ))
        }
    }

    pub fn clip_text(&self, text: &Text, ctm: &Matrix) -> Result<(), Error> {
        unsafe { ffi_try!(mupdf_clip_text(context(), self.dev, text.inner, ctm.into())) }
    }

    pub fn clip_stroke_text(
        &self,
        text: &Text,
        stroke: &StrokeState,
        ctm: &Matrix,
    ) -> Result<(), Error> {
        unsafe {
            ffi_try!(mupdf_clip_stroke_text(
                context(),
                self.dev,
                text.inner,
                stroke.inner,
                ctm.into()
            ))
        }
    }

    pub fn ignore_text(&self, text: &Text, ctm: &Matrix) -> Result<(), Error> {
        unsafe {
            ffi_try!(mupdf_ignore_text(
                context(),
                self.dev,
                text.inner,
                ctm.into()
            ))
        }
    }

    pub fn fill_shade(
        &self,
        shd: &Shade,
        ctm: &Matrix,
        alpha: f32,
        cp: ColorParams,
    ) -> Result<(), Error> {
        unsafe {
            ffi_try!(mupdf_fill_shade(
                context(),
                self.dev,
                shd.inner,
                ctm.into(),
                alpha,
                cp.into()
            ))
        }
    }

    pub fn fill_image(
        &self,
        image: &Image,
        ctm: &Matrix,
        alpha: f32,
        cp: ColorParams,
    ) -> Result<(), Error> {
        unsafe {
            ffi_try!(mupdf_fill_image(
                context(),
                self.dev,
                image.inner,
                ctm.into(),
                alpha,
                cp.into()
            ))
        }
    }

    /// As many numbers in `color` as the colorspace `cs` has, see
    /// [`Colorspace::n`]
    pub fn fill_image_mask(
        &self,
        image: &Image,
        ctm: &Matrix,
        cs: &Colorspace,
        color: &[f32],
        alpha: f32,
        cp: ColorParams,
    ) -> Result<(), Error> {
        let color = enough(color, cs)?;
        unsafe {
            ffi_try!(mupdf_fill_image_mask(
                context(),
                self.dev,
                image.inner,
                ctm.into(),
                cs.inner,
                color,
                alpha,
                cp.into()
            ))
        }
    }

    pub fn clip_image_mask(&self, image: &Image, ctm: &Matrix) -> Result<(), Error> {
        unsafe {
            ffi_try!(mupdf_clip_image_mask(
                context(),
                self.dev,
                image.inner,
                ctm.into()
            ))
        }
    }

    pub fn pop_clip(&self) -> Result<(), Error> {
        unsafe { ffi_try!(mupdf_pop_clip(context(), self.dev)) }
    }

    /// `bc` is the color behind the mask, or empty for the usual one.
    pub fn begin_mask(
        &self,
        area: Rect,
        luminosity: bool,
        cs: &Colorspace,
        bc: &[f32],
        cp: ColorParams,
    ) -> Result<(), Error> {
        static BLACK: [f32; 1] = [0.0];
        // MuPDF reads any address it is given, and an empty slice still has
        // one. A mask of brightness starts black; one of coverage has no color.
        let (cs, bc) = match (bc.is_empty(), luminosity) {
            (false, _) => (cs.inner, enough(bc, cs)?),
            (true, true) => (unsafe { fz_device_gray(context()) }, BLACK.as_ptr()),
            (true, false) => (std::ptr::null_mut(), std::ptr::null()),
        };
        unsafe {
            ffi_try!(mupdf_begin_mask(
                context(),
                self.dev,
                area.into(),
                luminosity,
                cs,
                bc,
                cp.into()
            ))
        }
    }

    pub fn end_mask(&self, f: &Function) -> Result<(), Error> {
        unsafe { ffi_try!(mupdf_end_mask(context(), self.dev, f.inner)) }
    }

    pub fn begin_group(
        &self,
        area: Rect,
        cs: &Colorspace,
        isolated: bool,
        knockout: bool,
        blend_mode: BlendMode,
        alpha: f32,
    ) -> Result<(), Error> {
        unsafe {
            ffi_try!(mupdf_begin_group(
                context(),
                self.dev,
                area.into(),
                cs.inner,
                isolated,
                knockout,
                blend_mode.0,
                alpha
            ))
        }
    }

    pub fn end_group(&self) -> Result<(), Error> {
        unsafe { ffi_try!(mupdf_end_group(context(), self.dev)) }
    }

    pub fn begin_tile(
        &self,
        area: Rect,
        view: Rect,
        xstep: f32,
        ystep: f32,
        ctm: &Matrix,
    ) -> Result<(), Error> {
        unsafe {
            ffi_try!(mupdf_begin_tile(
                context(),
                self.dev,
                area.into(),
                view.into(),
                xstep,
                ystep,
                ctm.into()
            ))
        }
    }

    pub fn end_tile(&self) -> Result<(), Error> {
        unsafe { ffi_try!(mupdf_end_tile(context(), self.dev)) }
    }

    pub fn begin_layer(&self, name: &str) -> Result<(), Error> {
        let c_name = CString::new(name)?;
        unsafe { ffi_try!(mupdf_begin_layer(context(), self.dev, c_name.as_ptr())) }
    }

    pub fn end_layer(&self) -> Result<(), Error> {
        unsafe { ffi_try!(mupdf_end_layer(context(), self.dev)) }
    }

    pub fn begin_structure(&self, standard: Structure, raw: &str, idx: i32) -> Result<(), Error> {
        let c_raw = CString::new(raw)?;
        unsafe {
            ffi_try!(mupdf_begin_structure(
                context(),
                self.dev,
                standard.0,
                c_raw.as_ptr(),
                idx
            ))
        }
    }

    pub fn end_structure(&self) -> Result<(), Error> {
        unsafe { ffi_try!(mupdf_end_structure(context(), self.dev)) }
    }

    pub fn begin_metatext(&self, meta: Metatext, text: &str) -> Result<(), Error> {
        let c_text = CString::new(text)?;
        unsafe {
            ffi_try!(mupdf_begin_metatext(
                context(),
                self.dev,
                meta.0,
                c_text.as_ptr()
            ))
        }
    }

    pub fn end_metatext(&self) -> Result<(), Error> {
        unsafe { ffi_try!(mupdf_end_metatext(context(), self.dev)) }
    }

    pub fn render_flags(&self, set: DeviceFlags, clear: DeviceFlags) -> Result<(), Error> {
        unsafe { ffi_try!(mupdf_render_flags(context(), self.dev, set.0, clear.0)) }
    }

    pub fn set_default_colorspaces(&self, cs: &DefaultColorspaces) -> Result<(), Error> {
        unsafe { ffi_try!(mupdf_set_default_colorspaces(context(), self.dev, cs.inner)) }
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        let _ = self.close();
        // SAFETY: the device is ours, and closed.
        unsafe { fz_drop_device(context(), self.dev) };
    }
}
