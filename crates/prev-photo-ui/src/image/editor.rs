//! Editing one image: the edit stack over the decoded original, rendering
//! results off the UI thread, and saving, exporting and metadata changes.

use bytes::Bytes;
use std::sync::{Arc, OnceLock};

use crate::i18n::Describe;
pub use crate::picture_export::*;
pub(super) use crate::saving::picture::{OnDisk, Revision, export_revision, save_revision};
pub use crate::saving::picture::{export_with_matte, save_in_place};
use prev_image::decode::Frame;
use prev_image::edit::{CropRect, EditStack, Operation, Sharpen, Sharpened, Upscale};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Longest side of the quick preview shown while sliders move.
const PREVIEW_SIDE: u32 = 1600;

pub struct Editor {
    pub stack: EditStack,
    pub(super) labels: Vec<prev_chrome::undo::Label>,
    /// The decoded original, orientation applied.
    source: Bytes,
    size: (u32, u32),
    delay: std::time::Duration,
    /// A small copy of the original, for quick previews.
    preview_source: Arc<OnceLock<Frame>>,
    /// The same, sharpened, so that color sliders stay quick.
    preview_sharpened: Arc<Sharpened>,
    /// Increments on every change; results for older ones are dropped.
    pub generation: u64,
    /// Raised once a newer edit makes the drawings under way pointless.
    outdated: Arc<AtomicBool>,
    /// The generation whose result was last written to disk.
    pub saved_generation: u64,
    /// Applied operations at the last successful write. The redo tail
    /// and the monotonic generation used to reject late renders are separate.
    saved_operations: Option<Vec<Operation>>,
    /// Whether this session already kept the original as a version.
    pub original_kept: bool,
}

/// A copy whose longest side is `side`, made from `pixels` where they are.
/// `None` if there are fewer of them than the size says.
pub(super) fn shrunk(
    (w, h): (u32, u32),
    pixels: &[u8],
    side: u32,
    delay: std::time::Duration,
) -> Option<Frame> {
    let scale = side as f32 / w.max(h).max(1) as f32;
    let image = image::ImageBuffer::<image::Rgba<u8>, &[u8]>::from_raw(w, h, pixels)?;
    let width = ((w as f32 * scale).round() as u32).max(1);
    let height = ((h as f32 * scale).round() as u32).max(1);
    let half = if width.checked_mul(2) == Some(w) && height.checked_mul(2) == Some(h) {
        super::window::half::preview(pixels, w, h)
    } else {
        None
    };
    let pixels = half.unwrap_or_else(|| {
        image::imageops::resize(&image, width, height, image::imageops::FilterType::Triangle)
            .into_raw()
    });
    Some(Frame {
        width,
        height,
        pixels,
        delay,
    })
}

impl Editor {
    pub fn new(source: Frame) -> Self {
        Self::from_pixels(
            (source.width, source.height),
            source.pixels.into(),
            source.delay,
        )
    }

    pub(super) fn from_pixels(size: (u32, u32), source: Bytes, delay: std::time::Duration) -> Self {
        Self {
            stack: EditStack::default(),
            labels: Vec::new(),
            source,
            size,
            delay,
            preview_source: Default::default(),
            preview_sharpened: Arc::new(Sharpened::remembering()),
            generation: 0,
            outdated: Default::default(),
            saved_generation: 0,
            saved_operations: Some(Vec::new()),
            original_kept: false,
        }
    }

    pub(super) fn protected_bytes(&self) -> usize {
        self.source.len() + self.preview_source.get().map_or(0, |p| p.pixels.len())
    }

    pub fn source_size(&self) -> (u32, u32) {
        self.size
    }

    pub fn output_size(&self) -> (u32, u32) {
        self.stack.output_size(self.source_size())
    }

    pub fn is_saved(&self) -> bool {
        self.generation == self.saved_generation
            || self.saved_operations.as_deref() == Some(self.stack.operations())
    }

    pub(super) fn saved(&mut self, generation: u64, operations: Option<Vec<Operation>>) {
        if generation >= self.saved_generation {
            self.saved_generation = generation;
            self.saved_operations = operations.or_else(|| {
                (generation == self.generation).then(|| self.stack.operations().to_vec())
            });
            self.original_kept = true;
        }
    }

    /// Applies a change to the stack; returns whether anything changed.
    pub fn change(&mut self, change: impl FnOnce(&mut EditStack) -> bool) -> bool {
        let changed = change(&mut self.stack);
        if changed {
            self.generation += 1;
            std::mem::take(&mut self.outdated).store(true, Relaxed);
        }
        changed
    }

    /// Whether a quick preview comes sooner than the picture itself. For a
    /// small sharpened one both would be the same work.
    pub(super) fn wants_preview(&self) -> bool {
        self.size.0.max(self.size.1) > PREVIEW_SIDE || self.stack.sharpening().is_none()
    }

    /// A job rendering the edits at preview size, unless a newer edit comes.
    pub fn render_preview(&self) -> impl FnOnce() -> Option<Frame> + Send + 'static {
        let (stack, source) = (self.stack.clone(), self.source.clone());
        let outdated = Arc::clone(&self.outdated);
        let kept = Arc::clone(&self.preview_sharpened);
        let preview = Arc::clone(&self.preview_source);
        let (full_width, full_height) = self.source_size();
        let delay = self.delay;
        move || {
            let expected = (full_width as usize)
                .checked_mul(full_height as usize)?
                .checked_mul(4)?;
            if expected == 0 || expected != source.len() {
                return None;
            }
            if full_width.max(full_height) <= PREVIEW_SIDE {
                return stack.apply_until(
                    full_width,
                    full_height,
                    &source,
                    delay,
                    &outdated,
                    &kept,
                );
            }
            if preview.get().is_none() {
                let _ = preview.set(shrunk(
                    (full_width, full_height),
                    &source,
                    PREVIEW_SIDE,
                    delay,
                )?);
            }
            let source = preview.get()?;
            // Crops and resizes are in full-size pixels; scale them down.
            let mut scale = source.width as f32 / full_width.max(1) as f32;
            let mut scale_y = source.height as f32 / full_height.max(1) as f32;
            let sharpened = stack.sharpened_at((full_width, full_height));
            let mut scaled = EditStack::default();
            for (i, operation) in stack.operations().iter().enumerate() {
                if let Some((at, finer)) = sharpened
                    && at == i
                {
                    // Later crops count in the finer pixels made here. The
                    // preview keeps its own size.
                    scale /= finer as f32;
                    scale_y /= finer as f32;
                }
                scaled.push(match *operation {
                    Operation::Crop(rect) => Operation::Crop(CropRect {
                        x: (rect.x as f32 * scale) as u32,
                        y: (rect.y as f32 * scale_y) as u32,
                        width: ((rect.width as f32 * scale) as u32).max(1),
                        height: ((rect.height as f32 * scale_y) as u32).max(1),
                    }),
                    Operation::Resize { width, height } => Operation::Resize {
                        width: ((width as f32 * scale) as u32).max(1),
                        height: ((height as f32 * scale_y) as u32).max(1),
                    },
                    Operation::Sharpen(Some(settings)) => Operation::Sharpen(Some(Sharpen {
                        upscale: Upscale::One,
                        ..settings
                    })),
                    other => other,
                });
            }
            scaled.apply_until(
                source.width,
                source.height,
                &source.pixels,
                source.delay,
                &outdated,
                &kept,
            )
        }
    }

    /// A job rendering the latest edits at full size, unless a newer one comes.
    pub fn render_latest(&self) -> impl FnOnce() -> Option<Frame> + Send + 'static {
        let (stack, source) = (self.stack.clone(), self.source.clone());
        let ((w, h), delay) = (self.size, self.delay);
        let outdated = Arc::clone(&self.outdated);
        move || stack.apply_until(w, h, &source, delay, &outdated, &Sharpened::default())
    }

    /// A job rendering the picture without its sharpening, no larger than
    /// `side`, to compare.
    pub fn render_original(&self, side: u32) -> impl FnOnce() -> Frame + Send + 'static {
        let (mut stack, source) = (self.stack.clone(), self.source.clone());
        let ((w, h), delay) = (self.size, self.delay);
        stack.sharpen(None);
        move || {
            let whole = stack.apply_pixels(w, h, &source, delay);
            if side == 0 || side >= whole.width.max(whole.height) {
                return whole;
            }
            shrunk((whole.width, whole.height), &whole.pixels, side, delay).unwrap_or(whole)
        }
    }

    /// A job rendering the edits at full size.
    pub fn render_full(&self) -> impl FnOnce() -> Frame + Send + 'static {
        let (stack, source) = (self.stack.clone(), self.source.clone());
        let ((w, h), delay) = (self.size, self.delay);
        move || stack.apply_pixels(w, h, &source, delay)
    }
}

/// Longest side, in points, of the page an image is marked up on, so
/// markup comes out at a size that suits the image whatever its pixels.
const MARKUP_PAGE: f32 = 800.0;

/// Image pixels per point of the page a `width` by `height` image is
/// marked up on.
pub fn markup_scale(width: u32, height: u32) -> f32 {
    (width.max(height) as f32 / MARKUP_PAGE).max(1.0)
}

/// Writes a one-page PDF of a picture to a private temporary file, for
/// marking it up with the PDF tools. Dropping the path deletes it.
pub fn markup_document(
    (width, height): (u32, u32),
    pixels: &[u8],
) -> Result<tempfile::TempPath, String> {
    let scale = markup_scale(width, height);
    let page = prev_pdf::geometry::Size::new(width as f32 / scale, height as f32 / scale);
    markup_document_at_size((width, height), pixels, page)
}

pub(super) fn markup_document_at_size(
    (width, height): (u32, u32),
    pixels: &[u8],
    page: prev_pdf::geometry::Size,
) -> Result<tempfile::TempPath, String> {
    let bytes =
        prev_pdf::markup_document(width, height, pixels, page).map_err(|error| error.describe())?;
    use std::io::Write;
    let mut file = tempfile::Builder::new()
        .prefix("prev-markup-")
        .suffix(".pdf")
        .tempfile()
        .map_err(markup_failed)?;
    file.write_all(&bytes).map_err(markup_failed)?;
    Ok(file.into_temp_path())
}

fn markup_failed(error: impl std::fmt::Display) -> String {
    crate::fl!("image-markup-start-failed", error = error.to_string())
}

/// `frame` with `layer`, RGBA pixels of the same size, drawn over it.
pub fn burn_in(mut frame: Frame, layer: &[u8]) -> Frame {
    let count = frame.pixels.len().min(layer.len()) / 4;
    if count < 1_000_000 {
        blend(&mut frame.pixels, layer);
    } else {
        let band = count.div_ceil(4) * 4;
        std::thread::scope(|scope| {
            let mut bands = frame.pixels.chunks_mut(band).zip(layer.chunks(band));
            let (pixels, marks) = bands.next().unwrap();
            for (under, over) in bands {
                scope.spawn(move || blend(under, over));
            }
            blend(pixels, marks);
        });
    }
    frame
}

fn blend(pixels: &mut [u8], layer: &[u8]) {
    for (under, over) in pixels
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(layer.as_chunks::<4>().0)
    {
        if over[3] == 0 {
            continue;
        }
        if over[3] == 255 {
            *under = *over;
            continue;
        }
        if under[3] == 255 {
            // Over opaque pixels the float blend divides by 255 with no ties.
            let a = u16::from(over[3]);
            for c in 0..3 {
                let mixed = u16::from(over[c]) * a + u16::from(under[c]) * (255 - a);
                under[c] = ((mixed + 127) / 255) as u8;
            }
            continue;
        }
        let top = f32::from(over[3]) / 255.0;
        let bottom = f32::from(under[3]) / 255.0 * (1.0 - top);
        let alpha = top + bottom;
        for channel in 0..3 {
            let value =
                (f32::from(over[channel]) * top + f32::from(under[channel]) * bottom) / alpha;
            under[channel] = value.round().clamp(0.0, 255.0) as u8;
        }
        under[3] = (alpha * 255.0).round() as u8;
    }
}

/// Adjust Size: the other dimension for a new width or height, keeping the
/// aspect ratio of `size`.
pub fn proportional(size: (u32, u32), width: Option<u32>, height: Option<u32>) -> (u32, u32) {
    let (current_width, current_height) = (size.0.max(1) as f64, size.1.max(1) as f64);
    match (width, height) {
        (Some(width), _) => (
            width.max(1),
            ((width as f64 * current_height / current_width).round() as u32).max(1),
        ),
        (None, Some(height)) => (
            ((height as f64 * current_width / current_height).round() as u32).max(1),
            height.max(1),
        ),
        (None, None) => size,
    }
}

/// A selection in image pixels, clamped to the image, as a crop.
pub fn selection_to_crop(selection: (f32, f32, f32, f32), size: (u32, u32)) -> Option<CropRect> {
    let (x0, y0, x1, y1) = selection;
    let (left, right) = (x0.min(x1).max(0.0), x0.max(x1).min(size.0 as f32));
    let (top, bottom) = (y0.min(y1).max(0.0), y0.max(y1).min(size.1 as f32));
    let [x, y, right, bottom] = [left, top, right, bottom].map(|edge| edge.round() as u32);
    let crop = CropRect {
        x,
        y,
        width: right.saturating_sub(x),
        height: bottom.saturating_sub(y),
    };
    (crop.width >= 1 && crop.height >= 1).then_some(crop)
}

#[cfg(test)]
mod tests;
