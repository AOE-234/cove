use super::*;
use crate::geom::Matrix;
use crate::test_rng::Rng;
use crate::vector::path::{Segment, flatten};
use Segment::{Close, Curve, Line, Move};

const W: usize = 60;
const H: usize = 50;

fn star(rng: &mut Rng, x: f64, y: f64, r: f64) -> Vec<Segment> {
    let (n, turn) = (4 + rng.below(6), rng.real(0.0, 6.0));
    let mut out = Vec::new();
    for i in 0..2 * n {
        let a = turn + i as f64 * std::f64::consts::PI / n as f64;
        let k = if i % 2 == 0 { r * 1.25 } else { r };
        let p = (x + k * a.cos(), y + k * a.sin());
        out.push(if i == 0 { Move(p) } else { Line(p) });
    }
    out.push(Close);
    out
}

fn circle(x: f64, y: f64, r: f64) -> Vec<Segment> {
    let k = 0.5522847498 * r;
    vec![
        Move((x + r, y)),
        Curve((x + r, y + k), (x + k, y + r), (x, y + r)),
        Curve((x - k, y + r), (x - r, y + k), (x - r, y)),
        Curve((x - r, y - k), (x - k, y - r), (x, y - r)),
        Curve((x + k, y - r), (x + r, y - k), (x + r, y)),
    ]
}

fn scribble(rng: &mut Rng) -> Vec<Segment> {
    let mut point = || (rng.real(-20.0, 80.0), rng.real(-20.0, 70.0));
    (0..24)
        .map(|i| {
            if i % 12 == 0 {
                Move(point())
            } else {
                Line(point())
            }
        })
        .collect()
}

#[test]
fn chains_match_a_simulation_of_every_sample() {
    let mut rng = Rng::new(77);
    for round in 0..12 {
        let mut chain = Chain::new(W, H);
        let mut steps = Vec::new();
        for i in 0..40 + rng.below(60) {
            let r = 30.0 - i as f64 * 0.2 + rng.real(-1.0, 1.0);
            let (x, y) = (30.0 + rng.real(-3.0, 3.0), 25.0 + rng.real(-3.0, 3.0));
            let path = match rng.below(9) {
                0 if i < 4 => scribble(&mut rng),
                0..=4 => circle(x, y, r),
                _ => star(&mut rng, x, y, r * 0.8),
            };
            let rule = [Rule::NonZero, Rule::EvenOdd][rng.below(2)];
            let lines = flatten(&path, &Matrix::IDENTITY, 0.02).unwrap();
            chain.push(Step::Clip(Shape::new(&lines, rule, H)));
            steps.push(Ok((lines, rule)));
            if round % 3 != 0 && i > 2 || i == 20 {
                let colour = [
                    (i % 7) as f32 / 7.0,
                    (i % 5) as f32 / 5.0,
                    (i % 3) as f32 / 3.0,
                ];
                chain.push(Step::Paint(colour));
                steps.push(Err(colour));
            }
            if rng.below(20) == 0 {
                chain.run();
            }
        }
        let got = chain.finish().unwrap();
        let mut want = vec![[0f32; 4]; W * H];
        for i in 0..W * H * 64 {
            let (px, x, y) = (i / 64, i % 8, i / 8 % 8);
            let (x, y) = (
                (px % W) as f64 + (x as f64 + 0.5) / 8.0,
                (px / W) as f64 + (y as f64 + 0.5) / 8.0,
            );
            let mut colour = [0f32; 4];
            for step in &steps {
                match step {
                    Err([r, g, b]) => colour = [*r, *g, *b, 1.0],
                    Ok((lines, rule)) => {
                        let sides = lines
                            .iter()
                            .flat_map(|l| l.points.iter().zip(l.points.iter().cycle().skip(1)));
                        let crossed = sides.filter(|(a, b)| {
                            (a.1 <= y) != (b.1 <= y)
                                && a.0 + (y - a.1) * (b.0 - a.0) / (b.1 - a.1) <= x
                        });
                        if !rule.holds(crossed.map(|(a, _)| if a.1 <= y { 1 } else { -1 }).sum()) {
                            break;
                        }
                    }
                }
            }
            want[px]
                .iter_mut()
                .zip(colour)
                .for_each(|(p, c)| *p += c / 64.0);
        }
        let mut off = 0;
        for (got, want) in got.iter().zip(&want) {
            let worst = got
                .iter()
                .zip(want)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f32::max);
            assert!(worst < 1.01 / 64.0, "round {round}: {got:?} for {want:?}");
            off += usize::from(worst > 1e-5);
        }
        assert!(off < 5, "round {round}: {off} pixels differ");
    }
}

#[test]
fn a_chain_without_paint_leaves_nothing() {
    let mut chain = Chain::new(W, H);
    chain.push(Step::Clip(Shape::new(
        &flatten(&circle(20.0, 20.0, 9.0), &Matrix::IDENTITY, 0.02).unwrap(),
        Rule::NonZero,
        H,
    )));
    assert!(chain.finish().is_none());
}

#[test]
fn only_a_fill_over_the_whole_window_covers() {
    let window = Window {
        x: 4,
        y: -2,
        w: 60,
        h: 50,
    };
    let quad =
        |m: Matrix| [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|(x, y)| m.apply(x, y));
    assert!(covers(
        &quad(Matrix::new(60.0, 0.0, 0.0, 50.0, 4.0, -2.0)),
        window
    ));
    assert!(covers(
        &quad(Matrix::new(0.0, 200.0, -200.0, 0.0, 100.0, -50.0)),
        window
    ));
    assert!(!covers(
        &quad(Matrix::new(59.9, 0.0, 0.0, 50.0, 4.0, -2.0)),
        window
    ));
    assert!(!covers(
        &quad(Matrix::new(60.0, 0.0, 60.0, 0.0, 4.0, -2.0)),
        window
    ));
}
