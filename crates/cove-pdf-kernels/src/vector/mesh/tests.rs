use super::cells::holds;
use super::*;
use crate::test_rng::Rng;

fn painter(triangles: &[[Vertex; 3]], w: usize, h: usize, n: usize) -> (Vec<f32>, Vec<bool>) {
    let (mut values, mut inside) = (vec![0f32; w * h * n], vec![false; w * h]);
    for t in triangles {
        for px in 0..w * h {
            let (at, x, y) = (
                t.map(|v| v.at),
                (px % w) as f64 + 0.5,
                (px / w) as f64 + 0.5,
            );
            if holds(&at, x, y) {
                let e = sides(&at, x, y);
                let k = e.map(|v| v / (e[0] + e[1] + e[2]));
                inside[px] = true;
                for c in 0..n {
                    values[px * n + c] =
                        (0..3).map(|i| k[i] * f64::from(t[i].c[c])).sum::<f64>() as f32;
                }
            }
        }
    }
    (values, inside)
}

fn bytes(rng: &mut Rng, n: usize) -> Vec<u8> {
    (0..n).map(|_| rng.next() as u8).collect()
}

#[test]
fn lattices_match_painting_in_order() {
    let mut rng = Rng::new(4);
    for (bits_coordinate, bits_component, n) in [(16, 8, 3), (12, 4, 1), (32, 16, 4), (8, 8, 3)] {
        let decode = [vec![-5.0, 45.0, -5.0, 40.0], [0.0, 1.0].repeat(n)].concat();
        let stride = (2 * bits_coordinate as usize + n * bits_component as usize).div_ceil(8);
        let data = bytes(&mut rng, stride * 7 * 23 + 3);
        let m = Mesh {
            kind: Kind::Lattice { per_row: 7 },
            data: &data,
            bits_coordinate,
            bits_component,
            decode,
            function: None,
        };
        let ctm = Matrix::new(0.9, 0.1, -0.1, 1.0, 1.0, 0.0);
        let got = m.paint(&ctm, 40, 30, |_| None).unwrap();
        let r = Reader {
            mesh: &m,
            components: n,
            ctm,
            scale: [
                1.0 / (2f64.powi(bits_coordinate as i32) - 1.0),
                1.0 / (2f64.powi(bits_component as i32) - 1.0),
            ],
        };
        let mut all = Vec::new();
        for row in 0..22 {
            for i in 0..6 {
                all.extend([0, 1].map(|half| cell(row * 7 + i, 7, half).map(|k| r.vertex(k, 0))));
            }
        }
        assert_eq!((got.values, got.inside), painter(&all, 40, 30, n));
    }
}

#[test]
fn free_triangles_share_edges_by_flag() {
    let mut rng = Rng::new(6);
    let mut data = Vec::new();
    let mut want: Vec<[u32; 3]> = Vec::new();
    let mut n = 0u32;
    for i in 0..40 {
        let flag = if i == 0 { 0 } else { rng.below(3) as u8 };
        for k in 0..if flag == 0 { 3 } else { 1 } {
            data.push(if k == 0 { flag } else { 0 });
            data.extend(bytes(&mut rng, 5));
            n += 1;
        }
        want.push(match (flag, want.last()) {
            (1, Some(&[_, b, c])) => [b, c, n - 1],
            (2, Some(&[a, _, c])) => [a, c, n - 1],
            _ => [n - 3, n - 2, n - 1],
        });
    }
    let decode = vec![0.0, 40.0, 0.0, 30.0, 0.0, 1.0];
    let f = Function::Exponential {
        domain: (0.0, 1.0),
        c0: vec![1.0, 0.0],
        c1: vec![0.0, 1.0],
        n: 1.0,
    };
    let m = Mesh {
        kind: Kind::Free { bits_flag: 8 },
        data: &data,
        bits_coordinate: 16,
        bits_component: 8,
        decode,
        function: Some(f),
    };
    let got = m.paint(&Matrix::IDENTITY, 40, 30, |_| None).unwrap();
    let r = Reader {
        mesh: &m,
        components: 1,
        ctm: Matrix::IDENTITY,
        scale: [1.0 / 65535.0, 1.0 / 255.0],
    };
    let all: Vec<_> = want
        .iter()
        .map(|t| t.map(|k| r.vertex(k as usize, 8)))
        .collect();
    let (t, inside) = painter(&all, 40, 30, 1);
    assert_eq!(got.inside, inside);
    for (i, t) in t.iter().enumerate().filter(|(i, _)| inside[*i]) {
        assert!(
            (got.values[2 * i] - (1.0 - t)).abs() < 1e-6
                && (got.values[2 * i + 1] - t).abs() < 1e-6
        );
    }
}

#[test]
fn coons_patches_interpolate_and_join() {
    let mut data = vec![0u8];
    let point = |x: u16, y: u16| [x.to_be_bytes(), y.to_be_bytes()].concat();
    let ring = [
        (0, 0),
        (0, 10),
        (0, 20),
        (0, 30),
        (10, 30),
        (20, 30),
        (30, 30),
        (30, 20),
        (30, 10),
        (30, 0),
        (20, 0),
        (10, 0),
    ];
    for (x, y) in ring {
        data.extend(point(x, y));
    }
    data.extend([0, 60, 180, 120]);
    data.push(2);
    for (x, y) in [
        (40, 0),
        (50, 0),
        (60, 0),
        (60, 10),
        (60, 20),
        (60, 30),
        (50, 30),
        (40, 30),
    ] {
        data.extend(point(x, y));
    }
    data.extend([240, 255]);
    let decode = vec![0.0, 65535.0, 0.0, 65535.0, 0.0, 255.0];
    let m = Mesh {
        kind: Kind::Patches {
            bits_flag: 8,
            tensor: false,
        },
        data: &data,
        bits_coordinate: 16,
        bits_component: 8,
        decode,
        function: None,
    };
    let p = m.paint(&Matrix::IDENTITY, 60, 30, |_| None).unwrap();
    assert!(p.inside.iter().all(|i| *i));
    for y in 0..30 {
        for x in 0..30 {
            let (u, v) = ((x as f32 + 0.5) / 30.0, (y as f32 + 0.5) / 30.0);
            assert!((p.values[y * 60 + x] - (120.0 * u + 60.0 * v)).abs() < 1e-3);
        }
        let v = (y as f32 + 0.5) / 30.0;
        let (left, right) = (120.0 + 60.0 * v, 240.0 + 15.0 * v);
        let want = left + (right - left) * (0.5 / 30.0);
        assert!(
            (p.values[y * 60 + 30] - want).abs() < 0.2,
            "{} {want}",
            p.values[y * 60 + 30]
        );
    }
}

#[test]
fn unusable_meshes_are_left_to_the_caller() {
    let make = |bits, decode| Mesh {
        kind: Kind::Lattice { per_row: 2 },
        data: &[1; 99],
        bits_coordinate: bits,
        bits_component: 8,
        decode,
        function: None,
    };
    assert!(
        make(16, vec![0.0, 1.0, 0.0, 1.0, 0.0, 1.0])
            .paint(&Matrix::IDENTITY, 4, 4, |_| None)
            .is_some()
    );
    assert!(
        make(7, vec![0.0, 1.0, 0.0, 1.0, 0.0, 1.0])
            .paint(&Matrix::IDENTITY, 4, 4, |_| None)
            .is_none()
    );
    assert!(
        make(16, vec![0.0, 1.0])
            .paint(&Matrix::IDENTITY, 4, 4, |_| None)
            .is_none()
    );
    assert!(
        make(16, vec![0.0; 14])
            .paint(&Matrix::IDENTITY, 4, 4, |_| None)
            .is_none()
    );
}
