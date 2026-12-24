//! Which letters on a page a reader can actually see.
//!
//! A PDF can hold text nobody sees. Chrome, printing a web page, writes a
//! table's repeated heading at the top of a page and then paints the page's
//! own white background over it; other makers leave text outside the area
//! they show, draw it fully transparent, or draw it in the colour of what
//! lies under it. MuPDF's text extraction keeps all of it, so Find used to
//! highlight words in blank space.
//!
//! [`Visibility::of`] replays the page's drawing once and notes, for every
//! letter drawn, what happened to it: painted over later by solid page
//! content, clipped away, drawn transparent, or drawn in the colour already
//! beneath it. [`Visibility::hides`] then answers for each extracted
//! letter. It errs towards keeping text: anything it cannot be sure of
//! (pictures, see-through or blended paint, odd clipping shapes) leaves
//! the letter visible. Annotations (highlights, notes, form fields) never
//! hide page text, and text under a scanned picture stays findable.

use std::collections::HashMap;

pub(crate) mod paper;

use mupdf::device::DefaultColorspaces;
use mupdf::path::PathWalker;
use mupdf::{
    BlendMode, ColorParams, Colorspace, Device, DisplayList, Image, Matrix, NativeDevice, Path,
    Rect, Shade, StrokeState, Text,
};

/// Paint at or above this opacity covers what is under it.
const OPAQUE: f32 = 0.999;
/// Text at or below this opacity cannot be seen.
const TRANSPARENT: f32 = 0.02;
/// Colours this close in every channel (0 to 1) look the same.
const SAME_COLOUR: f32 = 0.02;
/// Pages busier than this are left as they are, to keep Find quick.
const MOST_PAINTS: usize = 150_000;
const MOST_GLYPHS: usize = 200_000;
/// Side of the squares paints are filed in, in points.
const CELL: f32 = 24.0;
const MAX_CELLS_PER_SHAPE: i64 = 4_096;
const MAX_GRID_ENTRIES: i64 = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Bounds {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

impl Bounds {
    const ALL: Bounds = Bounds {
        x0: f32::NEG_INFINITY,
        y0: f32::NEG_INFINITY,
        x1: f32::INFINITY,
        y1: f32::INFINITY,
    };

    fn of_points(points: impl IntoIterator<Item = (f32, f32)>) -> Option<Bounds> {
        let mut bounds: Option<Bounds> = None;
        for (x, y) in points {
            if !x.is_finite() || !y.is_finite() {
                continue;
            }
            bounds = Some(match bounds {
                None => Bounds {
                    x0: x,
                    y0: y,
                    x1: x,
                    y1: y,
                },
                Some(b) => Bounds {
                    x0: b.x0.min(x),
                    y0: b.y0.min(y),
                    x1: b.x1.max(x),
                    y1: b.y1.max(y),
                },
            });
        }
        bounds
    }

    fn from_rect(rect: Rect) -> Bounds {
        Bounds {
            x0: rect.x0,
            y0: rect.y0,
            x1: rect.x1,
            y1: rect.y1,
        }
    }

    fn intersect(self, other: Bounds) -> Bounds {
        Bounds {
            x0: self.x0.max(other.x0),
            y0: self.y0.max(other.y0),
            x1: self.x1.min(other.x1),
            y1: self.y1.min(other.y1),
        }
    }

    fn overlaps(self, other: Bounds) -> bool {
        self.x0 <= other.x1 && other.x0 <= self.x1 && self.y0 <= other.y1 && other.y0 <= self.y1
    }

    fn holds(self, (x, y): (f32, f32)) -> bool {
        const SLACK: f32 = 0.01;
        x >= self.x0 - SLACK && x <= self.x1 + SLACK && y >= self.y0 - SLACK && y <= self.y1 + SLACK
    }
}

/// The area a solid paint fills.
#[derive(Debug, Clone)]
enum Shape {
    Rect(Bounds),
    /// Closed outlines, curves flattened, filled by the even-odd rule or
    /// by nonzero winding.
    Outline {
        rings: Vec<Vec<(f32, f32)>>,
        even_odd: bool,
    },
}

impl Shape {
    fn holds_point(&self, point: (f32, f32)) -> bool {
        match self {
            Shape::Rect(bounds) => bounds.holds(point),
            Shape::Outline { rings, even_odd } => {
                let winding = winding(rings, point);
                if *even_odd {
                    winding % 2 != 0
                } else {
                    winding != 0
                }
            }
        }
    }

    /// Whether the convex area with these corners lies wholly inside.
    fn holds(&self, corners: &[(f32, f32); 4]) -> bool {
        let center = (
            corners.iter().map(|p| p.0).sum::<f32>() / 4.0,
            corners.iter().map(|p| p.1).sum::<f32>() / 4.0,
        );
        if !corners.iter().all(|corner| self.holds_point(*corner)) || !self.holds_point(center) {
            return false;
        }
        match self {
            Shape::Rect(_) => true,
            Shape::Outline { rings, .. } => {
                // No edge of the outline may cut through the area.
                let sides = [
                    (corners[0], corners[1]),
                    (corners[1], corners[3]),
                    (corners[3], corners[2]),
                    (corners[2], corners[0]),
                ];
                !rings.iter().any(|ring| {
                    ring_edges(ring).any(|edge| sides.iter().any(|side| crosses(*side, edge)))
                })
            }
        }
    }
}

fn ring_edges(ring: &[(f32, f32)]) -> impl Iterator<Item = ((f32, f32), (f32, f32))> + '_ {
    (0..ring.len()).map(move |index| (ring[index], ring[(index + 1) % ring.len()]))
}

/// Winding number of the rings around `point`.
fn winding(rings: &[Vec<(f32, f32)>], (x, y): (f32, f32)) -> i32 {
    let mut winding = 0;
    for ring in rings {
        for (a, b) in ring_edges(ring) {
            if a.1 <= y {
                if b.1 > y && side(a, b, (x, y)) > 0.0 {
                    winding += 1;
                }
            } else if b.1 <= y && side(a, b, (x, y)) < 0.0 {
                winding -= 1;
            }
        }
    }
    winding
}

fn side(a: (f32, f32), b: (f32, f32), p: (f32, f32)) -> f32 {
    (b.0 - a.0) * (p.1 - a.1) - (p.0 - a.0) * (b.1 - a.1)
}

/// Whether two segments cross at a point inside both.
fn crosses((a, b): ((f32, f32), (f32, f32)), (c, d): ((f32, f32), (f32, f32))) -> bool {
    let (d1, d2) = (side(c, d, a), side(c, d, b));
    let (d3, d4) = (side(a, b, c), side(a, b, d));
    ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
}

/// Flattens a path into closed rings in page space.
struct Flatten {
    matrix: Matrix,
    rings: Vec<Vec<(f32, f32)>>,
    current: Vec<(f32, f32)>,
    last: (f32, f32),
    points: usize,
}

impl Flatten {
    const MOST_POINTS: usize = 4_000;

    fn new(matrix: Matrix) -> Self {
        Flatten {
            matrix,
            rings: Vec::new(),
            current: Vec::new(),
            last: (0.0, 0.0),
            points: 0,
        }
    }

    fn push(&mut self, x: f32, y: f32) {
        self.last = (x, y);
        self.points += 1;
        if self.points <= Self::MOST_POINTS {
            self.current.push(self.matrix.transform_xy(x, y));
        }
    }

    fn end_ring(&mut self) {
        let ring = std::mem::take(&mut self.current);
        if ring.len() >= 3 {
            self.rings.push(ring);
        }
    }

    fn finish(mut self) -> Option<Vec<Vec<(f32, f32)>>> {
        self.end_ring();
        (self.points <= Self::MOST_POINTS).then_some(self.rings)
    }
}

impl PathWalker for Flatten {
    fn move_to(&mut self, x: f32, y: f32) {
        self.end_ring();
        self.push(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.push(x, y);
    }

    fn curve_to(&mut self, cx1: f32, cy1: f32, cx2: f32, cy2: f32, ex: f32, ey: f32) {
        let (sx, sy) = self.last;
        const STEPS: usize = 8;
        for step in 1..=STEPS {
            let t = step as f32 / STEPS as f32;
            let u = 1.0 - t;
            let x = u * u * u * sx + 3.0 * u * u * t * cx1 + 3.0 * u * t * t * cx2 + t * t * t * ex;
            let y = u * u * u * sy + 3.0 * u * u * t * cy1 + 3.0 * u * t * t * cy2 + t * t * t * ey;
            self.push(x, y);
        }
    }

    fn close(&mut self) {
        self.end_ring();
    }
}

/// The outline of `path` drawn with `matrix`, as a rectangle when it is one.
fn shape(path: &Path, matrix: Matrix, even_odd: bool) -> Option<(Shape, Bounds)> {
    let mut flatten = Flatten::new(matrix);
    path.walk(&mut flatten).ok()?;
    let mut rings = flatten.finish()?;
    for ring in &mut rings {
        if ring.len() > 1 && ring.first() == ring.last() {
            ring.pop();
        }
    }
    rings.retain(|ring| ring.len() >= 3);
    let bounds = Bounds::of_points(rings.iter().flatten().copied())?;
    if let [ring] = rings.as_slice()
        && ring.len() == 4
        && ring.iter().all(|&(x, y)| {
            ((x - bounds.x0).abs() < 0.01 || (x - bounds.x1).abs() < 0.01)
                && ((y - bounds.y0).abs() < 0.01 || (y - bounds.y1).abs() < 0.01)
        })
    {
        return Some((Shape::Rect(bounds), bounds));
    }
    Some((Shape::Outline { rings, even_odd }, bounds))
}

/// The area of an image or picture mask drawn with `matrix`.
fn unit_square(matrix: Matrix) -> Bounds {
    Bounds::of_points(
        [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].map(|(x, y)| matrix.transform_xy(x, y)),
    )
    .unwrap_or(Bounds::ALL)
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Filled,
    Stroked,
    /// Drawn invisibly on purpose (render mode 3), as recognised text over
    /// a scan is: findable, because the scan shows it.
    Invisible,
    /// Used as a clipping shape for what is painted next.
    Clipping,
}

#[derive(Debug, Clone)]
struct Glyph {
    origin: (f32, f32),
    /// Roughly where the letter is, worked out from its font size, a
    /// little larger than the letter itself.
    area: [(f32, f32); 4],
    seq: u32,
    kind: Kind,
    alpha: f32,
    rgb: Option<[f32; 3]>,
    clip: Bounds,
    /// Drawn by the page itself at full strength, so what is beneath it is
    /// known.
    plain: bool,
    /// Part of a soft mask's definition, never shown.
    in_mask: bool,
}

#[derive(Debug, Clone)]
struct Paint {
    seq: u32,
    bounds: Bounds,
    /// Solid, opaque page paint: the area it hides and its colour.
    cover: Option<(Shape, [f32; 3])>,
}

#[derive(Clone, Copy)]
struct Group {
    alpha: f32,
    plain: bool,
}

#[derive(Clone, Copy)]
struct Clip {
    bounds: Bounds,
    /// Every clip in force is an exact rectangle.
    exact: bool,
}

#[derive(Default)]
struct Recorder {
    seq: u32,
    /// How many times drawing began: once for the page, then once for each
    /// annotation.
    runs: u32,
    groups: Vec<Group>,
    clips: Vec<Clip>,
    /// Soft-mask definitions open, and the area each will clip to.
    masks: Vec<Bounds>,
    tiles: u32,
    glyphs: Vec<Glyph>,
    paints: Vec<Paint>,
    overflow: bool,
}

impl Recorder {
    fn next(&mut self) -> u32 {
        self.seq += 1;
        self.seq
    }

    fn group(&self) -> Group {
        self.groups.last().copied().unwrap_or(Group {
            alpha: 1.0,
            plain: true,
        })
    }

    fn clip(&self) -> Clip {
        self.clips.last().copied().unwrap_or(Clip {
            bounds: Bounds::ALL,
            exact: true,
        })
    }

    fn page_content(&self) -> bool {
        self.runs <= 1 && self.tiles == 0 && self.masks.is_empty()
    }

    fn push_clip(&mut self, bounds: Bounds, exact: bool) {
        let parent = self.clip();
        self.clips.push(Clip {
            bounds: parent.bounds.intersect(bounds),
            exact: parent.exact && exact,
        });
    }

    fn glyphs(
        &mut self,
        text: &Text,
        matrix: Matrix,
        kind: Kind,
        alpha: f32,
        rgb: Option<[f32; 3]>,
    ) {
        if self.overflow {
            return;
        }
        let seq = self.next();
        let group = self.group();
        let clip = self.clip().bounds;
        let plain = group.plain && self.page_content();
        let in_mask = !self.masks.is_empty();
        let alpha = alpha * group.alpha;
        // Letters that show leave ink, which can show the words of an
        // invisible text layer drawn over them.
        let inked = matches!(kind, Kind::Filled | Kind::Stroked) && alpha > TRANSPARENT && !in_mask;
        for span in text.spans() {
            let trm = span.trm();
            for at in span.origins() {
                let origin = matrix.transform_xy(at.x, at.y);
                let corner = |u: f32, v: f32| {
                    let (x, y) = (u * trm.a + v * trm.c, u * trm.b + v * trm.d);
                    (
                        origin.0 + x * matrix.a + y * matrix.c,
                        origin.1 + x * matrix.b + y * matrix.d,
                    )
                };
                self.glyphs.push(Glyph {
                    origin,
                    area: [
                        corner(-0.1, -0.3),
                        corner(0.7, -0.3),
                        corner(-0.1, 0.9),
                        corner(0.7, 0.9),
                    ],
                    seq,
                    kind,
                    alpha,
                    rgb,
                    clip,
                    plain,
                    in_mask,
                });
                if inked
                    && let Some(bounds) = Bounds::of_points([
                        corner(0.0, -0.2),
                        corner(0.6, -0.2),
                        corner(0.0, 0.8),
                        corner(0.6, 0.8),
                    ])
                {
                    self.paint_at(seq, bounds, None);
                }
            }
        }
        if self.glyphs.len() > MOST_GLYPHS {
            self.overflow = true;
        }
    }

    fn paint(&mut self, bounds: Bounds, cover: Option<(Shape, [f32; 3])>) {
        if self.overflow || !self.masks.is_empty() {
            return;
        }
        let seq = self.next();
        self.paint_at(seq, bounds, cover);
    }

    fn paint_at(&mut self, seq: u32, bounds: Bounds, cover: Option<(Shape, [f32; 3])>) {
        let clip = self.clip();
        let bounds = bounds.intersect(clip.bounds);
        if bounds.x0 > bounds.x1 || bounds.y0 > bounds.y1 {
            return;
        }
        // Only an exactly known clip lets the cover's area be trusted.
        let cover = cover.filter(|_| clip.exact).map(|(shape, rgb)| {
            let shape = match shape {
                Shape::Rect(rect) => Shape::Rect(rect.intersect(clip.bounds)),
                outline => outline,
            };
            (shape, rgb)
        });
        self.paints.push(Paint { seq, bounds, cover });
        if self.paints.len() > MOST_PAINTS {
            self.overflow = true;
        }
    }
}

fn rgb(colorspace: &Colorspace, color: &[f32], params: ColorParams) -> Option<[f32; 3]> {
    if color.len() < colorspace.n() as usize {
        return None;
    }
    colorspace.to_rgb(color, params).ok()
}

impl NativeDevice for Recorder {
    fn fill_path(
        &mut self,
        path: &Path,
        even_odd: bool,
        matrix: Matrix,
        colorspace: &Colorspace,
        color: &[f32],
        alpha: f32,
        params: ColorParams,
    ) {
        let solid =
            alpha * self.group().alpha >= OPAQUE && self.group().plain && self.page_content();
        let Some((outline, bounds)) = shape(path, matrix.clone(), even_odd) else {
            // Too detailed to follow: it covers nothing for certain.
            if let Ok(rect) = path.bounds(None, &matrix) {
                self.paint(Bounds::from_rect(rect), None);
            }
            return;
        };
        let cover = solid
            .then(|| rgb(colorspace, color, params))
            .flatten()
            .map(|rgb| (outline, rgb));
        self.paint(bounds, cover);
    }

    fn stroke_path(
        &mut self,
        path: &Path,
        stroke: &StrokeState,
        matrix: Matrix,
        _: &Colorspace,
        _: &[f32],
        _: f32,
        _: ColorParams,
    ) {
        if let Ok(rect) = path.bounds(Some(stroke), &matrix) {
            self.paint(Bounds::from_rect(rect), None);
        }
    }

    fn clip_path(&mut self, path: &Path, even_odd: bool, matrix: Matrix, scissor: Rect) {
        match shape(path, matrix.clone(), even_odd) {
            Some((Shape::Rect(bounds), _)) => self.push_clip(bounds, true),
            Some((_, bounds)) => self.push_clip(bounds, false),
            None => self.push_clip(Bounds::from_rect(scissor), false),
        }
    }

    fn clip_stroke_path(
        &mut self,
        path: &Path,
        stroke: &StrokeState,
        matrix: Matrix,
        scissor: Rect,
    ) {
        let bounds = path
            .bounds(Some(stroke), &matrix)
            .map(Bounds::from_rect)
            .unwrap_or(Bounds::from_rect(scissor));
        self.push_clip(bounds, false);
    }

    fn fill_text(
        &mut self,
        text: &Text,
        matrix: Matrix,
        colorspace: &Colorspace,
        color: &[f32],
        alpha: f32,
        params: ColorParams,
    ) {
        let rgb = rgb(colorspace, color, params);
        self.glyphs(text, matrix, Kind::Filled, alpha, rgb);
    }

    fn stroke_text(
        &mut self,
        text: &Text,
        _: &StrokeState,
        matrix: Matrix,
        _: &Colorspace,
        _: &[f32],
        alpha: f32,
        _: ColorParams,
    ) {
        self.glyphs(text, matrix, Kind::Stroked, alpha, None);
    }

    fn clip_text(&mut self, text: &Text, matrix: Matrix, scissor: Rect) {
        self.glyphs(text, matrix, Kind::Clipping, 1.0, None);
        self.push_clip(Bounds::from_rect(scissor), false);
    }

    fn clip_stroke_text(&mut self, text: &Text, _: &StrokeState, matrix: Matrix, scissor: Rect) {
        self.glyphs(text, matrix, Kind::Clipping, 1.0, None);
        self.push_clip(Bounds::from_rect(scissor), false);
    }

    fn ignore_text(&mut self, text: &Text, matrix: Matrix) {
        self.glyphs(text, matrix, Kind::Invisible, 1.0, None);
    }

    fn fill_shade(&mut self, _: &Shade, _: Matrix, _: f32, _: ColorParams) {
        // A shading fills whatever the clip allows.
        self.paint(Bounds::ALL, None);
    }

    fn fill_image(&mut self, _: &Image, matrix: Matrix, _: f32, _: ColorParams) {
        // Never a cover: recognised text may sit under its own scan.
        self.paint(unit_square(matrix), None);
    }

    fn fill_image_mask(
        &mut self,
        _: &Image,
        matrix: Matrix,
        _: &Colorspace,
        _: &[f32],
        _: f32,
        _: ColorParams,
    ) {
        self.paint(unit_square(matrix), None);
    }

    fn clip_image_mask(&mut self, _: &Image, matrix: Matrix, _: Rect) {
        self.push_clip(unit_square(matrix), false);
    }

    fn pop_clip(&mut self) {
        self.clips.pop();
    }

    fn begin_mask(&mut self, area: Rect, _: bool, _: &Colorspace, _: &[f32], _: ColorParams) {
        self.masks.push(Bounds::from_rect(area));
    }

    fn end_mask(&mut self, _: &mupdf::Function) {
        let area = self.masks.pop().unwrap_or(Bounds::ALL);
        // The mask now clips what follows, until its pop_clip.
        self.push_clip(area, false);
    }

    fn begin_group(
        &mut self,
        _: Rect,
        _: &Colorspace,
        _: bool,
        _: bool,
        blendmode: BlendMode,
        alpha: f32,
    ) {
        let parent = self.group();
        self.groups.push(Group {
            alpha: parent.alpha * alpha,
            plain: parent.plain && alpha >= OPAQUE && blendmode == BlendMode::NORMAL,
        });
    }

    fn end_group(&mut self) {
        self.groups.pop();
    }

    fn begin_tile(&mut self, _: Rect, _: Rect, _: f32, _: f32, _: Matrix) {
        self.tiles += 1;
    }

    fn end_tile(&mut self) {
        self.tiles = self.tiles.saturating_sub(1);
    }

    fn set_default_colorspaces(&mut self, _: &DefaultColorspaces) {
        self.runs += 1;
    }
}

/// What [`Visibility::of`] learned about one page.
pub(crate) struct Visibility {
    glyphs: Vec<Glyph>,
    /// Glyph indices by their origin, rounded to half points.
    by_origin: HashMap<(i32, i32), Vec<usize>>,
    paints: Vec<Paint>,
    cells: HashMap<(i32, i32), Vec<usize>>,
    /// The page is drawn on white paper, not on nothing.
    on_paper: bool,
    /// Runs of invisible text (by drawing step) lying wholly over blank
    /// space, with nothing drawn there to show their words.
    blank_runs: std::collections::HashSet<u32>,
}

fn origin_key((x, y): (f32, f32)) -> (i32, i32) {
    ((x * 2.0).round() as i32, (y * 2.0).round() as i32)
}

fn cell_range(bounds: Bounds, page: Bounds) -> Option<(i32, i32, i32, i32)> {
    let clipped = bounds.intersect(page);
    if clipped.x0 > clipped.x1 || clipped.y0 > clipped.y1 {
        return None;
    }
    Some((
        (clipped.x0 / CELL).floor() as i32,
        (clipped.y0 / CELL).floor() as i32,
        (clipped.x1 / CELL).floor() as i32,
        (clipped.y1 / CELL).floor() as i32,
    ))
}

fn cell_count((x0, y0, x1, y1): (i32, i32, i32, i32)) -> i64 {
    let width = i64::from(x1) - i64::from(x0) + 1;
    let height = i64::from(y1) - i64::from(y0) + 1;
    width.saturating_mul(height)
}

impl Visibility {
    /// Replays `list` to learn what can be seen. `None` keeps every letter
    /// when the page needs no filtering or cannot be checked reliably.
    pub(crate) fn of(list: &DisplayList, on_paper: bool) -> Option<Visibility> {
        let recorder = list.replay(Recorder::default(), &Matrix::IDENTITY).ok()?;
        if recorder.overflow {
            return None;
        }
        // Ordinary dark text on plain paper: nothing can cover a letter
        // or match its background. Avoid indexing every glyph and paint.
        // Keep the full check for clips, masks, OCR and pale ink.
        if recorder.paints.iter().all(|paint| paint.cover.is_none())
            && recorder.glyphs.iter().all(|g| {
                g.kind == Kind::Filled
                    && g.plain
                    && !g.in_mask
                    && !g.invisible()
                    && g.clip == Bounds::ALL
                    && g.rgb.is_some_and(|rgb| !same_colour(rgb, [1.0; 3]))
            })
        {
            return None;
        }
        let page = Bounds::from_rect(list.bounds());
        let page = Bounds {
            x0: page.x0 - CELL,
            y0: page.y0 - CELL,
            x1: page.x1 + CELL,
            y1: page.y1 + CELL,
        };
        let mut cells: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        let mut remaining = MAX_GRID_ENTRIES;
        for (index, paint) in recorder.paints.iter().enumerate() {
            if let Some(range @ (x0, y0, x1, y1)) = cell_range(paint.bounds, page) {
                // A poster or many overlapping layers can exhaust the grid
                // with very few paints. Never filter text with a partial index.
                let count = cell_count(range);
                if count > MAX_CELLS_PER_SHAPE || count > remaining {
                    return None;
                }
                remaining -= count;
                for x in x0..=x1 {
                    for y in y0..=y1 {
                        cells.entry((x, y)).or_default().push(index);
                    }
                }
            }
        }
        let mut by_origin: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        for (index, glyph) in recorder.glyphs.iter().enumerate() {
            by_origin
                .entry(origin_key(glyph.origin))
                .or_default()
                .push(index);
        }
        let mut visibility = Visibility {
            glyphs: recorder.glyphs,
            by_origin,
            paints: recorder.paints,
            cells,
            on_paper,
            blank_runs: std::collections::HashSet::new(),
        };
        // Recognised text over a scan or handwriting is often placed a
        // little off the ink, so a run counts as blank only when none of
        // its letters has anything drawn under or over it.
        let mut runs: HashMap<u32, bool> = HashMap::new();
        for glyph in visibility.glyphs.iter().filter(|glyph| glyph.invisible()) {
            let blank = !visibility.shown(&glyph.area, glyph.seq);
            *runs.entry(glyph.seq).or_insert(true) &= blank;
        }
        visibility.blank_runs = runs
            .into_iter()
            .filter_map(|(seq, blank)| blank.then_some(seq))
            .collect();
        Some(visibility)
    }

    /// Paint indices near the glyph, possibly repeated across adjacent
    /// cells. The callers need only existence or the last drawing index.
    fn touching(&self, bounds: Bounds, seq: u32) -> impl Iterator<Item = usize> + '_ {
        let cells =
            cell_range(bounds, bounds).filter(|&range| cell_count(range) <= MAX_CELLS_PER_SHAPE);
        cells
            .into_iter()
            .flat_map(|(x0, y0, x1, y1)| {
                (x0..=x1).flat_map(move |x| (y0..=y1).map(move |y| (x, y)))
            })
            .filter_map(|cell| self.cells.get(&cell))
            .flatten()
            .copied()
            .filter(move |&index| {
                let paint = &self.paints[index];
                paint.seq != seq && paint.bounds.overlaps(bounds)
            })
    }

    /// Whether something drawn at `middle` (ink, a picture, letters, the
    /// edge of a shape) can show words there: anything but one solid
    /// colour filling the whole of it.
    fn shown(&self, middle: &[(f32, f32); 4], seq: u32) -> bool {
        Bounds::of_points(*middle).is_some_and(|bounds| {
            self.touching(bounds, seq)
                .any(|index| !fills(&self.paints[index], middle, None))
        })
    }

    /// Whether the letter extracted at `origin`, with outline `quad`, cannot
    /// be seen: every copy of it drawn there is hidden.
    pub(crate) fn hides(&self, origin: mupdf::Point, quad: &mupdf::Quad) -> bool {
        let (x, y) = (origin.x, origin.y);
        let key = origin_key((x, y));
        let mut drawn = false;
        for column in key.0.saturating_sub(1)..=key.0.saturating_add(1) {
            for row in key.1.saturating_sub(1)..=key.1.saturating_add(1) {
                let Some(indices) = self.by_origin.get(&(column, row)) else {
                    continue;
                };
                for &index in indices {
                    let glyph = &self.glyphs[index];
                    if (glyph.origin.0 - x).abs() > 0.3 || (glyph.origin.1 - y).abs() > 0.3 {
                        continue;
                    }
                    drawn = true;
                    if !self.glyph_hidden(glyph, quad) {
                        return false;
                    }
                }
            }
        }
        drawn
    }

    fn glyph_hidden(&self, glyph: &Glyph, quad: &mupdf::Quad) -> bool {
        if glyph.in_mask {
            return true;
        }
        // The letter's middle, away from its edges and neighbours.
        let at = |u: f32, v: f32| {
            let top = (
                quad.ul.x + (quad.ur.x - quad.ul.x) * u,
                quad.ul.y + (quad.ur.y - quad.ul.y) * u,
            );
            let bottom = (
                quad.ll.x + (quad.lr.x - quad.ll.x) * u,
                quad.ll.y + (quad.lr.y - quad.ll.y) * u,
            );
            (
                top.0 + (bottom.0 - top.0) * v,
                top.1 + (bottom.1 - top.1) * v,
            )
        };
        let core = [at(0.2, 0.3), at(0.8, 0.3), at(0.2, 0.75), at(0.8, 0.75)];
        let Some(bounds) = Bounds::of_points(core) else {
            return false;
        };
        if !bounds.overlaps(glyph.clip) {
            return true;
        }
        // Invisible on purpose: findable where something drawn (a scan,
        // handwriting, letters) shows its words, before or after it. Paint
        // over it never hides it: scanners often write the recognised words
        // first, then the white page and the scanned picture on top.
        if glyph.invisible() {
            return self.blank_runs.contains(&glyph.seq);
        }
        let mut below = None;
        let mut over = false;
        for index in self.touching(bounds, glyph.seq) {
            let paint = &self.paints[index];
            if paint.seq > glyph.seq {
                if fills(paint, &core, None) {
                    return true;
                }
                over = true;
            } else {
                below = below.max(Some(index));
            }
        }
        // Drawn in the colour of the last paint beneath it, with nothing
        // drawn on top to show it.
        let (Kind::Filled, true, Some(rgb), false) = (glyph.kind, glyph.plain, glyph.rgb, over)
        else {
            return false;
        };
        match below {
            Some(index) => fills(&self.paints[index], &core, Some(rgb)),
            None => self.on_paper && same_colour(rgb, [1.0, 1.0, 1.0]),
        }
    }
}

/// Whether `paint` is solid page paint of one colour (`rgb`, when given)
/// over the whole of `middle`.
fn fills(paint: &Paint, middle: &[(f32, f32); 4], rgb: Option<[f32; 3]>) -> bool {
    paint.cover.as_ref().is_some_and(|(shape, colour)| {
        rgb.is_none_or(|rgb| same_colour(rgb, *colour)) && shape.holds(middle)
    })
}

impl Glyph {
    /// Drawn invisibly on purpose: render mode 3, or fully transparent.
    fn invisible(&self) -> bool {
        self.kind == Kind::Invisible
            || (matches!(self.kind, Kind::Filled | Kind::Stroked) && self.alpha <= TRANSPARENT)
    }
}

fn same_colour(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() <= SAME_COLOUR)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extreme_glyph_bounds_do_not_overflow_or_walk_the_entire_grid() {
        let visibility = Visibility {
            glyphs: vec![],
            by_origin: HashMap::new(),
            paints: vec![],
            cells: HashMap::new(),
            on_paper: true,
            blank_runs: Default::default(),
        };
        let n = f32::MAX;
        for coordinate in [n, -n] {
            let point = mupdf::Point::new(coordinate, coordinate);
            let quad = mupdf::Quad::new(point, point, point, point);
            assert!(!visibility.hides(point, &quad));
        }
        assert!(!visibility.shown(&[(-n, -n), (n, -n), (n, n), (-n, n)], 0));
    }
}
