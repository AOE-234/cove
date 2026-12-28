use super::*;
use crate::test_rng::Rng;

#[test]
fn wrapped_area_does_not_thin_dense_ink() {
    let ink = Seen {
        share: 1.0,
        bare: 0.0,
        sheets: 10_000.0,
        area: 1808.0,
    };
    assert_eq!(settle(&[ink], Rule::NonZero, 1, 1), [1.0]);
}

const W: Window = Window {
    x: -3,
    y: 2,
    w: 40,
    h: 32,
};

fn brute(lines: &[Line], rule: Rule, w: Window, n: usize) -> Vec<f32> {
    let mut out = vec![0f32; w.w * w.h];
    for i in 0..w.h * n {
        let y = f64::from(w.y) + (i as f64 + 0.5) / n as f64;
        let mut cross: Vec<(f64, i32)> = Vec::new();
        for l in lines {
            for (a, b) in l.points.iter().zip(l.points.iter().cycle().skip(1)) {
                if (a.1 <= y) != (b.1 <= y) {
                    cross.push((
                        a.0 + (y - a.1) * (b.0 - a.0) / (b.1 - a.1),
                        if a.1 <= y { 1 } else { -1 },
                    ));
                }
            }
        }
        for j in 0..w.w * n {
            let x = f64::from(w.x) + (j as f64 + 0.5) / n as f64;
            let winding = cross.iter().filter(|c| c.0 <= x).map(|c| c.1).sum();
            out[i / n * w.w + j / n] += f32::from(rule.holds(winding)) / (n * n) as f32;
        }
    }
    out
}

fn worst(a: &[f32], b: &[f32]) -> f32 {
    a.iter()
        .zip(b)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max)
}

fn polygon(rng: &mut Rng, n: usize, reach: f64) -> Line {
    Line {
        points: (0..n)
            .map(|_| {
                (
                    rng.real(-reach, 40.0 + reach),
                    rng.real(-reach, 36.0 + reach),
                )
            })
            .collect(),
        closed: true,
    }
}

#[test]
fn random_polygons_have_their_exact_area() {
    let mut rng = Rng::new(42);
    for round in 0..60 {
        let lines: Vec<Line> = (0..1 + rng.below(6))
            .map(|_| {
                let n = 3 + rng.below(9);
                polygon(&mut rng, n, 12.0)
            })
            .collect();
        for rule in [Rule::NonZero, Rule::EvenOdd] {
            let got = fill(&lines, rule, W).unwrap();
            let error = worst(&got, &brute(&lines, rule, W, 64));
            assert!(error < 0.02, "round {round} {rule:?}: {error}");
        }
    }
}

#[test]
fn whole_and_half_pixels_are_exact() {
    let r = |x0: f64, y0: f64, x1: f64, y1: f64| Line {
        points: vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)],
        closed: true,
    };
    let w = Window {
        x: 0,
        y: 0,
        w: 4,
        h: 2,
    };
    let got = fill(
        &[
            r(0.5, 0.0, 2.0, 1.0),
            r(0.5, 0.0, 2.0, 1.0),
            r(2.0, 0.0, 3.25, 1.5),
        ],
        Rule::NonZero,
        w,
    )
    .unwrap();
    assert_eq!(got, [0.5, 1.0, 1.0, 0.25, 0.0, 0.0, 0.5, 0.125]);
    assert_eq!(
        fill(&[r(-9.0, -9.0, 1e9, 99.0)], Rule::NonZero, w).unwrap(),
        [1.0; 8]
    );
    assert!(fill(&[r(0.0, 0.0, 1e20, 1.0)], Rule::NonZero, w).is_none());
}

#[test]
fn deep_windings_do_not_overflow() {
    let w = Window {
        x: 0,
        y: 0,
        w: 20,
        h: 2,
    };
    let square = |x: f64, side: f64| Line {
        points: vec![(x, 0.0), (x + side, 0.0), (x + side, 2.0), (x, 2.0)],
        closed: true,
    };
    let mut lines = vec![square(2.0, 3.0); 40_000];
    assert_eq!(
        fill(&lines, Rule::NonZero, w).unwrap()[..6],
        [0.0, 0.0, 1.0, 1.0, 1.0, 0.0]
    );
    lines.extend(vec![
        Line {
            points: vec![(3.0, 2.0), (18.0, 2.0), (18.0, 0.0), (3.0, 0.0)],
            closed: true
        };
        40_000
    ]);
    let got = fill(&lines, Rule::NonZero, w).unwrap();
    assert_eq!(
        got[..20],
        std::array::from_fn::<f32, 20, _>(|x| f32::from(x == 2 || (5..18).contains(&x)))
    );
}

#[test]
fn crowded_rows_agree_with_the_exact_measure() {
    let mut rng = Rng::new(8);
    let w = Window {
        x: 0,
        y: 0,
        w: 24,
        h: 10,
    };
    let mut lines = Vec::new();
    for _ in 0..1400 {
        let (a, b) = (
            (rng.real(-20.0, 44.0), rng.real(-27.0, 37.0)),
            (rng.real(-20.0, 44.0), rng.real(-27.0, 37.0)),
        );
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let k = 0.004 / dx.hypot(dy);
        lines.push(Line {
            points: vec![
                (a.0 - dy * k, a.1 + dx * k),
                b,
                (a.0 + dy * k, a.1 - dx * k),
            ],
            closed: true,
        });
    }
    for rule in [Rule::NonZero, Rule::EvenOdd] {
        let own = edges(&lines, w, false).unwrap();
        let (mut a, mut b, mut crowd) = (vec![0f32; w.w], vec![0f32; w.w], Crowd::default());
        for y in 0..w.h {
            sorted_row(y, &own, rule, &mut crowd.crossings, &mut a);
            binned_row(y, &own, rule, &mut crowd, &mut b);
            assert!(worst(&a, &b) < 0.02, "row {y}: {}", worst(&a, &b));
        }
    }
    let got = fill(&lines, Rule::NonZero, w).unwrap();
    let everything = Limits {
        edges: usize::MAX,
        slabs: usize::MAX,
    };
    let want = rows(
        &edges(&lines, w, false).unwrap(),
        w.w,
        w.h,
        Rule::NonZero,
        everything,
    )
    .0;
    let mean = got
        .iter()
        .zip(&want)
        .map(|(a, b)| (a - b).abs())
        .sum::<f32>()
        / got.len() as f32;
    assert!(
        mean < 0.003 && worst(&got, &want) < 0.03,
        "mean error {mean}, worst {}",
        worst(&got, &want)
    );
}
