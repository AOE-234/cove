use super::encode::{filter, zlib};
use super::inflate::{Found, Sink, ahead, inflate, salvage, stream, whole};
use super::*;
use crate::test_rng::Rng;

fn bytes(rng: &mut Rng, n: usize) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    while out.len() < n {
        let len = 1 + rng.below(400);
        match rng.below(4) {
            0 => out.extend(vec![rng.below(256) as u8; len]),
            1 if !out.is_empty() => {
                let from = out.len() - 1 - rng.below(out.len().min(32768));
                (from..from + len).for_each(|i| out.push(out[i]));
            }
            2 => out.extend((0..len).map(|_| rng.below(256) as u8)),
            _ => out.extend((0..len).map(|_| 100 + rng.below(6) as u8)),
        }
    }
    out.truncate(n);
    out
}

#[test]
fn streams_decode_the_same_in_order_and_in_pieces() {
    let mut rng = Rng::new(31);
    for round in 0..40 {
        let data = {
            let n = rng.below(600_000);
            bytes(&mut rng, n)
        };
        let packed = zlib(&data, [40, 700, 20_000][round % 3], &mut rng);
        assert!(
            inflate(&packed, usize::MAX) == Ok(data.clone()),
            "round {round}, in order"
        );
        for piece in [300, 5000, 1 << 20] {
            let mut out = Vec::new();
            stream(&packed, piece, |parts| {
                out.extend(parts.concat());
                Ok(true)
            })
            .expect("a sound stream");
            assert!(out == data, "round {round}, pieces of {piece}");
        }
    }
}

#[test]
fn streams_follow_each_other() {
    let mut rng = Rng::new(32);
    let data: Vec<_> = [300_000, 0, 5_000_000, 70_000]
        .map(|n| bytes(&mut rng, n))
        .into();
    let mut packed: Vec<_> = data
        .iter()
        .map(|data| zlib(data, 20_000, &mut rng))
        .collect();
    packed.insert(2, b"no stream".to_vec());
    let cut = packed[3].len() / 2;
    packed.push(packed[3][..cut].to_vec());
    let streams: Vec<_> = packed.iter().map(|p| &p[..]).collect();
    let mut got = vec![Vec::new(); streams.len()];
    let mut ends = Vec::new();
    ahead(&streams, 10_000, 100, |i, found| {
        assert_eq!(i, ends.len());
        match found {
            Found::Bytes(bytes) => {
                got[i].extend_from_slice(&bytes[100..]);
                return Some(bytes);
            }
            Found::Damage => ends.push(false),
            Found::End => ends.push(true),
        }
        Some(Vec::new())
    });
    assert_eq!(ends, [true, true, false, true, true, false]);
    assert!(
        got[0] == data[0]
            && got[1] == data[1]
            && got[2].is_empty()
            && got[3] == data[2]
            && got[4] == data[3]
    );
    assert!(data[2].starts_with(&got[5]) && !got[5].is_empty());
    let mut calls = 0;
    ahead(&streams, 10_000, 0, |_, _| {
        calls += 1;
        None
    });
    assert_eq!(calls, 1);
}

#[test]
fn long_codes_follow_each_other() {
    let mut rng = Rng::new(5);
    for round in 0..12 {
        let mut data = Vec::new();
        while data.len() < 300_000 {
            data.extend((0..rng.below(300)).map(|_| 60 + rng.below(3) as u8));
            data.extend((0..rng.below(8)).map(|_| rng.next() as u8));
            let from = data.len().saturating_sub(1 + rng.below(200));
            data.extend_from_within(from..data.len().min(from + 6));
        }
        let packed = zlib(&data, [2_000, 60_000][round % 2], &mut rng);
        assert!(
            inflate(&packed, usize::MAX).as_ref() == Ok(&data),
            "round {round}, in order"
        );
        assert!(
            whole(&packed, usize::MAX).as_ref() == Some(&data),
            "round {round}, on all threads"
        );
        assert!(
            whole(&packed, data.len() - 1).is_none(),
            "round {round}, longer than wanted"
        );
    }
}

#[derive(Default)]
struct Kept(Vec<u8>, usize);

impl Sink for Kept {
    fn room(&mut self, len: usize) -> &mut [u8] {
        let from = self.0.len();
        self.0.resize(from + len, 0);
        &mut self.0[from..]
    }

    fn full(&mut self) -> bool {
        self.1 += 1;
        true
    }
}

#[test]
fn what_is_before_the_damage_is_salvaged() {
    let mut rng = Rng::new(41);
    let some = bytes(&mut rng, 100_000);
    let data = some.repeat(700);
    let mut packed = zlib(&data, 50_000, &mut rng);
    for skip in [0, 12_345, 69_000_000] {
        let mut all = Kept::default();
        salvage(&packed, skip, &mut all);
        assert!(
            all.0 == data[skip..] && all.1 == if skip < 1 << 26 { 2 } else { 1 },
            "{skip}"
        );
    }
    packed.truncate(packed.len() / 2);
    let mut half = Kept::default();
    salvage(&packed, 7, &mut half);
    assert!(half.0.len() > data.len() / 3 && half.0 == data[7..7 + half.0.len()]);
}

#[test]
fn damaged_streams_are_survived() {
    let mut rng = Rng::new(77);
    let data = bytes(&mut rng, 60_000);
    let packed = zlib(&data, 900, &mut rng);
    let mut noticed = 0;
    for _ in 0..300 {
        let mut bad = packed.clone();
        for _ in 0..1 + rng.below(3) {
            let at = rng.below(bad.len());
            bad[at] ^= 1 << rng.below(8);
        }
        if rng.below(3) == 0 {
            bad.truncate(rng.below(bad.len()));
        }
        let whole = inflate(&bad, 1 << 24);
        let mut out = Vec::new();
        let pieces = stream(&bad, 4000, |parts| {
            out.extend(parts.concat());
            Ok(out.len() < 1 << 24)
        });
        if let Ok(whole) = whole {
            assert!(
                pieces.is_err() || out == whole,
                "two readings of one stream"
            );
        } else {
            noticed += 1;
        }
    }
    assert!((1..300).contains(&noticed), "{noticed}");
    assert!(inflate(&[], 10).is_err() && inflate(&[0x78, 0x9c], 10).is_err());
}

fn picture(
    rng: &mut Rng,
    width: usize,
    height: usize,
    n: usize,
    bits: usize,
) -> (Vec<u32>, Vec<u8>, usize) {
    let mut samples = Vec::new();
    for y in 0..height {
        for x in 0..width {
            for c in 0..n {
                let smooth = ((x * (c + 1) + 2 * y) as f64 / 90.0).sin() * 0.5 + 0.5;
                let v = if (x / 9 + y / 7) % 5 == 0 {
                    rng.unit()
                } else {
                    smooth
                };
                samples.push((v * f64::from((1u32 << bits) - 1)).round() as u32);
            }
        }
    }
    let stride = (width * n * bits).div_ceil(8);
    let mut rows = vec![0u8; stride * height];
    for (i, v) in samples.iter().enumerate() {
        let (y, x) = (i / (width * n), i % (width * n));
        for b in 0..bits {
            let at = x * bits + b;
            rows[y * stride + at / 8] |= ((v >> (bits - 1 - b) & 1) as u8) << (7 - at % 8);
        }
    }
    (samples, rows, stride)
}

fn brute(samples: &[u32], image: &Image, place: &Place) -> Reduced {
    let n = image.components;
    let mut out = Reduced {
        values: Vec::new(),
        coverage: Vec::new(),
    };
    let overlap = |i: usize, size: usize, (a, b): (f64, f64), pixel: usize| {
        let (p, q) = (
            a + (b - a) * i as f64 / size as f64,
            a + (b - a) * (i + 1) as f64 / size as f64,
        );
        (p.max(q).min(pixel as f64 + 1.0) - p.min(q).max(pixel as f64)).max(0.0)
    };
    for py in 0..place.height {
        for px in 0..place.width {
            let (mut area, mut sums) = (0.0, vec![0.0; n]);
            for y in 0..image.height {
                let h = overlap(y, image.height, place.y, py);
                for x in (0..image.width).filter(|_| h > 0.0) {
                    let a = h * overlap(x, image.width, place.x, px);
                    area += a;
                    (0..n).for_each(|c| {
                        sums[c] += a * f64::from(samples[(y * image.width + x) * n + c])
                    });
                }
            }
            out.coverage.push(area as f32);
            for (c, s) in sums.iter().enumerate() {
                let (d0, d1) = image.decode.map_or((0.0, 1.0), |d| d[c]);
                let mean = if area > 0.0 {
                    d0 + s / area / f64::from((1u32 << image.bits) - 1) * (d1 - d0)
                } else {
                    0.0
                };
                out.values.push(mean as f32);
            }
        }
    }
    out
}

#[test]
fn random_images_equal_the_full_decode() {
    let mut rng = Rng::new(5);
    let mut drawn = 0;
    for round in 0..150 {
        let (n, bits) = ([1, 3, 4][round % 3], [1, 2, 4, 8, 16][round / 3 % 5]);
        let (width, height) = (20 + rng.below(90), 20 + rng.below(90));
        let (samples, rows, stride) = picture(&mut rng, width, height, n, bits);
        let predictor = match rng.below(4) {
            0 => Predictor::None,
            1 if bits >= 8 => Predictor::Tiff,
            _ => Predictor::Png,
        };
        let one = (rng.below(3) == 0).then(|| rng.below(5) as u8);
        let mut tags = Rng::new(round as u64);
        let raw = filter(&rows, stride, n, bits, predictor, |_| {
            one.unwrap_or_else(|| tags.below(5) as u8)
        });
        let decode: Vec<(f64, f64)> = (0..n).map(|_| (rng.unit(), rng.unit())).collect();
        let data = zlib(&raw, 300, &mut rng);
        let image = Image {
            data: &data,
            width,
            height,
            components: n,
            bits,
            predictor,
            decode: (rng.below(2) == 0).then_some(&decode),
        };
        let place = {
            let mut along = |size: usize| {
                let (from, length) = (
                    rng.real(-6.0, 12.0),
                    size as f64
                        / if rng.below(4) == 0 {
                            1.0
                        } else {
                            rng.real(1.0, 9.0)
                        },
                );
                if rng.below(2) == 0 {
                    (from, from + length)
                } else {
                    (from + length, from)
                }
            };
            Place {
                x: along(width),
                y: along(height),
                width: 24,
                height: 20,
            }
        };
        let want = brute(&samples, &image, &place);
        for piece in [200, 3000, 1 << 20] {
            let Some(got) = reduce_in_pieces(&image, &place, Some(piece)) else {
                assert!(
                    [place.x, place.y]
                        .iter()
                        .zip([width, height])
                        .any(|(p, n)| (p.1 - p.0).abs() > n as f64),
                    "round {round}"
                );
                continue;
            };
            drawn += 1;
            let worst = |a: &[f32], b: &[f32]| {
                a.iter()
                    .zip(b)
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0, f32::max)
            };
            assert!(worst(&got.coverage, &want.coverage) < 1e-6, "round {round}");
            let seen: Vec<f32> = got
                .coverage
                .iter()
                .flat_map(|c| vec![f32::from(*c > 1e-6); n])
                .collect();
            let shown = |v: &[f32]| v.iter().zip(&seen).map(|(v, s)| v * s).collect::<Vec<_>>();
            let error = worst(&shown(&got.values), &shown(&want.values));
            assert!(
                error < 2e-6,
                "round {round}, {n}x{bits} bits, {predictor:?}, pieces of {piece}: {error}"
            );
        }
    }
    assert!(drawn > 400, "{drawn}");
}

#[test]
fn division_does_not_change_the_result() {
    let mut rng = Rng::new(6);
    let (_, rows, stride) = picture(&mut rng, 300, 400, 3, 8);
    let raw = filter(&rows, stride, 3, 8, Predictor::Png, |y| (y / 60 % 5) as u8);
    let data = zlib(&raw, 5000, &mut rng);
    let image = Image {
        data: &data,
        width: 300,
        height: 400,
        components: 3,
        bits: 8,
        predictor: Predictor::Png,
        decode: None,
    };
    let place = Place {
        x: (-3.3, 40.1),
        y: (61.7, 2.2),
        width: 38,
        height: 64,
    };
    let whole = reduce(&image, &place).expect("drawn");
    for piece in [150, 1111, 40_000] {
        let got = reduce_in_pieces(&image, &place, Some(piece)).expect("drawn");
        assert!(got.values == whole.values && got.coverage == whole.coverage);
    }
}

#[test]
fn other_images_are_left_to_the_caller() {
    let mut rng = Rng::new(9);
    let (_, rows, stride) = picture(&mut rng, 40, 40, 3, 8);
    let raw = filter(&rows, stride, 3, 8, Predictor::Png, |_| 4);
    let data = zlib(&raw, 500, &mut rng);
    let image = || Image {
        data: &data,
        width: 40,
        height: 40,
        components: 3,
        bits: 8,
        predictor: Predictor::Png,
        decode: None,
    };
    let place = |w: f64| Place {
        x: (0.0, w),
        y: (0.0, 10.0),
        width: 10,
        height: 10,
    };
    assert!(reduce(&image(), &place(10.0)).is_some());
    assert!(reduce(&image(), &place(41.0)).is_none(), "enlarged");
    assert!(
        reduce(&image(), &place(0.0)).is_none() && reduce(&image(), &place(f64::NAN)).is_none(),
        "no size"
    );
    assert!(
        reduce(
            &Image {
                components: 2,
                ..image()
            },
            &place(10.0)
        )
        .is_none()
    );
    assert!(reduce(&Image { bits: 5, ..image() }, &place(10.0)).is_none());
    assert!(
        reduce(
            &Image {
                height: 41,
                ..image()
            },
            &place(10.0)
        )
        .is_none(),
        "too little data"
    );
    assert!(
        reduce(
            &Image {
                decode: Some(&[(0.0, 2.0); 3]),
                ..image()
            },
            &place(10.0)
        )
        .is_none(),
        "clipped colours"
    );
    let mut wrong = raw.clone();
    wrong[(stride + 1) * 7] = 9;
    assert!(
        reduce(
            &Image {
                data: &zlib(&wrong, 500, &mut rng),
                ..image()
            },
            &place(10.0)
        )
        .is_none(),
        "no such filter"
    );
    let away = reduce(
        &image(),
        &Place {
            x: (50.0, 60.0),
            ..place(10.0)
        },
    )
    .expect("empty");
    assert!(away.coverage.iter().all(|c| *c == 0.0));
}
