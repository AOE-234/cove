//! HEIC and AVIF through the system libheif, loaded at run time so prev
//! neither links nor ships it. HEVC is patent encumbered, so prev only ever
//! decodes through whatever the system provides.

#![allow(unsafe_code)]

use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::OnceLock;
use std::time::Duration;

use libloading::Library;

use crate::decode::{DecodeError, Decoded, Frame, Result};

#[cfg(not(any(windows, target_os = "macos")))]
const LIBRARY_NAMES: &[&str] = &["libheif.so.1", "libheif.so"];
/// The copy in prev.app's Frameworks folder, else Homebrew's (Apple
/// Silicon, then Intel).
#[cfg(target_os = "macos")]
const LIBRARY_NAMES: &[&str] = &[
    "@executable_path/../Frameworks/libheif.1.dylib",
    "/opt/homebrew/lib/libheif.1.dylib",
    "/usr/local/lib/libheif.1.dylib",
    "libheif.1.dylib",
];
/// Found beside prev.exe or on the PATH, when a build ships it.
#[cfg(windows)]
const LIBRARY_NAMES: &[&str] = &["libheif.dll", "heif.dll"];
const COLORSPACE_RGB: c_int = 1;
const CHROMA_INTERLEAVED_RGBA: c_int = 11;
const CHANNEL_INTERLEAVED: c_int = 10;

#[repr(C)]
struct HeifError {
    code: c_int,
    subcode: c_int,
    message: *const c_char,
}

type Alloc = unsafe extern "C" fn() -> *mut c_void;
type Free = unsafe extern "C" fn(*mut c_void);
type Init = unsafe extern "C" fn(*const c_void) -> HeifError;
type ReadFromMemory =
    unsafe extern "C" fn(*mut c_void, *const c_void, usize, *const c_void) -> HeifError;
type PrimaryHandle = unsafe extern "C" fn(*mut c_void, *mut *mut c_void) -> HeifError;
type DecodeImage =
    unsafe extern "C" fn(*const c_void, *mut *mut c_void, c_int, c_int, *const c_void) -> HeifError;
type HandleQuery = unsafe extern "C" fn(*const c_void) -> c_int;
type ImageSize = unsafe extern "C" fn(*const c_void, c_int) -> c_int;
type Plane = unsafe extern "C" fn(*const c_void, c_int, *mut c_int) -> *const u8;
type SetThreads = unsafe extern "C" fn(*mut c_void, c_int);
type GetThreads = unsafe extern "C" fn(*const c_void) -> c_int;

struct Api {
    context_alloc: Alloc,
    context_free: Free,
    read_from_memory: ReadFromMemory,
    primary_handle: PrimaryHandle,
    handle_release: Free,
    handle_premultiplied: HandleQuery,
    decode_image: DecodeImage,
    image_width: ImageSize,
    image_height: ImageSize,
    image_plane: Plane,
    image_release: Free,
    /// Present from libheif 1.13; older copies decode as they always did.
    set_max_threads: Option<SetThreads>,
    get_max_threads: Option<GetThreads>,
    _library: Library,
}

fn api() -> std::result::Result<&'static Api, DecodeError> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(load)
        .as_ref()
        .ok_or_else(|| DecodeError::MissingLibrary("libheif".into()))
}

fn load() -> Option<Api> {
    // SAFETY: libheif runs no unsound initialisers on load.
    let library = LIBRARY_NAMES
        .iter()
        .find_map(|name| unsafe { Library::new(*name) }.ok())?;
    // SAFETY: each symbol is looked up with the signature from libheif's headers.
    unsafe {
        if let Ok(init) = library.get::<Init>(b"heif_init\0") {
            // Loads the decoder plugins; a null argument uses defaults.
            let _ = init(std::ptr::null());
        }
        Some(Api {
            context_alloc: *library.get(b"heif_context_alloc\0").ok()?,
            context_free: *library.get(b"heif_context_free\0").ok()?,
            read_from_memory: *library
                .get(b"heif_context_read_from_memory_without_copy\0")
                .ok()?,
            primary_handle: *library
                .get(b"heif_context_get_primary_image_handle\0")
                .ok()?,
            handle_release: *library.get(b"heif_image_handle_release\0").ok()?,
            handle_premultiplied: *library
                .get(b"heif_image_handle_is_premultiplied_alpha\0")
                .ok()?,
            decode_image: *library.get(b"heif_decode_image\0").ok()?,
            image_width: *library.get(b"heif_image_get_width\0").ok()?,
            image_height: *library.get(b"heif_image_get_height\0").ok()?,
            image_plane: *library.get(b"heif_image_get_plane_readonly\0").ok()?,
            image_release: *library.get(b"heif_image_release\0").ok()?,
            set_max_threads: library
                .get(b"heif_context_set_max_decoding_threads\0")
                .ok()
                .map(|symbol| *symbol),
            get_max_threads: library
                .get(b"heif_context_get_max_decoding_threads\0")
                .ok()
                .map(|symbol| *symbol),
            _library: library,
        })
    }
}

fn check(error: HeifError) -> Result<()> {
    if error.code == 0 {
        return Ok(());
    }
    // SAFETY: libheif documents `message` as always set to a static string.
    let message = unsafe { CStr::from_ptr(error.message) }
        .to_string_lossy()
        .into_owned();
    Err(DecodeError::Invalid(message))
}

/// Frees a libheif object when dropped.
struct Owned {
    pointer: *mut c_void,
    free: Free,
}

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.pointer.is_null() {
            // SAFETY: `pointer` came from the matching libheif allocator.
            unsafe { (self.free)(self.pointer) }
        }
    }
}

/// Threads libheif decodes a photo's tiles with. iPhone photos are grids
/// of 512-pixel tiles, each decoded on its own; how many run at once
/// changes only the time taken, never the pixels. On a Mac, as many as
/// it has cores, up to [`DECODE_THREADS_MAX`]; elsewhere libheif's own
/// default.
#[cfg(target_os = "macos")]
pub fn decode_threads() -> Option<usize> {
    std::thread::available_parallelism()
        .ok()
        .map(|count| count.get().min(DECODE_THREADS_MAX))
}

#[cfg(not(target_os = "macos"))]
pub fn decode_threads() -> Option<usize> {
    None
}

/// Chosen by measuring on an 18-core benchmark measurements; see `crates/prev-speed`.
#[cfg(target_os = "macos")]
const DECODE_THREADS_MAX: usize = 16;

/// libheif's own number of tile decoding threads, if it says.
pub fn library_default_threads() -> Option<usize> {
    let get = api().ok()?.get_max_threads?;
    // SAFETY: a null context asks for the library default.
    let threads = unsafe { get(std::ptr::null()) };
    usize::try_from(threads).ok()
}

pub fn decode(bytes: &[u8]) -> Result<Decoded> {
    decode_with_threads(bytes, decode_threads())
}

/// Decodes with at most `threads` tile threads (0 decodes on this thread
/// alone), or libheif's default with `None` or when the library cannot
/// be told.
pub fn decode_with_threads(bytes: &[u8], threads: Option<usize>) -> Result<Decoded> {
    let api = api()?;
    // SAFETY: calls follow libheif's documented sequence; every object is
    // released through `Owned`, and `bytes` outlives the context that reads
    // it without copying.
    unsafe {
        let context = Owned {
            pointer: (api.context_alloc)(),
            free: api.context_free,
        };
        if context.pointer.is_null() {
            return Err(DecodeError::Invalid(
                "libheif could not allocate a context".into(),
            ));
        }
        if let (Some(set), Some(threads)) = (api.set_max_threads, threads) {
            set(
                context.pointer,
                c_int::try_from(threads).unwrap_or(c_int::MAX),
            );
        }
        check((api.read_from_memory)(
            context.pointer,
            bytes.as_ptr().cast(),
            bytes.len(),
            std::ptr::null(),
        ))?;
        let mut handle = std::ptr::null_mut();
        check((api.primary_handle)(context.pointer, &mut handle))?;
        let handle = Owned {
            pointer: handle,
            free: api.handle_release,
        };
        let premultiplied = (api.handle_premultiplied)(handle.pointer) != 0;

        let mut image = std::ptr::null_mut();
        check((api.decode_image)(
            handle.pointer,
            &mut image,
            COLORSPACE_RGB,
            CHROMA_INTERLEAVED_RGBA,
            std::ptr::null(),
        ))?;
        let image = Owned {
            pointer: image,
            free: api.image_release,
        };
        let width = (api.image_width)(image.pointer, CHANNEL_INTERLEAVED);
        let height = (api.image_height)(image.pointer, CHANNEL_INTERLEAVED);
        let mut stride: c_int = 0;
        let plane = (api.image_plane)(image.pointer, CHANNEL_INTERLEAVED, &mut stride);
        if plane.is_null() || width <= 0 || height <= 0 || stride < width * 4 {
            return Err(DecodeError::Invalid(
                "libheif returned no image data".into(),
            ));
        }
        let (width, height, stride) = (width as usize, height as usize, stride as usize);
        let mut pixels = Vec::with_capacity(width * height * 4);
        for row in 0..height {
            let row = std::slice::from_raw_parts(plane.add(row * stride), width * 4);
            pixels.extend_from_slice(row);
        }
        if premultiplied {
            unpremultiply(&mut pixels);
        }
        Ok(Decoded {
            frames: vec![Frame {
                width: width as u32,
                height: height as u32,
                pixels,
                delay: Duration::ZERO,
            }],
        })
    }
}

fn unpremultiply(pixels: &mut [u8]) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = u16::from(pixel[3]);
        if alpha != 0 && alpha != 255 {
            for channel in &mut pixel[..3] {
                *channel = (u16::from(*channel) * 255 / alpha).min(255) as u8;
            }
        }
    }
}

/// Whether libheif is installed and loadable.
pub fn is_available() -> bool {
    api().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_garbage_or_reports_missing_library() {
        match decode(b"not a heif file") {
            Err(DecodeError::Invalid(_) | DecodeError::MissingLibrary(_)) => {}
            other => panic!("unexpected {other:?}"),
        }
    }

    /// A photo-sized HEIC made by macOS's own encoder decodes to the same
    /// bytes however many threads decode its tiles.
    #[cfg(target_os = "macos")]
    #[test]
    fn more_decoding_threads_give_the_same_pixels() {
        if !is_available() {
            eprintln!("libheif is not installed; skipped");
            return;
        }
        let dir = std::env::temp_dir().join(format!("prev-heif-threads-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("photo.png");
        let heic = dir.join("photo.heic");
        let (width, height) = (4032, 3024);
        let mut seed = 0x2545_f491_u32;
        let photo = image::RgbImage::from_fn(width, height, |x, y| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let noise = (seed & 31) as u8;
            image::Rgb([
                (x * 255 / width) as u8 ^ noise,
                (y * 255 / height) as u8,
                ((x + y) % 251) as u8 ^ noise,
            ])
        });
        photo.save(&png).unwrap();
        let made = std::process::Command::new("/usr/bin/sips")
            .args(["-s", "format", "heic"])
            .arg(&png)
            .arg("--out")
            .arg(&heic)
            .output();
        if !made.is_ok_and(|output| output.status.success()) {
            eprintln!("sips could not make a HEIC; skipped");
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        let bytes = std::fs::read(&heic).unwrap();
        let pixels = |threads| {
            let decoded = decode_with_threads(&bytes, threads).unwrap();
            let frame = decoded.frames.into_iter().next().unwrap();
            (frame.width, frame.height, frame.pixels)
        };
        let reference = pixels(Some(0));
        assert_eq!((reference.0, reference.1), (width, height));
        for threads in [None, Some(1), Some(4), Some(8), Some(16), Some(64)] {
            assert!(pixels(threads) == reference, "{threads:?} threads");
        }
        assert!(decode(&bytes).unwrap().frames[0].pixels == reference.2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unpremultiplies_partial_alpha_only() {
        let mut pixels = vec![64, 32, 0, 128, 10, 20, 30, 255, 5, 5, 5, 0];
        unpremultiply(&mut pixels);
        assert_eq!(pixels, vec![127, 63, 0, 128, 10, 20, 30, 255, 5, 5, 5, 0]);
    }
}
