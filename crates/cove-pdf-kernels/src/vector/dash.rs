//! Dashed strokes: pieces while they can be seen, their exact share of ink when they cannot.
//!
//! A dash of no length has a direction, that of the path: its square caps paint, its butt ones do not. On a
//! closed path the dash that runs over the start is one dash, joined there.
//!
//! What round caps of radius `r` leave of a gap is the mean over `v` in [-r, r] of `max(0, gap - 2 sqrt(r^2 -
//! v^2))`.

use super::path::{Cap, Line, Point};

/// A dash array and phase, already valid: finite, no negative length, a positive sum.
///
/// - `lengths`: Dash, gap, dash, gap...: an odd array written twice, as it repeats.
#[derive(Clone, Debug, PartialEq)]
pub struct Dash {
    lengths: Vec<f64>,
    phase: f64,
}

/// Below this many pixels per period a dashed line cannot be told from an even tint: along a pixel, the ink differs
/// from its long-run share by at most a quarter of a period, so by less than one level in 255.
pub const INVISIBLE_PERIOD: f64 = 1.0 / 64.0;
const MAX_DASHES: f64 = 4e6;

impl Dash {
    pub fn new(array: &[f64], phase: f64) -> Option<Self> {
        let sum: f64 = array.iter().sum();
        if !(sum > 0.0 && sum.is_finite() && phase.is_finite()) || array.iter().any(|v| *v < 0.0) {
            return None;
        }
        let lengths = if array.len() % 2 == 1 {
            array.repeat(2)
        } else {
            array.to_vec()
        };
        Some(Self { lengths, phase })
    }

    /// An array and phase that mean the same.
    pub fn written(&self) -> (&[f64], f64) {
        (&self.lengths, self.phase)
    }

    pub fn period(&self) -> f64 {
        self.lengths.iter().sum()
    }

    /// The share of a line this pattern paints when its period is under [`INVISIBLE_PERIOD`] pixels wherever the
    /// line runs (`scale` is the largest stretch of the matrix), or `None` when the dashes can be seen and must be
    /// drawn. Caps lengthen each dash: a square one by half the width at each end, a round one by the chord of the
    /// circle, averaged across the width.
    pub fn tint(&self, width: f64, cap: Cap, scale: f64) -> Option<f64> {
        if !(self.period() * scale <= INVISIBLE_PERIOD) || !(width >= 0.0) {
            return None;
        }
        let r = width / 2.0;
        let bare: f64 = self
            .lengths
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| gap_left(p[1], r, cap))
            .sum();
        Some(1.0 - bare / self.period())
    }

    /// Splits `lines` into dashes. `None` when there would be too many: a period under [`INVISIBLE_PERIOD`] belongs to
    /// [`Dash::tint`].
    pub fn cut(&self, lines: &[Line]) -> Option<Vec<Line>> {
        let length: f64 = lines
            .iter()
            .flat_map(|l| l.points.windows(2))
            .map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1))
            .sum();
        if !(length / self.period() * self.lengths.len() as f64 <= MAX_DASHES) {
            return None;
        }
        Some(lines.iter().flat_map(|l| self.cut_one(l)).collect())
    }

    fn cut_one(&self, l: &Line) -> Vec<Line> {
        let mut points = l.points.clone();
        if l.closed {
            points.extend(l.points.first());
        }
        let mut at = self.phase.rem_euclid(self.period());
        let mut k = 0;
        while at >= self.lengths[k] {
            at -= self.lengths[k];
            k = (k + 1) % self.lengths.len();
        }
        let mut left = self.lengths[k] - at;
        let starts_on = k % 2 == 0;
        let mut out: Vec<Line> = Vec::new();
        let mut open: Option<Vec<Point>> = starts_on.then(|| vec![points[0]]);
        for w in points.windows(2) {
            let (dx, dy) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
            let len = dx.hypot(dy);
            let mut done = 0.0;
            while len - done > left {
                done += left;
                let p = (w[0].0 + dx * done / len, w[0].1 + dy * done / len);
                match open.take() {
                    Some(mut dash) => {
                        dash.push(p);
                        out.push(Line {
                            points: dash,
                            closed: false,
                        });
                    }
                    None => open = Some(vec![p]),
                }
                k = (k + 1) % self.lengths.len();
                left = self.lengths[k];
            }
            left -= len - done;
            if let Some(dash) = &mut open {
                dash.push(w[1]);
            }
        }
        if let Some(last) = open {
            match out.first_mut().filter(|_| l.closed && starts_on) {
                Some(first) => {
                    let mut joined = last;
                    joined.pop();
                    joined.append(&mut first.points);
                    first.points = joined;
                }
                None => out.push(Line {
                    points: last,
                    closed: false,
                }),
            }
        }
        out
    }
}

fn gap_left(gap: f64, r: f64, cap: Cap) -> f64 {
    match cap {
        Cap::Butt => gap,
        Cap::Square => (gap - 2.0 * r).max(0.0),
        Cap::Round if r == 0.0 => gap,
        Cap::Round => {
            let v0 = (r * r - gap * gap / 4.0).max(0.0).sqrt();
            let circle = (std::f64::consts::FRAC_PI_2 - (v0 / r).min(1.0).asin()) * r * r
                - v0 * (r * r - v0 * v0).max(0.0).sqrt();
            ((gap * (r - v0) - circle) / r).max(0.0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::coverage::{Window, fill};
    use super::super::path::{Join, Rule, Stroke, stroke};
    use super::*;
    use crate::test_rng::Rng;

    fn draw(lines: &[Line], s: &Stroke, w: Window) -> Vec<f32> {
        fill(&stroke(lines, s, 0.002), Rule::NonZero, w).unwrap()
    }

    #[test]
    fn invisible_dashes_equal_their_tint() {
        let mut rng = Rng::new(3);
        let w = Window {
            x: 0,
            y: 0,
            w: 12,
            h: 12,
        };
        for round in 0..90 {
            let cap = [Cap::Butt, Cap::Square, Cap::Round][round % 3];
            let array: Vec<f64> = (0..1 + rng.below(5))
                .map(|_| rng.real(0.0002, 0.0015))
                .collect();
            let dash = Dash::new(&array, rng.real(-0.1, 0.1)).unwrap();
            let width = if round % 2 == 0 {
                rng.real(0.05, 0.2)
            } else {
                rng.real(0.5, 4.0)
            };
            let line = Line {
                points: vec![
                    (rng.real(-1.0, 3.0), rng.real(0.0, 12.0)),
                    (rng.real(9.0, 13.0), rng.real(0.0, 12.0)),
                ],
                closed: false,
            };
            let s = Stroke {
                width,
                cap,
                join: Join::Miter,
                miter: 10.0,
            };
            let tint = dash.tint(width, cap, 1.0).unwrap() as f32;
            let unit = width.min(1.0) as f32;
            let whole = draw(std::slice::from_ref(&line), &s, w);
            let pieces = draw(&dash.cut(std::slice::from_ref(&line)).unwrap(), &s, w);
            for (x, (a, b)) in whole.iter().zip(&pieces).enumerate() {
                let error = (a * tint - b).abs() / unit;
                assert!(
                    error < 0.03,
                    "round {round} pixel {x}: {a} x {tint} is not {b} (width {width})"
                );
            }
        }
    }

    #[test]
    fn tint_is_the_share_of_ink() {
        let d = Dash::new(&[1.0, 3.0], 0.0).unwrap();
        assert_eq!(d.tint(1.0, Cap::Butt, 1e-4), Some(0.25));
        assert_eq!(d.tint(1.0, Cap::Square, 1e-4), Some(0.5));
        assert_eq!(d.tint(5.0, Cap::Square, 1e-4), Some(1.0));
        assert_eq!(d.tint(1.0, Cap::Butt, 1.0), None);
        assert!(
            (d.tint(1.0, Cap::Round, 1e-4).unwrap() - (1.0 + std::f64::consts::FRAC_PI_4) / 4.0)
                .abs()
                < 1e-12
        );
        assert_eq!(
            Dash::new(&[1.0, 2.0, 1.0], 0.0)
                .unwrap()
                .tint(1.0, Cap::Butt, 1e-4),
            Some(0.5)
        );
        for bad in [&[][..], &[0.0, 0.0], &[-1.0, 3.0], &[f64::NAN]] {
            assert!(Dash::new(bad, 0.0).is_none());
        }
    }

    #[test]
    fn visible_dashes_follow_corners_phase_and_closure() {
        let d = Dash::new(&[3.0, 2.0], 1.0).unwrap();
        let square = Line {
            points: vec![(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0)],
            closed: true,
        };
        let cut = d.cut(&[square]).unwrap();
        assert_eq!(cut.len(), 3);
        assert_eq!(cut[0].points, [(0.0, 2.0), (0.0, 0.0), (2.0, 0.0)]);
        assert_eq!(cut[1].points, [(4.0, 0.0), (4.0, 3.0)]);
        assert!(
            Dash::new(&[1e-9], 0.0)
                .unwrap()
                .cut(&[Line {
                    points: vec![(0.0, 0.0), (9.0, 0.0)],
                    closed: false
                }])
                .is_none()
        );
    }
}
