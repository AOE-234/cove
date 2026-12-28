//! ImageIO supplies full-resolution HEIC, AVIF and camera RAW images, and
//! quick previews of phone photos. The full-resolution decode always
//! keeps source RGB. Display copies can use the main monitor's profile.
//! The thumbnail transform turns previews upright. Full images are turned
//! once here, before any edit, in the same way as other still photos.

#![allow(
    unsafe_code,
    reason = "Calls macOS ImageIO, CoreGraphics, and ColorSync C APIs for hardware photo decode and colour matching"
)]

use std::ffi::{c_int, c_long, c_void};
use std::sync::Arc;
use std::time::Duration;

use crate::ImageFormat;
use crate::decode::{DecodeError, Decoded, Frame};
use image::metadata::Orientation;

type CFTypeRef = *const c_void;
type CFIndex = c_long;

#[repr(C)]
#[derive(Clone, Copy)]
struct CGRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

const CF_NUMBER_SINT64: CFIndex = 4;
const CF_NUMBER_FLOAT64: CFIndex = 6;
const CF_STRING_UTF8: u32 = 0x08000100;
const CF_NUMBER_INT: CFIndex = 9;
const CG_COLOR_SPACE_MODEL_RGB: c_int = 1;
const CG_IMAGE_STATUS_COMPLETE: c_int = 0;
/// Premultiplied alpha last, default (big-endian) byte order: R, G, B, A.
const CG_IMAGE_ALPHA_PREMULTIPLIED_LAST: u32 = 1;
const CG_BLEND_MODE_COPY: c_int = 17;
const CG_INTERPOLATION_NONE: c_int = 1;
const CG_RENDERING_INTENT_DEFAULT: c_int = 0;

/// Core Foundation's description of an allocator: here one that frees
/// nothing itself and only keeps a photo's bytes alive while it lives.
#[repr(C)]
struct CFAllocatorContext {
    version: CFIndex,
    info: *mut c_void,
    retain: Option<unsafe extern "C" fn(*const c_void) -> *const c_void>,
    release: Option<unsafe extern "C" fn(*const c_void)>,
    copy_description: Option<unsafe extern "C" fn(*const c_void) -> CFTypeRef>,
    allocate: Option<unsafe extern "C" fn(CFIndex, usize, *mut c_void) -> *mut c_void>,
    reallocate:
        Option<unsafe extern "C" fn(*mut c_void, CFIndex, usize, *mut c_void) -> *mut c_void>,
    deallocate: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    preferred_size: Option<unsafe extern "C" fn(CFIndex, usize, *mut c_void) -> CFIndex>,
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFBooleanTrue: CFTypeRef;
    static kCFBooleanFalse: CFTypeRef;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    fn CFDataCreateMutable(allocator: CFTypeRef, capacity: CFIndex) -> CFTypeRef;
    fn CFStringCreateWithCString(
        allocator: CFTypeRef,
        text: *const std::ffi::c_char,
        encoding: u32,
    ) -> CFTypeRef;
    fn CFRelease(object: CFTypeRef);
    fn CFAllocatorCreate(allocator: CFTypeRef, context: *mut CFAllocatorContext) -> CFTypeRef;
    fn CFDataCreateWithBytesNoCopy(
        allocator: CFTypeRef,
        bytes: *const u8,
        length: CFIndex,
        bytes_deallocator: CFTypeRef,
    ) -> CFTypeRef;
    fn CFDataGetLength(data: CFTypeRef) -> CFIndex;
    fn CFDataGetBytePtr(data: CFTypeRef) -> *const u8;
    fn CFNumberCreate(allocator: CFTypeRef, kind: CFIndex, value: *const c_void) -> CFTypeRef;
    fn CFNumberGetValue(number: CFTypeRef, kind: CFIndex, value: *mut c_void) -> bool;
    fn CFDictionaryCreate(
        allocator: CFTypeRef,
        keys: *const CFTypeRef,
        values: *const CFTypeRef,
        count: CFIndex,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> CFTypeRef;
    fn CFDictionaryGetValue(dictionary: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
}

#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
    static kUTTypeRawImage: CFTypeRef;
    fn UTTypeConformsTo(kind: CFTypeRef, parent: CFTypeRef) -> u8;
}

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    static kCGImageSourceCreateThumbnailFromImageAlways: CFTypeRef;
    static kCGImageSourceCreateThumbnailWithTransform: CFTypeRef;
    static kCGImageSourceThumbnailMaxPixelSize: CFTypeRef;
    static kCGImageSourceShouldCacheImmediately: CFTypeRef;
    static kCGImageSourceShouldCache: CFTypeRef;
    static kCGImagePropertyPixelWidth: CFTypeRef;
    static kCGImagePropertyPixelHeight: CFTypeRef;
    static kCGImagePropertyOrientation: CFTypeRef;
    static kCGImageDestinationLossyCompressionQuality: CFTypeRef;
    fn CGImageDestinationCreateWithData(
        data: CFTypeRef,
        kind: CFTypeRef,
        count: usize,
        options: CFTypeRef,
    ) -> CFTypeRef;
    fn CGImageSourceCopyMetadataAtIndex(
        source: CFTypeRef,
        index: usize,
        options: CFTypeRef,
    ) -> CFTypeRef;
    fn CGImageMetadataCopyTagWithPath(
        metadata: CFTypeRef,
        parent: CFTypeRef,
        path: CFTypeRef,
    ) -> CFTypeRef;
    fn CGImageMetadataCreateMutableCopy(metadata: CFTypeRef) -> CFTypeRef;
    fn CGImageMetadataRemoveTagWithPath(
        metadata: CFTypeRef,
        parent: CFTypeRef,
        path: CFTypeRef,
    ) -> bool;
    fn CGImageDestinationAddImageAndMetadata(
        destination: CFTypeRef,
        image: CFTypeRef,
        metadata: CFTypeRef,
        options: CFTypeRef,
    );
    fn CGImageDestinationFinalize(destination: CFTypeRef) -> bool;
    fn CGImageSourceCreateWithData(data: CFTypeRef, options: CFTypeRef) -> CFTypeRef;
    fn CGImageSourceGetType(source: CFTypeRef) -> CFTypeRef;
    fn CGImageSourceGetStatusAtIndex(source: CFTypeRef, index: usize) -> c_int;
    fn CGImageSourceCreateImageAtIndex(
        source: CFTypeRef,
        index: usize,
        options: CFTypeRef,
    ) -> CFTypeRef;
    fn CGImageSourceGetStatus(source: CFTypeRef) -> c_int;
    fn CGImageSourceGetCount(source: CFTypeRef) -> usize;
    fn CGImageSourceGetPrimaryImageIndex(source: CFTypeRef) -> usize;
    fn CGImageSourceCopyPropertiesAtIndex(
        source: CFTypeRef,
        index: usize,
        options: CFTypeRef,
    ) -> CFTypeRef;
    fn CGImageSourceCreateThumbnailAtIndex(
        source: CFTypeRef,
        index: usize,
        options: CFTypeRef,
    ) -> CFTypeRef;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGMainDisplayID() -> u32;
    static kCGColorSpaceSRGB: CFTypeRef;
    fn CGDisplayCopyColorSpace(display: u32) -> CFTypeRef;
    fn CGColorSpaceCreateWithName(name: CFTypeRef) -> CFTypeRef;
    fn CGColorSpaceIsWideGamutRGB(space: CFTypeRef) -> bool;
    fn CGColorSpaceCreateWithICCData(data: CFTypeRef) -> CFTypeRef;
    fn CGDataProviderCreateWithData(
        info: *mut c_void,
        data: *const c_void,
        size: usize,
        release: Option<unsafe extern "C" fn(*mut c_void, *const c_void, usize)>,
    ) -> CFTypeRef;
    fn CGImageCreate(
        width: usize,
        height: usize,
        bits: usize,
        pixel_bits: usize,
        row: usize,
        space: CFTypeRef,
        info: u32,
        provider: CFTypeRef,
        decode: *const f64,
        interpolate: bool,
        intent: c_int,
    ) -> CFTypeRef;
    fn CGDisplayCopyDisplayMode(display: u32) -> CFTypeRef;
    fn CGDisplayModeGetPixelWidth(mode: CFTypeRef) -> usize;
    fn CGDisplayModeGetPixelHeight(mode: CFTypeRef) -> usize;
    fn CGImageRetain(image: CFTypeRef) -> CFTypeRef;
    fn CGImageGetAlphaInfo(image: CFTypeRef) -> u32;
    fn CGImageGetWidth(image: CFTypeRef) -> usize;
    fn CGImageGetHeight(image: CFTypeRef) -> usize;
    fn CGImageGetColorSpace(image: CFTypeRef) -> CFTypeRef;
    fn CGColorSpaceCopyICCData(space: CFTypeRef) -> CFTypeRef;
    fn CGColorSpaceGetModel(space: CFTypeRef) -> c_int;
    fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits_per_component: usize,
        bytes_per_row: usize,
        space: CFTypeRef,
        bitmap_info: u32,
    ) -> CFTypeRef;
    fn CGContextSetBlendMode(context: CFTypeRef, mode: c_int);
    fn CGContextSetInterpolationQuality(context: CFTypeRef, quality: c_int);
    fn CGContextDrawImage(context: CFTypeRef, rect: CGRect, image: CFTypeRef);
}

/// Releases a Core Foundation object when dropped.
struct Owned(CFTypeRef);

impl Owned {
    fn new(object: CFTypeRef) -> Option<Self> {
        if object.is_null() {
            None
        } else {
            Some(Self(object))
        }
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: `self.0` is a non-null object this code created or copied.
        unsafe { CFRelease(self.0) }
    }
}

/// The formats that also get a quick preview while the full photo loads.
pub fn handles(format: ImageFormat) -> bool {
    matches!(
        format,
        ImageFormat::Heif | ImageFormat::Avif | ImageFormat::Jpeg
    )
}

/// A copy of a photo, for showing.
#[derive(Debug, Clone)]
pub struct Copy {
    /// The copy, turned upright, RGBA with straight alpha.
    pub frame: Frame,
    /// The whole photo's size, upright, as ImageIO reads it.
    pub size: (u32, u32),
}

/// An image source and the index of its primary image.
struct Source {
    source: Owned,
    index: usize,
}

/// Gives back the share of a photo's bytes an allocator held.
unsafe extern "C" fn let_go(info: *const c_void) {
    // SAFETY: `info` is the share `Arc::into_raw` made in `held`, given
    // back once, when Core Foundation frees the allocator.
    unsafe { drop(Arc::from_raw(info.cast::<Vec<u8>>())) }
}

/// Frees nothing: the bytes belong to the share the allocator holds.
unsafe extern "C" fn keep(_: *mut c_void, _: *mut c_void) {}

/// Allocates nothing: this allocator is only ever asked to free.
unsafe extern "C" fn none(_: CFIndex, _: usize, _: *mut c_void) -> *mut c_void {
    std::ptr::null_mut()
}

/// The photo's bytes as Core Foundation data, without copying them: the
/// data holds a share of `bytes` for as long as it, or anything in ImageIO
/// that keeps it, lives, so they cannot be freed under it.
fn held(bytes: &Arc<Vec<u8>>) -> Option<Owned> {
    let length = CFIndex::try_from(bytes.len()).ok()?;
    let mut context = CFAllocatorContext {
        version: 0,
        info: Arc::into_raw(Arc::clone(bytes)).cast_mut().cast(),
        retain: None,
        release: Some(let_go),
        copy_description: None,
        allocate: Some(none),
        reallocate: None,
        deallocate: Some(keep),
        preferred_size: None,
    };
    // SAFETY: the context is copied by the call; from here the allocator
    // owns the share in `info` and gives it back through `let_go`.
    let Some(allocator) =
        Owned::new(unsafe { CFAllocatorCreate(std::ptr::null(), &raw mut context) })
    else {
        // SAFETY: no allocator took the share, so it is given back here.
        unsafe { let_go(context.info) };
        return None;
    };
    // SAFETY: the bytes stay put while the allocator's share lives, and the
    // data retains the allocator until it is freed itself.
    Owned::new(unsafe {
        CFDataCreateWithBytesNoCopy(std::ptr::null(), bytes.as_ptr(), length, allocator.0)
    })
}

fn open(bytes: &Arc<Vec<u8>>) -> Option<Source> {
    let data = held(bytes)?;
    // SAFETY: the key and kCFBooleanFalse are framework constants.
    let options = Owned::new(unsafe {
        let keys = [kCGImageSourceShouldCache];
        let values = [kCFBooleanFalse];
        CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            keys.len() as CFIndex,
            &raw const kCFTypeDictionaryKeyCallBacks,
            &raw const kCFTypeDictionaryValueCallBacks,
        )
    })?;
    // SAFETY: `data` is a valid CFData, which the source retains; it is
    // told not to keep the decoded photo, only the copy asked for.
    let source = Owned::new(unsafe { CGImageSourceCreateWithData(data.0, options.0) })?;
    // SAFETY: `source` is a valid image source. ImageIO traps when asked
    // for the primary image of a source that read nothing, so the count
    // and status come first.
    unsafe {
        if CGImageSourceGetStatus(source.0) != CG_IMAGE_STATUS_COMPLETE
            || CGImageSourceGetCount(source.0) == 0
        {
            return None;
        }
    }
    // SAFETY: as above, now with at least one image.
    let (count, index) = unsafe {
        (
            CGImageSourceGetCount(source.0),
            CGImageSourceGetPrimaryImageIndex(source.0),
        )
    };
    (index < count).then(|| Source { source, index })
}

fn number(dictionary: CFTypeRef, key: CFTypeRef) -> Option<i64> {
    // SAFETY: both are valid; the value is borrowed from the dictionary.
    let value = unsafe { CFDictionaryGetValue(dictionary, key) };
    if value.is_null() {
        return None;
    }
    let mut out: i64 = 0;
    // SAFETY: `value` is a CFNumber, read into an i64 of the asked kind.
    unsafe { CFNumberGetValue(value, CF_NUMBER_SINT64, (&raw mut out).cast()) }.then_some(out)
}

/// Read just the header to decide whether a separate preview is worthwhile.
pub fn pixel_count(bytes: &Arc<Vec<u8>>) -> Option<u64> {
    let (width, height, _) = properties(&open(bytes)?)?;
    Some(u64::from(width) * u64::from(height))
}

/// Stored dimensions, followed by the orientation of the primary image.
fn properties(source: &Source) -> Option<(u32, u32, u8)> {
    // SAFETY: `source` is valid and `index` one of its images.
    let properties = Owned::new(unsafe {
        CGImageSourceCopyPropertiesAtIndex(source.source.0, source.index, std::ptr::null())
    })?;
    // SAFETY: the keys are ImageIO's own constants.
    let (width, height, orientation) = unsafe {
        (
            number(properties.0, kCGImagePropertyPixelWidth)?,
            number(properties.0, kCGImagePropertyPixelHeight)?,
            number(properties.0, kCGImagePropertyOrientation).unwrap_or(1),
        )
    };
    let (width, height) = (u32::try_from(width).ok()?, u32::try_from(height).ok()?);
    if width == 0 || height == 0 {
        return None;
    }
    let orientation = u8::try_from(orientation)
        .ok()
        .filter(|n| (1..=8).contains(n))
        .unwrap_or(1);
    Some((width, height, orientation))
}

fn check_size(width: u32, height: u32) -> crate::decode::Result<()> {
    crate::decode::check_image_size(width, height, 0)
}

fn is_raw(source: &Source) -> bool {
    // SAFETY: ImageIO borrows the type identifier from the live source.
    unsafe {
        let kind = CGImageSourceGetType(source.source.0);
        !kind.is_null() && UTTypeConformsTo(kind, kUTTypeRawImage) != 0
    }
}

/// Ask for the primary image itself, never its embedded JPEG or a scaled
/// thumbnail. A collection is a single still.
fn primary(source: &Source) -> Option<Owned> {
    // SAFETY: open checked the index and the source outlives this call.
    Owned::new(unsafe {
        CGImageSourceCreateImageAtIndex(source.source.0, source.index, std::ptr::null())
    })
}

/// Share one file buffer with the preview running on a different thread.
pub(crate) fn decode(bytes: &Arc<Vec<u8>>, format: ImageFormat) -> crate::decode::Result<Decoded> {
    let invalid = || {
        DecodeError::Invalid(format!(
            "ImageIO could not read the full {} image",
            format.name()
        ))
    };
    // ImageIO also recognizes unrelated formats. A renamed file in the
    // folder browser must not bypass the supported photo formats.
    if format != ImageFormat::Raw && bytes.get(4..12) == Some(b"ftypcrx ") {
        return Err(DecodeError::Unsupported(ImageFormat::Raw));
    }
    if format != ImageFormat::Raw && bytes.get(4..8) != Some(b"ftyp") {
        return Err(invalid());
    }
    let source = open(bytes).ok_or_else(invalid)?;
    // RAW extensions can also name ordinary TIFFs or unsupported cameras
    // whose only readable image is the small preview.
    if format == ImageFormat::Raw && !is_raw(&source) {
        return Err(DecodeError::Unsupported(format));
    }
    decode_index(&source, &invalid)
}

/// ImageIO follows the individual page dimensions, orientation and colour
/// profile. Hand pages to the PDF writer one at a time.
pub fn tiff_pages(
    bytes: Vec<u8>,
    mut add: impl FnMut(Frame) -> Result<(), String>,
) -> Result<usize, String> {
    let invalid = || DecodeError::Invalid("TIFF".into());
    let mut source = open(&Arc::new(bytes)).ok_or_else(|| invalid().to_string())?;
    // SAFETY: open retained the image source through the loop.
    let count = unsafe { CGImageSourceGetCount(source.source.0) };
    for index in 0..count {
        source.index = index;
        let decoded = decode_index(&source, &invalid).map_err(|e| e.to_string())?;
        let frame = decoded
            .frames
            .into_iter()
            .next()
            .ok_or_else(|| invalid().to_string())?;
        let frame = decoded
            .display_profile
            .and_then(|p| p.to_srgb(&frame))
            .unwrap_or(frame);
        add(frame)?;
    }
    Ok(count)
}

/// The first page of a TIFF our own reader cannot read, or not rightly.
pub(crate) fn first_tiff_page(bytes: &[u8]) -> Option<Decoded> {
    let mut source = open(&Arc::new(bytes.to_vec()))?;
    source.index = 0;
    decode_index(&source, &|| DecodeError::Invalid("TIFF".into())).ok()
}

fn decode_index(
    source: &Source,
    invalid: &dyn Fn() -> DecodeError,
) -> crate::decode::Result<Decoded> {
    let (width, height, orientation) = properties(source).ok_or_else(invalid)?;
    check_size(width, height)?;
    let image = primary(source).ok_or_else(invalid)?;
    // SAFETY: the image is retained and has not been transformed.
    if unsafe { (CGImageGetWidth(image.0), CGImageGetHeight(image.0)) }
        != (width as usize, height as usize)
    {
        return Err(invalid());
    }
    let frame = draw(&image, Colours::Own).ok_or_else(invalid)?;
    // SAFETY: check the requested image after drawing triggers lazy decoding.
    if unsafe { CGImageSourceGetStatusAtIndex(source.source.0, source.index) }
        != CG_IMAGE_STATUS_COMPLETE
    {
        return Err(invalid());
    }
    let orientation = Orientation::from_exif(orientation).ok_or_else(invalid)?;
    Ok(Decoded {
        frames: vec![crate::decode::upright(frame, orientation)],
        display_profile: DisplayProfile::from_image(&image),
    })
}

/// The RGB space of the full image, including profiles derived from HEIF
/// colour properties. Reading the space does not require drawing it again.
pub(crate) fn profile(bytes: &[u8]) -> Option<Vec<u8>> {
    let source = open(&Arc::new(bytes.to_vec()))?;
    if bytes.get(4..8) != Some(b"ftyp") && !is_raw(&source) {
        return None;
    }
    let (width, height, _) = properties(&source)?;
    check_size(width, height).ok()?;
    let image = primary(&source)?;
    profile_of(&image)
}

fn profile_of(image: &Owned) -> Option<Vec<u8>> {
    // SAFETY: the image owns the borrowed space, and the copied CFData
    // owns its byte range until it has been copied into the result.
    unsafe {
        let space = CGImageGetColorSpace(image.0);
        if space.is_null() || CGColorSpaceGetModel(space) != CG_COLOR_SPACE_MODEL_RGB {
            return None;
        }
        let profile = Owned::new(CGColorSpaceCopyICCData(space))?;
        let len = usize::try_from(CFDataGetLength(profile.0)).ok()?;
        let data = CFDataGetBytePtr(profile.0);
        if data.is_null() || len == 0 {
            return None;
        }
        Some(std::slice::from_raw_parts(data, len).to_vec())
    }
}

/// The editor and writer keep source RGB. Only a wide-gamut photo needs
/// separate pixels for the untagged Metal surface. See
/// docs/decisions/0004-image-colour-and-zero-copy-imageio.md.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayProfile(Arc<Vec<u8>>);

impl DisplayProfile {
    pub(crate) fn from_icc(icc: Vec<u8>) -> Option<Self> {
        let icc = Arc::new(icc);
        let data = held(&icc)?;
        // SAFETY: data and its backing bytes outlive the colour space.
        let space = Owned::new(unsafe { CGColorSpaceCreateWithICCData(data.0) })?;
        unsafe { CGColorSpaceIsWideGamutRGB(space.0) }.then_some(Self(icc))
    }

    fn from_image(image: &Owned) -> Option<Self> {
        // SAFETY: the image owns the borrowed space.
        let space = unsafe { CGImageGetColorSpace(image.0) };
        if space.is_null() || !unsafe { CGColorSpaceIsWideGamutRGB(space) } {
            return None;
        }
        Some(Self(Arc::new(profile_of(image)?)))
    }

    pub fn convert(&self, frame: &Frame) -> Option<Frame> {
        self.drawn(frame, Colours::Display)
    }

    /// Packed opaque RGB, for the screen tiles of a photo's markup page.
    pub fn convert_rgb(&self, rgb: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
        let pixels = rgb.as_chunks::<3>().0.iter();
        let frame = Frame {
            width,
            height,
            pixels: pixels.flat_map(|&[r, g, b]| [r, g, b, 255]).collect(),
            delay: Duration::ZERO,
        };
        let shown = self.convert(&frame)?.pixels;
        Some(
            shown
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|&[r, g, b, _]| [r, g, b])
                .collect(),
        )
    }

    /// The same colours as sRGB numbers, for formats Macs read only as sRGB.
    pub(crate) fn to_srgb(&self, frame: &Frame) -> Option<Frame> {
        self.drawn(frame, Colours::Srgb)
    }

    /// Matching colours is the slow part of showing an iPhone photo, and
    /// each pixel stands alone, so bands of rows go to several cores.
    fn drawn(&self, frame: &Frame, colours: Colours) -> Option<Frame> {
        let row = frame.width as usize * 4;
        if row == 0 || row * frame.height as usize != frame.pixels.len() {
            return None;
        }
        let mut pixels = vec![0; frame.pixels.len()];
        let rows = (frame.height as usize).div_ceil(crate::threads_for(pixels.len() / 4));
        let bands = frame.pixels.chunks(rows * row);
        let matched = std::thread::scope(|scope| {
            let jobs: Vec<_> = bands
                .zip(pixels.chunks_mut(rows * row))
                .map(|(from, to)| {
                    scope.spawn(move || {
                        let data = held(&self.0)?;
                        // SAFETY: the ICC data lives through colour space creation.
                        let space = Owned::new(unsafe { CGColorSpaceCreateWithICCData(data.0) })?;
                        let size = (frame.width as usize, from.len() / row);
                        with_image(from, size, space.0, |image| draw_into(image, colours, to))
                    })
                })
                .collect();
            jobs.into_iter()
                .all(|job| job.join().is_ok_and(|done| done.is_some()))
        });
        matched.then_some(Frame {
            width: frame.width,
            height: frame.height,
            pixels,
            delay: Duration::ZERO,
        })
    }
}

/// Keep the provider's borrowed RGBA bytes alive through the synchronous operation.
fn with_image<T>(
    pixels: &[u8],
    (w, h): (usize, usize),
    space: CFTypeRef,
    use_image: impl FnOnce(&Owned) -> Option<T>,
) -> Option<T> {
    let row = w.checked_mul(4)?;
    if row.checked_mul(h)? != pixels.len() || w == 0 || h == 0 {
        return None;
    }
    // SAFETY: the provider borrows exactly h rows of immutable straight
    // RGBA (alpha last). The synchronous draw finishes and all providers
    // and images are dropped before the borrowed frame leaves scope.
    unsafe {
        let provider = Owned::new(CGDataProviderCreateWithData(
            std::ptr::null_mut(),
            pixels.as_ptr().cast(),
            pixels.len(),
            None,
        ))?;
        let image = Owned::new(CGImageCreate(
            w,
            h,
            8,
            32,
            row,
            space,
            3,
            provider.0,
            std::ptr::null(),
            false,
            CG_RENDERING_INTENT_DEFAULT,
        ))?;
        use_image(&image)
    }
}

/// Whether macOS finds a place in the notes of any of a photo's pictures.
pub(crate) fn names_a_place(bytes: &Arc<Vec<u8>>) -> Option<bool> {
    use std::ptr::null;
    let source = open(bytes)?.source;
    // SAFETY: the source, the notes and the path outlive every call, and
    // each index is below the source's count.
    unsafe {
        for index in 0..CGImageSourceGetCount(source.0) {
            let Some(notes) = Owned::new(CGImageSourceCopyMetadataAtIndex(source.0, index, null()))
            else {
                continue;
            };
            for path in [c"exif:GPSLatitude", c"exif:GPSLongitude"] {
                let path = CFStringCreateWithCString(null(), path.as_ptr(), CF_STRING_UTF8);
                let path = Owned::new(path)?;
                if Owned::new(CGImageMetadataCopyTagWithPath(notes.0, null(), path.0)).is_some() {
                    return Some(true);
                }
            }
        }
    }
    Some(false)
}

/// Save upright pixels in their source RGB space, or in sRGB for a gray or
/// CMYK original, which was decoded to sRGB. ImageIO writes the new
/// dimensions and orientation, while camera and XMP tags follow the photo.
pub fn encode_heic(
    frame: &Frame,
    original: Option<Vec<u8>>,
) -> Result<Vec<u8>, crate::encode::EncodeError> {
    heic_bytes(frame, original)
        .ok_or_else(|| crate::encode::EncodeError("ImageIO could not write this HEIC photo".into()))
}

fn heic_bytes(frame: &Frame, original: Option<Vec<u8>>) -> Option<Vec<u8>> {
    use std::ptr::null;
    // SAFETY: all created objects are held through finalization. The source
    // image owns its borrowed RGB space. The destination owns no file path.
    unsafe {
        let string = |text: &std::ffi::CStr| {
            Owned::new(CFStringCreateWithCString(
                null(),
                text.as_ptr(),
                CF_STRING_UTF8,
            ))
        };
        let source_image;
        let srgb;
        let mut tags = None;
        let mut space = null();
        if let Some(bytes) = original {
            let source = open(&Arc::new(bytes))?;
            // Never silently replace a collection with its first picture.
            if CGImageSourceGetCount(source.source.0) != 1 {
                return None;
            }
            source_image = primary(&source)?;
            if let Some(metadata) = Owned::new(CGImageSourceCopyMetadataAtIndex(
                source.source.0,
                source.index,
                null(),
            )) {
                let copy = Owned::new(CGImageMetadataCreateMutableCopy(metadata.0))?;
                for path in [
                    c"xmp:Thumbnails",
                    c"tiff:Orientation",
                    c"tiff:ImageWidth",
                    c"tiff:ImageLength",
                    c"exif:PixelXDimension",
                    c"exif:PixelYDimension",
                ] {
                    CGImageMetadataRemoveTagWithPath(copy.0, null(), string(path)?.0);
                }
                tags = Some(copy);
            }
            space = CGImageGetColorSpace(source_image.0);
        }
        if space.is_null() || CGColorSpaceGetModel(space) != CG_COLOR_SPACE_MODEL_RGB {
            srgb = Owned::new(CGColorSpaceCreateWithName(kCGColorSpaceSRGB))?;
            space = srgb.0;
        }
        let size = (frame.width as usize, frame.height as usize);
        with_image(&frame.pixels, size, space, |image| {
            let data = Owned::new(CFDataCreateMutable(null(), 0))?;
            let destination = Owned::new(CGImageDestinationCreateWithData(
                data.0,
                string(c"public.heic")?.0,
                1,
                null(),
            ))?;
            let quality = 0.96f64;
            let quality = Owned::new(CFNumberCreate(
                null(),
                CF_NUMBER_FLOAT64,
                (&raw const quality).cast(),
            ))?;
            let options = Owned::new(CFDictionaryCreate(
                null(),
                &raw const kCGImageDestinationLossyCompressionQuality,
                &quality.0,
                1,
                &raw const kCFTypeDictionaryKeyCallBacks,
                &raw const kCFTypeDictionaryValueCallBacks,
            ))?;
            CGImageDestinationAddImageAndMetadata(
                destination.0,
                image.0,
                tags.as_ref().map_or(null(), |t| t.0),
                options.0,
            );
            if !CGImageDestinationFinalize(destination.0) {
                return None;
            }
            let len = usize::try_from(CFDataGetLength(data.0)).ok()?;
            let ptr = CFDataGetBytePtr(data.0);
            if ptr.is_null() || len == 0 {
                return None;
            }
            Some(std::slice::from_raw_parts(ptr, len).to_vec())
        })
    }
}

/// Which colour numbers `draw` writes.
#[derive(Clone, Copy)]
enum Colours {
    Own,
    /// The main monitor's, for a wide-gamut image on the untagged surface.
    Display,
    Srgb,
}

/// A copy of the photo in `bytes` (a file's contents, read once by the
/// caller so that prev's own decoder can be given the very same bytes),
/// upright, whose longer side is `longest(size)` pixels at most, where
/// `size` is the whole photo's upright size; `None` when ImageIO cannot
/// make one.
pub fn copy(bytes: &Arc<Vec<u8>>, longest: impl FnOnce((u32, u32)) -> u32) -> Option<Copy> {
    scaled_copy(bytes, longest, Colours::Own)
}

/// A fitted copy for display only. Never feed this back into the editor.
pub fn display_copy(bytes: &Arc<Vec<u8>>, longest: impl FnOnce((u32, u32)) -> u32) -> Option<Copy> {
    scaled_copy(bytes, longest, Colours::Display)
}

fn scaled_copy(
    bytes: &Arc<Vec<u8>>,
    longest: impl FnOnce((u32, u32)) -> u32,
    colours: Colours,
) -> Option<Copy> {
    let source = open(bytes)?;
    let (width, height, orientation) = properties(&source)?;
    let size = if orientation >= 5 {
        (height, width)
    } else {
        (width, height)
    };
    // macOS unpacks these whole, however small the copy is.
    if crate::xmp::is_heif(bytes) {
        check_size(width, height).ok()?;
    }
    let longest = longest(size).clamp(1, size.0.max(size.1));
    let side = c_int::try_from(longest).ok()?;
    // SAFETY: a CFNumber from an int on the stack, copied by the call.
    let side = Owned::new(unsafe {
        CFNumberCreate(std::ptr::null(), CF_NUMBER_INT, (&raw const side).cast())
    })?;
    // SAFETY: the keys and kCFBooleanTrue are framework constants; the
    // dictionary retains what it holds.
    let options = Owned::new(unsafe {
        let keys = [
            kCGImageSourceCreateThumbnailFromImageAlways,
            kCGImageSourceCreateThumbnailWithTransform,
            kCGImageSourceShouldCacheImmediately,
            kCGImageSourceThumbnailMaxPixelSize,
        ];
        let values = [kCFBooleanTrue, kCFBooleanTrue, kCFBooleanTrue, side.0];
        CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            keys.len() as CFIndex,
            &raw const kCFTypeDictionaryKeyCallBacks,
            &raw const kCFTypeDictionaryValueCallBacks,
        )
    })?;
    // SAFETY: `source`, its index and `options` are valid.
    let image = Owned::new(unsafe {
        CGImageSourceCreateThumbnailAtIndex(source.source.0, source.index, options.0)
    })?;
    let wide = match colours {
        Colours::Display => DisplayProfile::from_image(&image),
        _ => None,
    };
    let frame = match wide {
        // Drawing in the photo's own colours is a copy. Matching them to
        // the display is what takes long, and `convert` shares it out.
        Some(profile) => profile.convert(&draw(&image, Colours::Own)?)?,
        None => draw(&image, colours)?,
    };
    Some(Copy { frame, size })
}

/// The main display's size in pixels (3456 × 2234 on a 16-inch MacBook
/// Pro at its default setting), the most a window there can show.
pub fn main_display_pixels() -> Option<(u32, u32)> {
    // SAFETY: the mode is copied, so released by `Owned`.
    let mode = Owned::new(unsafe { CGDisplayCopyDisplayMode(CGMainDisplayID()) })?;
    // SAFETY: `mode` is a valid display mode.
    let (width, height) = unsafe {
        (
            CGDisplayModeGetPixelWidth(mode.0),
            CGDisplayModeGetPixelHeight(mode.0),
        )
    };
    Some((u32::try_from(width).ok()?, u32::try_from(height).ok()?))
        .filter(|(w, h)| *w > 0 && *h > 0)
}

/// Copy a borrowed Quick Look thumbnail while its representation is alive.
///
/// # Safety
/// The caller must supply a valid CGImageRef or null.
pub unsafe fn copy_thumbnail(image: *const c_void, bounds: (u32, u32)) -> Option<Frame> {
    if image.is_null() {
        return None;
    }
    // SAFETY: the caller keeps the image alive. Balance the retain with Owned's release.
    let image = Owned::new(unsafe { CGImageRetain(image) })?;
    let size = unsafe { (CGImageGetWidth(image.0), CGImageGetHeight(image.0)) };
    if size.0 > bounds.0 as usize || size.1 > bounds.1 as usize {
        return None;
    }
    draw(&image, Colours::Display)
}

fn draw(image: &Owned, colours: Colours) -> Option<Frame> {
    // SAFETY: `image` is a valid CGImage.
    let (width, height) = unsafe { (CGImageGetWidth(image.0), CGImageGetHeight(image.0)) };
    let (width, height) = (u32::try_from(width).ok()?, u32::try_from(height).ok()?);
    check_size(width, height).ok()?;
    let mut pixels = vec![0; width as usize * height as usize * 4];
    draw_into(image, colours, &mut pixels)?;
    Some(Frame {
        width,
        height,
        pixels,
        delay: Duration::ZERO,
    })
}

/// Draws `image` unscaled as rows of straight RGBA, in sRGB if gray or CMYK.
fn draw_into(image: &Owned, colours: Colours, pixels: &mut [u8]) -> Option<()> {
    // SAFETY: `image` is a valid CGImage; the colour space is borrowed.
    let (width, height, space) = unsafe {
        (
            CGImageGetWidth(image.0),
            CGImageGetHeight(image.0),
            CGImageGetColorSpace(image.0),
        )
    };
    if width == 0 || height == 0 || space.is_null() {
        return None;
    }
    let row = width.checked_mul(4)?;
    if row.checked_mul(height)? != pixels.len() {
        return None;
    }
    // SAFETY: the source space is live. Keep the destination space until
    // after the bitmap context is released.
    let destination = unsafe {
        let rgb = CGColorSpaceGetModel(space) == CG_COLOR_SPACE_MODEL_RGB;
        match colours {
            Colours::Display if CGColorSpaceIsWideGamutRGB(space) => {
                Owned::new(CGDisplayCopyColorSpace(CGMainDisplayID()))
            }
            Colours::Own | Colours::Display if rgb => None,
            _ => Some(Owned::new(CGColorSpaceCreateWithName(kCGColorSpaceSRGB))?),
        }
    };
    let space = destination.as_ref().map_or(space, |d| d.0);
    // SAFETY: `pixels` holds `height` rows of `row` bytes and outlives the
    // context, which draws into it.
    let context = Owned::new(unsafe {
        CGBitmapContextCreate(
            pixels.as_mut_ptr().cast(),
            width,
            height,
            8,
            row,
            space,
            CG_IMAGE_ALPHA_PREMULTIPLIED_LAST,
        )
    })?;
    // SAFETY: the context and image are valid; the copy blend mode writes
    // image at its own size, matching colours only for the display copy.
    unsafe {
        CGContextSetBlendMode(context.0, CG_BLEND_MODE_COPY);
        CGContextSetInterpolationQuality(context.0, CG_INTERPOLATION_NONE);
        CGContextDrawImage(
            context.0,
            CGRect {
                x: 0.0,
                y: 0.0,
                width: width as f64,
                height: height as f64,
            },
            image.0,
        );
    }
    drop(context);
    // SAFETY: the retained image still owns its pixel format. None,
    // NoneSkipLast and NoneSkipFirst all draw completely opaque.
    if !matches!(unsafe { CGImageGetAlphaInfo(image.0) }, 0 | 5 | 6) {
        crate::unpremultiply(pixels);
    }
    Some(())
}

/// The average colour of each cell of a `cells` × `cells` grid over an
/// RGBA image, from every `step`th pixel each way: a small picture of the
/// image, for checking that two decodes show the same thing the same way
/// up.
#[cfg(test)]
fn grid(pixels: &[u8], width: u32, height: u32, cells: u32, step: u32) -> Vec<[f32; 3]> {
    let (width, height) = (width.max(1), height.max(1));
    let step = step.max(1);
    let mut sums = vec![([0f64; 3], 0u32); (cells * cells) as usize];
    let mut y = step / 2;
    while y < height {
        let cell_y = (y * cells / height).min(cells - 1);
        let mut x = step / 2;
        while x < width {
            let cell_x = (x * cells / width).min(cells - 1);
            let at = ((y * width + x) * 4) as usize;
            if let Some(pixel) = pixels.get(at..at + 3) {
                let cell = &mut sums[(cell_y * cells + cell_x) as usize];
                for (sum, value) in cell.0.iter_mut().zip(pixel) {
                    *sum += f64::from(*value);
                }
                cell.1 += 1;
            }
            x += step;
        }
        y += step;
    }
    sums.into_iter()
        .map(|(sum, count)| {
            let count = f64::from(count.max(1));
            [
                (sum[0] / count) as f32,
                (sum[1] / count) as f32,
                (sum[2] / count) as f32,
            ]
        })
        .collect()
}

/// The mean difference between two grids, per channel, 0 to 255.
#[cfg(test)]
fn grid_difference(a: &[[f32; 3]], b: &[[f32; 3]]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return f32::INFINITY;
    }
    let total: f32 = a
        .iter()
        .zip(b)
        .flat_map(|(a, b)| a.iter().zip(b).map(|(a, b)| (a - b).abs()))
        .sum();
    total / (a.len() * 3) as f32
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "Only disposable test files")]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn native_photo_budget_and_mislabeled_files_are_checked() {
        assert_eq!(check_size(16_384, 16_384), Err(DecodeError::TooLarge(None)));
        for format in [ImageFormat::Raw, ImageFormat::Heif, ImageFormat::Avif] {
            assert!(crate::decode::decode(b"broken", format).is_err());
        }
        let mut bytes = std::io::Cursor::new(Vec::new());
        photo(80, 40, false)
            .write_to(&mut bytes, image::ImageFormat::Tiff)
            .unwrap();
        for format in [ImageFormat::Raw, ImageFormat::Heif, ImageFormat::Avif] {
            assert!(crate::decode::decode(bytes.get_ref(), format).is_err());
        }
    }

    /// A photo's colours are matched in bands of rows on several cores, and
    /// must come out as when the whole photo is drawn at once.
    #[test]
    fn bands_match_colours_as_one_drawing_does() {
        let icc = std::fs::read("/System/Library/ColorSync/Profiles/Display P3.icc").unwrap();
        let (width, height) = (1301, 907);
        let pixels = (0..width * height)
            .flat_map(|i: u32| {
                let (x, y) = (i % width, i / width);
                let alpha = if x % 97 == 0 {
                    60 + (y % 190) as u8
                } else {
                    255
                };
                [(x * 7) as u8, (y * 5) as u8, (x ^ y) as u8, alpha]
            })
            .collect();
        let photo = Frame {
            width,
            height,
            pixels,
            delay: Duration::ZERO,
        };
        let profile = DisplayProfile::from_icc(icc).unwrap();
        for colours in [Colours::Display, Colours::Srgb] {
            let mut whole = vec![0; photo.pixels.len()];
            let data = held(&profile.0).unwrap();
            // SAFETY: the ICC data lives through the drawing.
            let space = Owned::new(unsafe { CGColorSpaceCreateWithICCData(data.0) }).unwrap();
            with_image(&photo.pixels, (1301, 907), space.0, |image| {
                draw_into(image, colours, &mut whole)
            })
            .unwrap();
            assert!(profile.drawn(&photo, colours).unwrap().pixels == whole);
        }
        // Display P3 (204, 102, 51) is sRGB (219, 94, 32), as macOS's own
        // `sips -m` has it.
        let orange = Frame {
            width: 1200,
            height: 1000,
            pixels: [204, 102, 51, 255].repeat(1_200_000),
            delay: Duration::ZERO,
        };
        let srgb = profile.to_srgb(&orange).unwrap();
        assert!(srgb.pixels.as_chunks::<4>().0.iter().all(|p| {
            p.iter()
                .zip([219, 94, 32, 255])
                .all(|(a, b): (&u8, u8)| a.abs_diff(b) <= 1)
        }));
    }

    #[test]
    fn heic_container_rotation_is_applied_once_before_editing() {
        // The same asymmetric fixture used by the app's two-scale reader tests.
        let bytes = include_bytes!(
            "../../prev-app/tests/common/place_tests/reading_bar_tests/ui_invariants/documents/west.heic"
        );
        let decoded = crate::decode::decode(bytes, ImageFormat::Heif).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (96, 144));
        // An external system conversion, then the regular PNG reader. The
        // thumbnail path uses different chroma interpolation at sharp edges.
        let dir = folder("orientation");
        let input = dir.0.join("west.heic");
        let output = dir.0.join("west.png");
        std::fs::write(&input, bytes).unwrap();
        assert!(run(
            "/usr/bin/sips",
            &[
                "-s".as_ref(),
                "format".as_ref(),
                "png".as_ref(),
                input.as_os_str(),
                "--out".as_ref(),
                output.as_os_str(),
            ]
        ));
        let expected = crate::decode::decode_file(&output, ImageFormat::Png).unwrap();
        assert_eq!(decoded, expected);
        let full = &decoded.frames[0];
        let preview = copy(&Arc::new(bytes.to_vec()), |_| 144).unwrap();
        let cells = |f: &Frame| grid(&f.pixels, f.width, f.height, 8, 1);
        assert!(grid_difference(&cells(full), &cells(&preview.frame)) < 2.0);
    }

    #[test]
    fn full_size_display_p3_photos_keep_pixels_and_profiles_after_edits() {
        use crate::edit::{EditStack, Operation};
        use crate::encode::{SaveFormat, carry_metadata, encode};
        use image::ImageDecoder;
        let dir = folder("full-p3");
        let expected = std::fs::read("/System/Library/ColorSync/Profiles/Display P3.icc").unwrap();
        for (name, kind) in [("heic", ImageFormat::Heif), ("avif", ImageFormat::Avif)] {
            let png = dir.0.join(format!("{name}.png"));
            let path = dir.0.join(format!("wide.{name}"));
            let colors = [[230, 96, 65], [39, 144, 182]];
            image::RgbImage::from_fn(2048, 1024, |x, _| {
                image::Rgb(colors[usize::from(x >= 1024)])
            })
            .save(&png)
            .unwrap();
            if !sips(&png, name, &path) {
                // The public build machines run macOS 15, whose sips cannot
                // write AVIF. Every other Mac must encode both formats.
                assert!(
                    name == "avif" && std::env::var_os("CI").is_some(),
                    "encode {name}"
                );
                eprintln!("Display P3 {name} check skipped: this sips cannot write {name}");
                continue;
            }
            let original = std::fs::read(&path).unwrap();
            let decoded = crate::decode::decode_file(&path, kind).unwrap();
            assert_eq!((decoded.width(), decoded.height()), (2048, 1024));
            assert!(!decoded.is_animated());
            let original_frame = &decoded.frames[0];
            for (x, color) in [512, 1536].into_iter().zip(colors) {
                let offset = (512 * 2048 + x) * 4;
                let pixel = &original_frame.pixels[offset..offset + 4];
                assert_eq!(pixel[3], 255);
                for (value, want) in pixel.iter().zip(color) {
                    assert!(
                        value.abs_diff(want) < 6,
                        "{name} {pixel:?} expected {color:?}"
                    );
                }
            }
            let mut edits = EditStack::default();
            edits.push(Operation::Rotate(1));
            let edited = edits.apply(original_frame);
            assert_eq!((edited.width, edited.height), (1024, 2048));
            for format in [
                SaveFormat::Png,
                SaveFormat::WebP,
                SaveFormat::Tiff,
                SaveFormat::Jpeg { quality: 98 },
            ] {
                let target = dir.0.join(format!("edited-{name}.{}", format.extension()));
                let bytes = carry_metadata(&original, encode(&edited, format).unwrap());
                std::fs::write(&target, bytes).unwrap();
                let mut decoder = image::ImageReader::open(&target)
                    .unwrap()
                    .into_decoder()
                    .unwrap();
                assert_eq!(decoder.dimensions(), (1024, 2048));
                assert_eq!(decoder.orientation().unwrap(), Orientation::NoTransforms);
                assert_eq!(
                    decoder.icc_profile().unwrap().as_deref(),
                    Some(expected.as_slice()),
                    "{name} to {format:?}"
                );
                let reopened = image::DynamicImage::from_decoder(decoder)
                    .unwrap()
                    .into_rgba8();
                if matches!(format, SaveFormat::Jpeg { .. }) {
                    for y in [512, 1536] {
                        let i = (y * 1024 + 512) * 4;
                        assert!(
                            reopened.as_raw()[i..i + 4]
                                .iter()
                                .zip(&edited.pixels[i..i + 4])
                                .all(|(a, b)| a.abs_diff(*b) < 6)
                        );
                    }
                } else {
                    assert!(reopened.as_raw() == &edited.pixels, "{name} to {format:?}");
                }
            }
            assert_eq!(original, std::fs::read(path).unwrap());
        }
    }

    #[test]
    fn develops_full_size_bayer_dng_without_a_preview() {
        use exif::{Context, Field, In, Tag, Value, experimental::Writer};
        // A tiny uncompressed camera negative. There is no JPEG or thumbnail
        // to substitute for the sensor data. The right half is brighter.
        let (w, h) = (512u32, 384u32);
        let samples: Vec<u8> = (0..w * h)
            .flat_map(|i| (if i % w < w / 2 { 4000u16 } else { 32000u16 }).to_le_bytes())
            .collect();
        let fields = [
            (254, Value::Long(vec![0])),
            (256, Value::Long(vec![w])),
            (257, Value::Long(vec![h])),
            (258, Value::Short(vec![16])),
            (259, Value::Short(vec![1])),
            (262, Value::Short(vec![32803])),
            (271, Value::Ascii(vec![b"Cove".to_vec()])),
            (272, Value::Ascii(vec![b"Test camera".to_vec()])),
            (274, Value::Short(vec![6])),
            (277, Value::Short(vec![1])),
            (278, Value::Long(vec![h])),
            (284, Value::Short(vec![1])),
            (33421, Value::Short(vec![2, 2])),
            (33422, Value::Byte(vec![0, 1, 1, 2])),
            (50706, Value::Byte(vec![1, 4, 0, 0])),
            (50707, Value::Byte(vec![1, 1, 0, 0])),
            (50708, Value::Ascii(vec![b"Cove Test camera".to_vec()])),
            (50717, Value::Long(vec![65535])),
            (
                50721,
                Value::SRational([1, 0, 0, 0, 1, 0, 0, 0, 1].map(|n| (n, 1).into()).to_vec()),
            ),
            (50728, Value::Rational(vec![(1, 1).into(); 3])),
            (50778, Value::Short(vec![21])),
        ]
        .map(|(tag, value)| Field {
            tag: Tag(Context::Tiff, tag),
            ifd_num: In::PRIMARY,
            value,
        });
        let strips = [samples.as_slice()];
        let mut writer = Writer::new();
        for field in &fields {
            writer.push_field(field);
        }
        writer.set_strips(&strips, In::PRIMARY);
        let mut bytes = std::io::Cursor::new(Vec::new());
        writer.write(&mut bytes, true).unwrap();
        let bytes = bytes.into_inner();
        let decoded = crate::decode::decode_owned(bytes.clone(), ImageFormat::Raw).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (h, w));
        let pixels = &decoded.frames[0].pixels;
        let green = |y: u32| pixels[((y * h + h / 2) * 4 + 1) as usize];
        assert!(green(3 * w / 4) > green(w / 4).saturating_add(30));

        // A TIFF-based RAW must not copy its sensor tags into an RGB export.
        use crate::encode::{SaveFormat, carry_metadata, encode};
        use image::ImageDecoder;
        let tiff = carry_metadata(
            &bytes,
            encode(&decoded.frames[0], SaveFormat::Tiff).unwrap(),
        );
        let mut reader =
            image::codecs::tiff::TiffDecoder::new(std::io::Cursor::new(&tiff)).unwrap();
        assert_eq!(reader.orientation().unwrap(), Orientation::NoTransforms);
        assert!(reader.icc_profile().unwrap().is_some());
        let fields = exif::Reader::new().read_raw(tiff.clone()).unwrap();
        assert!(
            fields
                .get_field(Tag(Context::Tiff, 50706), In::PRIMARY)
                .is_none()
        );
        assert_eq!(
            crate::decode::decode(&tiff, ImageFormat::Tiff).unwrap(),
            decoded
        );
    }

    /// A test photo: smooth colour fields, saturated corners and edges,
    /// more detail on the left than the right, so a turn shows.
    fn photo(width: u32, height: u32, alpha: bool) -> image::RgbaImage {
        image::RgbaImage::from_fn(width, height, |x, y| {
            let fx = x as f32 / width as f32;
            let fy = y as f32 / height as f32;
            let stripe = if fx < 0.3 && (y / 12) % 2 == 0 {
                60.0
            } else {
                0.0
            };
            let red = (255.0 * (1.0 - fy)).min(255.0 - stripe);
            let green = 255.0 * fx * fy;
            let blue = 255.0 * (1.0 - fx) * fy;
            let a = if alpha {
                (255.0 * (0.2 + 0.8 * fx)) as u8
            } else {
                255
            };
            image::Rgba([red as u8, green as u8, blue as u8, a])
        })
    }

    struct Folder(std::path::PathBuf);
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn folder(name: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("prev-apple-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Folder(dir)
    }

    fn run(program: &str, args: &[&std::ffi::OsStr]) -> bool {
        std::process::Command::new(program)
            .args(args)
            .output()
            .is_ok_and(|output| output.status.success())
    }

    /// Converts `png` with macOS's own `sips`, tagged Display P3 first.
    fn sips(png: &Path, format: &str, out: &Path) -> bool {
        let profile = Path::new("/System/Library/ColorSync/Profiles/Display P3.icc");
        run(
            "/usr/bin/sips",
            &[
                "--embedProfile".as_ref(),
                profile.as_os_str(),
                png.as_os_str(),
            ],
        ) && run(
            "/usr/bin/sips",
            &[
                "-s".as_ref(),
                "format".as_ref(),
                format.as_ref(),
                "-s".as_ref(),
                "formatOptions".as_ref(),
                "95".as_ref(),
                png.as_os_str(),
                "--out".as_ref(),
                out.as_os_str(),
            ],
        )
    }

    /// The photo engine's full-size copy and prev's own decode of `path`
    /// side by side: mean and largest difference per channel, RGBA.
    fn compare(path: &Path, format: ImageFormat) -> (f32, u8) {
        let ours = crate::decode::decode(&std::fs::read(path).unwrap(), format)
            .unwrap()
            .frames
            .remove(0);
        let apple = copy(
            &Arc::new(std::fs::read(path).unwrap()),
            |(width, height)| width.max(height),
        )
        .expect("ImageIO reads it");
        assert_eq!(apple.size, (ours.width, ours.height), "{}", path.display());
        assert_eq!(
            (apple.frame.width, apple.frame.height),
            (ours.width, ours.height),
            "{}",
            path.display()
        );
        let mut total = 0u64;
        let mut largest = 0u8;
        for (a, b) in apple.frame.pixels.iter().zip(&ours.pixels) {
            let difference = a.abs_diff(*b);
            total += u64::from(difference);
            largest = largest.max(difference);
        }
        (total as f32 / ours.pixels.len() as f32, largest)
    }

    /// The copies keep the photo's own colour numbers: a Display P3 photo
    /// comes out as prev's own decoders give it, not converted to sRGB
    /// (which would move saturated colours by tens of levels).
    #[test]
    fn display_p3_photos_keep_their_colour_numbers() {
        let dir = folder("p3");
        let png = dir.0.join("p3.png");
        photo(1200, 900, false).save(&png).unwrap();
        for (format, extension, kind) in [
            ("jpeg", "jpg", ImageFormat::Jpeg),
            ("heic", "heic", ImageFormat::Heif),
        ] {
            let out = dir.0.join(format!("p3.{extension}"));
            if !sips(&png, format, &out) {
                eprintln!("sips could not make a {format}; skipped");
                continue;
            }
            let (mean, largest) = compare(&out, kind);
            eprintln!("{format}: mean difference {mean:.2}, largest {largest}");
            assert!(mean < 1.5, "{format}: mean difference {mean}");
        }
    }

    /// Inserts an EXIF block saying `orientation` after a JPEG's start.
    fn with_orientation(jpeg: &[u8], orientation: u16) -> Vec<u8> {
        let mut tiff = b"MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01".to_vec();
        tiff.extend_from_slice(&orientation.to_be_bytes());
        tiff.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        let mut segment = b"Exif\0\0".to_vec();
        segment.extend_from_slice(&tiff);
        let mut out = jpeg[..2].to_vec();
        out.extend_from_slice(&[0xff, 0xe1]);
        out.extend_from_slice(&((segment.len() + 2) as u16).to_be_bytes());
        out.extend_from_slice(&segment);
        out.extend_from_slice(&jpeg[2..]);
        out
    }

    /// ImageIO reads the photo's own bytes, not a copy, and lets go of its
    /// share of them once the copy is made.
    #[test]
    fn the_photos_bytes_are_shared_and_let_go() {
        let mut jpeg = Vec::new();
        image::DynamicImage::ImageRgba8(photo(300, 200, false))
            .to_rgb8()
            .write_to(
                &mut std::io::Cursor::new(&mut jpeg),
                image::ImageFormat::Jpeg,
            )
            .unwrap();
        let bytes = Arc::new(jpeg);
        let made = copy(&bytes, |(width, height)| width.max(height)).expect("a copy");
        assert_eq!(made.size, (300, 200));
        assert_eq!(Arc::strong_count(&bytes), 1, "ImageIO keeps no share");
    }

    /// Photos turned by their EXIF orientation come out the same size and
    /// the same way up as prev's own decoder turns them.
    #[test]
    fn turned_photos_come_out_the_same_way_up() {
        let dir = folder("turned");
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 95)
            .encode_image(&image::DynamicImage::ImageRgba8(photo(800, 600, false)).to_rgb8())
            .unwrap();
        for orientation in [1, 3, 6, 8] {
            let path = dir.0.join(format!("turned-{orientation}.jpg"));
            std::fs::write(&path, with_orientation(&jpeg, orientation)).unwrap();
            let ours = crate::decode::decode(&std::fs::read(&path).unwrap(), ImageFormat::Jpeg)
                .unwrap()
                .frames
                .remove(0);
            let expected = if orientation >= 5 {
                (600, 800)
            } else {
                (800, 600)
            };
            assert_eq!(
                (ours.width, ours.height),
                expected,
                "prev's own, {orientation}"
            );
            let (mean, _) = compare(&path, ImageFormat::Jpeg);
            assert!(
                mean < 1.5,
                "orientation {orientation}: mean difference {mean}"
            );
            // And a reduced copy, as shown, matches the same way.
            let small = copy(&Arc::new(std::fs::read(&path).unwrap()), |_| 200).unwrap();
            let grid_ours = grid(&ours.pixels, ours.width, ours.height, 8, 1);
            let grid_small = grid(
                &small.frame.pixels,
                small.frame.width,
                small.frame.height,
                8,
                1,
            );
            assert!(
                grid_difference(&grid_ours, &grid_small) < 6.0,
                "{orientation}"
            );
        }
    }

    /// A HEIC with transparency, and one holding several images, made with
    /// libheif's own encoder where it is installed.
    #[test]
    fn transparent_and_multi_image_heics_match() {
        let encoder = Path::new("/opt/homebrew/bin/heif-enc");
        if !encoder.exists() {
            eprintln!("heif-enc is not installed; skipped");
            return;
        }
        let dir = folder("heics");
        let clear = dir.0.join("clear.png");
        photo(640, 480, true).save(&clear).unwrap();
        let other = dir.0.join("other.png");
        image::RgbaImage::from_pixel(320, 200, image::Rgba([10, 200, 30, 255]))
            .save(&other)
            .unwrap();
        let alpha = dir.0.join("alpha.heic");
        let multi = dir.0.join("multi.heic");
        assert!(run(
            encoder.to_str().unwrap(),
            &[
                "-q".as_ref(),
                "95".as_ref(),
                clear.as_os_str(),
                "-o".as_ref(),
                alpha.as_os_str()
            ]
        ));
        assert!(run(
            encoder.to_str().unwrap(),
            &[
                "-q".as_ref(),
                "95".as_ref(),
                clear.as_os_str(),
                other.as_os_str(),
                "-o".as_ref(),
                multi.as_os_str()
            ]
        ));
        for path in [&alpha, &multi] {
            let (mean, largest) = compare(path, ImageFormat::Heif);
            eprintln!(
                "{}: mean difference {mean:.2}, largest {largest}",
                path.display()
            );
            assert!(mean < 2.5, "{}: mean difference {mean}", path.display());
        }
    }

    #[test]
    fn bytes_that_are_no_photo_give_nothing() {
        assert!(copy(&Arc::new(Vec::new()), |_| 100).is_none());
        let bytes = Arc::new(b"not a photo at all".to_vec());
        assert!(copy(&bytes, |_| 100).is_none());
        assert_eq!(Arc::strong_count(&bytes), 1, "let go");
    }
    #[test]
    fn canon_raw_cannot_be_opened_for_heic_overwrite() {
        let bytes = b"\0\0\0\x18ftypcrx \0\0\0\x01";
        assert_eq!(
            crate::decode::decode(bytes, ImageFormat::Heif),
            Err(DecodeError::Unsupported(ImageFormat::Raw))
        );
    }

    mod colour;
}
