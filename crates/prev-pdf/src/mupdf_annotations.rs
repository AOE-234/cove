//! Reads and writes annotations and form fields with MuPDF.

use mupdf::color::AnnotationColor;
use mupdf::pdf::{
    AnnotationBorderStyle, AnnotationFlags, AnnotationTextAlign, LineEndingStyle, PdfAnnotation,
    PdfAnnotationType, PdfDocument, PdfObject, PdfPage, WidgetType,
};
use mupdf::{Buffer, Colorspace, Image, Pixmap};

use crate::annotation::{
    Align, Annotation, Field, FieldKind, Font, Kind, LineEnd, NOTE_ICON, REDACTION_SHADE, Removed,
    RemovedEntries, RemovedEntry, Rgb, StampContent, Style, TextMarkup,
};
use crate::engine::{Error, Result};
use crate::geometry::{Point, Quad, Rect};
use crate::rich;

mod appearance;
mod forms;
mod read;
mod write;

pub(crate) use appearance::*;
pub(crate) use read::*;
pub(crate) use write::*;

fn engine_error(error: mupdf::Error) -> Error {
    Error::Engine(error.to_string())
}

/// Converts between prev's page space (origin at the page's top-left) and
/// MuPDF's, which is offset by the page bounds' origin.
#[derive(Clone, Copy)]
pub(crate) struct Space {
    pub x0: f32,
    pub y0: f32,
}

impl Space {
    pub fn of(page: &PdfPage) -> Result<Self> {
        let bounds = page.bounds().map_err(engine_error)?;
        Ok(Self {
            x0: bounds.x0,
            y0: bounds.y0,
        })
    }

    fn point(self, point: mupdf::Point) -> Point {
        Point::new(point.x - self.x0, point.y - self.y0)
    }

    fn to_mupdf(self, point: Point) -> mupdf::Point {
        mupdf::Point::new(point.x + self.x0, point.y + self.y0)
    }

    fn rect(self, rect: mupdf::Rect) -> Rect {
        Rect::new(
            rect.x0 - self.x0,
            rect.y0 - self.y0,
            rect.x1 - self.x0,
            rect.y1 - self.y0,
        )
    }

    fn to_mupdf_rect(self, rect: Rect) -> mupdf::Rect {
        mupdf::Rect::new(
            rect.x0 + self.x0,
            rect.y0 + self.y0,
            rect.x1 + self.x0,
            rect.y1 + self.y0,
        )
    }

    fn quad(self, quad: mupdf::Quad) -> Quad {
        Quad {
            ul: self.point(quad.ul),
            ur: self.point(quad.ur),
            ll: self.point(quad.ll),
            lr: self.point(quad.lr),
        }
    }

    fn to_mupdf_quad(self, quad: Quad) -> mupdf::Quad {
        mupdf::Quad::new(
            self.to_mupdf(quad.ul),
            self.to_mupdf(quad.ur),
            self.to_mupdf(quad.ll),
            self.to_mupdf(quad.lr),
        )
    }
}

fn rgb(color: Option<AnnotationColor>) -> Option<Rgb> {
    match color? {
        AnnotationColor::Gray(gray) => Some(Rgb::new(gray, gray, gray)),
        AnnotationColor::Rgb { red, green, blue } => Some(Rgb::new(red, green, blue)),
        AnnotationColor::Cmyk {
            cyan,
            magenta,
            yellow,
            key,
        } => Some(Rgb::new(
            (1.0 - cyan) * (1.0 - key),
            (1.0 - magenta) * (1.0 - key),
            (1.0 - yellow) * (1.0 - key),
        )),
    }
}

fn annotation_color(color: Rgb) -> AnnotationColor {
    AnnotationColor::Rgb {
        red: color.red,
        green: color.green,
        blue: color.blue,
    }
}

fn line_end(style: LineEndingStyle) -> LineEnd {
    match style {
        LineEndingStyle::OpenArrow => LineEnd::OpenArrow,
        LineEndingStyle::ClosedArrow => LineEnd::ClosedArrow,
        LineEndingStyle::Circle => LineEnd::Circle,
        LineEndingStyle::Square => LineEnd::Square,
        LineEndingStyle::Diamond => LineEnd::Diamond,
        LineEndingStyle::Butt => LineEnd::Butt,
        LineEndingStyle::Slash => LineEnd::Slash,
        _ => LineEnd::None,
    }
}

fn line_ending_style(end: LineEnd) -> LineEndingStyle {
    match end {
        LineEnd::None => LineEndingStyle::None,
        LineEnd::OpenArrow => LineEndingStyle::OpenArrow,
        LineEnd::ClosedArrow => LineEndingStyle::ClosedArrow,
        LineEnd::Circle => LineEndingStyle::Circle,
        LineEnd::Square => LineEndingStyle::Square,
        LineEnd::Diamond => LineEndingStyle::Diamond,
        LineEnd::Butt => LineEndingStyle::Butt,
        LineEnd::Slash => LineEndingStyle::Slash,
    }
}

fn string_entry(object: &PdfObject, key: &str) -> Option<String> {
    object
        .get_dict(key)
        .ok()
        .flatten()
        .and_then(|value| value.as_string().ok())
        .filter(|value| !value.is_empty())
}

/// The id prev uses: `/NM` when present, otherwise the object number.
fn annotation_id(annot: &PdfAnnotation) -> String {
    string_entry(&annot.object(), "NM")
        .unwrap_or_else(|| format!("object-{}", annot.xref().unwrap_or(0)))
}

fn hidden_type(kind: PdfAnnotationType) -> bool {
    matches!(
        kind,
        PdfAnnotationType::Popup | PdfAnnotationType::Widget | PdfAnnotationType::Link
    )
}

fn find(page: &PdfPage, id: &str) -> Result<PdfAnnotation> {
    page.annotations()
        .find(|annot| annotation_id(annot) == id)
        .ok_or_else(|| Error::Engine(format!("no annotation {id}")))
}
