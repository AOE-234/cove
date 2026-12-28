mod brute;
mod towers;

use super::*;
use crate::shading::{Function, Geometry};
use crate::test_rng::Rng;
use crate::vector::path::{Cap, Join, flatten};
use brute::brute;
use towers::{fractal, nested_patterns};

const SIZE: f64 = 100.0;

fn boxed() -> Rect {
    Rect::new(0.0, 0.0, SIZE, SIZE)
}

fn shape(rng: &mut Rng) -> Vec<Segment> {
    let mut p = || (rng.real(-10.0, 110.0), rng.real(-10.0, 110.0));
    let mut path = vec![
        Segment::Move(p()),
        Segment::Line(p()),
        Segment::Curve(p(), p(), p()),
        Segment::Line(p()),
        Segment::Close,
    ];
    if rng.below(3) == 0 {
        let (x, y, w) = (
            rng.real(0.0, 60.0),
            rng.real(0.0, 60.0),
            rng.real(10.0, 50.0),
        );
        path = vec![
            Segment::Move((x, y)),
            Segment::Line((x + w, y)),
            Segment::Line((x + w, y + w)),
            Segment::Line((x, y + w)),
            Segment::Close,
        ];
    }
    path
}

fn colour(rng: &mut Rng) -> [f32; 3] {
    [rng.unit() as f32, rng.unit() as f32, rng.unit() as f32]
}

const MODES: [Blend; 6] = [
    Blend::Normal,
    Blend::Multiply,
    Blend::Screen,
    Blend::Difference,
    Blend::Luminosity,
    Blend::SoftLight,
];

fn scene(rng: &mut Rng, levels: usize) -> Scene {
    let ramp = Function::Exponential {
        domain: (0.0, 1.0),
        c0: vec![1.0, 0.2, 0.0],
        c1: vec![0.0, 0.4, 1.0],
        n: 1.5,
    };
    let geometry = Geometry::Circles {
        from: (50.0, 50.0, 0.0),
        to: (50.0, 50.0, 60.0),
        domain: (0.0, 1.0),
        extend: (true, false),
    };
    let shading = Arc::new(Shading {
        geometry,
        function: ramp,
    });
    let mut s = Scene::default();
    for level in 0..levels {
        let last = level + 1 == levels;
        let mut items = Vec::new();
        for i in 0..2 + rng.below(3) {
            let state = State {
                fill_alpha: (rng.below(3) == 0).then(|| rng.real(0.3, 1.0) as f32),
                stroke_alpha: (rng.below(5) == 0).then(|| rng.real(0.3, 1.0) as f32),
                ink: None,
                blend: (rng.below(3) == 0).then(|| MODES[rng.below(6)]),
                mask: (rng.below(8) == 0 && !last).then(|| {
                    Some(SoftMask {
                        form: levels - 1,
                        matrix: Matrix::new(1.1, 0.1, 0.0, 0.9, 3.0, 2.0),
                        luminosity: rng.below(2) == 0,
                    })
                }),
            };
            let clips = if rng.below(4) == 0 {
                vec![(shape(rng), Rule::EvenOdd)]
            } else {
                Vec::new()
            };
            let (a, k) = (rng.real(0.0, 6.3), rng.real(0.3, 0.7));
            let matrix = Matrix::new(
                k * a.cos(),
                k * a.sin(),
                -k * a.sin(),
                k * a.cos(),
                rng.real(20.0, 70.0),
                rng.real(20.0, 70.0),
            );
            let paint = match rng.below(4) {
                0 => Paint::Shading(Arc::clone(&shading), None),
                1 if !last => {
                    s.patterns.push(Pattern {
                        cell: level + 1 + rng.below(levels - level - 1),
                        matrix: Matrix::new(0.3 * k, 0.05, -0.08, 0.3, rng.real(0.0, 9.0), 4.0),
                        step: if rng.below(2) == 0 {
                            (SIZE, SIZE)
                        } else {
                            (SIZE * 0.6, -SIZE * 1.2)
                        },
                        coloured: rng.below(3) > 0,
                    });
                    Paint::Pattern(s.patterns.len() - 1, colour(rng))
                }
                _ => Paint::Solid(colour(rng)),
            };
            let pen = Stroke {
                width: rng.real(1.0, 8.0),
                cap: Cap::Round,
                join: Join::Round,
                miter: 4.0,
            };
            let kind = if !last && (i == 0 || rng.below(3) == 0) {
                Kind::Form(level + 1 + rng.below(levels - level - 1))
            } else {
                Kind::Shape {
                    path: shape(rng),
                    rule: Rule::NonZero,
                    stroke: (rng.below(4) == 0).then_some(pen),
                    paint,
                }
            };
            items.push(Item {
                matrix: if matches!(kind, Kind::Form(_)) {
                    matrix
                } else {
                    Matrix::IDENTITY
                },
                clips,
                state,
                kind,
            });
        }
        let group = (rng.below(2) == 0).then_some(Group {
            isolated: true,
            knockout: false,
        });
        s.forms.push(Form {
            bbox: boxed(),
            items,
            group,
        });
    }
    s
}

const Q: Quality = Quality { across: 2, down: 4 };

fn difference(a: &[Rgba], b: &[Rgba]) -> (f32, f32) {
    let each: Vec<f32> = a
        .as_flattened()
        .iter()
        .zip(b.as_flattened())
        .map(|(a, b)| (a - b).abs() * 255.0)
        .collect();
    (
        each.iter().sum::<f32>() / each.len() as f32,
        each.iter().copied().fold(0.0, f32::max),
    )
}

#[test]
fn random_scenes_equal_the_recursion() {
    let mut rng = Rng::new(99);
    let mut patterns = 0;
    for round in 0..40 {
        let s = scene(&mut rng, 2 + round % 4);
        patterns += s.patterns.len();
        let ctm = Matrix::new(0.45, 0.05, 0.08, -0.5, -2.0, 50.0);
        let got = render_with(
            &s,
            0,
            &ctm,
            40,
            45,
            Q,
            Stored {
                form: 0.0,
                cell: 0.0,
            },
        )
        .expect("within the conditions");
        let (_, worst) = difference(&got, &brute(&s, &ctm, 40, 45));
        assert!(worst < 0.02, "round {round}: {worst} levels");
    }
    assert!(patterns > 20);
}

#[test]
fn stored_pictures_stay_close() {
    let mut rng = Rng::new(123);
    let mut total = 0.0;
    for round in 0..12 {
        let s = scene(&mut rng, 3 + round % 3);
        let ctm = Matrix::new(0.45, 0.05, 0.08, -0.5, -2.0, 50.0);
        let got = render(
            &s,
            0,
            &ctm,
            40,
            45,
            Quality {
                across: 8,
                down: 16,
            },
        )
        .expect("within the conditions");
        let exact = render_with(
            &s,
            0,
            &ctm,
            40,
            45,
            Quality {
                across: 8,
                down: 16,
            },
            Stored {
                form: 0.0,
                cell: 0.0,
            },
        )
        .expect("within the conditions");
        let (mean, _) = difference(&got, &exact);
        assert!(mean < 1.5, "round {round}: {mean}");
        total += mean;
    }
    assert!(total / 12.0 < 0.6, "{total}");
}

#[test]
fn shadings_match_their_functions_at_every_sample() {
    let ramp = |a: f64, b: f64, n| Function::Exponential {
        domain: (0.0, 1.0),
        c0: vec![a, 1.0, b],
        c1: vec![b, 0.2, a],
        n,
    };
    let jump = || Function::Stitching {
        domain: (0.0, 1.0),
        bounds: vec![0.6],
        encode: vec![(0.0, 1.0), (0.0, 1.0)],
        parts: vec![ramp(0.0, 0.7, 1.5), ramp(1.0, 0.3, 1.0)],
    };
    let circles = |from, to, extend| Geometry::Circles {
        from,
        to,
        domain: (0.0, 1.0),
        extend,
    };
    let geometries = [
        Geometry::Axis {
            from: (10.0, 5.0),
            to: (50.0, 40.0),
            domain: (0.0, 1.0),
            extend: (false, true),
        },
        circles((30.0, 30.0, 0.0), (28.0, 33.0, 30.0), (false, false)),
        circles((30.0, 30.0, 6.0), (28.0, 33.0, 30.0), (false, true)),
        circles((10.0, 30.0, 3.0), (48.0, 33.0, 9.0), (true, true)),
    ];
    let q = Quality { across: 4, down: 4 };
    for (i, geometry) in geometries.into_iter().enumerate() {
        let shading = Arc::new(Shading {
            geometry,
            function: jump(),
        });
        assert_eq!(shading.is_plain(), i != 2);
        let paint = Paint::Shading(Arc::clone(&shading), Some(Matrix::IDENTITY));
        let path = vec![
            Segment::Move((-9.0, -9.0)),
            Segment::Line((99.0, -9.0)),
            Segment::Line((99.0, 99.0)),
            Segment::Line((-9.0, 99.0)),
            Segment::Close,
        ];
        let item = Item {
            matrix: Matrix::IDENTITY,
            clips: Vec::new(),
            state: State::default(),
            kind: Kind::Shape {
                path,
                rule: Rule::NonZero,
                stroke: None,
                paint,
            },
        };
        let s = Scene {
            forms: vec![Form {
                bbox: Rect::new(-9.0, -9.0, 99.0, 99.0),
                items: vec![item],
                group: None,
            }],
            patterns: Vec::new(),
        };
        let got = render(&s, 0, &Matrix::IDENTITY, 64, 64, q).expect("drawn");
        let grid = Grid::new(0, 0, 64, 64, q);
        let points: Vec<_> = (0..256 * 256)
            .map(|p| (grid.x(p / 256, p % 256), grid.y(p / 256)))
            .collect();
        let (colours, inside) = colors(&shading, &points).expect("valid");
        let layer: Vec<Rgba> = colours
            .iter()
            .zip(&inside)
            .map(|(c, on)| {
                if *on {
                    [c[0], c[1], c[2], 1.0]
                } else {
                    [0.0; 4]
                }
            })
            .collect();
        let mut want = Vec::new();
        average(&layer, &grid, |c| want.push(c));
        let (mean, worst) = difference(&got, &want);
        assert!(mean < 0.1 && worst < 0.5, "{i}: {mean} {worst}");
    }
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
    s.forms[1].group = Some(Group {
        isolated: false,
        knockout: false,
    });
    assert!(
        !draw(&s),
        "blends with what is below a group that is not isolated"
    );
    s.forms[1].group = Some(Group {
        isolated: true,
        knockout: true,
    });
    assert!(!draw(&s), "knockout");
    assert!(!draw(&fractal(MAX_DEPTH + 1)), "too deep");
    let mut s = nested_patterns(2);
    s.patterns[0].step = (0.0, 1.0);
    let root = s.forms.len() - 1;
    assert!(
        render(&s, root, &Matrix::IDENTITY, 8, 8, Q).is_none(),
        "a pattern that does not advance"
    );
}
