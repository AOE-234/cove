//! Drag and drop, both ways: what drops onto prev bring, in the types
//! Paste reads, and the drags prev starts, of pages, text and images.
//! The AppKit side is in `dnd`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[path = "drag_files.rs"]
mod files;
pub use files::{clean_up, temp_file};

use crate::dnd;
pub use crate::dnd::{Action, DragEvent, Icon};
use prev_pdf::engine::Bitmap;

use crate::paste::{IMAGE_TYPES, PAGES_TYPE, TEXT_TYPE};

/// Largest side of a drag's preview image, in pixels.
const ICON_SIDE: u32 = 128;

/// Set while a drag of page thumbnails is under way inside a window, so
/// the app reports the pointer leaving the window, where the drag becomes
/// one other windows and apps can take; and while an image annotation
/// moves on an image's markup, which may be let go over the sidebar.
pub static WATCH_POINTER: AtomicBool = AtomicBool::new(false);

pub fn watch_pointer(watch: bool) {
    WATCH_POINTER.store(watch, Ordering::Relaxed);
}

pub fn watching_pointer() -> bool {
    WATCH_POINTER.load(Ordering::Relaxed)
}

/// Largest image fetched for a drop that brings only its web address.
const MAX_DOWNLOAD: u64 = 64 << 20;

/// The types drops are taken in, most preferred first: prev's pages,
/// images, files, raw PDFs, then text.
pub fn accepted_types() -> Vec<String> {
    std::iter::once(PAGES_TYPE)
        .chain(IMAGE_TYPES.iter().map(|(kind, _)| *kind))
        .chain([dnd::URI_LIST_MIME, "application/pdf", TEXT_TYPE])
        .map(str::to_owned)
        .collect()
}

/// What a drop brought.
#[derive(Debug, Clone)]
pub enum Dropped {
    /// Pages dragged from a prev window, as a PDF.
    Pages(Arc<Vec<u8>>),
    Image(Bitmap),
    Files(Vec<PathBuf>),
    Text(String),
    Nothing,
}

/// Reads dropped `data` of type `mime`. Decoding images takes a moment;
/// run it off the UI thread.
pub fn decode(mime: &str, data: Vec<u8>) -> Dropped {
    if mime == PAGES_TYPE || mime == "application/pdf" {
        return Dropped::Pages(Arc::new(data));
    }
    if let Some((_, format)) = IMAGE_TYPES.iter().find(|(kind, _)| *kind == mime) {
        return crate::paste::decode(&data, *format).map_or(Dropped::Nothing, Dropped::Image);
    }
    if mime == dnd::URI_LIST_MIME {
        let uris = dnd::parse_uri_list(&String::from_utf8_lossy(&data));
        let paths: Vec<PathBuf> = uris
            .iter()
            .filter_map(|uri| crate::dialog::file_uri_to_path(uri))
            .collect();
        if !paths.is_empty() {
            return Dropped::Files(paths);
        }
        // A picture from a web page that comes only as its address is
        // fetched; other addresses, or pictures that cannot be fetched,
        // arrive as text.
        let Some(uri) = uris.iter().find(|uri| is_web(uri)) else {
            return Dropped::Nothing;
        };
        return web_image(uri)
            .map(file_contents)
            .filter(|dropped| !matches!(dropped, Dropped::Nothing))
            .unwrap_or_else(|| Dropped::Text(uri.clone()));
    }
    if mime.starts_with("text/plain") {
        let text = String::from_utf8_lossy(&data).replace("\r\n", "\n");
        if !text.trim().is_empty() {
            return Dropped::Text(text);
        }
    }
    Dropped::Nothing
}

/// Reads a drop of images that join an image window, which takes them as
/// files: a file stays itself, and a picture from a web page is saved to the
/// Downloads folder first, as a browser would save it. Pages and text are
/// read as in `decode`.
pub fn decode_as_file(mime: &str, data: Vec<u8>) -> Dropped {
    decode_as_file_in(mime, data, &downloads_dir())
}

fn decode_as_file_in(mime: &str, data: Vec<u8>, folder: &Path) -> Dropped {
    let saved = |name: &str, bytes: &[u8]| {
        save_in(folder, name, bytes).map_or(Dropped::Nothing, |path| Dropped::Files(vec![path]))
    };
    if let Some((_, format)) = IMAGE_TYPES.iter().find(|(kind, _)| *kind == mime) {
        let extension = format.name().to_ascii_lowercase();
        return saved(&format!("Dropped image.{extension}"), &data);
    }
    if mime == dnd::URI_LIST_MIME {
        let uris = dnd::parse_uri_list(&String::from_utf8_lossy(&data));
        if uris.iter().any(|uri| uri.starts_with("file://")) {
            return decode(mime, data);
        }
        let Some(uri) = uris.iter().find(|uri| is_web(uri)) else {
            return Dropped::Nothing;
        };
        let Some(bytes) = web_image(uri) else {
            return Dropped::Text(uri.clone());
        };
        if !matches!(
            file_contents(bytes.clone()),
            Dropped::Image(_) | Dropped::Pages(_)
        ) {
            return Dropped::Text(uri.clone());
        }
        let name = web_name(uri);
        return saved(&name, &bytes);
    }
    decode(mime, data)
}

/// A file name for what `uri` points at: its last path segment.
fn web_name(uri: &str) -> String {
    let path = uri.split(['?', '#']).next().unwrap_or(uri);
    let last = path.rsplit('/').next().unwrap_or_default();
    let decoded = crate::dialog::file_uri_to_path(&format!("file:///{last}")).and_then(|path| {
        path.file_name()
            .map(|name| name.to_string_lossy().into_owned())
    });
    decoded
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "Dropped image".to_owned())
}

/// `~/Downloads`, or the home folder.
fn downloads_dir() -> PathBuf {
    let home = prev_store::paths::home().unwrap_or_else(std::env::temp_dir);
    let downloads = home.join("Downloads");
    if downloads.is_dir() { downloads } else { home }
}

/// Saves `bitmap` as a PNG named `name` in the Downloads folder, for a
/// picture that joins an image window.
pub fn save_picture(name: &str, bitmap: &Bitmap) -> Option<PathBuf> {
    save_in(&downloads_dir(), &format!("{name}.png"), &png(bitmap)?)
}

/// Writes `bytes` as `name` in `folder`, numbering the name if a file has
/// it already. The write refuses to replace anything, so a file that another
/// program puts at the chosen name in the meantime is never overwritten; the
/// next number is tried instead.
fn save_in(folder: &Path, name: &str, bytes: &[u8]) -> Option<PathBuf> {
    let name = sanitize(name);
    let name = Path::new(&name);
    let stem = name.file_stem()?.to_string_lossy().into_owned();
    let extension = name
        .extension()
        .map(|ext| ext.to_string_lossy().into_owned());
    let named = |number: usize| {
        let stem = if number == 1 {
            stem.clone()
        } else {
            format!("{stem} ({number})")
        };
        match &extension {
            Some(extension) => folder.join(format!("{stem}.{extension}")),
            None => folder.join(stem),
        }
    };
    for path in (1..=MAX_NUMBERED_NAMES).map(named) {
        match prev_store::atomic::write_create_new(&path, bytes) {
            Ok(_) => return Some(path),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => return None,
        }
    }
    None
}

/// How many numbered names `save_in` tries before it gives up.
const MAX_NUMBERED_NAMES: usize = 10_000;

/// What the contents of a fetched file are: an image, or a PDF's pages.
fn file_contents(data: Vec<u8>) -> Dropped {
    let header = &data[..data.len().min(64)];
    match crate::filetype::detect(header, None) {
        Some(crate::filetype::FileKind::Image(format)) => {
            crate::paste::decode(&data, format).map_or(Dropped::Nothing, Dropped::Image)
        }
        Some(crate::filetype::FileKind::Pdf) => Dropped::Pages(Arc::new(data)),
        _ => Dropped::Nothing,
    }
}

fn is_web(uri: &str) -> bool {
    uri.starts_with("https://") || uri.starts_with("http://")
}

/// Extensions of the pictures and documents worth fetching from a web
/// address; other addresses are links, kept as text.
const WEB_EXTENSIONS: [&str; 11] = [
    "png", "jpg", "jpeg", "gif", "webp", "avif", "bmp", "tif", "tiff", "heic", "pdf",
];

/// The contents at `uri` when its name says it is a picture (or a PDF).
fn web_image(uri: &str) -> Option<Vec<u8>> {
    let name = web_name(uri);
    let extension = Path::new(&name).extension()?.to_str()?.to_ascii_lowercase();
    WEB_EXTENSIONS
        .contains(&extension.as_str())
        .then(|| download(uri))
        .flatten()
}

/// Fetches `url` with the Mac's own curl, within a time and size.
fn download(url: &str) -> Option<Vec<u8>> {
    let output = std::process::Command::new("/usr/bin/curl")
        .args(["--disable", "--proto", "=http,https"])
        .args(["--silent", "--fail", "--location", "--max-time", "20"])
        .args(["--max-filesize", &MAX_DOWNLOAD.to_string(), "--", url])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    (output.status.success() && !output.stdout.is_empty()).then_some(output.stdout)
}

/// Starts a drag of `data`, each type with its bytes, from where the
/// pointer button is held. False when it could not start.
pub fn start(data: Vec<(String, Vec<u8>)>, icon: Option<Icon>, allow_move: bool) -> bool {
    dnd::start_drag(dnd::Drag {
        data,
        icon,
        allow_move,
        cove_only: false,
    })
}

/// Starts a drag of the open file at `path`. Unless it is `whole`, holding
/// all its window shows, only Cove can take it, as the open document itself.
pub fn start_file(path: &Path, icon: Option<Icon>, whole: bool) -> bool {
    dnd::start_drag(dnd::Drag {
        data: file_data(path),
        icon,
        allow_move: false,
        cove_only: !whole,
    })
}

/// How to ask for a save: the shortcut as set, or the menu without one.
pub fn how_to_save() -> String {
    match crate::ui::shortcuts::label(crate::ui::shortcuts::Action::Save) {
        Some(key) => crate::fl!("drag-press", key = key),
        None => crate::fl!("drag-choose-save"),
    }
}

/// `bitmap` as a PNG, for dragging images out.
pub fn png(bitmap: &Bitmap) -> Option<Vec<u8>> {
    let image = image::RgbaImage::from_raw(bitmap.width, bitmap.height, bitmap.pixels.clone())?;
    let mut png = Vec::new();
    image
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .ok()?;
    Some(png)
}

/// A preview of an RGBA image for under the pointer, scaled down to fit
/// `ICON_SIDE`, held near its middle.
pub fn icon(width: u32, height: u32, rgba: &[u8]) -> Option<Icon> {
    let image = image::RgbaImage::from_raw(width, height, rgba.to_vec())?;
    let scale = (ICON_SIDE as f32 / width.max(height).max(1) as f32).min(1.0);
    let (width, height) = (
        ((width as f32 * scale).round() as u32).max(1),
        ((height as f32 * scale).round() as u32).max(1),
    );
    let small = image::imageops::thumbnail(&image, width, height);
    // Slightly see-through, as drag previews are.
    let mut rgba = small.into_raw();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel[3] = (u16::from(pixel[3]) * 220 / 255) as u8;
    }
    Some(Icon {
        width,
        height,
        rgba,
        hotspot: (width as i32 / 2, height as i32 / 2),
        count: None,
        page: None,
    })
}

/// A preview from an iced image handle made of RGBA pixels.
pub fn icon_from_handle(handle: &iced::widget::image::Handle) -> Option<Icon> {
    match handle {
        iced::widget::image::Handle::Rgba {
            width,
            height,
            pixels,
            ..
        } => icon(*width, *height, pixels),
        _ => None,
    }
}

/// The native page drag uses the same paper stack as the in-window ghost.
pub fn page_icon(
    previews: &[Option<&iced::widget::image::Handle>],
    count: usize,
    label: String,
    ratio: f32,
    theme: &iced::Theme,
) -> Icon {
    let (width, height) = if ratio >= 1. {
        (
            ICON_SIDE,
            ((ICON_SIDE as f32 / ratio).round() as u32).max(1),
        )
    } else {
        (
            ((ICON_SIDE as f32 * ratio).round() as u32).max(1),
            ICON_SIDE,
        )
    };
    page_card_icon(
        previews.first().copied().flatten(),
        count,
        label,
        width,
        height,
        theme,
    )
}

/// Rasterize the front at the requested dimensions. The back cards use
/// plain paper, so only the first preview contributes pixels.
pub fn page_card_icon(
    preview: Option<&iced::widget::image::Handle>,
    count: usize,
    label: String,
    width: u32,
    height: u32,
    theme: &iced::Theme,
) -> Icon {
    use iced::widget::image::Handle;

    let rgba = preview
        .and_then(|handle| match handle {
            Handle::Rgba {
                width,
                height,
                pixels,
                ..
            } => image::RgbaImage::from_raw(*width, *height, pixels.to_vec()),
            _ => None,
        })
        .map(|image| image::imageops::thumbnail(&image, width, height).into_raw());
    let label = rgba.is_none().then_some(label);
    Icon {
        width,
        height,
        rgba: rgba.unwrap_or_default(),
        hotspot: (width as i32 / 2, (height as f32 * 0.4).round() as i32),
        count: (count > 1).then_some(count),
        page: Some(crate::dnd::PageDragAppearance {
            colors: crate::ui::reading::drag_ghost_colors(theme),
            hint: crate::ui::reading::paper_hint(theme),
            label,
        }),
    }
}

/// Where files for drags are written: the cache folder, else the temporary
/// folder.
pub fn drag_folder() -> PathBuf {
    let process = format!("prev-drag-{}", std::process::id());
    #[cfg(test)]
    return std::env::temp_dir().join(process);
    #[cfg(not(test))]
    match prev_store::paths::cache_dir() {
        Some(cache) => cache.join("drag").join(process),
        None => std::env::temp_dir().join(process),
    }
}

pub fn sanitize(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|character| {
            if matches!(character, '/' | '\\' | ':') || character.is_control() {
                '-'
            } else {
                character
            }
        })
        .collect();
    match name.trim() {
        "" | "." | ".." => "Untitled".to_owned(),
        name => name.to_owned(),
    }
}

/// A `text/uri-list` naming `path`.
pub fn uri_list(path: &Path) -> Vec<u8> {
    let mut uri = String::from("file://");
    for &byte in path.as_os_str().as_encoded_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => {
                uri.push(byte as char)
            }
            _ => uri.push_str(&format!("%{byte:02X}")),
        }
    }
    uri.push_str("\r\n");
    uri.into_bytes()
}

/// The data for dragging a file: its path only, so Finder copies the
/// file itself rather than saving its contents anew.
pub fn file_data(path: &Path) -> Vec<(String, Vec<u8>)> {
    vec![(dnd::URI_LIST_MIME.to_owned(), uri_list(path))]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_are_read_by_type() {
        assert!(matches!(
            decode(PAGES_TYPE, b"%PDF".to_vec()),
            Dropped::Pages(_)
        ));
        assert!(
            matches!(decode("text/plain;charset=utf-8", b"Hi\r\nthere".to_vec()), Dropped::Text(text) if text == "Hi\nthere")
        );
        assert!(matches!(
            decode("text/plain", b"  ".to_vec()),
            Dropped::Nothing
        ));
        let files = decode(
            dnd::URI_LIST_MIME,
            b"file:///tmp/a%20b.png\r\nhttps://example.com/x.png\r\n".to_vec(),
        );
        assert!(matches!(files, Dropped::Files(paths) if paths == [PathBuf::from("/tmp/a b.png")]));
        // A link that is no picture arrives as its address.
        assert!(matches!(
            decode(dnd::URI_LIST_MIME, b"https://example.com\r\n".to_vec()),
            Dropped::Text(text) if text == "https://example.com"
        ));
        assert!(matches!(
            decode("image/png", b"not a png".to_vec()),
            Dropped::Nothing
        ));
    }

    #[test]
    fn fetched_file_contents_are_read_by_what_they_are() {
        let image = image::RgbaImage::from_pixel(2, 2, image::Rgba([9, 8, 7, 255]));
        let mut png = Vec::new();
        image
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        assert!(matches!(file_contents(png), Dropped::Image(bitmap) if bitmap.width == 2));
        let pdf = file_contents(b"%PDF-1.7\n".to_vec());
        assert!(matches!(pdf, Dropped::Pages(_)));
        assert!(matches!(file_contents(b"hello".to_vec()), Dropped::Nothing));
    }

    #[test]
    fn pictures_taken_as_files_are_saved() {
        let folder = tempfile::tempdir().unwrap();
        let image = image::RgbaImage::from_pixel(2, 2, image::Rgba([9, 8, 7, 255]));
        let mut png = Vec::new();
        image
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let first = decode_as_file_in("image/png", png.clone(), folder.path());
        let second = decode_as_file_in("image/png", png, folder.path());
        let path = |dropped: Dropped| match dropped {
            Dropped::Files(mut paths) => paths.remove(0),
            other => panic!("expected a file, got {other:?}"),
        };
        assert_eq!(path(first), folder.path().join("Dropped image.png"));
        assert_eq!(path(second), folder.path().join("Dropped image (2).png"));
        // Files stay where they are; text and pages are as in `decode`.
        let local = decode_as_file_in(
            dnd::URI_LIST_MIME,
            b"file:///tmp/a.png\r\n".to_vec(),
            folder.path(),
        );
        assert!(matches!(local, Dropped::Files(paths) if paths == [PathBuf::from("/tmp/a.png")]));
        assert!(matches!(
            decode_as_file_in("text/plain", b"hi".to_vec(), folder.path()),
            Dropped::Text(_)
        ));
        assert_eq!(
            web_name("https://example.com/a/My%20moon.png?size=2"),
            "My moon.png"
        );
        assert_eq!(web_name("https://example.com/"), "Dropped image");
    }

    #[test]
    fn a_taken_name_moves_to_the_next_free_number() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("moon.png"), b"first").unwrap();
        std::fs::write(folder.path().join("moon (2).png"), b"second").unwrap();
        let saved = save_in(folder.path(), "moon.png", b"third").unwrap();
        assert_eq!(saved, folder.path().join("moon (3).png"));
        assert_eq!(std::fs::read(&saved).unwrap(), b"third");
        assert_eq!(
            std::fs::read(folder.path().join("moon.png")).unwrap(),
            b"first"
        );
        assert_eq!(
            std::fs::read(folder.path().join("moon (2).png")).unwrap(),
            b"second"
        );
    }

    #[test]
    fn web_images_are_fetched_when_only_their_address_comes() {
        // Nothing listens on port 9: the address arrives as text.
        let dropped = decode(
            dnd::URI_LIST_MIME,
            b"http://127.0.0.1:9/none.png\r\n".to_vec(),
        );
        assert!(matches!(dropped, Dropped::Text(text) if text == "http://127.0.0.1:9/none.png"));
        // Links to pages are not fetched at all.
        let link = decode(
            dnd::URI_LIST_MIME,
            b"https://example.com/article\r\n".to_vec(),
        );
        assert!(matches!(link, Dropped::Text(text) if text == "https://example.com/article"));
        assert!(is_web("https://example.com/a.png") && !is_web("file:///a.png"));
    }

    #[test]
    fn file_uris_round_trip() {
        let path = Path::new("/tmp/My pages (2).pdf");
        let list = String::from_utf8(uri_list(path)).unwrap();
        assert_eq!(list, "file:///tmp/My%20pages%20%282%29.pdf\r\n");
        let uri = dnd::parse_uri_list(&list).remove(0);
        assert_eq!(crate::dialog::file_uri_to_path(&uri).as_deref(), Some(path));
    }

    #[test]
    fn icons_fit_and_center() {
        let icon = icon(400, 200, &vec![255; 400 * 200 * 4]).unwrap();
        assert_eq!((icon.width, icon.height), (128, 64));
        assert_eq!(icon.hotspot, (64, 32));
        assert_eq!(icon.rgba[3], 220);
    }
}
