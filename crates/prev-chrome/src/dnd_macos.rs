//! Drag and drop on macOS, in the types the Wayland side uses: drags over
//! a window reach prev through the vendored winit's hook and are reported
//! as `DragEvent`s with the data in the MIME types prev reads, and drags
//! prev starts put their data on the drag pasteboard in the types other
//! Mac apps read.

#![allow(
    unsafe_code,
    reason = "Calls macOS AppKit NSDraggingSource/NSDraggingDestination Objective-C FFI"
)]

mod incoming;
mod outgoing;

pub use incoming::*;
pub use outgoing::*;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{
    AllocAnyThread, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, class, define_class,
    msg_send,
};
use objc2_app_kit::{
    NSApplication, NSAttributedStringNSStringDrawing, NSBitmapImageRep, NSColor,
    NSDeviceRGBColorSpace, NSDragOperation, NSDraggingContext, NSDraggingInfo, NSDraggingItem,
    NSDraggingSession, NSDraggingSource, NSEvent, NSEventModifierFlags, NSEventType, NSFont,
    NSFontAttributeName, NSFontWeight, NSFontWeightSemibold, NSForegroundColorAttributeName,
    NSGraphicsContext, NSImage, NSPasteboard, NSPasteboardItem, NSView, NSWindow,
};
use objc2_foundation::{
    NSArray, NSAttributedString, NSData, NSDictionary, NSInteger, NSPoint, NSRect, NSSize,
    NSString, NSURL,
};
use winit::platform::drag_drop::{self, Phase};

use crate::dnd::{Action, Drag, DragEvent, DragPayloadInfo, URI_LIST_MIME};

type Handler = Box<dyn Fn(DragEvent) + Send + Sync>;

static HANDLER: RwLock<Option<Handler>> = RwLock::new(None);
static ACCEPTED: RwLock<Vec<String>> = RwLock::new(Vec::new());
static PREFER_MOVE: AtomicBool = AtomicBool::new(false);
static DRAGGING_FILE_COUNT: AtomicUsize = AtomicUsize::new(0);
static SURFACE_DRAGS: RwLock<Option<HashMap<usize, DragPayloadInfo>>> = RwLock::new(None);
static BLOCKED_SURFACES: RwLock<Option<HashSet<usize>>> = RwLock::new(None);
/// The windows whose app last said that letting go at the pointer
/// would add or open what is dragged. Only over those does macOS show the
/// green plus; anywhere else the drag shows a plain pointer.
static TAKING_SURFACES: RwLock<Option<HashSet<usize>>> = RwLock::new(None);

const TEXT_MIME: &str = "text/plain;charset=utf-8";
const PAGES_MIME: &str = crate::paste::PAGES_TYPE;
const PDF_MIME: &str = "application/pdf";

/// Pasteboard types and the MIME types prev knows them by, most wanted
/// first. Files and web addresses both become a URI list.
const TYPES: &[(&str, &str)] = &[
    (PAGES_MIME, "run.prev.pages"),
    ("image/png", "public.png"),
    ("image/jpeg", "public.jpeg"),
    ("image/webp", "org.webmproject.webp"),
    ("image/avif", "public.avif"),
    ("image/tiff", "public.tiff"),
    ("image/bmp", "com.microsoft.bmp"),
    ("image/gif", "com.compuserve.gif"),
    (URI_LIST_MIME, FILE_URL),
    (URI_LIST_MIME, FILENAMES_TYPE),
    (URI_LIST_MIME, WEB_URL),
    (PDF_MIME, PDF_TYPE),
    (TEXT_MIME, "public.utf8-plain-text"),
];
const FILE_URL: &str = "public.file-url";
const FILENAMES_TYPE: &str = "NSFilenamesPboardType";
const WEB_URL: &str = "public.url";
const PDF_TYPE: &str = "com.adobe.pdf";

pub fn set_drag_handler(handler: impl Fn(DragEvent) + Send + Sync + 'static) {
    *HANDLER.write().unwrap_or_else(|poison| poison.into_inner()) = Some(Box::new(handler));
    drag_drop::set_hook(|phase, window, info| {
        let Some(mtm) = MainThreadMarker::new() else {
            return 0;
        };
        // SAFETY: winit passes its live NSWindow and, but for some exits,
        // the NSDraggingInfo AppKit gave it, for the length of this call.
        let window = unsafe { &*window.cast::<NSWindow>() };
        let info = unsafe { info.cast::<ProtocolObject<dyn NSDraggingInfo>>().as_ref() };
        over_window(mtm, phase, window, info)
    });
}

pub fn set_accepted_mimes(mimes: Vec<String>) {
    *ACCEPTED
        .write()
        .unwrap_or_else(|poison| poison.into_inner()) = mimes;
}

pub fn set_prefer_move(prefer: bool) {
    PREFER_MOVE.store(prefer, Ordering::Relaxed);
}

/// Number of local file URLs carried by the active macOS drag, or 0 if none.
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

fn surface_drag(surface: usize) -> Option<DragPayloadInfo> {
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

/// Marks `surface` (a window's content view) as refusing or accepting drops,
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

/// The app says whether letting go over `surface` (a window's
/// content view) at the pointer would add or open what is dragged.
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

// Both Iced's update and AppKit's draggingUpdated run on the main thread.
// AppKit must answer before Iced handles the queued move. Keep only a hit
// test of the visible file targets here, never a window or a document.
type FileBadge = Box<dyn Fn(iced::Point, DragPayloadInfo) -> bool>;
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
    // The view outlives individual drags. Never reuse a different surface's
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

/// What to tell AppKit while a drag is over a window. With no
/// type the window reads, nothing. Over a spot where letting go adds or
/// opens (`takes`), the drop's own operation: the copy that draws the
/// green plus, or a move. Anywhere else no plus: the generic operation
/// draws a plain pointer without the green plus, keeps AppKit sending
/// updates across the window, and keeps stationary brief-hold split drops
/// deliverable once the hold finishes; `Phase::Perform` then refuses any
/// release whose `takes` flag is still false so the dragged picture slides
/// back cleanly.
fn shown_operation(
    _phase: Phase,
    accepted: bool,
    takes: bool,
    wanted: NSDragOperation,
    allowed: NSDragOperation,
) -> NSDragOperation {
    if !accepted {
        NSDragOperation::None
    } else if takes {
        wanted
    } else if allowed.contains(NSDragOperation::Generic) {
        NSDragOperation::Generic
    } else {
        NSDragOperation::None
    }
}

pub fn is_surface_blocked(surface: usize) -> bool {
    BLOCKED_SURFACES
        .read()
        .unwrap_or_else(|poison| poison.into_inner())
        .as_ref()
        .is_some_and(|set| set.contains(&surface))
}

fn emit(event: DragEvent) {
    if let Ok(handler) = HANDLER.read()
        && let Some(handler) = handler.as_ref()
    {
        handler(event);
    }
}

/// Lets the window whose content view is `view` take the types prev
/// reads. On the main thread, once the window exists.
pub fn register(view: usize) {
    // SAFETY: `view` is the content view winit made for a live window.
    let view = unsafe { &*(view as *const NSView) };
    let Some(window) = view.window() else {
        return;
    };
    let mut names: Vec<&str> = TYPES.iter().map(|(_, name)| *name).collect();
    names.dedup();
    let names: Vec<Retained<NSString>> = names.into_iter().map(NSString::from_str).collect();
    window.registerForDraggedTypes(&NSArray::from_retained_slice(&names));
}

#[cfg(test)]
mod tests;
