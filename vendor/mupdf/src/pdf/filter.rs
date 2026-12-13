use mupdf_sys::*;

use std::marker::PhantomData;
use std::mem;

use crate::pdf::PdfDocument;
use crate::{Image, Matrix, Rect};

type InnerCallback<'a> = Box<dyn FnMut(Matrix, &str, &Image) -> Option<Image> + 'a>;

// Double indirection is required to pass trait objects trough FFI.
type BoxedCallback<'a> = Box<InnerCallback<'a>>;

pub struct PdfFilterOptions<'a> {
    pub(crate) inner: pdf_filter_options,
    // This corresponds to the BoxedCallback<'a> which is pointed to by `inner.opaque`
    phantom: Option<PhantomData<BoxedCallback<'a>>>,
}

// Callback types
pub type TextFilter = fn(ucsbuf: i32, ucslen: i32, trm: &Matrix, ctm: &Matrix, bbox: &Rect) -> i32;
pub type AfterTextObject = fn(doc: &PdfDocument, chain: &pdf_processor, ctm: &Matrix);
pub type EndPage = fn();

impl Default for PdfFilterOptions<'_> {
    fn default() -> Self {
        Self {
            inner: unsafe { mem::zeroed() },
            phantom: None,
        }
    }
}

impl Drop for PdfFilterOptions<'_> {
    fn drop(&mut self) {
        self.drop_opaque_if_necessary();
    }
}

impl<'a> PdfFilterOptions<'a> {
    fn drop_opaque_if_necessary(&mut self) -> Option<BoxedCallback<'a>> {
        self.phantom.take().map(|_| {
            let ptr = self.inner.opaque;
            self.inner.opaque = std::ptr::null_mut();
            unsafe { Box::from_raw(ptr as *mut InnerCallback<'a>) }
        })
    }

    pub fn ascii(&self) -> bool {
        self.inner.ascii != 0
    }

    pub fn set_ascii(&mut self, value: bool) -> &mut Self {
        self.inner.ascii = if value { 1 } else { 0 };
        self
    }

    pub fn recurse(&self) -> bool {
        self.inner.recurse != 0
    }

    pub fn set_recurse(&mut self, value: bool) -> &mut Self {
        self.inner.recurse = if value { 1 } else { 0 };
        self
    }

    pub fn instance_forms(&self) -> bool {
        self.inner.instance_forms != 0
    }

    pub fn set_instance_forms(&mut self, value: bool) -> &mut Self {
        self.inner.instance_forms = if value { 1 } else { 0 };
        self
    }
}

impl crate::pdf::PdfPage {
    /// Filter individual image draws on a disposable page, including each use
    /// of a shared form. A failed callback invalidates the disposable copy.
    pub fn filter_image_instances(
        &mut self,
        mut replace: impl FnMut(Matrix, &Image) -> Result<Option<Image>, crate::Error>,
    ) -> Result<(), crate::Error> {
        use crate::Error;
        use std::ffi::{c_char, c_void, CStr};
        use std::mem::ManuallyDrop;
        use std::panic::{catch_unwind, AssertUnwindSafe};

        type Callback<'a> = dyn FnMut(Matrix, &Image) -> Result<Option<Image>, Error> + 'a;
        struct State<'a> {
            replace: &'a mut Callback<'a>,
            error: Option<Error>,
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
            if state.error.is_none() && unsafe { !(*raw).colorspace.is_null() } {
                match catch_unwind(AssertUnwindSafe(|| (state.replace)(ctm.into(), &image))) {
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
            error: None,
        };
        let mut sanitize = pdf_sanitize_filter_options {
            opaque: (&raw mut state).cast(),
            image_filter: Some(visit),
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
        let mut options = PdfFilterOptions::default();
        options.set_instance_forms(true);
        options.inner.filters = filters.as_mut_ptr();
        self.filter(options)?;
        state.error.map_or(Ok(()), Err)
    }
}
