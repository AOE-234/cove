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

pub(crate) fn read_annotations(page: &PdfPage) -> Result<Vec<Annotation>> {
    let space = Space::of(page)?;
    let mut annotations = Vec::new();
    for annot in page.annotations() {
        let Ok(annotation_type) = annot.r#type() else {
            continue;
        };
        if hidden_type(annotation_type) {
            continue;
        }
        annotations.push(read_annotation(&annot, annotation_type, space)?);
    }
    Ok(annotations)
}

fn read_annotation(
    annot: &PdfAnnotation,
    annotation_type: PdfAnnotationType,
    space: Space,
) -> Result<Annotation> {
    let markup = |style| -> Result<Kind> {
        let quads = annot.quad_points().map_err(engine_error)?;
        Ok(Kind::Markup {
            style,
            quads: quads.into_iter().map(|quad| space.quad(quad)).collect(),
        })
    };
    let points = |points: Vec<mupdf::Point>| -> Vec<Point> {
        points.into_iter().map(|point| space.point(point)).collect()
    };
    let kind = match annotation_type {
        PdfAnnotationType::Highlight => markup(TextMarkup::Highlight)?,
        PdfAnnotationType::Underline => markup(TextMarkup::Underline)?,
        PdfAnnotationType::StrikeOut => markup(TextMarkup::StrikeOut)?,
        PdfAnnotationType::Squiggly => markup(TextMarkup::Squiggly)?,
        PdfAnnotationType::Ink => Kind::Ink(
            annot
                .ink_list()
                .map_err(engine_error)?
                .into_iter()
                .map(points)
                .collect(),
        ),
        PdfAnnotationType::Square => Kind::Square,
        PdfAnnotationType::Circle => Kind::Circle,
        PdfAnnotationType::Line => {
            let (start, end) = annot.line().map_err(engine_error)?;
            let (first, last) = annot
                .line_ending_styles()
                .unwrap_or((LineEndingStyle::None, LineEndingStyle::None));
            Kind::Line {
                start: space.point(start),
                end: space.point(end),
                endings: (line_end(first), line_end(last)),
            }
        }
        PdfAnnotationType::Polygon => {
            Kind::Polygon(points(annot.vertices().map_err(engine_error)?))
        }
        PdfAnnotationType::PolyLine => {
            Kind::PolyLine(points(annot.vertices().map_err(engine_error)?))
        }
        PdfAnnotationType::FreeText => Kind::FreeText,
        PdfAnnotationType::Text => Kind::Note,
        PdfAnnotationType::Stamp => Kind::Stamp,
        PdfAnnotationType::Redact => Kind::Redact,
        other => Kind::Other(format!("{other:?}")),
    };
    let rect = space.rect(annot.rect().map_err(engine_error)?);
    let mut style = Style {
        color: rgb(annot.color().ok().flatten()),
        fill: (kind != Kind::Redact)
            .then(|| rgb(annot.interior_color().ok().flatten()))
            .flatten(),
        line_width: annot.border_width().unwrap_or(1.0),
        dashed: annot.border_style().ok() == Some(AnnotationBorderStyle::Dashed),
        opacity: annot.opacity().unwrap_or(1.0),
        ..Style::default()
    };
    if kind == Kind::FreeText {
        if let Ok(Some(appearance)) = annot.default_appearance() {
            style.font = Font::from_resource_name(&appearance.font_name);
            style.font_size = appearance.size;
            style.text_color = rgb(appearance.color).unwrap_or(Rgb::BLACK);
        }
        style.align = match annot.quadding() {
            Ok(AnnotationTextAlign::Center) => Align::Center,
            Ok(AnnotationTextAlign::Right) => Align::Right,
            _ => Align::Left,
        };
    }
    let object = annot.object();
    if kind == Kind::Redact
        && object
            .get_dict("RO")
            .ok()
            .flatten()
            .and_then(|form| form.get_dict("CoveFill").ok().flatten())
            .is_some()
    {
        style.fill = object.get_dict("IC").ok().flatten().and_then(|array| {
            let rgb = [0, 1, 2].map(|index| array.get_array(index).ok().flatten()?.as_float().ok());
            Some(Rgb::new(rgb[0]?, rgb[1]?, rgb[2]?))
        });
    }
    let contents = annot
        .contents()
        .ok()
        .flatten()
        .unwrap_or_default()
        .to_owned();
    // Rich text only counts when it styles some of the text; its text
    // then stands, as the one Acrobat shows.
    let runs = if kind == Kind::FreeText {
        object
            .get_dict("RC")
            .ok()
            .flatten()
            .and_then(|value| value.as_bytes().ok())
            .and_then(|bytes| rich::from_xhtml(&rich::decode_text_string(&bytes)))
            .filter(|runs| rich::is_styled(runs))
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let contents = if runs.is_empty() {
        contents
    } else {
        rich::plain(&runs)
    };
    Ok(Annotation {
        id: annotation_id(annot),
        named: string_entry(&object, "NM").is_some(),
        kind,
        rect,
        style,
        contents,
        runs,
        subject: string_entry(&object, "Subj"),
        author: annot
            .author()
            .ok()
            .flatten()
            .filter(|author| !author.trim().is_empty())
            .map(str::to_owned),
    })
}

fn find(page: &PdfPage, id: &str) -> Result<PdfAnnotation> {
    page.annotations()
        .find(|annot| annotation_id(annot) == id)
        .ok_or_else(|| Error::Engine(format!("no annotation {id}")))
}

pub(crate) fn add_annotation(
    document: &mut PdfDocument,
    page: &mut PdfPage,
    annotation: &Annotation,
    content: Option<&StampContent>,
) -> Result<()> {
    let space = Space::of(page)?;
    let rect = space.to_mupdf_rect(annotation.rect);
    let points = |points: &[Point]| -> Vec<mupdf::Point> {
        points.iter().map(|point| space.to_mupdf(*point)).collect()
    };
    let mut annot = match &annotation.kind {
        Kind::Markup { style, quads } => {
            let quads: Vec<mupdf::Quad> = quads
                .iter()
                .map(|quad| space.to_mupdf_quad(*quad))
                .collect();
            match style {
                TextMarkup::Highlight => page.add_highlight_annotation(quads),
                TextMarkup::Underline => page.add_underline_annotation(quads),
                TextMarkup::StrikeOut => page.add_strikeout_annotation(quads),
                TextMarkup::Squiggly => page.add_squiggly_annotation(quads),
            }
        }
        Kind::Ink(strokes) => page.add_ink_annotation(strokes.iter().map(|stroke| points(stroke))),
        Kind::Square => page.add_square_annotation(rect),
        Kind::Circle => page.add_circle_annotation(rect),
        Kind::Line { start, end, .. } => {
            page.add_line_annotation(space.to_mupdf(*start), space.to_mupdf(*end))
        }
        Kind::Polygon(vertices) => page.add_polygon_annotation(points(vertices)),
        Kind::PolyLine(vertices) => page.add_polyline_annotation(points(vertices)),
        Kind::FreeText => page.add_free_text_annotation(rect, &annotation.contents),
        Kind::Note => page.add_text_annotation(rect, &annotation.contents),
        Kind::Stamp => page.add_stamp_annotation(rect, "Draft"),
        Kind::Redact => page.add_redact_annotation(rect),
        Kind::Other(name) => {
            return Err(Error::Engine(format!("cannot create {name} annotations")));
        }
    }
    .map_err(engine_error)?;
    let mut object = annot.object();
    object
        .dict_put(
            "NM",
            PdfObject::new_string(&annotation.id).map_err(engine_error)?,
        )
        .map_err(engine_error)?;
    write_properties(page, &mut annot, annotation, space)?;
    if annotation.kind == Kind::Note {
        // The pin occupies page points and follows the page when rotated.
        let flags = annot.flags().map_err(engine_error)?;
        annot
            .set_flags(flags - (AnnotationFlags::NO_ZOOM | AnnotationFlags::NO_ROTATE))
            .map_err(engine_error)?;
    }
    annot.update().map_err(engine_error)?;
    // Last, so MuPDF's own update does not replace it with a standard stamp.
    if let Some(content) = content {
        set_stamp_appearance(document, page, &mut annot, annotation.rect, content)?;
    }
    match annotation.kind {
        Kind::Note => set_note_appearance(
            document,
            page,
            &mut annot,
            annotation.rect,
            annotation.style.color,
        )?,
        Kind::Redact => {
            set_redaction_appearance(document, page, &mut annot, annotation.rect)?;
            set_redaction_fill(
                document,
                page,
                &mut annot,
                annotation.rect,
                annotation.style.fill,
            )?;
        }
        _ => {}
    }
    Ok(())
}

/// The native marker rounds the original ends of a line. A cut inside it
/// needs a flat edge. Remember the original ends in the appearance so later
/// swipes and Undo keep that distinction, including on rotated text.
fn markup_clip_quad(q: Quad, originals: &[Quad]) -> Quad {
    fn same(a: Point, b: Point) -> bool {
        let near =
            |x: f32, y: f32| (x - y).abs() <= 2. * f32::EPSILON * x.abs().max(y.abs()).max(1.);
        near(a.x, b.x) && near(a.y, b.y)
    }
    let natural_start = originals
        .iter()
        .any(|old| same(old.ul, q.ul) && same(old.ll, q.ll));
    let natural_end = originals
        .iter()
        .any(|old| same(old.ur, q.ur) && same(old.lr, q.lr));
    let height = (q.ul.x - q.ll.x).hypot(q.ul.y - q.ll.y);
    let extend = |p: Point, away: Point, natural: bool| {
        let dx = p.x - away.x;
        let dy = p.y - away.y;
        let length = dx.hypot(dy);
        if !natural || length == 0. {
            return p;
        }
        Point::new(p.x + dx / length * height, p.y + dy / length * height)
    };
    Quad {
        ul: extend(q.ul, q.ur, natural_start),
        ll: extend(q.ll, q.lr, natural_start),
        ur: extend(q.ur, q.ul, natural_end),
        lr: extend(q.lr, q.ll, natural_end),
    }
}

fn pdf_quad(array: &PdfObject, index: usize) -> Result<Quad> {
    let point = |i| -> Result<Point> {
        let number = |j| -> Result<f32> {
            array
                .get_array((8 * index + j) as i32)
                .map_err(engine_error)?
                .ok_or_else(|| Error::Engine("incomplete text markup quad".into()))?
                .as_float()
                .map_err(engine_error)
        };
        Ok(Point::new(number(i)?, number(i + 1)?))
    };
    Ok(Quad {
        ul: point(0)?,
        ur: point(2)?,
        ll: point(4)?,
        lr: point(6)?,
    })
}

/// Replace just the geometry of an existing text markup. Keep the PDF's own
/// color space, opacity, metadata, popup references and untouched coordinates.
/// An existing appearance is kept as drawn and clipped to the kept pieces, so
/// lines the eraser did not touch render exactly as before (including
/// appearances whose opacity lives inside the stream, as Apple PDFKit writes).
fn update_markup_geometry(
    document: &mut PdfDocument,
    page: &PdfPage,
    annot: &mut PdfAnnotation,
    old: &[Quad],
    kept: &[Quad],
    rect: Rect,
    space: Space,
) -> Result<()> {
    use std::fmt::Write as _;
    let mut object = annot.object();
    let required = |dict: &PdfObject, key: &str| -> Result<PdfObject> {
        dict.get_dict(key)
            .map_err(engine_error)?
            .ok_or_else(|| Error::Engine(format!("text markup lacks {key}")))
    };
    let original = required(&object, "QuadPoints")?;
    let appearance = object.get_dict("AP").map_err(engine_error)?;
    let saved_source = appearance
        .as_ref()
        .and_then(|ap| ap.get_dict("N").ok().flatten())
        .and_then(|normal| normal.get_dict("CoveMarkupSource").ok().flatten());
    let source = match saved_source {
        Some(source) => source,
        None => {
            // Undo can restore even an imported appearance or a PDF whose
            // viewer originally synthesized the appearance because AP was absent.
            let mut source = document.new_dict().map_err(engine_error)?;
            source
                .dict_put("QuadPoints", original.clone())
                .map_err(engine_error)?;
            source
                .dict_put("Rect", required(&object, "Rect")?)
                .map_err(engine_error)?;
            if let Some(ap) = appearance {
                source.dict_put("AP", ap).map_err(engine_error)?;
            }
            source
        }
    };
    let cap_reference = required(&source, "QuadPoints")?;
    let originals = (0..cap_reference.len().map_err(engine_error)? / 8)
        .map(|i| pdf_quad(&cap_reference, i))
        .collect::<Result<Vec<_>>>()?;
    let matrix = page.ctm().map_err(engine_error)?;
    let in_page = |q: &Quad| {
        let point = |p: Point| space.point(mupdf::Point::new(p.x, p.y).transform(&matrix));
        Quad {
            ul: point(q.ul),
            ur: point(q.ur),
            ll: point(q.ll),
            lr: point(q.lr),
        }
    };
    let restored = originals.iter().map(in_page).eq(kept.iter().copied());
    // The drawing the markup had before Cove first trimmed it, kept and
    // clipped below. A later trim clips this same original to fewer pieces,
    // which looks exactly like clipping the already-clipped drawing again,
    // and Undo to an earlier trim gets that trim's pieces back. A normal
    // appearance chosen by state (a dictionary, not a stream) is redrawn.
    let normal = source
        .get_dict("AP")
        .map_err(engine_error)?
        .and_then(|ap| ap.get_dict("N").ok().flatten())
        .filter(|n| n.is_stream().unwrap_or(false));
    // The box that original drawing is mapped into; the annotation keeps it.
    let rect_before = required(&source, "Rect")?
        .copy_array()
        .map_err(engine_error)?;
    // MuPDF may reuse an appearance stream (including one shared by another
    // annotation). Request a new one before changing its bounding box or ink.
    object.dict_delete("AP").map_err(engine_error)?;
    annot
        .set_quad_points(
            kept.iter()
                .map(|q| space.to_mupdf_quad(*q))
                .collect::<Vec<_>>(),
        )
        .map_err(engine_error)?;
    let date = chrono::Utc::now().format("D:%Y%m%d%H%M%SZ").to_string();
    object
        .dict_put("M", PdfObject::new_string(&date).map_err(engine_error)?)
        .map_err(engine_error)?;
    if restored {
        // Settle MuPDF's dirty appearance before reinstating the source.
        annot.update().map_err(engine_error)?;
        object
            .dict_put("QuadPoints", cap_reference)
            .map_err(engine_error)?;
        object
            .dict_put("Rect", required(&source, "Rect")?)
            .map_err(engine_error)?;
        if let Some(ap) = source.get_dict("AP").map_err(engine_error)? {
            object.dict_put("AP", ap).map_err(engine_error)?;
        } else {
            object.dict_delete("AP").map_err(engine_error)?;
        }
        return Ok(());
    }
    let mut points = required(&object, "QuadPoints")?;
    for (index, quad) in kept.iter().enumerate() {
        // Copy original PDF numbers for untouched quads, bypassing the round
        // trip through the page matrix (especially important on cropped pages).
        let original_index = old.iter().position(|q| q == quad);
        if let Some(prior) = original_index {
            for j in 0..8 {
                let number = original
                    .get_array((8 * prior + j) as i32)
                    .map_err(engine_error)?
                    .ok_or_else(|| Error::Engine("incomplete original quad".into()))?;
                points
                    .array_put((8 * index + j) as i32, number)
                    .map_err(engine_error)?;
            }
        }
    }
    let pieces = (0..kept.len())
        .map(|index| pdf_quad(&points, index))
        .collect::<Result<Vec<_>>>()?;
    // Settle MuPDF's dirty appearance; what it drew is replaced below unless
    // the markup has nothing better to keep.
    annot.update().map_err(engine_error)?;
    let subtype = annot.r#type().map_err(engine_error)?;
    let kept_appearance = match &normal {
        Some(normal) => clipped_appearance(document, normal, &rect_before, &pieces, &originals)?,
        None if subtype == PdfAnnotationType::Highlight => {
            drawn_highlight(document, &object, &rect_before, &pieces)?
        }
        None => None,
    };
    if let Some(mut form) = kept_appearance {
        // The original drawing keeps mapping to the page exactly as before:
        // same Rect, BBox and Matrix; only a clip to the kept pieces is added.
        form.dict_put("CoveMarkupSource", source)
            .map_err(engine_error)?;
        object.dict_put("Rect", rect_before).map_err(engine_error)?;
        let mut ap = document.new_dict().map_err(engine_error)?;
        ap.dict_put("N", form).map_err(engine_error)?;
        return object.dict_put("AP", ap).map_err(engine_error);
    }
    // Only an underline, strikeout or squiggle that never had an appearance
    // gets MuPDF's own drawing, clipped at the cut ends.
    let mut clip = String::new();
    let mut clip_bounds = None;
    for piece in &pieces {
        let q = markup_clip_quad(*piece, &originals);
        let bounds = q.bounds();
        clip_bounds = Some(clip_bounds.map_or(bounds, |old: Rect| old.union(&bounds)));
        writeln!(
            clip,
            "{} {} m {} {} l {} {} l {} {} l h",
            q.ul.x, q.ul.y, q.ur.x, q.ur.y, q.lr.x, q.lr.y, q.ll.x, q.ll.y
        )
        .unwrap();
    }
    // Clip the squiggle overhang only at cut ends.
    clip.push_str("W n\n");
    let mut form = required(&required(&object, "AP")?, "N")?;
    let mut stream = clip.into_bytes();
    stream.extend(form.read_stream().map_err(engine_error)?);
    form.write_stream_buffer(&Buffer::from_bytes(&stream).map_err(engine_error)?)
        .map_err(engine_error)?;
    form.dict_put("CoveMarkupSource", source)
        .map_err(engine_error)?;
    let native = pdf_rect(page, space.rect(annot.rect().map_err(engine_error)?), space)?;
    let core = pdf_rect(page, rect, space)?;
    let clip = clip_bounds.ok_or_else(|| Error::Engine("no surviving markup geometry".into()))?;
    // The annotation bounds include natural rounded ends that actually remain.
    // Intersect the native bounds with the clip, keeping all quad corners.
    let bounds = number_array(
        document,
        &[
            native.x0.max(clip.x0).min(core.x0),
            native.y0.max(clip.y0).min(core.y0),
            native.x1.min(clip.x1).max(core.x1),
            native.y1.min(clip.y1).max(core.y1),
        ],
    )?;
    form.dict_put("BBox", bounds.clone())
        .map_err(engine_error)?;
    object.dict_put("Rect", bounds).map_err(engine_error)
}

/// A PDF affine matrix [a b c d e f], applied as x' = a x + c y + e and
/// y' = b x + d y + f.
type Affine = [f64; 6];

const IDENTITY: Affine = [1., 0., 0., 1., 0., 0.];

/// `first`, then `then`.
fn affine_concat(first: Affine, then: Affine) -> Affine {
    let [a, b, c, d, e, f] = first;
    let [na, nb, nc, nd, ne, nf] = then;
    [
        a * na + b * nc,
        a * nb + b * nd,
        c * na + d * nc,
        c * nb + d * nd,
        e * na + f * nc + ne,
        e * nb + f * nd + nf,
    ]
}

fn affine_invert(m: Affine) -> Option<Affine> {
    let [a, b, c, d, e, f] = m;
    let det = a * d - b * c;
    if !det.is_finite() || det.abs() < 1e-12 {
        return None;
    }
    let inverse = [
        d / det,
        -b / det,
        -c / det,
        a / det,
        (c * f - d * e) / det,
        (b * e - a * f) / det,
    ];
    inverse.iter().all(|n| n.is_finite()).then_some(inverse)
}

fn affine_apply(m: Affine, x: f64, y: f64) -> (f64, f64) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

/// The numbers in a PDF array, if it holds exactly `count` of them.
fn pdf_numbers(array: &PdfObject, count: usize) -> Option<Vec<f64>> {
    if array.len().ok()? != count {
        return None;
    }
    (0..count)
        .map(|i| Some(f64::from(array.get_array(i as i32).ok()??.as_float().ok()?)))
        .collect()
}

/// A number for a content stream: plain decimal, no exponent.
fn pdf_number(value: f64) -> String {
    let text = format!("{value:.6}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" {
        "0".into()
    } else {
        text.into()
    }
}

/// The page → appearance-space matrix for an appearance with `bbox` and
/// `matrix` shown in `rect` (PDF 32000-1, 12.5.5): the inverse of `matrix`
/// followed by the map from the transformed box onto `rect`.
fn appearance_from_page(bbox: &[f64], matrix: Affine, rect: &[f64]) -> Option<Affine> {
    let corners = [
        (bbox[0], bbox[1]),
        (bbox[2], bbox[1]),
        (bbox[0], bbox[3]),
        (bbox[2], bbox[3]),
    ]
    .map(|(x, y)| affine_apply(matrix, x, y));
    let x0 = corners.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
    let y0 = corners.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
    let x1 = corners
        .iter()
        .map(|p| p.0)
        .fold(f64::NEG_INFINITY, f64::max);
    let y1 = corners
        .iter()
        .map(|p| p.1)
        .fold(f64::NEG_INFINITY, f64::max);
    let (rx0, ry0) = (rect[0].min(rect[2]), rect[1].min(rect[3]));
    let (rx1, ry1) = (rect[0].max(rect[2]), rect[1].max(rect[3]));
    if x1 - x0 <= 0. || y1 - y0 <= 0. {
        return None;
    }
    let (sx, sy) = ((rx1 - rx0) / (x1 - x0), (ry1 - ry0) / (y1 - y0));
    let fit = [sx, 0., 0., sy, rx0 - x0 * sx, ry0 - y0 * sy];
    affine_invert(affine_concat(matrix, fit))
}

/// A new normal appearance that draws `normal` unchanged, clipped to the
/// kept pieces (PDF page space), with the same BBox and Matrix, so the
/// untouched lines look exactly as they did. `None` when the appearance's
/// box cannot be mapped to the page.
fn clipped_appearance(
    document: &mut PdfDocument,
    normal: &PdfObject,
    rect: &PdfObject,
    pieces: &[Quad],
    originals: &[Quad],
) -> Result<Option<PdfObject>> {
    use std::fmt::Write as _;
    let Some(bbox) = normal
        .get_dict("BBox")
        .map_err(engine_error)?
        .and_then(|bbox| pdf_numbers(&bbox, 4))
    else {
        return Ok(None);
    };
    let matrix_object = normal.get_dict("Matrix").map_err(engine_error)?;
    let matrix = match &matrix_object {
        Some(matrix) => match pdf_numbers(matrix, 6) {
            Some(m) => [m[0], m[1], m[2], m[3], m[4], m[5]],
            None => return Ok(None),
        },
        None => IDENTITY,
    };
    let Some(rect_numbers) = pdf_numbers(rect, 4) else {
        return Ok(None);
    };
    let Some(to_form) = appearance_from_page(&bbox, matrix, &rect_numbers) else {
        return Ok(None);
    };
    let Some(undo_matrix) = affine_invert(matrix) else {
        return Ok(None);
    };
    let mut content = String::from("q\n");
    for piece in pieces {
        // Natural line ends keep room for a rounded cap; cut ends are flat.
        let q = markup_clip_quad(*piece, originals);
        let corner = |p: Point| {
            let (x, y) = affine_apply(to_form, f64::from(p.x), f64::from(p.y));
            format!("{} {}", pdf_number(x), pdf_number(y))
        };
        writeln!(
            content,
            "{} m {} l {} l {} l h",
            corner(q.ul),
            corner(q.ur),
            corner(q.lr),
            corner(q.ll)
        )
        .unwrap();
    }
    content.push_str("W n\n");
    if matrix != IDENTITY {
        // Drawing the form applies its Matrix again; cancel it once.
        let numbers = undo_matrix.map(pdf_number).join(" ");
        writeln!(content, "{numbers} cm").unwrap();
    }
    content.push_str("/CoveOriginal Do\nQ\n");
    // The original must be a Form XObject to be drawn with Do; many writers
    // leave Type and Subtype implicit in an appearance stream.
    let mut inner = normal.clone();
    if inner.get_dict("Subtype").map_err(engine_error)?.is_none() {
        inner
            .dict_put("Subtype", document.new_name("Form").map_err(engine_error)?)
            .map_err(engine_error)?;
    }
    let mut form = document.new_dict().map_err(engine_error)?;
    form.dict_put("Type", document.new_name("XObject").map_err(engine_error)?)
        .map_err(engine_error)?;
    form.dict_put("Subtype", document.new_name("Form").map_err(engine_error)?)
        .map_err(engine_error)?;
    let bbox_object = required_dict(normal, "BBox")?;
    form.dict_put("BBox", bbox_object.copy_array().map_err(engine_error)?)
        .map_err(engine_error)?;
    if let Some(matrix) = matrix_object {
        form.dict_put("Matrix", matrix.copy_array().map_err(engine_error)?)
            .map_err(engine_error)?;
    }
    let mut xobjects = document.new_dict().map_err(engine_error)?;
    xobjects
        .dict_put("CoveOriginal", normal.clone())
        .map_err(engine_error)?;
    let mut resources = document.new_dict().map_err(engine_error)?;
    resources
        .dict_put("XObject", xobjects)
        .map_err(engine_error)?;
    // Poppler (and viewers built on it) ignores a highlight's appearance and
    // draws its own, fully opaque one unless the appearance's resources
    // declare Multiply blending. Show readers the same graphics states the
    // original declared; the original itself still sets them when drawn.
    if let Some(states) = normal
        .get_dict("Resources")
        .map_err(engine_error)?
        .and_then(|r| r.get_dict("ExtGState").ok().flatten())
    {
        resources
            .dict_put("ExtGState", states)
            .map_err(engine_error)?;
    }
    form.dict_put("Resources", resources)
        .map_err(engine_error)?;
    document
        .add_stream(
            &Buffer::from_bytes(content.as_bytes()).map_err(engine_error)?,
            Some(&form),
            false,
        )
        .map(Some)
        .map_err(engine_error)
}

fn required_dict(dict: &PdfObject, key: &str) -> Result<PdfObject> {
    dict.get_dict(key)
        .map_err(engine_error)?
        .ok_or_else(|| Error::Engine(format!("appearance lacks {key}")))
}

/// For a highlight that never had an appearance: each kept piece filled
/// exactly at its quad in the annotation's colour and opacity, multiplied
/// onto the page. `None` when the highlight has no usable colour.
fn drawn_highlight(
    document: &mut PdfDocument,
    object: &PdfObject,
    rect: &PdfObject,
    pieces: &[Quad],
) -> Result<Option<PdfObject>> {
    use std::fmt::Write as _;
    let color = object.get_dict("C").map_err(engine_error)?;
    let components = color
        .as_ref()
        .and_then(|c| c.len().ok())
        .and_then(|n| pdf_numbers(color.as_ref()?, n));
    let paint = match components.as_deref() {
        Some([gray]) => format!("{} g", pdf_number(*gray)),
        Some([r, g, b]) => format!(
            "{} {} {} rg",
            pdf_number(*r),
            pdf_number(*g),
            pdf_number(*b)
        ),
        Some([c, m, y, k]) => format!(
            "{} {} {} {} k",
            pdf_number(*c),
            pdf_number(*m),
            pdf_number(*y),
            pdf_number(*k)
        ),
        _ => return Ok(None),
    };
    let Some(rect_numbers) = pdf_numbers(rect, 4) else {
        return Ok(None);
    };
    let opacity = object
        .get_dict("CA")
        .map_err(engine_error)?
        .and_then(|ca| ca.as_float().ok())
        .map_or(1., f64::from)
        .clamp(0., 1.);
    let mut content = format!("q /CoveHighlight gs {paint}\n");
    for q in pieces {
        let corner = |p: Point| {
            format!(
                "{} {}",
                pdf_number(f64::from(p.x)),
                pdf_number(f64::from(p.y))
            )
        };
        writeln!(
            content,
            "{} m {} l {} l {} l h",
            corner(q.ul),
            corner(q.ur),
            corner(q.lr),
            corner(q.ll)
        )
        .unwrap();
    }
    content.push_str("f Q\n");
    let mut state = document.new_dict().map_err(engine_error)?;
    state
        .dict_put(
            "Type",
            document.new_name("ExtGState").map_err(engine_error)?,
        )
        .map_err(engine_error)?;
    state
        .dict_put("BM", document.new_name("Multiply").map_err(engine_error)?)
        .map_err(engine_error)?;
    for key in ["CA", "ca"] {
        state
            .dict_put(
                key,
                document.new_real(opacity as f32).map_err(engine_error)?,
            )
            .map_err(engine_error)?;
    }
    let mut states = document.new_dict().map_err(engine_error)?;
    states
        .dict_put("CoveHighlight", state)
        .map_err(engine_error)?;
    let mut resources = document.new_dict().map_err(engine_error)?;
    resources
        .dict_put("ExtGState", states)
        .map_err(engine_error)?;
    let mut form = document.new_dict().map_err(engine_error)?;
    form.dict_put("Type", document.new_name("XObject").map_err(engine_error)?)
        .map_err(engine_error)?;
    form.dict_put("Subtype", document.new_name("Form").map_err(engine_error)?)
        .map_err(engine_error)?;
    let bbox = [
        rect_numbers[0],
        rect_numbers[1],
        rect_numbers[2],
        rect_numbers[3],
    ]
    .map(|n| n as f32);
    form.dict_put("BBox", number_array(document, &bbox)?)
        .map_err(engine_error)?;
    form.dict_put("Resources", resources)
        .map_err(engine_error)?;
    document
        .add_stream(
            &Buffer::from_bytes(content.as_bytes()).map_err(engine_error)?,
            Some(&form),
            false,
        )
        .map(Some)
        .map_err(engine_error)
}

pub(crate) fn update_annotation(
    document: &mut PdfDocument,
    page: &mut PdfPage,
    annotation: &Annotation,
    content: Option<&StampContent>,
) -> Result<()> {
    let space = Space::of(page)?;
    let mut annot = find(page, &annotation.id)?;
    let points = |points: &[Point]| -> Vec<mupdf::Point> {
        points.iter().map(|point| space.to_mupdf(*point)).collect()
    };
    if let Kind::Markup { style, quads } = &annotation.kind {
        let original = read_annotation(&annot, annot.r#type().map_err(engine_error)?, space)?;
        if let Kind::Markup {
            style: old_style,
            quads: old,
        } = &original.kind
            && old_style == style
            && old != quads
            && original.style == annotation.style
            && original.contents == annotation.contents
            && original.subject == annotation.subject
            && original.author == annotation.author
        {
            return update_markup_geometry(
                document,
                page,
                &mut annot,
                old,
                quads,
                annotation.rect,
                space,
            );
        }
    }
    if let Kind::Ink(strokes) = &annotation.kind
        && annot.r#type().ok() == Some(PdfAnnotationType::Ink)
    {
        let original = read_annotation(&annot, PdfAnnotationType::Ink, space)?;
        if original.kind != annotation.kind
            && original.style == annotation.style
            && original.contents == annotation.contents
            && original.subject == annotation.subject
            && original.author == annotation.author
        {
            // Ink geometry changes regenerate the stream without rewriting
            // the author's metadata, color, border, opacity or popup.
            // A deduplicated appearance can also belong to another stroke.
            annot.object().dict_delete("AP").map_err(engine_error)?;
            annot
                .set_ink_list(strokes.iter().map(|stroke| points(stroke)))
                .map_err(engine_error)?;
            annot.update().map_err(engine_error)?;
            let pdf = pdf_rect(page, annotation.rect, space)?;
            let box_values = [pdf.x0, pdf.y0, pdf.x1, pdf.y1];
            let mut object = annot.object();
            if let Some(ap) = object.get_dict("AP").map_err(engine_error)?
                && let Some(mut normal) = ap.get_dict("N").map_err(engine_error)?
            {
                // MuPDF's generated Ink form uses user space. Change both
                // boxes together so the regenerated path stays in place.
                normal
                    .dict_put("BBox", number_array(document, &box_values)?)
                    .map_err(engine_error)?;
            }
            object
                .dict_put("Rect", number_array(document, &box_values)?)
                .map_err(engine_error)?;
            return Ok(());
        }
    }
    match &annotation.kind {
        Kind::Markup { quads, .. } => annot
            .set_quad_points(
                quads
                    .iter()
                    .map(|quad| space.to_mupdf_quad(*quad))
                    .collect::<Vec<_>>(),
            )
            .map_err(engine_error)?,
        Kind::Ink(strokes) => annot
            .set_ink_list(strokes.iter().map(|stroke| points(stroke)))
            .map_err(engine_error)?,
        Kind::Line { start, end, .. } => annot
            .set_line(space.to_mupdf(*start), space.to_mupdf(*end))
            .map_err(engine_error)?,
        Kind::Polygon(vertices) | Kind::PolyLine(vertices) => {
            annot.set_vertices(points(vertices)).map_err(engine_error)?
        }
        // A stamp keeps its own appearance, which setting the rect through
        // MuPDF would replace; the appearance scales to /Rect by itself.
        Kind::Stamp => write_rect(page, &annot, annotation.rect, space)?,
        Kind::Square | Kind::Circle | Kind::FreeText | Kind::Note | Kind::Redact => annot
            .set_rect(space.to_mupdf_rect(annotation.rect))
            .map_err(engine_error)?,
        Kind::Other(_) => {}
    }
    if annotation.kind != Kind::Stamp {
        write_properties(page, &mut annot, annotation, space)?;
    } else {
        // Written directly: MuPDF's setters would mark the stamp for a new,
        // standard appearance.
        let mut object = annot.object();
        object
            .dict_put(
                "Contents",
                PdfObject::new_string(&annotation.contents).map_err(engine_error)?,
            )
            .map_err(engine_error)?;
        match &annotation.subject {
            Some(subject) => object
                .dict_put(
                    "Subj",
                    PdfObject::new_string(subject).map_err(engine_error)?,
                )
                .map_err(engine_error)?,
            None => object.dict_delete("Subj").map_err(engine_error)?,
        }
    }
    if annotation.kind == Kind::Note {
        // The pin occupies page points and follows the page when rotated.
        let flags = annot.flags().map_err(engine_error)?;
        annot
            .set_flags(flags - (AnnotationFlags::NO_ZOOM | AnnotationFlags::NO_ROTATE))
            .map_err(engine_error)?;
    }
    annot.update().map_err(engine_error)?;
    if let Some(content) = content {
        set_stamp_appearance(document, page, &mut annot, annotation.rect, content)?;
    }
    match annotation.kind {
        Kind::Note => set_note_appearance(
            document,
            page,
            &mut annot,
            annotation.rect,
            annotation.style.color,
        )?,
        Kind::Redact => {
            set_redaction_appearance(document, page, &mut annot, annotation.rect)?;
            set_redaction_fill(
                document,
                page,
                &mut annot,
                annotation.rect,
                annotation.style.fill,
            )?;
        }
        _ => {}
    }
    Ok(())
}

fn write_text_properties(annot: &mut PdfAnnotation, annotation: &Annotation) -> Result<()> {
    let mut object = annot.object();
    annot
        .set_contents(&annotation.contents)
        .map_err(engine_error)?;
    match &annotation.subject {
        Some(subject) => object
            .dict_put(
                "Subj",
                PdfObject::new_string(subject).map_err(engine_error)?,
            )
            .map_err(engine_error)?,
        None => object.dict_delete("Subj").map_err(engine_error)?,
    }
    if let Some(author) = &annotation.author {
        annot.set_author(author).map_err(engine_error)?;
    }
    Ok(())
}

fn write_properties(
    page: &PdfPage,
    annot: &mut PdfAnnotation,
    annotation: &Annotation,
    space: Space,
) -> Result<()> {
    let _ = (page, space);
    write_text_properties(annot, annotation)?;
    let style = &annotation.style;
    let mut object = annot.object();
    match style.color {
        Some(color) => annot
            .set_color(annotation_color(color))
            .map_err(engine_error)?,
        None => object.dict_delete("C").map_err(engine_error)?,
    }
    let fills = matches!(
        annotation.kind,
        Kind::Square | Kind::Circle | Kind::Polygon(_) | Kind::Line { .. }
    );
    if fills {
        match style.fill {
            Some(fill) => annot
                .set_interior_color(annotation_color(fill))
                .map_err(engine_error)?,
            None => object.dict_delete("IC").map_err(engine_error)?,
        }
    }
    let bordered = !matches!(
        annotation.kind,
        Kind::Markup { .. } | Kind::Note | Kind::Stamp | Kind::Redact
    );
    if bordered {
        // Text boxes have a border only when given a border color.
        let width = if annotation.kind == Kind::FreeText && style.color.is_none() {
            0.0
        } else {
            style.line_width
        };
        annot.set_border_width(width).map_err(engine_error)?;
        if style.dashed {
            annot
                .set_border_style(AnnotationBorderStyle::Dashed)
                .map_err(engine_error)?;
            let dash = (style.line_width * 3.0).max(3.0);
            annot
                .set_border_dash_pattern(&[dash, dash])
                .map_err(engine_error)?;
        } else {
            annot
                .set_border_style(AnnotationBorderStyle::Solid)
                .map_err(engine_error)?;
            annot.clear_border_dash_pattern().map_err(engine_error)?;
        }
    }
    annot.set_opacity(style.opacity).map_err(engine_error)?;
    if let Kind::Line { endings, .. } = annotation.kind {
        annot
            .set_line_ending_styles(line_ending_style(endings.0), line_ending_style(endings.1))
            .map_err(engine_error)?;
    }
    if annotation.kind == Kind::FreeText {
        annot
            .set_default_appearance(
                style.font.resource_name(),
                style.font_size,
                Some(annotation_color(style.text_color)),
            )
            .map_err(engine_error)?;
        annot
            .set_quadding(match style.align {
                Align::Left => AnnotationTextAlign::Left,
                Align::Center => AnnotationTextAlign::Center,
                Align::Right => AnnotationTextAlign::Right,
            })
            .map_err(engine_error)?;
        write_rich_text(annot, annotation)?;
    }
    Ok(())
}

/// A text box's runs as `/RC` and its style as `/DS`. Written last:
/// setting the contents or the default appearance drops both.
fn write_rich_text(annot: &mut PdfAnnotation, annotation: &Annotation) -> Result<()> {
    let mut object = annot.object();
    if rich::is_styled(&annotation.runs) {
        object
            .dict_put(
                "RC",
                PdfObject::new_string(&rich::to_xhtml(&annotation.runs)).map_err(engine_error)?,
            )
            .map_err(engine_error)?;
        object
            .dict_put(
                "DS",
                PdfObject::new_string(&rich::default_style(&annotation.style))
                    .map_err(engine_error)?,
            )
            .map_err(engine_error)?;
    } else {
        // Without runs, a /DS left behind would have MuPDF lay the
        // plain text out in an old style.
        object.dict_delete("DS").map_err(engine_error)?;
    }
    Ok(())
}

/// PDF user space for a rect in prev's page space.
fn pdf_rect(page: &PdfPage, rect: Rect, space: Space) -> Result<mupdf::Rect> {
    let inverse = page
        .ctm()
        .map_err(engine_error)?
        .invert()
        .ok_or_else(|| Error::Engine("page transform cannot be inverted".into()))?;
    Ok(space.to_mupdf_rect(rect).transform(&inverse))
}

fn number_array(document: &PdfDocument, values: &[f32]) -> Result<PdfObject> {
    let mut array = document.new_array().map_err(engine_error)?;
    for value in values {
        array
            .array_push(document.new_real(*value).map_err(engine_error)?)
            .map_err(engine_error)?;
    }
    Ok(array)
}

fn write_rect(page: &PdfPage, annot: &PdfAnnotation, rect: Rect, space: Space) -> Result<()> {
    let rect = pdf_rect(page, rect, space)?;
    let document = annot
        .object()
        .document()
        .ok_or_else(|| Error::Engine("annotation without document".into()))?;
    let array = number_array(&document, &[rect.x0, rect.y0, rect.x1, rect.y1])?;
    annot.object().dict_put("Rect", array).map_err(engine_error)
}

/// A path around the ellipse filling (0, 0)-(width, height), in PDF
/// content stream operators.
fn ellipse_path(x: f32, y: f32, width: f32, height: f32) -> String {
    // Four cubic Béziers; 0.5523 puts the control points on a circle.
    const KAPPA: f32 = 0.552_284_8;
    let (rx, ry) = (width / 2.0, height / 2.0);
    let (cx, cy) = (x + rx, y + ry);
    let (kx, ky) = (rx * KAPPA, ry * KAPPA);
    format!(
        "{} {} m {} {} {} {} {} {} c {} {} {} {} {} {} c {} {} {} {} {} {} c {} {} {} {} {} {} c h ",
        cx + rx,
        cy,
        cx + rx,
        cy + ky,
        cx + kx,
        cy + ry,
        cx,
        cy + ry,
        cx - kx,
        cy + ry,
        cx - rx,
        cy + ky,
        cx - rx,
        cy,
        cx - rx,
        cy - ky,
        cx - kx,
        cy - ry,
        cx,
        cy - ry,
        cx + kx,
        cy - ry,
        cx + rx,
        cy - ky,
        cx + rx,
        cy,
    )
}

fn set_stamp_appearance(
    document: &mut PdfDocument,
    page: &PdfPage,
    annot: &mut PdfAnnotation,
    rect: Rect,
    content: &StampContent,
) -> Result<()> {
    let (width, height) = (rect.width().max(1.0), rect.height().max(1.0));
    let mut resources = document.new_dict().map_err(engine_error)?;
    let stream = match content {
        StampContent::Image {
            image,
            round,
            border,
        } => {
            let pixmap = rgba_pixmap(image)?;
            let image = Image::from_pixmap(&pixmap).map_err(engine_error)?;
            let image = document.add_image(&image).map_err(engine_error)?;
            let mut xobjects = document.new_dict().map_err(engine_error)?;
            xobjects.dict_put("Im", image).map_err(engine_error)?;
            resources
                .dict_put("XObject", xobjects)
                .map_err(engine_error)?;
            let mut stream = String::from("q ");
            if *round {
                stream.push_str(&ellipse_path(0.0, 0.0, width, height));
                stream.push_str("W n ");
            }
            stream.push_str(&format!("{width} 0 0 {height} 0 0 cm /Im Do Q "));
            if let Some((color, line_width)) = border {
                let inset = line_width / 2.0;
                let path = if *round {
                    ellipse_path(inset, inset, width - line_width, height - line_width)
                } else {
                    format!(
                        "{inset} {inset} {} {} re ",
                        width - line_width,
                        height - line_width
                    )
                };
                stream.push_str(&format!(
                    "q {} {} {} RG {line_width} w {path}S Q",
                    color.red, color.green, color.blue
                ));
            }
            stream
        }
        StampContent::Mask {
            hole,
            round,
            opacity,
        } => {
            let mut state = document.new_dict().map_err(engine_error)?;
            state
                .dict_put("ca", document.new_real(*opacity).map_err(engine_error)?)
                .map_err(engine_error)?;
            let mut states = document.new_dict().map_err(engine_error)?;
            states.dict_put("Mask", state).map_err(engine_error)?;
            resources
                .dict_put("ExtGState", states)
                .map_err(engine_error)?;
            // Appearance space runs bottom-up, so flip the hole.
            let hole_x = hole.x0 - rect.x0;
            let hole_y = height - (hole.y1 - rect.y0);
            let hole_path = if *round {
                ellipse_path(hole_x, hole_y, hole.width(), hole.height())
            } else {
                format!("{hole_x} {hole_y} {} {} re ", hole.width(), hole.height())
            };
            format!("q /Mask gs 0 g 0 0 {width} {height} re {hole_path}f* Q")
        }
    };
    set_appearance(document, page, annot, rect, &stream, resources)
}

/// Writes the pin as a vector Form XObject on the standard Text annotation.
fn set_note_appearance(
    document: &mut PdfDocument,
    page: &PdfPage,
    annot: &mut PdfAnnotation,
    rect: Rect,
    color: Option<Rgb>,
) -> Result<()> {
    let mut opacity = document.new_dict().map_err(engine_error)?;
    opacity
        .dict_put("ca", document.new_real(0.92).map_err(engine_error)?)
        .map_err(engine_error)?;
    let mut states = document.new_dict().map_err(engine_error)?;
    states.dict_put("Pin", opacity).map_err(engine_error)?;
    let mut resources = document.new_dict().map_err(engine_error)?;
    resources
        .dict_put("ExtGState", states)
        .map_err(engine_error)?;
    let pin = ellipse_path(1.5, 1.5, 11.0, 11.0);
    let halo = ellipse_path(1.0, 1.0, 12.0, 12.0);
    let color = color.unwrap_or(Rgb::CREAM_CORAL);
    let fill = pin_fill(color);
    let lines = if color.luminance() > 0.45 {
        ".2392157 .2039216 .1803922 RG "
    } else {
        ""
    };
    let stream = format!(
        "{fill}{pin}f Q \
         q 1 .9921569 .9803922 RG 1 w {halo}S \
         {lines}.9 w 4.75 7.9 m 9.25 7.9 l 5.5 6.1 m 8.5 6.1 l S Q"
    );
    let rect = Rect::new(rect.x0, rect.y0, rect.x0 + NOTE_ICON, rect.y0 + NOTE_ICON);
    set_appearance(document, page, annot, rect, &stream, resources)
}

fn pin_fill(color: Rgb) -> String {
    format!(
        "q /Pin gs {:.7} {:.7} {:.7} rg ",
        color.red, color.green, color.blue
    )
}

pub(crate) fn has_legacy_note_pin(page: &PdfPage) -> bool {
    page.annotations()
        .any(|annot| annot.r#type().ok() == Some(PdfAnnotationType::Text) && !is_cove_pin(&annot))
}

fn is_cove_pin(annot: &PdfAnnotation) -> bool {
    let color = rgb(annot.color().ok().flatten()).unwrap_or(Rgb::CREAM_CORAL);
    annot
        .object()
        .get_dict("AP")
        .ok()
        .flatten()
        .and_then(|appearance| appearance.get_dict("N").ok().flatten())
        .and_then(|form| form.read_stream().ok())
        .is_some_and(|stream| {
            stream.starts_with(pin_fill(color).as_bytes())
                || (color == Rgb::CREAM_CORAL
                    && stream.starts_with(b"q /Pin gs .7215686 .3411765 .2313725 rg "))
        })
}

/// Regenerates the note pins on a private display copy. No change ever
/// reaches the original page just because it was viewed.
pub(crate) fn refresh_legacy_note_pins(document: &mut PdfDocument, page: &PdfPage) -> Result<()> {
    let space = Space::of(page)?;
    for mut annot in page.annotations() {
        if annot.r#type().ok() == Some(PdfAnnotationType::Text) && !is_cove_pin(&annot) {
            let rect = space.rect(annot.rect().map_err(engine_error)?);
            let color = rgb(annot.color().ok().flatten());
            set_note_appearance(document, page, &mut annot, rect, color)?;
        }
    }
    Ok(())
}

/// A redaction mark's look: a see-through dark box with no outline, which
/// prev outlines itself as it does a selection, so the outline keeps its
/// width at every zoom. MuPDF's own is a red line a point wide.
fn set_redaction_appearance(
    document: &mut PdfDocument,
    page: &PdfPage,
    annot: &mut PdfAnnotation,
    rect: Rect,
) -> Result<()> {
    let (width, height) = (rect.width().max(1.0), rect.height().max(1.0));
    let mut state = document.new_dict().map_err(engine_error)?;
    state
        .dict_put(
            "ca",
            document.new_real(REDACTION_SHADE).map_err(engine_error)?,
        )
        .map_err(engine_error)?;
    let mut states = document.new_dict().map_err(engine_error)?;
    states.dict_put("Shade", state).map_err(engine_error)?;
    let mut resources = document.new_dict().map_err(engine_error)?;
    resources
        .dict_put("ExtGState", states)
        .map_err(engine_error)?;
    let stream = format!("q /Shade gs 0 g 0 0 {width} {height} re f Q");
    set_appearance(document, page, annot, rect, &stream, resources)
}

/// MuPDF puts /RO operators straight into the page's content stream when
/// applying the redaction. Keep this form in the page's own user space.
fn set_redaction_fill(
    document: &mut PdfDocument,
    page: &PdfPage,
    annot: &mut PdfAnnotation,
    rect: Rect,
    fill: Option<Rgb>,
) -> Result<()> {
    let mut object = annot.object();
    let Some(fill) = fill else {
        return Ok(());
    };
    if fill == Rgb::BLACK {
        for key in ["IC", "RO"] {
            if object.get_dict(key).map_err(engine_error)?.is_some() {
                object.dict_delete(key).map_err(engine_error)?;
            }
        }
        return Ok(());
    }
    let Rgb { red, green, blue } = fill;
    let rect = pdf_rect(page, rect, Space::of(page)?)?;
    let mut form = document.new_dict().map_err(engine_error)?;
    for (key, value) in [("Type", "XObject"), ("Subtype", "Form")] {
        form.dict_put(key, document.new_name(value).map_err(engine_error)?)
            .map_err(engine_error)?;
    }
    form.dict_put("CoveFill", document.new_bool(true))
        .map_err(engine_error)?;
    let bbox = [rect.x0, rect.y0, rect.x1, rect.y1];
    form.dict_put("BBox", number_array(document, &bbox)?)
        .map_err(engine_error)?;
    form.dict_put("Matrix", number_array(document, &[1., 0., 0., 1., 0., 0.])?)
        .map_err(engine_error)?;
    let stream = format!(
        "q {red:.7} {green:.7} {blue:.7} rg {:.7} {:.7} {:.7} {:.7} re f Q",
        rect.x0,
        rect.y0,
        rect.width(),
        rect.height()
    );
    let overlay = document
        .add_stream(
            &Buffer::from_bytes(stream.as_bytes()).map_err(engine_error)?,
            Some(&form),
            false,
        )
        .map_err(engine_error)?;
    object
        .dict_put("IC", number_array(document, &[red, green, blue])?)
        .map_err(engine_error)?;
    object.dict_put("RO", overlay).map_err(engine_error)
}

/// Gives `annot` the appearance drawn by `stream`, in a box the size of
/// `rect`, which becomes its rect.
fn set_appearance(
    document: &mut PdfDocument,
    page: &PdfPage,
    annot: &mut PdfAnnotation,
    rect: Rect,
    stream: &str,
    resources: PdfObject,
) -> Result<()> {
    let space = Space::of(page)?;
    let (width, height) = (rect.width().max(1.0), rect.height().max(1.0));
    let mut form = document.new_dict().map_err(engine_error)?;
    form.dict_put("Type", document.new_name("XObject").map_err(engine_error)?)
        .map_err(engine_error)?;
    form.dict_put("Subtype", document.new_name("Form").map_err(engine_error)?)
        .map_err(engine_error)?;
    form.dict_put("BBox", number_array(document, &[0.0, 0.0, width, height])?)
        .map_err(engine_error)?;
    form.dict_put("Resources", resources)
        .map_err(engine_error)?;
    let appearance = document
        .add_stream(
            &Buffer::from_bytes(stream.as_bytes()).map_err(engine_error)?,
            Some(&form),
            false,
        )
        .map_err(engine_error)?;
    let mut ap = document.new_dict().map_err(engine_error)?;
    ap.dict_put("N", appearance).map_err(engine_error)?;
    let mut object = annot.object();
    object.dict_put("AP", ap).map_err(engine_error)?;
    write_rect(page, annot, rect, space)
}

pub(crate) fn rgba_pixmap(bitmap: &crate::engine::Bitmap) -> Result<Pixmap> {
    let mut pixmap = Pixmap::new_with_w_h(
        &Colorspace::device_rgb(),
        bitmap.width as i32,
        bitmap.height as i32,
        true,
    )
    .map_err(engine_error)?;
    let stride = pixmap.stride() as usize;
    let row_bytes = bitmap.width as usize * 4;
    let samples = pixmap.samples_mut();
    for row in 0..bitmap.height as usize {
        let source = &bitmap.pixels[row * row_bytes..(row + 1) * row_bytes];
        let target = &mut samples[row * stride..row * stride + row_bytes];
        // MuPDF pixmaps with alpha are premultiplied.
        for (from, to) in source
            .as_chunks::<4>()
            .0
            .iter()
            .zip(target.as_chunks_mut::<4>().0.iter_mut())
        {
            let alpha = u16::from(from[3]);
            let premultiply = |channel: u8| ((u16::from(channel) * alpha + 127) / 255) as u8;
            to.copy_from_slice(&[
                premultiply(from[0]),
                premultiply(from[1]),
                premultiply(from[2]),
                from[3],
            ]);
        }
    }
    Ok(pixmap)
}

fn annotation_position(page: &PdfPage, object: i32) -> Option<u32> {
    if object <= 0 {
        return None;
    }
    let annots = page.object().get_dict("Annots").ok()??;
    let count = i32::try_from(annots.len().ok()?).ok()?;
    (0..count)
        .find(|&index| {
            annots
                .get_array(index)
                .ok()
                .flatten()
                .and_then(|entry| entry.as_indirect().ok())
                == Some(object)
        })
        .and_then(|index| u32::try_from(index).ok())
}

pub(crate) fn remove_annotation(page: &mut PdfPage, id: &str) -> Result<Removed> {
    let annot = find(page, id)?;
    let object = annot.xref().map_err(engine_error)?;
    let position = annotation_position(page, object);
    let popup = annot
        .object()
        .get_dict("Popup")
        .ok()
        .flatten()
        .and_then(|entry| entry.as_indirect().ok())
        .filter(|&xref| xref > 0 && xref != object)
        .and_then(|xref| {
            annotation_position(page, xref).map(|pos| RemovedEntry {
                object: xref,
                position: Some(pos),
            })
        });
    page.delete_annotation(annot).map_err(engine_error)?;
    // Keep only a popup entry that MuPDF actually removed from `/Annots`, and
    // order the removed entries by ascending original index so restoring them
    // in order puts every entry back in its exact slot.
    let popup = popup.filter(|entry| annotation_position(page, entry.object).is_none());
    let primary = RemovedEntry { object, position };
    let popup_first = matches!(
        (popup.and_then(|p| p.position), primary.position),
        (Some(p), Some(m)) if p < m
    ) || matches!(
        (popup.and_then(|p| p.position), primary.position),
        (Some(_), None)
    );
    let entries = match popup {
        Some(popup) if popup_first => [Some(popup), Some(primary)],
        Some(popup) => [Some(primary), Some(popup)],
        None => [Some(primary), None],
    };
    Ok(Removed(Box::new(RemovedEntries { entries })))
}

fn insert_annotation_ref(
    document: &PdfDocument,
    annots: &mut PdfObject,
    entry: RemovedEntry,
) -> Result<()> {
    let count = annots.len().map_err(engine_error)?;
    let target = entry
        .position
        .map_or(count, |pos| (pos as usize).min(count));
    let reference = document
        .new_indirect(entry.object, 0)
        .map_err(engine_error)?;
    annots.array_push(reference).map_err(engine_error)?;
    if target < count {
        for index in (target..count).rev() {
            let item = annots
                .get_array(index as i32)
                .map_err(engine_error)?
                .unwrap_or_else(|| document.new_null());
            annots
                .array_put((index + 1) as i32, item)
                .map_err(engine_error)?;
        }
        let reference = document
            .new_indirect(entry.object, 0)
            .map_err(engine_error)?;
        annots
            .array_put(target as i32, reference)
            .map_err(engine_error)?;
    }
    Ok(())
}

pub(crate) fn restore_annotation(
    document: &PdfDocument,
    page: &mut PdfPage,
    removed: &Removed,
) -> Result<()> {
    let mut page_object = page.object();
    let mut annots = match page_object.get_dict("Annots").map_err(engine_error)? {
        Some(annots) => annots,
        None => {
            let annots = document.new_array().map_err(engine_error)?;
            page_object
                .dict_put("Annots", annots)
                .map_err(engine_error)?;
            page_object
                .get_dict("Annots")
                .map_err(engine_error)?
                .ok_or_else(|| Error::Engine("could not add /Annots".into()))?
        }
    };
    for entry in removed.0.entries.into_iter().flatten() {
        insert_annotation_ref(document, &mut annots, entry)?;
    }
    Ok(())
}

// Form fields.

fn on_state(widget_object: &PdfObject) -> Option<String> {
    let normal = widget_object.get_dict("AP").ok()??.get_dict("N").ok()??;
    let count = normal.dict_len().ok()?;
    (0..count as i32).find_map(|index| {
        let key = normal.get_dict_key(index).ok()??;
        let name = String::from_utf8(key.as_name().ok()?).ok()?;
        (name != "Off").then_some(name)
    })
}

fn choice_options(widget_object: &PdfObject) -> Vec<String> {
    let Some(options) = widget_object.get_dict_inheritable("Opt").ok().flatten() else {
        return Vec::new();
    };
    let count = options.len().unwrap_or(0);
    (0..count as i32)
        .filter_map(|index| {
            let option = options.get_array(index).ok()??;
            if option.is_array().ok()? {
                // [export value, shown text]: the export value is what is set.
                option.get_array(0).ok()??.as_string().ok()
            } else {
                option.as_string().ok()
            }
        })
        .collect()
}

fn font_size(widget_object: &PdfObject) -> f32 {
    widget_object
        .get_dict_inheritable("DA")
        .ok()
        .flatten()
        .and_then(|da| da.as_string().ok())
        .and_then(|da| {
            let words: Vec<&str> = da.split_whitespace().collect();
            let position = words.iter().position(|word| *word == "Tf")?;
            words.get(position.checked_sub(1)?)?.parse().ok()
        })
        .unwrap_or(0.0)
}

pub(crate) fn read_fields(page: &PdfPage) -> Result<Vec<Field>> {
    let space = Space::of(page)?;
    let mut fields = Vec::new();
    for widget in page.widgets() {
        let Ok(widget_type) = widget.r#type() else {
            continue;
        };
        let flags = widget
            .field_flags()
            .unwrap_or(mupdf::pdf::FieldFlags::empty());
        let object = widget.annotation().object();
        let kind = match widget_type {
            WidgetType::Text => FieldKind::Text {
                multiline: flags.contains(mupdf::pdf::FieldFlags::MULTILINE),
                password: flags.contains(mupdf::pdf::FieldFlags::PASSWORD),
            },
            WidgetType::Checkbox => FieldKind::Checkbox,
            WidgetType::RadioButton => FieldKind::Radio,
            WidgetType::Combobox | WidgetType::Listbox => FieldKind::Choice {
                options: choice_options(&object),
                combo: widget_type == WidgetType::Combobox,
            },
            WidgetType::Signature => FieldKind::Signature,
            WidgetType::Button | WidgetType::Unknown => FieldKind::Button,
        };
        let on_value = matches!(kind, FieldKind::Checkbox | FieldKind::Radio)
            .then(|| on_state(&object))
            .flatten();
        fields.push(Field {
            id: widget.xref().map_err(engine_error)?,
            name: widget.name().ok().flatten().unwrap_or_default(),
            kind,
            rect: space.rect(widget.annotation().rect().map_err(engine_error)?),
            value: widget.value().ok().flatten().unwrap_or_default(),
            on_value,
            read_only: flags.contains(mupdf::pdf::FieldFlags::READ_ONLY),
            font_size: font_size(&object),
        });
    }
    Ok(fields)
}

pub(crate) fn set_field(
    document: &mut PdfDocument,
    page: &PdfPage,
    id: i32,
    value: &str,
) -> Result<()> {
    let mut widget = page
        .load_widget(id)
        .map_err(engine_error)?
        .ok_or_else(|| Error::Engine(format!("no form field {id}")))?;
    let kind = widget.r#type().map_err(engine_error)?;
    if matches!(kind, WidgetType::Checkbox | WidgetType::RadioButton) {
        return set_button(document, &widget.annotation().object(), value);
    }
    widget
        .set_value(document, value, true)
        .map_err(engine_error)?;
    widget.update().map_err(engine_error)?;
    Ok(())
}

/// Turns a checkbox or radio button on (`value` is its on state) or off
/// ("Off"). MuPDF's setter leaves the other buttons of a radio group on and
/// stores the value as a string, so the states are written here: the
/// field's `/V` as a name, and each button's `/AS`.
fn set_button(document: &PdfDocument, widget: &PdfObject, value: &str) -> Result<()> {
    let name = |value: &str| document.new_name(value).map_err(engine_error);
    // The field is the widget itself when it has a name, as most forms'
    // boxes do, even under a parent that only groups a page's fields; a
    // widget without a name is one button of its parent's field, such as
    // a radio group's.
    let own = || widget.try_clone().map_err(engine_error);
    let named = widget.get_dict("T").map_err(engine_error)?.is_some();
    let mut field = match widget.get_dict("Parent").map_err(engine_error)? {
        Some(parent) if !named => parent,
        _ => own()?,
    };
    field.dict_put("V", name(value)?).map_err(engine_error)?;
    let buttons: Vec<PdfObject> = match field.get_dict("Kids").map_err(engine_error)? {
        Some(kids) => {
            let count = kids.len().map_err(engine_error)?;
            (0..count as i32)
                .filter_map(|index| kids.get_array(index).ok().flatten())
                .collect()
        }
        None => vec![own()?],
    };
    for mut button in buttons {
        let state = match on_state(&button) {
            Some(on) if on == value => on,
            None if button.as_indirect().ok() == widget.as_indirect().ok() => value.to_owned(),
            _ => "Off".to_owned(),
        };
        button.dict_put("AS", name(&state)?).map_err(engine_error)?;
    }
    Ok(())
}
