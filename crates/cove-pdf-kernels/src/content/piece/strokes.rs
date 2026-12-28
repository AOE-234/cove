//! Strokes, most of them as hairlines.
//!
//! A stroke thinner than `THIN` counts by its area only, as its two edges are in the same pixel anyway, and one
//! up to a pixel wide is several hairlines side by side. A segment much shorter than wide is a hairline across,
//! and a cap makes one longer by as much as it has area. The pen is round in the path's own space. MuPDF decides
//! what to do with a line that has no width.

use super::*;

pub(super) const THIN: f64 = 1.0 / 8.0;

/// Whether what is thinner than a pixel can still be told there.
pub(super) fn is_near(p: Point) -> bool {
    p.0.abs().max(p.1.abs()) < 1e7
}

impl Drawing<'_> {
    pub(super) fn pen(&mut self) -> Option<&Pen> {
        let (width, ctm) = (self.state.stroke.width, self.state.ctm);
        let same = |m: &Matrix| (m.a, m.b, m.c, m.d) == (ctm.a, ctm.b, ctm.c, ctm.d);
        if !self
            .pen
            .as_ref()
            .is_some_and(|(_, w, m)| *w == width && same(m))
        {
            self.pen = Pen::new(width, &ctm).map(|p| (p, width, ctm));
        }
        self.pen.as_ref().map(|p| &p.0)
    }

    /// Whether strokes are too thin to have two edges, without dashes.
    pub(super) fn thin(&mut self) -> bool {
        self.need(bits::CTM | bits::WIDTH | bits::DASH | bits::CAP);
        let width = self.state.stroke.width;
        width > 0.0 && width * self.state.ctm.stretch().0 < THIN && self.state.dash.is_none()
    }

    pub(super) fn stroke(&mut self) -> Done {
        self.need(bits::CTM | bits::STROKE);
        let ctm = self.state.ctm;
        let s = self.state.stroke;
        if !(s.width > 0.0) {
            return Err(Odd);
        }
        self.shapes(true)?;
        let stretch = ctm.stretch().0;
        if self
            .state
            .dash
            .as_ref()
            .is_some_and(|dash| dash.tint(s.width, s.cap, stretch).is_some())
        {
            return Err(Odd);
        }
        if self.is_dry() {
            return Ok(());
        }
        let near = |p: &Point| is_near(ctm.apply(p.0, p.1));
        if !self.path.iter().all(|step| match step {
            Segment::Move(p) | Segment::Line(p) => near(p),
            Segment::Curve(a, b, c) => near(a) && near(b) && near(c),
            Segment::Close => true,
        }) {
            return Err(Odd);
        }
        if self.state.dash.is_none()
            && s.width * stretch >= THIN
            && let &[Segment::Move(a), Segment::Line(b)] = self.path.as_slice()
            && self.segment(a, b)?
        {
            return Ok(());
        }
        if self.thin() && self.state.frame.is_none() {
            hairlines(&mut self.shapes, &ctm, &s, &self.path);
            if self.shapes.end_path() {
                return Ok(());
            }
        }
        let tolerance = 0.02 / stretch;
        let mut lines = flatten(&self.path, &Matrix::IDENTITY, tolerance).ok_or(Odd)?;
        if let Some(dash) = &self.state.dash {
            lines = dash.cut(&lines).ok_or(Odd)?;
        }
        if s.width * stretch <= 1.0 {
            for line in &lines {
                self.bundle(line)?;
            }
            if self.shapes.end_path() {
                return Ok(());
            }
        }
        self.outline(&lines, &ctm, &s, tolerance)
    }

    /// Measures all that a line covers.
    pub(super) fn outlined(&mut self, path: &[Segment], ctm: &Matrix, s: &Stroke) -> Done {
        let tolerance = 0.02 / ctm.stretch().0;
        let lines = flatten(path, &Matrix::IDENTITY, tolerance).ok_or(Odd)?;
        self.outline(&lines, ctm, s, tolerance)
    }

    fn outline(&mut self, lines: &[Line], ctm: &Matrix, s: &Stroke, tolerance: f64) -> Done {
        let mut outline = stroke(lines, s, tolerance);
        for p in outline.iter_mut().flat_map(|l| &mut l.points) {
            *p = ctm.apply(p.0, p.1);
        }
        self.general(&outline, Rule::NonZero, true)
    }

    fn segment(&mut self, a: Point, b: Point) -> Result<bool, Odd> {
        let (ctm, s) = (self.state.ctm, self.state.stroke);
        let (p, q) = (ctm.apply(a.0, a.1), ctm.apply(b.0, b.1));
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = dx.hypot(dy);
        let across = |r: f64| {
            (
                -dy / len * r * ctm.a + dx / len * r * ctm.c,
                -dy / len * r * ctm.b + dx / len * r * ctm.d,
            )
        };
        if s.cap == Cap::Round {
            if self.pen().is_none() {
                return Ok(false);
            }
            let Some((pen, ..)) = &self.pen else {
                return Err(Odd);
            };
            let half = pen.half;
            let min = (p.0.min(q.0) - half.0, p.1.min(q.1) - half.1);
            let max = (p.0.max(q.0) + half.0, p.1.max(q.1) + half.1);
            if !self.within(min, max)? {
                return Ok(true);
            }
            if (p.0 - q.0).abs().max((p.1 - q.1).abs()) < 1.0 / 64.0 {
                self.shapes.dot(((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0), pen);
                return Ok(true);
            }
            let (nx, ny) = across(s.width / 2.0);
            self.shapes.dot(p, pen);
            self.shapes.dot(q, pen);
            self.shapes.quad(&[
                (p.0 + nx, p.1 + ny),
                (p.0 - nx, p.1 - ny),
                (q.0 - nx, q.1 - ny),
                (q.0 + nx, q.1 + ny),
            ]);
            return Ok(true);
        }
        if len == 0.0 {
            return Ok(true);
        }
        let long = if s.cap == Cap::Square {
            len + s.width
        } else {
            len
        };
        if long * ctm.stretch().0 >= THIN {
            return Ok(false);
        }
        let middle = ((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0);
        let (nx, ny) = across(s.width / 2.0);
        let (from, to) = (
            (middle.0 - nx, middle.1 - ny),
            (middle.0 + nx, middle.1 + ny),
        );
        let (min, max) = extent(&[from, to]);
        if self.within(min, max)? {
            self.shapes
                .hairline(from, to, long * s.width * ctm.det().abs());
        }
        Ok(true)
    }

    fn bundle(&mut self, line: &Line) -> Done {
        let (ctm, s) = (self.state.ctm, self.state.stroke);
        let count = (s.width * ctm.stretch().0 / THIN).ceil().max(1.0);
        let mut points = line.points.clone();
        points.dedup();
        // A line that goes back to its start covers nothing new.
        if line.closed && points.len() > 2 {
            points.extend(points.first().copied().filter(|p| points.last() != Some(p)));
        }
        if points.len() < 2 {
            let round = s.cap == Cap::Round && (line.closed || line.points.len() > 1);
            return if round && self.pen().is_some() {
                self.segment(points[0], points[0]).map(drop)
            } else {
                Ok(())
            };
        }
        let ends = points.len() - 2;
        for (i, w) in points.windows(2).enumerate() {
            let (mut a, mut b) = (w[0], w[1]);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let len = dx.hypot(dy);
            let (dx, dy) = (dx / len, dy / len);
            let cap = match s.cap {
                Cap::Butt => 0.0,
                Cap::Square => s.width / 2.0,
                Cap::Round => s.width * std::f64::consts::FRAC_PI_8,
            };
            if !line.closed && i == 0 {
                a = (a.0 - dx * cap, a.1 - dy * cap);
            }
            if !line.closed && i == ends {
                b = (b.0 + dx * cap, b.1 + dy * cap);
            }
            let long = (b.0 - a.0).hypot(b.1 - a.1);
            let area = long * s.width * ctm.det().abs();
            let (from, to) = (ctm.apply(w[0].0, w[0].1), ctm.apply(w[1].0, w[1].1));
            self.shapes
                .tracks
                .add(from, to, len * s.width * ctm.det().abs());
            let half = (-dy * s.width / 2.0, dx * s.width / 2.0);
            let corners = [
                (a.0 + half.0, a.1 + half.1),
                (b.0 + half.0, b.1 + half.1),
                (b.0 - half.0, b.1 - half.1),
                (a.0 - half.0, a.1 - half.1),
            ];
            if let Some(sides) = upright(corners.map(|p| ctm.apply(p.0, p.1))) {
                if self.within((sides[0], sides[1]), (sides[2], sides[3]))? {
                    self.shapes.upright(sides);
                }
                continue;
            }
            for k in 0..count as usize {
                let off = ((k as f64 + 0.5) / count - 0.5) * s.width;
                let (ox, oy) = (-dy * off, dx * off);
                let (p, q) = (ctm.apply(a.0 + ox, a.1 + oy), ctm.apply(b.0 + ox, b.1 + oy));
                let (min, max) = extent(&[p, q]);
                if self.within(min, max)? {
                    self.shapes.hairline(p, q, area / count);
                }
            }
        }
        Ok(())
    }
}

/// Draws a path as lines that only count by their area.
pub fn hairlines(lines: &mut Union, m: &Matrix, s: &Stroke, path: &[Segment]) {
    let mut to = |from: Point, to: Point| {
        let (p, q) = (m.apply(from.0, from.1), m.apply(to.0, to.1));
        let length = (to.0 - from.0).hypot(to.1 - from.1);
        if length > 0.0 {
            let area = length * s.width * m.det().abs();
            lines.tracks.add(p, q, area);
            lines.hairline(p, q, area);
        } else if s.cap == Cap::Round {
            lines.speck(
                p,
                (std::f64::consts::FRAC_PI_4 * s.width * s.width * m.det().abs()) as f32,
            );
        }
    };
    let (mut current, mut start, mut sides) = (Point::default(), Point::default(), 0);
    for step in path {
        match *step {
            Segment::Move(p) => (current, start, sides) = (p, p, 0),
            Segment::Line(p) => {
                to(current, p);
                (current, sides) = (p, sides + 1);
            }
            Segment::Curve(a, b, c) => {
                let o = current;
                let bend = |p: Point, q: Point, r: Point| {
                    (p.0 - 2.0 * q.0 + r.0).hypot(p.1 - 2.0 * q.1 + r.1)
                };
                let n = (0.75 * bend(o, a, b).max(bend(a, b, c)) * m.stretch().0 / 0.05)
                    .sqrt()
                    .ceil()
                    .clamp(1.0, 256.0);
                let mut from = o;
                for i in 1..=n as usize {
                    let t = i as f64 / n;
                    let u = 1.0 - t;
                    let (w0, w1, w2, w3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                    let p = (
                        w0 * o.0 + w1 * a.0 + w2 * b.0 + w3 * c.0,
                        w0 * o.1 + w1 * a.1 + w2 * b.1 + w3 * c.1,
                    );
                    if p != from {
                        to(from, p);
                    }
                    from = p;
                }
                (current, sides) = (c, sides + 2);
            }
            Segment::Close => {
                // One line that goes back to its start covers nothing new.
                if current != start && sides > 1 {
                    to(current, start);
                }
                (current, sides) = (start, 0);
            }
        }
    }
}
