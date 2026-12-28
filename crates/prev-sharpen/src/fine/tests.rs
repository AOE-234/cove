use super::*;

// Measure the middle four fine samples under each original pixel.
// An off-centre minimum elsewhere in the row cannot pass this test.
fn check_peak_gaps(rows: &[[u8; 8]], gaps: &[(usize, usize, usize)]) {
    let (w, s) = (32, 4);
    let mut src = vec![241u8; w * (rows.len() + 10)];
    for (y, row) in rows.iter().enumerate() {
        for (x, &ink) in row.iter().enumerate() {
            src[(y + 5) * w + x + 12] = 255 - ink;
        }
    }
    for strong in [false, true] {
        let mut dst = vec![0; src.len() * s * s];
        plane(&src, &mut dst, w, s, strong);
        for &(y, left, right) in gaps {
            let light = |x: usize| {
                let j = ((y + 5) * s + 1) * w * s + (12 + x) * s + 1;
                [j, j + 1, j + w * s, j + w * s + 1]
                    .map(|k| i32::from(dst[k]))
                    .iter()
                    .sum::<i32>()
                    / 4
            };
            let wall = light(left).max(light(right));
            let hole = (left + 1..right).map(light).min().unwrap();
            assert!(
                wall < 125 && hole >= wall + 36,
                "{strong} row {y}: dimmer wall contrast at {wall}, gap {hole}"
            );
        }
    }
}

#[test]
fn narrow_parallel_peaks_keep_one_and_two_sample_gaps() {
    for (trace, right) in [
        ([14, 14, 145, 140, 190, 31, 14, 14], 4),
        ([14, 14, 193, 189, 205, 64, 14, 14], 4),
        ([14, 14, 180, 132, 135, 183, 14, 14], 5),
    ] {
        check_peak_gaps(
            &[trace; 24],
            &[(5, 2, right), (12, 2, right), (18, 2, right)],
        );
    }
}

#[test]
fn hollow_singlet_opens_where_the_two_walls_diverge() {
    let mut rows = vec![[14, 14, 30, 205, 24, 14, 14, 14]; 14];
    rows.extend([
        [14, 14, 86, 127, 130, 22, 14, 14],
        [14, 14, 105, 92, 134, 32, 14, 14],
        [14, 14, 118, 68, 126, 60, 14, 14],
        [14, 14, 128, 45, 68, 137, 38, 14],
        [14, 48, 139, 28, 14, 84, 134, 45],
        [108, 140, 82, 14, 14, 14, 85, 138],
    ]);
    check_peak_gaps(&rows, &[(15, 2, 4), (16, 2, 4), (17, 2, 5)]);
}

// A subpixel diagonal crossing the sensor grid changes phase every
// column. A uniform bond must not turn into periodic dots.
#[test]
fn fine_grid_recovers_faint_diagonals_without_joining_parallel_strokes() {
    let (w, h, s) = (80, 68, 4);
    let y_at = |x: f32| 8.3 + 0.57 * x;
    let mut mask = vec![0; w * h];
    for (i, pixel) in mask.iter_mut().enumerate() {
        let y = (i / w) as f32 - y_at((i % w) as f32);
        let d = y.abs().min((y - 4.).abs());
        *pixel = (88. * (-2. * d * d).exp()).round() as u8;
    }
    let page: Vec<_> = mask.iter().map(|&a| 242 - a).collect();
    for strong in [false, true] {
        let mut out = vec![0; page.len() * s * s];
        plane(&page, &mut out, w, s, strong);
        let mut peaks = Vec::new();
        for x in 10 * s..(w - 10) * s {
            let center = ((y_at((x as f32 + 0.5) / s as f32 - 0.5) + 0.5) * s as f32) as usize;
            let at = |y| 242u8.saturating_sub(out[y * w * s + x]);
            for y in [center, center + 4 * s] {
                peaks.push((y - s..=y + s).map(at).max().unwrap());
            }
            assert!(at(center + 2 * s) < 8, "merged bonds");
            assert_eq!(out[(center - 3 * s) * w * s + x], 242);
        }
        let min = peaks.iter().copied().min().unwrap();
        let max = peaks.iter().copied().max().unwrap();
        assert!(min >= 130 && max - min < 35);
    }
}

#[test]
fn faint_crossbars_survive_between_the_counters_of_crowded_small_type() {
    // Synthetic five-pixel-high eights. There is less ink on the
    // connecting stroke than at the top and bottom of each loop.
    let source = [
        [57, 104, 63, 18],
        [90, 28, 93, 26],
        [40, 52, 49, 22],
        [88, 20, 86, 25],
        [55, 98, 57, 18],
    ];
    let (w, h, s) = (48, 22, 4);
    let paper = 237u8;
    let mut pattern = vec![paper; w * h];
    for (y, row) in source.into_iter().enumerate() {
        for x in 0..36 {
            pattern[(y + 8) * w + x + 5] = paper - row[x % 4];
        }
    }
    for strong in [false, true] {
        let mut out = vec![0; w * h * s * s];
        plane(&pattern, &mut out, w, s, strong);
        for left in (13..33).step_by(4) {
            let dark = |x: usize, y: usize| {
                let at = ((8 + y) * s + 1) * w * s + (left + x) * s + 1;
                [at, at + 1, at + w * s, at + w * s + 1]
                    .map(|p| 237 - i32::from(out[p]))
                    .iter()
                    .sum::<i32>()
                    / 4
            };
            let bridge = dark(1, 2);
            let hole = dark(1, 1).max(dark(1, 3));
            assert!(bridge > hole, "{strong}: crossbar {bridge}, holes {hole}");
            assert!(dark(1, 0) > 120 && dark(0, 3) > 108);
            assert!(dark(3, 2) < 42, "separate neighboring glyphs");
        }
    }
}

#[test]
fn fine_grid_keeps_flat_paper_around_small_print() {
    let (w, h, s) = (48, 28, 4);
    let paper = 232u8;
    let mut src = vec![paper; w * h];
    for y in 6..22 {
        for x in [12, 16, 27, 31] {
            for (dx, a) in [(0, 35u16), (1, 116), (2, 26)] {
                src[y * w + x + dx] = ((10 * a + u16::from(paper) * (255 - a)) / 255) as u8;
            }
        }
    }
    for strong in [false, true] {
        let mut dst = vec![0; src.len() * s * s];
        plane(&src, &mut dst, w, s, strong);
        for y in 8 * s..20 * s {
            let row = &dst[y * w * s..][..w * s];
            for (x, pixel) in row.iter().enumerate() {
                if x < 9 * s || x > 36 * s || (21 * s..24 * s).contains(&x) {
                    assert_eq!(pixel, &paper);
                }
                assert!(*pixel <= paper + 1, "white fringe at {x} {pixel}");
            }
            let darkest = row[12 * s..15 * s].iter().min().unwrap();
            assert!(*darkest < 105, "weak stroke {darkest}");
        }
    }
}

#[test]
fn fine_grid_keeps_a_constant_shade_including_image_edges() {
    for s in 1..=4 {
        let mut out = vec![0; 27 * 13 * s * s];
        plane(&[113; 27 * 13], &mut out, 27, s, false);
        assert!(out.iter().all(|&v| v == 113));
    }
}

#[test]
fn fine_grid_strips_join_exactly_in_a_diagonal_gradient() {
    let (w, h, s) = (31, 112, 3);
    let src: Vec<_> = (0..w * h)
        .map(|i| ((i % w * 3 + i / w * 2) % 11 * 24) as u8)
        .collect();
    let mut full = vec![0; src.len() * s * s];
    let mut split = full.clone();
    band(&src, &mut full, w, s, 0, true, 0.6);
    for (i, rows) in split.chunks_mut(w * s * 59).enumerate() {
        band(&src, rows, w, s, i * 59, true, 0.6);
    }
    assert!(split == full);
}
