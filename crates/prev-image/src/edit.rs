//! Non-destructive edits: a list of operations applied in order to the
//! decoded image, with undo and redo.

use image::RgbaImage;
use image::imageops::{self, FilterType};
use image::metadata::Orientation;

use crate::decode::Frame;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CropRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Preview's Adjust Color controls. The default changes nothing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorAdjust {
    /// Stops of exposure, -2 to 2.
    pub exposure: f32,
    /// -1 to 1.
    pub contrast: f32,
    /// Multiplier, 0 (gray) to 2.
    pub saturation: f32,
    /// Cool (-1) to warm (1).
    pub temperature: f32,
    /// Green (-1) to magenta (1).
    pub tint: f32,
    /// 0 to 1.
    pub sepia: f32,
    /// Unsharp masking, 0 to 1.
    pub sharpness: f32,
    /// Input levels: black and white points (0 to 1) and midtone gamma.
    pub black: f32,
    pub white: f32,
    pub gamma: f32,
}

impl Default for ColorAdjust {
    fn default() -> Self {
        Self {
            exposure: 0.0,
            contrast: 0.0,
            saturation: 1.0,
            temperature: 0.0,
            tint: 0.0,
            sepia: 0.0,
            sharpness: 0.0,
            black: 0.0,
            white: 1.0,
            gamma: 1.0,
        }
    }
}

impl ColorAdjust {
    pub fn is_identity(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Operation {
    /// Clockwise quarter turns, 1 to 3.
    Rotate(u8),
    FlipHorizontal,
    FlipVertical,
    Crop(CropRect),
    Resize {
        width: u32,
        height: u32,
    },
    Color(ColorAdjust),
}

impl Operation {
    /// The image size after this operation.
    pub fn output_size(&self, (width, height): (u32, u32)) -> (u32, u32) {
        match self {
            Self::Rotate(turns) if turns % 2 == 1 => (height, width),
            Self::Crop(rect) => (rect.width, rect.height),
            Self::Resize { width, height } => (*width, *height),
            _ => (width, height),
        }
    }

    pub fn apply(&self, image: RgbaImage) -> RgbaImage {
        let (w, h) = (image.width() as usize, image.height() as usize);
        match self {
            Self::Rotate(turns) => match turns % 4 {
                1 => arrange(&image, (h, w), |x, y| (h - 1 - x) * w + y),
                2 => arrange(&image, (w, h), |x, y| (h - 1 - y) * w + w - 1 - x),
                3 => arrange(&image, (h, w), |x, y| x * w + w - 1 - y),
                _ => image,
            },
            Self::FlipHorizontal => arrange(&image, (w, h), |x, y| y * w + w - 1 - x),
            Self::FlipVertical => arrange(&image, (w, h), |x, y| (h - 1 - y) * w + x),
            Self::Crop(rect) => {
                let x = rect.x.min(image.width().saturating_sub(1));
                let y = rect.y.min(image.height().saturating_sub(1));
                let width = rect.width.clamp(1, image.width() - x);
                let height = rect.height.clamp(1, image.height() - y);
                imageops::crop_imm(&image, x, y, width, height).to_image()
            }
            Self::Resize { width, height } => imageops::resize(
                &image,
                (*width).max(1),
                (*height).max(1),
                FilterType::Lanczos3,
            ),
            Self::Color(adjust) => adjust_color(image, adjust),
        }
    }
}

/// `image` turned the way its file says to hold it.
pub(crate) fn upright(image: RgbaImage, orientation: Orientation) -> RgbaImage {
    use Operation::{FlipHorizontal, FlipVertical, Rotate};
    let steps: &[Operation] = match orientation {
        Orientation::NoTransforms => &[],
        Orientation::Rotate90 => &[Rotate(1)],
        Orientation::Rotate180 => &[Rotate(2)],
        Orientation::Rotate270 => &[Rotate(3)],
        Orientation::FlipHorizontal => &[FlipHorizontal],
        Orientation::FlipVertical => &[FlipVertical],
        Orientation::Rotate90FlipH => &[Rotate(1), FlipHorizontal],
        Orientation::Rotate270FlipH => &[Rotate(3), FlipHorizontal],
    };
    steps.iter().fold(image, |image, step| step.apply(image))
}

/// An image of `width` by `height` whose pixel (x, y) is the one at index
/// `from(x, y)` of `image`. Squares keep both images' rows in the cache.
fn arrange(
    image: &RgbaImage,
    (width, height): (usize, usize),
    from: impl Fn(usize, usize) -> usize + Sync,
) -> RgbaImage {
    const SQUARE: usize = 64;
    let source = image.as_raw().as_chunks::<4>().0;
    let mut out = RgbaImage::new(width as u32, height as u32);
    let pixels = out.as_mut().as_chunks_mut::<4>().0;
    let squares = height.div_ceil(SQUARE).max(1);
    let band = squares.div_ceil(crate::threads_for(pixels.len())) * SQUARE;
    std::thread::scope(|scope| {
        for (index, rows) in pixels.chunks_mut((band * width).max(1)).enumerate() {
            let from = &from;
            scope.spawn(move || {
                for (row, square) in rows.chunks_mut(SQUARE * width).enumerate() {
                    let top = index * band + row * SQUARE;
                    for left in (0..width).step_by(SQUARE) {
                        for (y, row) in square.chunks_mut(width).enumerate() {
                            let right = (left + SQUARE).min(width);
                            for (x, pixel) in row[left..right].iter_mut().enumerate() {
                                *pixel = source[from(left + x, top + y)];
                            }
                        }
                    }
                }
            });
        }
    });
    out
}

fn srgb_to_linear(value: f32) -> f32 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(value: f32) -> f32 {
    if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}

/// Per channel tone curve (levels, exposure, contrast) as a lookup table.
fn tone_table(adjust: &ColorAdjust) -> [f32; 256] {
    let exposure = 2f32.powf(adjust.exposure);
    let range = (adjust.white - adjust.black).max(1.0 / 255.0);
    std::array::from_fn(|index| {
        let mut value = index as f32 / 255.0;
        value = ((value - adjust.black) / range)
            .clamp(0.0, 1.0)
            .powf(1.0 / adjust.gamma.max(0.01));
        value = linear_to_srgb((srgb_to_linear(value) * exposure).min(1.0));
        ((value - 0.5) * (1.0 + adjust.contrast) + 0.5).clamp(0.0, 1.0)
    })
}

fn adjust_color(mut image: RgbaImage, adjust: &ColorAdjust) -> RgbaImage {
    if *adjust
        == (ColorAdjust {
            sharpness: adjust.sharpness,
            ..Default::default()
        })
    {
        if adjust.sharpness > 0. {
            sharpen(&mut image, adjust.sharpness);
        }
        return image;
    }
    let table = tone_table(adjust);
    let warm = adjust.temperature * 0.15;
    let magenta = adjust.tint * 0.15;
    let gains = [
        1.0 + warm + magenta * 0.5,
        1.0 - magenta,
        1.0 - warm + magenta * 0.5,
    ];
    let pixels = image.as_mut().as_chunks_mut::<4>().0;
    // Each pixel is independent until the sharpening pass.
    let each = pixels.len().div_ceil(crate::threads_for(pixels.len()));
    std::thread::scope(|scope| {
        for chunk in pixels.chunks_mut(each.max(1)) {
            scope.spawn(|| adjust_pixels(chunk, adjust, &table, gains));
        }
    });
    if adjust.sharpness > 0.0 {
        sharpen(&mut image, adjust.sharpness);
    }
    image
}

fn adjust_pixels(
    pixels: &mut [[u8; 4]],
    adjust: &ColorAdjust,
    table: &[f32; 256],
    gains: [f32; 3],
) {
    for [red, green, blue, _] in pixels {
        let mut rgb = [
            table[*red as usize],
            table[*green as usize],
            table[*blue as usize],
        ];
        for (channel, gain) in rgb.iter_mut().zip(gains) {
            *channel *= gain;
        }
        let luma = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
        for channel in &mut rgb {
            *channel = luma + (*channel - luma) * adjust.saturation;
        }
        if adjust.sepia > 0.0 {
            let [r, g, b] = rgb;
            let toned = [
                0.393 * r + 0.769 * g + 0.189 * b,
                0.349 * r + 0.686 * g + 0.168 * b,
                0.272 * r + 0.534 * g + 0.131 * b,
            ];
            for (channel, toned) in rgb.iter_mut().zip(toned) {
                *channel += (toned - *channel) * adjust.sepia;
            }
        }
        let [r, g, b] = rgb.map(|channel| (channel.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
        (*red, *green, *blue) = (r, g, b);
    }
}

/// Sharpen luminance at a fixed Gaussian radius. The slider controls gain.
/// Stay inside both the local brightness range and the headroom shared by
/// all three channels, so ink cannot ring into paper or change hue.
fn sharpen(image: &mut RgbaImage, strength: f32) {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let luma = image::GrayImage::from_fn(image.width(), image.height(), |x, y| {
        let [r, g, b, _] = image[(x, y)].0.map(u32::from);
        image::Luma([((54 * r + 183 * g + 19 * b + 128) >> 8) as u8])
    });
    let blur = imageops::blur(&luma, 1.35);
    let samples = luma.as_raw();
    for (i, p) in image.pixels_mut().enumerate() {
        let center = samples[i];
        let detail = i16::from(center) - i16::from(blur.as_raw()[i]);
        if detail == 0 || p[3] != 255 {
            continue;
        }
        let (x, y) = (i % w, i / w);
        let (mut lo, mut hi) = (center, center);
        for row in y.saturating_sub(1)..=(y + 1).min(h - 1) {
            for &neighbor in &samples[row * w + x.saturating_sub(1)..=row * w + (x + 1).min(w - 1)]
            {
                lo = lo.min(neighbor);
                hi = hi.max(neighbor);
            }
        }
        let [r, g, b, _] = p.0;
        let darker = (center - lo).min(r.min(g).min(b)).min(32);
        let lighter = (hi - center).min(255 - r.max(g).max(b)).min(32);
        // Fade the correction in above typical paper-grain contrast.
        let edge = (f32::from(hi - lo) - 8.).clamp(0., 24.) / 24.;
        let boost = f32::from(detail) * edge * strength * 2.4;
        let shift = (boost.round() as i16).clamp(-i16::from(darker), i16::from(lighter));
        for channel in &mut p.0[..3] {
            *channel = (i16::from(*channel) + shift) as u8;
        }
    }
}

/// Edits applied to one image, with undo and redo.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EditStack {
    operations: Vec<Operation>,
    /// Operations beyond this index were undone.
    applied: usize,
}

impl EditStack {
    pub fn operations(&self) -> &[Operation] {
        &self.operations[..self.applied]
    }

    pub fn is_empty(&self) -> bool {
        self.applied == 0
    }

    pub fn push(&mut self, operation: Operation) {
        self.operations.truncate(self.applied);
        self.operations.push(operation);
        self.applied += 1;
    }

    /// Replaces a trailing color adjustment instead of stacking one per
    /// slider step, so a whole Adjust Color session undoes in one step.
    pub fn set_color(&mut self, adjust: ColorAdjust) {
        if matches!(self.operations().last(), Some(Operation::Color(_))) {
            self.operations.truncate(self.applied);
            self.operations[self.applied - 1] = Operation::Color(adjust);
        } else {
            self.push(Operation::Color(adjust));
        }
    }

    /// A menu press is a separate Undo step, even after a slider edit.
    pub fn sharpen(&mut self) -> bool {
        let mut color = self.current_color();
        if color.sharpness >= 1. {
            return false;
        }
        color.sharpness = (color.sharpness + 0.5).min(1.);
        self.push(Operation::Color(color));
        true
    }

    /// The color adjustment in effect at the end, if the last edit is one.
    pub fn current_color(&self) -> ColorAdjust {
        match self.operations().last() {
            Some(Operation::Color(adjust)) => *adjust,
            _ => ColorAdjust::default(),
        }
    }

    pub fn undo(&mut self) -> bool {
        let undone = self.applied > 0;
        self.applied -= usize::from(undone);
        undone
    }

    pub fn redo(&mut self) -> bool {
        let redone = self.applied < self.operations.len();
        self.applied += usize::from(redone);
        redone
    }

    pub fn output_size(&self, size: (u32, u32)) -> (u32, u32) {
        self.operations()
            .iter()
            .fold(size, |size, operation| operation.output_size(size))
    }

    pub fn apply(&self, frame: &Frame) -> Frame {
        self.apply_pixels(frame.width, frame.height, &frame.pixels, frame.delay)
    }

    pub fn apply_pixels(
        &self,
        width: u32,
        height: u32,
        pixels: &[u8],
        delay: std::time::Duration,
    ) -> Frame {
        let image = RgbaImage::from_raw(width, height, pixels.to_vec())
            .expect("frame pixels match its size");
        let image = self
            .operations()
            .iter()
            .enumerate()
            // Consecutive color snapshots are undo points for the same
            // controls. Apply the latest once, including previous exposure.
            .filter(|(i, op)| {
                !matches!(
                    (op, self.operations().get(i + 1)),
                    (Operation::Color(_), Some(Operation::Color(_)))
                )
            })
            .fold(image, |image, (_, operation)| operation.apply(image));
        Frame {
            width: image.width(),
            height: image.height(),
            pixels: image.into_raw(),
            delay,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;
    use std::time::Duration;

    /// A 3x2 image whose pixels encode their position in red and green.
    fn sample() -> Frame {
        let image = RgbaImage::from_fn(3, 2, |x, y| Rgba([x as u8 * 10, y as u8 * 10, 99, 255]));
        Frame {
            width: 3,
            height: 2,
            pixels: image.into_raw(),
            delay: Duration::ZERO,
        }
    }

    fn pixel(frame: &Frame, x: u32, y: u32) -> [u8; 4] {
        let offset = ((y * frame.width + x) * 4) as usize;
        frame.pixels[offset..offset + 4].try_into().unwrap()
    }

    fn apply(operations: &[Operation]) -> Frame {
        let mut stack = EditStack::default();
        for operation in operations {
            stack.push(*operation);
        }
        stack.apply(&sample())
    }

    #[test]
    fn rotation_and_flips_move_pixels() {
        let rotated = apply(&[Operation::Rotate(1)]);
        assert_eq!((rotated.width, rotated.height), (2, 3));
        // The bottom-left pixel ends up top-left after a clockwise turn.
        assert_eq!(pixel(&rotated, 0, 0), [0, 10, 99, 255]);
        let flipped = apply(&[Operation::FlipHorizontal]);
        assert_eq!(pixel(&flipped, 0, 0), [20, 0, 99, 255]);
        let flipped = apply(&[Operation::FlipVertical]);
        assert_eq!(pixel(&flipped, 0, 0), [0, 10, 99, 255]);
        let round_trip = apply(&[Operation::Rotate(1), Operation::Rotate(3)]);
        assert_eq!(round_trip, sample());
    }

    /// Photos of every shape turn as the image library turns them, whether
    /// they fit in one square of the copy or are shared among cores.
    #[test]
    fn photos_stand_upright_for_every_orientation() {
        for (width, height) in [(3, 2), (130, 65), (1300, 900)] {
            let image = RgbaImage::from_fn(width, height, |x, y| {
                Rgba([x as u8, (x >> 8) as u8, y as u8, (y >> 8) as u8 + 100])
            });
            for number in 1..=8 {
                let orientation = Orientation::from_exif(number).unwrap();
                let mut expected = image::DynamicImage::ImageRgba8(image.clone());
                expected.apply_orientation(orientation);
                assert!(
                    upright(image.clone(), orientation) == expected.into_rgba8(),
                    "{width}x{height}, orientation {number}"
                );
            }
        }
    }

    #[test]
    fn crop_and_resize_change_size() {
        let cropped = apply(&[Operation::Crop(CropRect {
            x: 1,
            y: 1,
            width: 2,
            height: 1,
        })]);
        assert_eq!((cropped.width, cropped.height), (2, 1));
        assert_eq!(pixel(&cropped, 0, 0), [10, 10, 99, 255]);
        let clamped = apply(&[Operation::Crop(CropRect {
            x: 2,
            y: 0,
            width: 50,
            height: 50,
        })]);
        assert_eq!((clamped.width, clamped.height), (1, 2));
        let resized = apply(&[Operation::Resize {
            width: 6,
            height: 4,
        }]);
        assert_eq!((resized.width, resized.height), (6, 4));
    }

    #[test]
    fn output_size_follows_the_operations() {
        let mut stack = EditStack::default();
        stack.push(Operation::Rotate(1));
        stack.push(Operation::Crop(CropRect {
            x: 0,
            y: 0,
            width: 10,
            height: 20,
        }));
        stack.push(Operation::Resize {
            width: 5,
            height: 10,
        });
        assert_eq!(stack.output_size((100, 50)), (5, 10));
        stack.undo();
        assert_eq!(stack.output_size((100, 50)), (10, 20));
    }

    #[test]
    fn default_color_changes_nothing() {
        assert_eq!(apply(&[Operation::Color(ColorAdjust::default())]), sample());
    }

    #[test]
    fn color_controls_move_in_the_right_direction() {
        let gray = |value: u8| Frame {
            width: 1,
            height: 1,
            pixels: vec![value, value, value, 255],
            delay: Duration::ZERO,
        };
        let run = |adjust: ColorAdjust, frame: &Frame| {
            let mut stack = EditStack::default();
            stack.push(Operation::Color(adjust));
            stack.apply(frame)
        };
        let brighter = run(
            ColorAdjust {
                exposure: 1.0,
                ..Default::default()
            },
            &gray(100),
        );
        assert!(brighter.pixels[0] > 120, "{:?}", brighter.pixels);
        let contrast = run(
            ColorAdjust {
                contrast: 0.5,
                ..Default::default()
            },
            &gray(60),
        );
        assert!(contrast.pixels[0] < 60);
        let levels = run(
            ColorAdjust {
                black: 0.2,
                white: 0.8,
                ..Default::default()
            },
            &gray(204),
        );
        assert_eq!(levels.pixels[0], 255, "the white point maps to white");
        let red = Frame {
            width: 1,
            height: 1,
            pixels: vec![200, 40, 40, 255],
            delay: Duration::ZERO,
        };
        let desaturated = run(
            ColorAdjust {
                saturation: 0.0,
                ..Default::default()
            },
            &red,
        );
        assert_eq!(desaturated.pixels[0], desaturated.pixels[1]);
        assert_eq!(desaturated.pixels[1], desaturated.pixels[2]);
        let warm = run(
            ColorAdjust {
                temperature: 1.0,
                ..Default::default()
            },
            &gray(128),
        );
        assert!(
            warm.pixels[0] > warm.pixels[2],
            "warmer means more red than blue"
        );
        assert_eq!(warm.pixels[3], 255, "alpha is untouched");
    }

    #[test]
    fn sharpen_is_a_distinct_undo_step_after_color_and_never_doubles_exposure() {
        let mut stack = EditStack::default();
        let initial = ColorAdjust {
            exposure: 0.75,
            sharpness: 0.25,
            ..Default::default()
        };
        stack.set_color(initial);
        let before = stack.apply(&sample());
        assert!(stack.sharpen());
        let expected = ColorAdjust {
            sharpness: 0.75,
            ..initial
        };
        assert_eq!(stack.current_color(), expected);
        assert_eq!(stack.apply(&sample()), apply(&[Operation::Color(expected)]));
        assert!(stack.undo());
        assert_eq!(stack.apply(&sample()), before);
        assert!(stack.redo());
        assert_eq!(stack.current_color(), expected);
        assert!(stack.sharpen());
        assert_eq!(stack.current_color().sharpness, 1.);
        assert!(!stack.sharpen());
    }

    #[test]
    fn undo_redo_and_color_sessions() {
        let mut stack = EditStack::default();
        stack.push(Operation::Rotate(1));
        stack.set_color(ColorAdjust {
            exposure: 0.5,
            ..Default::default()
        });
        stack.set_color(ColorAdjust {
            exposure: 1.0,
            ..Default::default()
        });
        assert_eq!(
            stack.operations().len(),
            2,
            "slider steps merge into one edit"
        );
        assert_eq!(stack.current_color().exposure, 1.0);
        assert!(stack.undo());
        assert_eq!(stack.operations(), &[Operation::Rotate(1)]);
        assert!(stack.redo());
        assert!(!stack.redo());
        stack.undo();
        stack.push(Operation::FlipHorizontal);
        assert!(!stack.redo(), "a new edit drops the undone ones");
        assert_eq!(
            stack.operations(),
            &[Operation::Rotate(1), Operation::FlipHorizontal]
        );
    }
}
