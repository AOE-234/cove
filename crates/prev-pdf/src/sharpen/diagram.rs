//! Recognize connected drawings in page coordinates. A PDF need not retain
//! any grouping from the source SVG. Never use text alone as evidence, or
//! let a surrounding border connect otherwise independent groups.
use crate::geometry::{Point, Rect};
use crate::text::TextLayout;
use mupdf::{Matrix, Path, PathWalker};

// Bound both storage and the pairwise grouping pass. Dense illustrations
// outside this budget keep the ordinary page menu and area selection.
const MAX_PARTS: usize = 512;
const MAX_POINTS: usize = 16_384;
const JOIN: f32 = 8.;

#[derive(Default)]
pub(super) struct Drawing {
    parts: Vec<Part>,
    points: usize,
}

#[derive(Clone, Copy)]
struct Part {
    bounds: Rect,
    node: bool,
    slanted: bool,
}

struct Trace<'a> {
    drawing: &'a mut Drawing,
    matrix: Matrix,
    clip: mupdf::Rect,
    radius: f32,
    filled: bool,
    start: Option<Point>,
    last: Point,
    bounds: Rect,
    slanted: bool,
}

fn grow(b: Rect, d: f32) -> Rect {
    Rect::new(b.x0 - d, b.y0 - d, b.x1 + d, b.y1 + d)
}

impl Trace<'_> {
    fn finish(&mut self, closed: bool) {
        let Some(start) = self.start.take() else {
            return;
        };
        if self.drawing.parts.len() > MAX_PARTS || self.drawing.points > MAX_POINTS {
            return;
        }
        let b = grow(self.bounds, self.radius);
        let r = Rect::new(
            b.x0.max(self.clip.x0),
            b.y0.max(self.clip.y0),
            b.x1.min(self.clip.x1),
            b.y1.min(self.clip.y1),
        );
        if r.width() <= 0. || r.height() <= 0. || r.width().max(r.height()) < 4. {
            return;
        }
        let closed = closed || self.filled || start == self.last;
        self.drawing.parts.push(Part {
            bounds: r,
            node: closed && r.width().min(r.height()) >= 10. && r.width().max(r.height()) >= 16.,
            slanted: self.slanted,
        });
    }

    fn point(&mut self, x: f32, y: f32) -> Point {
        self.drawing.points += 1;
        let (x, y) = self.matrix.transform_xy(x, y);
        Point::new(x, y)
    }
}

impl PathWalker for Trace<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.finish(false);
        self.last = self.point(x, y);
        self.start = Some(self.last);
        self.bounds = Rect::new(self.last.x, self.last.y, self.last.x, self.last.y);
        self.slanted = false;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.point(x, y);
        self.slanted |= (p.x - self.last.x).abs() > 0.5 && (p.y - self.last.y).abs() > 0.5;
        self.bounds = self.bounds.union(&Rect::new(p.x, p.y, p.x, p.y));
        self.last = p;
    }

    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.line_to(a, b);
        self.line_to(c, d);
        self.line_to(x, y);
        self.slanted = true;
    }

    fn close(&mut self) {
        self.finish(true);
    }
}

fn separation(a: Rect, b: Rect) -> f32 {
    (a.x0 - b.x1)
        .max(b.x0 - a.x1)
        .max(a.y0 - b.y1)
        .max(b.y0 - a.y1)
}

// A connector must actually span a gap between two shapes. This also
// admits a solid polygonal arrow, without treating a tick inside a table
// cell or a rule running along a row as a connector.
fn connects(part: &Part, nodes: &[Rect]) -> bool {
    if part.node && !part.slanted {
        return false;
    }
    let line = part.bounds;
    let bridges = |vertical: bool| {
        let project = |r: Rect| {
            if vertical {
                (r.y0, r.y1, r.x0, r.x1)
            } else {
                (r.x0, r.x1, r.y0, r.y1)
            }
        };
        let (a, b, lo, hi) = project(line);
        if b - a < 4. {
            return false;
        }
        let mid = (lo + hi) / 2.;
        let mut before = f32::INFINITY;
        let mut after = f32::NEG_INFINITY;
        for &node in nodes {
            let (start, end, low, high) = project(node);
            // A sloping or curved line can meet a node off center.
            if !(mid > low + 2. && mid < high - 2. || part.slanted && lo < high && hi > low) {
                continue;
            }
            // A separate arrowhead can occupy the last few points.
            if (end - a).abs() <= 14. && end < (a + b) / 2. {
                before = before.min(end);
            }
            if (start - b).abs() <= 14. && start > (a + b) / 2. {
                after = after.max(start);
            }
        }
        after - before > 3.
    };
    bridges(false) || bridges(true)
}

impl Drawing {
    pub(super) fn path(
        &mut self,
        path: &Path,
        matrix: Matrix,
        clip: mupdf::Rect,
        stroke: Option<f32>,
    ) {
        if self.parts.len() > MAX_PARTS || self.points > MAX_POINTS || clip.is_empty() {
            return;
        }
        let mut trace = Trace {
            drawing: self,
            radius: (stroke.unwrap_or(0.) * matrix.expansion() / 2.).max(0.25),
            matrix,
            clip,
            filled: stroke.is_none(),
            start: None,
            last: Point::default(),
            bounds: Rect::default(),
            slanted: false,
        };
        if path.walk(&mut trace).is_ok() {
            trace.finish(false);
        }
    }

    pub(super) fn regions(mut self, page: mupdf::Rect, text: Option<&TextLayout>) -> Vec<Rect> {
        if self.parts.len() > MAX_PARTS || self.points > MAX_POINTS {
            return Vec::new();
        }
        let (w, h) = (page.width(), page.height());
        self.parts.retain_mut(|p| {
            let b = p.bounds;
            p.bounds = Rect::new(
                b.x0 - page.x0,
                b.y0 - page.y0,
                b.x1 - page.x0,
                b.y1 - page.y0,
            );
            b.width() < w * 0.94
                && b.height() < h * 0.94
                && !(b.width() > w * 0.8 && b.height() > h * 0.8)
        });
        let mut regions: Vec<Rect> = Vec::new();
        while let Some(seed) = self.parts.pop() {
            let mut group = vec![seed];
            let mut i = 0;
            while i < group.len() {
                let part = group[i];
                self.parts.retain(|other| {
                    if separation(part.bounds, other.bounds) <= JOIN {
                        group.push(*other);
                        false
                    } else {
                        true
                    }
                });
                i += 1;
            }
            let nodes: Vec<_> = group.iter().filter(|p| p.node).map(|p| p.bounds).collect();
            if nodes.len() < 2 || !group.iter().any(|p| connects(p, &nodes)) {
                continue;
            }
            let mut area = group.iter().fold(seed.bounds, |b, p| b.union(&p.bounds));
            // Short, aligned labels just above a panel belong with its
            // nodes. Don't extend through a paragraph into the next heading.
            if let Some(text) = text
                && let Some(label) = text
                    .lines
                    .iter()
                    .take(2048)
                    .map(|l| l.bounds)
                    .filter(|b| {
                        let gap = area.y0 - b.y1;
                        (-2.0..=13.).contains(&gap)
                            && b.height() <= 24.
                            && b.x0 >= area.x0 - 3.
                            && b.x1 <= area.x1 + 3.
                            && (b.center().x - area.center().x).abs() < area.width() * 0.18
                    })
                    .max_by(|a, b| a.y1.total_cmp(&b.y1))
            {
                area = area.union(&label);
            }
            // Side-by-side parallel flows form one comparison figure.
            if let Some(neighbor) = regions.iter_mut().find(|b| {
                (area.y0 - b.y0).abs() < 16.
                    && (area.y1 - b.y1).abs() < 16.
                    && separation(area, **b) <= (area.width().min(b.width()) * 0.4).min(54.)
            }) {
                *neighbor = neighbor.union(&area);
            } else {
                regions.push(area);
            }
        }
        regions.retain(|r| r.width() < 0.94 * w || r.height() < 0.85 * h);
        for area in &mut regions {
            let b = grow(*area, 3.);
            *area = Rect::new(b.x0.max(0.), b.y0.max(0.), b.x1.min(w), b.y1.min(h));
        }
        regions
    }
}
