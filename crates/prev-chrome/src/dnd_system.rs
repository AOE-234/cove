//! Drag and drop: drags over a window are reported as
//! `DragEvent`s with the data in the MIME types prev reads, and drags prev
//! starts carry their data in the forms other programs read.

mod ghost;

pub use crate::dnd_surfaces::*;
pub use ghost::{GhostBitmap, ghost_bitmap};
pub use prev_windows::pointer::control_held;

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};

use prev_windows::clipboard::{self, FILES, PICTURE, TEXT, format};
use prev_windows::drag::{self as system, Allowed, Effect, Offer, Phase};

use crate::dnd::{Action, Drag, DragEvent, DragPayloadInfo, URI_LIST_MIME};

const TEXT_MIME: &str = crate::paste::TEXT_TYPE;
const PAGES_MIME: &str = crate::paste::PAGES_TYPE;
const PDF_MIME: &str = "application/pdf";
/// A file with no path, as a mail program or browser drags one: its name,
/// then what is in it.
const NAMED: &str = "application/octet-stream;name=";
const NAMES: &str = "FileGroupDescriptorW";
const CONTENTS: &str = "FileContents";
const WEB_ADDRESS: &str = "UniformResourceLocatorW";

thread_local! {
    /// The type the drag over a window would be taken in.
    static CHOSEN: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Whether the drag under way is one prev started.
static OURS: AtomicBool = AtomicBool::new(false);

/// Whether one of prev's own windows took that drag as a move. Another
/// program saying it moved the pages has only taken a copy of them.
static MOVED_HERE: AtomicBool = AtomicBool::new(false);

pub fn set_drag_handler(handler: impl Fn(DragEvent) + Send + Sync + 'static) {
    *HANDLER.write().unwrap_or_else(|poison| poison.into_inner()) = Some(Box::new(handler));
}

/// Lets a window take the types prev reads. On the window's own thread,
/// once it exists.
pub fn register(window: usize) {
    system::register(window, over_window);
}

/// The MIME types a drag offers, most wanted first.
fn offered(offer: &Offer<'_>) -> Vec<String> {
    let files = offer.has(FILES);
    // Explorer describes its files this way too; the files themselves win.
    let described = (!files).then(|| offer.read(format(NAMES))).flatten();
    if described.as_deref().is_some_and(several) {
        return Vec::new();
    }
    let mut mimes = Vec::new();
    for (mime, kind) in [
        (PAGES_MIME, format(PAGES_MIME)),
        ("image/png", format("PNG")),
        ("image/jpeg", format("JFIF")),
        ("image/bmp", PICTURE),
    ] {
        if offer.has(kind) {
            mimes.push(mime.to_owned());
        }
    }
    if let Some((name, _)) = described.as_deref().and_then(first_described) {
        mimes.push(format!("{NAMED}\"{name}\""));
    }
    if files || offer.has(format(WEB_ADDRESS)) {
        mimes.push(URI_LIST_MIME.to_owned());
    }
    if offer.has(format("Portable Document Format")) {
        mimes.push(PDF_MIME.to_owned());
    }
    if offer.has(TEXT) {
        mimes.push(TEXT_MIME.to_owned());
    }
    mimes
}

/// Whether a list describes more than one file. A drop hands the app one file
/// without a path, so of several attachments Cove takes none: the others
/// would be lost without a word.
fn several(list: &[u8]) -> bool {
    list.first_chunk()
        .is_some_and(|count| u32::from_le_bytes(*count) > 1)
}

/// The name of the first file in a list, and its length where that is given:
/// a count, then for each file 72 bytes about it and 260 letters.
fn first_described(list: &[u8]) -> Option<(String, Option<u64>)> {
    const HAS_SIZE: u32 = 0x40;
    let about = list.get(4..4 + 72 + 520)?;
    let number = |at: usize| u32::from_le_bytes(about[at..at + 4].try_into().unwrap());
    let name = clipboard::text_in(&about[72..]);
    let size = u64::from(number(64)) << 32 | u64::from(number(68));
    (!name.is_empty()).then_some((name, (number(0) & HAS_SIZE != 0).then_some(size)))
}

/// The accepted type to take. Pages of prev's own come first; otherwise a
/// real file comes before its picture, so a dropped photo keeps its path.
fn choose(offer: &Offer<'_>) -> Option<String> {
    let mimes = offered(offer);
    let chosen = choose_mime(&mimes)?;
    if chosen != PAGES_MIME
        && offer.has(FILES)
        && choose_mime(&[URI_LIST_MIME.to_owned()]).is_some()
    {
        return Some(URI_LIST_MIME.to_owned());
    }
    Some(chosen)
}

fn files(offer: &Offer<'_>) -> Vec<std::path::PathBuf> {
    offer
        .read(FILES)
        .map(|block| clipboard::files_in(&block))
        .unwrap_or_default()
}

fn payload_info(offer: &Offer<'_>, chosen: Option<&str>) -> DragPayloadInfo {
    if chosen != Some(URI_LIST_MIME) {
        return DragPayloadInfo::default();
    }
    let files = files(offer);
    let picture =
        |path| is_raster_image_uri(String::from_utf8_lossy(&crate::drag::uri_list(path)).trim());
    DragPayloadInfo {
        file_count: files.len(),
        is_single_image: files.len() == 1 && picture(&files[0]),
    }
}

/// All of what was dragged, or nothing when any of it could not be read.
fn read(offer: &Offer<'_>, mime: &str) -> Option<Vec<u8>> {
    match mime {
        URI_LIST_MIME => {
            let files = files(offer);
            if files.is_empty() {
                let address = offer.read(format(WEB_ADDRESS))?;
                return Some(format!("{}\r\n", clipboard::text_in(&address)).into_bytes());
            }
            Some(
                files
                    .iter()
                    .flat_map(|path| crate::drag::uri_list(path))
                    .collect(),
            )
        }
        TEXT_MIME => Some(clipboard::text_in(&offer.read(TEXT)?).into_bytes()),
        "image/png" => offer.read(format("PNG")),
        "image/jpeg" => offer.read(format("JFIF")),
        "image/bmp" => crate::paste::bmp_file(&offer.read(PICTURE)?),
        PDF_MIME => offer.read(format("Portable Document Format")),
        PAGES_MIME => offer.read(format(PAGES_MIME)),
        named if named.starts_with(NAMED) => {
            let (_, size) = first_described(&offer.read(format(NAMES))?)?;
            let mut contents = offer.read_item(format(CONTENTS), 0)?;
            if let Some(size) = size {
                // Shared memory is often a little longer than what it holds.
                (contents.len() as u64 >= size).then_some(())?;
                contents.truncate(size as usize);
            }
            Some(contents)
        }
        _ => None,
    }
}

/// What the drop would do. Only pages prev itself drags can move. Anything
/// from another program is a copy: that program may delete its own once it
/// hears of a move, before prev has done anything with what it got.
fn effect(allowed: Allowed) -> Effect {
    let moving = OURS.load(Ordering::Relaxed)
        && (prev_windows::pointer::shift_held() || PREFER_MOVE.load(Ordering::Relaxed));
    [
        (moving, Effect::Move),
        (true, Effect::Copy),
        (true, Effect::Link),
    ]
    .into_iter()
    .find(|(wanted, effect)| *wanted && allowed.permits(*effect))
    .map_or(Effect::Nothing, |(_, effect)| effect)
}

/// The pointer shows a copy or move only where letting go adds
/// or opens something. Windows asks again many times a second, so a spot
/// that starts to take the drop after a moment shows it then.
fn over_window(
    surface: usize,
    phase: Phase,
    (x, y): (f64, f64),
    drag: Option<(&Offer<'_>, Allowed)>,
) -> Effect {
    let at = iced::Point::new(x as f32, y as f32);
    let Some((offer, allowed)) = drag.filter(|_| phase != Phase::Left) else {
        set_surface_takes_drop(surface, false);
        clear_surface_drag(surface);
        CHOSEN.set(None);
        emit(DragEvent::Left { surface });
        return Effect::Nothing;
    };
    let blocked = is_surface_blocked(surface);
    if phase == Phase::Entered {
        set_surface_takes_drop(surface, false);
        let chosen = (!blocked).then(|| choose(offer)).flatten();
        let accepted = chosen.is_some();
        if blocked {
            clear_surface_drag(surface);
        } else {
            set_surface_drag(surface, payload_info(offer, chosen.as_deref()));
        }
        CHOSEN.set(chosen);
        emit(DragEvent::Entered {
            surface,
            x,
            y,
            accepted,
        });
    }
    let chosen = CHOSEN.with_borrow(Clone::clone);
    if phase == Phase::Dropped {
        let takes = surface_takes_drop(surface);
        set_surface_takes_drop(surface, false);
        CHOSEN.set(None);
        let done = effect(allowed);
        let read = chosen
            .filter(|_| !blocked && takes && done != Effect::Nothing)
            .and_then(|mime| Some((read(offer, &mime)?, mime)));
        let Some((data, mime)) = read else {
            clear_surface_drag(surface);
            emit(DragEvent::Left { surface });
            return Effect::Nothing;
        };
        MOVED_HERE.store(done == Effect::Move, Ordering::Relaxed);
        emit(DragEvent::Dropped {
            surface,
            x,
            y,
            data,
            mime,
            action: if done == Effect::Move {
                Action::Move
            } else {
                Action::Copy
            },
        });
        return done;
    }
    if blocked {
        CHOSEN.set(None);
        clear_surface_drag(surface);
        return Effect::Nothing;
    }
    if phase == Phase::Moved {
        emit(DragEvent::Moved { surface, x, y });
    }
    if chosen.is_some() && surface_badge_at(surface, at) {
        effect(allowed)
    } else {
        Effect::Nothing
    }
}

/// `data` in the forms other Windows programs read.
fn forms(data: &[(String, Vec<u8>)]) -> Vec<(clipboard::Format, Vec<u8>)> {
    let mut forms: Vec<(clipboard::Format, Vec<u8>)> = Vec::new();
    let mut add = |kind, bytes| {
        if !forms.iter().any(|(known, _)| *known == kind) {
            forms.push((kind, bytes));
        }
    };
    for (mime, bytes) in data {
        match mime.as_str() {
            URI_LIST_MIME => {
                let files: Vec<_> = crate::dnd::parse_uri_list(&String::from_utf8_lossy(bytes))
                    .iter()
                    .filter_map(|uri| crate::dialog::file_uri_to_path(uri))
                    .collect();
                if !files.is_empty() {
                    add(FILES, clipboard::files(&files));
                }
            }
            "image/png" => {
                add(format("PNG"), bytes.clone());
                if let Some(bitmap) = crate::paste::decode(bytes, prev_image::ImageFormat::Png) {
                    add(PICTURE, crate::paste::dib(&bitmap));
                }
            }
            PDF_MIME => add(format("Portable Document Format"), bytes.clone()),
            PAGES_MIME => add(format(PAGES_MIME), bytes.clone()),
            TEXT_MIME => {
                add(TEXT, clipboard::text(&String::from_utf8_lossy(bytes)));
            }
            _ => {}
        }
    }
    // Explorer moves within one drive unless it is told what is wanted.
    add(format("Preferred DropEffect"), 1u32.to_le_bytes().to_vec());
    forms
}

/// Starts `drag` from the window the pointer button is held on, and
/// reports its end through the handler.
pub fn start_drag(drag: Drag) -> bool {
    // Only a window the reader holds the mouse in has anything to drag.
    if prev_windows::window::in_use().is_none() {
        return false;
    }
    let picture = drag.icon.as_ref().and_then(|icon| {
        if icon.page.is_some() {
            return ghost::carried(icon);
        }
        (!icon.rgba.is_empty()).then(|| system::Picture {
            width: icon.width,
            height: icon.height,
            rgba: icon.rgba.clone(),
            held_at: icon.hotspot,
        })
    });
    OURS.store(true, Ordering::Relaxed);
    MOVED_HERE.store(false, Ordering::Relaxed);
    let started = system::start(forms(&drag.data), drag.allow_move, picture, |ended| {
        OURS.store(false, Ordering::Relaxed);
        let moved = MOVED_HERE.swap(false, Ordering::Relaxed);
        emit(DragEvent::SourceEnded {
            action: ended.map(|_| if moved { Action::Move } else { Action::Copy }),
        });
    });
    if !started {
        OURS.store(false, Ordering::Relaxed);
    }
    started
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dragged_file_goes_out_as_a_file_and_comes_back_the_same() {
        let path = std::path::Path::new(r"C:\Graded work\Quiz 3 – résumé.pdf");
        let forms = forms(&crate::drag::file_data(path));
        let block = &forms.iter().find(|(kind, _)| *kind == FILES).unwrap().1;
        assert_eq!(clipboard::files_in(block), [path]);
    }

    #[test]
    fn a_dragged_attachment_tells_its_name_and_length() {
        let mut list = 1u32.to_le_bytes().to_vec();
        list.resize(4 + 592, 0);
        assert_eq!(first_described(&list), None);
        list[76..76 + 14].copy_from_slice(&clipboard::text("Essay.")[..14]);
        assert_eq!(first_described(&list), Some(("Essay.".into(), None)));
        list[4] = 0x40;
        list[4 + 68..4 + 72].copy_from_slice(&900u32.to_le_bytes());
        assert_eq!(first_described(&list), Some(("Essay.".into(), Some(900))));
        assert_eq!(first_described(&list[..400]), None);
        assert!(!several(&list) && !several(&[]));
        list[0] = 3;
        assert!(several(&list));
    }

    #[test]
    fn text_and_pictures_go_out_in_every_form_programs_read() {
        let bitmap = prev_pdf::engine::Bitmap {
            width: 2,
            height: 1,
            pixels: vec![9, 8, 7, 255, 1, 2, 3, 255],
        };
        let png = crate::drag::png(&bitmap).unwrap();
        let forms = forms(&[
            ("image/png".into(), png),
            (TEXT_MIME.into(), b"caption".to_vec()),
        ]);
        let kinds: Vec<_> = forms.iter().map(|(kind, _)| *kind).collect();
        assert_eq!(
            kinds,
            [format("PNG"), PICTURE, TEXT, format("Preferred DropEffect")]
        );
        assert_eq!(clipboard::text_in(&forms[2].1), "caption");
    }
}
