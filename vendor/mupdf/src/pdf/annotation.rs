use std::ffi::{c_char, c_int, c_uint, CStr, CString};
use std::ptr::NonNull;

use mupdf_sys::*;

use crate::color::AnnotationColor;
use crate::pdf::{object::readable_text, PdfObject};
use crate::{context, from_enum, Error, Matrix, Point, Quad, Rect};

from_enum! { pdf_annot_type => c_uint,
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub enum PdfAnnotationType {
        Text = PDF_ANNOT_TEXT,
        Link = PDF_ANNOT_LINK,
        FreeText = PDF_ANNOT_FREE_TEXT,
        Line = PDF_ANNOT_LINE,
        Square = PDF_ANNOT_SQUARE,
        Circle = PDF_ANNOT_CIRCLE,
        Polygon = PDF_ANNOT_POLYGON,
        PolyLine = PDF_ANNOT_POLY_LINE,
        Highlight = PDF_ANNOT_HIGHLIGHT,
        Underline = PDF_ANNOT_UNDERLINE,
        Squiggly = PDF_ANNOT_SQUIGGLY,
        StrikeOut = PDF_ANNOT_STRIKE_OUT,
        Redact = PDF_ANNOT_REDACT,
        Stamp = PDF_ANNOT_STAMP,
        Caret = PDF_ANNOT_CARET,
        Ink = PDF_ANNOT_INK,
        Popup = PDF_ANNOT_POPUP,
        FileAttachment = PDF_ANNOT_FILE_ATTACHMENT,
        Sound = PDF_ANNOT_SOUND,
        Movie = PDF_ANNOT_MOVIE,
        RichMedia = PDF_ANNOT_RICH_MEDIA,
        Widget = PDF_ANNOT_WIDGET,
        Screen = PDF_ANNOT_SCREEN,
        PrinterMark = PDF_ANNOT_PRINTER_MARK,
        TrapNet = PDF_ANNOT_TRAP_NET,
        Watermark = PDF_ANNOT_WATERMARK,
        ThreeD = PDF_ANNOT_3D,
        Projection = PDF_ANNOT_PROJECTION,
        Unknown = PDF_ANNOT_UNKNOWN,
    }
}

from_enum! { pdf_line_ending => pdf_line_ending,
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub enum LineEndingStyle {
        None = PDF_ANNOT_LE_NONE,
        Square = PDF_ANNOT_LE_SQUARE,
        Circle = PDF_ANNOT_LE_CIRCLE,
        Diamond = PDF_ANNOT_LE_DIAMOND,
        OpenArrow = PDF_ANNOT_LE_OPEN_ARROW,
        ClosedArrow = PDF_ANNOT_LE_CLOSED_ARROW,
        Butt = PDF_ANNOT_LE_BUTT,
        ROpenArrow = PDF_ANNOT_LE_R_OPEN_ARROW,
        RClosedArrow = PDF_ANNOT_LE_R_CLOSED_ARROW,
        Slash = PDF_ANNOT_LE_SLASH,
    }
}

from_enum! { pdf_border_style => pdf_border_style,
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub enum AnnotationBorderStyle {
        Solid = PDF_BORDER_STYLE_SOLID,
        Dashed = PDF_BORDER_STYLE_DASHED,
        Beveled = PDF_BORDER_STYLE_BEVELED,
        Inset = PDF_BORDER_STYLE_INSET,
        Underline = PDF_BORDER_STYLE_UNDERLINE,
    }
}

from_enum! { c_int => c_int,
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub enum AnnotationTextAlign {
        Left = PDF_ANNOT_Q_LEFT,
        Center = PDF_ANNOT_Q_CENTER,
        Right = PDF_ANNOT_Q_RIGHT,
    }
}

from_enum! { c_int => c_int,
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub enum PdfRedactImageMethod {
        None = PDF_REDACT_IMAGE_NONE,
        Remove = PDF_REDACT_IMAGE_REMOVE,
        Pixels = PDF_REDACT_IMAGE_PIXELS,
        RemoveUnlessInvisible = PDF_REDACT_IMAGE_REMOVE_UNLESS_INVISIBLE,
    }
}

from_enum! { c_int => c_int,
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub enum PdfRedactLineArtMethod {
        None = PDF_REDACT_LINE_ART_NONE,
        RemoveIfCovered = PDF_REDACT_LINE_ART_REMOVE_IF_COVERED,
        RemoveIfTouched = PDF_REDACT_LINE_ART_REMOVE_IF_TOUCHED,
    }
}

from_enum! { c_int => c_int,
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub enum PdfRedactTextMethod {
        Remove = PDF_REDACT_TEXT_REMOVE,
        None = PDF_REDACT_TEXT_NONE,
        RemoveInvisible = PDF_REDACT_TEXT_REMOVE_INVISIBLE,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PdfRedactOptions {
    pub black_boxes: bool,
    pub image_method: PdfRedactImageMethod,
    pub line_art: PdfRedactLineArtMethod,
    pub text: PdfRedactTextMethod,
}

impl PdfRedactOptions {
    /// What MuPDF does when it is given no options.
    pub const fn mupdf_default() -> Self {
        Self {
            black_boxes: false,
            image_method: PdfRedactImageMethod::Pixels,
            line_art: PdfRedactLineArtMethod::None,
            text: PdfRedactTextMethod::Remove,
        }
    }

    pub(crate) fn into_raw(self) -> pdf_redact_options {
        pdf_redact_options {
            black_boxes: c_int::from(self.black_boxes),
            image_method: self.image_method.into(),
            line_art: self.line_art.into(),
            text: self.text.into(),
        }
    }
}

bitflags::bitflags! {
    /// The flags used here. The others are kept as they are.
    pub struct AnnotationFlags: i32 {
        const IS_INVISIBLE = PDF_ANNOT_IS_INVISIBLE as _;
        const IS_HIDDEN = PDF_ANNOT_IS_HIDDEN as _;
        const NO_ZOOM = PDF_ANNOT_IS_NO_ZOOM as _;
        const NO_ROTATE = PDF_ANNOT_IS_NO_ROTATE as _;
        const NO_VIEW = PDF_ANNOT_IS_NO_VIEW as _;
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnnotationDefaultAppearance {
    pub font_name: String,
    pub size: f32,
    pub color: Option<AnnotationColor>,
}

/// A mark or form field, and its hold on the page it is on.
#[derive(Debug)]
pub struct PdfAnnotation {
    pub(crate) inner: NonNull<pdf_annot>,
    page: NonNull<pdf_page>,
}

/// Calls MuPDF with this mark, which must still be on its page.
macro_rules! with_annot {
    ($annot:expr, $func:ident $(, $arg:expr)*) => {{
        let annot: &$crate::pdf::PdfAnnotation = $annot;
        annot.page_ptr()?;
        // SAFETY: the mark is on a page, and it holds that page.
        unsafe { ffi_try!($func($crate::context(), annot.inner.as_ptr() $(, $arg)*)) }
    }};
}
pub(super) use with_annot;

impl PdfAnnotation {
    /// Takes over one reference to a mark.
    ///
    /// # Safety
    ///
    /// `ptr` is a mark that is on a page, and the caller gives away its reference.
    pub(crate) unsafe fn from_raw(ptr: *mut pdf_annot) -> Result<Self, Error> {
        let inner = crate::non_null(ptr)?;
        // SAFETY: Upheld by the caller.
        let page = crate::non_null(unsafe { pdf_annot_page(context(), ptr) })?;
        unsafe { pdf_keep_page(context(), page.as_ptr()) };
        Ok(Self { inner, page })
    }

    /// The page the mark is on. A mark that was deleted is on none, and
    /// MuPDF's functions must not be called with it.
    pub(super) fn page_ptr(&self) -> Result<*mut pdf_page, Error> {
        let page = unsafe { pdf_annot_page(context(), self.inner.as_ptr()) };
        if page.is_null() {
            return Err(Error::InvalidArgument(
                "annotation is no longer attached to a page".to_owned(),
            ));
        }
        Ok(page)
    }

    pub fn r#type(&self) -> Result<PdfAnnotationType, Error> {
        with_annot!(self, mupdf_pdf_annot_type)
            .map(|kind| PdfAnnotationType::try_from(kind).unwrap_or(PdfAnnotationType::Unknown))
    }

    /// The dictionary that is this mark in the file.
    pub fn object(&self) -> PdfObject {
        unsafe { PdfObject::from_raw_keep_ref(pdf_annot_obj(context(), self.inner.as_ptr())) }
    }

    /// The number of its object in the file.
    pub fn xref(&self) -> Result<i32, Error> {
        self.page_ptr()?;
        self.object().as_indirect()
    }

    /// Draws the mark anew if it needs that.
    pub fn update(&mut self) -> Result<bool, Error> {
        with_annot!(self, mupdf_pdf_update_annot).map(|changed| changed != 0)
    }

    pub fn flags(&self) -> Result<AnnotationFlags, Error> {
        with_annot!(self, mupdf_pdf_annot_flags).map(AnnotationFlags::from_bits_retain)
    }

    pub fn set_flags(&mut self, flags: AnnotationFlags) -> Result<(), Error> {
        with_annot!(self, mupdf_pdf_set_annot_flags, flags.bits())
    }

    pub fn color(&self) -> Result<Option<AnnotationColor>, Error> {
        let mut color = [0.0; 4];
        let n = with_annot!(self, mupdf_pdf_annot_color, color.as_mut_ptr())?;
        color_from(n, color)
    }

    pub fn set_color(&mut self, color: AnnotationColor) -> Result<(), Error> {
        let (n, color) = components(color);
        with_annot!(self, mupdf_pdf_set_annot_color, n, color.as_ptr())
    }

    pub fn interior_color(&self) -> Result<Option<AnnotationColor>, Error> {
        let mut color = [0.0; 4];
        let n = with_annot!(self, mupdf_pdf_annot_interior_color, color.as_mut_ptr())?;
        color_from(n, color)
    }

    pub fn set_interior_color(&mut self, color: AnnotationColor) -> Result<(), Error> {
        let (n, color) = components(color);
        with_annot!(self, mupdf_pdf_set_annot_interior_color, n, color.as_ptr())
    }

    pub fn line(&self) -> Result<(Point, Point), Error> {
        let [mut start, mut end] = [fz_point { x: 0.0, y: 0.0 }; 2];
        with_annot!(self, mupdf_pdf_annot_line, &raw mut start, &raw mut end)?;
        Ok((start.into(), end.into()))
    }

    pub fn set_line(&mut self, start: Point, end: Point) -> Result<(), Error> {
        with_annot!(self, mupdf_pdf_set_annot_line, start.into(), end.into())
    }

    pub fn line_ending_styles(&self) -> Result<(LineEndingStyle, LineEndingStyle), Error> {
        let [mut start, mut end] = [PDF_ANNOT_LE_NONE; 2];
        with_annot!(
            self,
            mupdf_pdf_annot_line_ending_styles,
            &raw mut start,
            &raw mut end
        )?;
        Ok((start.try_into()?, end.try_into()?))
    }

    pub fn set_line_ending_styles(
        &mut self,
        start: LineEndingStyle,
        end: LineEndingStyle,
    ) -> Result<(), Error> {
        with_annot!(
            self,
            mupdf_pdf_set_annot_line_ending_styles,
            start.into(),
            end.into()
        )
    }

    /// The box of the mark on the page as it is shown.
    pub fn rect(&self) -> Result<Rect, Error> {
        match with_annot!(self, mupdf_pdf_annot_rect) {
            Ok(rect) => Ok(rect.into()),
            // MuPDF refuses kinds whose box follows from their points, such as ink.
            Err(error) => {
                let rect = self.object().get_dict("Rect")?;
                let Some(rect) = rect.filter(|rect| rect.len().is_ok_and(|len| len >= 4)) else {
                    return Err(error);
                };
                let side = |index| -> Result<f32, Error> {
                    let side = rect.get_array(index)?;
                    side.ok_or(Error::UnexpectedNullPtr)?.as_float()
                };
                let ctm: Matrix =
                    unsafe { ffi_try!(mupdf_pdf_page_transform(context(), self.page_ptr()?)) }?
                        .into();
                Ok(Rect::new(side(0)?, side(1)?, side(2)?, side(3)?).transform(&ctm))
            }
        }
    }

    /// The box it is drawn in. An icon that stays upright and the same size
    /// leaves its rect when the page is turned.
    pub fn bounds(&self) -> Result<Rect, Error> {
        with_annot!(self, mupdf_pdf_bound_annot).map(Into::into)
    }

    pub fn set_rect(&mut self, rect: Rect) -> Result<(), Error> {
        with_annot!(self, mupdf_pdf_set_annot_rect, rect.into())
    }

    pub fn quad_points(&self) -> Result<Vec<Quad>, Error> {
        let count = with_annot!(self, mupdf_pdf_annot_quad_point_count)?;
        (0..count)
            .map(|i| with_annot!(self, mupdf_pdf_annot_quad_point, i).map(Into::into))
            .collect()
    }

    pub fn set_quad_points(&mut self, quads: &[Quad]) -> Result<(), Error> {
        if quads.is_empty() {
            return Err(Error::InvalidArgument(
                "annotation quad points must not be empty".to_owned(),
            ));
        }
        let quads: Vec<fz_quad> = quads.iter().cloned().map(Into::into).collect();
        with_annot!(
            self,
            mupdf_pdf_set_annot_quad_points,
            quads.len().try_into()?,
            quads.as_ptr()
        )
    }

    pub fn author(&self) -> Result<Option<&str>, Error> {
        self.text(with_annot!(self, mupdf_pdf_annot_author)?)
    }

    /// The author as far as it can be read.
    pub fn readable_author(&self) -> Result<Option<String>, Error> {
        let text = with_annot!(self, mupdf_pdf_annot_author)?;
        // SAFETY: null, or a text MuPDF keeps with this mark's object.
        Ok(unsafe { readable_text(text) })
    }

    pub fn set_author(&mut self, author: &str) -> Result<(), Error> {
        let author = CString::new(author)?;
        with_annot!(self, mupdf_pdf_set_annot_author, author.as_ptr())
    }

    pub fn contents(&self) -> Result<Option<&str>, Error> {
        self.text(with_annot!(self, mupdf_pdf_annot_contents)?)
    }

    /// The words as far as they can be read.
    pub fn readable_contents(&self) -> Result<Option<String>, Error> {
        let text = with_annot!(self, mupdf_pdf_annot_contents)?;
        // SAFETY: null, or a text MuPDF keeps with this mark's object.
        Ok(unsafe { readable_text(text) })
    }

    pub fn set_contents(&mut self, contents: &str) -> Result<(), Error> {
        let contents = CString::new(contents)?;
        with_annot!(self, mupdf_pdf_set_annot_contents, contents.as_ptr())
    }

    /// `ptr` is null or a text MuPDF keeps with this mark's object.
    fn text(&self, ptr: *const c_char) -> Result<Option<&str>, Error> {
        if ptr.is_null() {
            return Ok(None);
        }
        let text = unsafe { CStr::from_ptr(ptr) };
        text.to_str().map(Some).map_err(|_| Error::InvalidUtf8)
    }

    pub fn opacity(&self) -> Result<f32, Error> {
        with_annot!(self, mupdf_pdf_annot_opacity)
    }

    pub fn set_opacity(&mut self, opacity: f32) -> Result<(), Error> {
        with_annot!(self, mupdf_pdf_set_annot_opacity, opacity)
    }

    pub fn border_width(&self) -> Result<f32, Error> {
        with_annot!(self, mupdf_pdf_annot_border_width)
    }

    pub fn set_border_width(&mut self, width: f32) -> Result<(), Error> {
        with_annot!(self, mupdf_pdf_set_annot_border_width, width)
    }

    pub fn border_style(&self) -> Result<AnnotationBorderStyle, Error> {
        with_annot!(self, mupdf_pdf_annot_border_style)?.try_into()
    }

    pub fn set_border_style(&mut self, style: AnnotationBorderStyle) -> Result<(), Error> {
        with_annot!(self, mupdf_pdf_set_annot_border_style, style.into())
    }

    pub fn clear_border_dash_pattern(&mut self) -> Result<(), Error> {
        with_annot!(self, mupdf_pdf_clear_annot_border_dash)
    }

    pub fn set_border_dash_pattern(&mut self, lengths: &[f32]) -> Result<(), Error> {
        self.clear_border_dash_pattern()?;
        for length in lengths {
            with_annot!(self, mupdf_pdf_add_annot_border_dash_item, *length)?;
        }
        Ok(())
    }

    pub fn quadding(&self) -> Result<AnnotationTextAlign, Error> {
        with_annot!(self, mupdf_pdf_annot_quadding)?.try_into()
    }

    pub fn set_quadding(&mut self, align: AnnotationTextAlign) -> Result<(), Error> {
        with_annot!(self, mupdf_pdf_set_annot_quadding, align.into())
    }

    pub fn vertices(&self) -> Result<Vec<Point>, Error> {
        let count = with_annot!(self, mupdf_pdf_annot_vertex_count)?;
        (0..count)
            .map(|i| with_annot!(self, mupdf_pdf_annot_vertex, i).map(Into::into))
            .collect()
    }

    pub fn set_vertices(&mut self, points: &[Point]) -> Result<(), Error> {
        with_annot!(
            self,
            mupdf_pdf_set_annot_vertices,
            points.len().try_into()?,
            // Point has the layout of fz_point.
            points.as_ptr().cast()
        )
    }

    pub fn ink_list(&self) -> Result<Vec<Vec<Point>>, Error> {
        let strokes = with_annot!(self, mupdf_pdf_annot_ink_list_count)?;
        (0..strokes)
            .map(|i| {
                let count = with_annot!(self, mupdf_pdf_annot_ink_list_stroke_count, i)?;
                let mut stroke = vec![Point::new(0., 0.); count as usize];
                // Point has the layout of fz_point, and `count` of them are
                // written, or none and an error returned.
                with_annot!(
                    self,
                    mupdf_pdf_read_ink_stroke,
                    i,
                    count,
                    stroke.as_mut_ptr().cast()
                )?;
                Ok(stroke)
            })
            .collect()
    }

    pub fn set_ink_list(&mut self, strokes: &[Vec<Point>]) -> Result<(), Error> {
        if strokes.iter().any(Vec::is_empty) {
            return Err(Error::InvalidArgument(
                "ink annotation strokes must not be empty".to_owned(),
            ));
        }
        let counts = strokes
            .iter()
            .map(|stroke| c_int::try_from(stroke.len()))
            .collect::<Result<Vec<_>, _>>()?;
        let points: Vec<fz_point> = strokes.iter().flatten().map(|&p| p.into()).collect();
        with_annot!(
            self,
            mupdf_pdf_set_annot_ink_list,
            counts.len().try_into()?,
            counts.as_ptr(),
            points.as_ptr()
        )
    }

    pub fn default_appearance(&self) -> Result<Option<AnnotationDefaultAppearance>, Error> {
        if with_annot!(self, mupdf_pdf_annot_has_default_appearance)? == 0 {
            return Ok(None);
        }
        let mut font_name = [0 as c_char; 256];
        let mut size = 0.0;
        let mut n = 0;
        let mut color = [0.0; 4];
        with_annot!(
            self,
            mupdf_pdf_annot_default_appearance_unmapped,
            font_name.as_mut_ptr(),
            font_name.len().try_into()?,
            &raw mut size,
            &raw mut n,
            color.as_mut_ptr()
        )?;
        let font_name = unsafe { CStr::from_ptr(font_name.as_ptr()) }
            .to_str()
            .map_err(|_| Error::InvalidUtf8)?;
        Ok(Some(AnnotationDefaultAppearance {
            font_name: font_name.to_owned(),
            size,
            color: color_from(n, color)?,
        }))
    }

    pub fn set_default_appearance(
        &mut self,
        font_name: &str,
        size: f32,
        color: AnnotationColor,
    ) -> Result<(), Error> {
        let font_name = CString::new(font_name)?;
        let (n, color) = components(color);
        with_annot!(
            self,
            mupdf_pdf_set_annot_default_appearance,
            font_name.as_ptr(),
            size,
            n,
            color.as_ptr()
        )
    }
}

impl Drop for PdfAnnotation {
    fn drop(&mut self) {
        // SAFETY: both references are ours.
        unsafe {
            pdf_drop_annot(context(), self.inner.as_ptr());
            pdf_drop_page(context(), self.page.as_ptr());
        }
    }
}

fn components(color: AnnotationColor) -> (c_int, [f32; 4]) {
    match color {
        AnnotationColor::Gray(gray) => (1, [gray, 0.0, 0.0, 0.0]),
        AnnotationColor::Rgb { red, green, blue } => (3, [red, green, blue, 0.0]),
        AnnotationColor::Cmyk {
            cyan,
            magenta,
            yellow,
            key,
        } => (4, [cyan, magenta, yellow, key]),
    }
}

fn color_from(n: c_int, color: [f32; 4]) -> Result<Option<AnnotationColor>, Error> {
    let [a, b, c, d] = color;
    match n {
        0 => Ok(None),
        1 => Ok(Some(AnnotationColor::Gray(a))),
        3 => Ok(Some(AnnotationColor::Rgb {
            red: a,
            green: b,
            blue: c,
        })),
        4 => Ok(Some(AnnotationColor::Cmyk {
            cyan: a,
            magenta: b,
            yellow: c,
            key: d,
        })),
        _ => Err(Error::UnknownEnumVariant),
    }
}
