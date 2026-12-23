//! Pictures as Windows' older drawing calls hold them.

use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, GetDIBits, GetObjectW, HBITMAP,
};

pub(crate) fn header(width: i32, height: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // Negative: rows from the top.
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// A bitmap of these pixels, colours dimmed by how solid they are, as the
/// shell and layered windows take them.
pub(crate) fn from_rgba(width: u32, height: u32, rgba: &[u8]) -> windows::core::Result<HBITMAP> {
    make(width, height, rgba, |[r, g, b, a]| {
        let dim = |c: u8| ((u16::from(c) * u16::from(a) + 127) / 255) as u8;
        [dim(b), dim(g), dim(r), a]
    })
}

/// The same of pixels whose colours are dimmed already.
pub(crate) fn from_premultiplied(
    width: u32,
    height: u32,
    rgba: &[u8],
) -> windows::core::Result<HBITMAP> {
    make(width, height, rgba, |[r, g, b, a]| [b, g, r, a])
}

fn make(
    width: u32,
    height: u32,
    rgba: &[u8],
    turn: impl Fn([u8; 4]) -> [u8; 4],
) -> windows::core::Result<HBITMAP> {
    let mut bits = std::ptr::null_mut();
    // SAFETY: the header lives through the call, which makes room for
    // `width * height` pixels of four bytes, filled in below.
    unsafe {
        let info = header(width as i32, height as i32);
        let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
        let count = width as usize * height as usize;
        let pixels = std::slice::from_raw_parts_mut(bits.cast::<[u8; 4]>(), count);
        for (to, pixel) in pixels.iter_mut().zip(rgba.as_chunks::<4>().0) {
            *to = turn(*pixel);
        }
        Ok(bitmap)
    }
}

/// The pixels of a bitmap the shell made, colours undimmed.
pub(crate) fn to_rgba(bitmap: HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
    let mut about = BITMAP::default();
    // SAFETY: each call is given room for what it writes.
    unsafe {
        let size = size_of::<BITMAP>() as i32;
        if GetObjectW(bitmap.into(), size, Some((&raw mut about).cast())) == 0 {
            return None;
        }
        let (width, height) = (about.bmWidth, about.bmHeight.abs());
        let mut pixels = vec![[0u8; 4]; width as usize * height as usize];
        let mut info = header(width, height);
        let screen = CreateCompatibleDC(None);
        let rows = GetDIBits(
            screen,
            bitmap,
            0,
            height as u32,
            Some(pixels.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(screen);
        if rows != height {
            return None;
        }
        // An older icon leaves every pixel's fourth byte at zero.
        let plain = pixels.iter().all(|pixel| pixel[3] == 0);
        let rgba = pixels
            .iter()
            .flat_map(|&[b, g, r, a]| {
                let a = if plain { 255 } else { a };
                let full = |c: u8| {
                    (u16::from(c) * 255 + u16::from(a) / 2)
                        .checked_div(u16::from(a))
                        .unwrap_or(0)
                        .min(255) as u8
                };
                [full(r), full(g), full(b), a]
            })
            .collect();
        Some((width as u32, height as u32, rgba))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixels_survive_the_way_there_and_back() {
        let rgba = [255, 0, 0, 255, 0, 200, 0, 128, 0, 0, 0, 0, 9, 8, 7, 255];
        let bitmap = from_rgba(2, 2, &rgba).unwrap();
        let (width, height, back) = to_rgba(bitmap).unwrap();
        assert_eq!((width, height), (2, 2));
        for (was, is) in rgba.iter().zip(&back) {
            assert!(was.abs_diff(*is) <= 1, "{rgba:?} {back:?}");
        }
        // SAFETY: made above and used no more.
        let _ = unsafe { windows::Win32::Graphics::Gdi::DeleteObject(bitmap.into()) };
    }
}
