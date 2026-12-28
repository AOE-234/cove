use super::*;
use crate::mupdf_pages::{array_in, insert_at};

/// PDFKit can drop RGB strokes or draw them in black when a generated
/// appearance omits /Resources, even if the path uses no named resources.
fn update_appearance(
    document: &mut PdfDocument,
    annot: &mut PdfAnnotation,
    annotation: &Annotation,
) -> Result<()> {
    let kind = &annotation.kind;
    if *kind == Kind::FreeText
        && let Some((key, value)) = annotation.split_words()
    {
        let mut object = annot.object();
        let old = object
            .get_dict(key)?
            .ok_or_else(|| Error::Engine(format!("missing text box {key}")))?;
        object.dict_put(key, PdfObject::new_string(&value)?)?;
        let result = annot.update();
        object.dict_put(key, old)?;
        return result.map(|_| ()).map_err(Error::from);
    }
    if annot.update()?
        && matches!(
            kind,
            Kind::Ink(_)
                | Kind::Square
                | Kind::Circle
                | Kind::Line { .. }
                | Kind::Polygon(_)
                | Kind::PolyLine(_)
                | Kind::Markup { .. }
        )
        && let Some(ap) = annot.object().get_dict("AP")?
        && let Some(mut normal) = ap.get_dict("N")?
        && normal.is_stream()?
        && normal.get_dict("Resources")?.is_none()
    {
        normal.dict_put("Resources", document.new_dict()?)?;
    }
    Ok(())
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
    let lines = |strokes: &[Vec<Point>]| -> Vec<Vec<mupdf::Point>> {
        strokes.iter().map(|stroke| points(stroke)).collect()
    };
    let mut annot = match &annotation.kind {
        Kind::Markup { style, quads } => {
            let quads: Vec<mupdf::Quad> = quads
                .iter()
                .map(|quad| space.to_mupdf_quad(*quad))
                .collect();
            let kind = match style {
                TextMarkup::Highlight => PdfAnnotationType::Highlight,
                TextMarkup::Underline => PdfAnnotationType::Underline,
                TextMarkup::StrikeOut => PdfAnnotationType::StrikeOut,
                TextMarkup::Squiggly => PdfAnnotationType::Squiggly,
            };
            page.add_markup_annotation(kind, &quads)
        }
        Kind::Ink(strokes) => page.add_ink_annotation(&lines(strokes)),
        Kind::Square => page.add_box_annotation(PdfAnnotationType::Square, rect),
        Kind::Circle => page.add_box_annotation(PdfAnnotationType::Circle, rect),
        Kind::Line { start, end, .. } => {
            page.add_line_annotation(space.to_mupdf(*start), space.to_mupdf(*end))
        }
        Kind::Polygon(vertices) => {
            page.add_vertex_annotation(PdfAnnotationType::Polygon, &points(vertices))
        }
        Kind::PolyLine(vertices) => {
            page.add_vertex_annotation(PdfAnnotationType::PolyLine, &points(vertices))
        }
        Kind::FreeText => page.add_box_annotation(PdfAnnotationType::FreeText, rect),
        Kind::Note => page.add_box_annotation(PdfAnnotationType::Text, rect),
        Kind::Stamp => page.add_box_annotation(PdfAnnotationType::Stamp, rect),
        Kind::Redact => page.add_box_annotation(PdfAnnotationType::Redact, rect),
        Kind::Other(name) => {
            return Err(Error::Engine(format!("cannot create {name} annotations")));
        }
    }?;
    let finished = finish_annotation(document, page, &mut annot, annotation, content);
    if finished.is_err() {
        page.delete_annotation(annot)?;
    }
    finished
}

fn finish_annotation(
    document: &mut PdfDocument,
    page: &mut PdfPage,
    annot: &mut PdfAnnotation,
    annotation: &Annotation,
    content: Option<&StampContent>,
) -> Result<()> {
    write_properties(page, annot, annotation, None)?;
    annot
        .object()
        .dict_put("NM", PdfObject::new_string(&annotation.id)?)?;
    draw_annotation(document, page, annot, annotation, content)
}

/// Refuses words a PDF cannot hold before anything of the mark has changed.
fn check_words(annotation: &Annotation) -> Result<()> {
    let runs = annotation.runs.iter().map(|run| &run.text);
    let words = [&annotation.subject, &annotation.author];
    for words in words.into_iter().flatten().chain(runs) {
        std::ffi::CString::new(words.as_str()).map_err(mupdf::Error::from)?;
    }
    std::ffi::CString::new(annotation.contents.as_str()).map_err(mupdf::Error::from)?;
    Ok(())
}

/// Draws a mark whose properties are written: a new one, or one just changed.
fn draw_annotation(
    document: &mut PdfDocument,
    page: &mut PdfPage,
    annot: &mut PdfAnnotation,
    annotation: &Annotation,
    content: Option<&StampContent>,
) -> Result<()> {
    if annotation.kind == Kind::Note {
        // The pin occupies page points and follows the page when rotated.
        let flags = annot.flags()?;
        annot.set_flags(flags - (AnnotationFlags::NO_ZOOM | AnnotationFlags::NO_ROTATE))?;
    }
    update_appearance(document, annot, annotation)?;
    // Last, so MuPDF's own update does not replace it with a standard stamp.
    if let Some(content) = content {
        set_stamp_appearance(document, page, annot, annotation.rect, content)?;
    }
    match annotation.kind {
        Kind::Note => set_note_appearance(
            document,
            page,
            annot,
            annotation.rect,
            annotation.style.color,
        )?,
        Kind::Redact => {
            set_redaction_appearance(document, page, annot, annotation.rect)?;
            set_redaction_fill(
                document,
                page,
                annot,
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
pub(super) fn markup_clip_quad(q: Quad, originals: &[Quad]) -> Quad {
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
                .get_array((8 * index + j) as i32)?
                .ok_or_else(|| Error::Engine("incomplete text markup quad".into()))?
                .as_float()
                .map_err(Error::from)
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
        dict.get_dict(key)?
            .ok_or_else(|| Error::Engine(format!("text markup lacks {key}")))
    };
    let original = required(&object, "QuadPoints")?;
    let appearance = object.get_dict("AP")?;
    let saved_source = appearance
        .as_ref()
        .and_then(|ap| ap.get_dict("N").ok().flatten())
        .and_then(|normal| normal.get_dict("CoveMarkupSource").ok().flatten());
    let source = match saved_source {
        Some(source) => source,
        None => {
            // Undo can restore even an imported appearance or a PDF whose
            // viewer originally synthesized the appearance because AP was absent.
            let mut source = document.new_dict()?;
            source.dict_put("QuadPoints", original.try_clone()?)?;
            source.dict_put("Rect", required(&object, "Rect")?)?;
            if let Some(ap) = appearance {
                source.dict_put("AP", ap)?;
            }
            source
        }
    };
    let cap_reference = required(&source, "QuadPoints")?;
    let originals = (0..cap_reference.len()? / 8)
        .map(|i| pdf_quad(&cap_reference, i))
        .collect::<Result<Vec<_>>>()?;
    let matrix = page.ctm()?;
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
        .get_dict("AP")?
        .and_then(|ap| ap.get_dict("N").ok().flatten())
        .filter(|n| n.is_stream().unwrap_or(false));
    // The box that original drawing is mapped into; the annotation keeps it.
    let rect_before = required(&source, "Rect")?.copy_array()?;
    // MuPDF may reuse an appearance stream (including one shared by another
    // annotation). Request a new one before changing its bounding box or ink.
    object.dict_delete("AP")?;
    let quads: Vec<_> = kept.iter().map(|q| space.to_mupdf_quad(*q)).collect();
    annot.set_quad_points(&quads)?;
    let date = chrono::Utc::now().format("D:%Y%m%d%H%M%SZ").to_string();
    object.dict_put("M", PdfObject::new_string(&date)?)?;
    if restored {
        // Settle MuPDF's dirty appearance before reinstating the source: see
        // docs/decisions/0003-mupdf-appearance-preservation.md.
        annot.update()?;
        object.dict_put("QuadPoints", cap_reference)?;
        object.dict_put("Rect", required(&source, "Rect")?)?;
        if let Some(ap) = source.get_dict("AP")? {
            object.dict_put("AP", ap)?;
        } else {
            object.dict_delete("AP")?;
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
                    .get_array((8 * prior + j) as i32)?
                    .ok_or_else(|| Error::Engine("incomplete original quad".into()))?;
                points.array_put((8 * index + j) as i32, number)?;
            }
        }
    }
    let pieces = (0..kept.len())
        .map(|index| pdf_quad(&points, index))
        .collect::<Result<Vec<_>>>()?;
    // Settle MuPDF's dirty appearance; what it drew is replaced below unless
    // the markup has nothing better to keep.
    annot.update()?;
    let subtype = annot.r#type()?;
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
        form.dict_put("CoveMarkupSource", source)?;
        object.dict_put("Rect", rect_before)?;
        let mut ap = document.new_dict()?;
        ap.dict_put("N", form)?;
        return object.dict_put("AP", ap).map_err(Error::from);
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
    stream.extend(form.read_stream()?);
    form.write_stream_buffer(&Buffer::from_bytes(&stream)?)?;
    form.dict_put("CoveMarkupSource", source)?;
    let native = pdf_rect(page, space.rect(annot.rect()?), space)?;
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
    form.dict_put("BBox", bounds.try_clone()?)?;
    object.dict_put("Rect", bounds).map_err(Error::from)
}

pub(crate) fn update_annotation(
    document: &mut PdfDocument,
    page: &mut PdfPage,
    annotation: &Annotation,
    content: Option<&StampContent>,
) -> Result<()> {
    check_words(annotation)?;
    let space = Space::of(page)?;
    let mut annot = find(page, &annotation.id)?;
    let points = |points: &[Point]| -> Vec<mupdf::Point> {
        points.iter().map(|point| space.to_mupdf(*point)).collect()
    };
    let lines = |strokes: &[Vec<Point>]| -> Vec<Vec<mupdf::Point>> {
        strokes.iter().map(|stroke| points(stroke)).collect()
    };
    let original = read_annotation(&annot, annot.r#type()?, space)?;
    let only_moved = original.style == annotation.style
        && original.contents == annotation.contents
        && original.subject == annotation.subject
        && original.author == annotation.author;
    if let (
        Kind::Markup { style, quads },
        Kind::Markup {
            style: old_style,
            quads: old,
        },
    ) = (&annotation.kind, &original.kind)
        && old_style == style
        && old != quads
        && only_moved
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
    if let (Kind::Ink(strokes), Kind::Ink(old)) = (&annotation.kind, &original.kind)
        && old != strokes
        && only_moved
    {
        // Ink geometry changes regenerate the stream without rewriting
        // the author's metadata, color, border, opacity or popup.
        // A deduplicated appearance can also belong to another stroke.
        annot.object().dict_delete("AP")?;
        annot.set_ink_list(&lines(strokes))?;
        update_appearance(document, &mut annot, annotation)?;
        let pdf = pdf_rect(page, annotation.rect, space)?;
        let box_values = [pdf.x0, pdf.y0, pdf.x1, pdf.y1];
        let mut object = annot.object();
        if let Some(ap) = object.get_dict("AP")?
            && let Some(mut normal) = ap.get_dict("N")?
        {
            // MuPDF's generated Ink form uses user space. Change both
            // boxes together so the regenerated path stays in place.
            normal.dict_put("BBox", number_array(document, &box_values)?)?;
        }
        object.dict_put("Rect", number_array(document, &box_values)?)?;
        return Ok(());
    }
    if annotation.kind == Kind::FreeText
        && only_moved
        && original.runs == annotation.runs
        && move_text_box(page, &annot, original.rect, annotation.rect, space)?
    {
        return Ok(());
    }
    match &annotation.kind {
        Kind::Markup { quads, .. } => {
            let quads: Vec<_> = quads.iter().map(|q| space.to_mupdf_quad(*q)).collect();
            annot.set_quad_points(&quads)?
        }
        Kind::Ink(strokes) => annot.set_ink_list(&lines(strokes))?,
        Kind::Line { start, end, .. } => {
            annot.set_line(space.to_mupdf(*start), space.to_mupdf(*end))?
        }
        Kind::Polygon(vertices) | Kind::PolyLine(vertices) => {
            annot.set_vertices(&points(vertices))?
        }
        // A stamp keeps its own appearance, which setting the rect through
        // MuPDF would replace; the appearance scales to /Rect by itself.
        Kind::Stamp => write_rect(page, &annot, annotation.rect, space)?,
        Kind::Square | Kind::Circle | Kind::FreeText | Kind::Note | Kind::Redact => {
            annot.set_rect(space.to_mupdf_rect(annotation.rect))?
        }
        Kind::Other(_) => {}
    }
    if annotation.kind != Kind::Stamp {
        write_properties(page, &mut annot, annotation, Some(&original))?;
    } else {
        // Written directly: MuPDF's setters would mark the stamp for a new,
        // standard appearance.
        let mut object = annot.object();
        if original.contents != annotation.contents {
            object.dict_put("Contents", PdfObject::new_string(&annotation.contents)?)?;
        }
        if original.subject != annotation.subject {
            write_subject(&mut object, annotation)?;
        }
    }
    draw_annotation(document, page, &mut annot, annotation, content)
}

/// Moves a text box with the look it has, which can say more than Cove reads:
/// the size or font of single words. False for a box that must be drawn again,
/// because its size, its turn or its line to a place on the page changes.
fn move_text_box(
    page: &PdfPage,
    annot: &PdfAnnotation,
    from: Rect,
    to: Rect,
    space: Space,
) -> Result<bool> {
    let mut object = annot.object();
    let turn = match object.get_dict("Rotate")? {
        Some(turn) => turn.as_int()?,
        None => 0,
    };
    let same = |a: f32, b: f32| (a - b).abs() < 0.01;
    if !same(from.width(), to.width())
        || !same(from.height(), to.height())
        || (turn - page.rotation()?).rem_euclid(360) != 0
        || object.get_dict("CL")?.is_some()
    {
        return Ok(false);
    }
    let (Some(place), Some(document)) = (object.get_dict("Rect")?, object.document()) else {
        return Ok(false);
    };
    let (old, new) = (pdf_rect(page, from, space)?, pdf_rect(page, to, space)?);
    let mut numbers = [new.x0 - old.x0, new.y0 - old.y0].repeat(2);
    for (index, number) in numbers.iter_mut().enumerate() {
        let Some(side) = place.get_array(index as i32)? else {
            return Ok(false);
        };
        *number += side.as_float()?;
    }
    object.dict_put("Rect", number_array(&document, &numbers)?)?;
    Ok(true)
}

fn write_properties(
    page: &PdfPage,
    annot: &mut PdfAnnotation,
    annotation: &Annotation,
    original: Option<&Annotation>,
) -> Result<()> {
    write_text_properties(annot, annotation, original)?;
    let style = &annotation.style;
    let mut object = annot.object();
    match style.color {
        Some(color) => annot.set_color(annotation_color(color))?,
        None => object.dict_delete("C")?,
    }
    let fills = matches!(
        annotation.kind,
        Kind::Square | Kind::Circle | Kind::Polygon(_) | Kind::Line { .. }
    );
    if fills {
        match style.fill {
            Some(fill) => annot.set_interior_color(annotation_color(fill))?,
            None => object.dict_delete("IC")?,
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
        annot.set_border_width(width)?;
        if style.dashed {
            annot.set_border_style(AnnotationBorderStyle::Dashed)?;
            let dash = style.dash_length();
            annot.set_border_dash_pattern(&[dash, dash])?;
        } else {
            annot.set_border_style(AnnotationBorderStyle::Solid)?;
            annot.clear_border_dash_pattern()?;
        }
    }
    annot.set_opacity(style.opacity)?;
    if let Kind::Line { endings, .. } = annotation.kind {
        annot.set_line_ending_styles(line_ending_style(endings.0), line_ending_style(endings.1))?;
    }
    if annotation.kind == Kind::FreeText {
        annot.set_default_appearance(
            style.font.resource_name(),
            style.font_size,
            annotation_color(style.text_color),
        )?;
        annot.set_quadding(match style.align {
            Align::Left => AnnotationTextAlign::Left,
            Align::Center => AnnotationTextAlign::Center,
            Align::Right => AnnotationTextAlign::Right,
        })?;
        let rotation = page.rotation()?.rem_euclid(360);
        if rotation != 0 {
            object.dict_put("Rotate", PdfObject::new_int(rotation)?)?;
        } else {
            object.dict_delete("Rotate")?;
        }
        match style.wrap_width {
            Some(width) => object.dict_put("CoveWrapWidth", PdfObject::new_real(width)?),
            None => object.dict_delete("CoveWrapWidth"),
        }?;
        write_rich_text(annot, annotation)?;
    }
    Ok(())
}

/// PDF user space for a rect in prev's page space.
pub(super) fn pdf_rect(page: &PdfPage, rect: Rect, space: Space) -> Result<mupdf::Rect> {
    let inverse = page
        .ctm()?
        .invert()
        .ok_or_else(|| Error::Engine("page transform cannot be inverted".into()))?;
    Ok(space.to_mupdf_rect(rect).transform(&inverse))
}

pub(crate) fn number_array(document: &PdfDocument, values: &[f32]) -> Result<PdfObject> {
    let mut array = document.new_array()?;
    for value in values {
        array.array_push(document.new_real(*value)?)?;
    }
    Ok(array)
}

pub(super) fn write_rect(
    page: &PdfPage,
    annot: &PdfAnnotation,
    rect: Rect,
    space: Space,
) -> Result<()> {
    let rect = pdf_rect(page, rect, space)?;
    let document = annot
        .object()
        .document()
        .ok_or_else(|| Error::Engine("annotation without document".into()))?;
    let array = number_array(&document, &[rect.x0, rect.y0, rect.x1, rect.y1])?;
    annot.object().dict_put("Rect", array).map_err(Error::from)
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
    let object = annot.xref()?;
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
    page.delete_annotation(annot)?;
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
    Ok(Removed(Box::new(RemovedEntries {
        entries,
        tags: Vec::new(),
    })))
}

pub(crate) fn restore_annotation(
    document: &PdfDocument,
    page: &mut PdfPage,
    removed: &Removed,
) -> Result<()> {
    let mut page_object = page.object();
    let mut annots = array_in(document, &mut page_object, "Annots")?;
    for entry in removed.0.entries.into_iter().flatten() {
        let index = entry.position.map_or(usize::MAX, |at| at as usize);
        insert_at(document, &mut annots, index, entry.object)?;
    }
    Ok(())
}

pub(crate) fn set_field(
    document: &mut PdfDocument,
    page: &PdfPage,
    id: i32,
    value: &str,
    all_drawn: &mut bool,
) -> Result<Vec<usize>> {
    let mut widget = page
        .load_widget(id)?
        .ok_or_else(|| Error::Engine(format!("no form field {id}")))?;
    let object = widget.annotation().object();
    let mut field = super::read::value_owner(&object)?;
    let mut widgets = match field.get_dict("Kids")? {
        Some(kids) => (0..kids.len()? as i32)
            .filter_map(|i| kids.get_array(i).transpose())
            .collect::<std::result::Result<_, _>>()?,
        None => vec![object],
    };
    let pages = crate::mupdf_pages::widget_pages(document, &widgets)?;
    let kind = widget.r#type()?;
    if matches!(kind, WidgetType::Checkbox | WidgetType::RadioButton) {
        // MuPDF leaves other radios on and writes a string. Write names
        // for both the field value and each button's appearance state.
        let own = |button: &PdfObject| button.as_indirect().ok() == Some(id);
        let states: Vec<_> = widgets
            .iter()
            .map(|button| (own(button), on_state(button)))
            .collect();
        // Two states can read alike: the button's own one comes first.
        let named = |clicked: bool| {
            let mut found = states.iter().filter(|(own, _)| *own == clicked);
            found.find_map(|(_, state)| state.as_ref().filter(|(_, text)| text == value))
        };
        let on = match named(true).or_else(|| named(false)) {
            Some((name, _)) => name.try_clone()?,
            None => document.new_name(value)?,
        };
        field.dict_put("V", on.try_clone()?)?;
        for (button, (own, state)) in widgets.iter_mut().zip(&states) {
            let is_on = match state {
                Some((name, _)) => name.as_name()? == on.as_name()?,
                None => *own,
            };
            let state = if is_on {
                on.try_clone()?
            } else {
                document.new_name("Off")?
            };
            button.dict_put("AS", state)?;
        }
    } else {
        widget.set_value(document, value)?;
        // Both describe the old value, and readers show them in its place.
        for object in widgets.iter_mut().chain([&mut field]) {
            for stale in ["I", "RV"] {
                object.dict_delete(stale)?;
            }
        }
        if kind == WidgetType::Listbox {
            widget.update()?;
        }
    }
    let drawn_before = *all_drawn;
    super::forms::refresh_fields(document, page, &widgets, &pages, all_drawn)?;
    // NeedAppearances redraws even unrelated answers on the first edit.
    if !drawn_before && *all_drawn {
        return Ok((0..document.page_count()? as usize).collect());
    }
    Ok(pages)
}
