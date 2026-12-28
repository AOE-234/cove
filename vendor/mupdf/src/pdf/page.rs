use std::ops::{Deref, DerefMut};
use std::ptr::NonNull;

use mupdf_sys::*;

use crate::pdf::{
    PdfAnnotation, PdfAnnotationType, PdfDocument, PdfObject, PdfRedactOptions, PdfWidget,
};
use crate::{context, Error, Matrix, Page, Point, Quad, Rect};

/// A [`Page`], with what only a PDF's pages have.
#[derive(Debug)]
pub struct PdfPage {
    page: Page,
}

impl PdfPage {
    /// # Safety
    ///
    /// `page` is a page of a PDF.
    pub(crate) unsafe fn new(page: Page) -> Self {
        Self { page }
    }

    pub(crate) fn as_ptr(&self) -> *mut pdf_page {
        // A pdf_page starts with its fz_page.
        self.page.inner.as_ptr().cast()
    }

    /// Adds a mark. One that cannot be finished is taken away again.
    fn add_annotation(
        &mut self,
        kind: PdfAnnotationType,
        finish: impl FnOnce(&Self, &mut PdfAnnotation) -> Result<(), Error>,
    ) -> Result<PdfAnnotation, Error> {
        // SAFETY: MuPDF gives a mark that is on this page, and a reference to it.
        let mut annot = unsafe {
            PdfAnnotation::from_raw(ffi_try!(mupdf_pdf_create_annot(
                context(),
                self.as_ptr(),
                kind as i32
            ))?)
        }?;
        match finish(self, &mut annot) {
            Ok(()) => Ok(annot),
            Err(error) => {
                let _ = self.delete_annotation(annot);
                Err(error)
            }
        }
    }

    /// Adds a mark that is a box: a square, circle, text box, note, stamp or redaction.
    pub fn add_box_annotation(
        &mut self,
        kind: PdfAnnotationType,
        rect: Rect,
    ) -> Result<PdfAnnotation, Error> {
        if kind == PdfAnnotationType::Redact {
            not_empty(rect)?;
        }
        self.add_annotation(kind, |_, annot| annot.set_rect(rect))
    }

    pub fn add_line_annotation(
        &mut self,
        start: Point,
        end: Point,
    ) -> Result<PdfAnnotation, Error> {
        let rect = around_line(&[start, end])?;
        self.add_annotation(PdfAnnotationType::Line, |page, annot| {
            annot.set_line(start, end)?;
            page.write_rect(annot, rect)
        })
    }

    /// Adds a polygon, which has three corners or more, or a line through two
    /// points or more.
    pub fn add_vertex_annotation(
        &mut self,
        kind: PdfAnnotationType,
        points: &[Point],
    ) -> Result<PdfAnnotation, Error> {
        let least = if kind == PdfAnnotationType::Polygon {
            3
        } else {
            2
        };
        if points.len() < least {
            return Err(Error::InvalidArgument(format!(
                "{kind:?} annotation requires at least {least} points"
            )));
        }
        let rect = around_line(points)?;
        self.add_annotation(kind, |page, annot| {
            annot.set_vertices(points)?;
            page.write_rect(annot, rect)
        })
    }

    pub fn add_ink_annotation(&mut self, strokes: &[Vec<Point>]) -> Result<PdfAnnotation, Error> {
        let rect = around_line(&strokes.concat())?;
        self.add_annotation(PdfAnnotationType::Ink, |page, annot| {
            annot.set_ink_list(strokes)?;
            page.write_rect(annot, rect)
        })
    }

    /// Adds a highlight, underline, strikeout or squiggle over `quads`.
    pub fn add_markup_annotation(
        &mut self,
        kind: PdfAnnotationType,
        quads: &[Quad],
    ) -> Result<PdfAnnotation, Error> {
        let corners = |quad: &Quad| [quad.ul, quad.ur, quad.lr, quad.ll];
        for quad in quads {
            let points = corners(quad);
            not_empty(Rect::around(points).unwrap_or_default())?;
            let area: f32 = (0..4)
                .map(|i| (points[i], points[(i + 1) % 4]))
                .map(|(a, b)| a.x * b.y - b.x * a.y)
                .sum();
            if (area * 0.5).abs() <= f32::EPSILON {
                return Err(empty());
            }
        }
        let rect = not_empty(Rect::around(quads.iter().flat_map(corners)).unwrap_or_default())?;
        self.add_annotation(kind, |page, annot| {
            annot.set_quad_points(quads)?;
            page.write_rect(annot, rect)
        })
    }

    /// Writes the /Rect of a mark whose kind has none MuPDF lets one set.
    fn write_rect(&self, annot: &PdfAnnotation, rect: Rect) -> Result<(), Error> {
        let to_pdf = self.ctm()?.invert().ok_or(Error::NonInvertibleMatrix)?;
        let rect = rect.transform(&to_pdf);
        let mut sides = self.document()?.new_array()?;
        for side in [rect.x0, rect.y0, rect.x1, rect.y1] {
            sides.array_push(PdfObject::new_real(side)?)?;
        }
        annot.object().dict_put("Rect", sides)
    }

    pub fn delete_annotation(&mut self, annot: PdfAnnotation) -> Result<(), Error> {
        if annot.page_ptr()? != self.as_ptr() {
            return Err(Error::InvalidArgument(
                "annotation does not belong to this page".to_owned(),
            ));
        }
        unsafe {
            ffi_try!(mupdf_pdf_delete_annot(
                context(),
                self.as_ptr(),
                annot.inner.as_ptr()
            ))
        }
    }

    /// Whether MuPDF composites the page contents through an isolated group.
    pub fn has_transparency(&self) -> bool {
        // Only reads the page's flag.
        unsafe { pdf_page_has_transparency(context(), self.as_ptr()) != 0 }
    }

    /// The marks, without links, popups and form fields.
    pub fn annotations(&self) -> impl Iterator<Item = PdfAnnotation> + '_ {
        // SAFETY: neither function does more than follow the page's list.
        let mut next = unsafe { pdf_first_annot(context(), self.as_ptr()) };
        std::iter::from_fn(move || unsafe {
            let annot = keep_annot(next)?;
            next = pdf_next_annot(context(), next);
            Some(annot)
        })
    }

    /// The form fields.
    pub fn widgets(&self) -> impl Iterator<Item = PdfWidget> + '_ {
        // SAFETY: neither function does more than follow the page's list.
        let mut next = unsafe { pdf_first_widget(context(), self.as_ptr()) };
        std::iter::from_fn(move || unsafe {
            let annot = keep_annot(next)?;
            next = pdf_next_widget(context(), next);
            Some(PdfWidget::new(annot))
        })
    }

    pub fn load_widget(&self, xref: i32) -> Result<Option<PdfWidget>, Error> {
        for widget in self.widgets() {
            if widget.xref()? == xref {
                return Ok(Some(widget));
            }
        }
        Ok(None)
    }

    /// Draws the marks and fields that need it anew. Whether any did.
    pub fn update(&mut self) -> Result<bool, Error> {
        unsafe { ffi_try!(mupdf_pdf_update_page(context(), self.as_ptr())) }
    }

    /// An error if the page has something that MuPDF cannot read, and that a
    /// redaction would lose.
    pub fn check_is_read(&self) -> Result<(), Error> {
        unsafe { ffi_try!(mupdf_pdf_check_page_is_read(context(), self.as_ptr())) }
    }

    /// Removes what lies under the page's redaction marks, and the marks.
    pub fn redact_with_options(&mut self, options: PdfRedactOptions) -> Result<bool, Error> {
        let mut options = options.into_raw();
        unsafe {
            ffi_try!(mupdf_pdf_redact_page_with_options(
                context(),
                self.as_ptr(),
                &raw mut options
            ))
        }
    }

    pub fn object(&self) -> PdfObject {
        unsafe { PdfObject::from_raw_keep_ref((*self.as_ptr()).obj) }
    }

    fn document(&self) -> Result<PdfDocument, Error> {
        let doc = crate::non_null(unsafe { (*self.as_ptr()).doc })?;
        Ok(unsafe { PdfDocument::from_raw(pdf_keep_document(context(), doc.as_ptr())) })
    }

    /// The page's `/Contents` as it is there: a stream or an array of streams.
    pub fn contents(&self) -> Result<Option<PdfObject>, Error> {
        self.object().get_dict("Contents")
    }

    /// The page's own `/Resources`. A page without them gets a copy of those
    /// of the page tree, so that adding to them changes no other page and
    /// hides nothing the page uses.
    pub fn resources(&self) -> Result<PdfObject, Error> {
        let mut page = self.object();
        let resources = match page.get_dict("Resources")? {
            Some(own) if own.is_dict()? => return Ok(own),
            Some(_) => None,
            None => page.get_dict_inheritable("Resources")?,
        };
        let mut document = self.document()?;
        let resources = match resources {
            Some(inherited) if inherited.is_dict()? => inherited.copy_dict()?,
            _ => document.new_dict()?,
        };
        let resources = document.add_object(&resources)?;
        page.dict_put("Resources", resources.try_clone()?)?;
        Ok(resources)
    }

    /// The object numbers of the images among the page's resources, 0 for one
    /// written in place.
    pub fn images(&self) -> Result<Vec<i32>, Error> {
        let mut images = Vec::new();
        let Some(resources) = self.object().get_dict_inheritable("Resources")? else {
            return Ok(images);
        };
        let Some(named) = resources.get_dict("XObject")? else {
            return Ok(images);
        };
        for index in 0..named.dict_len()? as i32 {
            let Some(object) = named.get_dict_val(index)? else {
                continue;
            };
            let kind = object.get_dict("Subtype")?;
            if kind.is_some_and(|kind| kind.as_name().is_ok_and(|kind| kind == b"Image")) {
                images.push(object.as_indirect().unwrap_or(0));
            }
        }
        Ok(images)
    }

    pub fn rotation(&self) -> Result<i32, Error> {
        match self.object().get_dict_inheritable("Rotate")? {
            Some(rotate) => rotate.as_int(),
            None => Ok(0),
        }
    }

    pub fn set_rotation(&mut self, rotate: i32) -> Result<(), Error> {
        unsafe {
            ffi_try!(mupdf_pdf_page_set_rotation(
                context(),
                self.as_ptr(),
                rotate
            ))
        }
    }

    /// From the PDF's coordinates to the page as it is shown.
    pub fn ctm(&self) -> Result<Matrix, Error> {
        unsafe { ffi_try!(mupdf_pdf_page_transform(context(), self.as_ptr())) }.map(Into::into)
    }
}

/// A hold on a mark of a page's list, or `None` at its end.
///
/// # Safety
///
/// `ptr` is null or a mark on a page that is alive.
unsafe fn keep_annot(ptr: *mut pdf_annot) -> Option<PdfAnnotation> {
    let ptr = NonNull::new(ptr)?.as_ptr();
    // SAFETY: Upheld by the caller.
    unsafe { PdfAnnotation::from_raw(pdf_keep_annot(context(), ptr)) }.ok()
}

fn empty() -> Error {
    Error::InvalidArgument("annotation requires a non-empty valid area".to_owned())
}

fn not_empty(rect: Rect) -> Result<Rect, Error> {
    // Not a number is on neither side of the other edge.
    if rect.x0 < rect.x1 && rect.y0 < rect.y1 {
        Ok(rect)
    } else {
        Err(empty())
    }
}

/// The box of a line through `points`, with room for its thickness.
fn around_line(points: &[Point]) -> Result<Rect, Error> {
    const ROOM: f32 = 3.0;
    let rect = Rect::around(points.iter().copied()).ok_or_else(empty)?;
    not_empty(Rect::new(
        rect.x0 - ROOM,
        rect.y0 - ROOM,
        rect.x1 + ROOM,
        rect.y1 + ROOM,
    ))
}

impl Deref for PdfPage {
    type Target = Page;

    fn deref(&self) -> &Page {
        &self.page
    }
}

impl DerefMut for PdfPage {
    fn deref_mut(&mut self) -> &mut Page {
        &mut self.page
    }
}
