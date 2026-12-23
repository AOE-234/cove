use std::ffi::CStr;

use mupdf_sys::*;

use crate::{context, Point, Rect};

/// A link on a page.
#[derive(Debug)]
pub struct Link {
    pub bounds: Rect,
    pub dest: Option<LinkDestination>,
    pub uri: String,
}

/// A bookmark, and those under it.
#[derive(Debug)]
pub struct Outline {
    pub title: String,
    pub uri: Option<String>,
    pub dest: Option<LinkDestination>,
    pub down: Vec<Outline>,
}

/// A place in the same document.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinkDestination {
    pub page: u32,
    /// The spot to show at the top left of the window, if it names one.
    pub point: Option<Point>,
}

impl LinkDestination {
    /// `None` for a web address, and for a place MuPDF cannot find.
    pub(crate) fn from_uri(doc: *mut fz_document, uri: &CStr) -> Option<Self> {
        if unsafe { fz_is_external_link(context(), uri.as_ptr()) } != 0 {
            return None;
        }
        let dest =
            unsafe { ffi_try!(mupdf_resolve_link_dest(context(), doc, uri.as_ptr())) }.ok()?;
        // MuPDF writes NaN for what the link leaves open.
        let or_zero = |v: f32| if v.is_nan() { 0.0 } else { v };
        #[allow(non_upper_case_globals)]
        let point = match dest.type_ {
            FZ_LINK_DEST_XYZ => Some(Point::new(or_zero(dest.x), or_zero(dest.y))),
            FZ_LINK_DEST_FIT_H | FZ_LINK_DEST_FIT_BH if !dest.y.is_nan() => {
                Some(Point::new(0.0, dest.y))
            }
            _ => None,
        };
        Some(Self {
            // A PDF is one chapter.
            page: u32::try_from(dest.loc.page).ok()?,
            point,
        })
    }
}
