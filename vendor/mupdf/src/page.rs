use std::ffi::CStr;
use std::ptr::NonNull;

use mupdf_sys::*;

use crate::{
    context, link::LinkDestination, non_null, Device, DisplayList, Error, IRect, Link, Matrix,
    Pixmap, Rect, TextPage,
};

/// A page of a PDF. It keeps its document open.
#[derive(Debug)]
pub struct Page {
    pub(crate) inner: NonNull<fz_page>,
}

impl Page {
    pub fn bounds(&self) -> Result<Rect, Error> {
        unsafe { ffi_try!(mupdf_bound_page(context(), self.inner.as_ptr())) }.map(Into::into)
    }

    /// The page as it looks, in RGB on white.
    pub fn to_pixmap(&self, ctm: &Matrix) -> Result<Pixmap, Error> {
        unsafe {
            ffi_try!(mupdf_page_to_pixmap(
                context(),
                self.inner.as_ptr(),
                ctm.into()
            ))
        }
        .map(|inner| unsafe { Pixmap::from_raw(inner) })
    }

    pub fn to_text_page(&self) -> Result<TextPage, Error> {
        let inner = unsafe { ffi_try!(mupdf_page_to_text_page(context(), self.inner.as_ptr())) }?;
        Ok(TextPage {
            inner: non_null(inner)?,
        })
    }

    pub fn to_display_list(&self, annotations: bool) -> Result<DisplayList, Error> {
        unsafe {
            ffi_try!(mupdf_page_to_display_list(
                context(),
                self.inner.as_ptr(),
                annotations
            ))
        }
        .and_then(|inner| unsafe { DisplayList::from_raw(inner) })
    }

    /// The same for drawing the page once: `ctm` maps the list to pixels, of
    /// which `area` holds the page. Marks that MuPDF draws slowly or coarsely
    /// come as finished pixels from `kernels` (see `mupdf/fitz/cove.h`).
    pub fn to_display_list_for(
        &self,
        kernels: &'static fz_cove_kernels,
        ctm: &Matrix,
        area: IRect,
    ) -> Result<DisplayList, Error> {
        unsafe {
            ffi_try!(mupdf_page_to_display_list_for(
                context(),
                self.inner.as_ptr(),
                kernels,
                ctm.into(),
                area.into()
            ))
        }
        .and_then(|inner| unsafe { DisplayList::from_raw(inner) })
    }

    pub fn run_contents(&self, device: &Device, ctm: &Matrix) -> Result<(), Error> {
        unsafe {
            ffi_try!(mupdf_run_page_contents(
                context(),
                self.inner.as_ptr(),
                device.dev,
                ctm.into()
            ))
        }
    }

    pub fn run_annotations(&self, device: &Device, ctm: &Matrix) -> Result<(), Error> {
        unsafe {
            ffi_try!(mupdf_run_page_annots(
                context(),
                self.inner.as_ptr(),
                device.dev,
                ctm.into()
            ))
        }
    }

    pub fn run_widgets(&self, device: &Device, ctm: &Matrix) -> Result<(), Error> {
        unsafe {
            ffi_try!(mupdf_run_page_widgets(
                context(),
                self.inner.as_ptr(),
                device.dev,
                ctm.into()
            ))
        }
    }

    pub fn links(&self) -> Result<Vec<Link>, Error> {
        let head = unsafe { ffi_try!(mupdf_load_links(context(), self.inner.as_ptr())) }?;
        let mut links = Vec::new();
        // SAFETY: a list of our own that ends in null, and the page's document is open.
        unsafe {
            let doc = (*self.inner.as_ptr()).doc;
            let mut next = head;
            while let Some(link) = next.as_ref() {
                let uri = CStr::from_ptr(link.uri);
                links.push(Link {
                    bounds: link.rect.into(),
                    dest: LinkDestination::from_uri(doc, uri),
                    uri: uri.to_string_lossy().into_owned(),
                });
                next = link.next;
            }
            fz_drop_link(context(), head);
        }
        Ok(links)
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        // SAFETY: the page is ours to drop.
        unsafe { fz_drop_page(context(), self.inner.as_ptr()) };
    }
}
