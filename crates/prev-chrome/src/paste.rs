//! Reading the macOS general pasteboard for Paste: an image, text, or a marker
//! that pages copied in prev are the latest thing copied; and copying
//! images and that marker.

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

pub(crate) const TEXT_TYPE: &str = "text/plain;charset=utf-8";

/// Picks what to paste from the offered `types`, fetching contents with
/// `fetch`: prev's pages, then an image, an image file copied in Finder,
/// then text.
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
    if types.contains(&TEXT_TYPE) {
        let text = String::from_utf8_lossy(&fetch(TEXT_TYPE)).into_owned();
        if !text.trim().is_empty() {
            return Clip::Text(text);
        }
    }
    Clip::Nothing
}

pub fn decode(bytes: &[u8], format: ImageFormat) -> Option<Bitmap> {
    let frame = prev_image::decode::first_frame(bytes, format).ok()?;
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
        .find_map(|line| crate::dialog::file_uri_to_path(&crate::dnd_macos::file_uri(line)))?;
    let Ok(Some(crate::filetype::FileKind::Image(format))) = crate::filetype::detect_path(&path)
    else {
        return None;
    };
    decode(&std::fs::read(&path).ok()?, format)
}

/// RGBA pixels as a PNG. A large photo takes seconds, so this belongs on a
/// worker.
pub fn png_bytes(width: u32, height: u32, pixels: &[u8]) -> Result<Vec<u8>, String> {
    let image = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(width, height, pixels)
        .ok_or_else(|| crate::fl!("app-copy-no-pixels"))?;
    let mut png = Vec::new();
    image
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|error| error.to_string())?;
    Ok(png)
}

#[derive(Clone, Debug)]
pub struct FigureData {
    png: std::sync::Arc<[u8]>,
    tiff: std::sync::Arc<[u8]>,
}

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
        let png = png_bytes(bitmap.width, bitmap.height, &bitmap.pixels)?.into();
        let expected = usize::try_from(bitmap.width)
            .ok()
            .and_then(|w| {
                usize::try_from(bitmap.height)
                    .ok()
                    .and_then(|h| w.checked_mul(h))
            })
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

pub use mac::{
    CopiedFiles, CopyTurn, can_paste_markup, copied_files, copy_ask, copy_figure, copy_image,
    copy_png, mark_pages, read,
};

#[cfg(test)]
pub(crate) use mac::pasteboard_turn;
#[cfg(any(test, feature = "test-support"))]
pub use mac::{copy_test_files, test_board};

/// The macOS general pasteboard, its types named for `choose`: prev's
/// page marker, images, a copied file's URL and UTF-8 text.
mod mac {
    use std::path::{Path, PathBuf};

    use objc2::rc::Retained;
    use objc2::runtime::ProtocolObject;
    use objc2_app_kit::{NSPasteboard, NSPasteboardItem};
    use objc2_foundation::{NSArray, NSData, NSString, NSURL};
    use prev_pdf::engine::Bitmap;

    use super::{Clip, PAGES_TYPE, TEXT_TYPE, choose, png_bytes};

    /// Pasteboard types and the names `choose` knows them by.
    const TYPES: [(&str, &str); 11] = [
        ("run.prev.pages", PAGES_TYPE),
        ("public.png", "image/png"),
        ("public.jpeg", "image/jpeg"),
        ("org.webmproject.webp", "image/webp"),
        ("public.avif", "image/avif"),
        ("public.tiff", "image/tiff"),
        ("com.microsoft.bmp", "image/bmp"),
        ("com.compuserve.gif", "image/gif"),
        ("public.file-url", "text/uri-list"),
        ("com.apple.icns", FILE_ICON),
        ("public.utf8-plain-text", TEXT_TYPE),
    ];

    const FILE_ICON: &str = "a file's icon";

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
            Board {
                board: NSPasteboard::generalPasteboard(),
                _turn: None,
            }
        }
    }

    // Tests exercise actual NSPasteboard writes and reads, without touching
    // the person's clipboard or sharing a board across parallel test readers.
    //
    // Each test thread has a board of its own, but they share AppKit state
    // that crashes under parallel use, so one thread at a time uses and
    // releases its board. A thread may take its turn again while it holds
    // it. See docs/decisions/0005-nspasteboard-test-serialization.md.
    static TURN_TAKEN: std::sync::Mutex<bool> = std::sync::Mutex::new(false);
    static TURN_FREED: std::sync::Condvar = std::sync::Condvar::new();
    thread_local! {
        static TURNS_HELD: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    fn wait_turn() {
        use std::sync::PoisonError;
        let mut taken = TURN_TAKEN.lock().unwrap_or_else(PoisonError::into_inner);
        while *taken {
            taken = TURN_FREED
                .wait(taken)
                .unwrap_or_else(PoisonError::into_inner);
        }
        *taken = true;
    }

    fn free_turn() {
        *TURN_TAKEN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = false;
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
    pub struct Board {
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
    pub fn test_board() -> Board {
        struct PrivateBoard(Retained<NSPasteboard>);
        #[expect(unsafe_code, reason = "Release the private test pasteboard via AppKit")]
        impl Drop for PrivateBoard {
            fn drop(&mut self) {
                // Runs as the thread ends, after every Board of this
                // thread is gone, so the thread holds no turn here.
                wait_turn();
                // SAFETY: only this test owns the unique named board.
                // AppKit declares releaseGlobally as a no-argument void method.
                unsafe {
                    let _: () = objc2::msg_send![&*self.0, releaseGlobally];
                }
                free_turn();
            }
        }
        thread_local! {
            static BOARD: PrivateBoard = PrivateBoard(NSPasteboard::pasteboardWithUniqueName());
        }
        let turn = Turn::take();
        Board {
            board: BOARD.with(|board| board.0.clone()),
            _turn: Some(turn),
        }
    }

    /// Copies files on the test's own pasteboard as Finder does: each by its
    /// file number, with its name as text and an icon.
    #[cfg(any(test, feature = "test-support"))]
    pub fn copy_test_files(paths: &[&Path]) {
        let items: Vec<_> = paths
            .iter()
            .map(|path| {
                let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
                let url = url.fileReferenceURL().unwrap_or(url);
                let name = path.file_name().unwrap().to_string_lossy();
                let item = NSPasteboardItem::new();
                for (kind, text) in [
                    ("public.file-url", &*url.absoluteString().unwrap()),
                    ("public.utf8-plain-text", &*NSString::from_str(&name)),
                    ("com.apple.icns", &*NSString::from_str("icns")),
                ] {
                    assert!(item.setString_forType(text, &NSString::from_str(kind)));
                }
                ProtocolObject::from_retained(item)
            })
            .collect();
        let board = test_board();
        board.clearContents();
        assert!(board.writeObjects(&NSArray::from_retained_slice(&items)));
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
                let kind = kind.to_string();
                TYPES
                    .iter()
                    .any(|(known, name)| *known == kind && *name != PAGES_TYPE)
            })
        })
    }

    /// The types `board` offers, by the names `choose` knows.
    fn offered(board: &NSPasteboard) -> Vec<&'static str> {
        let offered: Vec<String> = board
            .types()
            .map(|types| types.iter().map(|kind| kind.to_string()).collect())
            .unwrap_or_default();
        TYPES
            .iter()
            .filter(|(kind, _)| offered.iter().any(|offered| offered == kind))
            .map(|(_, name)| *name)
            .collect()
    }

    /// The pasteboard that holds files copied in Finder.
    #[derive(Debug, Clone)]
    pub struct CopiedFiles(String);

    /// Whether files are the latest thing copied. A picture that comes with
    /// its file, as Cove's own Copy Image gives, is a picture; but Finder
    /// adds the file's icon, which macOS offers as a TIFF as well.
    pub fn copied_files() -> Option<CopiedFiles> {
        let board = board();
        let names = offered(&board);
        let has = |name| names.contains(&name);
        let picture = !has(FILE_ICON) && names.iter().any(|name| name.starts_with("image/"));
        (has("text/uri-list") && !has(PAGES_TYPE) && !picture)
            .then(|| CopiedFiles(board.name().to_string()))
    }

    impl CopiedFiles {
        /// Where the files are now. Away from the UI thread, as `read` is.
        pub fn paths(&self) -> Vec<PathBuf> {
            let _turn = prev_store::paths::ISOLATED_FOR_TESTS.then(Turn::take);
            let board = NSPasteboard::pasteboardWithName(&NSString::from_str(&self.0));
            crate::dnd_macos::read_file_urls(&board)
                .iter()
                .filter_map(|uri| crate::dialog::file_uri_to_path(uri))
                .collect()
        }
    }

    /// Reads the pasteboard. The general pasteboard may be read from any
    /// thread.
    pub fn read() -> Result<Clip, String> {
        let board = board();
        Ok(choose(&offered(&board), |name| {
            pasteboard_type(name)
                .and_then(|kind| board.dataForType(&NSString::from_str(kind)))
                .map(|data| data.to_vec())
                .unwrap_or_default()
        }))
    }

    /// Marks pages as the latest thing copied, replacing what the
    /// pasteboard held.
    pub fn mark_pages() -> Result<(), String> {
        let board = board();
        board.clearContents();
        let kind = NSString::from_str(pasteboard_type(PAGES_TYPE).unwrap_or_default());
        board
            .setString_forType(&NSString::from_str("pages"), &kind)
            .then_some(())
            .ok_or_else(|| crate::fl!("app-copy-failed"))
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

    pub(super) fn ask_item(
        draft: &crate::ask::Draft,
    ) -> Result<Retained<NSPasteboardItem>, String> {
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

    pub(super) fn write_item(
        board: &NSPasteboard,
        item: Retained<NSPasteboardItem>,
    ) -> Result<(), String> {
        let objects = NSArray::from_slice(&[ProtocolObject::from_ref(&*item)]);
        board.clearContents();
        board
            .writeObjects(&objects)
            .then_some(())
            .ok_or_else(|| crate::fl!("app-copy-failed"))
    }

    pub(super) fn image_pasteboard_item(
        path: Option<&Path>,
        png: &[u8],
    ) -> Result<Retained<NSPasteboardItem>, String> {
        let item = NSPasteboardItem::new();
        let data = NSData::with_bytes(png);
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
        let png = png_bytes(bitmap.width, bitmap.height, &bitmap.pixels)?;
        write_item(&board(), image_pasteboard_item(None, &png)?)
    }

    thread_local! {
        static COPIES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    }

    /// When a copy that is still being made was asked for. Whatever was
    /// copied after that, here or in another app, is what Paste should give.
    #[derive(Debug, Clone, Copy)]
    pub struct CopyTurn {
        number: u64,
        board: isize,
    }

    impl CopyTurn {
        pub fn begin() -> Self {
            COPIES.set(COPIES.get() + 1);
            Self {
                number: COPIES.get(),
                board: board().changeCount(),
            }
        }

        fn is_latest(self) -> bool {
            self.number == COPIES.get() && self.board == board().changeCount()
        }
    }

    /// Copies a finished PNG, unless something was copied since `turn` began.
    /// When `path` exists on disk, the same pasteboard item also has its
    /// `public.file-url`, so apps expecting pixels paste the PNG while Finder
    /// pastes the file itself.
    pub fn copy_png(path: Option<&Path>, png: &[u8], turn: CopyTurn) -> Result<(), String> {
        if !turn.is_latest() {
            return Ok(());
        }
        write_item(&board(), image_pasteboard_item(path, png)?)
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

    #[test]
    fn figure_and_external_ask_decode_on_the_macos_pasteboard_with_white_paper() {
        use objc2_app_kit::NSBitmapImageRep;
        use objc2_foundation::NSString;
        let figure = FigureData::encode(Bitmap {
            width: 3,
            height: 1,
            pixels: vec![0, 0, 0, 255, 0, 0, 0, 128, 0, 0, 0, 0],
        })
        .unwrap();
        let board = test_board();
        for ask in [false, true] {
            if ask {
                copy_ask(&crate::ask::Draft {
                    text: "[Figure]".into(),
                    image: Some(figure.clone()),
                })
                .unwrap();
            } else {
                copy_figure(&figure).unwrap();
            }
            assert!(
                board
                    .dataForType(&NSString::from_str("public.utf8-plain-text"))
                    .is_none()
            );
            for kind in ["public.png", "public.tiff"] {
                let bytes = board.dataForType(&NSString::from_str(kind)).unwrap();
                let rep = NSBitmapImageRep::imageRepWithData(&bytes)
                    .expect("AppKit decodes this representation");
                assert_eq!((rep.pixelsWide(), rep.pixelsHigh()), (3, 1));
                assert!(!rep.bitmapData().is_null());
                assert_eq!(rep.colorAtX_y(2, 0).unwrap().alphaComponent(), 1.);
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
                let rgba = image::load_from_memory(&bytes.to_vec()).unwrap().to_rgba8();
                assert_eq!(
                    rgba.into_raw(),
                    [0, 0, 0, 255, 127, 127, 127, 255, 255, 255, 255, 255]
                );
            }
        }
        copy_ask(&crate::ask::Draft::text("exact αβ".into())).unwrap();
        assert!(
            board
                .dataForType(&NSString::from_str("public.png"))
                .is_none()
        );
        assert_eq!(
            board
                .stringForType(&NSString::from_str("public.utf8-plain-text"))
                .unwrap()
                .to_string(),
            "exact αβ"
        );
    }

    #[test]
    fn copied_pages_come_first() {
        let clip = choose(&[PAGES_TYPE, TEXT_TYPE], |_| b"pages".to_vec());
        assert!(matches!(clip, Clip::Pages));
    }

    #[test]
    fn images_come_before_text() {
        let clip = choose(&[TEXT_TYPE, "image/png"], |kind| match kind {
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
        let clip = choose(&[TEXT_TYPE], |_| b"Hello there".to_vec());
        assert!(matches!(clip, Clip::Text(text) if text == "Hello there"));
        let clip = choose(&[TEXT_TYPE], |_| b"   ".to_vec());
        assert!(matches!(clip, Clip::Nothing));
        assert!(matches!(choose(&[], |_| Vec::new()), Clip::Nothing));
    }

    #[test]
    fn copied_image_files_paste_as_images() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("copied.png");
        std::fs::write(&path, png()).unwrap();
        let named = String::from_utf8(crate::drag::uri_list(&path)).unwrap();
        // Finder names the file by its id instead.
        let url = objc2_foundation::NSString::from_str(&path.display().to_string());
        let by_id = objc2_foundation::NSURL::fileURLWithPath(&url)
            .fileReferenceURL()
            .and_then(|url| url.absoluteString())
            .unwrap()
            .to_string();
        assert!(by_id.contains("/.file/id="), "{by_id}");
        for uris in [named, by_id] {
            let clip = choose(&["text/uri-list", TEXT_TYPE], |kind| match kind {
                "text/uri-list" => uris.clone().into_bytes(),
                _ => path.display().to_string().into_bytes(),
            });
            assert!(matches!(clip, Clip::Image(_)), "{uris}");
        }
    }

    #[test]
    fn copy_image_file_item_carries_both_png_and_file_url() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.png");
        std::fs::write(&path, png()).unwrap();
        let item = mac::image_pasteboard_item(Some(&path), &png()).unwrap();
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

        let pixels_only = mac::image_pasteboard_item(None, &png()).unwrap();
        let only_types: Vec<String> = pixels_only.types().iter().map(|t| t.to_string()).collect();
        assert!(only_types.iter().any(|t| t == "public.png"));
        assert!(!only_types.iter().any(|t| t == "public.file-url"));
    }
}

#[cfg(test)]
mod menu_tests;
