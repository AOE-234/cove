use super::*;
use crate::shading::{Function, Geometry};
use crate::test_rng::Rng;
use crate::vector::path::{Cap, Join, flatten};

/// The recursion itself, for one point: no tiles, no spans, no pictures.
struct Brute<'a> {
    scene: &'a Scene,
}

impl Brute<'_> {
    fn inside(lines: &[Line], rule: Rule, x: f64, y: f64) -> bool {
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

    fn form(&self, id: usize, m: &Matrix, x: f64, y: f64, from: (f32, f32, Blend, f32), mut below: Rgba) -> Rgba {
        let form = &self.scene.forms[id];
        let corners = Line { points: form.bbox.corners().map(|(x, y)| m.apply(x, y)).to_vec(), closed: true };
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
                    let c = self.form(k.form, &k.matrix.then(m), x, y, (1.0, 1.0, Blend::Normal, 1.0), [0.0; 4]);
                    if k.luminosity { lum([c[0], c[1], c[2]]) } else { c[3] }
                }
            };
            let state = (s.fill_alpha.unwrap_or(from.0), s.stroke_alpha.unwrap_or(from.1), s.blend.unwrap_or(from.2), mask);
            if !item.clips.iter().all(|(p, r)| Self::inside(&flatten(p, m, tolerance).unwrap(), *r, x, y)) {
                continue;
            }
            let own = item.matrix.then(m);
            match &item.kind {
                Kind::Form(c) if self.scene.forms[*c].group.is_none() => below = self.form(*c, &own, x, y, state, below),
                Kind::Form(c) => {
                    let g = self.form(*c, &own, x, y, (1.0, 1.0, Blend::Normal, 1.0), [0.0; 4]);
                    below = state.2.over(below, g.map(|v| v * state.0 * mask));
                }
                Kind::Shape { path, rule, stroke: pen, paint } => {
                    let (stretch, _) = own.stretch();
                    let lines = match pen {
                        None => flatten(path, &own, tolerance).unwrap(),
                        Some(pen) => {
                            let mut out = stroke(&flatten(path, &Matrix::IDENTITY, tolerance / stretch).unwrap(), pen, tolerance / stretch);
                            out.iter_mut().flat_map(|l| &mut l.points).for_each(|p| *p = own.apply(p.0, p.1));
                            out
                        }
                    };
                    if !Self::inside(&lines, if pen.is_some() { Rule::NonZero } else { *rule }, x, y) {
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
                c = Blend::Normal.over(c, if p.coloured { g } else { [tint[0] * g[3], tint[1] * g[3], tint[2] * g[3], g[3]] });
            }
        }
        c
    }
}

const SIZE: f64 = 100.0;

fn boxed() -> Rect {
    Rect::new(0.0, 0.0, SIZE, SIZE)
}

fn shape(rng: &mut Rng) -> Vec<Segment> {
    let mut p = || (rng.real(-10.0, 110.0), rng.real(-10.0, 110.0));
    let mut path = vec![Segment::Move(p()), Segment::Line(p()), Segment::Curve(p(), p(), p()), Segment::Line(p()), Segment::Close];
    if rng.below(3) == 0 {
        let (x, y, w) = (rng.real(0.0, 60.0), rng.real(0.0, 60.0), rng.real(10.0, 50.0));
        path = vec![Segment::Move((x, y)), Segment::Line((x + w, y)), Segment::Line((x + w, y + w)), Segment::Line((x, y + w)), Segment::Close];
    }
    path
}

fn colour(rng: &mut Rng) -> [f32; 3] {
    [rng.unit() as f32, rng.unit() as f32, rng.unit() as f32]
}

const MODES: [Blend; 6] = [Blend::Normal, Blend::Multiply, Blend::Screen, Blend::Difference, Blend::Luminosity, Blend::SoftLight];

/// A random acyclic scene: each form uses only later ones, several times over.
fn scene(rng: &mut Rng, levels: usize) -> Scene {
    let ramp = Function::Exponential { domain: (0.0, 1.0), c0: vec![1.0, 0.2, 0.0], c1: vec![0.0, 0.4, 1.0], n: 1.5 };
    let geometry = Geometry::Circles { from: (50.0, 50.0, 0.0), to: (50.0, 50.0, 60.0), domain: (0.0, 1.0), extend: (true, false) };
    let shading = Arc::new(Shading { geometry, function: ramp });
    let mut s = Scene::default();
    for level in 0..levels {
        let last = level + 1 == levels;
        let mut items = Vec::new();
        for i in 0..2 + rng.below(3) {
            let state = State {
                fill_alpha: (rng.below(3) == 0).then(|| rng.real(0.3, 1.0) as f32),
                stroke_alpha: (rng.below(5) == 0).then(|| rng.real(0.3, 1.0) as f32),
                blend: (rng.below(3) == 0).then(|| MODES[rng.below(6)]),
                mask: (rng.below(8) == 0 && !last).then(|| Some(SoftMask { form: levels - 1, matrix: Matrix::new(1.1, 0.1, 0.0, 0.9, 3.0, 2.0), luminosity: rng.below(2) == 0 })),
            };
            let clips = if rng.below(4) == 0 { vec![(shape(rng), Rule::EvenOdd)] } else { Vec::new() };
            let (a, k) = (rng.real(0.0, 6.3), rng.real(0.3, 0.7));
            let matrix = Matrix::new(k * a.cos(), k * a.sin(), -k * a.sin(), k * a.cos(), rng.real(20.0, 70.0), rng.real(20.0, 70.0));
            let paint = match rng.below(4) {
                0 => Paint::Shading(Arc::clone(&shading), None),
                1 if !last => {
                    s.patterns.push(Pattern {
                        cell: level + 1 + rng.below(levels - level - 1),
                        matrix: Matrix::new(0.3 * k, 0.05, -0.08, 0.3, rng.real(0.0, 9.0), 4.0),
                        step: if rng.below(2) == 0 { (SIZE, SIZE) } else { (SIZE * 0.6, -SIZE * 1.2) },
                        coloured: rng.below(3) > 0,
                    });
                    Paint::Pattern(s.patterns.len() - 1, colour(rng))
                }
                _ => Paint::Solid(colour(rng)),
            };
            let pen = Stroke { width: rng.real(1.0, 8.0), cap: Cap::Round, join: Join::Round, miter: 4.0 };
            let kind = if !last && (i == 0 || rng.below(3) == 0) {
                Kind::Form(level + 1 + rng.below(levels - level - 1))
            } else {
                Kind::Shape { path: shape(rng), rule: Rule::NonZero, stroke: (rng.below(4) == 0).then_some(pen), paint }
            };
            items.push(Item { matrix: if matches!(kind, Kind::Form(_)) { matrix } else { Matrix::IDENTITY }, clips, state, kind });
        }
        let group = (rng.below(2) == 0).then_some(Group { isolated: true, knockout: false });
        s.forms.push(Form { bbox: boxed(), items, group });
    }
    s
}

const Q: Quality = Quality { across: 2, down: 4 };

fn brute(s: &Scene, ctm: &Matrix, w: usize, h: usize) -> Vec<Rgba> {
    let grid = Grid::new(0, 0, w, h, Q);
    let b = Brute { scene: s };
    let layer = par::map(grid.rows, |row| (0..grid.cols).map(|col| b.form(0, ctm, grid.x(row, col), grid.y(row), (1.0, 1.0, Blend::Normal, 1.0), [0.0; 4])).collect::<Vec<_>>());
    let mut out = Vec::new();
    average(&layer.concat(), &grid, |c| out.push(c));
    out
}

fn difference(a: &[Rgba], b: &[Rgba]) -> (f32, f32) {
    let each: Vec<f32> = a.as_flattened().iter().zip(b.as_flattened()).map(|(a, b)| (a - b).abs() * 255.0).collect();
    (each.iter().sum::<f32>() / each.len() as f32, each.iter().copied().fold(0.0, f32::max))
}

/// Drawn in place, every pixel equals the recursion evaluated point by point.
#[test]
fn random_scenes_equal_the_recursion() {
    let mut rng = Rng::new(99);
    let mut patterns = 0;
    for round in 0..40 {
        let s = scene(&mut rng, 2 + round % 4);
        patterns += s.patterns.len();
        let ctm = Matrix::new(0.45, 0.05, 0.08, -0.5, -2.0, 50.0);
        let got = render_with(&s, 0, &ctm, 40, 45, Q, Stored { form: 0.0, cell: 0.0 }).expect("within the conditions");
        let (_, worst) = difference(&got, &brute(&s, &ctm, 40, 45));
        assert!(worst < 0.02, "round {round}: {worst} levels");
    }
    assert!(patterns > 20);
}

/// Stored pictures change nothing one would see.
#[test]
fn stored_pictures_stay_close() {
    let mut rng = Rng::new(123);
    let mut total = 0.0;
    for round in 0..12 {
        let s = scene(&mut rng, 3 + round % 3);
        let ctm = Matrix::new(0.45, 0.05, 0.08, -0.5, -2.0, 50.0);
        let got = render(&s, 0, &ctm, 40, 45, Quality { across: 8, down: 16 }).expect("within the conditions");
        let exact = render_with(&s, 0, &ctm, 40, 45, Quality { across: 8, down: 16 }, Stored { form: 0.0, cell: 0.0 }).expect("within the conditions");
        let (mean, _) = difference(&got, &exact);
        assert!(mean < 1.5, "round {round}: {mean}");
        total += mean;
    }
    assert!(total / 12.0 < 0.6, "{total}");
}

/// Shadings that change slowly are told from a few points: with a jump, with a hole, and where they end.
#[test]
fn shadings_match_their_functions_at_every_sample() {
    let ramp = |a: f64, b: f64, n| Function::Exponential { domain: (0.0, 1.0), c0: vec![a, 1.0, b], c1: vec![b, 0.2, a], n };
    let jump = || Function::Stitching { domain: (0.0, 1.0), bounds: vec![0.6], encode: vec![(0.0, 1.0), (0.0, 1.0)], parts: vec![ramp(0.0, 0.7, 1.5), ramp(1.0, 0.3, 1.0)] };
    let circles = |from, to, extend| Geometry::Circles { from, to, domain: (0.0, 1.0), extend };
    let geometries = [
        Geometry::Axis { from: (10.0, 5.0), to: (50.0, 40.0), domain: (0.0, 1.0), extend: (false, true) },
        circles((30.0, 30.0, 0.0), (28.0, 33.0, 30.0), (false, false)),
        circles((30.0, 30.0, 6.0), (28.0, 33.0, 30.0), (false, true)),
        circles((10.0, 30.0, 3.0), (48.0, 33.0, 9.0), (true, true)),
    ];
    let q = Quality { across: 4, down: 4 };
    for (i, geometry) in geometries.into_iter().enumerate() {
        let shading = Arc::new(Shading { geometry, function: jump() });
        assert_eq!(shading.is_plain(), i != 2);
        let paint = Paint::Shading(Arc::clone(&shading), Some(Matrix::IDENTITY));
        let path = vec![Segment::Move((-9.0, -9.0)), Segment::Line((99.0, -9.0)), Segment::Line((99.0, 99.0)), Segment::Line((-9.0, 99.0)), Segment::Close];
        let item = Item { matrix: Matrix::IDENTITY, clips: Vec::new(), state: State::default(), kind: Kind::Shape { path, rule: Rule::NonZero, stroke: None, paint } };
        let s = Scene { forms: vec![Form { bbox: Rect::new(-9.0, -9.0, 99.0, 99.0), items: vec![item], group: None }], patterns: Vec::new() };
        let got = render(&s, 0, &Matrix::IDENTITY, 64, 64, q).expect("drawn");
        let grid = Grid::new(0, 0, 64, 64, q);
        let points: Vec<_> = (0..256 * 256).map(|p| (grid.x(p / 256, p % 256), grid.y(p / 256))).collect();
        let (colours, inside) = colors(&shading, &points).expect("valid");
        let layer: Vec<Rgba> = colours.iter().zip(&inside).map(|(c, on)| if *on { [c[0], c[1], c[2], 1.0] } else { [0.0; 4] }).collect();
        let mut want = Vec::new();
        average(&layer, &grid, |c| want.push(c));
        let (mean, worst) = difference(&got, &want);
        assert!(mean < 0.1 && worst < 0.5, "{i}: {mean} {worst}");
    }
}

/// Two patterns a level, each filled with both of the next: 2^depth paths, 100^depth cells.
fn nested_patterns(depth: usize) -> Scene {
    let mut s = Scene::default();
    let rect = |x: f64, y: f64, w: f64, h: f64| vec![Segment::Move((x, y)), Segment::Line((x + w, y)), Segment::Line((x + w, y + h)), Segment::Line((x, y + h)), Segment::Close];
    let solid = |path, c| Item { matrix: Matrix::IDENTITY, clips: Vec::new(), state: State::default(), kind: Kind::Shape { path, rule: Rule::NonZero, stroke: None, paint: Paint::Solid(c) } };
    let filled = |path, p| Item { matrix: Matrix::IDENTITY, clips: Vec::new(), state: State::default(), kind: Kind::Shape { path, rule: Rule::NonZero, stroke: None, paint: Paint::Pattern(p, [0.0; 3]) } };
    for k in 0..=depth {
        for v in 0..2 {
            let mut items = if k < depth {
                vec![filled(rect(-10.0, -70.0, 50.0, 100.0), 2 * k + 2), filled(rect(40.0, -70.0, 50.0, 100.0), 2 * k + 3)]
            } else {
                vec![solid(rect(-10.0, -70.0, 100.0, 100.0), [1.0; 3])]
            };
            items.push(solid(rect(20.0, -60.0 + 9.0 * v as f64, 40.0, 50.0), [(k % 3) as f32 / 2.0, v as f32, (k % 5) as f32 / 4.0]));
            s.forms.push(Form { bbox: Rect::new(-10.0, -70.0, 90.0, 30.0), items, group: None });
            let (c, n) = (0.1 * 0.95, 0.1 * 0.31 * if v == 0 { 1.0 } else { -1.0 });
            s.patterns.push(Pattern { cell: 2 * k + v, matrix: if k == 0 { Matrix::scale(0.6, 0.6) } else { Matrix::new(c, n, -n, c, 0.0, 0.0) }, step: (100.0, 100.0), coloured: true });
        }
    }
    s.forms.push(Form { bbox: Rect::new(-100.0, -100.0, 100.0, 100.0), items: vec![filled(rect(-100.0, -100.0, 200.0, 200.0), 0)], group: None });
    s
}

/// Forty levels of patterns, plain and magnified 10^18 times, where only relative coordinates still have digits: a
/// magnified view of a self-similar tower must show the same as the level it reaches, seen directly.
#[test]
fn deep_patterns_survive_extreme_zoom() {
    let s = nested_patterns(40);
    let root = s.forms.len() - 1;
    let q = Quality { across: 2, down: 4 };
    let centre = |k: f64| Matrix::new(k, 0.0, 0.0, -k, 32.0, 32.0);
    let page = render(&s, root, &centre(0.32), 64, 64, q).expect("drawn");
    assert!(page.iter().all(|c| (c[3] - 1.0).abs() < 1e-4));
    let zoom = render(&s, root, &centre(1e18), 64, 64, q).expect("drawn");
    let colours: std::collections::HashSet<[u32; 3]> = zoom.iter().map(|c| [c[0], c[1], c[2]].map(|v| (v * 255.0) as u32)).collect();
    assert!(colours.len() > 20, "a flat picture");
    // The same view written as the cell it falls in: 17 levels down, turned 17 times.
    let turned = (0..17).fold(Matrix::scale(0.6 * 1e18, -0.6 * 1e18), |m, _| s.patterns[2].matrix.then(&m));
    let mut direct = nested_patterns(40);
    direct.patterns[34].matrix = Matrix { e: 0.0, f: 0.0, ..turned };
    if let Kind::Shape { paint, .. } = &mut direct.forms[root].items[0].kind {
        *paint = Paint::Pattern(34, [0.0; 3]);
    }
    direct.forms[root].bbox = Rect::new(-1e6, -1e6, 1e6, 1e6);
    if let Kind::Shape { path, .. } = &mut direct.forms[root].items[0].kind {
        *path = vec![Segment::Move((-1e5, -1e5)), Segment::Line((1e5, -1e5)), Segment::Line((1e5, 1e5)), Segment::Line((-1e5, 1e5)), Segment::Close];
    }
    let want = render(&direct, root, &Matrix::translate(32.0, 32.0), 64, 64, q).expect("drawn");
    let (mean, _) = difference(&zoom, &want);
    assert!(mean < 0.5, "{mean}");
}

/// Five copies of itself a level, turned and blended.
fn fractal(depth: usize) -> Scene {
    let mut s = Scene::default();
    for level in 0..depth {
        let at = |k: f64, x: f64, y: f64, blend, alpha| Item {
            matrix: Matrix::new(k * 0.998, k * 0.06, -k * 0.06, k * 0.998, x, y),
            clips: Vec::new(),
            state: State { blend: Some(blend), fill_alpha: Some(alpha), ..State::default() },
            kind: Kind::Form(level + 1),
        };
        let items = vec![
            at(0.5, 0.0, 0.0, Blend::Multiply, 0.75), at(0.5, 50.0, 0.0, Blend::Screen, 0.9), at(0.5, 0.0, 50.0, Blend::Luminosity, 0.85),
            at(0.5, 50.0, 50.0, Blend::Multiply, 0.75), at(0.48, 26.0, 26.0, Blend::Difference, 1.0),
        ];
        s.forms.push(Form { bbox: boxed(), items, group: Some(Group { isolated: true, knockout: false }) });
    }
    let mut rng = Rng::new(5);
    let item = |path, c| Item { matrix: Matrix::IDENTITY, clips: Vec::new(), state: State::default(), kind: Kind::Shape { path, rule: Rule::NonZero, stroke: None, paint: Paint::Solid(c) } };
    s.forms.push(Form { bbox: boxed(), items: vec![item(shape(&mut rng), [0.9, 0.5, 0.1]), item(shape(&mut rng), [0.1, 0.6, 0.8])], group: None });
    s
}

#[test]
fn deep_fans_of_forms_match_the_recursion() {
    let ctm = Matrix::scale(0.96, 0.96);
    // Shallow enough to follow every one of the 3,125 paths at 2,048 points a pixel.
    let off = |s: &Scene| {
        let exact = render_with(s, 0, &ctm, 96, 96, Quality { across: 32, down: 64 }, Stored { form: 0.0, cell: 0.0 }).expect("drawn");
        difference(&render(s, 0, &ctm, 96, 96, Quality { across: 8, down: 16 }).expect("drawn"), &exact).0
    };
    // Four copies side by side, down to 3 pixels: nothing is mixed, and nothing may show at the seams.
    let mut side_by_side = fractal(5);
    for form in &mut side_by_side.forms[..5] {
        form.items.truncate(4);
        for item in &mut form.items {
            item.state = State::default();
            item.matrix = Matrix { a: 0.5, b: 0.0, c: 0.0, d: 0.5, ..item.matrix };
        }
    }
    let mean = off(&side_by_side);
    assert!(mean < 1.2, "{mean}");
    // Blending is not linear. A stored picture blends averages of 1/16 of a pixel, as a page drawn with that many samples
    // would, and not single points; with five blend modes over each other at every level, that shows.
    let mean = off(&fractal(5));
    assert!(mean < 4.0, "{mean}");
    // 5^40 leaves.
    assert!(render(&fractal(40), 0, &ctm, 96, 96, Q).is_some());
}

#[test]
fn unsupported_scenes_are_left_to_the_caller() {
    let draw = |s: &Scene| render(s, 0, &Matrix::IDENTITY, 8, 8, Q).is_some();
    assert!(draw(&fractal(2)));
    let mut s = fractal(2);
    s.forms[2].items[0].kind = Kind::Form(1);
    assert!(!draw(&s), "a form inside itself");
    s.forms[2].items[0].kind = Kind::Form(77);
    assert!(!draw(&s), "a form that does not exist");
    let mut s = fractal(2);
    s.forms[1].group = Some(Group { isolated: false, knockout: false });
    assert!(!draw(&s), "blends with what is below a group that is not isolated");
    s.forms[1].group = Some(Group { isolated: true, knockout: true });
    assert!(!draw(&s), "knockout");
    assert!(!draw(&fractal(MAX_DEPTH + 1)), "too deep");
    let mut s = nested_patterns(2);
    s.patterns[0].step = (0.0, 1.0);
    let root = s.forms.len() - 1;
    assert!(render(&s, root, &Matrix::IDENTITY, 8, 8, Q).is_none(), "a pattern that does not advance");
}
