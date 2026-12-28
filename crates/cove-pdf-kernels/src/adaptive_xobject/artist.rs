//! Shapes on one grid: which samples lie inside of a path and its clip.
//!
//! A polygon whose coordinates are too large to scan is measured from the centre of the grid, found in the
//! shape's own space, so that nearby detail keeps its digits. It is only usable if no side may pass closer than
//! the error of its position: then all of the grid is inside, or none. Strokes are widened in their own space,
//! where the pen is round.

use super::*;

/// Draws into one grid.
///
/// - `pixel`: Pixels of the page per unit of the grid: one on the page, a texel's share in a stored picture.
pub(super) struct Artist<'a> {
    pub(super) s: &'a Shared<'a>,
    pub(super) grid: Grid,
    pixel: f64,
    budget: usize,
    crossings: Vec<Vec<(f64, i32)>>,
}

pub(super) type Failed = Option<()>;

impl<'a> Artist<'a> {
    pub(super) fn new(s: &'a Shared<'a>, grid: Grid, pixel: f64) -> Self {
        Self {
            s,
            grid,
            pixel,
            budget: BUDGET,
            crossings: vec![Vec::new(); grid.rows],
        }
    }

    /// The longer side of a box, in pixels of the page.
    pub(super) fn size(&self, r: &Rect, m: &Matrix) -> f64 {
        (r.width() * m.a.hypot(m.b)).max(r.height() * m.c.hypot(m.d)) * self.pixel
    }

    pub(super) fn whole(&self) -> Clip {
        Clip {
            top: 0,
            spans: vec![(0, self.grid.cols as u32); self.grid.rows],
            mask: None,
        }
    }

    pub(super) fn spend(&mut self) -> Failed {
        self.budget = self.budget.checked_sub(1)?;
        (!self.s.failed.load(Ordering::Relaxed)).then_some(())
    }

    fn convex(&self, points: &[(f64, f64)], clip: &Clip) -> Clip {
        let (top, bottom) = points
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |r, p| {
                (r.0.min(p.1), r.1.max(p.1))
            });
        let from = self.grid.row_at(top).max(clip.top);
        let to = self
            .grid
            .row_at(bottom)
            .min(clip.top + clip.spans.len())
            .max(from);
        let mut spans = Vec::with_capacity(to - from);
        for row in from..to {
            let y = self.grid.y(row);
            let (mut a, mut b) = (f64::INFINITY, f64::NEG_INFINITY);
            for (i, p) in points.iter().enumerate() {
                let q = points[(i + 1) % points.len()];
                if (p.1 <= y) != (q.1 <= y) {
                    let x = p.0 + (y - p.1) * (q.0 - p.0) / (q.1 - p.1);
                    (a, b) = (a.min(x), b.max(x));
                }
            }
            let old = clip.spans[row - clip.top];
            spans.push(if a < b {
                (
                    old.0.max(self.grid.first(row, a) as u32),
                    old.1.min(self.grid.first(row, b) as u32),
                )
            } else {
                (0, 0)
            });
        }
        Clip {
            top: from,
            spans,
            mask: clip.mask.clone(),
        }
    }

    pub(super) fn boxed(&self, r: &Rect, m: &Matrix, clip: &Clip) -> Option<Clip> {
        if let Some(back) = m.invert() {
            let margin = 1e-9 * r.x0.abs().max(r.x1.abs()).max(r.y0.abs()).max(r.y1.abs());
            let holds = |(x, y): (f64, f64)| {
                x > r.x0 + margin && x < r.x1 - margin && y > r.y0 + margin && y < r.y1 - margin
            };
            if self
                .grid
                .rect()
                .corners()
                .into_iter()
                .all(|(x, y)| holds(back.apply(x, y)))
            {
                return Some(clip.clone());
            }
        }
        let points = r.corners().map(|(x, y)| m.apply(x, y));
        if points.iter().all(|p| p.0.abs() < FAR && p.1.abs() < FAR) {
            return Some(self.convex(&points, clip));
        }
        let line = Line {
            points: r.corners().to_vec(),
            closed: true,
        };
        let inside = self.settled(std::slice::from_ref(&line), Rule::NonZero, m, 0.0)?;
        Some(if inside {
            clip.clone()
        } else {
            Clip {
                top: clip.top,
                spans: Vec::new(),
                mask: None,
            }
        })
    }

    fn settled(&self, lines: &[Line], rule: Rule, m: &Matrix, loose: f64) -> Option<bool> {
        let back = m.invert()?;
        let (cx, cy) = self.grid.centre();
        let c = back.apply(cx, cy);
        let place = |p: (f64, f64)| {
            let (dx, dy) = (p.0 - c.0, p.1 - c.1);
            (dx * m.a + dy * m.c, dx * m.b + dy * m.d)
        };
        let r = self.grid.rect();
        let reach = (r.width().hypot(r.height()) / 2.0).max(1.0);
        let mut winding = 0;
        for l in lines {
            for (i, &p) in l.points.iter().enumerate() {
                let (a, b) = (place(p), place(l.points[(i + 1) % l.points.len()]));
                let size = a.0.abs().max(a.1.abs()).max(b.0.abs()).max(b.1.abs());
                let len = (b.0 - a.0).hypot(b.1 - a.1);
                let error = size * 1e-14 + loose;
                let t = if len > 0.0 {
                    (-(a.0 * (b.0 - a.0) + a.1 * (b.1 - a.1)) / len / len).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                if (a.0 + t * (b.0 - a.0)).hypot(a.1 + t * (b.1 - a.1)) <= reach + error {
                    return None;
                }
                if (a.1 <= 0.0) != (b.1 <= 0.0) && a.0 - a.1 * (b.0 - a.0) / (b.1 - a.1) < 0.0 {
                    winding += if a.1 <= 0.0 { 1 } else { -1 };
                }
            }
        }
        Some(rule.holds(winding))
    }

    /// Scans a shape and calls `f(row, from, to)` for its runs of samples inside `clip`. Without lines it is everywhere.
    pub(super) fn scan(
        &mut self,
        lines: Option<&[Line]>,
        rule: Rule,
        clip: &Clip,
        mut f: impl FnMut(usize, usize, usize),
    ) {
        let (from, to) = (clip.top, clip.top + clip.spans.len());
        let Some(lines) = lines else {
            clip.spans
                .iter()
                .enumerate()
                .filter(|(_, s)| s.0 < s.1)
                .for_each(|(i, s)| f(from + i, s.0 as usize, s.1 as usize));
            return;
        };
        for l in lines {
            for (i, &p) in l.points.iter().enumerate() {
                let q = l.points[(i + 1) % l.points.len()];
                let (a, b, dir) = if p.1 <= q.1 { (p, q, 1) } else { (q, p, -1) };
                let (first, last) = (
                    self.grid.row_at(a.1).max(from),
                    self.grid.row_at(b.1).min(to),
                );
                let slope = (b.0 - a.0) / (b.1 - a.1);
                for row in first..last {
                    self.crossings[row].push((a.0 + (self.grid.y(row) - a.1) * slope, dir));
                }
            }
        }
        for row in from..to {
            let cross = &mut self.crossings[row];
            let (lo, hi) = clip.spans[row - from];
            if lo < hi {
                cross.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
                let (mut winding, mut begin) = (0, 0);
                for &(x, dir) in cross.iter() {
                    let was = rule.holds(winding);
                    winding += dir;
                    match (was, rule.holds(winding)) {
                        (false, true) => begin = self.grid.first(row, x).max(lo as usize),
                        (true, false) => {
                            let end = self.grid.first(row, x).min(hi as usize);
                            if begin < end {
                                f(row, begin, end);
                            }
                        }
                        _ => {}
                    }
                }
            }
            cross.clear();
        }
    }

    /// Calls `f` for the runs of `clip` itself, the mask taken into account.
    pub(super) fn runs(clip: &Clip, cols: usize, mut f: impl FnMut(usize, usize, usize)) {
        for (i, &(a, b)) in clip.spans.iter().enumerate().filter(|(_, s)| s.0 < s.1) {
            masked(
                clip.mask.as_deref(),
                cols,
                clip.top + i,
                a as usize,
                b as usize,
                &mut f,
            );
        }
    }

    /// The flattened outline of a shape (its strokes included) on the grid, or whether it fills all or nothing.
    pub(super) fn outline(
        &mut self,
        path: &[Segment],
        pen: Option<&Stroke>,
        rule: Rule,
        m: &Matrix,
    ) -> Option<Result<(Vec<Line>, Rule), bool>> {
        let (stretch, _) = m.stretch();
        let mut bounds = Bounds::NONE;
        for s in path {
            match s {
                Segment::Move(p) | Segment::Line(p) => bounds.add(*p),
                Segment::Curve(a, b, c) => [a, b, c].into_iter().for_each(|p| bounds.add(*p)),
                Segment::Close => {}
            }
        }
        let reach = bounds.0.iter().fold(0.0f64, |r, v| r.max(v.abs()));
        let extent = reach * stretch;
        let tolerance = 0.05 / self.grid.q.down as f64;
        let mut near = None;
        if let Some(back) = m.invert() {
            let mut grid = Bounds::NONE;
            self.grid
                .rect()
                .corners()
                .into_iter()
                .for_each(|(x, y)| grid.add(back.apply(x, y)));
            let margin = pen.map_or(0.0, |p| p.width * p.miter.max(2.0))
                + (reach + grid.0.iter().fold(0.0f64, |r, v| r.max(v.abs()))) * 1e-12;
            if grid.apart(&bounds, margin) {
                return Some(Err(false));
            }
            let [x0, y0, x1, y1] = grid.0;
            let margin = margin + 2.0 * tolerance / stretch;
            near = Some(Rect::new(
                x0 - margin,
                y0 - margin,
                x1 + margin,
                y1 + margin,
            ));
        }
        let near = near.as_ref();
        if extent < FAR {
            if let Some(pen) = pen {
                let lines = flatten_near(path, &Matrix::IDENTITY, tolerance / stretch, near)?;
                let mut out = stroke(&lines, pen, tolerance / stretch);
                for p in out.iter_mut().flat_map(|l| &mut l.points) {
                    *p = m.apply(p.0, p.1);
                }
                return Some(Ok((out, Rule::NonZero)));
            }
            let r = self.grid.rect();
            let lines = flatten_near(
                path,
                m,
                tolerance,
                Some(&Rect::new(r.x0 - 1.0, r.y0 - 1.0, r.x1 + 1.0, r.y1 + 1.0)),
            )?;
            let simple = extent > 4.0 * r.width()
                && lines.iter().map(|l| l.points.len()).sum::<usize>() < 64;
            return Some(
                match simple
                    .then(|| self.settled(&lines, rule, &Matrix::IDENTITY, 2.0 * tolerance))
                    .flatten()
                {
                    Some(all) => Err(all),
                    None => Ok((lines, rule)),
                },
            );
        }
        let lines = flatten_near(path, &Matrix::IDENTITY, tolerance / stretch, near)?;
        let (lines, rule) = match pen {
            Some(pen) => (stroke(&lines, pen, tolerance / stretch), Rule::NonZero),
            None => (lines, rule),
        };
        self.settled(&lines, rule, m, 2.0 * tolerance).map(Err)
    }

    pub(super) fn clipped(
        &mut self,
        path: &[Segment],
        rule: Rule,
        m: &Matrix,
        clip: &Clip,
    ) -> Option<Clip> {
        let (lines, rule) = match self.outline(path, None, rule, m)? {
            Ok(l) => l,
            Err(true) => return Some(clip.clone()),
            Err(false) => {
                return Some(Clip {
                    top: clip.top,
                    spans: Vec::new(),
                    mask: None,
                });
            }
        };
        let cols = self.grid.cols;
        let mut mask = vec![false; cols * self.grid.rows];
        let mut spans = vec![(u32::MAX, 0u32); clip.spans.len()];
        let old = clip.mask.clone();
        self.scan(Some(&lines), rule, clip, |row, a, b| {
            masked(old.as_deref(), cols, row, a, b, &mut |row, a, b| {
                mask[row * cols + a..row * cols + b].fill(true);
                let s = &mut spans[row - clip.top];
                *s = (s.0.min(a as u32), s.1.max(b as u32));
            });
        });
        Some(Clip {
            top: clip.top,
            spans: spans
                .into_iter()
                .map(|s| if s.0 < s.1 { s } else { (0, 0) })
                .collect(),
            mask: Some(Arc::new(mask)),
        })
    }
}

impl Artist<'_> {
    /// One shape without the state it is used with.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn alone(
        &mut self,
        layer: &mut [Rgba],
        form: usize,
        i: usize,
        ctm: &Matrix,
        plain: &Resolved,
        clip: &Clip,
        depth: usize,
    ) -> Failed {
        let scene = self.s.scene;
        let item = &scene.forms[form].items[i];
        let mut own;
        let mut clip = clip;
        for (path, rule) in &item.clips {
            own = self.clipped(path, *rule, ctm, clip)?;
            clip = &own;
        }
        let Kind::Shape {
            path,
            rule,
            stroke,
            paint,
        } = &item.kind
        else {
            return None;
        };
        let m = item.matrix.then(ctm);
        let (lines, rule) = match self.outline(path, stroke.as_ref(), *rule, &m)? {
            Ok((lines, rule)) => (Some(lines), rule),
            Err(true) => (None, Rule::NonZero),
            Err(false) => return Some(()),
        };
        self.paint(
            layer,
            lines.as_deref(),
            rule,
            paint,
            &m,
            ctm,
            1.0,
            plain,
            clip,
            depth,
        )
    }
}
