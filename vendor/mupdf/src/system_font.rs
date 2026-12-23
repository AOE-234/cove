//! The fonts Windows has, for PDFs that name one without carrying it.

use std::ffi::{c_char, c_int, CStr};
use std::mem::ManuallyDrop;
use std::path::Path;
use std::ptr;
use std::sync::OnceLock;

use mupdf_sys::*;

use crate::Font;

pub(crate) unsafe extern "C" fn load_system_font(
    _: *mut fz_context,
    name: *const c_char,
    bold: c_int,
    italic: c_int,
    needs_exact_metrics: c_int,
) -> *mut fz_font {
    // SAFETY: MuPDF passes a C string.
    let name = unsafe { CStr::from_ptr(name) };
    found(|| by_name(name, bold != 0, italic != 0, needs_exact_metrics != 0))
}

pub(crate) unsafe extern "C" fn load_system_cjk_font(
    _: *mut fz_context,
    name: *const c_char,
    ordering: c_int,
    serif: c_int,
) -> *mut fz_font {
    // SAFETY: MuPDF passes a C string.
    let name = unsafe { CStr::from_ptr(name) };
    found(|| by_name(name, false, false, false).or_else(|| east_asian(ordering, serif != 0)))
}

/// Hands MuPDF the font, or null. A panic must not reach its C code, which
/// would end the program: it counts as no font.
fn found(find: impl FnOnce() -> Option<Font> + std::panic::UnwindSafe) -> *mut fz_font {
    match std::panic::catch_unwind(find) {
        Ok(Some(font)) => ManuallyDrop::new(font).inner,
        _ => ptr::null_mut(),
    }
}

fn by_name(name: &CStr, bold: bool, italic: bool, needs_exact_metrics: bool) -> Option<Font> {
    let (path, index) = prev_windows::fonts::find(
        name.to_str().ok().filter(|name| !name.is_empty())?,
        bold,
        italic,
    )?;
    let data = std::fs::read(path).ok()?;
    let font = Font::from_bytes(name, index as i32, &data).ok()?;
    let exact = (!bold || font.is_bold()) && (!italic || font.is_italic());
    (exact || !needs_exact_metrics).then_some(font)
}

/// Fonts every edition of Windows 10 and 11 installs, whatever its
/// language. The older MingLiU, Batang and KaiTi are optional downloads.
/// Yu Gothic's Regular is so thin that small text turns grey, so Medium it is.
fn east_asian(ordering: c_int, serif: bool) -> Option<Font> {
    // Every PDF that names such a font shares one copy.
    static FILES: [OnceLock<Option<Vec<u8>>>; 6] = [const { OnceLock::new() }; 6];
    const NAMES: [(&str, &CStr); 6] = [
        ("msyh.ttc", c"MicrosoftYaHei"),
        ("simsun.ttc", c"SimSun"),
        ("msjh.ttc", c"MicrosoftJhengHei"),
        ("YuGothM.ttc", c"YuGothic-Medium"),
        ("msgothic.ttc", c"MS-Gothic"),
        ("malgun.ttf", c"MalgunGothic"),
    ];
    const SIMPLIFIED: c_int = FZ_ADOBE_GB as c_int;
    const TRADITIONAL: c_int = FZ_ADOBE_CNS as c_int;
    const JAPANESE: c_int = FZ_ADOBE_JAPAN as c_int;
    const KOREAN: c_int = FZ_ADOBE_KOREA as c_int;
    let choices: &[usize] = match (ordering, serif) {
        (SIMPLIFIED, true) => &[1, 0],
        (SIMPLIFIED, false) => &[0, 1],
        (TRADITIONAL, _) => &[2, 0, 1],
        (JAPANESE, _) => &[3, 4, 0],
        (KOREAN, _) => &[5, 0],
        _ => &[],
    };
    choices.iter().find_map(|&file| {
        let (file_name, name) = NAMES[file];
        let data = FILES[file].get_or_init(|| {
            let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
            std::fs::read(Path::new(&root).join("Fonts").join(file_name)).ok()
        });
        Font::from_static(name, data.as_deref()?).ok()
    })
}
