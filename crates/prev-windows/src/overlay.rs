//! A picture that floats above every window and lets clicks through: the
//! window a carried tab would become, and pictures on their way into one.

use crate::bitmap;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, SIZE};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION, CreateCompatibleDC, DeleteDC, DeleteObject,
    SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOSIZE,
    SWP_NOZORDER, SetWindowPos, ShowWindow, ULW_ALPHA, UpdateLayeredWindow, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::w;

/// Left, top, width and height, in pixels of the desktop.
pub type Rect = [i32; 4];

/// How far the soft shadow reaches past the picture, in pixels.
const SHADOW: u32 = 22;

pub struct Floating {
    window: HWND,
    /// The picture itself, colours already weakened by how solid they are.
    pixels: Vec<u8>,
    size: (u32, u32),
    shadow: u32,
    /// What Windows shows now, so nothing is sent twice.
    shown: std::cell::Cell<(Rect, u8)>,
}

impl Floating {
    /// Puts up `rgba` (`size` wide and high, a byte each of red, green, blue
    /// and how solid) over `rect`, `alpha` strong from 0 to 1.
    pub fn new(
        rgba: &[u8],
        size: (u32, u32),
        rect: Rect,
        alpha: f64,
        shadow: bool,
    ) -> Option<Self> {
        let length = size.0 as usize * size.1 as usize * 4;
        if length == 0 || rgba.len() < length {
            return None;
        }
        // SAFETY: makes one of the system's own plain windows on the calling
        // thread, which also takes it down.
        let window = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOPMOST
                    | WS_EX_NOACTIVATE
                    | WS_EX_TOOLWINDOW,
                w!("Static"),
                None,
                WS_POPUP,
                rect[0],
                rect[1],
                1,
                1,
                None,
                None,
                None,
                None,
            )
        }
        .ok()?;
        let mut pixels = rgba[..length].to_vec();
        for pixel in pixels.as_chunks_mut::<4>().0 {
            let solid = u16::from(pixel[3]);
            for channel in &mut pixel[..3] {
                *channel = ((u16::from(*channel) * solid + 127) / 255) as u8;
            }
        }
        let floating = Self {
            window,
            pixels,
            size,
            shadow: if shadow { SHADOW } else { 0 },
            shown: Default::default(),
        };
        floating.place(rect, alpha);
        Some(floating)
    }

    /// Where it is and how strongly it shows now.
    pub fn now(&self) -> (Rect, f64) {
        let (rect, level) = self.shown.get();
        (rect, f64::from(level) / 255.)
    }

    /// Moves it, stretches it to a new size, or fades it.
    pub fn place(&self, rect: Rect, alpha: f64) {
        let [left, top, width, height] = rect;
        let rect = [left, top, width.max(1), height.max(1)];
        let level = (alpha.clamp(0., 1.) * 255.).round() as u8;
        let (before, faded) = self.shown.replace((rect, level));
        let drawn = before[2..] == rect[2..];
        let reach = self.shadow as i32;
        // SAFETY: a live window of this thread; every pointer lives through
        // its call and the bitmap is given back.
        unsafe {
            if drawn && before == rect && faded == level {
                return;
            }
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                SourceConstantAlpha: level,
                AlphaFormat: AC_SRC_ALPHA as u8,
                ..Default::default()
            };
            if drawn {
                if before[..2] != rect[..2] {
                    let _ = SetWindowPos(
                        self.window,
                        None,
                        left - reach,
                        top - reach,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
                    );
                }
                if faded != level {
                    let _ = UpdateLayeredWindow(
                        self.window,
                        None,
                        None,
                        None,
                        None,
                        None,
                        COLORREF(0),
                        Some(&blend),
                        ULW_ALPHA,
                    );
                }
            } else {
                let (wide, high) = (rect[2] as u32, rect[3] as u32);
                let scaled = stretch(&self.pixels, self.size, (wide, high));
                let (canvas, wide, high) = shaded(scaled, (wide, high), self.shadow);
                let Ok(picture) = bitmap::from_premultiplied(wide, high, &canvas) else {
                    return;
                };
                let context = CreateCompatibleDC(None);
                let old = SelectObject(context, picture.into());
                let size = SIZE {
                    cx: wide as i32,
                    cy: high as i32,
                };
                let at = POINT {
                    x: left - reach,
                    y: top - reach,
                };
                let _ = UpdateLayeredWindow(
                    self.window,
                    None,
                    Some(&at),
                    Some(&size),
                    Some(context),
                    Some(&POINT::default()),
                    COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                );
                SelectObject(context, old);
                let _ = DeleteDC(context);
                let _ = DeleteObject(picture.into());
            }
            if (faded == 0) != (level == 0) || !drawn {
                let _ = ShowWindow(
                    self.window,
                    if level == 0 {
                        SW_HIDE
                    } else {
                        SW_SHOWNOACTIVATE
                    },
                );
            }
        }
    }
}

impl Drop for Floating {
    fn drop(&mut self) {
        // SAFETY: the window was made by this thread and goes once.
        let _ = unsafe { DestroyWindow(self.window) };
    }
}

/// `pixels` at another size, each new one blended from the four nearest.
fn stretch(pixels: &[u8], (w, h): (u32, u32), (wide, high): (u32, u32)) -> Vec<u8> {
    if (w, h) == (wide, high) {
        return pixels.to_vec();
    }
    // Where each new column or row reads from, in 256ths of a pixel.
    let steps = |from: u32, to: u32| -> Vec<(usize, usize, u32)> {
        let last = i64::from(from) - 1;
        (0..i64::from(to))
            .map(|at| {
                let middle = ((2 * at + 1) * i64::from(from) * 128 / i64::from(to) - 128)
                    .clamp(0, last * 256);
                let first = middle >> 8;
                (
                    first as usize,
                    (first + 1).min(last) as usize,
                    (middle & 255) as u32,
                )
            })
            .collect()
    };
    let (columns, rows) = (steps(w, wide), steps(h, high));
    let source = pixels.as_chunks::<4>().0;
    let mut out = vec![0; wide as usize * high as usize * 4];
    let lines = out.as_chunks_mut::<4>().0.chunks_exact_mut(wide as usize);
    for (line, &(top, bottom, down)) in lines.zip(&rows) {
        let above = &source[top * w as usize..][..w as usize];
        let below = &source[bottom * w as usize..][..w as usize];
        for (pixel, &(left, right, across)) in line.iter_mut().zip(&columns) {
            for (channel, out) in pixel.iter_mut().enumerate() {
                let mix = |a: u8, b: u8| u32::from(a) * (256 - across) + u32::from(b) * across;
                let upper = mix(above[left][channel], above[right][channel]);
                let lower = mix(below[left][channel], below[right][channel]);
                *out = ((upper * (256 - down) + lower * down + (1 << 15)) >> 16) as u8;
            }
        }
    }
    out
}

/// `pixels` over a soft shadow that reaches `reach` past them.
fn shaded(pixels: Vec<u8>, (w, h): (u32, u32), reach: u32) -> (Vec<u8>, u32, u32) {
    if reach == 0 {
        return (pixels, w, h);
    }
    let (wide, high) = (w + 2 * reach, h + 2 * reach);
    let mut out = vec![0; (wide * high * 4) as usize];
    // How far a point is outside the picture's rounded corners.
    const CORNER: f32 = 10.;
    let outside = |x: f32, y: f32| {
        let dx = (x - w as f32 / 2.).abs() - (w as f32 / 2. - CORNER);
        let dy = (y - h as f32 / 2.).abs() - (h as f32 / 2. - CORNER);
        dx.max(0.).hypot(dy.max(0.)) + dx.max(dy).min(0.) - CORNER
    };
    let (across, edge) = (w as usize * 4, reach as usize * 4);
    for (row, line) in out.chunks_exact_mut(across + 2 * edge).enumerate() {
        let picture = row.checked_sub(reach as usize);
        if let Some(picture) = picture.and_then(|row| pixels.chunks_exact(across).nth(row)) {
            line[edge..][..across].copy_from_slice(picture);
        }
        // The light comes from above, so the shadow lies a little lower.
        let y = row as f32 + 0.5 - reach as f32 - 4.;
        for (column, [.., solid]) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            if *solid == 255 {
                continue;
            }
            let x = column as f32 + 0.5 - reach as f32;
            let away = outside(x, y).max(0.) / (reach as f32 - 4.);
            let shade = 0.30 * (1. - away.min(1.)).powi(2) * 255.;
            let through = 1. - f32::from(*solid) / 255.;
            *solid = (f32::from(*solid) + shade * through).round() as u8;
        }
    }
    (out, wide, high)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stretching_blends_and_keeps_the_edges() {
        let two = [0, 0, 0, 255, 200, 100, 0, 255];
        assert_eq!(stretch(&two, (2, 1), (2, 1)), two);
        let four = stretch(&two, (2, 1), (4, 1));
        assert_eq!(four[..4], [0, 0, 0, 255]);
        assert_eq!(four[12..], [200, 100, 0, 255]);
        assert_eq!(four[4..8], [50, 25, 0, 255]);
        assert_eq!(stretch(&two, (2, 1), (1, 1)), [100, 50, 0, 255]);
    }

    #[test]
    fn the_shadow_is_soft_and_leaves_the_picture_alone() {
        let solid = vec![255; 40 * 30 * 4];
        let (out, wide, high) = shaded(solid, (40, 30), 22);
        assert_eq!((wide, high), (84, 74));
        let at = |x: u32, y: u32| out[((y * wide + x) * 4 + 3) as usize];
        assert_eq!(at(42, 37), 255);
        assert_eq!(at(0, 0), 0);
        assert!(at(42, 54) > at(42, 64) && at(42, 54) < 100);
        assert_eq!(out[..3], [0, 0, 0]);
    }

    #[test]
    fn a_floating_picture_moves_and_fades() {
        let picture = vec![128; 20 * 10 * 4];
        let floating = Floating::new(&picture, (20, 10), [50, 60, 40, 20], 1., true).unwrap();
        floating.place([70, 80, 40, 20], 0.5);
        let (rect, alpha) = floating.now();
        assert_eq!(rect, [70, 80, 40, 20]);
        assert!((alpha - 0.5).abs() < 0.01);
        let mut area = Default::default();
        // SAFETY: reads where the window is.
        unsafe {
            windows::Win32::UI::WindowsAndMessaging::GetWindowRect(floating.window, &mut area)
        }
        .unwrap();
        assert_eq!((area.left, area.top), (70 - 22, 80 - 22));
    }
}
