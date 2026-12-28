//! The fonts of the Mac, for PDFs that name one without carrying it.

use std::collections::BTreeMap;
use std::ffi::{c_char, c_int, CStr, CString};
use std::mem::ManuallyDrop;
use std::ptr;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{Duration, Instant};

use font_kit::family_name::FamilyName;
use font_kit::handle::Handle;
use font_kit::properties::{Properties, Style, Weight};
use font_kit::source::SystemSource;
use memmap2::Mmap;
use mupdf_sys::*;

use crate::{Buffer, Font};

pub(crate) unsafe extern "C" fn load_system_font(
    _: *mut fz_context,
    name: *const c_char,
    bold: c_int,
    italic: c_int,
    needs_exact_metrics: c_int,
) -> *mut fz_font {
    // SAFETY: MuPDF passes a C string, or null.
    let name = unsafe { font_name(name) };
    found(|| by_name(name?, bold != 0, italic != 0, needs_exact_metrics != 0))
}

pub(crate) unsafe extern "C" fn load_system_cjk_font(
    _: *mut fz_context,
    name: *const c_char,
    ordering: c_int,
    serif: c_int,
) -> *mut fz_font {
    // SAFETY: MuPDF passes a C string, or null.
    let name = unsafe { font_name(name) };
    found(|| {
        name.and_then(|name| by_name(name, false, false, false))
            .or_else(|| east_asian(ordering, serif != 0))
    })
}

unsafe fn font_name<'a>(name: *const c_char) -> Option<&'a CStr> {
    // SAFETY: checked for null here, and otherwise the caller's to promise.
    (!name.is_null()).then(|| unsafe { CStr::from_ptr(name) })
}

/// Hands MuPDF the font, or null. A panic must not reach its C code, which
/// would end the program: it counts as no font.
fn found(find: impl FnOnce() -> Option<Font> + std::panic::UnwindSafe) -> *mut fz_font {
    match std::panic::catch_unwind(find) {
        Ok(Some(font)) => ManuallyDrop::new(font).inner,
        _ => ptr::null_mut(),
    }
}

/// The families that PDFs name most, with their regular, bold, italic and bold
/// italic faces. They are part of macOS, whose own first answer takes 5 ms.
const COLLECTIONS: [(&CStr, [&str; 4]); 3] = [
    (
        c"Helvetica",
        [
            "Helvetica",
            "Helvetica-Bold",
            "Helvetica-Oblique",
            "Helvetica-BoldOblique",
        ],
    ),
    (
        c"Times",
        [
            "Times-Roman",
            "Times-Bold",
            "Times-Italic",
            "Times-BoldItalic",
        ],
    ),
    (
        c"Courier",
        [
            "Courier",
            "Courier-Bold",
            "Courier-Oblique",
            "Courier-BoldOblique",
        ],
    ),
];
const SEPARATE: [(&CStr, [&str; 4]); 4] = [
    (
        c"Arial",
        [
            "ArialMT",
            "Arial-BoldMT",
            "Arial-ItalicMT",
            "Arial-BoldItalicMT",
        ],
    ),
    (
        c"Times New Roman",
        [
            "TimesNewRomanPSMT",
            "TimesNewRomanPS-BoldMT",
            "TimesNewRomanPS-ItalicMT",
            "TimesNewRomanPS-BoldItalicMT",
        ],
    ),
    (
        c"Courier New",
        [
            "CourierNewPSMT",
            "CourierNewPS-BoldMT",
            "CourierNewPS-ItalicMT",
            "CourierNewPS-BoldItalicMT",
        ],
    ),
    (
        c"Georgia",
        [
            "Georgia",
            "Georgia-Bold",
            "Georgia-Italic",
            "Georgia-BoldItalic",
        ],
    ),
];

const FOLDER: &str = "/System/Library/Fonts";

/// The family, the file, and the place in the file.
fn known_face(name: &str) -> Option<(&'static CStr, String, i32)> {
    let find = |families: &[(&'static CStr, [&str; 4])]| {
        families.iter().find_map(|(family, faces)| {
            let index = faces.iter().position(|face| *face == name)?;
            Some((*family, family.to_str().ok()?, index))
        })
    };
    if name == "Symbol" {
        return Some((c"Symbol", format!("{FOLDER}/Symbol.ttf"), 0));
    }
    if let Some((family, file, index)) = find(&COLLECTIONS) {
        return Some((family, format!("{FOLDER}/{file}.ttc"), index as i32));
    }
    let (family, file, index) = find(&SEPARATE)?;
    let style = ["", " Bold", " Italic", " Bold Italic"][index];
    Some((
        family,
        format!("{FOLDER}/Supplemental/{file}{style}.ttf"),
        0,
    ))
}

fn known(name: &str) -> Option<Font> {
    let (family, file, index) = known_face(name)?;
    Font::from_static(family, index, part_of_macos(file)?).ok()
}

/// A file in [`FOLDER`], where it is and for good: at most the files named here,
/// each once.
fn part_of_macos(file: String) -> Option<&'static [u8]> {
    static FILES: Mutex<BTreeMap<String, &'static [u8]>> = Mutex::new(BTreeMap::new());
    let mut files = FILES.lock().ok()?;
    if let Some(data) = files.get(&file) {
        return Some(data);
    }
    let opened = std::fs::File::open(&file).ok()?;
    // SAFETY: macOS keeps this folder on a sealed volume, where nothing changes
    // while it runs.
    let data: &'static Mmap = Box::leak(Box::new(unsafe { Mmap::map(&opened) }.ok()?));
    files.insert(file, data);
    Some(data)
}

/// The name without the six letters and `+` in front of the name of a subset.
fn without_tag(name: &str) -> &str {
    let tagged = |tag: &str| tag.len() == 6 && tag.bytes().all(|b| b.is_ascii_uppercase());
    match name.split_once('+') {
        Some((tag, rest)) if tagged(tag) => rest,
        _ => name,
    }
}

/// Windows programs write `Arial,Bold` for the face that is called
/// `Arial-BoldMT`. Only plain styles count: Arial Black is another family.
fn styled(name: &str, bold: bool, italic: bool) -> Option<&'static str> {
    let name = name.replace(' ', "");
    let (family, style) = name.split_once([',', '-']).unwrap_or((&name, ""));
    let (heavy, slanted) = match style.strip_suffix("MT").unwrap_or(style) {
        "" | "Regular" => (false, false),
        "Bold" => (true, false),
        "Italic" | "Oblique" => (false, true),
        "BoldItalic" | "BoldOblique" => (true, true),
        _ => return None,
    };
    let family = ["PSMT", "MT", "PS"]
        .iter()
        .find_map(|end| family.strip_suffix(end))
        .unwrap_or(family);
    let index = usize::from(bold || heavy) + 2 * usize::from(italic || slanted);
    COLLECTIONS
        .iter()
        .chain(&SEPARATE)
        .find(|known| known.0.to_str().is_ok_and(|f| f.replace(' ', "") == family))
        .map(|known| known.1[index])
}

fn by_name(name: &CStr, bold: bool, italic: bool, needs_exact_metrics: bool) -> Option<Font> {
    let name = name.to_str().ok().map(without_tag).filter(|name| !name.is_empty())?;
    let font = known(name)
        .or_else(|| known(styled(name, bold, italic)?))
        .or_else(|| ask_macos(name, bold, italic))?;
    let exact = (!bold || font.is_bold()) && (!italic || font.is_italic());
    (exact || !needs_exact_metrics).then_some(font)
}

type Wanted = (String, bool, bool);

/// macOS takes milliseconds to say no, and a PDF often names a missing font on
/// every page. It is asked again a minute later, as the font may be added.
fn ask_macos(name: &str, bold: bool, italic: bool) -> Option<Font> {
    static MISSING: Mutex<BTreeMap<Wanted, Instant>> = Mutex::new(BTreeMap::new());
    let wanted = (name.to_owned(), bold, italic);
    let asked = MISSING.lock().ok()?.get(&wanted).copied();
    if asked.is_some_and(|asked| asked.elapsed() < Duration::from_secs(60)) {
        return None;
    }
    let font = read_before(&wanted).or_else(|| read(&wanted));
    if font.is_none() {
        let mut missing = MISSING.lock().ok()?;
        if missing.len() < 1000 || missing.contains_key(&wanted) {
            missing.insert(wanted, Instant::now());
        }
    }
    font
}

/// The bytes of a font file. Each font made from them holds the buffer too, and so
/// does each PDF such a font was put into, so they stay as long as anybody reads them.
struct File(Buffer);

// SAFETY: the buffer is fixed, so nobody moves or changes its bytes. MuPDF counts
// its holders in one step, and a buffer belongs to no thread.
unsafe impl Send for File {}
unsafe impl Sync for File {}

impl File {
    fn is_used(self: &Arc<Self>) -> bool {
        // SAFETY: the buffer is ours, and this only reads its count.
        Arc::strong_count(self) > 1 || unsafe { mupdf_buffer_is_held(self.0.inner) }
    }
}

/// MuPDF asks again for every font a PDF names, and wants a font of its own each
/// time. Searching the Mac's fonts is slow and some files have 50 MB, so all fonts
/// of one file share its bytes.
struct Held {
    /// The one asked for last is at the end.
    files: Vec<Arc<File>>,
    /// The family, and the place in the file.
    names: BTreeMap<Wanted, (CString, i32, Weak<File>)>,
}

/// So much stays for the next PDF when no font needs it any more.
const UNUSED: usize = 64 << 20;

static HELD: Mutex<Held> = Mutex::new(Held {
    files: Vec::new(),
    names: BTreeMap::new(),
});

fn held() -> MutexGuard<'static, Held> {
    HELD.lock().unwrap_or_else(|e| e.into_inner())
}

impl Held {
    fn asked_for_last(&mut self, at: usize) -> Arc<File> {
        let file = self.files.remove(at);
        self.files.push(file.clone());
        file
    }

    /// The name of a subset, a style and the family can all lead to one file.
    fn file_with(&mut self, data: &[u8]) -> Option<Arc<File>> {
        if let Some(at) = self.files.iter().position(|file| file.0.as_bytes() == data) {
            return Some(self.asked_for_last(at));
        }
        let buffer = Buffer::from_bytes(data).ok()?;
        // SAFETY: nobody else has the buffer yet.
        unsafe { mupdf_fix_buffer(buffer.inner) };
        let file = Arc::new(File(buffer));
        self.files.push(file.clone());
        self.give_back();
        Some(file)
    }

    fn give_back(&mut self) {
        let mut room = UNUSED;
        let mut newest_first = std::mem::take(&mut self.files);
        newest_first.reverse();
        newest_first.retain(|file| {
            if file.is_used() {
                return true;
            }
            let left = room.checked_sub(file.0.as_bytes().len());
            room = left.unwrap_or(room);
            left.is_some()
        });
        newest_first.reverse();
        self.files = newest_first;
        self.names.retain(|_, (_, _, file)| file.strong_count() > 0);
    }
}

/// Called when a PDF is closed, as nobody may ask for a font for a long time.
pub(crate) fn give_back() {
    held().give_back();
}

fn read_before(wanted: &Wanted) -> Option<Font> {
    let mut held = held();
    let (family, index, file) = held.names.get(wanted)?;
    let (family, index, file) = (family.clone(), *index, file.upgrade()?);
    let at = held
        .files
        .iter()
        .position(|known| Arc::ptr_eq(known, &file))?;
    held.asked_for_last(at);
    drop(held);
    Font::from_buffer(&family, index, &file.0).ok()
}

fn read(wanted: &Wanted) -> Option<Font> {
    let (name, bold, italic) = wanted;
    let handle = search(name, *bold, *italic)?;
    let (Handle::Path { font_index, .. } | Handle::Memory { font_index, .. }) = handle;
    let index = font_index as i32;
    let loaded = handle.load().ok()?;
    let family = CString::new(loaded.family_name()).ok()?;
    let file = held().file_with(&loaded.copy_font_data()?)?;
    let font = Font::from_buffer(&family, index, &file.0).ok()?;
    held()
        .names
        .insert(wanted.clone(), (family, index, Arc::downgrade(&file)));
    Some(font)
}

fn search(mut name: &str, bold: bool, italic: bool) -> Option<Handle> {
    let source = SystemSource::new();
    source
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
        .ok()
}

/// The East Asian faces, and where they are in macOS so far. Each is the first
/// of its file.
const EAST_ASIAN: [(&CStr, &str); 5] = [
    (c"HiraginoSansGB-W3", "Hiragino Sans GB.ttc"),
    (c"HiraMinProN-W3", "ヒラギノ明朝 ProN.ttc"),
    (c"HiraginoSans-W3", "ヒラギノ角ゴシック W3.ttc"),
    (c"AppleMyungjo", "Supplemental/AppleMyungjo.ttf"),
    (c"AppleSDGothicNeo-Regular", "AppleSDGothicNeo.ttc"),
];

/// Without reading all of the file, as macOS's own answer needs.
fn first_of_known_file(number: usize) -> Option<Font> {
    let (name, file) = EAST_ASIAN[number];
    let data = part_of_macos(format!("{FOLDER}/{file}"))?;
    let font = Font::from_static(name, 0, data).ok()?;
    font.is_named(name).then_some(font)
}

/// Songti and Heiti do not load here. Hiragino Sans GB has the simplified and
/// the traditional characters, in a smaller file.
fn east_asian(ordering: c_int, serif: bool) -> Option<Font> {
    // MuPDF asks again for every font a PDF names, and wants a font of its own
    // each time. The files are up to 55 MB, so all share one copy.
    static FILES: [OnceLock<Option<(Arc<Vec<u8>>, u32)>>; EAST_ASIAN.len()] =
        [const { OnceLock::new() }; EAST_ASIAN.len()];
    const TRADITIONAL: c_int = FZ_ADOBE_CNS as c_int;
    const SIMPLIFIED: c_int = FZ_ADOBE_GB as c_int;
    const JAPANESE: c_int = FZ_ADOBE_JAPAN as c_int;
    const KOREAN: c_int = FZ_ADOBE_KOREA as c_int;
    let number = match (ordering, serif) {
        (TRADITIONAL | SIMPLIFIED, _) => 0,
        (JAPANESE, true) => 1,
        (JAPANESE, false) => 2,
        (KOREAN, true) => 3,
        (KOREAN, false) => 4,
        _ => return None,
    };
    let (name, _) = EAST_ASIAN[number];
    if let Some(font) = first_of_known_file(number) {
        return Some(font);
    }
    let (data, index) = FILES[number]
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_known_faces_are_the_ones_macos_gives() {
        let families = COLLECTIONS.iter().chain(&SEPARATE);
        for name in families.flat_map(|family| family.1).chain(["Symbol"]) {
            let (family, file, index) = known_face(name).unwrap();
            let handle = SystemSource::new().select_by_postscript_name(name).unwrap();
            let Handle::Memory { bytes, font_index } = &handle else {
                panic!("{name} has no bytes");
            };
            assert_eq!(*font_index as i32, index, "{name}");
            assert!(**bytes == std::fs::read(&file).unwrap(), "{name} {file}");
            let loaded = handle.load().unwrap();
            assert_eq!(loaded.family_name().as_bytes(), family.to_bytes(), "{name}");
            assert_eq!(loaded.postscript_name().as_deref(), Some(name));
            assert!(known(name).is_some(), "{name}");
        }
    }

    #[test]
    fn the_east_asian_faces_are_first_in_their_files() {
        for (number, (name, file)) in EAST_ASIAN.into_iter().enumerate() {
            assert!(first_of_known_file(number).is_some(), "{name:?}");
            let handle = SystemSource::new().select_by_postscript_name(name.to_str().unwrap());
            let Ok(Handle::Memory { bytes, font_index: 0 }) = handle else {
                panic!("macOS has another {name:?}");
            };
            assert!(**bytes == std::fs::read(format!("{FOLDER}/{file}")).unwrap(), "{file}");
        }
        assert!(!known("ArialMT").unwrap().is_named(c"Arial-BoldMT"));
    }

    #[test]
    fn windows_names_mean_the_faces_of_the_mac() {
        let plain = |name| styled(without_tag(name), false, false);
        assert_eq!(plain("Arial,Bold"), Some("Arial-BoldMT"));
        assert_eq!(plain("BMDGHB+TimesNewRoman"), Some("TimesNewRomanPSMT"));
        assert_eq!(plain("Times New Roman,BoldItalic"), Some("TimesNewRomanPS-BoldItalicMT"));
        assert_eq!(plain("CourierNewPS-BoldMT"), Some("CourierNewPS-BoldMT"));
        assert_eq!(plain("Helvetica,Italic"), Some("Helvetica-Oblique"));
        assert_eq!(styled("Georgia", true, true), Some("Georgia-BoldItalic"));
        for other in ["Arial-Black", "Helvetica-Light", "ArialNarrow,Bold", "ArialUnicodeMS", "abcdef+Arial", "Calibri"] {
            assert_eq!(plain(other), None, "{other}");
        }
    }

    #[test]
    fn a_font_without_a_name_is_none_unless_its_writing_is_known() {
        let font =
            |ordering| unsafe { load_system_cjk_font(ptr::null_mut(), ptr::null(), ordering, 0) };
        assert!(unsafe { load_system_font(ptr::null_mut(), ptr::null(), 0, 0, 0) }.is_null());
        assert!(font(-1).is_null());
        let japanese = font(FZ_ADOBE_JAPAN as c_int);
        assert!(!japanese.is_null());
        unsafe { fz_drop_font(crate::context(), japanese) };
    }
}
