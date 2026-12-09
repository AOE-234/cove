//! Remove whole cross-sections of a text quad covered by a swept disk.
use prev_pdf::annotation::{Annotation, Kind, TextMarkup};
use prev_pdf::geometry::{Point, Quad};

use super::{Result, distance_squared, interpolate, markup};

pub(super) fn trim(
    annotation: &Annotation,
    style: TextMarkup,
    quads: &[Quad],
    a: Point,
    b: Point,
    radius: f32,
) -> Result {
    let mut kept = Vec::new();
    let mut changed = false;
    for &quad in quads {
        if markup::clip_segment(markup::expand(quad.bounds(), radius), a, b).is_none()
            || !overlaps(quad, a, b, radius)
        {
            kept.push(quad);
            continue;
        }
        // Each prefix is contained in the next, even for a skewed or tapered
        // line. Find the last untouched prefix and the first untouched suffix.
        let boundary = |prefix: bool| {
            let (mut clear, mut hit) = if prefix { (0., 1.) } else { (1., 0.) };
            for _ in 0..28 {
                let t = (clear + hit) * 0.5;
                let part = if prefix {
                    section(quad, 0., t)
                } else {
                    section(quad, t, 1.)
                };
                if overlaps(part, a, b, radius) {
                    hit = t;
                } else {
                    clear = t;
                }
            }
            clear
        };
        let start = boundary(true);
        let end = boundary(false);
        if start >= end {
            kept.push(quad);
            continue;
        }
        changed = true;
        for piece in [section(quad, 0., start), section(quad, end, 1.)] {
            let width = |p: Point, q: Point| (q.x - p.x).hypot(q.y - p.y);
            if (width(piece.ul, piece.ur) + width(piece.ll, piece.lr)) * 0.5 >= 1.5 {
                kept.push(piece);
            }
        }
    }
    if !changed {
        return Result::Unchanged;
    }
    let Some(rect) = kept.iter().map(Quad::bounds).reduce(|l, r| l.union(&r)) else {
        return Result::Removed;
    };
    let mut after = annotation.clone();
    after.kind = Kind::Markup { style, quads: kept };
    after.rect = rect;
    Result::Trimmed(Box::new(after))
}

fn section(q: Quad, from: f64, to: f64) -> Quad {
    Quad {
        ul: interpolate(q.ul, q.ur, from),
        ll: interpolate(q.ll, q.lr, from),
        ur: interpolate(q.ul, q.ur, to),
        lr: interpolate(q.ll, q.lr, to),
    }
}

fn overlaps(q: Quad, a: Point, b: Point, radius: f32) -> bool {
    let cross = |p: Point, q: Point, r: Point| {
        (f64::from(q.x) - f64::from(p.x)) * (f64::from(r.y) - f64::from(p.y))
            - (f64::from(q.y) - f64::from(p.y)) * (f64::from(r.x) - f64::from(p.x))
    };
    let edges = [(q.ul, q.ur), (q.ur, q.lr), (q.lr, q.ll), (q.ll, q.ul)];
    let threshold = f64::from(radius).powi(2);
    // For a convex quad the minimum distance is zero for a crossing or
    // interior endpoint. Otherwise it occurs at an endpoint of either edge.
    let mut left = true;
    let mut right = true;
    for (u, v) in edges {
        let sa = cross(u, v, a);
        let sb = cross(u, v, b);
        left &= sa > 0.;
        right &= sa < 0.;
        if (sa * sb < 0. && cross(a, b, u) * cross(a, b, v) < 0.)
            || distance_squared(a, u, v) < threshold
            || distance_squared(b, u, v) < threshold
            || distance_squared(u, a, b) < threshold
            || distance_squared(v, a, b) < threshold
        {
            return true;
        }
    }
    left || right
}

#[cfg(test)]
mod tests {
    use super::*;
    use prev_pdf::geometry::Rect;

    #[test]
    fn text_eraser_follows_rotated_quads_and_only_removes_the_grazed_span() {
        for angle in [
            0_f32,
            0.54,
            std::f32::consts::FRAC_PI_2,
            std::f32::consts::PI,
        ] {
            let (s, c) = angle.sin_cos();
            let p = |x: f32, y: f32| Point::new(130. + x * c - y * s, 160. + x * s + y * c);
            let quad = Quad {
                ul: p(0., 0.),
                ur: p(100., 0.),
                ll: p(0., 12.),
                lr: p(100., 12.),
            };
            let annotation = Annotation::new(
                "line",
                Kind::Markup {
                    style: TextMarkup::Highlight,
                    quads: vec![quad],
                },
                quad.bounds(),
            );
            // The center stays outside the line. Only sqrt(5²-4²) = 3 pt
            // at each end of the 10 pt sweep overlap the top of the quad.
            let Result::Trimmed(cut) =
                super::super::trim(&annotation, p(40., -4.), p(50., -4.), 5.)
            else {
                panic!("expected a partial cut")
            };
            let Kind::Markup { quads, .. } = cut.kind else {
                unreachable!()
            };
            assert_eq!(quads.len(), 2);
            for (actual, expected) in [
                (quads[0].ur, p(37., 0.)),
                (quads[0].lr, p(37., 12.)),
                (quads[1].ul, p(53., 0.)),
                (quads[1].ll, p(53., 12.)),
            ] {
                assert!((actual.x - expected.x).hypot(actual.y - expected.y) < 0.001);
            }
            assert_eq!(
                super::super::trim(&annotation, p(40., -6.), p(50., -6.), 5.),
                Result::Unchanged
            );
        }
    }

    #[test]
    fn text_eraser_discards_only_cut_fragments_narrower_than_one_and_a_half_points() {
        let rect = Rect::new(0., 0., 20., 10.);
        let annotation = Annotation::new(
            "line",
            Kind::Markup {
                style: TextMarkup::Underline,
                quads: vec![rect.into()],
            },
            rect,
        );
        for (x, n) in [(6.49, 1), (6.5, 2), (6.51, 2)] {
            let p = Point::new(x, 5.);
            let Result::Trimmed(cut) = super::super::trim(&annotation, p, p, 5.) else {
                panic!("expected a partial cut")
            };
            assert!(matches!(cut.kind,Kind::Markup{quads,..} if quads.len()==n));
        }
        assert_eq!(
            super::super::trim(&annotation, Point::new(0., 5.), Point::new(20., 5.), 5.),
            Result::Removed
        );
    }
}
