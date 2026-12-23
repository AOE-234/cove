//! Pixel measurements on 2× headless frames. All distances are RGB only.
use iced::{Rectangle, Size};

pub fn pixel_diff(a: [u8; 4], b: [u8; 4]) -> u8 {
    a[0].abs_diff(b[0])
        .max(a[1].abs_diff(b[1]))
        .max(a[2].abs_diff(b[2]))
}

fn srgb_channel_linear(c: u8) -> f64 {
    let v = f64::from(c) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn wcag_luminance(rgb: [u8; 3]) -> f64 {
    0.2126 * srgb_channel_linear(rgb[0])
        + 0.7152 * srgb_channel_linear(rgb[1])
        + 0.0722 * srgb_channel_linear(rgb[2])
}

pub fn wcag_contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let la = wcag_luminance(a);
    let lb = wcag_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

pub fn max_contrast_in_rect(
    rgba: &[u8],
    pw: u32,
    ph: u32,
    rect: Rectangle,
    surface_rgb: [u8; 3],
) -> f64 {
    let x0 = ((rect.x * 2.0).floor().max(0.0) as u32).min(pw.saturating_sub(1));
    let y0 = ((rect.y * 2.0).floor().max(0.0) as u32).min(ph.saturating_sub(1));
    let x1 = ((rect.x + rect.width) * 2.0).ceil().clamp(0.0, pw as f32) as u32;
    let y1 = ((rect.y + rect.height) * 2.0).ceil().clamp(0.0, ph as f32) as u32;
    let mut best = 1.0_f64;
    for y in y0..y1 {
        for x in x0..x1 {
            let idx = ((y * pw + x) * 4) as usize;
            let rgb = [rgba[idx], rgba[idx + 1], rgba[idx + 2]];
            best = best.max(wcag_contrast(rgb, surface_rgb));
        }
    }
    best
}

pub type Frame = (u32, u32, Vec<u8>);

/// Comparisons that preserve the test's choice of distance metric and threshold.
pub struct RgbaAssert;

impl RgbaAssert {
    pub fn pixel(frame: &Frame, x: u32, y: u32) -> [i32; 3] {
        let i = ((y * frame.0 + x) * 4) as usize;
        [
            frame.2[i] as i32,
            frame.2[i + 1] as i32,
            frame.2[i + 2] as i32,
        ]
    }

    pub fn distance(a: [i32; 3], b: [i32; 3]) -> f64 {
        let d = |c: usize| f64::from(a[c] - b[c]);
        (d(0).powi(2) + d(1).powi(2) + d(2).powi(2)).sqrt()
    }

    /// Exclusive bounds in physical pixels, limited to the first `band` rows.
    pub fn changed_box(
        a: &Frame,
        b: &Frame,
        band: u32,
        threshold: f64,
    ) -> Option<(u32, u32, u32, u32)> {
        let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
        for y in 0..band.min(a.1) {
            for x in 0..a.0 {
                if Self::distance(Self::pixel(a, x, y), Self::pixel(b, x, y)) > threshold {
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x + 1);
                    y1 = y1.max(y + 1);
                }
            }
        }
        (x1 > x0).then_some((x0, y0, x1, y1))
    }

    /// Pixels in `card` that differ from its fill: the box around them.
    pub fn non_blank_bounds(
        img: &::image::RgbaImage,
        card: Rectangle,
        fill: [u8; 3],
        threshold: u8,
    ) -> Option<Rectangle> {
        let (mut left, mut top, mut right, mut bottom) = (u32::MAX, u32::MAX, 0, 0);
        for y in (card.y * 2.) as u32..((card.y + card.height) * 2.) as u32 {
            for x in (card.x * 2.) as u32..((card.x + card.width) * 2.) as u32 {
                let p = img.get_pixel(x, y).0;
                if (0..3).any(|c| p[c].abs_diff(fill[c]) > threshold) {
                    left = left.min(x);
                    top = top.min(y);
                    right = right.max(x);
                    bottom = bottom.max(y);
                }
            }
        }
        (left <= right).then(|| {
            Rectangle::new(
                iced::Point::new(left as f32 / 2., top as f32 / 2.),
                Size::new(
                    (right + 1 - left) as f32 / 2.,
                    (bottom + 1 - top) as f32 / 2.,
                ),
            )
        })
    }
}
