use super::*;

pub(super) fn nested_patterns(depth: usize) -> Scene {
    let mut s = Scene::default();
    let rect = |x: f64, y: f64, w: f64, h: f64| {
        vec![
            Segment::Move((x, y)),
            Segment::Line((x + w, y)),
            Segment::Line((x + w, y + h)),
            Segment::Line((x, y + h)),
            Segment::Close,
        ]
    };
    let solid = |path, c| Item {
        matrix: Matrix::IDENTITY,
        clips: Vec::new(),
        state: State::default(),
        kind: Kind::Shape {
            path,
            rule: Rule::NonZero,
            stroke: None,
            paint: Paint::Solid(c),
        },
    };
    let filled = |path, p| Item {
        matrix: Matrix::IDENTITY,
        clips: Vec::new(),
        state: State::default(),
        kind: Kind::Shape {
            path,
            rule: Rule::NonZero,
            stroke: None,
            paint: Paint::Pattern(p, [0.0; 3]),
        },
    };
    for k in 0..=depth {
        for v in 0..2 {
            let mut items = if k < depth {
                vec![
                    filled(rect(-10.0, -70.0, 50.0, 100.0), 2 * k + 2),
                    filled(rect(40.0, -70.0, 50.0, 100.0), 2 * k + 3),
                ]
            } else {
                vec![solid(rect(-10.0, -70.0, 100.0, 100.0), [1.0; 3])]
            };
            items.push(solid(
                rect(20.0, -60.0 + 9.0 * v as f64, 40.0, 50.0),
                [(k % 3) as f32 / 2.0, v as f32, (k % 5) as f32 / 4.0],
            ));
            s.forms.push(Form {
                bbox: Rect::new(-10.0, -70.0, 90.0, 30.0),
                items,
                group: None,
            });
            let (c, n) = (0.1 * 0.95, 0.1 * 0.31 * if v == 0 { 1.0 } else { -1.0 });
            s.patterns.push(Pattern {
                cell: 2 * k + v,
                matrix: if k == 0 {
                    Matrix::scale(0.6, 0.6)
                } else {
                    Matrix::new(c, n, -n, c, 0.0, 0.0)
                },
                step: (100.0, 100.0),
                coloured: true,
            });
        }
    }
    s.forms.push(Form {
        bbox: Rect::new(-100.0, -100.0, 100.0, 100.0),
        items: vec![filled(rect(-100.0, -100.0, 200.0, 200.0), 0)],
        group: None,
    });
    s
}

#[test]
fn deep_patterns_survive_extreme_zoom() {
    let s = nested_patterns(40);
    let root = s.forms.len() - 1;
    let q = Quality { across: 2, down: 4 };
    let centre = |k: f64| Matrix::new(k, 0.0, 0.0, -k, 32.0, 32.0);
    let page = render(&s, root, &centre(0.32), 64, 64, q).expect("drawn");
    assert!(page.iter().all(|c| (c[3] - 1.0).abs() < 1e-4));
    let zoom = render(&s, root, &centre(1e18), 64, 64, q).expect("drawn");
    let colours: std::collections::HashSet<[u32; 3]> = zoom
        .iter()
        .map(|c| [c[0], c[1], c[2]].map(|v| (v * 255.0) as u32))
        .collect();
    assert!(colours.len() > 20, "a flat picture");
    let turned = (0..17).fold(Matrix::scale(0.6 * 1e18, -0.6 * 1e18), |m, _| {
        s.patterns[2].matrix.then(&m)
    });
    let mut direct = nested_patterns(40);
    direct.patterns[34].matrix = Matrix {
        e: 0.0,
        f: 0.0,
        ..turned
    };
    if let Kind::Shape { paint, .. } = &mut direct.forms[root].items[0].kind {
        *paint = Paint::Pattern(34, [0.0; 3]);
    }
    direct.forms[root].bbox = Rect::new(-1e6, -1e6, 1e6, 1e6);
    if let Kind::Shape { path, .. } = &mut direct.forms[root].items[0].kind {
        *path = vec![
            Segment::Move((-1e5, -1e5)),
            Segment::Line((1e5, -1e5)),
            Segment::Line((1e5, 1e5)),
            Segment::Line((-1e5, 1e5)),
            Segment::Close,
        ];
    }
    let want = render(&direct, root, &Matrix::translate(32.0, 32.0), 64, 64, q).expect("drawn");
    let (mean, _) = difference(&zoom, &want);
    assert!(mean < 0.5, "{mean}");
}

pub(super) fn fractal(depth: usize) -> Scene {
    let mut s = Scene::default();
    for level in 0..depth {
        let at = |k: f64, x: f64, y: f64, blend, alpha| Item {
            matrix: Matrix::new(k * 0.998, k * 0.06, -k * 0.06, k * 0.998, x, y),
            clips: Vec::new(),
            state: State {
                blend: Some(blend),
                fill_alpha: Some(alpha),
                ..State::default()
            },
            kind: Kind::Form(level + 1),
        };
        let items = vec![
            at(0.5, 0.0, 0.0, Blend::Multiply, 0.75),
            at(0.5, 50.0, 0.0, Blend::Screen, 0.9),
            at(0.5, 0.0, 50.0, Blend::Luminosity, 0.85),
            at(0.5, 50.0, 50.0, Blend::Multiply, 0.75),
            at(0.48, 26.0, 26.0, Blend::Difference, 1.0),
        ];
        s.forms.push(Form {
            bbox: boxed(),
            items,
            group: Some(Group {
                isolated: true,
                knockout: false,
            }),
        });
    }
    let mut rng = Rng::new(5);
    let item = |path, c| Item {
        matrix: Matrix::IDENTITY,
        clips: Vec::new(),
        state: State::default(),
        kind: Kind::Shape {
            path,
            rule: Rule::NonZero,
            stroke: None,
            paint: Paint::Solid(c),
        },
    };
    s.forms.push(Form {
        bbox: boxed(),
        items: vec![
            item(shape(&mut rng), [0.9, 0.5, 0.1]),
            item(shape(&mut rng), [0.1, 0.6, 0.8]),
        ],
        group: None,
    });
    s
}

#[test]
fn deep_fans_of_forms_match_the_recursion() {
    let ctm = Matrix::scale(0.96, 0.96);
    let off = |s: &Scene| {
        let exact = render_with(
            s,
            0,
            &ctm,
            96,
            96,
            Quality {
                across: 32,
                down: 64,
            },
            Stored {
                form: 0.0,
                cell: 0.0,
            },
        )
        .expect("drawn");
        difference(
            &render(
                s,
                0,
                &ctm,
                96,
                96,
                Quality {
                    across: 8,
                    down: 16,
                },
            )
            .expect("drawn"),
            &exact,
        )
        .0
    };
    let mut side_by_side = fractal(5);
    for form in &mut side_by_side.forms[..5] {
        form.items.truncate(4);
        for item in &mut form.items {
            item.state = State::default();
            item.matrix = Matrix {
                a: 0.5,
                b: 0.0,
                c: 0.0,
                d: 0.5,
                ..item.matrix
            };
        }
    }
    let mean = off(&side_by_side);
    assert!(mean < 1.2, "{mean}");
    let mean = off(&fractal(5));
    assert!(mean < 4.0, "{mean}");
    assert!(render(&fractal(40), 0, &ctm, 96, 96, Q).is_some());
}
