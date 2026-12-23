//! Windows' clipboard: Cove's own mark for copied pages, pictures, copied
//! files and text.

use std::path::Path;

use prev_pdf::engine::Bitmap;
use prev_windows::clipboard::{self, Clipboard, FILES, Format, PICTURE, TEXT, format};

use prev_image::ImageFormat;

use super::{Clip, PAGES_TYPE, decode, photo_file, png_bytes};

type Forms = Vec<(Format, Vec<u8>)>;

thread_local! {
    /// What a test thread copied. Tests must not read or replace the
    /// person's own clipboard, nor each other's.
    static TEST: std::cell::RefCell<Forms> = const { std::cell::RefCell::new(Vec::new()) };
    static TEST_COPIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

const TESTING: bool = prev_store::paths::ISOLATED_FOR_TESTS;

fn offers(kind: Format) -> bool {
    if TESTING {
        TEST.with_borrow(|forms| forms.iter().any(|(known, _)| *known == kind))
    } else {
        clipboard::offers(kind)
    }
}

fn replace(forms: Forms) -> Result<(), String> {
    if TESTING {
        TEST.set(forms);
        TEST_COPIES.set(TEST_COPIES.get() + 1);
        return Ok(());
    }
    let failed =
        |error: std::io::Error| crate::fl!("app-clipboard-open-failed", error = error.to_string());
    let forms: Vec<_> = forms
        .iter()
        .map(|(kind, bytes)| (*kind, bytes.as_slice()))
        .collect();
    Clipboard::open()
        .map_err(failed)?
        .replace(&forms)
        .map_err(|_| crate::fl!("app-copy-failed"))
}

/// What a test copied, in one kind; a plain picture as a BMP file.
#[cfg(any(test, feature = "test-support"))]
pub fn test_board(kind: &str) -> Option<Vec<u8>> {
    let kind = match kind {
        PAGES_TYPE => format(PAGES_TYPE),
        "image/png" => format("PNG"),
        "image/bmp" => PICTURE,
        "text/uri-list" => FILES,
        "text/plain;charset=utf-8" => TEXT,
        _ => return None,
    };
    let bytes = TEST.with_borrow(|forms| {
        forms
            .iter()
            .find(|(known, _)| *known == kind)
            .map(|(_, bytes)| bytes.clone())
    })?;
    if kind == PICTURE {
        bmp_file(&bytes)
    } else {
        Some(bytes)
    }
}

/// How many times a test copied something.
#[cfg(any(test, feature = "test-support"))]
pub fn test_copies() -> usize {
    TEST_COPIES.get()
}

pub fn can_paste_markup() -> bool {
    offers(TEXT) || offers(PICTURE) || offers(format("PNG"))
}

/// Reads the clipboard: Cove's copied pages, then a picture, a photo copied
/// in File Explorer, then text. Another program may hold it for a moment, so
/// not on the window's thread.
pub fn read() -> Result<Clip, String> {
    let shut = std::cell::Cell::new(None);
    // Open only while one kind is copied: other programs would wait for the
    // clipboard while a picture is decoded or a copied file is read.
    let fetch = |kind: Format| {
        if TESTING {
            return TEST.with_borrow(|forms| {
                let form = forms.iter().find(|(known, _)| *known == kind);
                form.map(|(_, bytes)| bytes.clone())
            });
        }
        if !offers(kind) {
            return None;
        }
        match Clipboard::open() {
            Ok(open) => open.read(kind),
            Err(error) => {
                shut.set(Some(error));
                None
            }
        }
    };
    // Programs offer a picture as PNG, which keeps its clear parts, beside
    // the plain kind.
    let picture = || {
        fetch(format("PNG"))
            .and_then(|png| decode(&png, ImageFormat::Png))
            .or_else(|| decode(&bmp_file(&fetch(PICTURE)?)?, ImageFormat::Bmp))
            .or_else(|| photo_file(clipboard::files_in(&fetch(FILES)?).first()?))
    };
    let text = || {
        let text = clipboard::text_in(&fetch(TEXT)?);
        (!text.trim().is_empty()).then_some(text)
    };
    let clip = if offers(format(PAGES_TYPE)) {
        Clip::Pages
    } else if let Some(bitmap) = picture() {
        Clip::Image(bitmap)
    } else {
        text().map_or(Clip::Nothing, Clip::Text)
    };
    match shut.take() {
        Some(error) => Err(crate::fl!(
            "app-clipboard-open-failed",
            error = error.to_string()
        )),
        None => Ok(clip),
    }
}

/// Marks pages as the latest thing copied, replacing what the clipboard
/// held.
pub fn mark_pages() -> Result<(), String> {
    replace(vec![(format(PAGES_TYPE), b"pages".to_vec())])
}

pub fn copy_ask(draft: &crate::ask::Draft) -> Result<(), String> {
    match &draft.image {
        Some(image) => copy_figure(image),
        None => replace(vec![(TEXT, clipboard::text(&draft.text))]),
    }
}

pub fn copy_figure(data: &super::FigureData) -> Result<(), String> {
    replace(vec![
        (format("PNG"), data.png.to_vec()),
        (PICTURE, data.dib.to_vec()),
    ])
}

/// Copies `bitmap`, replacing what the clipboard held.
pub fn copy_image(bitmap: &Bitmap) -> Result<(), String> {
    copy_image_file(None, bitmap)
}

/// Copies `bitmap` and, when `path` is there, the file too, so programs
/// that want a picture paste the picture and Explorer pastes the file.
pub fn copy_image_file(path: Option<&Path>, bitmap: &Bitmap) -> Result<(), String> {
    let mut forms = vec![(format("PNG"), png_bytes(bitmap)?), (PICTURE, dib(bitmap))];
    if let Some(path) = path.filter(|path| !crate::recents::gone(path)) {
        forms.push((FILES, clipboard::files(&[path])));
    }
    replace(forms)
}

/// A BMP file from a picture on the clipboard, which is the file without
/// its first 14 bytes.
pub(crate) fn bmp_file(dib: &[u8]) -> Option<Vec<u8>> {
    let number = |at: usize| Some(u32::from_le_bytes(dib.get(at..at + 4)?.try_into().ok()?));
    let header = number(0)? as usize;
    let bits = u16::from_le_bytes(dib.get(14..16)?.try_into().ok()?);
    let compression = number(16)?;
    let palette = match number(32)? as usize {
        0 if bits <= 8 => (1 << bits) * 4,
        colors => colors.checked_mul(4)?,
    };
    // A short header is followed by three numbers saying where each colour
    // is in a pixel; a longer one holds them.
    let masks = if compression == 3 && header == 40 {
        12
    } else {
        0
    };
    let start = 14usize
        .checked_add(header)?
        .checked_add(palette)?
        .checked_add(masks)?;
    let mut file = Vec::with_capacity(14 + dib.len());
    file.extend_from_slice(b"BM");
    file.extend_from_slice(&u32::try_from(14 + dib.len()).ok()?.to_le_bytes());
    file.extend_from_slice(&[0; 4]);
    file.extend_from_slice(&u32::try_from(start).ok()?.to_le_bytes());
    file.extend_from_slice(dib);
    Some(file)
}

/// `bitmap` as a picture for the clipboard: 32 bits to the pixel, bottom
/// row first.
pub(crate) fn dib(bitmap: &Bitmap) -> Vec<u8> {
    let row = bitmap.width as usize * 4;
    let mut dib = Vec::with_capacity(40 + bitmap.pixels.len());
    dib.extend_from_slice(&40u32.to_le_bytes());
    dib.extend_from_slice(&bitmap.width.to_le_bytes());
    dib.extend_from_slice(&bitmap.height.to_le_bytes());
    dib.extend_from_slice(&1u16.to_le_bytes());
    dib.extend_from_slice(&32u16.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());
    dib.extend_from_slice(&(bitmap.pixels.len() as u32).to_le_bytes());
    dib.extend_from_slice(&[0; 16]);
    for row in bitmap.pixels.chunks_exact(row.max(4)).rev() {
        for &[r, g, b, a] in row.as_chunks::<4>().0 {
            dib.extend_from_slice(&[b, g, r, a]);
        }
    }
    dib
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bitmap() -> Bitmap {
        Bitmap {
            width: 2,
            height: 2,
            pixels: vec![255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 9, 9, 9, 255],
        }
    }

    #[test]
    fn a_picture_comes_back_from_the_plain_kind_the_right_way_up() {
        let file = bmp_file(&dib(&bitmap())).unwrap();
        let read = super::super::decode(&file, prev_image::ImageFormat::Bmp).unwrap();
        assert_eq!((read.width, read.height), (2, 2));
        assert_eq!(&read.pixels[..3], &[255, 0, 0]);
        assert_eq!(&read.pixels[12..15], &[9, 9, 9]);
        assert!(bmp_file(&[1, 2, 3]).is_none());
    }

    #[test]
    fn a_figure_has_white_paper_in_both_kinds() {
        let figure = super::super::FigureData::encode(Bitmap {
            width: 3,
            height: 1,
            pixels: vec![0, 0, 0, 255, 0, 0, 0, 128, 0, 0, 0, 0],
        })
        .unwrap();
        let ask = crate::ask::Draft {
            text: "[Figure]".into(),
            image: Some(figure.clone()),
        };
        for copy in [copy_figure(&figure), copy_ask(&ask)] {
            copy.unwrap();
            assert!(test_board("text/plain;charset=utf-8").is_none());
            for (kind, format) in [
                ("image/png", prev_image::ImageFormat::Png),
                ("image/bmp", prev_image::ImageFormat::Bmp),
            ] {
                let read = super::super::decode(&test_board(kind).unwrap(), format).unwrap();
                assert_eq!((read.width, read.height), (3, 1));
                assert_eq!(
                    read.pixels,
                    [0, 0, 0, 255, 127, 127, 127, 255, 255, 255, 255, 255]
                );
            }
        }
    }

    #[test]
    fn a_copied_photo_pastes_as_a_picture_and_as_its_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("photo.png");
        std::fs::write(&path, "png").unwrap();
        copy_image_file(Some(&path), &bitmap()).unwrap();
        let files = clipboard::files_in(&test_board("text/uri-list").unwrap());
        assert_eq!(files, [path]);
        let Ok(Clip::Image(read)) = read() else {
            panic!("expected a picture");
        };
        assert_eq!(read.pixels, bitmap().pixels);
        copy_ask(&crate::ask::Draft::text("exact αβ".into())).unwrap();
        assert!(matches!(super::read(), Ok(Clip::Text(text)) if text == "exact αβ"));
        mark_pages().unwrap();
        assert!(matches!(super::read(), Ok(Clip::Pages)));
        assert!(!can_paste_markup());
    }

    #[test]
    fn paste_takes_pages_then_a_picture_then_a_photos_file_then_text() {
        let folder = tempfile::tempdir().unwrap();
        let photo = folder.path().join("copied.png");
        std::fs::write(&photo, png_bytes(&bitmap()).unwrap()).unwrap();
        let text = (TEXT, clipboard::text("caption"));
        let file = (FILES, clipboard::files(&[&photo]));
        let small = Bitmap {
            width: 1,
            height: 1,
            pixels: vec![5; 4],
        };
        let png = (format("PNG"), png_bytes(&small).unwrap());
        let pages = (format(PAGES_TYPE), b"pages".to_vec());
        let width = |clip| match clip {
            Ok(Clip::Image(bitmap)) => bitmap.width,
            other => panic!("expected a picture, got {other:?}"),
        };
        replace(vec![text.clone()]).unwrap();
        assert!(matches!(read(), Ok(Clip::Text(text)) if text == "caption"));
        replace(vec![text.clone(), file.clone()]).unwrap();
        assert_eq!(width(read()), 2);
        replace(vec![text.clone(), file.clone(), png.clone()]).unwrap();
        assert_eq!(width(read()), 1);
        replace(vec![text, file, png, pages]).unwrap();
        assert!(matches!(read(), Ok(Clip::Pages)));
        replace(vec![(TEXT, clipboard::text("  "))]).unwrap();
        assert!(matches!(read(), Ok(Clip::Nothing)));
        replace(Vec::new()).unwrap();
        assert!(matches!(read(), Ok(Clip::Nothing)));
    }
}
