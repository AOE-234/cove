//! HEIC and AVIF through libheif, linked in.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::ptr::{null, null_mut};
use std::sync::Once;

const COLORSPACE_RGB: c_int = 1;
const CHROMA_RGB: c_int = 10;
const CHROMA_RGBA: c_int = 11;
const CHANNEL_INTERLEAVED: c_int = 10;
const COMPRESSION_HEVC: c_int = 1;
const GRID: u32 = u32::from_be_bytes(*b"grid");

#[repr(C)]
struct Status {
    code: c_int,
    subcode: c_int,
    message: *const c_char,
}

/// The start of libheif's record; the library allocates and frees it.
#[repr(C)]
struct DecodeOptions {
    version: u8,
    ignore_transformations: u8,
    start_progress: *const c_void,
    on_progress: *const c_void,
    end_progress: *const c_void,
    user_data: *const c_void,
    convert_hdr_to_8bit: u8,
    strict_decoding: u8,
    decoder_id: *const c_char,
    colour_version: u8,
    chroma_downsampling: c_int,
    chroma_upsampling: c_int,
    only_that_chroma_way: u8,
    cancel_decoding: *const c_void,
    colour_extension: *const c_void,
    ignore_sequence_editlist: c_int,
    output_colours: *const c_void,
    num_library_threads: c_int,
    num_codec_threads: c_int,
}

#[repr(C)]
struct Nclx {
    version: u8,
    primaries: c_int,
    transfer: c_int,
}

#[repr(C)]
struct Writer {
    version: c_int,
    write: unsafe extern "C" fn(*mut c_void, *const c_void, usize, *mut c_void) -> Status,
}

unsafe extern "C" {
    fn heif_init(params: *const c_void) -> Status;
    fn heif_context_alloc() -> *mut c_void;
    fn heif_context_free(context: *mut c_void);
    fn heif_context_read_from_memory_without_copy(
        context: *mut c_void,
        data: *const c_void,
        size: usize,
        options: *const c_void,
    ) -> Status;
    fn heif_context_set_max_decoding_threads(context: *mut c_void, count: c_int);
    fn heif_context_get_number_of_top_level_images(context: *mut c_void) -> c_int;
    fn heif_context_get_primary_image_handle(context: *mut c_void, out: *mut *mut c_void)
    -> Status;
    fn heif_image_handle_release(handle: *mut c_void);
    fn heif_image_handle_get_item_id(handle: *const c_void) -> u32;
    fn heif_item_get_item_type(context: *const c_void, id: u32) -> u32;
    fn heif_image_handle_get_width(handle: *const c_void) -> c_int;
    fn heif_image_handle_get_height(handle: *const c_void) -> c_int;
    fn heif_image_handle_is_premultiplied_alpha(handle: *const c_void) -> c_int;
    fn heif_image_handle_get_raw_color_profile_size(handle: *const c_void) -> usize;
    fn heif_image_handle_get_raw_color_profile(handle: *const c_void, out: *mut c_void) -> Status;
    fn heif_image_handle_get_nclx_color_profile(
        handle: *const c_void,
        out: *mut *mut Nclx,
    ) -> Status;
    fn heif_nclx_color_profile_free(profile: *mut Nclx);
    fn heif_image_handle_get_number_of_metadata_blocks(
        handle: *const c_void,
        kind: *const c_char,
    ) -> c_int;
    fn heif_image_handle_get_list_of_metadata_block_IDs(
        handle: *const c_void,
        kind: *const c_char,
        ids: *mut u32,
        count: c_int,
    ) -> c_int;
    fn heif_image_handle_get_metadata_type(handle: *const c_void, id: u32) -> *const c_char;
    fn heif_image_handle_get_metadata_content_type(handle: *const c_void, id: u32)
    -> *const c_char;
    fn heif_image_handle_get_metadata_size(handle: *const c_void, id: u32) -> usize;
    fn heif_image_handle_get_metadata(handle: *const c_void, id: u32, out: *mut c_void) -> Status;
    fn heif_decoding_options_alloc() -> *mut DecodeOptions;
    fn heif_decoding_options_free(options: *mut DecodeOptions);
    fn heif_decode_image(
        handle: *const c_void,
        out: *mut *mut c_void,
        colorspace: c_int,
        chroma: c_int,
        options: *const DecodeOptions,
    ) -> Status;
    fn heif_image_create(
        width: c_int,
        height: c_int,
        colorspace: c_int,
        chroma: c_int,
        out: *mut *mut c_void,
    ) -> Status;
    fn heif_image_add_plane(
        image: *mut c_void,
        channel: c_int,
        width: c_int,
        height: c_int,
        depth: c_int,
    ) -> Status;
    fn heif_image_get_plane(image: *mut c_void, channel: c_int, stride: *mut c_int) -> *mut u8;
    fn heif_image_get_width(image: *const c_void, channel: c_int) -> c_int;
    fn heif_image_get_height(image: *const c_void, channel: c_int) -> c_int;
    fn heif_image_set_raw_color_profile(
        image: *mut c_void,
        kind: *const c_char,
        data: *const c_void,
        size: usize,
    ) -> Status;
    fn heif_image_release(image: *mut c_void);
    fn heif_context_get_encoder_for_format(
        context: *mut c_void,
        format: c_int,
        out: *mut *mut c_void,
    ) -> Status;
    fn heif_encoder_set_lossy_quality(encoder: *mut c_void, quality: c_int) -> Status;
    fn heif_encoder_release(encoder: *mut c_void);
    fn heif_context_encode_image(
        context: *mut c_void,
        image: *const c_void,
        encoder: *mut c_void,
        options: *const c_void,
        out: *mut *mut c_void,
    ) -> Status;
    fn heif_context_add_exif_metadata(
        context: *mut c_void,
        handle: *const c_void,
        data: *const c_void,
        size: c_int,
    ) -> Status;
    fn heif_context_add_XMP_metadata(
        context: *mut c_void,
        handle: *const c_void,
        data: *const c_void,
        size: c_int,
    ) -> Status;
    fn heif_context_write(
        context: *mut c_void,
        writer: *const Writer,
        user_data: *mut c_void,
    ) -> Status;
}

fn check(status: Status) -> Result<(), String> {
    if status.code == 0 {
        return Ok(());
    }
    if status.message.is_null() {
        return Err("libheif gave no reason".into());
    }
    // SAFETY: libheif keeps the message as a zero-ended string of its own.
    Err(unsafe { CStr::from_ptr(status.message) }
        .to_string_lossy()
        .into_owned())
}

/// A libheif object, freed when dropped.
struct Owned(*mut c_void, unsafe extern "C" fn(*mut c_void));

impl Owned {
    fn new(object: *mut c_void, free: unsafe extern "C" fn(*mut c_void)) -> Result<Self, String> {
        if object.is_null() {
            return Err("libheif is out of memory".into());
        }
        Ok(Self(object, free))
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the object came from libheif and is freed once, here.
        unsafe { (self.1)(self.0) }
    }
}

/// How a picture says what its colour numbers mean.
pub enum Colours {
    Icc(Vec<u8>),
    /// The code of its primaries and of its transfer curve (CICP).
    Codes(u8, u8),
    Untold,
}

/// An opened picture. The bytes it reads must outlive it.
pub struct Picture<'a> {
    // Fields drop in this order: the picture before the file holding it.
    handle: Owned,
    context: Owned,
    _bytes: &'a [u8],
}

/// Straight RGBA rows, upright.
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

fn context() -> Result<Owned, String> {
    static READY: Once = Once::new();
    READY.call_once(|| {
        // SAFETY: null asks for the defaults; the codecs are linked in.
        let _ = unsafe { heif_init(null()) };
    });
    // SAFETY: allocates an object of its own.
    Owned::new(unsafe { heif_context_alloc() }, heif_context_free)
}

/// How many threads read one photo. A phone's is a grid of small pictures,
/// read side by side; others, such as those written here, are one picture.
fn threads() -> c_int {
    std::thread::available_parallelism().map_or(4, |count| count.get().min(16) as c_int)
}

impl<'a> Picture<'a> {
    pub fn open(bytes: &'a [u8]) -> Result<Self, String> {
        let context = context()?;
        let mut handle = null_mut();
        // SAFETY: the bytes outlive the context, by the lifetime kept here.
        unsafe {
            heif_context_set_max_decoding_threads(context.0, threads());
            check(heif_context_read_from_memory_without_copy(
                context.0,
                bytes.as_ptr().cast(),
                bytes.len(),
                null(),
            ))?;
            check(heif_context_get_primary_image_handle(
                context.0,
                &raw mut handle,
            ))?;
        }
        Ok(Self {
            handle: Owned::new(handle, heif_image_handle_release)?,
            context,
            _bytes: bytes,
        })
    }

    /// How many pictures the file holds, not counting thumbnails and depth.
    pub fn count(&self) -> usize {
        // SAFETY: the context is open.
        usize::try_from(unsafe { heif_context_get_number_of_top_level_images(self.context.0) })
            .unwrap_or(0)
    }

    /// Width and height once turned upright.
    pub fn size(&self) -> (u32, u32) {
        // SAFETY: the handle is open.
        let (width, height) = unsafe {
            (
                heif_image_handle_get_width(self.handle.0),
                heif_image_handle_get_height(self.handle.0),
            )
        };
        (width.max(0) as u32, height.max(0) as u32)
    }

    pub fn colours(&self) -> Colours {
        // SAFETY: the buffer has the size libheif asks for, and the record
        // it allocates is read once and given back.
        unsafe {
            let size = heif_image_handle_get_raw_color_profile_size(self.handle.0);
            if size > 0 {
                let mut icc = vec![0u8; size];
                let read =
                    heif_image_handle_get_raw_color_profile(self.handle.0, icc.as_mut_ptr().cast());
                if check(read).is_ok() {
                    return Colours::Icc(icc);
                }
            }
            let mut codes: *mut Nclx = null_mut();
            let read = heif_image_handle_get_nclx_color_profile(self.handle.0, &raw mut codes);
            if check(read).is_err() || codes.is_null() {
                return Colours::Untold;
            }
            let told = Colours::Codes((*codes).primaries as u8, (*codes).transfer as u8);
            heif_nclx_color_profile_free(codes);
            told
        }
    }

    pub fn pixels(&self) -> Result<Pixels, String> {
        let mut image = null_mut();
        // SAFETY: the options are libheif's own record, freed after use.
        let image = unsafe {
            let options = heif_decoding_options_alloc();
            if options.is_null() {
                return Err("libheif is out of memory".into());
            }
            (*options).convert_hdr_to_8bit = 1;
            // The parts of a grid already share the cores out among them.
            let id = heif_image_handle_get_item_id(self.handle.0);
            if heif_item_get_item_type(self.context.0, id) != GRID {
                (*options).num_codec_threads = threads();
            }
            let decoded = heif_decode_image(
                self.handle.0,
                &raw mut image,
                COLORSPACE_RGB,
                CHROMA_RGBA,
                options,
            );
            heif_decoding_options_free(options);
            check(decoded)?;
            Owned::new(image, heif_image_release)?
        };
        // SAFETY: the image is ours; its plane has `height` rows `stride`
        // apart, of at least four bytes a pixel, as checked.
        unsafe {
            let width = heif_image_get_width(image.0, CHANNEL_INTERLEAVED).max(0) as usize;
            let height = heif_image_get_height(image.0, CHANNEL_INTERLEAVED).max(0) as usize;
            let mut stride: c_int = 0;
            let plane = heif_image_get_plane(image.0, CHANNEL_INTERLEAVED, &raw mut stride);
            let stride = stride.max(0) as usize;
            if plane.is_null() || width == 0 || height == 0 || stride < width * 4 {
                return Err("libheif returned no picture".into());
            }
            let mut rgba = Vec::with_capacity(width * height * 4);
            for row in 0..height {
                rgba.extend_from_slice(std::slice::from_raw_parts(
                    plane.add(row * stride),
                    width * 4,
                ));
            }
            if heif_image_handle_is_premultiplied_alpha(self.handle.0) != 0 {
                unpremultiply(&mut rgba);
            }
            Ok(Pixels {
                width: width as u32,
                height: height as u32,
                rgba,
            })
        }
    }

    /// The camera's notes (EXIF, from its TIFF header on) and XMP, if any.
    pub fn notes(&self) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
        let (mut exif, mut xmp) = (None, None);
        // SAFETY: the list has room for the count asked for, each buffer
        // the size libheif gives, and the names are zero-ended.
        unsafe {
            let count = heif_image_handle_get_number_of_metadata_blocks(self.handle.0, null());
            let mut ids = vec![0u32; count.max(0) as usize];
            heif_image_handle_get_list_of_metadata_block_IDs(
                self.handle.0,
                null(),
                ids.as_mut_ptr(),
                count.max(0),
            );
            for id in ids {
                let size = heif_image_handle_get_metadata_size(self.handle.0, id);
                let mut data = vec![0u8; size];
                let read =
                    heif_image_handle_get_metadata(self.handle.0, id, data.as_mut_ptr().cast());
                if size == 0 || check(read).is_err() {
                    continue;
                }
                let is = |name: *const c_char, wanted: &CStr| {
                    !name.is_null() && CStr::from_ptr(name) == wanted
                };
                let kind = heif_image_handle_get_metadata_type(self.handle.0, id);
                let content = heif_image_handle_get_metadata_content_type(self.handle.0, id);
                if is(kind, c"Exif") && exif.is_none() {
                    exif = from_header(&data).map(<[u8]>::to_vec);
                } else if is(content, c"application/rdf+xml") && xmp.is_none() {
                    xmp = Some(data);
                }
            }
        }
        (exif, xmp)
    }
}

/// The EXIF from its TIFF header on. The distance to it comes first, but
/// some programs write that wrong or leave it out.
fn from_header(data: &[u8]) -> Option<&[u8]> {
    let mut starts = data.windows(4).take(64);
    let at = starts.position(|start| start == b"II*\0" || start == b"MM\0*")?;
    Some(&data[at..])
}

fn unpremultiply(pixels: &mut [u8]) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = u16::from(pixel[3]);
        if alpha != 0 && alpha != 255 {
            for channel in &mut pixel[..3] {
                *channel = ((u16::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
}

unsafe extern "C" fn append(
    _: *mut c_void,
    data: *const c_void,
    size: usize,
    out: *mut c_void,
) -> Status {
    // SAFETY: libheif hands back the Vec `encode` passed, and `size` bytes.
    unsafe {
        (*out.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(data.cast(), size));
    }
    Status {
        code: 0,
        subcode: 0,
        message: c"".as_ptr(),
    }
}

/// Writes upright RGBA rows as a HEIC of `quality` out of 100, with the
/// colour profile, EXIF (from its TIFF header) and XMP given.
pub fn encode(
    (width, height): (u32, u32),
    rgba: &[u8],
    quality: u8,
    icc: Option<&[u8]>,
    exif: Option<&[u8]>,
    xmp: Option<&[u8]>,
) -> Result<Vec<u8>, String> {
    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 || Some(rgba.len()) != w.checked_mul(h).and_then(|n| n.checked_mul(4)) {
        return Err("the picture does not match its size".into());
    }
    let clear = rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 255);
    let (chroma, samples) = if clear {
        (CHROMA_RGBA, 4)
    } else {
        (CHROMA_RGB, 3)
    };
    let size = |size: usize| c_int::try_from(size).map_err(|error| error.to_string());
    let (cw, ch) = (size(w)?, size(h)?);
    let context = context()?;
    let mut out = Vec::new();
    // SAFETY: every object is checked and freed through Owned. The plane has
    // `h` rows `stride` apart, each with room for the width asked for.
    unsafe {
        let mut encoder = null_mut();
        check(heif_context_get_encoder_for_format(
            context.0,
            COMPRESSION_HEVC,
            &raw mut encoder,
        ))?;
        let encoder = Owned::new(encoder, heif_encoder_release)?;
        check(heif_encoder_set_lossy_quality(
            encoder.0,
            c_int::from(quality.min(100)),
        ))?;
        let mut image = null_mut();
        check(heif_image_create(
            cw,
            ch,
            COLORSPACE_RGB,
            chroma,
            &raw mut image,
        ))?;
        let image = Owned::new(image, heif_image_release)?;
        check(heif_image_add_plane(
            image.0,
            CHANNEL_INTERLEAVED,
            cw,
            ch,
            8,
        ))?;
        let mut stride: c_int = 0;
        let plane = heif_image_get_plane(image.0, CHANNEL_INTERLEAVED, &raw mut stride);
        let stride = stride.max(0) as usize;
        if plane.is_null() || stride < w * samples {
            return Err("libheif is out of memory".into());
        }
        for (row, from) in rgba.chunks_exact(w * 4).enumerate() {
            let to = std::slice::from_raw_parts_mut(plane.add(row * stride), w * samples);
            if clear {
                to.copy_from_slice(from);
            } else {
                for (to, from) in to
                    .as_chunks_mut::<3>()
                    .0
                    .iter_mut()
                    .zip(from.as_chunks::<4>().0)
                {
                    to.copy_from_slice(&from[..3]);
                }
            }
        }
        if let Some(icc) = icc {
            check(heif_image_set_raw_color_profile(
                image.0,
                c"prof".as_ptr(),
                icc.as_ptr().cast(),
                icc.len(),
            ))?;
        }
        let mut handle = null_mut();
        check(heif_context_encode_image(
            context.0,
            image.0,
            encoder.0,
            null(),
            &raw mut handle,
        ))?;
        let handle = Owned::new(handle, heif_image_handle_release)?;
        if let Some(exif) = exif {
            check(heif_context_add_exif_metadata(
                context.0,
                handle.0,
                exif.as_ptr().cast(),
                size(exif.len())?,
            ))?;
        }
        if let Some(xmp) = xmp {
            check(heif_context_add_XMP_metadata(
                context.0,
                handle.0,
                xmp.as_ptr().cast(),
                size(xmp.len())?,
            ))?;
        }
        let writer = Writer {
            version: 1,
            write: append,
        };
        check(heif_context_write(
            context.0,
            &raw const writer,
            (&raw mut out).cast(),
        ))?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_written_photo_reads_back_with_its_notes() {
        let (width, height) = (64u32, 48u32);
        let rgba: Vec<u8> = (0..height)
            .flat_map(|y| (0..width).flat_map(move |x| [x as u8 * 4, y as u8 * 5, 90, 255]))
            .collect();
        let exif = b"MM\0*\0\0\0\x08\0\0\0\0\0\0";
        let file = encode((width, height), &rgba, 95, None, Some(exif), Some(b"<x/>")).unwrap();
        assert_eq!(&file[4..8], b"ftyp");
        let picture = Picture::open(&file).unwrap();
        assert_eq!((picture.size(), picture.count()), ((width, height), 1));
        let back = picture.pixels().unwrap();
        let worst = back
            .rgba
            .iter()
            .zip(&rgba)
            .map(|(a, b)| a.abs_diff(*b))
            .max();
        assert!(worst.unwrap() < 24, "off by {worst:?}");
        let (exif_back, xmp_back) = picture.notes();
        assert_eq!(exif_back.as_deref(), Some(exif.as_slice()));
        assert_eq!(xmp_back.as_deref(), Some(b"<x/>".as_slice()));
        assert!(Picture::open(b"not a photo").is_err());
    }

    #[test]
    fn notes_are_found_whatever_is_written_before_them() {
        let tiff = b"II*\0notes".as_slice();
        for before in [
            b"\0\0\0\0".as_slice(),
            b"\0\0\0\x06Exif\0\0",
            b"Exif\0\0",
            b"",
        ] {
            assert_eq!(from_header(&[before, tiff].concat()), Some(tiff));
        }
        assert_eq!(from_header(b"no notes"), None);
    }
}
