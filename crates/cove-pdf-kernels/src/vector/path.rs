//! Paths, flattening and stroking.
//!
//! A curve is cut into chords by the usual bound (Wang), `6/8 * M / n^2` with M the larger second difference of
//! its control points. Dividing it first only pays for a hundred chords or more.
//!
//! After a close, a segment starts a new subpath from the same point. A degenerate subpath paints a disc with
//! round caps and nothing with the others, and a lone `m` paints nothing at all (ISO 32000-2 §8.5.3.2). The
//! length of a miter over the width is 1 / sin(half the angle between the segments).

use crate::geom::{Matrix, Rect};

pub type Point = (f64, f64);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Segment {
    Move(Point),
    Line(Point),
    Curve(Point, Point, Point),
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    NonZero,
    EvenOdd,
}

impl Rule {
    pub fn holds(self, winding: i32) -> bool {
        match self {
            Self::NonZero => winding != 0,
            Self::EvenOdd => winding & 1 != 0,
        }
    }
}

/// A flattened subpath.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Line {
    pub points: Vec<Point>,
    pub closed: bool,
}

/// Flattens `path` through `m` so that no chord strays more than `tolerance` from its curve. `None` when a point
/// is not finite or a segment comes before the first `Move`.
pub fn flatten(path: &[Segment], m: &Matrix, tolerance: f64) -> Option<Vec<Line>> {
    flatten_near(path, m, tolerance, None)
}

/// The same, but a part of a curve that stays outside `near` may become one chord, which also does: what is filled or
/// stroked inside is the same. A curve seen from very close is then a few chords, not thousands. For strokes, `near`
/// has to be larger by as much as the pen reaches.
pub fn flatten_near(
    path: &[Segment],
    m: &Matrix,
    tolerance: f64,
    near: Option<&Rect>,
) -> Option<Vec<Line>> {
    let mut lines = Vec::new();
    flatten_into(&mut lines, path, m, tolerance, near).map(|()| lines)
}

/// The same, in the memory of older lines.
pub fn flatten_into(
    lines: &mut Vec<Line>,
    path: &[Segment],
    m: &Matrix,
    tolerance: f64,
    near: Option<&Rect>,
) -> Option<()> {
    fn begin(lines: &mut Vec<Line>, count: &mut usize, p: Point, room: usize) {
        if *count == lines.len() {
            lines.push(Line::default());
        }
        let Line { points, closed } = &mut lines[*count];
        *closed = false;
        points.clear();
        points.reserve(room);
        points.push(p);
        *count += 1;
    }
    let mut count = 0;
    let mut reopen: Option<Point> = None;
    for (i, s) in path.iter().enumerate() {
        if let (Some(p), Segment::Line(_) | Segment::Curve(..)) = (reopen.take(), s) {
            begin(lines, &mut count, p, 1);
        }
        match *s {
            Segment::Move(p) => {
                let segments = path[i..]
                    .iter()
                    .skip(1)
                    .take_while(|s| !matches!(s, Segment::Move(_)));
                begin(lines, &mut count, m.apply(p.0, p.1), 1 + segments.count());
            }
            Segment::Line(p) => lines[..count].last_mut()?.points.push(m.apply(p.0, p.1)),
            Segment::Curve(a, b, c) => {
                let points = &mut lines[..count].last_mut()?.points;
                let [a, b, c] = [a, b, c].map(|p| m.apply(p.0, p.1));
                match near {
                    None => curve(points, a, b, c, tolerance)?,
                    Some(near) => curve_near(points, a, b, c, tolerance, near, 0)?,
                }
            }
            Segment::Close => {
                let l = lines[..count].last_mut()?;
                l.closed = true;
                reopen = l.points.first().copied();
            }
        }
    }
    lines.truncate(count);
    lines
        .iter()
        .flat_map(|l| &l.points)
        .all(|p| p.0.is_finite() && p.1.is_finite())
        .then_some(())
}

fn curve(points: &mut Vec<Point>, a: Point, b: Point, c: Point, tolerance: f64) -> Option<()> {
    let o = *points.last()?;
    let second =
        |p: Point, q: Point, r: Point| (p.0 - 2.0 * q.0 + r.0).hypot(p.1 - 2.0 * q.1 + r.1);
    let bend = second(o, a, b).max(second(a, b, c));
    let n = (0.75 * bend / tolerance).sqrt().ceil().clamp(1.0, 4096.0);
    if !bend.is_finite() {
        return None;
    }
    for i in 1..n as usize {
        let t = i as f64 / n;
        let u = 1.0 - t;
        let (w0, w1, w2, w3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
        points.push((
            w0 * o.0 + w1 * a.0 + w2 * b.0 + w3 * c.0,
            w0 * o.1 + w1 * a.1 + w2 * b.1 + w3 * c.1,
        ));
    }
    points.push(c);
    Some(())
}

fn curve_near(
    points: &mut Vec<Point>,
    a: Point,
    b: Point,
    c: Point,
    tolerance: f64,
    near: &Rect,
    depth: usize,
) -> Option<()> {
    let o = *points.last()?;
    let all = [o, a, b, c];
    let away = all.iter().all(|p| p.0 < near.x0)
        || all.iter().all(|p| p.0 > near.x1)
        || all.iter().all(|p| p.1 < near.y0)
        || all.iter().all(|p| p.1 > near.y1);
    if away {
        points.push(c);
        return Some(());
    }
    let second = |p: Point, q: Point, r: Point| {
        (p.0 - 2.0 * q.0 + r.0).abs() + (p.1 - 2.0 * q.1 + r.1).abs()
    };
    let bend = second(o, a, b).max(second(a, b, c));
    if 0.75 * bend <= 1e4 * tolerance || depth > 80 || !bend.is_finite() {
        return curve(points, a, b, c, tolerance);
    }
    let middle = |p: Point, q: Point| ((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0);
    let (oa, ab, bc) = (middle(o, a), middle(a, b), middle(b, c));
    let (oab, abc) = (middle(oa, ab), middle(ab, bc));
    curve_near(
        points,
        oa,
        oab,
        middle(oab, abc),
        tolerance,
        near,
        depth + 1,
    )?;
    curve_near(points, abc, bc, c, tolerance, near, depth + 1)
}

pub fn rect_line(r: &Rect, m: &Matrix) -> Line {
    Line {
        points: r.corners().map(|(x, y)| m.apply(x, y)).to_vec(),
        closed: true,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cap {
    Butt,
    Round,
    Square,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Join {
    Miter,
    Round,
    Bevel,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    pub width: f64,
    pub cap: Cap,
    pub join: Join,
    pub miter: f64,
}

/// The outline of a stroke, in the space of `lines`, as closed pieces that all turn the same way: filled together
/// with the non-zero rule they give exactly the union, however much the stroke overlaps itself.
pub fn stroke(lines: &[Line], s: &Stroke, tolerance: f64) -> Vec<Line> {
    let r = s.width / 2.0;
    let mut out = Vec::new();
    if !(r > 0.0 && r.is_finite()) {
        return out;
    }
    let mut piece = |mut points: Vec<Point>| {
        let area: f64 = points
            .iter()
            .zip(points.iter().cycle().skip(1))
            .map(|(a, b)| a.0 * b.1 - b.0 * a.1)
            .sum();
        if area < 0.0 {
            points.reverse();
        }
        out.push(Line {
            points,
            closed: true,
        });
    };
    let sides = (std::f64::consts::PI / (1.0 - (tolerance / r).min(1.0)).acos().max(1e-3))
        .ceil()
        .clamp(8.0, 512.0) as usize;
    let disc = |(x, y): Point| -> Vec<Point> {
        (0..sides)
            .map(|i| (std::f64::consts::TAU * i as f64 / sides as f64).sin_cos())
            .map(|(b, a)| (x + r * a, y + r * b))
            .collect()
    };
    for l in lines {
        let mut p = l.points.clone();
        p.dedup();
        if l.closed && p.len() > 1 && p.first() == p.last() {
            p.pop();
        }
        if p.len() < 2 {
            if s.cap == Cap::Round && !p.is_empty() && (l.closed || l.points.len() > 1) {
                piece(disc(p[0]));
            }
            continue;
        }
        let n = p.len();
        let count = if l.closed { n } else { n - 1 };
        let way = |i: usize| {
            let (a, b) = (p[i % n], p[(i + 1) % n]);
            let len = (b.0 - a.0).hypot(b.1 - a.1);
            ((b.0 - a.0) / len, (b.1 - a.1) / len)
        };
        for i in 0..count {
            let (mut a, mut b, d) = (p[i], p[(i + 1) % n], way(i));
            if s.cap == Cap::Square && !l.closed {
                if i == 0 {
                    a = (a.0 - d.0 * r, a.1 - d.1 * r);
                }
                if i == count - 1 {
                    b = (b.0 + d.0 * r, b.1 + d.1 * r);
                }
            }
            let (nx, ny) = (-d.1 * r, d.0 * r);
            piece(vec![
                (a.0 + nx, a.1 + ny),
                (a.0 - nx, a.1 - ny),
                (b.0 - nx, b.1 - ny),
                (b.0 + nx, b.1 + ny),
            ]);
        }
        if s.cap == Cap::Round && !l.closed {
            piece(disc(p[0]));
            piece(disc(p[n - 1]));
        }
        let joins = if l.closed { 0..n } else { 1..n - 1 };
        for i in joins {
            let (c, d0, d1) = (p[i], way((i + n - 1) % n), way(i));
            let cross = d0.0 * d1.1 - d0.1 * d1.0;
            let dot = d0.0 * d1.0 + d0.1 * d1.1;
            if cross == 0.0 && dot > 0.0 {
                continue;
            }
            if s.join == Join::Round {
                piece(disc(c));
                continue;
            }
            let side = if cross > 0.0 { -r } else { r };
            let a = (c.0 - d0.1 * side, c.1 + d0.0 * side);
            let b = (c.0 - d1.1 * side, c.1 + d1.0 * side);
            let mut points = vec![c, a];
            let half = ((1.0 + dot) / 2.0).max(0.0).sqrt();
            if s.join == Join::Miter && half > 0.0 && 1.0 / half <= s.miter {
                let (mx, my) = (a.0 + b.0 - 2.0 * c.0, a.1 + b.1 - 2.0 * c.1);
                let k = r / half / mx.hypot(my);
                points.push((c.0 + mx * k, c.1 + my * k));
            }
            points.push(b);
            piece(points);
        }
    }
    out
}
