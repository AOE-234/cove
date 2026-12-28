use super::*;

struct Brute<'a> {
    scene: &'a Scene,
}

impl Brute<'_> {
    pub(super) fn inside(lines: &[Line], rule: Rule, x: f64, y: f64) -> bool {
        let mut winding = 0;
        for l in lines {
            for (a, b) in l.points.iter().zip(l.points.iter().cycle().skip(1)) {
                if (a.1 <= y) != (b.1 <= y) && a.0 + (y - a.1) * (b.0 - a.0) / (b.1 - a.1) <= x {
                    winding += if a.1 <= y { 1 } else { -1 };
                }
            }
        }
        rule.holds(winding)
    }

    pub(super) fn form(
        &self,
        id: usize,
        m: &Matrix,
        x: f64,
        y: f64,
        from: (f32, f32, Blend, f32),
        mut below: Rgba,
    ) -> Rgba {
        let form = &self.scene.forms[id];
        let corners = Line {
            points: form.bbox.corners().map(|(x, y)| m.apply(x, y)).to_vec(),
            closed: true,
        };
        if !Self::inside(&[corners], Rule::NonZero, x, y) {
            return below;
        }
        let tolerance = 0.05 / 4.0;
        for item in &form.items {
            let s = &item.state;
            let mask = match &s.mask {
                None => from.3,
                Some(None) => 1.0,
                Some(Some(k)) => {
                    let c = self.form(
                        k.form,
                        &k.matrix.then(m),
                        x,
                        y,
                        (1.0, 1.0, Blend::Normal, 1.0),
                        [0.0; 4],
                    );
                    if k.luminosity {
                        lum([c[0], c[1], c[2]])
                    } else {
                        c[3]
                    }
                }
            };
            let state = (
                s.fill_alpha.unwrap_or(from.0),
                s.stroke_alpha.unwrap_or(from.1),
                s.blend.unwrap_or(from.2),
                mask,
            );
            if !item
                .clips
                .iter()
                .all(|(p, r)| Self::inside(&flatten(p, m, tolerance).unwrap(), *r, x, y))
            {
                continue;
            }
            let own = item.matrix.then(m);
            match &item.kind {
                Kind::Form(c) if self.scene.forms[*c].group.is_none() => {
                    below = self.form(*c, &own, x, y, state, below)
                }
                Kind::Form(c) => {
                    let g = self.form(*c, &own, x, y, (1.0, 1.0, Blend::Normal, 1.0), [0.0; 4]);
                    below = state.2.over(below, g.map(|v| v * state.0 * mask));
                }
                Kind::Shape {
                    path,
                    rule,
                    stroke: pen,
                    paint,
                } => {
                    let (stretch, _) = own.stretch();
                    let lines = match pen {
                        None => flatten(path, &own, tolerance).unwrap(),
                        Some(pen) => {
                            let mut out = stroke(
                                &flatten(path, &Matrix::IDENTITY, tolerance / stretch).unwrap(),
                                pen,
                                tolerance / stretch,
                            );
                            out.iter_mut()
                                .flat_map(|l| &mut l.points)
                                .for_each(|p| *p = own.apply(p.0, p.1));
                            out
                        }
                    };
                    if !Self::inside(
                        &lines,
                        if pen.is_some() { Rule::NonZero } else { *rule },
                        x,
                        y,
                    ) {
                        continue;
                    }
                    let c = match paint {
                        Paint::Solid(c) => [c[0], c[1], c[2], 1.0],
                        Paint::Pattern(p, tint) => self.pattern(*p, *tint, m, x, y),
                        Paint::Shading(s, _) => {
                            let (u, v) = s.matrix().then(&own).invert().unwrap().apply(x, y);
                            let (mut out, mut inside) = (vec![Vec::new(); 3], Vec::new());
                            s.colours(&[(u, v)], &mut out, &mut inside).unwrap();
                            if !inside[0] {
                                continue;
                            }
                            [out[0][0] as f32, out[1][0] as f32, out[2][0] as f32, 1.0]
                        }
                    };
                    let alpha = if pen.is_some() { state.1 } else { state.0 };
                    below = state.2.over(below, c.map(|v| v * alpha * mask));
                }
            }
        }
        below
    }

    fn pattern(&self, id: usize, tint: [f32; 3], m: &Matrix, x: f64, y: f64) -> Rgba {
        let p = &self.scene.patterns[id];
        let m = p.matrix.then(m);
        let (u, v) = m.invert().unwrap().apply(x, y);
        let (i, j) = ((u / p.step.0).floor() as i64, (v / p.step.1).floor() as i64);
        let mut c = [0.0; 4];
        for j in j - 4..=j + 4 {
            for i in i - 4..=i + 4 {
                let at = Matrix::translate(i as f64 * p.step.0, j as f64 * p.step.1).then(&m);
                let g = self.form(p.cell, &at, x, y, (1.0, 1.0, Blend::Normal, 1.0), [0.0; 4]);
                c = Blend::Normal.over(
                    c,
                    if p.coloured {
                        g
                    } else {
                        [tint[0] * g[3], tint[1] * g[3], tint[2] * g[3], g[3]]
                    },
                );
            }
        }
        c
    }
}

pub(super) fn brute(s: &Scene, ctm: &Matrix, w: usize, h: usize) -> Vec<Rgba> {
    let grid = Grid::new(0, 0, w, h, Q);
    let b = Brute { scene: s };
    let layer = par::map(grid.rows, |row| {
        (0..grid.cols)
            .map(|col| {
                b.form(
                    0,
                    ctm,
                    grid.x(row, col),
                    grid.y(row),
                    (1.0, 1.0, Blend::Normal, 1.0),
                    [0.0; 4],
                )
            })
            .collect::<Vec<_>>()
    });
    let mut out = Vec::new();
    average(&layer.concat(), &grid, |c| out.push(c));
    out
}
