use super::*;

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
pub(super) fn clipped_appearance(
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
pub(super) fn drawn_highlight(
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

pub(super) fn set_stamp_appearance(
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
pub(super) fn set_note_appearance(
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
pub(super) fn set_redaction_appearance(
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
pub(super) fn set_redaction_fill(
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
    // The stamp was drawn upright in view coordinates. Its Rect is already
    // in PDF page coordinates, so turn the appearance back before fitting it.
    if annot.r#type().map_err(engine_error)? == PdfAnnotationType::Stamp {
        let angle = page.rotation().map_err(engine_error)?.rem_euclid(360);
        if angle != 0 {
            let m = mupdf::Matrix::new_rotate(angle as f32);
            form.dict_put(
                "Matrix",
                number_array(document, &[m.a, m.b, m.c, m.d, 0., 0.])?,
            )
            .map_err(engine_error)?;
        }
    }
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
    rgba_samples(bitmap.width, bitmap.height, &bitmap.pixels)
}

pub(crate) fn rgba_samples(width: u32, height: u32, pixels: &[u8]) -> Result<Pixmap> {
    let mut pixmap =
        Pixmap::new_with_w_h(&Colorspace::device_rgb(), width as i32, height as i32, true)
            .map_err(engine_error)?;
    let stride = pixmap.stride() as usize;
    let row_bytes = width as usize * 4;
    let samples = pixmap.samples_mut();
    for row in 0..height as usize {
        let source = &pixels[row * row_bytes..(row + 1) * row_bytes];
        let target = &mut samples[row * stride..row * stride + row_bytes];
        if source.as_chunks::<4>().0.iter().all(|p| p[3] == 255) {
            target.copy_from_slice(source);
            continue;
        }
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
