//! What is dragged over each window, and what its app says about dropping
//! there. The system's side of a drag is in `dnd_system`.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::dnd::{DragEvent, DragPayloadInfo};

pub(crate) type Handler = Box<dyn Fn(DragEvent) + Send + Sync>;

pub(crate) static HANDLER: RwLock<Option<Handler>> = RwLock::new(None);
pub(crate) static ACCEPTED: RwLock<Vec<String>> = RwLock::new(Vec::new());
pub(crate) static PREFER_MOVE: AtomicBool = AtomicBool::new(false);
pub(crate) static DRAGGING_FILE_COUNT: AtomicUsize = AtomicUsize::new(0);
pub(crate) static SURFACE_DRAGS: RwLock<Option<HashMap<usize, DragPayloadInfo>>> =
    RwLock::new(None);
pub(crate) static BLOCKED_SURFACES: RwLock<Option<HashSet<usize>>> = RwLock::new(None);
/// The windows whose app last said that letting go at the pointer
/// would add or open what is dragged. Only over those does the pointer show
/// a copy or a move; anywhere else it shows that nothing would happen.
pub(crate) static TAKING_SURFACES: RwLock<Option<HashSet<usize>>> = RwLock::new(None);

pub fn set_accepted_mimes(mimes: Vec<String>) {
    *ACCEPTED
        .write()
        .unwrap_or_else(|poison| poison.into_inner()) = mimes;
}

pub fn set_prefer_move(prefer: bool) {
    PREFER_MOVE.store(prefer, Ordering::Relaxed);
}

/// How many files the drag under way carries.
pub fn dragging_file_count() -> usize {
    DRAGGING_FILE_COUNT.load(Ordering::Relaxed)
}

/// Active drag payload summary for `surface` (per-window so exiting another
/// window or performing a drop never wipes out queued Entered/Moved events).
pub fn dragging_info_for(surface: usize) -> DragPayloadInfo {
    surface_drag(surface).unwrap_or_else(|| DragPayloadInfo {
        file_count: dragging_file_count(),
        is_single_image: false,
    })
}

pub(crate) fn surface_drag(surface: usize) -> Option<DragPayloadInfo> {
    SURFACE_DRAGS
        .read()
        .unwrap_or_else(|poison| poison.into_inner())
        .as_ref()
        .and_then(|map| map.get(&surface).copied())
}

pub fn set_surface_drag(surface: usize, info: DragPayloadInfo) {
    DRAGGING_FILE_COUNT.store(info.file_count, Ordering::Relaxed);
    let mut guard = SURFACE_DRAGS
        .write()
        .unwrap_or_else(|poison| poison.into_inner());
    guard.get_or_insert_with(HashMap::new).insert(surface, info);
}

/// Clears cached drag metadata for `surface` once the app finishes handling
/// `DragEvent::Dropped` or `DragEvent::Left`.
pub fn clear_surface_drag(surface: usize) {
    let remaining = {
        let mut guard = SURFACE_DRAGS
            .write()
            .unwrap_or_else(|poison| poison.into_inner());
        if let Some(map) = guard.as_mut() {
            map.remove(&surface);
            map.values().map(|info| info.file_count).max().unwrap_or(0)
        } else {
            0
        }
    };
    DRAGGING_FILE_COUNT.store(remaining, Ordering::Relaxed);
}

/// Marks `surface`, a window, as refusing or accepting drops,
/// such as while a PDF window's file is being renamed.
pub fn set_surface_blocked(surface: usize, blocked: bool) {
    let mut guard = BLOCKED_SURFACES
        .write()
        .unwrap_or_else(|poison| poison.into_inner());
    let set = guard.get_or_insert_with(HashSet::new);
    if blocked {
        set.insert(surface);
    } else {
        set.remove(&surface);
    }
}

/// The app says whether letting go over `surface`, a window, at the
/// pointer would add or open what is dragged.
pub fn set_surface_takes_drop(surface: usize, takes: bool) {
    let mut guard = TAKING_SURFACES
        .write()
        .unwrap_or_else(|poison| poison.into_inner());
    let set = guard.get_or_insert_with(HashSet::new);
    if takes {
        set.insert(surface);
    } else {
        set.remove(&surface);
    }
}

pub fn surface_takes_drop(surface: usize) -> bool {
    TAKING_SURFACES
        .read()
        .unwrap_or_else(|poison| poison.into_inner())
        .as_ref()
        .is_some_and(|set| set.contains(&surface))
}

// Windows asks what a drop would do before iced handles the queued move, on
// the same thread. Keep only a hit test of the visible file targets here,
// never a window or a document.
pub(crate) type FileBadge = Box<dyn Fn(iced::Point, DragPayloadInfo) -> bool>;
thread_local! {
    static FILE_BADGES: RefCell<HashMap<usize, FileBadge>> = RefCell::new(HashMap::new());
}

pub fn set_file_badge(
    surface: usize,
    hit: impl Fn(iced::Point, DragPayloadInfo) -> bool + 'static,
) {
    FILE_BADGES.with_borrow_mut(|badges| badges.insert(surface, Box::new(hit)));
}

pub fn clear_file_badge(surface: usize) {
    FILE_BADGES.with_borrow_mut(|badges| badges.remove(&surface));
}

pub fn surface_badge_at(surface: usize, at: iced::Point) -> bool {
    // The window outlives individual drags. Never reuse a different surface's
    // file count or apply file targets to Cove's page drags.
    let Some(info) = surface_drag(surface).filter(|info| info.file_count > 0) else {
        return surface_takes_drop(surface);
    };
    FILE_BADGES.with_borrow(|badges| {
        badges
            .get(&surface)
            .map_or_else(|| surface_takes_drop(surface), |hit| hit(at, info))
    })
}

pub fn is_surface_blocked(surface: usize) -> bool {
    BLOCKED_SURFACES
        .read()
        .unwrap_or_else(|poison| poison.into_inner())
        .as_ref()
        .is_some_and(|set| set.contains(&surface))
}

pub(crate) fn emit(event: DragEvent) {
    if let Ok(handler) = HANDLER.read()
        && let Some(handler) = handler.as_ref()
    {
        handler(event);
    }
}

/// The accepted type to take from `offered`, if any; a type ending in `*`
/// takes any type starting with the rest.
pub(crate) fn choose_mime(offered: &[String]) -> Option<String> {
    let accepted = ACCEPTED.read().unwrap_or_else(|poison| poison.into_inner());
    accepted
        .iter()
        .find_map(|wanted| match wanted.strip_suffix('*') {
            Some(prefix) => offered
                .iter()
                .find(|mime| mime.starts_with(prefix))
                .cloned(),
            None => offered.contains(wanted).then(|| wanted.clone()),
        })
}

/// Whether `uri` points to a local raster image file (rather than a PDF or
/// document), used so Markup mode keeps photo-stamping while PDF drags still
/// show the Two-Card Drop Overlay.
pub(crate) fn is_raster_image_uri(uri: &str) -> bool {
    let Some(path) = crate::dialog::file_uri_to_path(uri) else {
        return false;
    };
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "avif" | "tif" | "tiff" | "bmp" | "gif" | "heic" | "heif"
    )
}
