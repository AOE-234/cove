//! The photo formats the `image` crate lacks, quick small copies, and
//! colour: libheif reads HEIC and AVIF and writes HEIC, rawler develops
//! camera RAW, and Windows' own reader makes the quick copies. The full
//! photo always keeps its own RGB; only a copy for showing is converted to
//! the main display's profile.

pub(crate) mod raw;
mod tone;

use std::sync::{Arc, Mutex};

use image::RgbaImage;
use image::metadata::Orientation;
use moxcms::{
    CicpColorPrimaries, CicpProfile, ColorProfile, DataColorSpace, Layout, MatrixCoefficients,
    TransferCharacteristics, TransformOptions,
};
use prev_heif::{Colours, Picture};
use prev_windows::picture::{Page, Reader};
use std::time::{Duration, Instant};

use crate::ImageFormat;
use crate::decode::{DecodeError, Decoded, Frame, check_image_size};
use crate::encode::EncodeError;

/// The formats that also get a quick preview while the full photo loads. A
/// HEIC is not one: its reader has to decode the whole photo either way.
pub fn has_quick_copy(format: ImageFormat) -> bool {
    format == ImageFormat::Jpeg
}

/// A copy of a photo, for showing.
#[derive(Debug, Clone)]
pub struct Copy {
    /// The copy, turned upright, RGBA with straight alpha.
    pub frame: Frame,
    /// The whole photo's size, upright.
    pub size: (u32, u32),
}

/// Whether the file is of HEIC's and AVIF's kind. Canon's CR3 is built the
/// same way, but holds camera RAW.
fn is_heif(bytes: &[u8]) -> bool {
    bytes.get(4..8) == Some(b"ftyp") && bytes.get(8..12) != Some(b"crx ")
}

/// Read just the header to decide whether a separate preview is worthwhile.
pub fn pixel_count(bytes: &[u8]) -> Option<u64> {
    let (width, height) = Reader::open(bytes)?.page(0)?.size()?;
    Some(u64::from(width) * u64::from(height))
}

/// HEIC and AVIF.
pub(crate) fn decode(bytes: &[u8], format: ImageFormat) -> crate::decode::Result<Decoded> {
    let invalid = |reason: String| {
        DecodeError::Invalid(format!(
            "the full {} image could not be read ({reason})",
            format.name()
        ))
    };
    // A renamed file in the folder browser must not bypass the format.
    if !is_heif(bytes) {
        return Err(invalid("another kind of file".into()));
    }
    let picture = Picture::open(bytes).map_err(invalid)?;
    let (width, height) = picture.size();
    check_image_size(width, height, 0)?;
    let frame = upright(&picture).map_err(invalid)?;
    Ok(Decoded {
        frames: vec![frame],
        display_profile: icc(&picture).and_then(DisplayProfile::from_icc),
    })
}

/// libheif turns the photo upright itself.
fn upright(picture: &Picture<'_>) -> Result<Frame, String> {
    let pixels = picture.pixels()?;
    Ok(Frame {
        width: pixels.width,
        height: pixels.height,
        pixels: pixels.rgba,
        delay: Duration::ZERO,
    })
}

/// The picture's RGB profile, made from its colour codes when it names
/// those instead. sRGB when it says nothing, as every viewer takes it.
fn icc(picture: &Picture<'_>) -> Option<Vec<u8>> {
    let made = match picture.colours() {
        Colours::Icc(icc) => return (icc.get(16..20) == Some(b"RGB ")).then_some(icc),
        Colours::Codes(primaries, transfer) => coded(primaries, transfer),
        Colours::Untold => ColorProfile::new_srgb(),
    };
    made.encode().ok()
}

fn coded(primaries: u8, transfer: u8) -> ColorProfile {
    let (Ok(primaries), Ok(transfer)) = (
        CicpColorPrimaries::try_from(primaries),
        TransferCharacteristics::try_from(transfer),
    ) else {
        return ColorProfile::new_srgb();
    };
    match (primaries, transfer) {
        (CicpColorPrimaries::Bt709, _) | (CicpColorPrimaries::Unspecified, _) => {
            ColorProfile::new_srgb()
        }
        (CicpColorPrimaries::Smpte432, _) => ColorProfile::new_display_p3(),
        _ => ColorProfile::new_from_cicp(CicpProfile {
            color_primaries: primaries,
            transfer_characteristics: transfer,
            matrix_coefficients: MatrixCoefficients::Identity,
            full_range: true,
        }),
    }
}

/// Every page of a TIFF, turned upright and in sRGB numbers, which is what a
/// PDF takes them for. Handed to its writer one at a time.
pub fn tiff_pages(
    bytes: Vec<u8>,
    mut add: impl FnMut(Frame) -> Result<(), String>,
) -> Result<usize, String> {
    let invalid = || DecodeError::Invalid("TIFF".into()).to_string();
    let reader = Reader::open(&bytes).ok_or_else(invalid)?;
    let count = reader.pages();
    if count == 0 {
        return Err(invalid());
    }
    for index in 0..count {
        let page = reader.page(index).ok_or_else(invalid)?;
        let (width, height) = page.size().ok_or_else(invalid)?;
        check_image_size(width, height, 0).map_err(|error| error.to_string())?;
        let frame = turned(&page, (width, height)).ok_or_else(invalid)?;
        let plain = page
            .profile()
            .and_then(DisplayProfile::from_icc)
            .and_then(|profile| profile.to_srgb(&frame));
        add(plain.unwrap_or(frame))?;
    }
    Ok(count)
}

/// The page's pixels at the stored size asked for, turned upright.
fn turned(page: &Page<'_>, (width, height): (u32, u32)) -> Option<Frame> {
    let photo = RgbaImage::from_raw(width, height, page.rgba((width, height))?)?;
    let orientation = Orientation::from_exif(page.orientation())?;
    Some(crate::decode::upright(whole(photo), orientation))
}

fn whole(photo: RgbaImage) -> Frame {
    Frame {
        width: photo.width(),
        height: photo.height(),
        pixels: photo.into_raw(),
        delay: Duration::ZERO,
    }
}

/// The RGB space of a HEIC, AVIF or developed RAW photo.
pub(crate) fn profile(bytes: &[u8]) -> Option<Vec<u8>> {
    if is_heif(bytes) {
        return icc(&Picture::open(bytes).ok()?);
    }
    raw::is_raw(bytes)
        .then(|| ColorProfile::new_srgb().encode().ok())
        .flatten()
}

/// The editor and writer keep source RGB. Only a wide-gamut photo needs
/// separate pixels for the screen, which carries no colour profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayProfile(Arc<Vec<u8>>);

impl DisplayProfile {
    pub(crate) fn from_icc(icc: Vec<u8>) -> Option<Self> {
        let profile = ColorProfile::new_from_slice(&icc).ok()?;
        (profile.color_space == DataColorSpace::Rgb && is_wide(&profile))
            .then(|| Self(Arc::new(icc)))
    }

    pub fn convert(&self, frame: &Frame) -> Option<Frame> {
        let shown = self.drawn(
            &frame.pixels,
            Layout::Rgba,
            display().as_deref().map(Vec::as_slice),
        )?;
        Some(Frame {
            pixels: shown,
            ..frame_of(frame)
        })
    }

    /// Packed opaque RGB, for the screen tiles of a photo's markup page.
    pub fn convert_rgb(&self, rgb: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
        if rgb.len() != width as usize * height as usize * 3 {
            return None;
        }
        self.drawn(rgb, Layout::Rgb, display().as_deref().map(Vec::as_slice))
    }

    /// The same colours as sRGB numbers, for formats read only as sRGB.
    pub(crate) fn to_srgb(&self, frame: &Frame) -> Option<Frame> {
        Some(Frame {
            pixels: self.drawn(&frame.pixels, Layout::Rgba, None)?,
            ..frame_of(frame)
        })
    }

    /// `pixels` in the colours of the profile given, or of sRGB. Each pixel
    /// stands alone, so a whole photo's are shared among the cores.
    fn drawn(&self, pixels: &[u8], layout: Layout, to: Option<&[u8]>) -> Option<Vec<u8>> {
        let way = self.way(layout, to)?;
        let mut out = vec![0u8; pixels.len()];
        let count = pixels.len() / layout.channels();
        let threads = crate::threads_for(count);
        if threads == 1 {
            way.transform(pixels, &mut out).ok()?;
            return Some(out);
        }
        let band = count.div_ceil(threads) * layout.channels();
        let matched = std::thread::scope(|scope| {
            let jobs: Vec<_> = pixels
                .chunks(band)
                .zip(out.chunks_mut(band))
                .map(|(from, to)| scope.spawn(|| way.transform(from, to).is_ok()))
                .collect();
            jobs.into_iter()
                .all(|job| job.join().is_ok_and(|done| done))
        });
        matched.then_some(out)
    }

    /// The way from this profile to another. Working it out takes longer than
    /// a tile takes to convert, so the last few are kept.
    fn way(&self, layout: Layout, to: Option<&[u8]>) -> Option<Way> {
        type Known = (Arc<Vec<u8>>, Layout, Option<Vec<u8>>, Way);
        static KNOWN: Mutex<Vec<Known>> = Mutex::new(Vec::new());
        let known = || KNOWN.lock().unwrap_or_else(|error| error.into_inner());
        if let Some((.., way)) = known().iter().find(|(from, how, there, _)| {
            *how == layout && there.as_deref() == to && *from == self.0
        }) {
            return Some(way.clone());
        }
        let from = ColorProfile::new_from_slice(&self.0).ok()?;
        let there = to
            .and_then(|icc| ColorProfile::new_from_slice(icc).ok())
            .filter(|profile| profile.color_space == DataColorSpace::Rgb)
            .unwrap_or_else(ColorProfile::new_srgb);
        let way = from
            .create_transform_8bit(layout, &there, layout, TransformOptions::default())
            .ok()?;
        let mut known = known();
        known.truncate(3);
        known.insert(
            0,
            (self.0.clone(), layout, to.map(<[u8]>::to_vec), way.clone()),
        );
        Some(way)
    }
}

type Way = Arc<moxcms::Transform8BitExecutor>;

/// `frame` without its pixels.
fn frame_of(frame: &Frame) -> Frame {
    Frame {
        width: frame.width,
        height: frame.height,
        pixels: Vec::new(),
        delay: Duration::ZERO,
    }
}

/// The main display's profile, looked up once a second at most: a photo asks
/// for each of its tiles, many at a time.
fn display() -> Option<Arc<Vec<u8>>> {
    type Known = Option<(Instant, Option<Arc<Vec<u8>>>)>;
    static KNOWN: Mutex<Known> = Mutex::new(None);
    let mut known = KNOWN.lock().unwrap_or_else(|error| error.into_inner());
    if let Some((when, profile)) = &*known
        && when.elapsed() < Duration::from_secs(1)
    {
        return profile.clone();
    }
    let profile = prev_windows::display::main_profile().map(Arc::new);
    *known = Some((Instant::now(), profile.clone()));
    profile
}

/// Whether the profile holds noticeably more colours than sRGB: its
/// triangle of primaries is over a tenth larger, as Display P3's is.
fn is_wide(profile: &ColorProfile) -> bool {
    let area = |profile: &ColorProfile| {
        let [red, green, blue] = [
            profile.red_colorant,
            profile.green_colorant,
            profile.blue_colorant,
        ]
        .map(|colour| {
            let sum = (colour.x + colour.y + colour.z).max(1e-9);
            (colour.x / sum, colour.y / sum)
        });
        ((green.0 - red.0) * (blue.1 - red.1) - (blue.0 - red.0) * (green.1 - red.1)).abs()
    };
    area(profile) > area(&ColorProfile::new_srgb()) * 1.1
}

/// Save upright pixels in their source RGB space. Camera notes and XMP
/// follow the photo, with the turn already applied taken out.
pub fn encode_heic(frame: &Frame, original: Option<Vec<u8>>) -> Result<Vec<u8>, EncodeError> {
    let failed =
        |reason: &str| EncodeError(format!("this HEIC photo could not be written ({reason})"));
    let (mut profile, mut exif, mut xmp) = (None, None, None);
    if let Some(bytes) = &original {
        let source = Picture::open(bytes).map_err(|reason| failed(&reason))?;
        // Never silently replace a collection with its first picture.
        if source.count() != 1 {
            return Err(failed("the file holds several pictures"));
        }
        profile = icc(&source);
        if profile.is_none() {
            return Err(failed("its colours are not RGB"));
        }
        (exif, xmp) = source.notes();
    }
    let profile = profile.or_else(|| ColorProfile::new_srgb().encode().ok());
    exif = exif.and_then(|exif| crate::tiff_meta::edited_exif(&exif));
    if let Some(exif) = &mut exif {
        crate::exif_edit::set_size(exif, frame.width, frame.height);
    }
    let xmp = xmp.and_then(crate::xmp::for_edited);
    prev_heif::encode(
        (frame.width, frame.height),
        &frame.pixels,
        96,
        profile.as_deref(),
        exif.as_deref(),
        xmp.as_deref(),
    )
    .map_err(|reason| failed(&reason))
}

/// A copy with the file's own colour numbers.
#[cfg(test)]
pub(crate) fn copy(bytes: &[u8], longest: impl FnOnce((u32, u32)) -> u32) -> Option<Copy> {
    scaled_copy(bytes, longest).map(|(copy, _)| copy)
}

/// A copy of the photo in `bytes`, upright, whose longer side is
/// `longest(size)` pixels at most, where `size` is the whole photo's
/// upright size; `None` when no reader can make one. It has the display's
/// colours: never feed it back into the editor.
pub fn display_copy(bytes: &[u8], longest: impl FnOnce((u32, u32)) -> u32) -> Option<Copy> {
    let (copy, profile) = scaled_copy(bytes, longest)?;
    let shown = profile
        .and_then(DisplayProfile::from_icc)
        .and_then(|profile| profile.convert(&copy.frame));
    Some(Copy {
        frame: shown.unwrap_or(copy.frame),
        size: copy.size,
    })
}

fn scaled_copy(
    bytes: &[u8],
    longest: impl FnOnce((u32, u32)) -> u32,
) -> Option<(Copy, Option<Vec<u8>>)> {
    let fit = |(width, height): (u32, u32), longest: u32| {
        let side = width.max(height);
        let longest = longest.clamp(1, side);
        let scaled = |length: u32| {
            let length = u64::from(length) * u64::from(longest) + u64::from(side) / 2;
            u32::try_from(length / u64::from(side)).unwrap_or(1).max(1)
        };
        (scaled(width), scaled(height))
    };
    if is_heif(bytes) {
        let picture = Picture::open(bytes).ok()?;
        let size = picture.size();
        check_image_size(size.0, size.1, 0).ok()?;
        let full = upright(&picture).ok()?;
        let (width, height) = fit(size, longest(size));
        let frame = if (width, height) == size {
            full
        } else {
            let full = RgbaImage::from_raw(full.width, full.height, full.pixels)?;
            whole(image::imageops::thumbnail(&full, width, height))
        };
        return Some((Copy { frame, size }, icc(&picture)));
    }
    let reader = Reader::open(bytes)?;
    let page = reader.page(0)?;
    let stored = page.size()?;
    let size = if page.orientation() >= 5 {
        (stored.1, stored.0)
    } else {
        stored
    };
    let fitted = fit(stored, longest(size));
    check_image_size(fitted.0, fitted.1, 0).ok()?;
    let frame = turned(&page, fitted)?;
    Some((Copy { frame, size }, page.profile()))
}

/// The main display's size in pixels, the most a window there can show.
pub fn main_display_pixels() -> Option<(u32, u32)> {
    prev_windows::display::main_pixels()
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
