//! Non-destructive edits: a list of operations applied in order to the
//! decoded image, with undo and redo.

use image::imageops::{self, FilterType};
use image::metadata::Orientation;
use image::{ImageBuffer, Luma, Rgba, RgbaImage};

use crate::decode::Frame;
pub use prev_sharpen::{Settings as Sharpen, Strength, Upscale};
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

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
    /// How the picture is sharpened from here on, or `None` for not at all.
    /// It replaces any earlier choice: see [`EditStack::sharpening`].
    Sharpen(Option<Sharpen>),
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
        if let Some(moved) = self.moved(&view(image.width(), image.height(), &image)) {
            return moved;
        }
        match self {
            Self::Color(adjust) => adjust_color(image, adjust),
            _ => image,
        }
    }

    /// The new picture an operation that moves pixels makes from `image`,
    /// which it only reads. `None` for one that changes pixels in place.
    fn moved(&self, image: &View<'_>) -> Option<RgbaImage> {
        let (w, h) = (image.width() as usize, image.height() as usize);
        Some(match self {
            Self::Rotate(turns) => match turns % 4 {
                1 => arrange(image, (h, w), |x, y| (h - 1 - x) * w + y),
                2 => arrange(image, (w, h), |x, y| (h - 1 - y) * w + w - 1 - x),
                3 => arrange(image, (h, w), |x, y| x * w + w - 1 - y),
                _ => return None,
            },
            Self::FlipHorizontal => arrange(image, (w, h), |x, y| y * w + w - 1 - x),
            Self::FlipVertical => arrange(image, (w, h), |x, y| (h - 1 - y) * w + x),
            Self::Crop(rect) => {
                let x = rect.x.min(image.width().saturating_sub(1));
                let y = rect.y.min(image.height().saturating_sub(1));
                let width = rect.width.clamp(1, image.width() - x);
                let height = rect.height.clamp(1, image.height() - y);
                let (left, across) = (x as usize * 4, width as usize * 4);
                let mut pixels = Vec::with_capacity(across * height as usize);
                for row in (y as usize..).take(height as usize) {
                    pixels.extend_from_slice(&image.as_raw()[row * w * 4 + left..][..across]);
                }
                RgbaImage::from_raw(width, height, pixels).expect("whole rows")
            }
            Self::Resize { width, height } => resized(
                image,
                (*width).max(1),
                (*height).max(1),
                FilterType::Lanczos3,
            ),
            Self::Color(_) | Self::Sharpen(_) => return None,
        })
    }
}

/// Pixels an operation reads where they are.
type View<'a> = ImageBuffer<Rgba<u8>, &'a [u8]>;

fn view(width: u32, height: u32, pixels: &[u8]) -> View<'_> {
    View::from_raw(width, height, pixels).expect("frame pixels match its size")
}

/// A clear pixel's color must not mix into those beside it.
fn resized(image: &View<'_>, width: u32, height: u32, filter: FilterType) -> RgbaImage {
    if image.pixels().all(|pixel| pixel[3] == 255) {
        return imageops::resize(image, width, height, filter);
    }
    let mut pixels = image.to_vec();
    for [r, g, b, a] in pixels.as_chunks_mut::<4>().0 {
        for channel in [r, g, b] {
            *channel = ((u16::from(*channel) * u16::from(*a) + 127) / 255) as u8;
        }
    }
    let image = view(image.width(), image.height(), &pixels);
    let mut out = imageops::resize(&image, width, height, filter);
    crate::unpremultiply(&mut out);
    out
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
    image: &View<'_>,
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
    let bands = crate::threads_for(image.len() / 4);
    sharpen_in_bands(image, strength, bands);
}

/// The bands blur 8 rows of their neighbours too. The blur reaches 3 rows,
/// so where one band ends and the next begins cannot be told from the result.
fn sharpen_in_bands(image: &mut RgbaImage, strength: f32, bands: usize) {
    const REACH: usize = 8;
    let (w, h) = (image.width() as usize, image.height() as usize);
    if w == 0 || h == 0 {
        return;
    }
    let rows = h.div_ceil(bands.max(1));
    let mut luma = vec![0; w * h];
    std::thread::scope(|scope| {
        for (luma, pixels) in luma.chunks_mut(rows * w).zip(image.chunks(rows * w * 4)) {
            scope.spawn(move || {
                for (luma, &[r, g, b, _]) in luma.iter_mut().zip(pixels.as_chunks::<4>().0) {
                    let [r, g, b] = [r, g, b].map(u32::from);
                    *luma = ((54 * r + 183 * g + 19 * b + 128) >> 8) as u8;
                }
            });
        }
    });
    let luma = &luma;
    std::thread::scope(|scope| {
        for (band, pixels) in image.chunks_mut(rows * w * 4).enumerate() {
            scope.spawn(move || {
                let first = band * rows;
                let top = first.saturating_sub(REACH);
                let bottom = (first + rows + REACH).min(h);
                let near = ImageBuffer::<Luma<u8>, &[u8]>::from_raw(
                    w as u32,
                    (bottom - top) as u32,
                    &luma[top * w..bottom * w],
                )
                .expect("whole rows");
                let blur = imageops::blur(&near, 1.35);
                let blur = &blur.as_raw()[(first - top) * w..];
                sharpen_rows(
                    pixels.as_chunks_mut().0,
                    first * w,
                    (w, h),
                    luma,
                    blur,
                    strength,
                );
            });
        }
    });
}

/// Sharpen `pixels`, which start at `start` in the whole picture that
/// `samples` holds the brightness of. `blur` starts where they do.
fn sharpen_rows(
    pixels: &mut [[u8; 4]],
    start: usize,
    (w, h): (usize, usize),
    samples: &[u8],
    blur: &[u8],
    strength: f32,
) {
    for ((i, p), &blur) in (start..).zip(pixels).zip(blur) {
        let center = samples[i];
        let detail = i16::from(center) - i16::from(blur);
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
        let [r, g, b, _] = *p;
        let darker = (center - lo).min(r.min(g).min(b)).min(32);
        let lighter = (hi - center).min(255 - r.max(g).max(b)).min(32);
        // Fade the correction in above typical paper-grain contrast.
        let edge = (f32::from(hi - lo) - 8.).clamp(0., 24.) / 24.;
        let boost = f32::from(detail) * edge * strength * 2.4;
        let shift = (boost.round() as i16).clamp(-i16::from(darker), i16::from(lighter));
        for channel in &mut p[..3] {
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

    /// Choose how the picture is sharpened. Each choice is an Undo step of its
    /// own. Returns whether anything changed.
    pub fn sharpen(&mut self, settings: Option<Sharpen>) -> bool {
        let changed = self.sharpening() != settings;
        if changed {
            self.push(Operation::Sharpen(settings));
        }
        changed
    }

    /// How the picture is sharpened: the latest choice counts, once.
    pub fn sharpening(&self) -> Option<Sharpen> {
        self.sharpenings().next_back().and_then(|(_, s)| s)
    }

    fn sharpenings(&self) -> impl DoubleEndedIterator<Item = (usize, Option<Sharpen>)> {
        (self.operations().iter().enumerate()).filter_map(|(i, op)| match op {
            Operation::Sharpen(settings) => Some((i, *settings)),
            _ => None,
        })
    }

    /// Where the picture is sharpened, and how many times as fine it gets
    /// there. It happens at the first choice, so that a later one never
    /// sharpens a result that was sharpened already. A crop counts in the
    /// pixels it was made on, so after one the size stays as it was.
    pub fn sharpened_at(&self, size: (u32, u32)) -> Option<(usize, usize)> {
        let (first, _) = self.sharpenings().next()?;
        let fixed = (self.operations()[first..].iter())
            .position(|op| matches!(op, Operation::Crop(_) | Operation::Resize { .. }))
            .map_or(usize::MAX, |i| first + i);
        let settings = self.sharpenings().take_while(|(i, _)| *i < fixed).last()?.1;
        let (w, h) = (self.operations()[..first].iter()).fold(size, |s, op| op.output_size(s));
        // Small pictures show their pixels. Give those finer ones.
        let auto = if w.max(h) <= 1000 { 2 } else { 1 };
        let scale = settings.map_or(1, |s| s.scale(w as usize, h as usize, auto));
        Some((first, scale))
    }

    /// How many pixels sharpening made of each one across, unless a size was
    /// chosen since. The picture should look no larger for it.
    pub fn finer(&self, size: (u32, u32)) -> usize {
        let resized =
            (self.operations().iter()).rposition(|op| matches!(op, Operation::Resize { .. }));
        self.sharpened_at(size)
            .filter(|(at, _)| resized.is_none_or(|resized| resized < *at))
            .map_or(1, |(_, finer)| finer)
    }

    /// The color adjustment in effect at the end, if the last edit is one.
    /// Sharpening in between does not touch the color controls.
    pub fn current_color(&self) -> ColorAdjust {
        let last = (self.operations().iter()).rfind(|op| !matches!(op, Operation::Sharpen(_)));
        match last {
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
        let sharpened = self.sharpened_at(size);
        (self.operations().iter().enumerate()).fold(size, |size, (i, operation)| match sharpened {
            Some((at, scale)) if at == i => (size.0 * scale as u32, size.1 * scale as u32),
            _ => operation.output_size(size),
        })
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
        let kept = Sharpened::default();
        self.apply_until(width, height, pixels, delay, &AtomicBool::new(false), &kept)
            .expect("nothing stops it")
    }

    /// `None` if `stop` was raised first. `kept` remembers the sharpened
    /// picture of one source between calls, for the edits that follow it.
    pub fn apply_until(
        &self,
        width: u32,
        height: u32,
        pixels: &[u8],
        delay: std::time::Duration,
        stop: &AtomicBool,
        kept: &Sharpened,
    ) -> Option<Frame> {
        let sharpened = self.sharpened_at((width, height));
        let mut steps: Vec<Operation> = Vec::new();
        for (i, &operation) in self.operations().iter().enumerate() {
            match operation {
                // Consecutive color snapshots are undo points for the same
                // controls. Apply the latest once, including previous exposure.
                Operation::Color(_) => {
                    let next = (self.operations()[i + 1..].iter())
                        .find(|op| !matches!(op, Operation::Sharpen(_)));
                    if matches!(next, Some(Operation::Color(_))) {
                        continue;
                    }
                }
                Operation::Sharpen(_) if sharpened.is_none_or(|(at, _)| at != i) => continue,
                Operation::Sharpen(_) => {
                    steps.push(Operation::Sharpen(self.sharpening()));
                    continue;
                }
                _ => {}
            }
            steps.push(operation);
        }
        let sharpen = (steps.iter()).position(|op| matches!(op, Operation::Sharpen(_)));
        let source = view(width, height, pixels);
        let (done, mut image) = if let Some(at) = sharpen
            && let Some(image) = kept.get(&steps[..=at])
        {
            (at + 1, image)
        } else if let Some(moved) = steps.first().and_then(|first| first.moved(&source)) {
            // A first turn, flip, crop or resize reads the original where it is.
            (1, moved)
        } else {
            let copy = RgbaImage::from_raw(width, height, pixels.to_vec());
            (0, copy.expect("checked above"))
        };
        for at in done..steps.len() {
            image = match (steps[at], sharpened) {
                (Operation::Sharpen(settings), Some((_, scale))) => {
                    let image = sharpened_image(image, settings, scale, stop)?;
                    kept.set(&steps[..=at], &image);
                    image
                }
                (operation, _) => operation.apply(image),
            };
        }
        Some(Frame {
            width: image.width(),
            height: image.height(),
            pixels: image.into_raw(),
            delay,
        })
    }
}

/// The last sharpened picture of one source, with the edits that led to it.
/// Moving a color slider afterwards need not sharpen again.
#[derive(Default)]
pub struct Sharpened {
    latest: Option<Mutex<Option<Kept>>>,
}

type Kept = (Vec<Operation>, RgbaImage);

impl Sharpened {
    pub fn remembering() -> Self {
        Self {
            latest: Some(Mutex::default()),
        }
    }

    fn get(&self, steps: &[Operation]) -> Option<RgbaImage> {
        let kept = self
            .latest
            .as_ref()?
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        kept.as_ref()
            .filter(|(made_by, _)| made_by == steps)
            .map(|(_, image)| image.clone())
    }

    fn set(&self, steps: &[Operation], image: &RgbaImage) {
        if let Some(latest) = &self.latest {
            *latest.lock().unwrap_or_else(|e| e.into_inner()) =
                Some((steps.to_vec(), image.clone()));
        }
    }
}

fn sharpened_image(
    image: RgbaImage,
    settings: Option<Sharpen>,
    scale: usize,
    stop: &AtomicBool,
) -> Option<RgbaImage> {
    let (w, h) = (image.width() * scale as u32, image.height() * scale as u32);
    let Some(settings) = settings else {
        // Turned off after a crop: keep the size the crop was made at.
        return Some(if scale == 1 {
            image
        } else {
            resized(
                &view(image.width(), image.height(), &image),
                w,
                h,
                FilterType::CatmullRom,
            )
        });
    };
    let pixels = prev_sharpen::restore_rgba(&image, image.width() as usize, scale, settings, stop)?;
    Some(RgbaImage::from_raw(w, h, pixels).expect("whole rows"))
}

#[cfg(test)]
mod tests;
