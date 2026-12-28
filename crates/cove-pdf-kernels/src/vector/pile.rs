//! Opaque shapes painted one after the other, inside of clips, measured together.
//!
//! Painted on its own, a shape leaves something of what is below it at its edge. Where two shapes meet there, or a shape
//! and its clip, a seam shows that is not in the page. Here each part of a pixel gets the colour of the last shape that
//! covers it.
//!
//! Rows with more than `EDGES` edges, or `SLABS` slabs of them, are left to the caller. The size of an edge's
//! direction tells whose edge it is.

use super::coverage::{Exact, Span, Window, add_boundary, edges};
use super::path::{Line, Rule};
use crate::blend::Rgba;
use crate::par;

/// - `lines`: Closed, in pixels.
/// - `colour`: `None` for a clip, which holds for all the others.
pub struct Sheet {
    pub lines: Vec<Line>,
    pub rule: Rule,
    pub colour: Option<Rgba>,
}

const EDGES: usize = 256;
const SLABS: usize = 1024;
const BAND: usize = 8;

fn colour(sheets: &[Sheet], windings: &[i32], ground: Rgba) -> Rgba {
    let mut out = ground;
    for (sheet, winding) in sheets.iter().zip(windings) {
        match (sheet.rule.holds(*winding), sheet.colour) {
            (false, None) => return [0.0; 4],
            (true, Some(colour)) => out = colour,
            _ => {}
        }
    }
    out
}

/// The pixels of `window` with the sheets on them, premultiplied, on `ground` where no shape is but all clips hold.
/// `None` if the sheets are too crowded or too far away.
pub fn pile(sheets: &[Sheet], ground: Rgba, window: Window) -> Option<Vec<Rgba>> {
    let (w, h) = (window.w, window.h);
    let mut all = Vec::new();
    for (i, sheet) in (1..).zip(sheets) {
        all.extend(
            edges(&sheet.lines, window, false)?
                .into_iter()
                .map(|mut edge| {
                    edge.dir *= i;
                    edge
                }),
        );
    }
    let nowhere = colour(sheets, &vec![0; sheets.len()], ground);
    let mut out = vec![nowhere; w * h];
    let crowded = std::sync::atomic::AtomicBool::new(false);
    let state = || {
        (
            Vec::new(),
            Exact::default(),
            vec![0; sheets.len()],
            vec![0f32; 4 * (w + 2)],
        )
    };
    let band = if w * h > 1 << 14 { BAND } else { h.max(1) };
    par::chunks_mut(
        &mut out,
        w * band,
        state,
        |(active, measure, windings, sums), i, rows| {
            for (r, row) in rows.chunks_mut(w).enumerate() {
                let y = i * band + r;
                active.clear();
                active.extend(
                    all.iter()
                        .filter(|e| e.y0 < (y + 1) as f64 && e.y1 > y as f64),
                );
                if active.is_empty() {
                    continue;
                }
                sums.fill(0.0);
                let add = |spans: &[Span], height: f64| {
                    windings.fill(0);
                    let mut before = nowhere;
                    for span in spans {
                        windings[span.2.unsigned_abs() as usize - 1] += span.2.signum();
                        let after = colour(sheets, windings, ground);
                        for (sums, (a, b)) in
                            sums.chunks_exact_mut(w + 2).zip(before.iter().zip(after))
                        {
                            if *a != b {
                                add_boundary(sums, span.0, span.1, height * f64::from(b - a));
                            }
                        }
                        before = after;
                    }
                };
                if active.len() > EDGES || !measure.row(y, active, SLABS, add) {
                    crowded.store(true, std::sync::atomic::Ordering::Relaxed);
                    return;
                }
                for (part, sums) in sums.chunks_exact(w + 2).enumerate() {
                    let mut sum = nowhere[part];
                    for (px, d) in row.iter_mut().zip(sums) {
                        sum += d;
                        px[part] = sum.clamp(0.0, 1.0);
                    }
                }
            }
        },
    );
    (!crowded.into_inner()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_rng::Rng;
    use crate::vector::coverage::fill;

    const W: Window = Window {
        x: 3,
        y: -2,
        w: 40,
        h: 32,
    };

    fn line(points: impl IntoIterator<Item = (f64, f64)>) -> Vec<Line> {
        vec![Line {
            points: points.into_iter().collect(),
            closed: true,
        }]
    }

    #[test]
    fn stripes_side_by_side_show_no_seam() {
        let stripe = |i: usize| {
            let (a, b) = (i as f64 * 7.3 - 5.0, (i + 1) as f64 * 7.3 - 5.0);
            Sheet {
                lines: line([(0.0, a), (50.0, a + 9.0), (50.0, b + 9.0), (0.0, b)]),
                rule: Rule::NonZero,
                colour: Some([0.25, 0.5, 1.0, 1.0]),
            }
        };
        let mut sheets: Vec<Sheet> = (0..6).map(stripe).collect();
        let inside = pile(
            &sheets,
            [0.0; 4],
            Window {
                x: 5,
                y: 9,
                w: 20,
                h: 15,
            },
        )
        .unwrap();
        assert!(
            inside.iter().all(|p| p
                .iter()
                .zip([0.25, 0.5, 1.0, 1.0])
                .all(|(a, b)| (a - b).abs() < 1e-5)),
            "{inside:?}"
        );
        let clip = line([(8.0, 3.0), (33.3, 9.1), (12.0, 27.7)]);
        sheets.insert(
            0,
            Sheet {
                lines: clip.clone(),
                rule: Rule::EvenOdd,
                colour: None,
            },
        );
        let window = Window {
            x: 5,
            y: 1,
            w: 30,
            h: 28,
        };
        let got = pile(&sheets, [0.0; 4], window).unwrap();
        for (got, want) in got.iter().zip(fill(&clip, Rule::EvenOdd, window).unwrap()) {
            assert!(
                (got[3] - want).abs() < 1e-5 && (got[1] - want / 2.0).abs() < 1e-5,
                "{got:?} for {want}"
            );
        }
    }

    #[test]
    fn random_sheets_look_as_their_points_do() {
        let mut rng = Rng::new(17);
        for round in 0..20 {
            let mut sheets = Vec::new();
            for i in 0..2 + rng.below(5) {
                let lines = line(
                    (0..3 + rng.below(6)).map(|_| (rng.real(-9.0, 52.0), rng.real(-9.0, 40.0))),
                );
                let colour = [
                    rng.real(0.0, 1.0) as f32,
                    rng.real(0.0, 1.0) as f32,
                    0.5,
                    1.0,
                ];
                sheets.push(Sheet {
                    lines,
                    rule: if i % 2 == 0 {
                        Rule::NonZero
                    } else {
                        Rule::EvenOdd
                    },
                    colour: (i > 1).then_some(colour),
                });
            }
            let ground = [0.0, 0.5, 0.0, if round % 2 == 0 { 0.0 } else { 1.0 }];
            let got = pile(&sheets, ground, W).unwrap();
            const N: usize = 40;
            let mut want = vec![[0f32; 4]; W.w * W.h];
            for i in 0..W.h * N {
                let y = f64::from(W.y) + (i as f64 + 0.5) / N as f64;
                for j in 0..W.w * N {
                    let x = f64::from(W.x) + (j as f64 + 0.5) / N as f64;
                    let winding = |s: &Sheet| {
                        let p = &s.lines[0].points;
                        let sides = p
                            .iter()
                            .zip(p.iter().cycle().skip(1))
                            .filter(|(a, b)| (a.1 <= y) != (b.1 <= y));
                        let left =
                            sides.filter(|(a, b)| a.0 + (y - a.1) * (b.0 - a.0) / (b.1 - a.1) <= x);
                        left.map(|(a, _)| if a.1 <= y { 1 } else { -1 })
                            .sum::<i32>()
                    };
                    let windings: Vec<i32> = sheets.iter().map(winding).collect();
                    let to = &mut want[i / N * W.w + j / N];
                    to.iter_mut()
                        .zip(colour(&sheets, &windings, ground))
                        .for_each(|(to, v)| *to += v / (N * N) as f32);
                }
            }
            let worst = got
                .iter()
                .flatten()
                .zip(want.iter().flatten())
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f32::max);
            assert!(worst < 0.03, "round {round}: {worst}");
        }
    }
}
