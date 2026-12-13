//! Dark paper is an alternate rendering for the viewer only.
use prev_pdf::annotation::{Annotation, Kind, Rgb};
use prev_pdf::engine::{Bitmap, OriginalColorArea, PageDisplay};
use prev_pdf::geometry::{PixelRect, Size};
use prev_pdf::text::TextLayout;
use std::sync::Arc;

#[cfg(test)]
mod tests;

type Palette = [[u8; 4]; 256];

const fn palette(page: [u8; 3], ink: [u8; 3]) -> Palette {
    let mut out = [[255; 4]; 256];
    let mut level = 0;
    while level < 256 {
        let mut channel = 0;
        while channel < 3 {
            out[level][channel] =
                ((ink[channel] as usize * (255 - level) + page[channel] as usize * level + 127)
                    / 255) as u8;
            channel += 1;
        }
        level += 1;
    }
    out
}

const NIGHT: Palette = palette([21, 27, 36], [231, 237, 243]);
const HEARTH: Palette = palette([43, 38, 34], [238, 222, 193]);

/// One choice per open PDF. Independent of the app's color scheme.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum PaperMode {
    #[default]
    Original,
    Night,
    Hearth,
}

impl PaperMode {
    fn tones(self) -> Option<&'static Palette> {
        match self {
            Self::Original => None,
            Self::Night => Some(&NIGHT),
            Self::Hearth => Some(&HEARTH),
        }
    }

    pub(crate) fn page(self) -> [u8; 4] {
        self.tones().map_or([255; 4], |tones| tones[255])
    }
}

/// Apply the same ink mapping to temporary strokes while a mark is being
/// made, without changing its stored style or the tool's selected color.
pub(super) fn pen(rgb: Rgb, mode: PaperMode) -> Rgb {
    let Some(tones) = mode.tones() else {
        return rgb;
    };
    let [r, g, b] = rgb.channels();
    let [r, g, b, _] = color([r, g, b, 255], tones);
    Rgb::from_rgb8(r, g, b)
}

/// Only wrap a draw going to the screen. The document and viewer still
/// retain the source display for saving, copying, printing, and OCR.
pub(super) fn for_screen(source: Arc<dyn PageDisplay>, mode: PaperMode) -> Arc<dyn PageDisplay> {
    if let Some(tones) = mode.tones() {
        Arc::new(Paper::new(source, tones))
    } else {
        source
    }
}

/// Resolve image reconstruction on a render worker. The source
/// caches the variant, so all tiles share one filter pass.
pub(super) fn screen_images(
    source: Arc<dyn PageDisplay>,
    mode: PaperMode,
    edits: &[prev_pdf::sharpen::Enhancement],
) -> Arc<dyn PageDisplay> {
    if edits.is_empty() {
        return for_screen(source, mode);
    }
    for_screen(
        Arc::new(Enhanced {
            source,
            edits: edits.to_vec(),
        }),
        mode,
    )
}

struct Enhanced {
    source: Arc<dyn PageDisplay>,
    edits: Vec<prev_pdf::sharpen::Enhancement>,
}

impl PageDisplay for Enhanced {
    fn size(&self) -> Size {
        self.source.size()
    }
    fn text(&self) -> prev_pdf::engine::Result<TextLayout> {
        self.source.text()
    }
    fn original_color_areas(&self) -> Option<&[OriginalColorArea]> {
        self.source.original_color_areas()
    }
    fn render(&self, scale: f32, area: PixelRect) -> prev_pdf::engine::Result<Bitmap> {
        match self.source.sharpened(&self.edits) {
            Ok(display) => display.render(scale, area),
            Err(_) => self.source.render(scale, area),
        }
    }
}

/// An isolated mark follows the pointer over transparent pixels. A loupe,
/// photo stamp, or opaque fill has its own background and keeps its colors.
pub(super) fn moving_ink(mark: &Annotation, mode: PaperMode) -> PaperMode {
    match mark.kind {
        Kind::Stamp if mark.subject.as_deref() == Some("Signature") => mode,
        Kind::Stamp | Kind::Note | Kind::Redact | Kind::Other(_) => PaperMode::Original,
        _ if mark.style.fill.is_some() => PaperMode::Original,
        _ => mode,
    }
}

pub(super) fn for_ink(source: Arc<dyn PageDisplay>, mode: PaperMode) -> Arc<dyn PageDisplay> {
    let Some(tones) = mode.tones() else {
        return source;
    };
    Arc::new(Paper {
        source,
        tones,
        ink: true,
    })
}

struct Paper {
    source: Arc<dyn PageDisplay>,
    tones: &'static Palette,
    ink: bool,
}

impl Paper {
    fn new(source: Arc<dyn PageDisplay>, tones: &'static Palette) -> Self {
        Self {
            source,
            tones,
            ink: false,
        }
    }
}

impl PageDisplay for Paper {
    fn size(&self) -> Size {
        self.source.size()
    }

    fn render(&self, scale: f32, area: PixelRect) -> prev_pdf::engine::Result<Bitmap> {
        let mut image = self.source.render(scale, area)?;
        if self.ink {
            for pixel in image.pixels.as_chunks_mut::<4>().0 {
                let [r, g, b, alpha] = *pixel;
                if alpha != 0 {
                    let [r, g, b, _] = color([r, g, b, 255], self.tones);
                    *pixel = [r, g, b, alpha];
                }
            }
        } else if let Some(regions) = self.source.original_color_areas() {
            recolor(&mut image, area, scale, regions, self.tones);
        }
        Ok(image)
    }

    fn text(&self) -> prev_pdf::engine::Result<TextLayout> {
        self.source.text()
    }
}

/// Neutral ink reverses into the chosen tones. Retain the hue of colored
/// strokes. Ease their edges into the new paper instead of leaving a white
/// fringe, and lift inks too dark to distinguish against the paper.
fn color([r, g, b, a]: [u8; 4], tones: &Palette) -> [u8; 4] {
    if a != 255 {
        return [r, g, b, a];
    }
    if r == g && g == b {
        return tones[r as usize];
    }
    let low = r.min(g).min(b);
    let high = r.max(g).max(b);
    let chroma = high - low;
    let neutral = tones[g as usize];
    if chroma <= 14 {
        return neutral;
    }
    let mut out = [r, g, b, a];
    let brightness = (54 * u16::from(r) + 183 * u16::from(g) + 19 * u16::from(b)) / 256;
    // Keep the ink lift and the white-edge fade disjoint. Otherwise the
    // fade can take away the contrast just gained by a muted chart color.
    const INK: u16 = 113;
    // Muted headings can clear the chart contrast threshold yet be
    // difficult to read at text size. Lift those colors more, tapering
    // to zero at a bright channel or the start of the white-edge range.
    let muted = 165u16
        .saturating_sub(u16::from(high))
        .min(INK.saturating_sub(u16::from(low)));
    let lift = INK.saturating_sub(brightness).max((2 * muted).min(INK));
    let paper = u16::from(low).saturating_sub(INK);
    // Too much of the warm paper's tint can turn blue-gray type brown.
    const BLEND: u16 = 32;
    let tint = u16::from(chroma - 14).min(BLEND);
    for i in 0..3 {
        let mut ink = u16::from(out[i]);
        ink += (255 - ink) * lift / 175;
        ink = ink.saturating_sub((255 - u16::from(tones[255][i])) * paper / (255 - INK));
        out[i] = ((ink * tint + u16::from(neutral[i]) * (BLEND - tint)) / BLEND) as u8;
    }
    out
}

fn paint(pixels: &mut [u8], tones: &Palette) {
    let pixels = pixels.as_chunks_mut::<4>().0;
    let (blocks, tail) = pixels.as_chunks_mut::<16>();
    for block in blocks {
        if *block == [[255; 4]; 16] {
            *block = [tones[255]; 16];
        } else {
            for pixel in block {
                *pixel = color(*pixel, tones);
            }
        }
    }
    for pixel in tail {
        *pixel = color(*pixel, tones);
    }
}

/// Convert only gaps between protected regions. All bounds are in global
/// page pixels until clipped to this tile, so adjacent tiles agree.
fn recolor(
    image: &mut Bitmap,
    area: PixelRect,
    scale: f32,
    regions: &[OriginalColorArea],
    tones: &Palette,
) {
    let mut keep = Vec::new();
    for region in regions {
        let rect = region.rect;
        let clip = |point: f32, origin: i32, length: u32| {
            (point * scale - origin as f32).clamp(0., length as f32)
        };
        let left = clip(rect.x0, area.x, area.width).floor() as usize;
        let top = clip(rect.y0, area.y, area.height).floor() as usize;
        let right = clip(rect.x1, area.x, area.width).ceil() as usize;
        let bottom = clip(rect.y1, area.y, area.height).ceil() as usize;
        if left < right && top < bottom {
            if !region.highlight
                && left == 0
                && top == 0
                && right == area.width as usize
                && bottom == area.height as usize
            {
                return;
            }
            keep.push((left * 4, right * 4, top, bottom, region.highlight));
        }
    }
    if keep.is_empty() {
        return paint(&mut image.pixels, tones);
    }
    keep.sort_unstable();
    // Close the last interval at the right edge. When a highlight and a
    // photo overlap, original image pixels always win. Treat each interval
    // exactly once, including rows with many overlapping marks.
    let stride = area.width as usize * 4;
    keep.push((stride, stride, 0, area.height as usize, false));
    for (y, row) in image.pixels.chunks_exact_mut(stride).enumerate() {
        let mut previous = 0;
        let mut protected = 0;
        let mut highlighted = 0;
        for &(left, right, top, bottom, mark) in &keep {
            if y < top || y >= bottom {
                continue;
            }
            let start = protected.max(previous);
            if start < left {
                let end = highlighted.clamp(start, left);
                // Remove only the paper left at a highlight's rounded ends.
                for pixel in row[start..end].as_chunks_mut::<4>().0 {
                    if pixel[..3].iter().all(|&v| v > 236) {
                        *pixel = color(*pixel, tones);
                    }
                }
                paint(&mut row[end..left], tones);
            }
            previous = left;
            if mark {
                highlighted = highlighted.max(right);
            } else {
                protected = protected.max(right);
            }
        }
    }
}
