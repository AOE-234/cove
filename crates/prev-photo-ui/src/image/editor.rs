//! Editing one image: the edit stack over the decoded original, rendering
//! results off the UI thread, and saving, exporting and metadata changes.

use bytes::Bytes;
use std::sync::{Arc, OnceLock};

use crate::i18n::Describe;
pub use crate::picture_export::*;
pub use crate::saving::picture::export_with_matte;
pub(super) use crate::saving::picture::{Revision, export_revision, save_revision};
use prev_image::decode::Frame;
use prev_image::edit::{CropRect, EditStack, Operation};

/// Longest side of the quick preview shown while sliders move.
const PREVIEW_SIDE: u32 = 1600;

pub struct Editor {
    pub stack: EditStack,
    // Sharpen and a slider adjustment both render as Operation::Color.
    pub(super) labels: Vec<prev_chrome::undo::Label>,
    /// The decoded original, orientation applied.
    source: Bytes,
    size: (u32, u32),
    delay: std::time::Duration,
    /// A small copy of the original, for quick previews.
    preview_source: Arc<OnceLock<Frame>>,
    /// Increments on every change; results for older ones are dropped.
    pub generation: u64,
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
    let exact_half = width.checked_mul(2) == Some(w) && height.checked_mul(2) == Some(h);
    let half = exact_half.then(|| super::window::half::preview(pixels, w, h));
    let pixels = half.flatten().unwrap_or_else(|| {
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
            generation: 0,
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
        }
        changed
    }

    /// A job rendering the edits at preview size.
    pub fn render_preview(&self) -> impl FnOnce() -> Frame + Send + 'static {
        let (stack, source) = (self.stack.clone(), self.source.clone());
        let preview = Arc::clone(&self.preview_source);
        let (full_width, full_height) = self.source_size();
        let delay = self.delay;
        move || {
            if full_width.max(full_height) <= PREVIEW_SIDE {
                return stack.apply_pixels(full_width, full_height, &source, delay);
            }
            let source = preview.get_or_init(|| {
                shrunk((full_width, full_height), &source, PREVIEW_SIDE, delay).expect("frame size")
            });
            // Crops and resizes are in full-size pixels; scale them down.
            let scale = source.width as f32 / full_width.max(1) as f32;
            let scale_y = source.height as f32 / full_height.max(1) as f32;
            let mut scaled = EditStack::default();
            for operation in stack.operations() {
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
                    other => other,
                });
            }
            scaled.apply(source)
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

/// `frame` with `layer`, RGBA pixels of the same size, drawn over it. Each
/// pixel stands alone, so a large photo's are shared among four cores.
pub fn burn_in(mut frame: Frame, layer: &[u8]) -> Frame {
    let count = frame.pixels.len().min(layer.len()) / 4;
    if count < 1_000_000 {
        blend(&mut frame.pixels, layer);
        return frame;
    }
    let band = count.div_ceil(4) * 4;
    std::thread::scope(|scope| {
        for (under, over) in frame.pixels.chunks_mut(band).zip(layer.chunks(band)) {
            scope.spawn(move || blend(under, over));
        }
    });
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
    let crop = CropRect {
        x: left.round() as u32,
        y: top.round() as u32,
        width: (right - left).round() as u32,
        height: (bottom - top).round() as u32,
    };
    (crop.width >= 1 && crop.height >= 1).then_some(crop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use prev_image::ImageFormat;
    use prev_image::encode::{self, DEFAULT_JPEG_QUALITY, SaveFormat};
    use std::path::Path;
    use std::time::Duration;

    #[test]
    fn walkthrough_saved_photo_tracks_the_written_branch_across_late_saves() {
        let mut editor = Editor::new(Frame {
            width: 1,
            height: 1,
            pixels: vec![255; 4],
            delay: Duration::ZERO,
        });
        editor.change(EditStack::sharpen);
        let saving = editor.stack.operations().to_vec();
        editor.change(EditStack::undo);
        assert!(editor.is_saved());
        editor.saved(1, Some(saving));
        assert!(!editor.is_saved(), "the earlier write just reached disk");
        editor.change(EditStack::redo);
        assert!(editor.is_saved());
        editor.change(EditStack::sharpen);
        assert!(!editor.is_saved());
        editor.change(EditStack::undo);
        assert!(editor.is_saved());
        editor.change(EditStack::undo);
        editor.change(|stack| {
            stack.push(Operation::Rotate(1));
            true
        });
        assert!(!editor.is_saved(), "same depth but a different branch");
    }

    #[test]
    fn markup_is_burned_in() {
        let frame = Frame {
            width: 3,
            height: 1,
            pixels: vec![200, 100, 0, 255, 200, 100, 0, 255, 0, 0, 0, 0],
            delay: Duration::ZERO,
        };
        // Clear, half-covering blue, and blue over a transparent pixel.
        let layer = [0, 0, 0, 0, 0, 0, 255, 128, 0, 0, 255, 255];
        let burned = burn_in(frame, &layer);
        assert_eq!(&burned.pixels[0..4], &[200, 100, 0, 255]);
        assert_eq!(&burned.pixels[4..8], &[100, 50, 128, 255]);
        assert_eq!(&burned.pixels[8..12], &[0, 0, 255, 255]);
    }

    #[test]
    fn a_large_photos_marks_are_drawn_across_every_band() {
        let count = 1001 * 1003;
        let frame = Frame {
            width: 1001,
            height: 1003,
            pixels: [200, 100, 0, 255].repeat(count),
            delay: Duration::ZERO,
        };
        let burned = burn_in(frame, &[0, 0, 255, 128].repeat(count));
        assert!(
            burned
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| *pixel == [100, 50, 128, 255])
        );
    }

    #[test]
    fn markup_pages_suit_the_image() {
        assert_eq!(markup_scale(400, 300), 1.0);
        assert_eq!(markup_scale(4000, 3000), 5.0);
        let frame = Frame {
            width: 1600,
            height: 1200,
            pixels: vec![255; 1600 * 1200 * 4],
            delay: Duration::ZERO,
        };
        let path = markup_document((frame.width, frame.height), &frame.pixels).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let name = path.to_path_buf();
        drop(path);
        assert!(!name.exists());
        assert!(bytes.starts_with(b"%PDF"));
    }

    #[test]
    fn burn_in_matches_original_blend_for_every_pair_of_alpha_values() {
        let mut frame = Frame {
            width: 256,
            height: 256,
            pixels: Vec::new(),
            delay: Duration::ZERO,
        };
        let mut layer = Vec::new();
        let mut expected = Vec::new();
        for base in 0..=255u8 {
            for ink in 0..=255u8 {
                let mut pixel = [255, ink, 7, base];
                let mark = [base, 0, 231, ink];
                frame.pixels.extend(pixel);
                layer.extend(mark);
                if ink != 0 {
                    let top = f32::from(ink) / 255.;
                    let bottom = f32::from(base) / 255. * (1. - top);
                    let alpha = top + bottom;
                    for c in 0..3 {
                        pixel[c] = ((f32::from(mark[c]) * top + f32::from(pixel[c]) * bottom)
                            / alpha)
                            .round() as u8;
                    }
                    pixel[3] = (alpha * 255.).round() as u8;
                }
                expected.extend(pixel);
            }
        }
        assert!(burn_in(frame, &layer).pixels == expected);
    }

    #[test]
    fn markup_at_two_x_matches_the_compressed_photo_before_during_and_after_a_mark() {
        use prev_pdf::annotation::{Annotation, Kind, Rgb, new_id};
        use prev_pdf::engine::{Bitmap, Engine};
        use prev_pdf::geometry::{PixelRect, Rect, Size};
        use prev_pdf::mupdf_engine::MupdfEngine;

        for transparent in [false, true] {
            let mut frame = Frame {
                width: 1600,
                height: 1200,
                pixels: vec![0; 1600 * 1200 * 4],
                delay: Duration::ZERO,
            };
            for (i, pixel) in frame.pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                *pixel = [
                    i as u8,
                    (i / 1600) as u8,
                    73,
                    if transparent { (i / 13) as u8 } else { 255 },
                ];
            }
            let page = markup_document((frame.width, frame.height), &frame.pixels).unwrap();
            let mut now = prev_pdf::mupdf_engine::PhotoEngine::default()
                .open(&page)
                .unwrap();
            let old = prev_pdf::image_document(
                &Bitmap {
                    width: frame.width,
                    height: frame.height,
                    pixels: frame.pixels,
                },
                Size::new(800., 600.),
            )
            .unwrap();
            let mut reference = MupdfEngine.open_bytes(&old).unwrap();
            let mut mark =
                Annotation::new(new_id(), Kind::Square, Rect::new(205., 152., 560., 405.));
            mark.style.fill = Some(Rgb::CREAM_CORAL);
            for state in 0..3 {
                for doc in [&mut now, &mut reference] {
                    match state {
                        1 => doc.add_annotation(0, &mark, None).unwrap(),
                        2 => {
                            doc.remove_annotation(0, &mark.id).unwrap();
                        }
                        _ => {}
                    }
                }
                let actual = now.display(0).unwrap();
                let expected = reference.display(0).unwrap();
                let tiles = [
                    (2., 0, 1600, 1200),
                    (2., 512, 512, 512),
                    (1.375, 0, 512, 512),
                ];
                for (scale, x, width, height) in tiles {
                    let area = PixelRect {
                        x,
                        y: 0,
                        width,
                        height,
                    };
                    assert_eq!(
                        actual.render(scale, area).unwrap(),
                        expected.render(scale, area).unwrap()
                    );
                }
            }
        }
    }

    #[test]
    fn export_choices() {
        assert_eq!(
            format_for_choice("jpeg", "best"),
            Some(SaveFormat::Jpeg { quality: 98 })
        );
        assert_eq!(
            format_for_choice("jpeg", "nonsense"),
            Some(SaveFormat::Jpeg {
                quality: DEFAULT_JPEG_QUALITY
            })
        );
        assert_eq!(
            EXPORT_FORMATS
                .iter()
                .map(|(id, ..)| *id)
                .collect::<Vec<_>>(),
            ["png", "jpeg", "webp", "tiff", "bmp"]
        );
        for retired in ["exr", "tga", "ppm", "pnm", "qoi", "hdr"] {
            assert_eq!(format_for_choice(retired, "low"), None);
        }
        assert_eq!(format_for_choice("heic", "high"), None);
        assert_eq!(default_format_choice(ImageFormat::Raw, false), "jpeg");
        assert_eq!(default_format_choice(ImageFormat::Png, false), "png");
        assert_eq!(default_format_choice(ImageFormat::Gif, true), "jpeg");
        assert_eq!(export_name(Path::new("/p/IMG_1.CR2"), "jpeg"), "IMG_1.jpg");
        assert_eq!(
            export_name(Path::new("/p/drawing.svg"), "png"),
            "drawing.png"
        );
        for (id, ..) in EXPORT_FORMATS {
            assert!(
                format_for_choice(id, DEFAULT_QUALITY_CHOICE).is_some(),
                "{id}"
            );
        }
    }

    #[test]
    fn extension_checks() {
        let jpeg = SaveFormat::Jpeg { quality: 90 };
        assert!(extension_matches(Path::new("/a/photo.JPEG"), jpeg));
        assert!(extension_matches(Path::new("/a/photo.jpg"), jpeg));
        assert!(!extension_matches(Path::new("/a/photo.png"), jpeg));
        assert!(!extension_matches(Path::new("/a/photo"), SaveFormat::Png));
        assert!(extension_matches(
            Path::new("/a/scan.tif"),
            SaveFormat::Tiff
        ));
        assert_eq!(format_label("webp"), "WebP (lossless)");
    }

    #[test]
    fn proportional_sizes() {
        assert_eq!(proportional((4000, 3000), Some(800), None), (800, 600));
        assert_eq!(proportional((4000, 3000), None, Some(300)), (400, 300));
        assert_eq!(proportional((10, 10), None, None), (10, 10));
    }

    #[test]
    fn selections_become_crops() {
        assert_eq!(
            selection_to_crop((50.0, 80.0, 10.0, 20.0), (100, 100)),
            Some(CropRect {
                x: 10,
                y: 20,
                width: 40,
                height: 60
            })
        );
        assert_eq!(
            selection_to_crop((-10.0, -10.0, 500.0, 50.0), (100, 100)),
            Some(CropRect {
                x: 0,
                y: 0,
                width: 100,
                height: 50
            })
        );
        assert_eq!(selection_to_crop((5.0, 5.0, 5.2, 50.0), (100, 100)), None);
    }

    #[test]
    fn opening_snapshot_shares_pixels_when_the_photo_already_fits() {
        let editor = Editor::new(Frame {
            width: 2,
            height: 1,
            pixels: vec![100, 80, 70, 255, 20, 10, 5, 255],
            delay: Duration::ZERO,
        });
        assert_eq!(editor.render_full()(), editor.render_preview()());
        assert_eq!(editor.protected_bytes(), 8);
    }

    #[test]
    fn previews_scale_crops_to_the_small_copy() {
        let pixels = [10u8, 20, 30, 255].repeat(3200 * 1600);
        let mut editor = Editor::new(Frame {
            width: 3200,
            height: 1600,
            pixels,
            delay: Duration::ZERO,
        });
        assert!(editor.change(|stack| {
            stack.push(Operation::Crop(CropRect {
                x: 0,
                y: 0,
                width: 1600,
                height: 800,
            }));
            true
        }));
        assert_eq!(editor.output_size(), (1600, 800));
        let preview = editor.render_preview()();
        assert_eq!(
            (preview.width, preview.height),
            (800, 400),
            "half of the 1600 wide preview"
        );
        assert!(!editor.is_saved());
    }

    #[test]
    fn saves_in_place_with_a_version() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pic.png");
        let frame = Frame {
            width: 2,
            height: 2,
            pixels: vec![255; 16],
            delay: Duration::ZERO,
        };
        std::fs::write(&path, encode::encode(&frame, SaveFormat::Png).unwrap()).unwrap();
        let dark = Frame {
            pixels: [0, 0, 0, 255].repeat(4),
            ..frame
        };
        let identity = prev_store::atomic::FileIdentity::of_path(&path).unwrap();
        save_revision(
            &Revision::new(identity),
            &path,
            &dark,
            SaveFormat::Png,
            false,
        )
        .unwrap();
        let decoded = prev_image::decode::decode_file(&path, ImageFormat::Png).unwrap();
        assert_eq!(&decoded.frames[0].pixels[..4], &[0, 0, 0, 255]);
    }
}
