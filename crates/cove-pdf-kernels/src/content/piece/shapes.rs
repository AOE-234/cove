//! Filled shapes, and where they are gathered.
//!
//! A shape that the clip cuts is not simple, but one that touches its edge to the last bit is not cut. A small
//! polygon that goes around its middle exactly once, always the same way, does not cross itself, so both rules
//! fill it the same. It is measured by its signed areas, as differences along each row: an edge that crosses
//! several pixels gives each the part of the area to the right of it.

use super::*;

impl Drawing<'_> {
    pub(super) fn need(&mut self, bits: u32) {
        self.used |= bits & !self.set;
    }

    /// Where something begins that may not end in this piece.
    pub(super) fn mark(&self, at: usize) -> Mark {
        let below = self.outer[..self.outer.len() - self.popped].iter();
        let outer = below
            .chain(self.stack.iter().map(|s| &s.0))
            .cloned()
            .collect();
        Mark {
            at,
            state: self.state.clone(),
            outer,
        }
    }

    fn close_shapes(&mut self) {
        if let Some(colour) = self.colour
            && !self.shapes.is_empty()
        {
            if self.events.is_empty() && self.layer.is_empty() {
                let shapes = std::mem::replace(&mut self.shapes, Union::new(self.w, self.h));
                self.events.push(Event::Shapes(shapes, colour));
            } else {
                self.layer.paint(&mut self.shapes, colour);
            }
        }
    }

    pub(super) fn close_layer(&mut self) {
        self.close_shapes();
        if !self.layer.is_empty() {
            let layer = std::mem::replace(&mut self.layer, Layer::new(self.w, self.h));
            self.events.push(Event::Layer(layer));
        }
    }

    /// The shapes in a colour, for one more. Not for chains, which take fills only.
    pub(super) fn shapes(&mut self, line: bool) -> Result<&mut Union, Odd> {
        self.need(bits::CTM | bits::CLIPS | if line { bits::LINE } else { bits::FILL });
        let colour = if line {
            self.state.line
        } else {
            self.state.fill
        }
        .ok_or(Odd)?;
        if self.state.clips > 0 {
            return Err(Odd);
        }
        self.need(bits::FRAME);
        if self.colour != Some(colour) {
            self.close_shapes();
            self.colour = Some(colour);
        }
        Ok(&mut self.shapes)
    }

    /// Whether a shape between these points is all inside of the clip. One that is cut is not simple.
    pub(super) fn within(&self, min: Point, max: Point) -> Result<bool, Odd> {
        let Some([x0, y0, x1, y1]) = self.state.frame else {
            return Ok(true);
        };
        const SLACK: f64 = 1e-6;
        if min.0 >= x0 - SLACK && min.1 >= y0 - SLACK && max.0 <= x1 + SLACK && max.1 <= y1 + SLACK
        {
            Ok(true)
        } else if max.0 <= x0 || max.1 <= y0 || min.0 >= x1 || min.1 >= y1 {
            Ok(false)
        } else {
            Err(Odd)
        }
    }

    /// Whether only the end of the piece matters.
    pub(super) fn is_dry(&self) -> bool {
        self.w == 0
    }

    fn page(&self) -> Window {
        Window {
            x: 0,
            y: 0,
            w: self.w,
            h: self.h,
        }
    }

    /// Area coverage of any shape.
    pub(super) fn general(&mut self, lines: &[Line], rule: Rule, line: bool) -> Done {
        let window = coverage::bounds(lines, self.page());
        self.work += window.w * window.h;
        if self.work > TRIAL && !self.certain {
            return Err(Odd);
        }
        self.shapes(line)?;
        let (min, max) = extent(lines.iter().flat_map(|l| &l.points));
        if window.w == 0 || window.h == 0 || !self.within(min, max)? {
            return Ok(());
        }
        let shares = coverage::fill(lines, rule, window).ok_or(Odd)?;
        let (x0, y0) = (window.x as usize, window.y as usize);
        self.shapes.patch(
            Area {
                x0,
                y0,
                x1: x0 + window.w,
                y1: y0 + window.h,
            },
            shares.into_iter(),
        );
        Ok(())
    }

    pub(super) fn fill(&mut self, rule: Rule) -> Done {
        self.need(bits::CTM | bits::CLIPS);
        let ctm = self.state.ctm;
        let quad = four_sides(&self.path).map(|q| q.map(|p| ctm.apply(p.0, p.1)));
        if let Some(q) = quad
            && covers(&q, self.page())
        {
            self.need(bits::FILL);
            let colour = self.state.fill.ok_or(Odd)?;
            if self.state.clips > 0 {
                self.events.push(Event::Flood(colour));
                self.bare = false;
                return Ok(());
            }
            self.shapes(false)?;
            if let Some(frame) = self.state.frame {
                self.shapes.quad(&corners(frame));
            } else {
                self.close_shapes();
                self.layer.cover(colour);
            }
            return Ok(());
        }
        if let Some(q) = quad {
            self.shapes(false)?;
            let (min, max) = extent(&q);
            if !self.within(min, max)? {
                return Ok(());
            }
            let thin = (max.0 - min.0).min(max.1 - min.1) < THIN;
            if let Some(sides) = upright(q).filter(|_| thin) {
                self.shapes.upright(sides);
                return Ok(());
            }
            match sliver(&q) {
                None => {
                    self.shapes.quad(&q);
                    return Ok(());
                }
                Some(Some((a, b, area))) => {
                    self.shapes.hairline(a, b, area);
                    return Ok(());
                }
                Some(None) => {}
            }
        }
        if self.is_dry() {
            return self.shapes(false).map(drop);
        }
        let mut lines = std::mem::take(&mut self.lines);
        flatten_into(&mut lines, &self.path, &ctm, 0.02, None).ok_or(Odd)?;
        let small = if let [line] = lines.as_slice() {
            self.small(line)?
        } else {
            false
        };
        if !small {
            self.general(&lines, rule, false)?;
        }
        self.lines = lines;
        Ok(())
    }

    fn small(&mut self, line: &Line) -> Result<bool, Odd> {
        let points = &line.points;
        let (min, max) = extent(points);
        if !around_once(points, ((min.0 + max.0) / 2.0, (min.1 + max.1) / 2.0)) {
            return Ok(false);
        }
        self.shapes(false)?;
        if !self.within(min, max)? {
            return Ok(true);
        }
        Ok(self.cell(std::slice::from_ref(line), min, max))
    }

    /// Adds outlines that do not overlap, if they fit in a small patch on the page.
    pub(super) fn cell(&mut self, lines: &[Line], min: Point, max: Point) -> bool {
        let (x0, y0) = (min.0.floor(), min.1.floor());
        let (w, h) = (max.0.floor() - x0 + 1.0, max.1.floor() - y0 + 1.0);
        if !(x0 >= 0.0
            && y0 >= 0.0
            && x0 + w <= self.w as f64
            && y0 + h <= self.h as f64
            && w <= PATCH as f64
            && h <= PATCH as f64)
        {
            return false;
        }
        let (w, h) = (w as usize, h as usize);
        let mut sums = [0f32; (PATCH + 1) * PATCH];
        let sums = &mut sums[..(w + 1) * h];
        for line in lines {
            accumulate(&line.points, (x0, y0), w + 1, sums);
        }
        for row in sums.chunks_exact_mut(w + 1) {
            let mut sum = 0.0;
            for v in row {
                sum += *v;
                *v = sum.abs().min(1.0);
            }
        }
        let (x0, y0) = (x0 as usize, y0 as usize);
        let area = Area {
            x0,
            y0,
            x1: x0 + w,
            y1: y0 + h,
        };
        self.shapes.patch(
            area,
            sums.chunks_exact(w + 1)
                .flat_map(|row| row[..w].iter().copied()),
        );
        true
    }
}

pub(super) fn extent<'p>(points: impl IntoIterator<Item = &'p Point>) -> (Point, Point) {
    let none = (
        (f64::INFINITY, f64::INFINITY),
        (f64::NEG_INFINITY, f64::NEG_INFINITY),
    );
    points.into_iter().fold(none, |(min, max), p| {
        (
            (min.0.min(p.0), min.1.min(p.1)),
            (max.0.max(p.0), max.1.max(p.1)),
        )
    })
}

pub(super) fn corners([x0, y0, x1, y1]: [f64; 4]) -> [Point; 4] {
    [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
}

/// The edges of a rectangle with sides along the pixels' own.
pub(super) fn upright(q: [Point; 4]) -> Option<[f64; 4]> {
    let (min, max) = extent(&q);
    q.iter()
        .all(|p| (p.0 == min.0 || p.0 == max.0) && (p.1 == min.1 || p.1 == max.1))
        .then_some([min.0, min.1, max.0, max.1])
}

/// Four sides thinner than `THIN` that are not upright, where samples would miss them: as a line and its area, unless
/// one end is wider than the other.
fn sliver(q: &[Point; 4]) -> Option<Option<(Point, Point, f64)>> {
    let side = |i: usize| {
        let (p, r) = (q[i % 4], q[(i + 1) % 4]);
        (r.0 - p.0).hypot(r.1 - p.1)
    };
    let cross = |a: Point, b: Point| a.0 * b.1 - a.1 * b.0;
    let to = |i: usize| (q[i].0 - q[0].0, q[i].1 - q[0].1);
    let area = (cross(to(1), to(2)) + cross(to(2), to(3))).abs() / 2.0;
    let i = (0..4).max_by(|a, b| side(*a).total_cmp(&side(*b)))?;
    if area >= side(i) * THIN || !q.iter().all(|p| is_near(*p)) {
        return None;
    }
    let middle = |a: usize, b: usize| {
        let (a, b) = (q[a % 4], q[b % 4]);
        ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)
    };
    let (a, b) = (middle(0, 2), middle(1, 3));
    let even = (a.0 - b.0).hypot(a.1 - b.1) < THIN / 8.0;
    Some(even.then(|| (middle(i, i + 3), middle(i + 1, i + 2), area)))
}

const PATCH: usize = 16;

/// A path of four straight sides, if it is convex: then both rules fill the same.
pub(super) fn four_sides(path: &[Segment]) -> Option<[Point; 4]> {
    let (sides, close) = path.split_at_checked(4)?;
    let &[
        Segment::Move(a),
        Segment::Line(b),
        Segment::Line(c),
        Segment::Line(d),
    ] = sides
    else {
        return None;
    };
    match close {
        [] | [Segment::Close] => {}
        [Segment::Line(e)] | [Segment::Line(e), Segment::Close] if *e == a => {}
        _ => return None,
    }
    let q = [a, b, c, d];
    let turn = |i: usize| {
        let (o, p, r) = (q[i], q[(i + 1) % 4], q[(i + 2) % 4]);
        (p.0 - o.0) * (r.1 - p.1) - (p.1 - o.1) * (r.0 - p.0)
    };
    let turns = [turn(0), turn(1), turn(2), turn(3)];
    (turns.iter().all(|t| *t > 0.0) || turns.iter().all(|t| *t < 0.0)).then_some(q)
}

fn around_once(points: &[Point], middle: Point) -> bool {
    let quadrant = |p: Point| match (p.0 >= middle.0, p.1 >= middle.1) {
        (true, true) => 0i32,
        (false, true) => 1,
        (false, false) => 2,
        (true, false) => 3,
    };
    let Some(last) = points.last() else {
        return false;
    };
    let (mut from, mut way, mut quarters) = (*last, 0.0, 0i32);
    for &p in points {
        let cross = (from.0 - middle.0) * (p.1 - middle.1) - (from.1 - middle.1) * (p.0 - middle.0);
        if p != from {
            if cross == 0.0 || cross * way < 0.0 {
                return false;
            }
            way = cross;
            let step = (quadrant(p) - quadrant(from)).rem_euclid(4);
            quarters += match step {
                3 => -1,
                2 if way < 0.0 => -2,
                s => s,
            };
        }
        from = p;
    }
    quarters.abs() == 4
}

fn accumulate(points: &[Point], (x0, y0): Point, width: usize, sums: &mut [f32]) {
    let Some(last) = points.last() else { return };
    let mut from = (last.0 - x0, last.1 - y0);
    for p in points {
        let to = (p.0 - x0, p.1 - y0);
        let (a, b, dir) = if from.1 < to.1 {
            (from, to, 1.0)
        } else {
            (to, from, -1.0)
        };
        from = to;
        if a.1 == b.1 {
            continue;
        }
        let slope = (b.0 - a.0) / (b.1 - a.1);
        let mut x = a.0;
        let rows = sums.len() / width;
        for row in a.1 as usize..(b.1.ceil() as usize).min(rows) {
            let sums = &mut sums[row * width..][..width];
            let dy = (row as f64 + 1.0).min(b.1) - (row as f64).max(a.1);
            let next = x + slope * dy;
            let d = dy * dir;
            let (l, r) = if x < next { (x, next) } else { (next, x) };
            x = next;
            let (l, r) = (l.max(0.0), r.min((width - 1) as f64));
            let first = l as usize;
            let end = r.ceil() as usize;
            if end <= first + 1 {
                let mean = (l + r) / 2.0 - first as f64;
                sums[first] += (d * (1.0 - mean)) as f32;
                sums[(first + 1).min(width - 1)] += (d * mean) as f32;
            } else {
                let per = 1.0 / (r - l);
                let mut before = 0.0;
                for cell in first..end {
                    let (from, to) = (l.max(cell as f64), r.min(cell as f64 + 1.0));
                    let gain = (to - from) * per;
                    let right = cell as f64 + 1.0 - (from + to) / 2.0;
                    sums[cell] += (d * (gain * right + before)) as f32;
                    before = gain * (1.0 - right);
                }
                sums[end.min(width - 1)] += (d * before) as f32;
            }
        }
    }
}
