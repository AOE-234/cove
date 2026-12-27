//! Damage a clean picture in a known way and see how close the restored one
//! comes to it. The pictures in `truth` were drawn for this and show nobody's
//! work.
use prev_sharpen::{Choice, Mode, Settings, Strength, restore};
use std::sync::atomic::AtomicBool;

#[derive(Clone)]
struct Picture {
    w: usize,
    h: usize,
    /// Red, green and blue, from 0 to 255.
    v: Vec<f32>,
}

fn truth(name: &str) -> Picture {
    let path = format!("{}/tests/truth/{name}.png", env!("CARGO_MANIFEST_DIR"));
    let image = image::open(path).unwrap().into_rgb8();
    Picture {
        w: image.width() as usize,
        h: image.height() as usize,
        v: image.into_raw().into_iter().map(f32::from).collect(),
    }
}

impl Picture {
    fn at(&self, x: isize, y: isize, c: usize) -> f32 {
        let x = x.clamp(0, self.w as isize - 1) as usize;
        let y = y.clamp(0, self.h as isize - 1) as usize;
        self.v[(y * self.w + x) * 3 + c]
    }

    fn each(&self, f: impl Fn(usize, usize, usize) -> f32) -> Self {
        let mut v = Vec::with_capacity(self.v.len());
        for y in 0..self.h {
            for x in 0..self.w {
                v.extend((0..3).map(|c| f(x, y, c)));
            }
        }
        Self { v, ..*self }
    }

    fn weighted(&self, kernel: &[(isize, isize, f32)]) -> Self {
        let sum: f32 = kernel.iter().map(|k| k.2).sum();
        self.each(|x, y, c| {
            (kernel.iter())
                .map(|&(dx, dy, w)| w * self.at(x as isize + dx, y as isize + dy, c))
                .sum::<f32>()
                / sum
        })
    }

    fn blurred(&self, sigma: f32) -> Self {
        let r = (3.5 * sigma).ceil() as isize;
        let bell = |d: isize| (-0.5 * (d as f32 / sigma).powi(2)).exp();
        let line: Vec<_> = (-r..=r).map(|d| (d, 0, bell(d))).collect();
        let down: Vec<_> = (-r..=r).map(|d| (0, d, bell(d))).collect();
        self.weighted(&line).weighted(&down)
    }

    /// The camera moved this many pixels while the shutter was open.
    fn shaken(&self, length: f32, degrees: f32) -> Self {
        let (s, c) = degrees.to_radians().sin_cos();
        let mut kernel = Vec::new();
        for i in 0..200 {
            let t = length * (i as f32 / 199. - 0.5);
            let (x, y) = (t * c, -t * s);
            let (fx, fy) = (x - x.floor(), y - y.floor());
            let (x, y) = (x.floor() as isize, y.floor() as isize);
            kernel.extend([
                (x, y, (1. - fx) * (1. - fy)),
                (x + 1, y, fx * (1. - fy)),
                (x, y + 1, (1. - fx) * fy),
                (x + 1, y + 1, fx * fy),
            ]);
        }
        kernel.sort_by_key(|k| (k.1, k.0));
        kernel.dedup_by(|a, b| {
            let same = (a.0, a.1) == (b.0, b.1);
            b.2 += if same { a.2 } else { 0. };
            same
        });
        self.weighted(&kernel)
    }

    /// Grain with this spread, the same on every run.
    fn grainy(&self, spread: f32) -> Self {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 40) as f32 / (1 << 24) as f32
        };
        let mut out = self.clone();
        for v in &mut out.v {
            *v += spread * 1.225 * (next() + next() + next() + next() - 2.) * 1.414;
        }
        out
    }

    fn jpeg(&self, quality: u8) -> Self {
        let mut file = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut file, quality)
            .encode(
                &self.bytes(),
                self.w as u32,
                self.h as u32,
                image::ExtendedColorType::Rgb8,
            )
            .unwrap();
        let image = image::load_from_memory(&file).unwrap().into_rgb8();
        Self {
            v: image.into_raw().into_iter().map(f32::from).collect(),
            ..*self
        }
    }

    fn reduced(&self, by: usize) -> Self {
        let small = Self {
            w: self.w / by,
            h: self.h / by,
            v: vec![0.; self.w / by * (self.h / by) * 3],
        };
        small.each(|x, y, c| {
            let all = (0..by * by)
                .map(|i| self.at((x * by + i % by) as isize, (y * by + i / by) as isize, c));
            all.sum::<f32>() / (by * by) as f32
        })
    }

    fn negative(&self) -> Self {
        self.each(|x, y, c| 255. - self.at(x as isize, y as isize, c))
    }

    fn bytes(&self) -> Vec<u8> {
        self.v.iter().map(|v| (v + 0.5) as u8).collect()
    }

    fn sharpened(&self, scale: usize, settings: Settings) -> Self {
        let bytes = restore::<3>(
            &self.bytes(),
            self.w,
            scale,
            settings,
            &AtomicBool::new(false),
        );
        let bytes = bytes.unwrap();
        assert_eq!(bytes.len(), self.v.len() * scale * scale);
        Self {
            w: self.w * scale,
            h: self.h * scale,
            v: bytes.into_iter().map(f32::from).collect(),
        }
    }

    /// The mean squared difference from another picture of this size.
    fn error(&self, other: &Self) -> f32 {
        assert_eq!((self.w, self.h), (other.w, other.h));
        let sum: f32 = self
            .v
            .iter()
            .zip(&other.v)
            .map(|(a, b)| (a - b).powi(2))
            .sum();
        sum / self.v.len() as f32
    }

    /// How much brightness varies within a rectangle that shows bare paper.
    fn roughness(&self, [x, y, w, h]: [usize; 4]) -> f32 {
        let all: Vec<f32> = (y..y + h)
            .flat_map(|y| (x..x + w).map(move |x| (x, y)))
            .map(|(x, y)| self.at(x as isize, y as isize, 1))
            .collect();
        let mean = all.iter().sum::<f32>() / all.len() as f32;
        (all.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / all.len() as f32).sqrt()
    }

    /// The strongest change from one pixel to the next along a row.
    fn steepest(&self, y: usize, xs: std::ops::Range<usize>) -> f32 {
        xs.map(|x| {
            (self.at(x as isize + 1, y as isize, 1) - self.at(x as isize, y as isize, 1)).abs()
        })
        .fold(0., f32::max)
    }
}

/// Restoring must remove at least this share of the damage, at the size of
/// the original and at twice the size.
#[track_caller]
fn removes(share: f32, truth: &Picture, damaged: &Picture) -> Picture {
    let damaged = Picture {
        v: damaged.bytes().into_iter().map(f32::from).collect(),
        ..*damaged
    };
    let before = damaged.error(truth);
    for scale in [1, 2] {
        let after = damaged.sharpened(scale, Settings::default());
        let error = after.reduced(scale).error(truth);
        assert!(
            error < before * (1. - share),
            "{scale}x: {before} -> {error}"
        );
        if scale == 2 {
            return after;
        }
    }
    unreachable!()
}

#[test]
fn a_figure_far_out_of_focus_comes_back() {
    let truth = truth("diagram");
    let damaged = truth.blurred(2.5).grainy(1.);
    // Its smallest labels cannot be read for certain and stay a little soft.
    let after = removes(0.34, &truth, &damaged).reduced(2);
    // But no side of a letter fades beside the other: an L would read as a
    // t, and an 8 as a 1. These begin a word, with paper on their left.
    for (name, x, y) in [("L", 136, 183), ("H", 176, 183), ("D", 292, 8)] {
        let faintest = |p: &Picture| {
            let mut ink: Vec<f32> = (0..12 * 12)
                .map(|i| (x + i % 12, y + i / 12))
                .filter(|&(x, y)| truth.at(x, y, 1) < 128.)
                .map(|(x, y)| 255. - p.at(x, y, 1))
                .collect();
            ink.sort_by(f32::total_cmp);
            ink[ink.len() / 10] / ink[ink.len() * 9 / 10]
        };
        let (before, now) = (faintest(&damaged), faintest(&after));
        assert!(now > 0.55 * before, "{name}: {before} -> {now}");
    }
}

#[test]
fn a_shaken_photo_of_homework_becomes_readable() {
    let truth = truth("homework");
    let damaged = truth.shaken(9., 22.).blurred(0.45).grainy(1.6);
    removes(0.85, &truth, &damaged);
}

#[test]
fn a_hard_compressed_figure_loses_its_blocks() {
    let truth = truth("diagram");
    let damaged = truth.blurred(0.7).jpeg(25);
    let after = removes(0.1, &truth, &damaged);
    // Bare paper between the labels, where compression leaves its specks.
    let paper = [130, 110, 100, 50];
    assert!(after.roughness(paper.map(|v| 2 * v)) <= damaged.roughness(paper) + 0.1);
}

#[test]
fn faint_pencil_in_shadow_turns_dark_on_even_paper() {
    let drawn = truth("homework");
    let light = |x: usize, y: usize| 200. - 0.18 * x as f32 - 0.14 * y as f32;
    // Twelve levels between the pencil and the paper it stands on.
    let damaged = drawn
        .each(|x, y, c| light(x, y) - 12. * (1. - drawn.at(x as isize, y as isize, c) / 250.))
        .blurred(0.7)
        .grainy(1.2);
    let after = damaged.sharpened(2, Settings::default());
    let mean = |p: &Picture, dark: bool, of: &Picture, scale: usize| {
        let all: Vec<f32> = (0..of.h)
            .flat_map(|y| (0..of.w).map(move |x| (x as isize, y as isize)))
            .filter(|&(x, y)| {
                if dark {
                    of.at(x, y, 1) < 60.
                } else {
                    of.at(x, y, 1) > 245.
                }
            })
            .map(|(x, y)| p.at(x * scale as isize, y * scale as isize, 1))
            .collect();
        all.iter().sum::<f32>() / all.len() as f32
    };
    let contrast = |p, scale| mean(p, false, &drawn, scale) - mean(p, true, &drawn, scale);
    assert!(contrast(&damaged, 1) < 12.);
    assert!(contrast(&after, 2) > 90., "{}", contrast(&after, 2));
    // The shadow is gone: both ends of the page are equally light.
    let paper = |x: isize, y: isize| after.at(2 * x, 2 * y, 1);
    assert!((paper(3, 3) - paper(336, 233)).abs() < 8.);
    assert!(paper(336, 233) > 235.);
    // Unless the reader asked to keep it.
    let off = Settings {
        rescue: Choice::Off,
        ..Default::default()
    };
    let kept = damaged.sharpened(1, off);
    assert!(kept.at(3, 3, 1) - kept.at(336, 233, 1) > 60.);
}

#[test]
fn light_print_on_a_dark_slide_sharpens_like_its_negative() {
    let truth = truth("slide");
    let damaged = truth.blurred(1.25).jpeg(80);
    removes(0.7, &truth, &damaged);
    let light = damaged.sharpened(1, Settings::default());
    let dark = damaged
        .negative()
        .sharpened(1, Settings::default())
        .negative();
    assert!(
        light.error(&dark) < 0.1 * damaged.error(&truth),
        "{}",
        light.error(&dark)
    );
}

#[test]
fn a_print_screen_turns_into_smooth_shades() {
    // A picture of soft shades, printed in dots, with a line of text below.
    let text = truth("homework");
    let shade = |x: usize| 70. + 0.4 * x as f32;
    let whole = text.each(|x, y, c| {
        if y < 130 {
            shade(x)
        } else {
            text.at(x as isize, y as isize, c)
        }
    });
    let turn = std::f32::consts::TAU / 4.6 * std::f32::consts::FRAC_1_SQRT_2;
    let dots = whole.each(|x, y, c| {
        if y >= 130 {
            return whole.at(x as isize, y as isize, c);
        }
        let fine = (0..9).map(|i| {
            let (x, y) = (
                x as f32 + (i % 3) as f32 / 3.,
                y as f32 + (i / 3) as f32 / 3.,
            );
            let (a, b) = ((x + y) * turn, (x - y) * turn);
            let wave = 0.5 + 0.25 * (a.cos() + b.cos());
            f32::from(wave < shade(x as usize) / 255.) * 255.
        });
        fine.sum::<f32>() / 9.
    });
    let damaged = dots.blurred(0.6).grainy(1.2);
    let after = damaged.sharpened(1, Settings::default());
    let area = [100, 40, 12, 60];
    assert!(damaged.roughness(area) > 20.);
    assert!(after.roughness(area) < 6., "{}", after.roughness(area));
    // The line of text does not suffer for it.
    let edge = |p: &Picture| p.steepest(174, 0..320);
    assert!(edge(&after) >= edge(&damaged));
}

#[test]
fn tiny_formulas_keep_every_line_apart() {
    let truth = truth("formulas");
    let damaged = truth.blurred(1.15).grainy(0.8);
    let after = removes(0.75, &truth, &damaged);
    // The double bond at the top right stays two lines with paper between.
    let y = 52;
    let lines = (216..240).map(|x| truth.at(x, y, 1)).collect::<Vec<_>>();
    let count = |v: &[f32], ink: f32, paper: f32| {
        let mut found = 0;
        let mut on = false;
        for &v in v {
            if !on && v < ink {
                (on, found) = (true, found + 1);
            } else if on && v > paper {
                on = false;
            }
        }
        found
    };
    assert_eq!(count(&lines, 140., 200.), 2, "{lines:?}");
    let lines: Vec<f32> = (432..480).map(|x| after.at(x, 2 * y, 1)).collect();
    assert_eq!(count(&lines, 140., 200.), 2, "{lines:?}");
}

#[test]
fn a_photo_beside_a_chart_stays_a_photo() {
    let truth = truth("mixed");
    let damaged = truth.blurred(1.1).jpeg(85);
    let after = removes(0.6, &truth, &damaged);
    // Edges in a photo get no outline: nothing much lighter or darker than
    // what the original has nearby.
    for y in (4..190).step_by(3) {
        for x in (4..172).step_by(3) {
            let near = (0..49).map(|i| truth.at(x + i % 7 - 3, y + i / 7 - 3, 1));
            let (low, high) = near.fold((255f32, 0f32), |(l, h), v| (l.min(v), h.max(v)));
            let v = after.at(2 * x, 2 * y, 1);
            assert!(
                (low - 16. ..=high + 16.).contains(&v),
                "({x}, {y}): {v}, {low} to {high}"
            );
        }
    }
}

#[test]
fn a_grainy_phone_photo_gains_clear_letters_not_grain() {
    let truth = truth("homework");
    let damaged = truth.shaken(3.2, -38.).blurred(1.45).grainy(5.).jpeg(88);
    let after = removes(0.24, &truth, &damaged);
    let paper = [280, 60, 50, 30];
    assert!(damaged.roughness(paper) > 2.5);
    assert!(after.roughness(paper.map(|v| 2 * v)) < 0.5 * damaged.roughness(paper));
}

/// Letters five pixels high, so small that a wrong guess makes another one.
/// Each must still look most like itself, not like one of its neighbours.
#[test]
fn a_letter_is_never_turned_into_another() {
    let truth = truth("table");
    let letters = [
        ('a', 84, 435),
        ('e', 150, 435),
        ('a', 172, 435),
        ('e', 75, 515),
        ('s', 159, 515),
        ('o', 179, 515),
        ('c', 91, 595),
        ('e', 111, 595),
        ('e', 177, 595),
        ('a', 199, 595),
    ];
    let patch = |from: &Picture, x: isize, y: isize| -> Vec<f32> {
        let v: Vec<f32> = (0..23 * 22)
            .map(|i| from.at(x + i % 22 - 1, y + i / 22 - 1, 1))
            .collect();
        let mean = v.iter().sum::<f32>() / v.len() as f32;
        let size = v.iter().map(|v| (v - mean).powi(2)).sum::<f32>().sqrt();
        v.iter().map(|v| (v - mean) / size).collect()
    };
    // One clean example of each: a, e, s, o and c.
    let clean = [0, 1, 4, 5, 6].map(|i| letters[i]);
    let clean = clean.map(|(name, x, y)| (name, patch(&truth, x, y)));
    let small = truth.reduced(4);
    for damaged in [
        small.clone(),
        small.blurred(0.5),
        small.blurred(0.7).jpeg(25),
    ] {
        let after = damaged.sharpened(4, Settings::default());
        let read = letters.map(|(_, x, y)| {
            let near = (0..25).map(|i| patch(&after, x + i % 5 - 2, y + i / 5 - 2));
            let near: Vec<_> = near.collect();
            let like = |other: &[f32]| {
                let match_of = |v: &Vec<f32>| v.iter().zip(other).map(|(a, b)| a * b).sum();
                near.iter().map(match_of).fold(-1f32, f32::max)
            };
            let best = clean
                .iter()
                .max_by(|a, b| like(&a.1).total_cmp(&like(&b.1)));
            best.unwrap().0
        });
        assert_eq!(read, letters.map(|l| l.0));
    }
}

#[test]
fn a_tiny_screenshot_gains_real_detail_when_enlarged() {
    let truth = truth("table");
    let small = truth.reduced(4);
    let near = |scale: usize| {
        small
            .each(|x, y, c| small.at(x as isize, y as isize, c))
            .enlarged(scale)
    };
    let after = small.sharpened(4, Settings::default());
    assert!(
        after.error(&truth) < 0.9 * near(4).error(&truth),
        "{} {}",
        after.error(&truth),
        near(4).error(&truth)
    );
}

impl Picture {
    /// Straight lines between the pixels, as a screen enlarges a picture.
    fn enlarged(&self, scale: usize) -> Self {
        let big = Self {
            w: self.w * scale,
            h: self.h * scale,
            v: vec![0.; self.v.len() * scale * scale],
        };
        big.each(|x, y, c| {
            let place = |i: usize| (i as f32 + 0.5) / scale as f32 - 0.5;
            let (px, py) = (place(x), place(y));
            let (ix, iy) = (px.floor() as isize, py.floor() as isize);
            let (tx, ty) = (px - px.floor(), py - py.floor());
            let row = |y| self.at(ix, y, c) * (1. - tx) + self.at(ix + 1, y, c) * tx;
            row(iy) * (1. - ty) + row(iy + 1) * ty
        })
    }
}

#[test]
fn a_sharp_picture_is_left_nearly_as_it_was() {
    for name in ["diagram", "homework", "slide", "formulas", "mixed"] {
        let sharp = truth(name);
        let change = sharp.sharpened(1, Settings::default()).error(&sharp);
        // Less than a blur too slight to notice does.
        let slight = sharp.blurred(0.55).error(&sharp);
        assert!(change < slight, "{name}: {change}, {slight}");
    }
}

#[test]
fn each_strength_goes_further_than_the_one_before() {
    let damaged = truth("homework").blurred(1.4).grainy(1.);
    let mut last = damaged.steepest(174, 0..320);
    for strength in [
        Strength::Subtle,
        Strength::Standard,
        Strength::Strong,
        Strength::Max,
    ] {
        let settings = Settings {
            strength,
            ..Default::default()
        };
        let edge = damaged.sharpened(1, settings).steepest(174, 0..320);
        assert!(edge > last - 6., "{strength:?}: {last} -> {edge}");
        last = last.max(edge);
    }
    assert!(last > 1.5 * damaged.steepest(174, 0..320));
}

#[test]
fn grain_goes_or_stays_as_asked_and_a_photo_keeps_its_texture() {
    let truth = truth("homework");
    let damaged = truth.blurred(0.8).grainy(3.);
    let paper = [280, 60, 50, 30];
    let rough = |mode, clean| {
        let settings = Settings {
            mode,
            clean,
            ..Default::default()
        };
        damaged.sharpened(1, settings).roughness(paper)
    };
    let own = damaged.roughness(paper);
    assert!(rough(Mode::Auto, Choice::On) < 0.4 * own);
    assert!(rough(Mode::Document, Choice::Auto) < 0.5 * own);
    assert!(rough(Mode::Auto, Choice::Off) > 0.7 * own);
    assert!(rough(Mode::Photo, Choice::Auto) > 0.7 * own);
}

#[test]
fn a_large_page_shows_no_seam_where_its_parts_meet() {
    // Tall enough to be restored in several parts.
    let part = truth("homework").blurred(1.2);
    let (w, h) = (3 * part.w, 9 * part.h);
    let page = Picture {
        w,
        h,
        v: vec![0.; w * h * 3],
    };
    let page = page.each(|x, y, c| part.at((x % part.w) as isize, (y % part.h) as isize, c));
    let after = page.sharpened(1, Settings::default());
    // Every copy of the picture away from the edges must come out alike.
    let whole = |ny: usize| {
        let mut worst = 0f32;
        for y in 0..part.h {
            for x in part.w..2 * part.w {
                let a = after.at(x as isize, (ny * part.h + y) as isize, 1);
                let b = after.at(x as isize, (part.h + y) as isize, 1);
                worst = worst.max((a - b).abs());
            }
        }
        worst
    };
    for ny in 2..8 {
        assert!(whole(ny) <= 12., "part {ny}: {}", whole(ny));
    }
}

#[test]
fn a_shape_on_its_own_sharpens_and_stays_a_shape() {
    let truth = truth("homework");
    let cover = |p: &Picture| -> Vec<u8> {
        p.v.iter()
            .step_by(3)
            .map(|v| ((250. - v) * 255. / 250.).clamp(0., 255.) as u8)
            .collect()
    };
    let (sharp, soft) = (cover(&truth), cover(&truth.blurred(1.3)));
    let after = restore::<1>(
        &soft,
        truth.w,
        1,
        Settings::default(),
        &AtomicBool::new(false),
    )
    .unwrap();
    let error = |a: &[u8]| -> f64 {
        a.iter()
            .zip(&sharp)
            .map(|(a, b)| f64::from(a.abs_diff(*b)).powi(2))
            .sum()
    };
    assert!(
        error(&after) < 0.6 * error(&soft),
        "{} {}",
        error(&after),
        error(&soft)
    );
    // Clear stays clear, or a figure would tint the page behind it.
    let clear = |v: &[u8]| (0..truth.w).all(|x| v[60 * truth.w + x] <= 1);
    assert!(clear(&soft) && clear(&after));
}

#[test]
fn stops_when_told_to() {
    let page = truth("homework");
    let stop = AtomicBool::new(true);
    assert!(restore::<3>(&page.bytes(), page.w, 2, Settings::default(), &stop).is_none());
}
