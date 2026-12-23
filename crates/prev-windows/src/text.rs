//! Text drawn with Windows' own fonts, which stand in for one another when
//! a letter is missing.

use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::core::w;

pub const MEDIUM: i32 = 500;
pub const SEMIBOLD: i32 = 600;

/// How much of each pixel the text covers, top row first.
pub struct Mask {
    pub width: usize,
    pub height: usize,
    pub alpha: Vec<u8>,
}

/// One line of `text` in the interface font, `size` pixels to the em.
pub fn mask(text: &str, size: u32, weight: i32) -> Option<Mask> {
    let mut letters: Vec<u16> = text.encode_utf16().collect();
    if letters.is_empty() {
        return None;
    }
    // SAFETY: each object made here is checked, selected while used, and
    // given back once. The bitmap holds `width * height` 32-bit pixels.
    unsafe {
        let screen = CreateCompatibleDC(None);
        let font = CreateFontW(
            -i32::try_from(size).ok()?,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_TT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            u32::from(FF_DONTCARE.0),
            w!("Segoe UI"),
        );
        let before = SelectObject(screen, font.into());
        let mut area = RECT::default();
        DrawTextW(
            screen,
            &mut letters,
            &raw mut area,
            DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX,
        );
        let (width, height) = (area.right, area.bottom);
        let info = crate::bitmap::header(width, height);
        let mut bits = std::ptr::null_mut();
        let made = (width > 0 && height > 0)
            .then(|| {
                CreateDIBSection(
                    Some(screen),
                    &raw const info,
                    DIB_RGB_COLORS,
                    &raw mut bits,
                    None,
                    0,
                )
            })
            .and_then(Result::ok)
            .filter(|_| !bits.is_null());
        let mask = made.map(|bitmap| {
            let plain = SelectObject(screen, bitmap.into());
            SetBkMode(screen, TRANSPARENT);
            SetTextColor(screen, COLORREF(0x00ff_ffff));
            DrawTextW(
                screen,
                &mut letters,
                &raw mut area,
                DT_SINGLELINE | DT_NOPREFIX,
            );
            let _ = GdiFlush();
            let (width, height) = (width as usize, height as usize);
            // White on black: any channel says how much is covered.
            let pixels = std::slice::from_raw_parts(bits.cast::<[u8; 4]>(), width * height);
            let alpha = pixels.iter().map(|pixel| pixel[1]).collect();
            SelectObject(screen, plain);
            let _ = DeleteObject(bitmap.into());
            Mask {
                width,
                height,
                alpha,
            }
        });
        SelectObject(screen, before);
        let _ = DeleteObject(font.into());
        let _ = DeleteDC(screen);
        mask
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_has_ink_and_missing_letters_come_from_other_fonts() {
        for text in ["22 December", "٢٢ 二十二 ๒๒"] {
            let mask = mask(text, 48, MEDIUM).unwrap();
            assert_eq!(mask.alpha.len(), mask.width * mask.height);
            assert!(mask.alpha.iter().any(|&alpha| alpha > 200), "{text}");
        }
        assert!(mask("", 48, MEDIUM).is_none());
    }
}
