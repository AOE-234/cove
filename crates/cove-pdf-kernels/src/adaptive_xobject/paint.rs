//! Fills what a clip leaves with a colour, a shading, a pattern or a stored picture.
//!
//! Around its box the border of a stored picture goes on: the clip cuts exactly there, and fading out before it
//! would let the page show between neighbours. Where many texels share a pixel, and many samples read them, the
//! nearest texel will do.
//!
//! An uncoloured cell is a stencil: its own colours do not count, only what it covers. Coordinates up to `FAR`
//! are placed to a thousandth of a pixel or better.

use super::*;

impl<'a> Artist<'a> {
    fn texture(
        &self,
        clip: &Clip,
        level: &(usize, Vec<Rgba>),
        to: &Matrix,
        wrap: bool,
        mut lay: impl FnMut(Rgba, usize),
    ) {
        let (side, texels) = level;
        let (cols, grid) = (self.grid.cols, self.grid);
        const ONE: f64 = 4294967296.0;
        let scale = *side as f64;
        let (du, dv) = (
            to.a / grid.q.across as f64 * scale,
            to.b / grid.q.across as f64 * scale,
        );
        let fine = grid.q.down >= MANY && du.hypot(dv) * grid.q.across as f64 >= MANY as f64;
        let (n, last) = (*side, *side as i64 - 1);
        let back = if fine { 0.0 } else { 0.5 };
        let start = |v: f64| {
            (((if wrap {
                v.rem_euclid(1.0)
            } else {
                v.clamp(-1e4, 1e4)
            }) * scale
                - back)
                * ONE) as i64
        };
        let step = |v: f64| {
            if wrap {
                (v % scale * ONE) as i64
            } else {
                (v.clamp(-1e5, 1e5) * ONE) as i64
            }
        };
        let (du, dv) = (step(du), step(dv));
        let put = |i: i64| if wrap { i & last } else { i.clamp(0, last) } as usize;
        Self::runs(clip, cols, |row, a, b| {
            let (u, v) = to.apply(grid.x(row, a), grid.y(row));
            let (mut u, mut v) = (start(u), start(v));
            for p in row * cols + a..row * cols + b {
                let (x, y) = (u >> 32, v >> 32);
                if fine {
                    lay(texels[put(y) * n + put(x)], p);
                } else {
                    let (x0, x1, y0, y1) = (put(x), put(x + 1), put(y) * n, put(y + 1) * n);
                    let four = [
                        texels[y0 + x0],
                        texels[y0 + x1],
                        texels[y1 + x0],
                        texels[y1 + x1],
                    ];
                    if four.iter().any(|c| c[3] > 0.0) {
                        let part = |v: i64| (v as u32 >> 8) as f32 / 16777216.0;
                        let (fx, fy) = (part(u), part(v));
                        let (wa, wb, wc, wd) = (
                            (1.0 - fx) * (1.0 - fy),
                            fx * (1.0 - fy),
                            (1.0 - fx) * fy,
                            fx * fy,
                        );
                        lay(
                            std::array::from_fn(|k| {
                                four[0][k] * wa
                                    + four[1][k] * wb
                                    + four[2][k] * wc
                                    + four[3][k] * wd
                            }),
                            p,
                        );
                    }
                }
                u = u.wrapping_add(du);
                v = v.wrapping_add(dv);
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint(
        &mut self,
        layer: &mut [Rgba],
        lines: Option<&[Line]>,
        rule: Rule,
        paint: &Paint,
        m: &Matrix,
        ctm: &Matrix,
        alpha: f32,
        state: &Resolved,
        clip: &Clip,
        depth: usize,
    ) -> Failed {
        let cols = self.grid.cols;
        let mask = clip.mask.clone();
        match paint {
            Paint::Solid(c) => {
                let c = [c[0] * alpha, c[1] * alpha, c[2] * alpha, alpha];
                let opaque = alpha == 1.0 && state.blend == Blend::Normal && state.mask.is_none();
                self.scan(lines, rule, clip, |row, a, b| {
                    masked(mask.as_deref(), cols, row, a, b, &mut |row, a, b| {
                        let run = row * cols + a..row * cols + b;
                        if opaque {
                            layer[run].fill(c);
                        } else {
                            run.for_each(|p| {
                                layer[p] = state.blend.over(layer[p], fade(c, state, p))
                            });
                        }
                    });
                });
                Some(())
            }
            Paint::Shading(shading, matrix) => {
                let back = shading
                    .matrix()
                    .then(&matrix.map_or(*m, |p| p.then(ctm)))
                    .invert()?;
                let mut points = Vec::new();
                let mut at = Vec::new();
                let grid = self.grid;
                let mut lay = |p: usize, c: [f32; 3]| {
                    layer[p] = state.blend.over(
                        layer[p],
                        fade([c[0] * alpha, c[1] * alpha, c[2] * alpha, alpha], state, p),
                    )
                };
                let mut coarse = None;
                self.scan(lines, rule, clip, |row, a, b| {
                    masked(mask.as_deref(), cols, row, a, b, &mut |row, a, b| {
                        let mut from = a;
                        if let Some(coarse) =
                            coarse.get_or_insert_with(|| Coarse::new(shading, &back, &grid, clip))
                        {
                            while from < b {
                                let end = b.min((from / CELL + 1) * CELL);
                                if !coarse.row(row, from, end, |col, c| lay(row * cols + col, c)) {
                                    points.extend(
                                        (from..end)
                                            .map(|col| back.apply(grid.x(row, col), grid.y(row))),
                                    );
                                    at.extend(row * cols + from..row * cols + end);
                                }
                                from = end;
                            }
                        } else {
                            points.extend(
                                (a..b).map(|col| back.apply(grid.x(row, col), grid.y(row))),
                            );
                            at.extend(row * cols + a..row * cols + b);
                        }
                    });
                });
                if points.is_empty() {
                    return Some(());
                }
                let (out, inside) = colors(shading, &points)?;
                at.iter()
                    .zip(&out)
                    .zip(&inside)
                    .filter(|(_, on)| **on)
                    .for_each(|((&p, c), _)| lay(p, *c));
                Some(())
            }
            Paint::Pattern(id, tint) => {
                let pattern = &self.s.scene.patterns[*id];
                let to_grid = pattern.matrix.then(ctm);
                let mut inner = Clip {
                    top: clip.top,
                    spans: vec![(0, 0); clip.spans.len()],
                    mask: None,
                };
                let mut runs = Vec::new();
                self.scan(lines, rule, clip, |row, a, b| {
                    masked(mask.as_deref(), cols, row, a, b, &mut |row, a, b| {
                        runs.push((row, a, b))
                    })
                });
                let single = runs.windows(2).all(|w| w[0].0 != w[1].0);
                let mut all = if single {
                    Vec::new()
                } else {
                    vec![false; cols * self.grid.rows]
                };
                for &(row, a, b) in &runs {
                    let s = &mut inner.spans[row - clip.top];
                    *s = if s.0 < s.1 {
                        (s.0.min(a as u32), s.1.max(b as u32))
                    } else {
                        (a as u32, b as u32)
                    };
                    if !single {
                        all[row * cols + a..row * cols + b].fill(true);
                    }
                }
                if !single {
                    inner.mask = Some(Arc::new(all));
                }
                if runs.is_empty() {
                    return Some(());
                }
                let direct = alpha == 1.0 && state.is_plain() && self.s.pure[pattern.cell];
                if direct {
                    return self.cells(layer, *id, *tint, &to_grid, &inner, depth);
                }
                let mut own = vec![[0.0; 4]; self.grid.cols * self.grid.rows];
                self.cells(&mut own, *id, *tint, &to_grid, &inner, depth)?;
                Self::runs(&inner, cols, |row, a, b| {
                    for p in row * cols + a..row * cols + b {
                        let c = own[p].map(|v| v * alpha);
                        layer[p] = state.blend.over(layer[p], fade(c, state, p));
                    }
                });
                Some(())
            }
        }
    }

    fn cells(
        &mut self,
        layer: &mut [Rgba],
        id: usize,
        tint: [f32; 3],
        m: &Matrix,
        clip: &Clip,
        depth: usize,
    ) -> Failed {
        let pattern = &self.s.scene.patterns[id];
        let cell = &self.s.scene.forms[pattern.cell];
        let step = (pattern.step.0.abs(), pattern.step.1.abs());
        let long = self.size(&Rect::new(0.0, 0.0, step.0, step.1), m);
        let back = m.invert()?;
        let origin = (cell.bbox.x0, cell.bbox.y0);
        if long <= self.s.limit.cell {
            let texels = long * self.s.texels;
            let key = if pattern.coloured {
                [0; 3]
            } else {
                tint.map(f32::to_bits)
            };
            let stored = self
                .s
                .picture(Key::Cell(id, key, side(texels, MIN_CELL)), depth)?;
            let picture = stored.get()?.as_ref()?;
            let level = picture.level(texels);
            let to = back
                .then(&Matrix::translate(-origin.0, -origin.1))
                .then(&Matrix::scale(1.0 / step.0, 1.0 / step.1));
            self.texture(clip, level, &to, true, |c, p| {
                layer[p] = if c[3] == 1.0 {
                    c
                } else {
                    Blend::Normal.over(layer[p], c)
                }
            });
            return Some(());
        }
        let mut seen = Rect {
            x0: f64::INFINITY,
            y0: f64::INFINITY,
            x1: f64::NEG_INFINITY,
            y1: f64::NEG_INFINITY,
        };
        for (i, &(a, b)) in clip.spans.iter().enumerate().filter(|(_, s)| s.0 < s.1) {
            let row = clip.top + i;
            for col in [a as usize, b as usize - 1] {
                let (x, y) = back.apply(self.grid.x(row, col), self.grid.y(row));
                seen = Rect {
                    x0: seen.x0.min(x),
                    y0: seen.y0.min(y),
                    x1: seen.x1.max(x),
                    y1: seen.y1.max(y),
                };
            }
        }
        let range = |lo: f64, hi: f64, b0: f64, b1: f64, step: f64| {
            (
                ((lo - b1) / step).ceil() as i64,
                ((hi - b0) / step).floor() as i64,
            )
        };
        let (i0, i1) = range(seen.x0, seen.x1, cell.bbox.x0, cell.bbox.x1, step.0);
        let (j0, j1) = range(seen.y0, seen.y1, cell.bbox.y0, cell.bbox.y1, step.1);
        if (i1 - i0) as f64 * (j1 - j0) as f64 > BUDGET as f64 {
            return None;
        }
        for j in j0..=j1 {
            for i in i0..=i1 {
                self.spend()?;
                let at = if (i, j) == (0, 0) {
                    *m
                } else {
                    Matrix::translate(i as f64 * step.0, j as f64 * step.1).then(m)
                };
                self.cell(layer, id, tint, &at, clip, depth)?;
            }
        }
        Some(())
    }

    /// One cell of a pattern in place.
    pub(super) fn cell(
        &mut self,
        layer: &mut [Rgba],
        id: usize,
        tint: [f32; 3],
        at: &Matrix,
        clip: &Clip,
        depth: usize,
    ) -> Failed {
        let pattern = &self.s.scene.patterns[id];
        let cell = pattern.cell;
        if pattern.coloured {
            return if self.s.pure[cell] {
                self.form(layer, cell, at, &Resolved::PLAIN, clip, depth + 1)
            } else {
                self.group(layer, cell, at, &Resolved::PLAIN, clip, depth)
            };
        }
        let clip = self.boxed(&self.s.scene.forms[cell].bbox, at, clip)?;
        if clip.is_empty() {
            return Some(());
        }
        let mut own = vec![[0.0; 4]; self.grid.cols * self.grid.rows];
        self.form(&mut own, cell, at, &Resolved::PLAIN, &clip, depth + 1)?;
        Self::runs(&clip, self.grid.cols, |row, a, b| {
            for p in row * self.grid.cols + a..row * self.grid.cols + b {
                let k = own[p][3];
                layer[p] = Blend::Normal.over(layer[p], [tint[0] * k, tint[1] * k, tint[2] * k, k]);
            }
        });
        Some(())
    }

    /// Lays the stored picture of the box `area` over `layer`. The key's size is filled in here.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paste(
        &mut self,
        layer: &mut [Rgba],
        key: Key,
        area: &Rect,
        m: &Matrix,
        alpha: f32,
        state: &Resolved,
        clip: &Clip,
        depth: usize,
    ) -> Failed {
        let texels = self.size(area, m) * self.s.density(key);
        let key = match key {
            Key::Form(f, _) => Key::Form(f, side(texels, MIN_SIDE)),
            Key::Item(f, i, _) => Key::Item(f, i, side(texels, MIN_SIDE)),
            k => k,
        };
        let stored = self.s.picture(key, depth)?;
        let level = stored.get()?.as_ref()?.level(texels);
        let back = m.invert()?;
        let to = back
            .then(&Matrix::translate(-area.x0, -area.y0))
            .then(&Matrix::scale(1.0 / area.width(), 1.0 / area.height()));
        self.texture(clip, level, &to, false, |c, p| {
            if c[3] > 0.0 {
                layer[p] = state
                    .blend
                    .over(layer[p], fade(c.map(|v| v * alpha), state, p));
            }
        });
        Some(())
    }
}

/// Coordinates up to here are placed to a thousandth of a pixel or better.
pub(super) const FAR: f64 = 1e10;

#[inline]
pub(super) fn fade(c: Rgba, state: &Resolved, p: usize) -> Rgba {
    state.mask.as_ref().map_or(c, |m| c.map(|v| v * m[p]))
}
