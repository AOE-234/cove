//! Native offline Live Text (OCR) for scanned PDF pages.
//!
//! On macOS, renders the page display list (already post-CropBox and
//! post-`/Rotate`) into an RGBA bitmap and calls Apple's built-in Vision
//! framework (`VNRecognizeTextRequest`, accurate level with automatic language
//! detection and language correction). Word bounding quads from
//! `boundingBoxForRange:error:` are mapped back into MuPDF page points and
//! normalized into a standard `TextLayout` so selection, Copy, Look Up,
//! highlights, and Find all behave identically to native PDF text.

use prev_pdf::engine::PageDisplay;
use prev_pdf::text::TextLayout;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

/// Recognizes text on `display` and returns a page-space `TextLayout`.
/// Returns an empty `TextLayout` on blank pages or platforms without Vision.
pub fn recognize_page(display: &dyn PageDisplay) -> Result<TextLayout, String> {
    macos::draw(display).and_then(macos::read).map_err(unread)
}

/// The same for a page read without being asked: `None` if `wanted` was given
/// up by the time it is this page's turn.
pub fn recognize_wanted_page(
    display: &dyn PageDisplay,
    wanted: &prev_pdf::worker::Ticket,
) -> Option<Result<TextLayout, String>> {
    static NEXT: Mutex<()> = Mutex::new(());
    let drawn = (!wanted.is_cancelled()).then(|| macos::draw(display))?;
    let _turn = NEXT.lock().unwrap_or_else(|e| e.into_inner());
    (!wanted.is_cancelled()).then(|| drawn.and_then(macos::read).map_err(unread))
}

/// Recognize a picture off the UI thread, with coordinates as fractions of its size.
pub fn recognize_image(bitmap: prev_pdf::engine::Bitmap) -> Result<TextLayout, String> {
    macos::recognize(bitmap, prev_pdf::geometry::Size::new(1., 1.), 1., 1.).map_err(unread)
}

/// Keeps the Mac's own reason for the log, and gives the reader plain words.
fn unread(reason: String) -> String {
    eprintln!("Cove could not recognize text: {reason}");
    "Cove couldn’t read the words in this picture. Try again.".into()
}

/// Reads, and if that fails once more a little later. Apple's reader refuses
/// good pictures while another program is starting it up.
fn with_second_try<T>(
    pause: std::time::Duration,
    mut read: impl FnMut() -> Result<T, String>,
) -> Result<T, String> {
    read().or_else(|first| {
        std::thread::sleep(pause);
        read().map_err(|second| format!("{first} Then: {second}"))
    })
}

/// Whether scans are read without being asked, until the setting says. Not in
/// tests of the whole app: a reading still running when one ends can crash it.
pub const BY_ITSELF: bool = cfg!(any(test, not(feature = "test-support")));

/// Whose turn it is with Apple's reader, until Cove ends.
struct Turns {
    reading: Mutex<()>,
    ending: AtomicBool,
}

static VISION: Turns = Turns {
    reading: Mutex::new(()),
    ending: AtomicBool::new(false),
};

impl Turns {
    fn take(&self) -> std::io::Result<MutexGuard<'_, ()>> {
        let here = self.reading.lock().unwrap_or_else(|e| e.into_inner());
        if self.ending.load(Ordering::SeqCst) {
            return Err(std::io::Error::other("Cove is ending"));
        }
        Ok(here)
    }

    /// Starts no more turns, and waits for the one running, if any, to `stop`.
    fn finish(&self, longest: Duration, stop: impl Fn()) {
        self.ending.store(true, Ordering::SeqCst);
        let started = Instant::now();
        while matches!(self.reading.try_lock(), Err(TryLockError::WouldBlock))
            && started.elapsed() < longest
        {
            stop();
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// Stops the reading of pictures for good, once all is saved. As a program
/// ends, macOS clears what Apple's reader works with, and a reading still
/// running then crashes. One that takes too long is not waited for: a rare
/// crash is better than a Quit that hangs.
pub fn finish_before_exit() {
    VISION.finish(Duration::from_secs(2), macos::cancel_running);
}

/// Apple's reader fails if several uses start together, so threads take
/// turns, and so do test runs.
fn my_turn() -> std::io::Result<impl Sized> {
    let here = VISION.take()?;
    #[cfg(any(test, feature = "test-support"))]
    let here = {
        let all = std::fs::File::open("/System/Library/Frameworks/Vision.framework")?;
        all.lock()?;
        (here, all)
    };
    Ok(here)
}

/// True when `layout` has too little embedded text to treat the page as
/// natively searchable (empty or tiny watermark/page-number stubs).
pub fn looks_scanned(layout: &TextLayout) -> bool {
    layout.looks_scanned()
}

/// A letter the file draws without saying which letter it is. It reads as
/// this replacement mark, so Find can never match it.
const UNREADABLE: char = '\u{FFFD}';

/// True when enough of `layout`'s letters are ones the file does not name
/// to be words worth reading from the picture of the page: at least four,
/// and at least one letter in twenty. (A few unnamed maths symbols in a
/// textbook are not worth reading the page for.)
pub fn has_unreadable(layout: &TextLayout) -> bool {
    layout.has_unreadable()
}

/// The words `recognised` from the picture of the page that sit where the
/// page's own letters are unreadable, as lines of their own. Words the
/// file spells out are left to the file, so nothing is found twice.
pub fn unreadable_patch(native: &TextLayout, recognised: &TextLayout) -> TextLayout {
    use prev_pdf::geometry::Rect;
    use prev_pdf::text::{TextChar, TextLine};
    let spots: Vec<Rect> = native
        .lines
        .iter()
        .flat_map(|line| line.chars.iter())
        .filter(|ch| ch.character == UNREADABLE)
        .map(|ch| {
            let at = ch.quad.bounds();
            let (dx, dy) = (at.height() * 0.15, at.height() * 0.25);
            Rect::new(at.x0 - dx, at.y0 - dy, at.x1 + dx, at.y1 + dy)
        })
        .collect();
    if spots.is_empty() {
        return TextLayout::default();
    }
    let unreadable_under = |bounds: Rect| {
        let (x, y) = ((bounds.x0 + bounds.x1) / 2.0, (bounds.y0 + bounds.y1) / 2.0);
        spots
            .iter()
            .any(|spot| x >= spot.x0 && x <= spot.x1 && y >= spot.y0 && y <= spot.y1)
    };
    let mut lines = Vec::new();
    let mut finish = |run: &mut Vec<TextChar>| {
        while run.last().is_some_and(|ch| ch.character.is_whitespace()) {
            run.pop();
        }
        if let Some(bounds) = run
            .iter()
            .map(|ch| ch.quad.bounds())
            .reduce(|a, b| a.union(&b))
        {
            lines.push(TextLine {
                bounds,
                chars: std::mem::take(run),
            });
        }
        run.clear();
    };
    for line in &recognised.lines {
        let mut run: Vec<TextChar> = Vec::new();
        for ch in &line.chars {
            if ch.character.is_whitespace() {
                if !run.is_empty() {
                    run.push(*ch);
                }
            } else if unreadable_under(ch.quad.bounds()) {
                run.push(*ch);
            } else {
                finish(&mut run);
            }
        }
        finish(&mut run);
    }
    TextLayout { lines }
}

#[expect(
    unsafe_code,
    reason = "Submit images to the macOS Vision text recognizer"
)]
mod macos {
    use std::ffi::c_void;
    use std::ptr::{self, NonNull};
    use std::sync::{Mutex, MutexGuard};

    use objc2::rc::{Allocated, Retained, autoreleasepool};
    use objc2::runtime::{AnyClass, AnyObject, Bool};
    use objc2::{Encoding, RefEncode, msg_send, sel};
    use objc2_foundation::{NSArray, NSDictionary, NSError, NSPoint, NSRange, NSString};
    use prev_pdf::engine::{PageDisplay, page_pixels};
    use prev_pdf::geometry::{PixelRect, Point, Quad};
    use prev_pdf::text::{TextChar, TextLayout, TextLine};

    const TARGET_SCALE: f32 = 2.75; // ~198 DPI — crisp even for small footnotes
    const MAX_SIDE_PX: f32 = 3200.0;
    const MAX_AREA_PX: f64 = 8_000_000.0;
    const VN_RECOGNITION_LEVEL_ACCURATE: isize = 0;

    // CoreGraphics bitmap flags: RGBA8 non-premultiplied big-endian (byte order R, G, B, A).
    const CG_IMAGE_ALPHA_LAST: u32 = 3;
    const CG_BITMAP_BYTE_ORDER_32_BIG: u32 = 4 << 12;
    const CG_RENDERING_INTENT_DEFAULT: u32 = 0;

    #[link(name = "Vision", kind = "framework")]
    unsafe extern "C" {}

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGColorSpaceCreateDeviceRGB() -> *const c_void;
        fn CGDataProviderCreateWithCFData(data: *const c_void) -> *const c_void;
        fn CGImageCreate(
            width: usize,
            height: usize,
            bits_per_component: usize,
            bits_per_pixel: usize,
            bytes_per_row: usize,
            space: *const c_void,
            bitmap_info: u32,
            provider: *const c_void,
            decode: *const f64,
            should_interpolate: bool,
            intent: u32,
        ) -> *const CGImage;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFDataCreate(allocator: *const c_void, bytes: *const u8, length: isize)
        -> *const c_void;
        fn CFRelease(cf: *const c_void);
    }

    /// A CoreFoundation or CoreGraphics object this code created and owns.
    struct Owned<T>(*const T);
    impl<T> Drop for Owned<T> {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: created by the calls in `recognize`, and released once.
                unsafe { CFRelease(self.0.cast()) };
            }
        }
    }

    #[repr(C)]
    struct CGImage {
        _opaque: [u8; 0],
    }

    // SAFETY: `CGImageRef` is an opaque pointer to `struct CGImage` with ObjC encoding `^{CGImage=}`.
    unsafe impl RefEncode for CGImage {
        const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("CGImage", &[]));
    }

    /// The request being carried out.
    struct Running(Retained<AnyObject>);

    // SAFETY: a `VNRequest` may be cancelled from any thread, and nothing
    // else is asked of it through this.
    unsafe impl Send for Running {}

    fn running() -> MutexGuard<'static, Option<Running>> {
        static RUNNING: Mutex<Option<Running>> = Mutex::new(None);
        RUNNING.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn cancel_running() {
        if let Some(Running(request)) = &*running() {
            // SAFETY: `cancel` takes nothing and gives nothing back.
            let () = unsafe { msg_send![&**request, cancel] };
        }
    }

    pub(super) fn is_effectively_blank(rgba: &[u8]) -> bool {
        let (pixels, _) = rgba.as_chunks::<4>();
        let Some(first) = pixels.first() else {
            return true;
        };
        let inked = |pixel: &[u8; 4]| pixel.iter().zip(first).any(|(a, b)| a.abs_diff(*b) > 14);
        // Every 31st pixel finds most ink at once, but misses a narrow column.
        !pixels.iter().step_by(31).any(inked) && !pixels.iter().any(inked)
    }

    /// A page's picture, the page's size, and the picture's size in points.
    type Drawn = (prev_pdf::engine::Bitmap, prev_pdf::geometry::Size, f32, f32);

    /// Draws the page for [`read`]; `None` for one without a size.
    pub(super) fn draw(display: &dyn PageDisplay) -> Result<Option<Drawn>, String> {
        let size = display.size();
        if !(size.width.is_finite()
            && size.height.is_finite()
            && size.width > 1.0
            && size.height > 1.0)
        {
            return Ok(None);
        }
        let mut scale = TARGET_SCALE;
        let max_side = size.width.max(size.height);
        if max_side * scale > MAX_SIDE_PX {
            scale = (MAX_SIDE_PX / max_side).min(scale);
        }
        let area = f64::from(size.width) * f64::from(size.height);
        if area * f64::from(scale) * f64::from(scale) > MAX_AREA_PX {
            scale = ((MAX_AREA_PX / area).sqrt() as f32).min(scale);
        }
        let mut scale = scale.max(1.0 / max_side.max(1.0));
        let (mut pw, mut ph) = page_pixels(size, scale);
        while u64::from(pw) * u64::from(ph) > MAX_AREA_PX as u64 && scale > 0.01 {
            scale *= 0.995;
            (pw, ph) = page_pixels(size, scale);
        }
        let bitmap = display
            .render(
                scale,
                PixelRect {
                    x: 0,
                    y: 0,
                    width: pw,
                    height: ph,
                },
            )
            .map_err(|err| err.to_string())?;
        let width = bitmap.width as f32 / scale;
        let height = bitmap.height as f32 / scale;
        Ok(Some((bitmap, size, width, height)))
    }

    pub(super) fn read(drawn: Option<Drawn>) -> Result<TextLayout, String> {
        drawn.map_or_else(
            || Ok(TextLayout::default()),
            |(bitmap, size, width, height)| recognize(bitmap, size, width, height),
        )
    }

    pub(super) fn recognize(
        bitmap: prev_pdf::engine::Bitmap,
        size: prev_pdf::geometry::Size,
        width: f32,
        height: f32,
    ) -> Result<TextLayout, String> {
        if bitmap.width == 0 || bitmap.height == 0 || is_effectively_blank(&bitmap.pixels) {
            return Ok(TextLayout::default());
        }
        let expected_len = (bitmap.width as usize)
            .checked_mul(bitmap.height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or("Image dimensions too large")?;
        if bitmap.pixels.len() < expected_len {
            return Err("Rendered bitmap shorter than expected".to_owned());
        }

        // SAFETY: CoreFoundation & CoreGraphics objects are wrapped in RAII
        // drop guards; `CFDataCreate` copies the pixel buffer so the CGImage
        // stays valid for the duration of the Vision request.
        let cg_image = unsafe {
            let cf_data = Owned(CFDataCreate(
                ptr::null(),
                bitmap.pixels.as_ptr(),
                expected_len as isize,
            ));
            if cf_data.0.is_null() {
                return Err("Could not allocate CFData for Vision OCR".to_owned());
            }
            let provider = Owned(CGDataProviderCreateWithCFData(cf_data.0));
            if provider.0.is_null() {
                return Err("Could not allocate CGDataProvider for Vision OCR".to_owned());
            }
            let space = Owned(CGColorSpaceCreateDeviceRGB());
            if space.0.is_null() {
                return Err("Could not create RGB color space for Vision OCR".to_owned());
            }
            let image = Owned(CGImageCreate(
                bitmap.width as usize,
                bitmap.height as usize,
                8,
                32,
                bitmap.width as usize * 4,
                space.0,
                CG_IMAGE_ALPHA_LAST | CG_BITMAP_BYTE_ORDER_32_BIG,
                provider.0,
                ptr::null(),
                false,
                CG_RENDERING_INTENT_DEFAULT,
            ));
            if image.0.is_null() {
                return Err("Could not create CGImage for Vision OCR".to_owned());
            }
            image
        };

        // The CGImage owns its copy. Release the original before Vision can wait.
        drop(bitmap);
        let map_pt = |pt: NSPoint| -> Point {
            Point::new(
                ((pt.x as f32) * width).clamp(0.0, size.width),
                ((1.0 - pt.y as f32) * height).clamp(0.0, size.height),
            )
        };

        let pause = std::time::Duration::from_secs(2);
        super::with_second_try(pause, || read_words(&cg_image, map_pt))
    }

    fn read_words(
        cg_image: &Owned<CGImage>,
        map_pt: impl Fn(NSPoint) -> Point,
    ) -> Result<TextLayout, String> {
        autoreleasepool(|_| {
            let req_cls = AnyClass::get(c"VNRecognizeTextRequest")
                .ok_or_else(|| "Vision framework unavailable".to_owned())?;
            let handler_cls = AnyClass::get(c"VNImageRequestHandler")
                .ok_or_else(|| "VNImageRequestHandler unavailable".to_owned())?;

            // SAFETY: Standard Vision Objective-C lifecycle inside an autoreleasepool.
            unsafe {
                let req_alloc: Allocated<AnyObject> = msg_send![req_cls, alloc];
                let req: Option<Retained<AnyObject>> = msg_send![req_alloc, init];
                let req =
                    req.ok_or_else(|| "Could not initialize VNRecognizeTextRequest".to_owned())?;

                let _: () = msg_send![&*req, setRecognitionLevel: VN_RECOGNITION_LEVEL_ACCURATE];
                let _: () = msg_send![&*req, setUsesLanguageCorrection: Bool::YES];
                let supports_auto_lang: Bool =
                    msg_send![&*req, respondsToSelector: sel!(setAutomaticallyDetectsLanguage:)];
                if supports_auto_lang.as_bool() {
                    let _: () = msg_send![&*req, setAutomaticallyDetectsLanguage: Bool::YES];
                }
                let _: () = msg_send![&*req, setMinimumTextHeight: 0.005_f32];

                let options = NSDictionary::<NSString, AnyObject>::new();
                let handler_alloc: Allocated<AnyObject> = msg_send![handler_cls, alloc];
                let handler: Option<Retained<AnyObject>> = msg_send![
                    handler_alloc,
                    initWithCGImage: cg_image.0,
                    options: &*options
                ];
                let handler = handler
                    .ok_or_else(|| "Could not initialize VNImageRequestHandler".to_owned())?;

                let req_ref: &AnyObject = &req;
                let requests: Retained<NSArray<AnyObject>> = NSArray::from_slice(&[req_ref]);
                let mut err: *mut NSError = ptr::null_mut();
                // Held until the words are out of Apple's hands.
                let _turn = super::my_turn().map_err(|error| error.to_string())?;
                *running() = Some(Running(req.clone()));
                let ok: Bool = msg_send![&*handler, performRequests: &*requests, error: &mut err];
                *running() = None;
                if !ok.as_bool() {
                    let msg = NonNull::new(err)
                        .map(|ptr| ptr.as_ref().localizedDescription().to_string())
                        .unwrap_or_else(|| "Vision text recognition failed".to_owned());
                    return Err(msg);
                }

                let results: Option<Retained<NSArray<AnyObject>>> = msg_send![&*req, results];
                let Some(results) = results else {
                    return Ok(TextLayout::default());
                };

                let mut lines = Vec::with_capacity(results.len());
                for obs in results.iter() {
                    let candidates: Option<Retained<NSArray<AnyObject>>> =
                        msg_send![&*obs, topCandidates: 1usize];
                    let Some(candidates) = candidates else {
                        continue;
                    };
                    let Some(candidate) = candidates.firstObject() else {
                        continue;
                    };
                    let ns_text: Option<Retained<NSString>> = msg_send![&*candidate, string];
                    let Some(ns_text) = ns_text else {
                        continue;
                    };
                    let text_str = ns_text.to_string();
                    if text_str.trim().is_empty() {
                        continue;
                    }

                    // Line fallback quad from the observation's own four corners.
                    let obs_quad = rect_observation_quad(&obs, &map_pt);
                    let chars = build_line_chars(&candidate, &text_str, obs_quad, &map_pt);
                    if let Some(bounds) = chars
                        .iter()
                        .map(|ch| ch.quad.bounds())
                        .reduce(|a, b| a.union(&b))
                    {
                        lines.push(TextLine { bounds, chars });
                    }
                }

                let mut layout = TextLayout { lines };
                layout.normalize_reading_order();
                Ok(layout)
            }
        })
    }

    unsafe fn rect_observation_quad(obs: &AnyObject, map_pt: &impl Fn(NSPoint) -> Point) -> Quad {
        // SAFETY: `VNRectangleObservation` (and its subclass `VNRecognizedTextObservation`)
        // exposes `topLeft`, `topRight`, `bottomLeft`, `bottomRight` as `CGPoint` / `NSPoint`.
        unsafe {
            let ul: NSPoint = msg_send![obs, topLeft];
            let ur: NSPoint = msg_send![obs, topRight];
            let ll: NSPoint = msg_send![obs, bottomLeft];
            let lr: NSPoint = msg_send![obs, bottomRight];
            Quad {
                ul: map_pt(ul),
                ur: map_pt(ur),
                ll: map_pt(ll),
                lr: map_pt(lr),
            }
        }
    }

    fn lerp(a: Point, b: Point, t: f32) -> Point {
        Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
    }

    /// The part of a line from `t0` to `t1` along it, whichever way it runs.
    pub(super) fn share_of(quad: Quad, t0: f32, t1: f32) -> Quad {
        Quad {
            ul: lerp(quad.ul, quad.ur, t0),
            ur: lerp(quad.ul, quad.ur, t1),
            ll: lerp(quad.ll, quad.lr, t0),
            lr: lerp(quad.ll, quad.lr, t1),
        }
    }

    fn subdivide_quad(quad: Quad, text: &str, out: &mut Vec<TextChar>) {
        let count = text.chars().count();
        if count == 0 {
            return;
        }
        let inv = 1.0 / count as f32;
        for (i, ch) in text.chars().enumerate() {
            let t0 = i as f32 * inv;
            let t1 = (i + 1) as f32 * inv;
            out.push(TextChar {
                character: ch,
                quad: share_of(quad, t0, t1),
            });
        }
    }

    /// Queries Vision's `boundingBoxForRange:error:` for each contiguous word
    /// run in UTF-16 coordinates and subdivides each word quad evenly across
    /// its characters, interpolating spaces cleanly between neighboring words.
    unsafe fn build_line_chars(
        candidate: &AnyObject,
        line: &str,
        fallback_quad: Quad,
        map_pt: &impl Fn(NSPoint) -> Point,
    ) -> Vec<TextChar> {
        // Split into alternating whitespace / non-whitespace runs with exact UTF-16 ranges.
        struct Run<'a> {
            slice: &'a str,
            is_space: bool,
            utf16_start: usize,
            utf16_len: usize,
            quad: Option<Quad>,
        }
        let letters: Vec<(usize, char)> = line.char_indices().collect();
        let mut utf16_start = 0;
        let mut runs: Vec<Run<'_>> = letters
            .chunk_by(|(_, a), (_, b)| a.is_whitespace() == b.is_whitespace())
            .map(|run| {
                let (last, ch) = run[run.len() - 1];
                let slice = &line[run[0].0..last + ch.len_utf8()];
                let utf16_len = slice.encode_utf16().count();
                utf16_start += utf16_len;
                Run {
                    slice,
                    is_space: ch.is_whitespace(),
                    utf16_start: utf16_start - utf16_len,
                    utf16_len,
                    quad: None,
                }
            })
            .collect();

        // Fetch exact word quads from Vision.
        for run in &mut runs {
            if run.is_space || run.utf16_len == 0 {
                continue;
            }
            let range = NSRange::new(run.utf16_start, run.utf16_len);
            let mut err: *mut NSError = ptr::null_mut();
            // SAFETY: `candidate` is a valid `VNRecognizedText`; `range` is in UTF-16 bounds.
            let box_obs: Option<Retained<AnyObject>> =
                unsafe { msg_send![candidate, boundingBoxForRange: range, error: &mut err] };
            if let Some(box_obs) = box_obs {
                // SAFETY: `boundingBoxForRange:error:` returns a `VNRectangleObservation`.
                run.quad = Some(unsafe { rect_observation_quad(&box_obs, map_pt) });
            }
        }

        let total_chars = line.chars().count().max(1);
        let mut chars = Vec::with_capacity(total_chars);
        let mut seen_chars = 0usize;

        for idx in 0..runs.len() {
            let run_chars = runs[idx].slice.chars().count();
            let share = || {
                let t = |chars| chars as f32 / total_chars as f32;
                share_of(fallback_quad, t(seen_chars), t(seen_chars + run_chars))
            };
            let quad = if let Some(quad) = runs[idx].quad {
                quad
            } else if runs[idx].is_space {
                // Span cleanly between the previous word's right edge and next word's left edge.
                let prev = runs[..idx].iter().rev().find_map(|r| r.quad);
                let next = runs[idx + 1..].iter().find_map(|r| r.quad);
                match (prev, next) {
                    (Some(p), Some(n)) => Quad {
                        ul: p.ur,
                        ur: n.ul,
                        ll: p.lr,
                        lr: n.ll,
                    },
                    _ => share(),
                }
            } else {
                share()
            };
            subdivide_quad(quad, runs[idx].slice, &mut chars);
            seen_chars += run_chars;
        }
        chars
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use prev_pdf::engine::Engine;

    pub(in crate::pdf) fn make_scanned_pdf(text: &str, rotate_deg: i32) -> Vec<u8> {
        // Render bold crisp text onto an opaque white raster image via resvg,
        // then embed ONLY the raster image inside a PDF page (zero embedded text!).
        let svg_xml = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="600" height="240" viewBox="0 0 600 240">
                <rect width="600" height="240" fill="#FFFFFF"/>
                <text x="40" y="130" font-family="Helvetica Neue" font-size="44" font-weight="bold" fill="#111111">{text}</text>
            </svg>"##
        );
        let svg = prev_image::svg::Svg::parse_generated(svg_xml.as_bytes()).expect("parse svg");
        let frame = svg.render(2.0).expect("render svg");
        let bitmap = prev_pdf::engine::Bitmap {
            width: frame.width,
            height: frame.height,
            pixels: frame.pixels,
        };
        let pdf_bytes =
            prev_pdf::image_page_document(&bitmap, prev_pdf::geometry::Size::new(600.0, 240.0))
                .expect("wrap image as pdf");
        if rotate_deg == 0 {
            return pdf_bytes;
        }
        // Apply page rotation via MuPDF engine to test rotated scanned PDFs.
        let mut doc = prev_pdf::mupdf_engine::MupdfEngine
            .open_bytes(&pdf_bytes)
            .unwrap();
        let steps = (rotate_deg.rem_euclid(360)) / 90;
        if steps > 0 {
            doc.rotate_page(0, steps).unwrap();
        }
        doc.copy_whole().unwrap()
    }

    #[test]
    fn a_refused_picture_gets_one_second_try() {
        for (refusals, wanted) in [(0, Some(1)), (1, Some(2)), (2, None)] {
            let mut tries = 0;
            let read = with_second_try(std::time::Duration::ZERO, || {
                tries += 1;
                if tries > refusals {
                    Ok(tries)
                } else {
                    Err("error 1".into())
                }
            });
            assert_eq!(read.ok(), wanted);
            assert_eq!(tries, (refusals + 1).min(2));
        }
    }

    #[test]
    fn vision_ocr_reads_and_locates_text_across_all_rotations() {
        let engine = prev_pdf::mupdf_engine::MupdfEngine;
        for rot in [0, 90, 180, 270] {
            let pdf_bytes = make_scanned_pdf("Photosynthesis Exam", rot);
            let doc = engine.open_bytes(&pdf_bytes).expect("open scanned pdf");
            let display = doc.display(0).expect("page display");
            // Native PDF text must be completely empty (pure raster scan).
            assert!(display.text().unwrap().is_empty(), "rot={rot}");

            let ocr = recognize_page(&*display).expect("vision ocr");
            assert!(
                !ocr.is_empty(),
                "expected Vision OCR to recognize text at rot={rot}"
            );
            let all_text = ocr
                .select_all()
                .map(|sel| ocr.text(sel))
                .unwrap_or_default();
            assert!(
                all_text.to_lowercase().contains("photosynthesis"),
                "rot={rot}, recognized={all_text:?}"
            );
            let matches = ocr.search("exam");
            assert!(
                !matches.is_empty(),
                "expected search match at rot={rot}, recognized={all_text:?}"
            );
            let size = display.size();
            let rect = matches[0].bounds();
            assert!(
                rect.x0 >= 0.0
                    && rect.y0 >= 0.0
                    && rect.x1 <= size.width + 1.0
                    && rect.y1 <= size.height + 1.0,
                "match quad out of page bounds at rot={rot}: {rect:?} vs {size:?}"
            );
        }
    }

    #[test]
    fn ocr_highlight_saves_aligned_quadpoints_without_mutating_scan_on_read() {
        use prev_pdf::annotation::{Annotation, Kind, Rgb, TextMarkup};
        use prev_pdf::engine::Engine;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scanned-notes.pdf");
        let original = make_scanned_pdf("Mitochondria Energy", 0);
        std::fs::write(&path, &original).unwrap();

        let engine = prev_pdf::mupdf_engine::MupdfEngine;
        let mut doc = engine.open(&path).expect("open");
        let display = doc.display(0).expect("display");
        assert!(display.text().unwrap().is_empty());

        let ocr = recognize_page(&*display).expect("vision ocr");
        // Reading & running Live Text must NOT touch the file on disk.
        assert_eq!(std::fs::read(&path).unwrap(), original);

        let hits = ocr.search("Energy");
        assert!(!hits.is_empty(), "expected Energy match");
        let highlight_rect = hits[0].bounds();
        let quads = hits[0].quads.clone();
        let mut annot = Annotation::new(
            "ocr-hl-1",
            Kind::Markup {
                style: TextMarkup::Highlight,
                quads: quads.clone(),
            },
            highlight_rect,
        );
        annot.style.color = Some(Rgb::new(1.0, 0.9, 0.3));
        annot.style.opacity = 0.5;
        doc.add_annotation(0, &annot, None).expect("add highlight");
        let saved = doc.copy_whole().expect("save");
        let reopened = engine.open_bytes(&saved).expect("reopen saved pdf");
        let saved_annots = reopened.annotations(0).expect("read annotations");
        assert_eq!(saved_annots.len(), 1);
        match &saved_annots[0].kind {
            Kind::Markup {
                style: TextMarkup::Highlight,
                quads: saved_quads,
            } => {
                assert!(!saved_quads.is_empty());
                let saved_bounds = saved_quads[0].bounds();
                assert!((saved_bounds.x0 - highlight_rect.x0).abs() < 2.0);
                assert!((saved_bounds.y0 - highlight_rect.y0).abs() < 2.0);
            }
            other => panic!("expected saved highlight markup, got {other:?}"),
        }
    }
}

#[cfg(test)]
mod blank_tests;

#[cfg(test)]
mod ending_tests {
    use super::*;

    /// Holds a turn for `held` while the program ends, and gives how long the
    /// end waited, at most `longest`.
    fn waited(held: Duration, longest: Duration) -> Duration {
        let turns = Turns {
            reading: Mutex::new(()),
            ending: AtomicBool::new(false),
        };
        let stops = std::sync::atomic::AtomicUsize::new(0);
        let (told, started) = std::sync::mpsc::channel();
        std::thread::scope(|threads| {
            let turns = &turns;
            threads.spawn(move || {
                let turn = turns.take().unwrap();
                told.send(()).unwrap();
                std::thread::sleep(held);
                drop(turn);
            });
            started.recv().unwrap();
            let start = Instant::now();
            turns.finish(longest, || {
                stops.fetch_add(1, Ordering::SeqCst);
            });
            let waited = start.elapsed();
            assert!(stops.load(Ordering::SeqCst) > 0, "it was never stopped");
            assert!(turns.take().is_err(), "a reading began while ending");
            waited
        })
    }

    #[test]
    fn ending_waits_for_the_reading_under_way_but_not_for_ever() {
        let ms = Duration::from_millis;
        let short = waited(ms(300), ms(2000));
        assert!(short >= ms(200) && short < ms(1500), "{short:?}");
        let long = waited(ms(1500), ms(400));
        assert!(long >= ms(400) && long < ms(1200), "{long:?}");
    }

    #[test]
    fn ending_with_nothing_read_does_not_wait() {
        let turns = Turns {
            reading: Mutex::new(()),
            ending: AtomicBool::new(false),
        };
        turns.finish(Duration::from_secs(30), || panic!("nothing to stop"));
        assert!(turns.take().is_err());
    }
}

#[cfg(test)]
mod unreadable_tests {
    //! Pages whose printed letters the file does not name.
    use super::*;
    use prev_pdf::geometry::Rect;
    use prev_pdf::text::{TextChar, TextLine};

    fn line(text: &str, x0: f32, y0: f32) -> TextLine {
        let chars: Vec<TextChar> = text
            .chars()
            .enumerate()
            .map(|(i, character)| TextChar {
                character,
                quad: Rect::new(
                    x0 + i as f32 * 6.0,
                    y0,
                    x0 + (i + 1) as f32 * 6.0,
                    y0 + 12.0,
                )
                .into(),
            })
            .collect();
        TextLine {
            bounds: Rect::new(x0, y0, x0 + text.chars().count() as f32 * 6.0, y0 + 12.0),
            chars,
        }
    }

    #[test]
    fn a_few_unreadable_letters_mark_a_page_for_reading() {
        let three = TextLayout {
            lines: vec![line("Name \u{FFFD}\u{FFFD}\u{FFFD}", 0.0, 0.0)],
        };
        assert!(
            !has_unreadable(&three),
            "a stray mark or three is not words"
        );
        let more = TextLayout {
            lines: vec![line(
                "\u{FFFD}\u{FFFD}\u{FFFD}\u{FFFD}\u{FFFD}\u{FFFD}\u{FFFD}",
                0.0,
                0.0,
            )],
        };
        assert!(has_unreadable(&more));
        // Four unnamed symbols in a page of readable words: not worth it.
        let symbols = TextLayout {
            lines: vec![
                line(&"glycogen ".repeat(12), 0.0, 0.0),
                line("\u{FFFD}\u{FFFD}\u{FFFD}\u{FFFD}", 0.0, 20.0),
            ],
        };
        assert!(!has_unreadable(&symbols));
    }

    #[test]
    fn only_words_over_unreadable_letters_are_kept() {
        // The file: a readable handwritten note ("also protein", read by
        // the app that made it) beside printed words it cannot spell out.
        let native = TextLayout {
            lines: vec![
                line(
                    "\u{FFFD}\u{FFFD}\u{FFFD}\u{FFFD} \u{FFFD}\u{FFFD}\u{FFFD}\u{FFFD}\u{FFFD}\u{FFFD}\u{FFFD}",
                    0.0,
                    100.0,
                ),
                line("also protein", 300.0, 100.0),
            ],
        };
        // What reading the picture of the page found: the same row, both
        // the printed words and the handwriting.
        let recognised = TextLayout {
            lines: vec![line(
                "this protein                                      also protein",
                0.0,
                101.0,
            )],
        };
        let patch = unreadable_patch(&native, &recognised);
        let read: Vec<String> = patch
            .lines
            .iter()
            .map(|line| line.chars.iter().map(|ch| ch.character).collect())
            .collect();
        assert_eq!(read, ["this protein"]);
        let hits = patch.search("protein");
        assert_eq!(hits.len(), 1, "the handwritten one is the file's own");
        assert!(hits[0].bounds().x1 < 100.0);
    }

    #[test]
    fn a_page_the_file_spells_out_needs_no_patch() {
        let native = TextLayout {
            lines: vec![line("glycogen synthase", 0.0, 0.0)],
        };
        let recognised = native.clone();
        assert!(unreadable_patch(&native, &recognised).is_empty());
    }
}

#[cfg(test)]
#[test]
fn a_word_keeps_its_width_on_a_line_that_runs_up_the_page() {
    use prev_pdf::geometry::{Point, Quad};
    let line = Quad {
        ul: Point::new(100., 700.),
        ur: Point::new(100., 500.),
        ll: Point::new(112., 700.),
        lr: Point::new(112., 500.),
    };
    let word = macos::share_of(line, 0.25, 0.5).bounds();
    assert_eq!(
        (word.x0, word.x1, word.y0, word.y1),
        (100., 112., 600., 650.)
    );
}
