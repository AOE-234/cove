//! Finds an installed font by the name a document gives it, in the list
//! Windows keeps ready, so no font file is opened to look.

use crate::Wide;
use std::path::PathBuf;
use std::sync::LazyLock;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{Interface, PCWSTR};

struct Fonts(IDWriteFactory3);

// SAFETY: DirectWrite's shared factory may be used from any thread.
unsafe impl Send for Fonts {}
// SAFETY: as above.
unsafe impl Sync for Fonts {}

static FONTS: LazyLock<Option<Fonts>> = LazyLock::new(|| {
    // SAFETY: makes an object that counts its own owners.
    unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }
        .ok()
        .map(Fonts)
});

/// The file of a font and its number in that file.
pub type Place = (PathBuf, u32);

/// The font a document calls `name`: by its own one name, else the best of
/// the family called that.
pub fn find(name: &str, bold: bool, italic: bool) -> Option<Place> {
    // SAFETY: the calls below only read, from objects that outlive them.
    let all = unsafe { FONTS.as_ref()?.0.GetSystemFontSet() }.ok()?;
    let own_name = |name: &str| {
        let name = Wide::new(name);
        let property = DWRITE_FONT_PROPERTY {
            propertyId: DWRITE_FONT_PROPERTY_ID_POSTSCRIPT_NAME,
            propertyValue: name.as_ptr(),
            localeName: PCWSTR::null(),
        };
        // SAFETY: the name outlives the call.
        first(&unsafe { all.GetMatchingFonts2(&[property]) }.ok()?)
    };
    let family = |name: &str| {
        let name = Wide::new(name);
        let weight = if bold {
            DWRITE_FONT_WEIGHT_BOLD
        } else {
            DWRITE_FONT_WEIGHT_NORMAL
        };
        let style = if italic {
            DWRITE_FONT_STYLE_ITALIC
        } else {
            DWRITE_FONT_STYLE_NORMAL
        };
        // SAFETY: as above.
        let found = unsafe {
            all.GetMatchingFonts(name.as_ptr(), weight, DWRITE_FONT_STRETCH_NORMAL, style)
        };
        first(&found.ok()?)
    };
    own_name(stand_in(name)).or_else(|| {
        let name = ["MT", "PS", "IdentityH"]
            .iter()
            .fold(name, |name, end| name.strip_suffix(end).unwrap_or(name));
        family(name)
    })
}

/// Windows has none of the fonts every PDF may count on. These were drawn to
/// take their places letter for letter, other programs here use them too, and
/// a text box is typed in them (`live_text::page_face`).
fn stand_in(name: &str) -> &str {
    match name {
        "Helvetica" => "ArialMT",
        "Helvetica-Bold" => "Arial-BoldMT",
        "Helvetica-Oblique" | "Helvetica-Italic" => "Arial-ItalicMT",
        "Helvetica-BoldOblique" | "Helvetica-BoldItalic" => "Arial-BoldItalicMT",
        "Times-Roman" | "Times" => "TimesNewRomanPSMT",
        "Times-Bold" => "TimesNewRomanPS-BoldMT",
        "Times-Italic" => "TimesNewRomanPS-ItalicMT",
        "Times-BoldItalic" => "TimesNewRomanPS-BoldItalicMT",
        "Courier" => "CourierNewPSMT",
        "Courier-Bold" => "CourierNewPS-BoldMT",
        "Courier-Oblique" => "CourierNewPS-ItalicMT",
        "Courier-BoldOblique" => "CourierNewPS-BoldItalicMT",
        name => name,
    }
}

fn first(set: &IDWriteFontSet) -> Option<Place> {
    // SAFETY: the key belongs to `file`, which lives past its last use, and
    // the buffer has room for the length asked for and its closing zero.
    unsafe {
        if set.GetFontCount() == 0 {
            return None;
        }
        let font = set.GetFontFaceReference(0).ok()?;
        let file = font.GetFontFile().ok()?;
        let (mut key, mut size) = (std::ptr::null_mut(), 0);
        file.GetReferenceKey(&mut key, &mut size).ok()?;
        let loader: IDWriteLocalFontFileLoader = file.GetLoader().ok()?.cast().ok()?;
        let length = loader.GetFilePathLengthFromKey(key, size).ok()?;
        let mut path = vec![0; length as usize + 1];
        loader.GetFilePathFromKey(key, size, &mut path).ok()?;
        path.pop();
        Some((
            String::from_utf16(&path).ok()?.into(),
            font.GetFontFaceIndex(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, bold: bool) -> Option<String> {
        let (path, _) = find(name, bold, false)?;
        assert!(path.is_file(), "{path:?}");
        Some(path.file_name()?.to_str()?.to_lowercase())
    }

    #[test]
    fn fonts_are_found_by_either_name_without_reading_them_all() {
        let began = std::time::Instant::now();
        assert_eq!(file("ArialMT", false).as_deref(), Some("arial.ttf"));
        assert_eq!(file("Arial-BoldMT", false).as_deref(), Some("arialbd.ttf"));
        assert_eq!(file("Arial", true).as_deref(), Some("arialbd.ttf"));
        assert_eq!(file("Helvetica", false).as_deref(), Some("arial.ttf"));
        assert_eq!(
            file("TimesNewRomanPSMT", false).as_deref(),
            Some("times.ttf")
        );
        assert_eq!(file("Times-Bold", false).as_deref(), Some("timesbd.ttf"));
        assert_eq!(file("Courier", false).as_deref(), Some("cour.ttf"));
        for _ in 0..200 {
            assert_eq!(file("No Such Font", false), None);
        }
        assert!(began.elapsed().as_secs() < 2, "{:?}", began.elapsed());
    }
}
