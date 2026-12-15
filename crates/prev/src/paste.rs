//! Reading the system clipboard for Paste: an image, text, or a marker
//! that pages copied in prev are the latest thing copied; and copying
//! images and that marker. Through wl-clipboard on Linux, the Windows
//! clipboard on Windows, and the general pasteboard on macOS.

#[cfg(not(any(windows, target_os = "macos")))]
use std::process::{Command, Stdio};

use prev_image::ImageFormat;
use prev_pdf::engine::Bitmap;

/// Offered while pages copied in prev are what the clipboard holds, so
/// Paste knows they are newer than any text or image.
pub const PAGES_TYPE: &str = "application/x-prev-pages";

/// What Paste would put in.
#[derive(Debug, Clone)]
pub enum Clip {
    /// Pages copied in prev.
    Pages,
    Image(Bitmap),
    Text(String),
    Nothing,
}

/// Image types in the order they are asked for.
pub(crate) const IMAGE_TYPES: [(&str, ImageFormat); 7] = [
    ("image/png", ImageFormat::Png),
    ("image/jpeg", ImageFormat::Jpeg),
    ("image/webp", ImageFormat::WebP),
    ("image/avif", ImageFormat::Avif),
    ("image/tiff", ImageFormat::Tiff),
    ("image/bmp", ImageFormat::Bmp),
    ("image/gif", ImageFormat::Gif),
];

pub(crate) const TEXT_TYPES: [&str; 5] = [
    "text/plain;charset=utf-8",
    "UTF8_STRING",
    "text/plain",
    "STRING",
    "TEXT",
];

#[cfg(not(any(windows, target_os = "macos")))]
fn wl_paste(args: &[&str]) -> Result<Vec<u8>, String> {
    let output = Command::new("wl-paste")
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| crate::fl!("app-paste-needs-wl-clipboard"))?;
    // wl-paste fails when the clipboard is empty.
    Ok(if output.status.success() {
        output.stdout
    } else {
        Vec::new()
    })
}

/// Reads the clipboard. Blocks; run it off the UI thread. `Err` when
/// wl-clipboard is missing.
#[cfg(not(any(windows, target_os = "macos")))]
pub fn read() -> Result<Clip, String> {
    let listed = String::from_utf8_lossy(&wl_paste(&["--list-types"])?).into_owned();
    let types: Vec<&str> = listed.lines().map(str::trim).collect();
    Ok(choose(&types, |kind| {
        wl_paste(&["--no-newline", "--type", kind]).unwrap_or_default()
    }))
}

/// Picks what to paste from the offered `types`, fetching contents with
/// `fetch`: prev's pages, then an image, an image file copied in a file
/// manager, then text.
fn choose(types: &[&str], fetch: impl Fn(&str) -> Vec<u8>) -> Clip {
    if types.contains(&PAGES_TYPE) {
        return Clip::Pages;
    }
    for (kind, format) in IMAGE_TYPES {
        if types.contains(&kind)
            && let Some(bitmap) = decode(&fetch(kind), format)
        {
            return Clip::Image(bitmap);
        }
    }
    if types.contains(&"text/uri-list")
        && let Some(bitmap) = image_file(&String::from_utf8_lossy(&fetch("text/uri-list")))
    {
        return Clip::Image(bitmap);
    }
    for kind in TEXT_TYPES {
        if types.contains(&kind) {
            let text = String::from_utf8_lossy(&fetch(kind)).into_owned();
            if !text.trim().is_empty() {
                return Clip::Text(text);
            }
        }
    }
    Clip::Nothing
}

pub(crate) fn decode(bytes: &[u8], format: ImageFormat) -> Option<Bitmap> {
    let decoded = prev_image::decode::decode(bytes, format).ok()?;
    let frame = decoded.frames.into_iter().next()?;
    Some(Bitmap {
        width: frame.width,
        height: frame.height,
        pixels: frame.pixels,
    })
}

/// The first file in a URI list, if it is an image.
fn image_file(uris: &str) -> Option<Bitmap> {
    let path = uris
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#'))
        .find_map(crate::dialog::file_uri_to_path)?;
    let Ok(Some(crate::filetype::FileKind::Image(format))) = crate::filetype::detect_path(&path)
    else {
        return None;
    };
    decode(&std::fs::read(&path).ok()?, format)
}

/// Marks pages as the latest thing copied, replacing what the clipboard
/// held. Blocks briefly; wl-copy keeps serving it in the background.
#[cfg(not(any(windows, target_os = "macos")))]
pub fn mark_pages() {
    let _ = Command::new("wl-copy")
        .args(["--type", PAGES_TYPE, "pages"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// The pixels as a PNG.
fn png_bytes(bitmap: &Bitmap) -> Result<Vec<u8>, String> {
    let image = image::RgbaImage::from_raw(bitmap.width, bitmap.height, bitmap.pixels.clone())
        .ok_or_else(|| crate::fl!("app-copy-no-pixels"))?;
    let mut png = Vec::new();
    image
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|error| error.to_string())?;
    Ok(png)
}

/// Copies `bitmap` as a PNG image, replacing what the clipboard held.
#[cfg(not(any(windows, target_os = "macos")))]
pub fn copy_image(bitmap: &Bitmap) -> Result<(), String> {
    use std::io::Write;
    let png = png_bytes(bitmap)?;
    let mut child = Command::new("wl-copy")
        .args(["--type", "image/png"])
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|_| crate::fl!("app-copy-needs-wl-clipboard"))?;
    child
        .stdin
        .take()
        .ok_or_else(|| crate::fl!("app-copy-no-input"))?
        .write_all(&png)
        .map_err(|error| error.to_string())?;
    let status = child.wait().map_err(|error| error.to_string())?;
    status
        .success()
        .then_some(())
        .ok_or_else(|| crate::fl!("app-copy-failed"))
}

#[cfg(target_os = "macos")]
#[derive(Clone, Debug)]
pub struct FigureData {
    png: std::sync::Arc<[u8]>,
    tiff: std::sync::Arc<[u8]>,
}

#[cfg(target_os = "macos")]
impl FigureData {
    pub fn into_png(self) -> std::sync::Arc<[u8]> {
        self.png
    }

    pub fn encode(mut bitmap: Bitmap) -> Result<Self, String> {
        // Bitmap is straight RGBA. Use the same opaque paper for both Mac
        // representations so ink stays legible against a dark chat window.
        for pixel in bitmap.pixels.as_chunks_mut::<4>().0 {
            let a = u32::from(pixel[3]);
            if a != 255 {
                for color in &mut pixel[..3] {
                    *color = ((u32::from(*color) * a + 255 * (255 - a) + 127) / 255) as u8;
                }
                pixel[3] = 255;
            }
        }
        let png = png_bytes(&bitmap)?.into();
        let expected = usize::try_from(bitmap.width)
            .ok()
            .and_then(|w| usize::try_from(bitmap.height).ok().and_then(|h| w.checked_mul(h)))
            .and_then(|px| px.checked_mul(4));
        if expected != Some(bitmap.pixels.len()) {
            return Err(crate::fl!("app-copy-no-pixels"));
        }
        let mut tiff = std::io::Cursor::new(Vec::new());
        {
            use tiff::encoder::{Compression, Rational, TiffEncoder, colortype};
            use tiff::tags::ResolutionUnit;
            let mut encoder = TiffEncoder::new(&mut tiff)
                .map_err(|e| e.to_string())?
                .with_compression(Compression::Lzw);
            let mut image = encoder
                .new_image::<colortype::RGBA8>(bitmap.width, bitmap.height)
                .map_err(|e| e.to_string())?;
            // Standard 72 DPI keeps AppKit NSImage logical points 1:1 with
            // pixels instead of the image crate's 1 DPI (72× inflated) default.
            image.resolution(ResolutionUnit::Inch, Rational { n: 72, d: 1 });
            image
                .write_data(&bitmap.pixels)
                .map_err(|e| e.to_string())?;
        }
        Ok(Self {
            png,
            tiff: tiff.into_inner().into(),
        })
    }
}

/// Copies `bitmap` as a PNG image and, where supported, also writes `path` as
/// a file URL so Finder and file receivers can paste the file itself.
#[cfg(not(target_os = "macos"))]
pub fn copy_image_file(_path: Option<&std::path::Path>, bitmap: &Bitmap) -> Result<(), String> {
    copy_image(bitmap)
}

#[cfg(target_os = "macos")]
pub use mac::{
    can_paste_markup, copy_ask, copy_figure, copy_image, copy_image_file, mark_pages, read,
};

#[cfg(all(test, target_os = "macos"))]
pub(crate) use mac::{pasteboard_turn, test_board};

/// The macOS general pasteboard, its types named for `choose`: prev's
/// page marker, images, a copied file's URL and UTF-8 text.
#[cfg(target_os = "macos")]
mod mac {
    use std::path::Path;

    use objc2::rc::Retained;
    use objc2::runtime::ProtocolObject;
    use objc2_app_kit::{NSPasteboard, NSPasteboardItem};
    use objc2_foundation::{NSArray, NSData, NSString, NSURL};
    use prev_pdf::engine::Bitmap;

    use super::{Clip, PAGES_TYPE, choose, png_bytes};

    /// Pasteboard types and the names `choose` knows them by.
    const TYPES: [(&str, &str); 10] = [
        ("run.prev.pages", PAGES_TYPE),
        ("public.png", "image/png"),
        ("public.jpeg", "image/jpeg"),
        ("org.webmproject.webp", "image/webp"),
        ("public.avif", "image/avif"),
        ("public.tiff", "image/tiff"),
        ("com.microsoft.bmp", "image/bmp"),
        ("com.compuserve.gif", "image/gif"),
        ("public.file-url", "text/uri-list"),
        ("public.utf8-plain-text", "text/plain;charset=utf-8"),
    ];

    /// The pasteboard to use: the person's general pasteboard in the app,
    /// and a private one in any test build. The app's own interface tests
    /// run in the program's test build, which links this library as a
    /// normal (not `cfg(test)`) dependency, so the choice follows
    /// `prev_store::paths::ISOLATED_FOR_TESTS`, which is true in every test
    /// build, not `cfg(test)`. Otherwise those tests read the person's real
    /// clipboard, from many threads at once.
    fn board() -> Board {
        if prev_store::paths::ISOLATED_FOR_TESTS {
            test_board()
        } else {
            Board { board: NSPasteboard::generalPasteboard(), _turn: None }
        }
    }

    // Tests exercise actual NSPasteboard writes and reads, without touching
    // the person's clipboard or sharing a board across parallel test readers.
    //
    // Each test thread has a board of its own, but AppKit keeps state shared
    // by all of them (its type cache and the pasteboard server connection).
    // Parallel test threads using or releasing their boards at the same
    // moment crashed inside it (EXC_BAD_ACCESS in
    // -[NSPasteboard _updateTypeCacheIfNeeded], or an Objective-C exception
    // that aborted the whole test program). So test threads take turns: a
    // board is used, and released, by one thread at a time. A thread may
    // take its turn again while it holds it.
    static TURN_TAKEN: std::sync::Mutex<bool> = std::sync::Mutex::new(false);
    static TURN_FREED: std::sync::Condvar = std::sync::Condvar::new();
    thread_local! {
        static TURNS_HELD: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    fn wait_turn() {
        use std::sync::PoisonError;
        let mut taken = TURN_TAKEN.lock().unwrap_or_else(PoisonError::into_inner);
        while *taken {
            taken = TURN_FREED.wait(taken).unwrap_or_else(PoisonError::into_inner);
        }
        *taken = true;
    }

    fn free_turn() {
        *TURN_TAKEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = false;
        TURN_FREED.notify_one();
    }

    /// A test thread's turn with the pasteboard, until dropped.
    pub(crate) struct Turn(());

    impl Turn {
        fn take() -> Self {
            TURNS_HELD.with(|held| {
                if held.get() == 0 {
                    wait_turn();
                }
                held.set(held.get() + 1);
            });
            Turn(())
        }
    }

    impl Drop for Turn {
        fn drop(&mut self) {
            TURNS_HELD.with(|held| {
                held.set(held.get() - 1);
                if held.get() == 0 {
                    free_turn();
                }
            });
        }
    }

    /// A turn for a test that makes a pasteboard of its own, such as a
    /// drag's, so it does not use AppKit's pasteboard state at the same
    /// moment as another test thread.
    #[cfg(test)]
    pub(crate) fn pasteboard_turn() -> Turn {
        Turn::take()
    }

    /// A pasteboard, and in a test build the turn that goes with it.
    pub(crate) struct Board {
        board: Retained<NSPasteboard>,
        _turn: Option<Turn>,
    }

    impl std::ops::Deref for Board {
        type Target = NSPasteboard;
        fn deref(&self) -> &NSPasteboard {
            &self.board
        }
    }

    /// A test thread's own pasteboard, held for one turn.
    pub(crate) fn test_board() -> Board {
        struct PrivateBoard(Retained<NSPasteboard>);
        #[expect(unsafe_code, reason = "Release the private test pasteboard via AppKit")]
        impl Drop for PrivateBoard {
            fn drop(&mut self) {
                // Runs as the thread ends, after every Board of this
                // thread is gone, so the thread holds no turn here.
                wait_turn();
                // SAFETY: only this test owns the unique named board.
                // AppKit declares releaseGlobally as a no-argument void method.
                unsafe { let _: () = objc2::msg_send![&*self.0, releaseGlobally]; }
                free_turn();
            }
        }
        thread_local! {
            static BOARD: PrivateBoard = PrivateBoard(NSPasteboard::pasteboardWithUniqueName());
        }
        let turn = Turn::take();
        Board { board: BOARD.with(|board| board.0.clone()), _turn: Some(turn) }
    }

    fn pasteboard_type(name: &str) -> Option<&'static str> {
        TYPES
            .iter()
            .find(|(_, known)| *known == name)
            .map(|(kind, _)| *kind)
    }

    pub fn can_paste_markup() -> bool {
        board().types().is_some_and(|types| {
            types.iter().any(|kind| {
                pasteboard_type(&kind.to_string()).is_some_and(|name| {
                    super::TEXT_TYPES.contains(&name)
                        || super::IMAGE_TYPES.iter().any(|(image, _)| *image == name)
                })
            })
        })
    }

    /// Reads the pasteboard. The general pasteboard may be read from any
    /// thread.
    pub fn read() -> Result<Clip, String> {
        let board = board();
        let offered: Vec<String> = board
            .types()
            .map(|types| types.iter().map(|kind| kind.to_string()).collect())
            .unwrap_or_default();
        let names: Vec<&str> = TYPES
            .iter()
            .filter(|(kind, _)| offered.iter().any(|offered| offered == kind))
            .map(|(_, name)| *name)
            .collect();
        Ok(choose(&names, |name| {
            pasteboard_type(name)
                .and_then(|kind| board.dataForType(&NSString::from_str(kind)))
                .map(|data| data.to_vec())
                .unwrap_or_default()
        }))
    }

    /// Marks pages as the latest thing copied, replacing what the
    /// pasteboard held.
    pub fn mark_pages() {
        let board = board();
        board.clearContents();
        let kind = NSString::from_str(pasteboard_type(PAGES_TYPE).unwrap_or_default());
        board.setString_forType(&NSString::from_str("pages"), &kind);
    }

    pub(super) fn figure_item(
        data: &super::FigureData,
    ) -> Result<Retained<NSPasteboardItem>, String> {
        let item = NSPasteboardItem::new();
        for (kind, bytes) in [("public.png", &data.png), ("public.tiff", &data.tiff)] {
            if !item.setData_forType(&NSData::with_bytes(bytes), &NSString::from_str(kind)) {
                return Err(crate::fl!("app-copy-failed"));
            }
        }
        Ok(item)
    }

    pub(super) fn ask_item(draft: &crate::ask::Draft) -> Result<Retained<NSPasteboardItem>, String> {
        if let Some(image) = &draft.image {
            return figure_item(image);
        }
        let item = NSPasteboardItem::new();
        if !item.setString_forType(
            &NSString::from_str(&draft.text),
            &NSString::from_str("public.utf8-plain-text"),
        ) {
            return Err(crate::fl!("app-copy-failed"));
        }
        Ok(item)
    }

    pub fn copy_ask(draft: &crate::ask::Draft) -> Result<(), String> {
        write_item(&board(), ask_item(draft)?)
    }

    pub fn copy_figure(data: &super::FigureData) -> Result<(), String> {
        write_item(&board(), figure_item(data)?)
    }

    pub(super) fn write_item(board: &NSPasteboard, item: Retained<NSPasteboardItem>) -> Result<(), String> {
        let objects = NSArray::from_slice(&[ProtocolObject::from_ref(&*item)]);
        board.clearContents();
        board
            .writeObjects(&objects)
            .then_some(())
            .ok_or_else(|| crate::fl!("app-copy-failed"))
    }

    pub(super) fn image_pasteboard_item(
        path: Option<&Path>,
        bitmap: &Bitmap,
    ) -> Result<Retained<NSPasteboardItem>, String> {
        let png = png_bytes(bitmap)?;
        let item = NSPasteboardItem::new();
        let data = NSData::with_bytes(&png);
        if !item.setData_forType(&data, &NSString::from_str("public.png")) {
            return Err(crate::fl!("app-copy-failed"));
        }
        if let Some(path) = path
            && path.exists()
        {
            let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
            if let Some(abs) = url.absoluteString() {
                let _ = item.setString_forType(&abs, &NSString::from_str("public.file-url"));
            }
        }
        Ok(item)
    }

    /// Copies `bitmap` as a PNG image, replacing what the pasteboard held.
    pub fn copy_image(bitmap: &Bitmap) -> Result<(), String> {
        copy_image_file(None, bitmap)
    }

    /// Copies `bitmap` as a PNG image and, when `path` exists on disk, also
    /// includes its `public.file-url` on the same pasteboard item so apps
    /// expecting pixels paste the PNG while Finder pastes the file itself.
    pub fn copy_image_file(path: Option<&Path>, bitmap: &Bitmap) -> Result<(), String> {
        let item = image_pasteboard_item(path, bitmap)?;
        let board = board();
        board.clearContents();
        let objects = NSArray::from_slice(&[ProtocolObject::from_ref(&*item)]);
        board
            .writeObjects(&objects)
            .then_some(())
            .ok_or_else(|| crate::fl!("app-copy-failed"))
    }
}

#[cfg(windows)]
pub(crate) use windows::{bmp_file, dib};
#[cfg(windows)]
pub use windows::{copy_image, mark_pages, read};

/// The Windows clipboard, in the types `choose` understands: prev's page
/// marker and PNG as registered formats, bitmaps as BMP files, copied
/// files as a URI list, and Unicode text.
#[cfg(windows)]
mod windows {
    use clipboard_win::{Clipboard, formats, raw};

    use super::{Bitmap, Clip, PAGES_TYPE, choose, png_bytes};

    fn open() -> Result<Clipboard, String> {
        Clipboard::new_attempts(10)
            .map_err(|error| crate::fl!("app-clipboard-open-failed", error = error.to_string()))
    }

    fn registered(name: &str) -> Option<u32> {
        raw::register_format(name).map(|format| format.get())
    }

    /// Reads the clipboard. Blocks briefly; run it off the UI thread.
    pub fn read() -> Result<Clip, String> {
        let _open = open()?;
        let pages = registered(PAGES_TYPE);
        let png = registered("PNG");
        let offered = |format: Option<u32>| format.is_some_and(raw::is_format_avail);
        let mut types = Vec::new();
        if offered(pages) {
            types.push(PAGES_TYPE);
        }
        if offered(png) {
            types.push("image/png");
        }
        if offered(Some(formats::CF_DIB)) {
            types.push("image/bmp");
        }
        if offered(Some(formats::CF_HDROP)) {
            types.push("text/uri-list");
        }
        if offered(Some(formats::CF_UNICODETEXT)) {
            types.push("text/plain;charset=utf-8");
        }
        Ok(choose(&types, |kind| {
            let mut data = Vec::new();
            match kind {
                "image/png" => {
                    if let Some(png) = png {
                        let _ = raw::get_vec(png, &mut data);
                    }
                }
                "image/bmp" => {
                    let _ = raw::get_vec(formats::CF_DIB, &mut data);
                    data = bmp_file(&data).unwrap_or_default();
                }
                "text/uri-list" => {
                    let mut paths = Vec::new();
                    let _ = raw::get_file_list_path(&mut paths);
                    for path in paths {
                        data.extend(crate::drag::uri_list(&path));
                    }
                }
                "text/plain;charset=utf-8" => {
                    let _ = raw::get_string(&mut data);
                }
                _ => {}
            }
            data
        }))
    }

    /// Marks pages as the latest thing copied, replacing what the
    /// clipboard held.
    pub fn mark_pages() {
        let (Ok(_open), Some(pages)) = (open(), registered(PAGES_TYPE)) else {
            return;
        };
        let _ = raw::set(pages, b"pages");
    }

    /// Copies `bitmap` as PNG, for apps that take it, and as a bitmap for
    /// the rest, replacing what the clipboard held.
    pub fn copy_image(bitmap: &Bitmap) -> Result<(), String> {
        let png = png_bytes(bitmap)?;
        let _open = open()?;
        let failed = |error: clipboard_win::ErrorCode| {
            crate::fl!("app-copy-image-failed", error = error.to_string())
        };
        raw::empty().map_err(failed)?;
        if let Some(format) = registered("PNG") {
            raw::set_without_clear(format, &png).map_err(failed)?;
        }
        raw::set_without_clear(formats::CF_DIB, &dib(bitmap)).map_err(failed)
    }

    /// A BMP file from a clipboard DIB, which is the file without its
    /// 14 byte file header.
    pub(crate) fn bmp_file(dib: &[u8]) -> Option<Vec<u8>> {
        let u32_at = |at: usize| Some(u32::from_le_bytes(dib.get(at..at + 4)?.try_into().ok()?));
        let header = u32_at(0)? as usize;
        let bits = u16::from_le_bytes(dib.get(14..16)?.try_into().ok()?);
        let compression = u32_at(16)?;
        let colors = u32_at(32)? as usize;
        let palette = if colors > 0 {
            colors * 4
        } else if bits <= 8 {
            (1 << bits) * 4
        } else {
            0
        };
        // BI_BITFIELDS keeps its three masks after a plain info header.
        let masks = if compression == 3 && header == 40 {
            12
        } else {
            0
        };
        let offset = 14 + header + palette + masks;
        let size = u32::try_from(14 + dib.len()).ok()?;
        let mut file = Vec::with_capacity(14 + dib.len());
        file.extend_from_slice(b"BM");
        file.extend_from_slice(&size.to_le_bytes());
        file.extend_from_slice(&[0; 4]);
        file.extend_from_slice(&u32::try_from(offset).ok()?.to_le_bytes());
        file.extend_from_slice(dib);
        Some(file)
    }

    /// `bitmap` as a 32 bit, bottom-up DIB with a plain info header.
    pub(crate) fn dib(bitmap: &Bitmap) -> Vec<u8> {
        let (width, height) = (bitmap.width as usize, bitmap.height as usize);
        let mut dib = Vec::with_capacity(40 + width * height * 4);
        dib.extend_from_slice(&40u32.to_le_bytes());
        dib.extend_from_slice(&(bitmap.width as i32).to_le_bytes());
        dib.extend_from_slice(&(bitmap.height as i32).to_le_bytes());
        dib.extend_from_slice(&1u16.to_le_bytes());
        dib.extend_from_slice(&32u16.to_le_bytes());
        dib.extend_from_slice(&0u32.to_le_bytes());
        dib.extend_from_slice(&((width * height * 4) as u32).to_le_bytes());
        dib.extend_from_slice(&[0; 16]);
        for row in bitmap.pixels.chunks_exact(width * 4).rev() {
            for pixel in row.as_chunks::<4>().0 {
                dib.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
            }
        }
        dib
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png() -> Vec<u8> {
        let image = image::RgbaImage::from_pixel(3, 2, image::Rgba([1, 2, 3, 255]));
        let mut bytes = Vec::new();
        image
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        bytes
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn figure_and_external_ask_decode_on_the_macos_pasteboard_with_white_paper() {
        use objc2_app_kit::NSBitmapImageRep;
        use objc2_foundation::NSString;
        let figure = FigureData::encode(Bitmap {
            width: 3, height: 1, pixels: vec![0,0,0,255, 0,0,0,128, 0,0,0,0],
        }).unwrap();
        let board = test_board();
        for ask in [false,true] {
            if ask {
                copy_ask(&crate::ask::Draft {text: "[Figure]".into(), image: Some(figure.clone())}).unwrap();
            } else {
                copy_figure(&figure).unwrap();
            }
            assert!(board.dataForType(&NSString::from_str("public.utf8-plain-text")).is_none());
            for kind in ["public.png","public.tiff"] {
                let bytes = board.dataForType(&NSString::from_str(kind)).unwrap();
                let rep = NSBitmapImageRep::imageRepWithData(&bytes).expect("AppKit decodes this representation");
                assert_eq!((rep.pixelsWide(),rep.pixelsHigh()), (3,1));
                assert!(!rep.bitmapData().is_null());
                assert_eq!(rep.colorAtX_y(2,0).unwrap().alphaComponent(),1.);
                let img = objc2_app_kit::NSImage::initWithData(
                    <objc2_app_kit::NSImage as objc2::AnyThread>::alloc(),
                    &bytes,
                )
                .expect("AppKit NSImage decodes representation");
                let size = img.size();
                assert_eq!(
                    (size.width.round() as i64, size.height.round() as i64),
                    (3, 1),
                    "{kind} must preserve 72 DPI 1:1 logical size in AppKit"
                );
                let rgba=image::load_from_memory(&bytes.to_vec()).unwrap().to_rgba8();
                assert_eq!(rgba.into_raw(),[0,0,0,255, 127,127,127,255, 255,255,255,255]);
            }
        }
        copy_ask(&crate::ask::Draft::text("exact αβ".into())).unwrap();
        assert!(board.dataForType(&NSString::from_str("public.png")).is_none());
        assert_eq!(board.stringForType(&NSString::from_str("public.utf8-plain-text")).unwrap().to_string(),"exact αβ");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn figure_item_contains_only_matching_png_and_tiff_pixels() {
        let bitmap = Bitmap {
            width: 2,
            height: 1,
            pixels: vec![40, 80, 70, 210, 180, 30, 110, 0],
        };
        let data = FigureData::encode(bitmap.clone()).unwrap();
        let item = mac::figure_item(&data).unwrap();
        assert_eq!(item.types().len(), 2);
        for kind in ["public.png", "public.tiff"] {
            let bytes = item
                .dataForType(&objc2_foundation::NSString::from_str(kind))
                .unwrap();
            let image = image::load_from_memory(&bytes.to_vec()).unwrap().to_rgba8();
            assert_eq!(image.dimensions(), (2, 1));
            assert_eq!(image.into_raw(), [78, 111, 103, 255, 255, 255, 255, 255]);
        }
    }

    #[test]
    fn copied_pages_come_first() {
        let clip = choose(&[PAGES_TYPE, "text/plain"], |_| b"pages".to_vec());
        assert!(matches!(clip, Clip::Pages));
    }

    #[test]
    fn images_come_before_text() {
        let clip = choose(&["text/plain", "image/png"], |kind| match kind {
            "image/png" => png(),
            _ => b"caption".to_vec(),
        });
        let Clip::Image(bitmap) = clip else {
            panic!("expected an image, got {clip:?}");
        };
        assert_eq!((bitmap.width, bitmap.height), (3, 2));
    }

    #[test]
    fn text_is_pasted_as_text() {
        let clip = choose(&["UTF8_STRING", "TEXT"], |_| b"Hello there".to_vec());
        assert!(matches!(clip, Clip::Text(text) if text == "Hello there"));
        let clip = choose(&["text/plain"], |_| b"   ".to_vec());
        assert!(matches!(clip, Clip::Nothing));
        assert!(matches!(choose(&[], |_| Vec::new()), Clip::Nothing));
    }

    #[cfg(windows)]
    #[test]
    fn bitmaps_round_trip_through_a_dib() {
        let bitmap = Bitmap {
            width: 2,
            height: 2,
            pixels: vec![255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 9, 9, 9, 255],
        };
        let file = windows::bmp_file(&windows::dib(&bitmap)).unwrap();
        let read = decode(&file, ImageFormat::Bmp).unwrap();
        assert_eq!((read.width, read.height), (2, 2));
        assert_eq!(&read.pixels[..3], &[255, 0, 0]);
        assert_eq!(&read.pixels[12..15], &[9, 9, 9]);
    }

    #[test]
    fn copied_image_files_paste_as_images() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("copied.png");
        std::fs::write(&path, png()).unwrap();
        let uris = String::from_utf8(crate::drag::uri_list(&path)).unwrap();
        let clip = choose(&["text/uri-list", "text/plain"], |kind| match kind {
            "text/uri-list" => uris.clone().into_bytes(),
            _ => path.display().to_string().into_bytes(),
        });
        assert!(matches!(clip, Clip::Image(_)));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn copy_image_file_item_carries_both_png_and_file_url() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.png");
        std::fs::write(&path, png()).unwrap();
        let bitmap = Bitmap {
            width: 3,
            height: 2,
            pixels: [12, 34, 56, 255].repeat(6),
        };
        let item = mac::image_pasteboard_item(Some(&path), &bitmap).unwrap();
        let types: Vec<String> = item.types().iter().map(|t| t.to_string()).collect();
        assert!(types.iter().any(|t| t == "public.png"), "types: {types:?}");
        assert!(
            types.iter().any(|t| t == "public.file-url"),
            "types: {types:?}"
        );
        let url = item
            .stringForType(&objc2_foundation::NSString::from_str("public.file-url"))
            .expect("file-url present")
            .to_string();
        assert!(url.starts_with("file://") && url.ends_with("photo.png"));

        let pixels_only = mac::image_pasteboard_item(None, &bitmap).unwrap();
        let only_types: Vec<String> = pixels_only.types().iter().map(|t| t.to_string()).collect();
        assert!(only_types.iter().any(|t| t == "public.png"));
        assert!(!only_types.iter().any(|t| t == "public.file-url"));
    }
}
