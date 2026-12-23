//! SVG documents, parsed once and rendered at whatever scale the view needs.
//! Scripts and animation are not supported.

use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use crate::decode::{DecodeError, Frame};

mod labels;
pub use labels::{DiagramLine, DiagramText};

/// Renders are capped at this many pixels; larger zooms are scaled up.
const MAX_RENDER_PIXELS: f64 = 64.0 * 1024.0 * 1024.0;
/// Viewport-cropped interactive SVG tiles stay bounded to 12 MP (48 MiB RGBA).
pub const MAX_REGION_PIXELS: u64 = 12 * 1024 * 1024;
/// One completed detail view, up to an 8K viewport. The working pixmap
/// for each strip still has the smaller limit above.
pub const MAX_VIEW_PIXELS: u64 = 36 * 1024 * 1024;
/// Longest side allowed for explicit SVG export renders.
pub const MAX_EXPORT_SIDE: u32 = 8192;

fn demultiply_pixmap(pixmap: tiny_skia::Pixmap) -> Vec<u8> {
    let mut data = pixmap.take();
    for chunk in data.as_chunks_mut::<4>().0 {
        let a = chunk[3];
        if a == 0 {
            chunk[0] = 0;
            chunk[1] = 0;
            chunk[2] = 0;
        } else if a < 255 {
            let a32 = u32::from(a);
            let half = a32 >> 1;
            chunk[0] = ((u32::from(chunk[0]) * 255 + half) / a32).min(255) as u8;
            chunk[1] = ((u32::from(chunk[1]) * 255 + half) / a32).min(255) as u8;
            chunk[2] = ((u32::from(chunk[2]) * 255 + half) / a32).min(255) as u8;
        }
    }
    data
}

/// The fonts a drawing needs. Finding every font of the system takes a while,
/// so it is done once, and not for a drawing (such as LaTeX math) that has
/// neither text nor a picture, which may be another drawing with text.
fn fonts(document: &usvg::roxmltree::Document<'_>) -> Arc<usvg::fontdb::Database> {
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    let needed = document
        .descendants()
        .any(|node| matches!(node.tag_name().name(), "text" | "image" | "feImage"));
    if !needed {
        return Arc::default();
    }
    Arc::clone(FONTS.get_or_init(|| {
        let mut database = usvg::fontdb::Database::new();
        database.load_system_fonts();
        show_arial_for_helvetica(&mut database);
        Arc::new(database)
    }))
}

/// Windows' own programs show Arial where a drawing, often one from a Mac,
/// asks for Helvetica. Its text would come out in Times New Roman here.
fn show_arial_for_helvetica(fonts: &mut usvg::fontdb::Database) {
    let named = |fonts: &usvg::fontdb::Database, wanted: &str| -> Vec<_> {
        let has = |face: &&usvg::fontdb::FaceInfo| face.families.iter().any(|(n, _)| n == wanted);
        fonts.faces().filter(has).cloned().collect()
    };
    let arial = named(fonts, "Arial");
    for name in ["Helvetica", "Helvetica Neue"] {
        if !named(fonts, name).is_empty() {
            continue;
        }
        for mut face in arial.clone() {
            for (family, _) in &mut face.families {
                name.clone_into(family);
            }
            fonts.push_face_info(face);
        }
    }
}

fn invalid(error: impl std::fmt::Display) -> DecodeError {
    DecodeError::Invalid(error.to_string())
}

#[derive(Clone)]
pub struct Svg {
    tree: Arc<usvg::Tree>,
    turns: u8,
    declares_size: bool,
}

impl std::fmt::Debug for Svg {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (width, height) = self.size();
        write!(formatter, "Svg({width}x{height})")
    }
}

fn svg_xml(bytes: &[u8]) -> Result<std::borrow::Cow<'_, [u8]>, DecodeError> {
    use std::io::Read;
    if !bytes.starts_with(&[0x1f, 0x8b]) {
        return Ok(bytes.into());
    }
    const MAX_XML: u64 = 32 * 1024 * 1024;
    let mut xml = Vec::new();
    flate2::read::GzDecoder::new(bytes)
        .take(MAX_XML + 1)
        .read_to_end(&mut xml)
        .map_err(|error| DecodeError::Invalid(error.to_string()))?;
    if xml.len() as u64 > MAX_XML {
        return Err(DecodeError::TooLarge(Some(
            "This compressed SVG expands to more than 32 MB.".into(),
        )));
    }
    Ok(xml.into())
}

impl Svg {
    /// Reads a drawing. Only images embedded in it as data are shown; nothing
    /// it links to is opened.
    pub fn parse_isolated(bytes: &[u8]) -> Result<Self, DecodeError> {
        let xml = svg_xml(bytes)?;
        let document =
            usvg::roxmltree::Document::parse(std::str::from_utf8(&xml).map_err(invalid)?)
                .map_err(invalid)?;
        let embedded = usvg::ImageHrefResolver::default_data_resolver();
        Self::new(
            &document,
            Box::new(move |mime, data, options| {
                // Nested SVGZ must go through the same bounded inflater.
                if data.starts_with(&[0x1f, 0x8b]) {
                    let xml = svg_xml(&data).ok()?;
                    let xml = std::str::from_utf8(&xml).ok()?;
                    let doc = usvg::roxmltree::Document::parse(xml).ok()?;
                    return usvg::Tree::from_xmltree(&doc, options)
                        .ok()
                        .map(usvg::ImageKind::SVG);
                }
                embedded(mime, data, options)
            }),
        )
    }

    /// As `parse_isolated`. The folder is not used.
    pub fn parse(bytes: &[u8], _: Option<&Path>) -> Result<Self, DecodeError> {
        Self::parse_isolated(bytes)
    }

    /// Parses an internally generated SVG (such as a Mermaid diagram or LaTeX
    /// equation) with DTDs, all images, and `<foreignObject>`
    /// strictly disabled so untrusted Markdown never touches local files.
    pub fn parse_generated(bytes: &[u8]) -> Result<Self, DecodeError> {
        let xml = std::str::from_utf8(bytes).map_err(invalid)?;
        if xml.to_ascii_lowercase().contains("<foreignobject") {
            return Err(invalid("SVG contains unsupported foreignObject"));
        }
        let parsing = usvg::roxmltree::ParsingOptions {
            allow_dtd: false,
            ..Default::default()
        };
        let document =
            usvg::roxmltree::Document::parse_with_options(xml, parsing).map_err(invalid)?;
        Self::new(&document, Box::new(|_, _, _| None))
    }

    fn new<'a>(
        document: &usvg::roxmltree::Document<'_>,
        resolve_data: usvg::ImageHrefDataResolverFn<'a>,
    ) -> Result<Self, DecodeError> {
        let options = usvg::Options {
            fontdb: fonts(document),
            image_href_resolver: usvg::ImageHrefResolver {
                resolve_data,
                resolve_string: Box::new(|_, _| None),
            },
            ..usvg::Options::default()
        };
        let root = document.root_element();
        let declares_size = ["width", "height"].into_iter().all(|key| {
            root.attribute(key)
                .is_some_and(|value| !value.trim_end().ends_with('%'))
        });
        let tree = usvg::Tree::from_xmltree(document, &options).map_err(invalid)?;
        Ok(Self {
            tree: Arc::new(tree),
            turns: 0,
            declares_size,
        })
    }

    pub fn declares_size(&self) -> bool {
        self.declares_size
    }

    pub fn parse_file(path: &Path) -> Result<Self, DecodeError> {
        let bytes = std::fs::read(path).map_err(|error| DecodeError::Io(error.to_string()))?;
        Self::parse_isolated(&bytes)
    }

    /// Intrinsic size in CSS pixels.
    pub fn size(&self) -> (f32, f32) {
        let size = self.tree.size();
        if self.turns.is_multiple_of(2) {
            (size.width(), size.height())
        } else {
            (size.height(), size.width())
        }
    }

    /// A view of the same vector tree. The source file is never rewritten.
    pub fn with_turns(&self, turns: u8) -> Self {
        Self {
            turns: turns % 4,
            ..self.clone()
        }
    }

    pub fn turns(&self) -> u8 {
        self.turns
    }

    fn transform(&self, scale: f32) -> tiny_skia::Transform {
        use tiny_skia::Transform;
        let (w, h) = self.size();
        match self.turns {
            1 => Transform::from_row(0., scale, -scale, 0., w * scale, 0.),
            2 => Transform::from_row(-scale, 0., 0., -scale, w * scale, h * scale),
            3 => Transform::from_row(0., -scale, scale, 0., 0., h * scale),
            _ => Transform::from_scale(scale, scale),
        }
    }

    /// The scale actually used for `scale`, after the size cap.
    pub fn effective_scale(&self, scale: f32) -> f32 {
        let (width, height) = self.size();
        let pixels = f64::from(width * scale) * f64::from(height * scale);
        if pixels > MAX_RENDER_PIXELS {
            scale * (MAX_RENDER_PIXELS / pixels).sqrt() as f32
        } else {
            scale
        }
    }

    /// Renders the whole drawing at `scale` pixels per CSS pixel.
    pub fn render(&self, scale: f32) -> Result<Frame, DecodeError> {
        let scale = self.effective_scale(scale);
        let (width, height) = self.size();
        let pixel_width = (width * scale).ceil().max(1.0) as u32;
        let pixel_height = (height * scale).ceil().max(1.0) as u32;
        let mut pixmap = tiny_skia::Pixmap::new(pixel_width, pixel_height).ok_or_else(|| {
            DecodeError::TooLarge(Some("this drawing is too large to render".into()))
        })?;
        resvg::render(&self.tree, self.transform(scale), &mut pixmap.as_mut());
        Ok(Frame {
            width: pixel_width,
            height: pixel_height,
            pixels: demultiply_pixmap(pixmap),
            delay: Duration::ZERO,
        })
    }

    /// Renders only a cropped pixel region at `scale` backing pixels per SVG
    /// CSS pixel, starting at `(origin_x, origin_y)` in scaled artboard pixel
    /// coordinates. Keeps deep vector zoom razor-sharp without allocating a
    /// giant whole-document pixmap.
    pub fn render_region(
        &self,
        scale: f32,
        origin_x: i32,
        origin_y: i32,
        width: u32,
        height: u32,
    ) -> Result<Frame, DecodeError> {
        if !scale.is_finite() || scale <= 0.0 || width == 0 || height == 0 {
            return Err(DecodeError::Invalid("invalid region dimensions".into()));
        }
        // tiny-skia translates the tile in f32. Past the last consecutive
        // integer it can round a clipped span outside its actual pixel row.
        // Keep the scaled overview instead of handing it an inexact origin.
        const EXACT: i64 = 1 << f32::MANTISSA_DIGITS;
        let fits = |origin: i32, length: u32| {
            i64::from(origin) >= -EXACT && i64::from(origin) + i64::from(length) <= EXACT
        };
        if !fits(origin_x, width) || !fits(origin_y, height) {
            return Err(DecodeError::TooLarge(Some(
                "This drawing is too large to show fine detail here. Zoom out to see more.".into(),
            )));
        }
        let total = u64::from(width) * u64::from(height);
        if total > MAX_REGION_PIXELS {
            return Err(DecodeError::TooLarge(Some(
                "this area is too large to render at this zoom".into(),
            )));
        }
        let mut pixmap = tiny_skia::Pixmap::new(width, height).ok_or_else(|| {
            DecodeError::TooLarge(Some("this area is too large to render at this zoom".into()))
        })?;
        let transform = self
            .transform(scale)
            .post_translate(-(origin_x as f32), -(origin_y as f32));
        resvg::render(&self.tree, transform, &mut pixmap.as_mut());
        Ok(Frame {
            width,
            height,
            pixels: demultiply_pixmap(pixmap),
            delay: Duration::ZERO,
        })
    }

    /// Make one complete detail image for the canvas. Large displays are
    /// rendered in bounded horizontal strips. Overlap protects filter edges;
    /// copy each output pixel once, including alpha. Never expose a partial
    /// set of strips to the compositor or blend it with the overview. Before
    /// each strip `live` says whether the pane still needs this detail.
    pub fn render_viewport_while(
        &self,
        scale: f32,
        origin_x: i32,
        origin_y: i32,
        width: u32,
        height: u32,
        live: impl Fn() -> bool + Sync,
    ) -> Result<Frame, DecodeError> {
        let check = || {
            live()
                .then_some(())
                .ok_or_else(|| DecodeError::Invalid("superseded viewport".into()))
        };
        check()?;
        let area = u64::from(width) * u64::from(height);
        const STRIP: u64 = 3 * 1024 * 1024;
        if area <= STRIP || (area <= MAX_REGION_PIXELS && u64::from(width) * 256 > STRIP) {
            return self.render_region(scale, origin_x, origin_y, width, height);
        }
        const BLEED: u32 = 64;
        let too_large = || DecodeError::Invalid("viewport exceeds pixel budget".into());
        if area > MAX_VIEW_PIXELS {
            return Err(too_large());
        }
        let rows =
            (STRIP.max(u64::from(width) * 256).min(MAX_REGION_PIXELS) / u64::from(width)) as u32;
        let rows = rows
            .checked_sub(2 * BLEED)
            .filter(|&n| n != 0)
            .ok_or_else(too_large)?;
        let stride = width as usize * 4;
        let mut pixels = Vec::new();
        pixels
            .try_reserve_exact(area as usize * 4)
            .map_err(|_| too_large())?;
        let strip = |first: u32| -> Result<_, DecodeError> {
            check()?;
            let top = first.saturating_sub(BLEED);
            let end = (first + rows).min(height);
            let bottom = (end + BLEED).min(height);
            let y = origin_y.checked_add(top as i32).ok_or_else(too_large)?;
            let strip = self.render_region(scale, origin_x, y, width, bottom - top)?;
            let wanted = (first - top) as usize * stride..(end - top) as usize * stride;
            Ok((strip, wanted))
        };
        // Four at a time, so the strips in the making stay under 50 MB.
        const TOGETHER: usize = 4;
        let firsts: Vec<u32> = (0..height).step_by(rows as usize).collect();
        for firsts in firsts.chunks(TOGETHER) {
            let strips = std::thread::scope(|scope| {
                let drawing: Vec<_> = firsts
                    .iter()
                    .map(|&first| scope.spawn(move || strip(first)))
                    .collect();
                drawing
                    .into_iter()
                    .map(|strip| strip.join().expect("a strip was not drawn"))
                    .collect::<Result<Vec<_>, DecodeError>>()
            })?;
            for (strip, wanted) in strips {
                pixels.extend_from_slice(&strip.pixels[wanted]);
            }
        }
        Ok(Frame {
            width,
            height,
            pixels,
            delay: Duration::ZERO,
        })
    }

    /// Renders the drawing uniformly fitted and centred inside an exact
    /// `target_width × target_height` raster (never stretched), optionally
    /// filled with a solid RGB background before drawing.
    pub fn render_exact(
        &self,
        target_width: u32,
        target_height: u32,
        background: Option<[u8; 3]>,
    ) -> Result<Frame, DecodeError> {
        if target_width == 0
            || target_height == 0
            || target_width > MAX_EXPORT_SIDE
            || target_height > MAX_EXPORT_SIDE
            || (f64::from(target_width) * f64::from(target_height)) > MAX_RENDER_PIXELS
        {
            return Err(DecodeError::TooLarge(Some(
                "the export size is too large".into(),
            )));
        }
        let (src_w, src_h) = self.size();
        let mut pixmap = tiny_skia::Pixmap::new(target_width, target_height)
            .ok_or_else(|| DecodeError::TooLarge(Some("the export size is too large".into())))?;
        if let Some([r, g, b]) = background {
            pixmap.fill(tiny_skia::Color::from_rgba8(r, g, b, 255));
        }
        let scale = (target_width as f32 / src_w).min(target_height as f32 / src_h);
        let dx = (target_width as f32 - src_w * scale) * 0.5;
        let dy = (target_height as f32 - src_h * scale) * 0.5;
        let transform = self.transform(scale).post_translate(dx, dy);
        resvg::render(&self.tree, transform, &mut pixmap.as_mut());
        Ok(Frame {
            width: target_width,
            height: target_height,
            pixels: demultiply_pixmap(pixmap),
            delay: Duration::ZERO,
        })
    }

    /// The drawing's ink, measured on a small render: how bright it is and
    /// how much of the canvas it covers. A drawing that paints its own opaque
    /// background covers (nearly) all of it; light marks meant for a dark
    /// page leave most of it clear. `None` when it shows nothing.
    pub fn ink(&self) -> Option<Ink> {
        let (w, h) = self.size();
        let max_side = w.max(h);
        // A one-percent minimum alone turns a 2^31-wide artboard into a
        // 21-million-pixel sample row. Bound this thumbnail independently
        // of the full render budget while preserving ordinary sample sizes.
        let scale = (64.0 / max_side).clamp(0.01, 64.0).min(512.0 / max_side);
        let frame = self.render(scale).ok()?;
        let mut weighted_lum = 0.0f64;
        let mut total_alpha = 0.0f64;
        let mut opaque = 0usize;
        let count = frame.pixels.len() / 4;
        for px in frame.pixels.as_chunks::<4>().0 {
            let a = f64::from(px[3]) / 255.0;
            if px[3] >= 250 {
                opaque += 1;
            }
            if a <= 0.01 {
                continue;
            }
            let r = f64::from(px[0]) / 255.0;
            let g = f64::from(px[1]) / 255.0;
            let b = f64::from(px[2]) / 255.0;
            let lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            weighted_lum += lum * a;
            total_alpha += a;
        }
        (total_alpha > 0.01).then(|| Ink {
            luminance: (weighted_lum / total_alpha) as f32,
            covered: opaque as f32 / count.max(1) as f32,
        })
    }
}

/// See [`Svg::ink`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ink {
    /// Alpha-weighted perceived brightness of the visible ink, `0.0` black
    /// to `1.0` white.
    pub luminance: f32,
    /// The share of the canvas painted fully opaque, `0.0` to `1.0`.
    pub covered: f32,
}

impl Ink {
    /// Light marks on a clear canvas, which vanish on a light page and so
    /// are shown on a dark one. A drawing that paints its own opaque
    /// background (even a light one) never needs it.
    pub fn wants_dark_backdrop(self) -> bool {
        self.luminance > 0.80 && !self.paints_own_background()
    }

    /// Whether the drawing covers its canvas with an opaque background.
    pub fn paints_own_background(self) -> bool {
        self.covered >= 0.95
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "Only disposable test files")]
mod tests {
    use super::*;

    impl Svg {
        fn render_viewport(
            &self,
            scale: f32,
            x: i32,
            y: i32,
            width: u32,
            height: u32,
        ) -> Result<Frame, DecodeError> {
            self.render_viewport_while(scale, x, y, width, height, || true)
        }
    }

    const DRAWING: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20">
        <rect x="0" y="0" width="20" height="20" fill="#ff0000"/>
        <circle cx="30" cy="10" r="5" fill="#0000ff" fill-opacity="0.5"/>
    </svg>"##;

    fn pixel(frame: &Frame, x: u32, y: u32) -> [u8; 4] {
        let offset = ((y * frame.width + x) * 4) as usize;
        frame.pixels[offset..offset + 4].try_into().unwrap()
    }

    #[test]
    fn light_ink_wants_a_dark_backdrop_only_on_a_clear_canvas() {
        let white_marks = br##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
            <circle cx="50" cy="50" r="20" fill="#ffffff"/></svg>"##;
        let cream_page = br##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
            <rect width="100" height="100" fill="#faf3e3"/>
            <path d="M10 50 H90" stroke="#3a3a3a" stroke-width="2"/></svg>"##;
        let ink = Svg::parse_isolated(white_marks).unwrap().ink().unwrap();
        assert!(ink.wants_dark_backdrop(), "{ink:?}");
        assert!(!ink.paints_own_background());
        let ink = Svg::parse_isolated(cream_page).unwrap().ink().unwrap();
        assert!(ink.luminance > 0.80, "{ink:?}");
        assert!(ink.paints_own_background(), "{ink:?}");
        assert!(!ink.wants_dark_backdrop(), "{ink:?}");
    }

    #[test]
    fn drawings_and_previews_show_embedded_pictures_but_ignore_linked_files() {
        let dir = std::env::temp_dir().join(format!("prev-svg-isolated-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let picture = dir.join("linked.png");
        ::image::RgbaImage::from_pixel(4, 4, ::image::Rgba([255, 0, 0, 255]))
            .save(&picture)
            .unwrap();
        let xml = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="16" height="4">
                <image width="4" height="4" xlink:href="{}"/>
                <image x="4" width="4" height="4" xlink:href="linked.png"/>
                <rect x="8" width="4" height="4" fill="red"/>
                <image x="12" width="4" height="4" xlink:href="data:image/svg+xml,%3Csvg%20xmlns='http://www.w3.org/2000/svg'%20width='4'%20height='4'%3E%3Crect%20width='4'%20height='4'%20fill='blue'/%3E%3C/svg%3E"/>
            </svg>"#,
            picture.display()
        );
        let file = dir.join("drawing.svg");
        std::fs::write(&file, xml).unwrap();
        let frame = Svg::parse_file(&file).unwrap().render(1.).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(pixel(&frame, 1, 1)[3], 0);
        assert_eq!(pixel(&frame, 5, 1)[3], 0);
        assert_eq!(pixel(&frame, 9, 1), [255, 0, 0, 255]);
        assert_eq!(pixel(&frame, 13, 1), [0, 0, 255, 255]);
    }

    #[test]
    fn helvetica_is_drawn_as_arial() {
        let drawn = |font: &str| {
            let xml = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="60" height="20">
                    <text x="2" y="15" font-size="14" font-family="{font}">Grade</text></svg>"#
            );
            let drawing = Svg::parse_isolated(xml.as_bytes()).unwrap();
            drawing.render(2.).unwrap().pixels
        };
        let arial = drawn("Arial");
        assert!(drawn("Helvetica") == arial && drawn("Helvetica Neue") == arial);
        assert!(drawn("Times New Roman") != arial);
    }

    #[test]
    fn far_edge_of_extreme_svg() {
        let input = br#"<svg xmlns="http://www.w3.org/2000/svg" width="2147483648" height="512"><rect width="100%" height="100%" fill="red"/></svg>"#;
        let svg = Svg::parse_isolated(input).unwrap();
        let error = svg
            .render_region(1., 2_147_483_072, 0, 575, 512)
            .unwrap_err();
        assert!(matches!(error, DecodeError::TooLarge(Some(_))), "{error:?}");
        assert!(error.to_string().contains("Zoom out"));
        assert!(!error.to_string().contains("damaged"));
        let overview = svg.render(2048. / svg.size().0).unwrap();
        assert_eq!((overview.width, overview.height), (2048, 1));
    }

    #[test]
    fn renders_at_any_scale() {
        let svg = Svg::parse_isolated(DRAWING).unwrap();
        assert_eq!(svg.size(), (40.0, 20.0));
        let small = svg.render(1.0).unwrap();
        assert_eq!((small.width, small.height), (40, 20));
        assert_eq!(pixel(&small, 5, 5), [255, 0, 0, 255]);
        let large = svg.render(4.0).unwrap();
        assert_eq!((large.width, large.height), (160, 80));
        assert_eq!(
            pixel(&large, 120, 40)[2],
            255,
            "half transparent blue is not premultiplied"
        );
        assert!((120..=135).contains(&pixel(&large, 120, 40)[3]));
        assert_eq!(
            pixel(&large, 150, 5)[3],
            0,
            "outside the shapes is transparent"
        );
    }

    #[test]
    fn rotation_399_detail_tiles_and_exports_keep_the_same_quarter_turn() {
        let source = Svg::parse_isolated(DRAWING).unwrap();
        for (turns, x, y) in [(0, 60, 20), (1, 20, 60), (2, 20, 20), (3, 20, 20)] {
            let svg = source.with_turns(turns);
            let (w, h) = if turns.is_multiple_of(2) {
                (80, 40)
            } else {
                (40, 80)
            };
            let export = svg.render_exact(w, h, None).unwrap();
            let tile = svg.render_region(2., x - 5, y - 5, 10, 10).unwrap();
            let blue = pixel(&export, x as u32, y as u32);
            assert_eq!(blue, pixel(&tile, 5, 5));
            assert_eq!(blue[2], 255);
            assert!((120..=135).contains(&blue[3]));
        }
    }

    #[test]
    fn huge_scales_are_capped() {
        let svg = Svg::parse_isolated(DRAWING).unwrap();
        let scale = svg.effective_scale(10_000.0);
        assert!(scale < 10_000.0);
        let pixels = f64::from(40.0 * scale) * f64::from(20.0 * scale);
        assert!(pixels <= MAX_RENDER_PIXELS * 1.001);
    }

    #[test]
    fn oversized_svgz_is_refused() {
        use std::io::{Read, Write};
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(DRAWING).unwrap();
        std::io::copy(
            &mut std::io::repeat(b' ').take(32 * 1024 * 1024),
            &mut encoder,
        )
        .unwrap();
        let gzip = encoder.finish().unwrap();
        let result = Svg::parse_isolated(&gzip);
        assert!(matches!(result, Err(DecodeError::TooLarge(_))));
    }

    #[test]
    fn reads_svgz_and_rejects_garbage() {
        use std::io::Write;
        let mut gzip = Vec::new();
        {
            let mut encoder = flate2::write::GzEncoder::new(&mut gzip, flate2::Compression::fast());
            encoder.write_all(DRAWING).unwrap();
        }
        assert_eq!(Svg::parse_isolated(&gzip).unwrap().size(), (40.0, 20.0));
        assert!(Svg::parse_isolated(b"<html>not svg</html>").is_err());
    }

    #[test]
    fn a_large_view_has_the_same_edges_and_transparency_across_strips() {
        let svg = Svg::parse_isolated(
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="4000" height="3000">
            <g fill="red" fill-opacity=".4">
            <rect x="750" width="0.5" height="3000"/>
            <rect x="801.5" width="1240" height="3000"/>
            </g></svg>"#,
        )
        .unwrap();
        let (width, height) = (5120, 2880);
        let checks = std::sync::atomic::AtomicUsize::new(0);
        let cancelled = svg.render_viewport_while(2., 1000, 800, width, height, || {
            checks.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 2
        });
        assert!(
            cancelled.is_err(),
            "a superseded viewport must not reach the renderer"
        );
        let view = svg.render_viewport(2., 1000, 800, width, height).unwrap();

        let reference = svg.render_region(2., 1000, 800, width, 1).unwrap();
        assert_eq!(view.pixels.len(), width as usize * height as usize * 4);
        assert_eq!(&reference.pixels[500 * 4..501 * 4], &[255, 0, 0, 102]);
        assert_eq!(&reference.pixels[501 * 4..502 * 4], &[0, 0, 0, 0]);
        assert!(
            view.pixels
                .chunks_exact(width as usize * 4)
                .all(|row| row == reference.pixels)
        );
        assert!(svg.render_viewport(2., 0, 0, u32::MAX, u32::MAX).is_err());
    }

    /// Strips are drawn on several cores, but where one ends and the next
    /// begins, and so every pixel, is as when they were drawn in turn.
    #[test]
    fn strips_drawn_together_join_in_order() {
        let svg = Svg::parse_isolated(
            br##"<svg xmlns="http://www.w3.org/2000/svg" width="1400" height="1500">
            <defs><linearGradient id="g" x2="1" y2="1"><stop stop-color="#e33"/><stop offset="1" stop-color="#36f" stop-opacity=".3"/></linearGradient>
            <filter id="b"><feGaussianBlur stdDeviation="4"/></filter></defs>
            <path d="M0 0L1400 700L200 1500Z" fill="url(#g)"/>
            <circle cx="700" cy="750" r="500" fill="none" stroke="#063" stroke-width="7" filter="url(#b)"/>
            </svg>"##,
        )
        .unwrap();
        let (width, height) = (2800u32, 3000u32);
        let view = svg.render_viewport(2., 0, 0, width, height).unwrap();
        // The strips' own size and overlap, drawn one after another.
        let rows = 3 * 1024 * 1024 / width - 128;
        let mut expected = Vec::new();
        for first in (0..height).step_by(rows as usize) {
            let top = first.saturating_sub(64);
            let end = (first + rows).min(height);
            let bottom = (end + 64).min(height);
            let strip = svg
                .render_region(2., 0, top as i32, width, bottom - top)
                .unwrap();
            let row = width as usize * 4;
            expected.extend_from_slice(
                &strip.pixels[(first - top) as usize * row..(end - top) as usize * row],
            );
        }
        assert!(view.pixels == expected);
    }

    #[test]
    fn render_region_matches_full_render_pixels_at_high_zoom() {
        let svg = Svg::parse_isolated(DRAWING).unwrap();
        let full = svg.render(8.0).unwrap();
        let region = svg.render_region(8.0, 120, 40, 80, 60).unwrap();
        assert_eq!((region.width, region.height), (80, 60));
        for y in 0..60u32 {
            for x in 0..80u32 {
                assert_eq!(
                    pixel(&region, x, y),
                    pixel(&full, x + 120, y + 40),
                    "mismatch at ({x}, {y})"
                );
            }
        }
    }

    #[test]
    fn render_exact_centers_without_stretching_and_applies_matte() {
        let svg = Svg::parse_isolated(DRAWING).unwrap();
        let frame = svg.render_exact(100, 100, Some([0, 0, 0])).unwrap();
        assert_eq!((frame.width, frame.height), (100, 100));
        // Top padding row above centered 100x50 drawing is pure black matte.
        assert_eq!(pixel(&frame, 50, 5), [0, 0, 0, 255]);
        // Left half of centered drawing is red.
        assert_eq!(pixel(&frame, 20, 50), [255, 0, 0, 255]);
    }

    #[test]
    fn ink_tells_white_icons_from_black_ones() {
        let white = Svg::parse_isolated(
            br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"><rect x="4" y="4" width="16" height="16" fill="#ffffff"/></svg>"##,
        )
        .unwrap();
        let black = Svg::parse_isolated(
            br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"><rect x="4" y="4" width="16" height="16" fill="#111111"/></svg>"##,
        )
        .unwrap();
        assert!(white.ink().unwrap().luminance > 0.9);
        assert!(black.ink().unwrap().luminance < 0.15);
    }

    #[test]
    fn parse_generated_rejects_foreign_object() {
        let bad = br##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20"><foreignObject width="20" height="20"><div>hi</div></foreignObject></svg>"##;
        assert!(Svg::parse_generated(bad).is_err());
    }
}
