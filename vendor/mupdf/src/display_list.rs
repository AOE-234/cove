use std::ptr::NonNull;

use mupdf_sys::*;

use crate::{context, non_null, Device, Error, Matrix, Rect, TextPage};

#[derive(Debug)]
pub struct DisplayList {
    pub(crate) inner: NonNull<fz_display_list>,
}

/// Gives `run_for_display` the main display's ICC profile. Call it once,
/// before any page is drawn.
pub fn set_screen_profile(profile: &[u8]) -> Result<(), Error> {
    // SAFETY: MuPDF copies the bytes, which outlive the guarded call.
    unsafe {
        ffi_try!(mupdf_set_screen_profile(
            context(),
            profile.as_ptr(),
            profile.len()
        ))
    }
}

impl DisplayList {
    /// # Safety
    ///
    /// `ptr` may be null, in which case this returns [`Error::UnexpectedNullPtr`]. If non-null, it
    /// must be a valid, well-aligned [`fz_display_list`] pointer owned by the returned wrapper.
    pub(crate) unsafe fn from_raw(ptr: *mut fz_display_list) -> Result<Self, Error> {
        Ok(Self {
            inner: non_null(ptr)?,
        })
    }

    pub(crate) fn as_ptr(&self) -> *mut fz_display_list {
        self.inner.as_ptr()
    }

    pub(crate) fn new(media_box: Rect) -> Result<Self, Error> {
        unsafe { ffi_try!(mupdf_new_display_list(context(), media_box.into())) }
            .and_then(|inner| unsafe { Self::from_raw(inner) })
    }

    pub fn bounds(&self) -> Rect {
        let rect = unsafe { fz_bound_display_list(context(), self.as_ptr()) };
        rect.into()
    }

    pub fn to_text_page(&self) -> Result<TextPage, Error> {
        let inner =
            unsafe { ffi_try!(mupdf_display_list_to_text_page(context(), self.as_ptr())) }?;
        Ok(TextPage {
            inner: non_null(inner)?,
        })
    }

    pub fn run(&self, device: &Device, ctm: &Matrix, area: Rect) -> Result<(), Error> {
        unsafe {
            ffi_try!(mupdf_display_list_run(
                context(),
                self.as_ptr(),
                device.dev,
                ctm.into(),
                area.into()
            ))
        }
    }

    /// Draw wide RGB objects for the untagged display surface.
    pub fn run_for_display(&self, device: &Device, ctm: &Matrix, area: Rect) -> Result<(), Error> {
        unsafe {
            ffi_try!(mupdf_display_list_run_for_display(
                context(),
                self.as_ptr(),
                device.dev,
                ctm.into(),
                area.into()
            ))
        }
    }
}

impl Drop for DisplayList {
    fn drop(&mut self) {
        // SAFETY: `self.inner` is the owned display-list pointer for this wrapper and must be
        // released exactly once when the Rust wrapper is dropped.
        unsafe { fz_drop_display_list(context(), self.as_ptr()) };
    }
}

// SAFETY: MuPDF display lists may be used by multiple threads once recording has completed, and
// `Device::recording` hands its list out only then.
unsafe impl Send for DisplayList {}

// SAFETY: See the `Send` impl.
unsafe impl Sync for DisplayList {}
