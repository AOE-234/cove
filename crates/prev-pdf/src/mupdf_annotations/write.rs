use super::*;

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
            .get_dict(key)
            .map_err(engine_error)?
            .ok_or_else(|| Error::Engine(format!("missing text box {key}")))?;
        object
            .dict_put(key, PdfObject::new_string(&value).map_err(engine_error)?)
            .map_err(engine_error)?;
        let result = annot.update();
        object.dict_put(key, old).map_err(engine_error)?;
        return result.map(|_| ()).map_err(engine_error);
    }
    if annot.update().map_err(engine_error)?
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
        && let Some(ap) = annot.object().get_dict("AP").map_err(engine_error)?
        && let Some(mut normal) = ap.get_dict("N").map_err(engine_error)?
        && normal.is_stream().map_err(engine_error)?
        && normal
            .get_dict("Resources")
            .map_err(engine_error)?
            .is_none()
    {
        normal
            .dict_put("Resources", document.new_dict().map_err(engine_error)?)
            .map_err(engine_error)?;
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
    write_properties(page, &mut annot, annotation)?;
    if annotation.kind == Kind::Note {
        // The pin occupies page points and follows the page when rotated.
        let flags = annot.flags().map_err(engine_error)?;
        annot
            .set_flags(flags - (AnnotationFlags::NO_ZOOM | AnnotationFlags::NO_ROTATE))
            .map_err(engine_error)?;
    }
    update_appearance(document, &mut annot, annotation)?;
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
        // Settle MuPDF's dirty appearance before reinstating the source: see
        // docs/decisions/0003-mupdf-appearance-preservation.md.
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
            update_appearance(document, &mut annot, annotation)?;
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
        write_properties(page, &mut annot, annotation)?;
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
    update_appearance(document, &mut annot, annotation)?;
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
) -> Result<()> {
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
        let rotation = page.rotation().map_err(engine_error)?.rem_euclid(360);
        if rotation != 0 {
            object
                .dict_put(
                    "Rotate",
                    PdfObject::new_int(rotation).map_err(engine_error)?,
                )
                .map_err(engine_error)?;
        } else {
            object.dict_delete("Rotate").map_err(engine_error)?;
        }
        match style.wrap_width {
            Some(width) => object.dict_put(
                "CoveWrapWidth",
                PdfObject::new_real(width).map_err(engine_error)?,
            ),
            None => object.dict_delete("CoveWrapWidth"),
        }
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
pub(super) fn pdf_rect(page: &PdfPage, rect: Rect, space: Space) -> Result<mupdf::Rect> {
    let inverse = page
        .ctm()
        .map_err(engine_error)?
        .invert()
        .ok_or_else(|| Error::Engine("page transform cannot be inverted".into()))?;
    Ok(space.to_mupdf_rect(rect).transform(&inverse))
}

pub(super) fn number_array(document: &PdfDocument, values: &[f32]) -> Result<PdfObject> {
    let mut array = document.new_array().map_err(engine_error)?;
    for value in values {
        array
            .array_push(document.new_real(*value).map_err(engine_error)?)
            .map_err(engine_error)?;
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
    annot.object().dict_put("Rect", array).map_err(engine_error)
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

pub(crate) fn set_field(
    document: &mut PdfDocument,
    page: &PdfPage,
    id: i32,
    value: &str,
) -> Result<Vec<usize>> {
    let mut widget = page
        .load_widget(id)
        .map_err(engine_error)?
        .ok_or_else(|| Error::Engine(format!("no form field {id}")))?;
    let object = widget.annotation().object();
    let mut field = super::read::value_owner(&object)?;
    let mut widgets = match field.get_dict("Kids").map_err(engine_error)? {
        Some(kids) => (0..kids.len().map_err(engine_error)? as i32)
            .filter_map(|i| kids.get_array(i).transpose())
            .collect::<std::result::Result<_, _>>()
            .map_err(engine_error)?,
        None => vec![object],
    };
    let pages = crate::mupdf_pages::widget_pages(document, &widgets)?;
    let kind = widget.r#type().map_err(engine_error)?;
    if matches!(kind, WidgetType::Checkbox | WidgetType::RadioButton) {
        // MuPDF leaves other radios on and writes a string. Write names
        // for both the field value and each button's appearance state.
        let name = |value: &str| document.new_name(value).map_err(engine_error);
        field.dict_put("V", name(value)?).map_err(engine_error)?;
        for button in &mut widgets {
            let state = match on_state(button) {
                Some(on) if on == value => on,
                None if button.as_indirect().ok() == Some(id) => value.to_owned(),
                _ => "Off".to_owned(),
            };
            button.dict_put("AS", name(&state)?).map_err(engine_error)?;
        }
    } else {
        widget
            .set_value(document, value, true)
            .map_err(engine_error)?;
        // Both describe the old value, and readers show them in its place.
        for object in widgets.iter_mut().chain([&mut field]) {
            for stale in ["I", "RV"] {
                object.dict_delete(stale).map_err(engine_error)?;
            }
        }
        if kind == WidgetType::Listbox {
            widget.update().map_err(engine_error)?;
        }
    }
    super::forms::refresh_fields(document, page, &widgets, &pages)?;
    Ok(pages)
}
