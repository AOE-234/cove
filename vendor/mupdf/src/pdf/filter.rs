use std::ffi::{c_char, c_void, CStr};
use std::mem::{self, ManuallyDrop};
use std::panic::{catch_unwind, AssertUnwindSafe};

use mupdf_sys::*;

use crate::pdf::PdfPage;
use crate::{context, Error, Image, Matrix};

/// Where an image is drawn from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageUse {
    /// A picture on the page.
    Picture,
    /// A shape that the current color is painted through.
    Stencil,
    /// A picture or shape inside a soft mask group.
    Mask,
}

impl PdfPage {
    /// Filter individual image draws on a disposable page, including each use
    /// of a shared form, and with `masks` each use of a soft mask group. A
    /// failed callback invalidates the disposable copy.
    pub fn filter_image_instances(
        &mut self,
        masks: bool,
        mut replace: impl FnMut(Matrix, &Image, ImageUse) -> Result<Option<Image>, Error>,
    ) -> Result<(), Error> {
        type Callback<'a> =
            dyn FnMut(Matrix, &Image, ImageUse) -> Result<Option<Image>, Error> + 'a;
        struct State<'a> {
            replace: &'a mut Callback<'a>,
            depth: usize,
            error: Option<Error>,
        }
        unsafe extern "C" fn enter(_: *mut fz_context, opaque: *mut c_void, inside: i32) {
            let state = unsafe { &mut *opaque.cast::<State<'_>>() };
            state.depth = if inside != 0 {
                state.depth + 1
            } else {
                state.depth.saturating_sub(1)
            };
        }
        unsafe extern "C" fn visit(
            ctx: *mut fz_context,
            opaque: *mut c_void,
            ctm: fz_matrix,
            name: *const c_char,
            raw: *mut fz_image,
            _: fz_rect,
        ) -> *mut fz_image {
            // MuPDF calls synchronously, borrowing the image and the stack
            // state for this call. No Rust unwind may cross C.
            let state = unsafe { &mut *opaque.cast::<State<'_>>() };
            if raw.is_null() {
                return raw;
            }
            let image = ManuallyDrop::new(unsafe { Image::from_raw(raw) });
            let kind = if state.depth > 0 {
                ImageUse::Mask
            } else if unsafe { (*raw).colorspace.is_null() } {
                ImageUse::Stencil
            } else {
                ImageUse::Picture
            };
            if state.error.is_none() {
                match catch_unwind(AssertUnwindSafe(|| {
                    (state.replace)(ctm.into(), &image, kind)
                })) {
                    Ok(Ok(Some(new))) if new.same_resource(&image) => (),
                    Ok(Ok(Some(new))) => return ManuallyDrop::new(new).inner,
                    Ok(Ok(None)) => (),
                    Ok(Err(error)) => state.error = Some(error),
                    Err(_) => {
                        state.error = Some(Error::InvalidArgument("image filter failed".into()))
                    }
                }
            }
            // pdf_filter_BI drops even the unchanged inline image, whereas
            // pdf_filter_Do_image only drops a replacement.
            if !name.is_null() && unsafe { CStr::from_ptr(name) }.to_bytes() == b"<inline>" {
                unsafe { fz_keep_image(ctx, raw) }
            } else {
                raw
            }
        }
        let mut state = State {
            replace: &mut replace,
            depth: 0,
            error: None,
        };
        let mut sanitize = pdf_sanitize_filter_options {
            opaque: (&raw mut state).cast(),
            image_filter: Some(visit),
            mask_group: if masks { Some(enter) } else { None },
            ..unsafe { mem::zeroed() }
        };
        let mut filters = [
            pdf_filter_factory {
                filter: Some(pdf_new_image_instance_filter),
                options: (&raw mut sanitize).cast(),
            },
            pdf_filter_factory {
                filter: None,
                options: std::ptr::null_mut(),
            },
        ];
        let mut options = pdf_filter_options {
            instance_forms: 1,
            filters: filters.as_mut_ptr(),
            ..unsafe { mem::zeroed() }
        };
        unsafe {
            ffi_try!(mupdf_pdf_filter_page_contents(
                context(),
                self.as_ptr(),
                &raw mut options
            ))
        }?;
        state.error.map_or(Ok(()), Err)
    }
}
