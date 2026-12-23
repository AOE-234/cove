//! The fonts of the Mac, for PDFs that name one without carrying it.

use std::ffi::{c_char, c_int, CStr, CString};
use std::mem::ManuallyDrop;
use std::ptr;
use std::sync::{Arc, OnceLock};

use font_kit::family_name::FamilyName;
use font_kit::handle::Handle;
use font_kit::properties::{Properties, Style, Weight};
use font_kit::source::SystemSource;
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
    let mut name = name.to_str().ok().filter(|name| !name.is_empty())?;
    let source = SystemSource::new();
    let handle = source
        .select_by_postscript_name(name)
        .or_else(|_| {
            for suffix in ["MT", "PS", "IdentityH"] {
                name = name.strip_suffix(suffix).unwrap_or(name);
            }
            let mut looks = Properties::new();
            if bold {
                looks.weight(Weight::BOLD);
            }
            if italic {
                looks.style(Style::Italic);
            }
            source.select_best_match(&[FamilyName::Title(name.to_owned())], &looks)
        })
        .ok()?;
    let (Handle::Path { font_index, .. } | Handle::Memory { font_index, .. }) = handle;
    let loaded = handle.load().ok()?;
    let family = CString::new(loaded.family_name()).ok()?;
    let data = loaded.copy_font_data()?;
    let font = Font::from_bytes(&family, font_index as i32, &data).ok()?;
    let exact = (!bold || font.is_bold()) && (!italic || font.is_italic());
    (exact || !needs_exact_metrics).then_some(font)
}

/// Songti and Heiti do not load here. Hiragino Sans GB has the simplified and
/// the traditional characters, in a smaller file.
fn east_asian(ordering: c_int, serif: bool) -> Option<Font> {
    // MuPDF asks again for every font a PDF names, and wants a font of its own
    // each time. The files are up to 55 MB, so all share one copy.
    static FILES: [OnceLock<Option<(Arc<Vec<u8>>, u32)>>; 5] = [const { OnceLock::new() }; 5];
    const TRADITIONAL: c_int = FZ_ADOBE_CNS as c_int;
    const SIMPLIFIED: c_int = FZ_ADOBE_GB as c_int;
    const JAPANESE: c_int = FZ_ADOBE_JAPAN as c_int;
    const KOREAN: c_int = FZ_ADOBE_KOREA as c_int;
    let (file, name) = match (ordering, serif) {
        (TRADITIONAL | SIMPLIFIED, _) => (0, c"HiraginoSansGB-W3"),
        (JAPANESE, true) => (1, c"HiraMinProN-W3"),
        (JAPANESE, false) => (2, c"HiraginoSans-W3"),
        (KOREAN, true) => (3, c"AppleMyungjo"),
        (KOREAN, false) => (4, c"AppleSDGothicNeo-Regular"),
        _ => return None,
    };
    let (data, index) = FILES[file]
        .get_or_init(|| {
            let source = SystemSource::new();
            match source.select_by_postscript_name(name.to_str().ok()?).ok()? {
                Handle::Path { path, font_index } => {
                    Some((Arc::new(std::fs::read(path).ok()?), font_index))
                }
                Handle::Memory { bytes, font_index } => Some((bytes, font_index)),
            }
        })
        .as_ref()?;
    Font::from_static(name, *index as i32, data).ok()
}
