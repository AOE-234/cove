//! A black or white sample alone cannot identify a photograph. Record
//! original-color regions from the same immutable list that draws the page.
use super::*;
use crate::annotation::Rgb;
use crate::engine::OriginalColorArea;

/// Keep the original on very complex pages instead of building an unbounded
/// mask. Only these rectangles, never an extra bitmap, live with the list.
const MAX_AREAS: usize = 512;

enum PaintKind {
    Original,
    Highlight,
    // Only a backdrop if later paint uses it as one.
    DarkInk,
}

pub(crate) fn areas(list: &DisplayList, bounds: Rect) -> Option<Vec<OriginalColorArea>> {
    let areas = Rc::new(RefCell::new(Vec::new()));
    {
        let device = Device::from_native(WatchPaper {
            areas: Rc::clone(&areas),
            bounds,
            clips: Vec::new(),
            multiply: Vec::new(),
            dark_ink: 0,
            sampled: false,
            runs: 0,
            stamps: 0,
        })
        .ok()?;
        list.run(&device, &Matrix::IDENTITY, Rect::INF).ok()?;
    }
    let regions = Rc::try_unwrap(areas).ok()?.into_inner();
    if regions.len() > MAX_AREAS {
        return None;
    }
    Some(
        regions
            .into_iter()
            .filter(|(_, kind)| !matches!(kind, PaintKind::DarkInk))
            .map(|(rect, kind)| OriginalColorArea {
                rect: crate::geometry::Rect::new(
                    rect.x0 - bounds.x0,
                    rect.y0 - bounds.y0,
                    rect.x1 - bounds.x0,
                    rect.y1 - bounds.y0,
                ),
                highlight: matches!(kind, PaintKind::Highlight),
            })
            .collect(),
    )
}

struct WatchPaper {
    areas: Rc<RefCell<Vec<(Rect, PaintKind)>>>,
    bounds: Rect,
    clips: Vec<Rect>,
    multiply: Vec<bool>,
    // Number of undecided rectangles. Skip text processing on ordinary pages.
    dark_ink: usize,
    sampled: bool,
    runs: usize,
    stamps: usize,
}

impl WatchPaper {
    fn clip(&self) -> Rect {
        self.clips.last().copied().unwrap_or(self.bounds)
    }

    fn push_clip(&mut self, scissor: Rect) {
        self.clips.push(self.clip().intersect(&scissor));
    }

    fn keep(&mut self, rect: Rect, kind: PaintKind) {
        let mut areas = self.areas.borrow_mut();
        let clipped = rect.intersect(&self.clip());
        if areas.len() <= MAX_AREAS && !clipped.is_empty() {
            self.dark_ink += usize::from(matches!(kind, PaintKind::DarkInk));
            areas.push((clipped, kind));
            if areas.len() > MAX_AREAS {
                self.dark_ink = 0; // The whole page will keep its original colors.
            }
        }
    }

    // A caption or inset drawing makes a dark fill a panel. A crossing
    // grid line or an adjacent axis label does not. Decide once for all
    // tiles, even those showing just the solid part of the panel.
    fn backdrop(&mut self, ink: Bounds) {
        if self.dark_ink == 0 || self.runs > 1 {
            return;
        }
        let ink = ink.intersect(Bounds::from_rect(self.clip()));
        if ink.x0 > ink.x1 || ink.y0 > ink.y1 {
            return;
        }
        for (rect, kind) in self.areas.borrow_mut().iter_mut() {
            if matches!(kind, PaintKind::DarkInk)
                && ink.x0 > rect.x0
                && ink.x1 < rect.x1
                && ink.y0 > rect.y0
                && ink.y1 < rect.y1
            {
                *kind = PaintKind::Original;
                self.dark_ink -= 1;
            }
        }
    }
}

impl NativeDevice for WatchPaper {
    // The display list supplies the bounding box of each clip. Without
    // this a small gradient key or cropped photo can protect a whole page.
    fn clip_path(&mut self, _: &Path, _: bool, _: Matrix, scissor: Rect) {
        self.push_clip(scissor);
    }

    fn clip_stroke_path(&mut self, _: &Path, _: &StrokeState, _: Matrix, scissor: Rect) {
        self.push_clip(scissor);
    }

    fn clip_text(&mut self, _: &Text, _: Matrix, scissor: Rect) {
        self.push_clip(scissor);
    }

    fn clip_stroke_text(&mut self, _: &Text, _: &StrokeState, _: Matrix, scissor: Rect) {
        self.push_clip(scissor);
    }

    fn clip_image_mask(&mut self, _: &Image, _: Matrix, scissor: Rect) {
        self.push_clip(scissor);
    }

    fn end_mask(&mut self, _: &mupdf::Function) {
        self.push_clip(Rect::INF);
    }

    fn pop_clip(&mut self) {
        self.clips.pop();
    }

    fn set_default_colorspaces(&mut self, _: &DefaultColorspaces) {
        // As for the visibility check, one run for the page and then one
        // per annotation. Restrict the ink exception to annotation images.
        self.runs += 1;
    }

    fn fill_image(&mut self, image: &Image, matrix: Matrix, alpha: f32, params: ColorParams) {
        if alpha <= TRANSPARENT {
            return;
        }
        let rect = Rect::new(0., 0., 1., 1.).transform(&matrix);
        // At most one small sample of a page-sized grayscale image. Sample
        // the source, so a new annotation cannot flip a page's classification.
        if !self.sampled
            && alpha >= OPAQUE
            && image.n() == 1
            && rect.intersect(&self.clip()) == self.bounds
            && image.width().min(image.height()) >= 300
            && image.mask().is_none()
        {
            self.sampled = true;
            if printed_scan(image, params).unwrap_or(false) {
                return;
            }
        }
        if self.runs > 1
            && self.stamps < 16
            && let Some(mask) = image.mask()
        {
            self.stamps += 1;
            if transparent_ink(image, &mask, params).unwrap_or(false) {
                return;
            }
        }
        self.keep(rect, PaintKind::Original);
    }

    fn fill_image_mask(
        &mut self,
        _: &Image,
        matrix: Matrix,
        _: &Colorspace,
        _: &[f32],
        alpha: f32,
        _: ColorParams,
    ) {
        if alpha > TRANSPARENT {
            self.keep(
                Rect::new(0., 0., 1., 1.).transform(&matrix),
                PaintKind::Original,
            );
        }
    }

    fn fill_shade(&mut self, _: &Shade, _: Matrix, alpha: f32, _: ColorParams) {
        if alpha > TRANSPARENT {
            self.keep(Rect::INF, PaintKind::Original);
        }
    }

    fn fill_path(
        &mut self,
        path: &Path,
        even_odd: bool,
        matrix: Matrix,
        space: &Colorspace,
        color: &[f32],
        alpha: f32,
        params: ColorParams,
    ) {
        if alpha <= TRANSPARENT {
            return;
        }
        let Some((outline, bounds)) = shape(path, matrix, even_odd) else {
            return;
        };
        let highlight = self.multiply.last() == Some(&true);
        if !highlight {
            self.backdrop(bounds);
        }
        let rect = Rect::new(bounds.x0, bounds.y0, bounds.x1, bounds.y1);
        if (highlight
            || matches!(outline, Shape::Rect(_)) && rect.width() >= 6. && rect.height() >= 6.)
            && let Some([r, g, b]) = rgb(space, color, params)
        {
            let high = r.max(g).max(b);
            let chroma = high - r.min(g).min(b);
            // A high blue channel can still be nearly black. The brighter
            // paper has luminance 0.02015, so a bar needs 0.16046 for 3:1.
            // Decide once per fill, never per pixel or on the original PDF.
            let dark = high < 0.48
                || (chroma > 0.12 && Rgb::new(r, g, b).luminance() < 0.161);
            if highlight {
                self.keep(rect, PaintKind::Highlight);
            } else if alpha >= OPAQUE
                && dark
                && self.runs <= 1
                && rect.intersect(&self.clip()) != self.bounds
            {
                // Treat dark bars like dark strokes, including colored ink.
                // Keep the original paint for panels, pages and annotations.
                self.keep(rect, PaintKind::DarkInk);
            } else if dark || chroma > 0.12 {
                self.keep(rect, PaintKind::Original);
            }
        }
    }

    fn fill_text(
        &mut self,
        text: &Text,
        matrix: Matrix,
        _: &Colorspace,
        _: &[f32],
        alpha: f32,
        _: ColorParams,
    ) {
        if self.dark_ink == 0 || self.runs > 1 || alpha <= TRANSPARENT {
            return;
        }
        // Use the actual letter positions. The default stroke expands a
        // text box beyond the edge even for an ordinary inset caption.
        for span in text.spans() {
            let origins = span
                .items()
                .map(|item| matrix.transform_xy(item.x(), item.y()));
            if let Some(ink) = Bounds::of_points(origins) {
                self.backdrop(ink);
            }
        }
    }

    fn begin_group(&mut self, _: Rect, _: &Colorspace, _: bool, _: bool, blend: BlendMode, _: f32) {
        // Highlight annotations multiply their color into black type. Keep
        // the type and highlight together so neither loses its contrast.
        self.multiply
            .push(blend == BlendMode::Multiply || self.multiply.last() == Some(&true));
    }

    fn end_group(&mut self) {
        self.multiply.pop();
    }
}

/// Drawn and typed signatures are ink on transparency. Protecting their
/// whole rectangle as a picture would leave a bright white box. Require
/// sparse coverage and a single ink color, preserving photos and loupes.
fn transparent_ink(image: &Image, mask: &Image, params: ColorParams) -> Result<bool, mupdf::Error> {
    let mut sample = mupdf::Pixmap::new_with_w_h(&Colorspace::device_rgb(), 96, 48, true)?;
    sample.clear()?;
    let matrix = Matrix::new_scale(96., 48.);
    {
        let device = Device::from_pixmap(&sample)?;
        device.clip_image_mask(mask, &matrix)?;
        device.fill_image(image, &matrix, 1., params)?;
        device.pop_clip()?;
    }
    let mut coverage = 0;
    let mut solid = 0;
    let mut low = [255; 3];
    let mut high = [0; 3];
    for &[r, g, b, a] in sample.samples().as_chunks::<4>().0 {
        coverage += usize::from(a);
        if a >= 128 {
            solid += 1;
            for (i, channel) in [r, g, b].into_iter().enumerate() {
                let ink = u16::from(channel) * 255 / u16::from(a);
                low[i] = low[i].min(ink);
                high[i] = high[i].max(ink);
                if high[i] - low[i] > 40 {
                    return Ok(false);
                }
            }
        }
    }
    Ok(solid >= 4 && coverage < 96 * 48 * 90)
}

/// Be conservative about scans. Require many separated lines of short
/// strokes, mostly clean white paper, no solid photograph or tonal region,
/// and no color. MuPDF scales the image directly into this temporary sample.
fn printed_scan(image: &Image, params: ColorParams) -> Result<bool, mupdf::Error> {
    const SIDE: usize = 384;
    let mut sample =
        mupdf::Pixmap::new_with_w_h(&Colorspace::device_rgb(), SIDE as i32, SIDE as i32, false)?;
    sample.clear_with(255)?;
    let matrix = Matrix::new_scale(SIDE as f32, SIDE as f32);
    Device::from_pixmap(&sample)?.fill_image(image, &matrix, 1., params)?;
    let mut white = 0;
    let mut lines = 0;
    let mut in_line = false;
    for row in sample.samples().as_chunks::<{ SIDE * 3 }>().0 {
        let mut strokes = 0;
        let mut run = 0;
        for &[r, g, b] in row.as_chunks::<3>().0 {
            if r.max(g).max(b) - r.min(g).min(b) > 4 {
                return Ok(false);
            }
            white += usize::from(g > 242);
            if g < 200 {
                strokes += usize::from(run == 0);
                run += 1;
                if run > 18 {
                    return Ok(false);
                }
            } else {
                run = 0;
            }
        }
        if strokes >= 10 && !in_line {
            lines += 1;
            in_line = true;
        } else if strokes == 0 {
            in_line = false;
        }
    }
    Ok(lines >= 8 && white * 100 >= SIDE * SIDE * 85)
}
