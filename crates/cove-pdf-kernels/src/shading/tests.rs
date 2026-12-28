use super::*;
use crate::test_rng::Rng;

fn ramp() -> Function {
    Function::Exponential {
        domain: (0.0, 1.0),
        c0: vec![0.0, 1.0],
        c1: vec![1.0, 0.25],
        n: 1.0,
    }
}

#[test]
fn axial_shading_projects_and_extends() {
    let axis = |extend| Shading {
        geometry: Geometry::Axis {
            from: (2.0, 0.0),
            to: (6.0, 0.0),
            domain: (0.0, 1.0),
            extend,
        },
        function: ramp(),
    };
    let p = axis((true, false)).paint(&Matrix::IDENTITY, 8, 2).unwrap();
    let want = [
        0.0, 1.0, 0.0, 1.0, 0.125, 0.90625, 0.375, 0.71875, 0.625, 0.53125, 0.875, 0.34375,
    ];
    assert_eq!(p.values[..12], want);
    assert_eq!(
        p.inside[..8],
        [true, true, true, true, true, true, false, false]
    );
}

#[test]
fn single_pixels_come_out_as_in_the_whole() {
    let axis = Shading {
        geometry: Geometry::Axis {
            from: (2.0, 0.0),
            to: (600.0, 0.0),
            domain: (0.0, 1.0),
            extend: (true, false),
        },
        function: ramp(),
    };
    let ctm = Matrix::new(1.0, 0.25, -0.5, 1.0, 3.0, 0.0);
    let whole = axis.paint(&ctm, 700, 9).unwrap();
    let pixels: Vec<_> = (0..9).flat_map(|y| (0..700).map(move |x| (x, y))).collect();
    let single = axis.paint_at(&ctm, &pixels).unwrap();
    assert_eq!((single.values, single.inside), (whole.values, whole.inside));
}

#[test]
fn only_pixels_unlike_their_neighbours_stand_out() {
    let mut picture = vec![[9, 9, 9, 255]; 40 * 30];
    picture[5 * 40 + 7] = [9, 90, 9, 255];
    picture[29 * 40 + 39] = [12, 9, 9, 255];
    assert_eq!(
        standing_out(&picture, 40, 16).unwrap(),
        [(7, 4), (6, 5), (7, 5), (8, 5), (7, 6)]
    );
    assert_eq!(standing_out(&picture, 40, 2).unwrap().len(), 8);
    picture.iter_mut().step_by(2).for_each(|p| p[0] = 200);
    assert_eq!(standing_out(&picture, 40, 16), None);
}

#[test]
fn radial_shading_picks_the_topmost_circle() {
    let mut rng = Rng::new(1);
    for _ in 0..4000 {
        let mut c = || (rng.real(-5.0, 5.0), rng.real(-5.0, 5.0), rng.real(0.0, 4.0));
        let (from, to) = (c(), c());
        let g = Geometry::Circles {
            from,
            to,
            domain: (0.0, 1.0),
            extend: (false, false),
        };
        let (x, y) = (rng.real(-8.0, 8.0), rng.real(-8.0, 8.0));
        let miss = |s: f64| {
            let at = |a: f64, b: f64| a + (b - a) * s;
            (x - at(from.0, to.0)).hypot(y - at(from.1, to.1)) - at(from.2, to.2)
        };
        let found = g.argument(x, y).map(|a| a.0);
        if let Some(s) = found {
            assert!(miss(s).abs() < 1e-6, "{from:?} {to:?} {s}");
        }
        let start = found.map_or(0.0, |s| s + 1e-3);
        let steps: Vec<f64> = (0..=500)
            .map(|i| start + (1.0 - start) * f64::from(i) / 500.0)
            .filter(|s| *s <= 1.0)
            .map(miss)
            .collect();
        assert!(
            steps.windows(2).all(|w| (w[0] > 0.0) == (w[1] > 0.0)),
            "{from:?} {to:?} at {x} {y}: {found:?}"
        );
    }
}

#[test]
fn stitched_and_sampled_functions_interpolate() {
    let sampled = Function::Sampled {
        domain: (0.0, 1.0),
        encode: (0.0, 2.0),
        samples: vec![vec![0.0, 1.0, 0.0]],
        range: vec![(0.0, 1.0)],
    };
    let up = Function::Exponential {
        domain: (0.0, 1.0),
        c0: vec![0.0],
        c1: vec![1.0],
        n: 2.0,
    };
    let f = Function::Stitching {
        domain: (0.0, 2.0),
        bounds: vec![1.0],
        encode: vec![(0.0, 1.0), (1.0, 0.0)],
        parts: vec![sampled, up],
    };
    assert!(f.is_valid());
    let mut out = vec![vec![0.0; 6]];
    f.run(&[&[0.25, 0.5, 0.75, 1.0, 1.5, 9.0]], &mut out)
        .unwrap();
    assert_eq!(out[0], [0.5, 1.0, 0.5, 1.0, 0.25, 0.0]);
}

#[test]
fn plane_shading_matches_the_interpreter_everywhere() {
    let source = b"{ 1 index 0.7 mul 1 index add cos 1 add 2 div 3 1 roll dup mul 0.02 mul sin exch 1.1 mul cos sub 2 add 4 div 2 copy mul 1 exch sub }";
    let domain = [(0.0, 100.0), (0.0, 60.0)];
    let make = || Calculator::new(source, &domain, &[(0.0, 1.0); 3]).unwrap();
    let matrix = Matrix::new(1.5, 0.4, -0.3, 1.2, 10.0, 5.0);
    let s = Shading {
        geometry: Geometry::Plane { domain, matrix },
        function: Function::Calculator(Box::new(make())),
    };
    let ctm = Matrix::new(1.0, 0.0, 0.0, -1.0, 0.0, 120.0);
    let p = s.paint(&ctm, 170, 120).unwrap();
    let (c, inverse) = (make(), matrix.then(&ctm).invert().unwrap());
    for (i, inside) in p.inside.iter().enumerate() {
        let (x, y) = inverse.apply((i % 170) as f64 + 0.5, (i / 170) as f64 + 0.5);
        assert_eq!(
            *inside,
            (0.0..=100.0).contains(&x) && (0.0..=60.0).contains(&y)
        );
        if *inside {
            let want: Vec<f32> = c.eval(&[x, y]).unwrap().iter().map(|v| *v as f32).collect();
            assert_eq!(p.values[i * 3..][..3], want[..]);
        }
    }
    assert!(p.inside.iter().filter(|i| **i).count() > 5000);
}
