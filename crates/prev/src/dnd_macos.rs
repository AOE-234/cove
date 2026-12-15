//! Drag and drop on macOS, in the types the Wayland side uses: drags over
//! a window reach prev through the vendored winit's hook and are reported
//! as `DragEvent`s with the data in the MIME types prev reads, and drags
//! prev starts put their data on the drag pasteboard in the types other
//! Mac apps read.

#![allow(unsafe_code)]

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
/// Wish 275: the windows whose app last said that letting go at the pointer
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
    SURFACE_DRAGS
        .read()
        .unwrap_or_else(|poison| poison.into_inner())
        .as_ref()
        .and_then(|map| map.get(&surface).copied())
        .unwrap_or_else(|| DragPayloadInfo {
            file_count: dragging_file_count(),
            is_single_image: false,
        })
}

fn set_surface_drag(surface: usize, info: DragPayloadInfo) {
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

/// Wish 275: the app says whether letting go over `surface` (a window's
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

/// What to tell AppKit while a drag is over a window (wish 275). With no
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

// --- Drops onto prev ---------------------------------------------------

thread_local! {
    /// The type the drag over a window would be taken in.
    static CHOSEN: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The MIME types the pasteboard offers, from its pasteboard types.
fn offered(pasteboard: &NSPasteboard) -> Vec<String> {
    let names: Vec<String> = pasteboard
        .types()
        .map(|types| types.iter().map(|name| name.to_string()).collect())
        .unwrap_or_default();
    let mut mimes: Vec<String> = Vec::new();
    for (mime, name) in TYPES {
        if names.iter().any(|offered| offered == name) && !mimes.iter().any(|m| m == mime) {
            mimes.push((*mime).to_owned());
        }
    }
    mimes
}

/// The accepted type to take from `offered`, if any; a type ending in `*`
/// takes any type starting with the rest.
fn choose_mime(offered: &[String]) -> Option<String> {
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

/// Reads local file URIs from `pasteboard` across modern `public.file-url`
/// items, `NSURL` objects, and legacy `NSFilenamesPboardType` property lists.
fn read_file_urls(pasteboard: &NSPasteboard) -> Vec<String> {
    let from_items: Vec<String> = pasteboard
        .pasteboardItems()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.stringForType(&NSString::from_str(FILE_URL)))
                .map(|url| file_uri(&url.to_string()))
                .filter(|uri| uri.starts_with("file://"))
                .collect()
        })
        .unwrap_or_default();
    if !from_items.is_empty() {
        return from_items;
    }
    // SAFETY: `NSURL` conforms to `NSPasteboardReading`; passing no options
    // reads every URL on the pasteboard and we filter strictly to file URLs.
    let from_objects: Vec<String> = unsafe {
        pasteboard.readObjectsForClasses_options(&NSArray::from_slice(&[NSURL::class()]), None)
    }
    .map(|objects| {
        objects
            .iter()
            .filter_map(|obj| obj.downcast::<NSURL>().ok())
            .filter(|url| url.isFileURL())
            .filter_map(|url| {
                url.filePathURL()
                    .and_then(|u| u.path())
                    .or_else(|| url.path())
            })
            .map(|path| {
                let uri = crate::drag::uri_list(std::path::Path::new(&path.to_string()));
                String::from_utf8_lossy(&uri).trim_end().to_owned()
            })
            .collect()
    })
    .unwrap_or_default();
    if !from_objects.is_empty() {
        return from_objects;
    }
    pasteboard
        .propertyListForType(&NSString::from_str(FILENAMES_TYPE))
        .and_then(|list| list.downcast::<NSArray<AnyObject>>().ok())
        .map(|array| {
            array
                .iter()
                .filter_map(|entry| entry.downcast::<NSString>().ok())
                .map(|path| {
                    let uri = crate::drag::uri_list(std::path::Path::new(&path.to_string()));
                    String::from_utf8_lossy(&uri).trim_end().to_owned()
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Whether `uri` points to a local raster image file (rather than a PDF or
/// document), used so Markup mode keeps photo-stamping while PDF drags still
/// show the Two-Card Drop Overlay.
fn is_raster_image_uri(uri: &str) -> bool {
    let Some(path) = crate::dialog::file_uri_to_path(uri) else {
        return false;
    };
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png"
            | "jpg"
            | "jpeg"
            | "webp"
            | "avif"
            | "tif"
            | "tiff"
            | "bmp"
            | "gif"
            | "heic"
            | "heif"
            | "jxl"
    )
}

fn payload_info(pasteboard: &NSPasteboard, chosen: Option<&str>) -> DragPayloadInfo {
    if chosen != Some(URI_LIST_MIME) {
        return DragPayloadInfo::default();
    }
    let files = read_file_urls(pasteboard);
    DragPayloadInfo {
        file_count: files.len(),
        is_single_image: files.len() == 1 && is_raster_image_uri(&files[0]),
    }
}

/// Whether `pasteboard` carries a local file URL or legacy filename list.
fn has_file_url(pasteboard: &NSPasteboard) -> bool {
    pasteboard.types().is_some_and(|types| {
        types.iter().any(|name| {
            let s = name.to_string();
            s == FILE_URL || s == FILENAMES_TYPE
        })
    })
}

/// The accepted type to take from `pasteboard`. Cove's own page payloads stay
/// first; otherwise a real local file URL takes priority over raw image bytes
/// so a dropped photo keeps its file path and respects reading-mode drop rules.
fn choose_pasteboard_mime(pasteboard: &NSPasteboard) -> Option<String> {
    let mimes = offered(pasteboard);
    let chosen = choose_mime(&mimes)?;
    if chosen != PAGES_MIME
        && has_file_url(pasteboard)
        && mimes.iter().any(|mime| mime == URI_LIST_MIME)
        && ACCEPTED
            .read()
            .unwrap_or_else(|poison| poison.into_inner())
            .iter()
            .any(|wanted| wanted == URI_LIST_MIME)
    {
        return Some(URI_LIST_MIME.to_owned());
    }
    Some(chosen)
}

/// The drag's data as `mime`.
fn read(pasteboard: &NSPasteboard, mime: &str) -> Vec<u8> {
    let string = |name: &str| {
        pasteboard
            .stringForType(&NSString::from_str(name))
            .map(|text| text.to_string())
    };
    match mime {
        URI_LIST_MIME => {
            let files = read_file_urls(pasteboard);
            let uris = if files.is_empty() {
                string(WEB_URL).into_iter().collect()
            } else {
                files
            };
            uris.iter()
                .map(|uri| format!("{uri}\r\n"))
                .collect::<String>()
                .into_bytes()
        }
        TEXT_MIME => string("public.utf8-plain-text")
            .unwrap_or_default()
            .into_bytes(),
        _ => TYPES
            .iter()
            .find(|(candidate, _)| *candidate == mime)
            .and_then(|(_, name)| pasteboard.dataForType(&NSString::from_str(name)))
            .map(|data| data.to_vec())
            .unwrap_or_default(),
    }
}

/// `url` as a plain `file://` URI. Finder puts file reference URLs on the
/// drag pasteboard, as `file:///.file/id=…`, which name the file by its
/// id; they are resolved to its path.
fn file_uri(url: &str) -> String {
    if !url.contains("/.file/id=") {
        return url.to_owned();
    }
    let Some(path) = NSURL::URLWithString(&NSString::from_str(url))
        .and_then(|url| url.filePathURL())
        .and_then(|url| url.path())
    else {
        return url.to_owned();
    };
    let uri = crate::drag::uri_list(std::path::Path::new(&path.to_string()));
    String::from_utf8_lossy(&uri).trim_end().to_owned()
}

/// Where the drag is in `window`'s content view, in logical pixels from
/// its top left, as iced counts.
fn local(window: &NSWindow, info: &ProtocolObject<dyn NSDraggingInfo>) -> (f64, f64) {
    let point = info.draggingLocation();
    let Some(view) = window.contentView() else {
        return (point.x, point.y);
    };
    let point = view.convertPoint_fromView(point, None);
    if view.isFlipped() {
        (point.x, point.y)
    } else {
        (point.x, view.bounds().size.height - point.y)
    }
}

fn surface(window: &NSWindow) -> usize {
    window
        .contentView()
        .map_or(0, |view| Retained::as_ptr(&view) as usize)
}

/// Whether Shift or Command, the keys that move, is held: by the event
/// AppKit is handling, which carries the keys of remote and synthetic
/// input too, or by the keyboard.
fn move_held() -> bool {
    let current = MainThreadMarker::new()
        .and_then(|mtm| NSApplication::sharedApplication(mtm).currentEvent())
        .is_some_and(|event| move_modifiers(event.modifierFlags()));
    current || move_modifiers(NSEvent::modifierFlags_class())
}

fn move_modifiers(flags: NSEventModifierFlags) -> bool {
    flags.intersects(NSEventModifierFlags::Shift | NSEventModifierFlags::Command)
}

/// Whether Control, which sends a drop to the sidebar, is held. Asked of
/// the keyboard: while another app's drag is under way, prev is not the
/// active app and hears no key changes.
pub fn control_held() -> bool {
    sidebar_modifiers(NSEvent::modifierFlags_class())
}

fn sidebar_modifiers(flags: NSEventModifierFlags) -> bool {
    flags.contains(NSEventModifierFlags::Control) && !flags.contains(NSEventModifierFlags::Command)
}

/// What the drop would do: move with Shift or Command when the source
/// allows it, else copy. AppKit narrows what other apps offer while a key
/// is held (Control to a link, Command to a generic operation); prev
/// takes those as copies, since it reads what is dropped either way.
fn operation(info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
    let allowed = info.draggingSourceOperationMask();
    let moving = move_held() || PREFER_MOVE.load(Ordering::Relaxed);
    [
        (moving, NSDragOperation::Move),
        (true, NSDragOperation::Copy),
        (true, NSDragOperation::Generic),
        (true, NSDragOperation::Link),
        (true, NSDragOperation::Move),
    ]
    .into_iter()
    .find(|(wanted, operation)| *wanted && allowed.contains(*operation))
    .map_or(NSDragOperation::None, |(_, operation)| operation)
}

fn over_window(
    _mtm: MainThreadMarker,
    phase: Phase,
    window: &NSWindow,
    info: Option<&ProtocolObject<dyn NSDraggingInfo>>,
) -> usize {
    let surface = surface(window);
    match (phase, info) {
        (Phase::Entered, Some(info)) => {
            set_surface_takes_drop(surface, false);
            let (x, y) = local(window, info);
            if is_surface_blocked(surface) {
                CHOSEN.with(|slot| *slot.borrow_mut() = None);
                clear_surface_drag(surface);
                emit(DragEvent::Entered {
                    surface,
                    x,
                    y,
                    accepted: false,
                });
                return 0;
            }
            let pasteboard = info.draggingPasteboard();
            let chosen = choose_pasteboard_mime(&pasteboard);
            let accepted = chosen.is_some();
            let drag_info = payload_info(&pasteboard, chosen.as_deref());
            set_surface_drag(surface, drag_info);
            CHOSEN.with(|slot| *slot.borrow_mut() = chosen);
            emit(DragEvent::Entered {
                surface,
                x,
                y,
                accepted,
            });
            shown_operation(
                phase,
                accepted,
                surface_takes_drop(surface),
                operation(info),
                info.draggingSourceOperationMask(),
            )
            .0
        }
        (Phase::Updated, Some(info)) => {
            if is_surface_blocked(surface) {
                CHOSEN.with(|slot| *slot.borrow_mut() = None);
                clear_surface_drag(surface);
                return 0;
            }
            let pasteboard = info.draggingPasteboard();
            let has_chosen = CHOSEN.with(|slot| {
                if slot.borrow().is_none() {
                    let chosen = choose_pasteboard_mime(&pasteboard);
                    if chosen.is_some() {
                        set_surface_drag(surface, payload_info(&pasteboard, chosen.as_deref()));
                        *slot.borrow_mut() = chosen;
                    }
                }
                slot.borrow().is_some()
            });
            // Only probe `payload_info` once per drag surface (`Phase::Entered`
            // or lazy first `Updated` when `CHOSEN` was empty) so 120 Hz mouse
            // updates never re-query `NSPasteboard` or `NSURL::filePathURL()`.
            let already_probed = SURFACE_DRAGS
                .read()
                .unwrap_or_else(|poison| poison.into_inner())
                .as_ref()
                .is_some_and(|map| map.contains_key(&surface));
            if has_chosen && !already_probed {
                let chosen = CHOSEN.with(|slot| slot.borrow().clone());
                set_surface_drag(surface, payload_info(&pasteboard, chosen.as_deref()));
            }
            let (x, y) = local(window, info);
            emit(DragEvent::Moved { surface, x, y });
            shown_operation(
                phase,
                has_chosen,
                surface_takes_drop(surface),
                operation(info),
                info.draggingSourceOperationMask(),
            )
            .0
        }
        (Phase::Perform, Some(info)) => {
            // Keep per-surface drag metadata alive until `app::handle_drag`
            // consumes queued `Entered`/`Moved`/`Dropped` events in FIFO order,
            // so a `Moved` immediately before `Perform` never sees file_count == 0.
            let takes = surface_takes_drop(surface);
            set_surface_takes_drop(surface, false);
            if is_surface_blocked(surface) || !takes {
                CHOSEN.with(|slot| *slot.borrow_mut() = None);
                clear_surface_drag(surface);
                emit(DragEvent::Left { surface });
                return 0;
            }
            let pasteboard = info.draggingPasteboard();
            let Some(mime) = CHOSEN
                .with(|slot| slot.borrow_mut().take())
                .or_else(|| choose_pasteboard_mime(&pasteboard))
            else {
                return 0;
            };
            let done = operation(info);
            let (x, y) = local(window, info);
            emit(DragEvent::Dropped {
                surface,
                x,
                y,
                data: read(&pasteboard, &mime),
                mime,
                action: if done == NSDragOperation::Move {
                    Action::Move
                } else {
                    Action::Copy
                },
            });
            1
        }
        (Phase::Exited, _) => {
            set_surface_takes_drop(surface, false);
            clear_surface_drag(surface);
            CHOSEN.with(|slot| *slot.borrow_mut() = None);
            emit(DragEvent::Left { surface });
            0
        }
        _ => 0,
    }
}

// --- Drags out of prev -------------------------------------------------

fn source_mask(
    context: NSDraggingContext,
    allow_move: bool,
    move_held: impl FnOnce() -> bool,
) -> NSDragOperation {
    if context == NSDraggingContext::WithinApplication {
        if allow_move && move_held() {
            NSDragOperation::Move | NSDragOperation::Generic
        } else {
            NSDragOperation::Copy | NSDragOperation::Generic
        }
    } else {
        NSDragOperation::Copy
    }
}

define_class!(
    /// Reports how a drag prev started ended.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PrevDragSource"]
    #[ivars = bool]
    struct DragSource;

    unsafe impl NSObjectProtocol for DragSource {}

    unsafe impl NSDraggingSource for DragSource {
        /// Always copy to Finder and other apps. Shift and Command may
        /// request a move within this app when the drag allows it.
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn mask(
            &self,
            _session: &NSDraggingSession,
            context: NSDraggingContext,
        ) -> NSDragOperation {
            source_mask(context, *self.ivars(), move_held)
        }

        /// What prev offers decides alone: AppKit would otherwise narrow
        /// it while Command is held, leaving no move.
        #[unsafe(method(ignoreModifierKeysForDraggingSession:))]
        fn ignore_modifier_keys(&self, _session: &NSDraggingSession) -> bool {
            true
        }

        #[unsafe(method(draggingSession:endedAtPoint:operation:))]
        fn ended(&self, _session: &NSDraggingSession, _point: NSPoint, operation: NSDragOperation) {
            let action = if operation.is_empty() {
                None
            } else if operation.contains(NSDragOperation::Move) {
                Some(Action::Move)
            } else {
                Some(Action::Copy)
            };
            emit(DragEvent::SourceEnded { action });
        }
    }
);

impl DragSource {
    fn new(mtm: MainThreadMarker, allow_move: bool) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(allow_move);
        // SAFETY: NSObject's designated initializer.
        unsafe { msg_send![super(this), init] }
    }
}

thread_local! {
    /// The source of the drag under way; AppKit does not keep it.
    static SOURCE: RefCell<Option<Retained<DragSource>>> = const { RefCell::new(None) };
}

/// The pasteboard items for `data`: one per file, the first also carrying
/// the other types, or one item when there are no files.
fn items(data: &[(String, Vec<u8>)]) -> Vec<Retained<NSPasteboardItem>> {
    let files = data
        .iter()
        .filter(|(mime, _)| mime == URI_LIST_MIME)
        .flat_map(|(_, bytes)| crate::dnd::parse_uri_list(&String::from_utf8_lossy(bytes)))
        .filter(|uri| uri.starts_with("file://"))
        .filter_map(|uri| NSURL::URLWithString(&NSString::from_str(&uri)))
        .filter(|url| url.isFileURL())
        .filter_map(|url| url.absoluteString());
    let first = NSPasteboardItem::new();
    for (mime, bytes) in data {
        match mime.as_str() {
            URI_LIST_MIME => {}
            "image/png" => {
                first.setData_forType(
                    &NSData::with_bytes(bytes),
                    &NSString::from_str("public.png"),
                );
            }
            PAGES_MIME => {
                first.setData_forType(
                    &NSData::with_bytes(bytes),
                    &NSString::from_str("run.prev.pages"),
                );
            }
            "application/pdf" => {
                first.setData_forType(
                    &NSData::with_bytes(bytes),
                    &NSString::from_str("com.adobe.pdf"),
                );
            }
            text if text.starts_with("text/plain") => {
                let text = NSString::from_str(&String::from_utf8_lossy(bytes));
                first.setString_forType(&text, &NSString::from_str("public.utf8-plain-text"));
            }
            _ => {}
        }
    }
    let mut items = vec![first];
    for (index, file) in files.enumerate() {
        let item = if index == 0 {
            items[0].clone()
        } else {
            let item = NSPasteboardItem::new();
            items.push(item.clone());
            item
        };
        item.setString_forType(&file, &NSString::from_str(FILE_URL));
    }
    items
}

fn rgba_rep(width: u32, height: u32) -> Option<Retained<NSBitmapImageRep>> {
    // SAFETY: a null plane pointer asks AppKit to allocate the packed pixels.
    unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            width as NSInteger,
            height as NSInteger,
            8, 4, true, false, NSDeviceRGBColorSpace,
            (width * 4) as NSInteger, 32,
        )
    }
}

/// `icon` as an image `scale` screen pixels to the point.
fn image(icon: &crate::dnd::Icon, scale: f64) -> Option<Retained<NSImage>> {
    let rep = rgba_rep(icon.width, icon.height)?;
    let pixels = rep.bitmapData();
    if pixels.is_null() {
        return None;
    }
    let length = (icon.width * icon.height * 4) as usize;
    // SAFETY: AppKit allocated `length` bytes for the plane above.
    let target = unsafe { std::slice::from_raw_parts_mut(pixels, length) };
    // AppKit's bitmaps hold premultiplied alpha.
    for (out, pixel) in target
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(icon.rgba.as_chunks::<4>().0)
    {
        let alpha = u16::from(pixel[3]);
        for channel in 0..3 {
            out[channel] = ((u16::from(pixel[channel]) * alpha) / 255) as u8;
        }
        out[3] = pixel[3];
    }
    let size = NSSize::new(
        f64::from(icon.width) / scale,
        f64::from(icon.height) / scale,
    );
    let image = NSImage::initWithSize(NSImage::alloc(), size);
    image.addRepresentation(&rep);
    Some(image)
}

fn color(value: iced::Color) -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(
        value.r.into(),
        value.g.into(),
        value.b.into(),
        value.a.into(),
    )
}

fn rounded(rect: NSRect, radius: f64) -> Retained<AnyObject> {
    // SAFETY: NSBezierPath is an AppKit class and the constructor returns
    // a path retained by objc2 for use on this thread.
    unsafe {
        msg_send![class!(NSBezierPath), bezierPathWithRoundedRect: rect, xRadius: radius, yRadius: radius]
    }
}

fn drag_text(
    value: &str,
    size: f64,
    weight: NSFontWeight,
    ink: iced::Color,
) -> Retained<NSAttributedString> {
    let font = NSFont::systemFontOfSize_weight(size, weight);
    let ink = color(ink);
    // SAFETY: these names are AppKit's font and foreground attributes;
    // their values are an NSFont and an NSColor respectively.
    unsafe {
        let attrs = NSDictionary::from_slices(
            &[NSFontAttributeName, NSForegroundColorAttributeName],
            &[&*font as &AnyObject, &*ink as &AnyObject],
        );
        NSAttributedString::initWithString_attributes(
            NSAttributedString::alloc(),
            &NSString::from_str(value),
            Some(&attrs),
        )
    }
}

fn draw_centered(text: &NSAttributedString, rect: NSRect) {
    let size = text.size();
    text.drawAtPoint(NSPoint::new(
        rect.origin.x + (rect.size.width - size.width) / 2.,
        rect.origin.y + (rect.size.height - size.height) / 2.,
    ));
}

struct DragPicture {
    image: Retained<NSImage>,
    hotspot: (f64, f64),
    front_origin: NSPoint,
}

/// Compose in AppKit into a bitmap with two samples per logical point,
/// including on a non-Retina display. The coordinates below are pixels.
fn page_picture(icon: &crate::dnd::Icon, opacity: u8) -> Option<DragPicture> {
    let page = icon.page.as_ref()?;
    let palette = page.colors;
    let preview = (!icon.rgba.is_empty()).then(|| image(icon, 1.)).flatten();
    let count = icon.count.map(|count| {
        // SAFETY: this is AppKit's constant for the system font weight.
        drag_text(
            &count.to_string(),
            23.,
            unsafe { NSFontWeightSemibold },
            palette.count,
        )
    });
    let pill_width = count
        .as_ref()
        .map_or(0., |text| (text.size().width + 24.).max(40.));
    let backs = icon.count.unwrap_or(1).saturating_sub(1).min(2);
    let width = f64::from(icon.width);
    let height = f64::from(icon.height);
    let x = 40.;
    let y = 52. + 8. * backs as f64;
    let total_width = (x + width + 40. + (10. * backs as f64).max(4. + pill_width / 2.)).ceil();
    let total_height = (y + height + if count.is_some() { 25. } else { 2. }).ceil();
    let front = NSRect::new(NSPoint::new(x, y), NSSize::new(width, height));
    let rep = rgba_rep(total_width as u32, total_height as u32)?;
    let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;
    let pixels = rep.bitmapData();
    if pixels.is_null() {
        return None;
    }
    let length = total_width as usize * total_height as usize * 4;
    // SAFETY: this is the packed bitmap plane allocated above, with four
    // bytes per pixel. Clear it before drawing translucent shapes.
    unsafe { std::ptr::write_bytes(pixels, 0, length) };
    NSGraphicsContext::saveGraphicsState_class();
    NSGraphicsContext::setCurrentContext(Some(&context));
    for card in (0..=backs).rev() {
        let rect = NSRect::new(
            NSPoint::new(x + 10. * card as f64, y - 8. * card as f64),
            front.size,
        );
        let path = rounded(rect, 12.);
        let fill = if card == 0 && preview.is_some() {
            iced::Color::WHITE
        } else {
            palette.back
        };
        context.saveGraphicsState();
        // SAFETY: these are the drawing selectors on NSShadow and
        // NSBezierPath. The current context is the private bitmap above.
        unsafe {
            if card == backs {
                let shadow: Retained<AnyObject> = msg_send![class!(NSShadow), new];
                let shadow_color = color(palette.shadow);
                let _: () = msg_send![&shadow, setShadowColor: &*shadow_color];
                let _: () = msg_send![&shadow, setShadowOffset: NSSize::new(0., -12.)];
                let _: () = msg_send![&shadow, setShadowBlurRadius: f64::from(palette.blur) * 2.];
                let _: () = msg_send![&shadow, set];
            }
            color(fill).setFill();
            let _: () = msg_send![&path, fill];
        }
        context.restoreGraphicsState();
        if card == 0 {
            if let Some(preview) = &preview {
                context.saveGraphicsState();
                // SAFETY: NSBezierPath clips the bitmap's current context.
                unsafe {
                    let _: () = msg_send![&path, addClip];
                }
                preview.drawInRect(rect);
                context.restoreGraphicsState();
            } else if let Some(label) = &page.label {
                draw_centered(&drag_text(label, 22., 0., page.hint), rect);
            }
        }
        color(palette.border).setStroke();
        // SAFETY: NSBezierPath's line width is a CGFloat on this platform.
        unsafe {
            let _: () = msg_send![&path, setLineWidth: 2_f64];
            let _: () = msg_send![&path, stroke];
        }
    }
    if let Some(count) = count {
        let rect = NSRect::new(
            NSPoint::new(x + width + 4. - pill_width / 2., y + height + 4. - 20.),
            NSSize::new(pill_width, 40.),
        );
        let path = rounded(rect, 20.);
        color(palette.accent).setFill();
        color(palette.ring).setStroke();
        // SAFETY: path is the rounded NSBezierPath made above.
        unsafe {
            let _: () = msg_send![&path, fill];
            let _: () = msg_send![&path, setLineWidth: 3_f64];
            let _: () = msg_send![&path, stroke];
        }
        draw_centered(&count, rect);
    }
    context.flushGraphics();
    NSGraphicsContext::restoreGraphicsState_class();
    if opacity < 255 {
        // SAFETY: AppKit no longer draws to the private bitmap plane.
        // Premultiplied RGB and alpha must be scaled together.
        for channel in unsafe { std::slice::from_raw_parts_mut(pixels, length) } {
            *channel = (u16::from(*channel) * u16::from(opacity) / 255) as u8;
        }
    }
    let size = NSSize::new(total_width / 2., total_height / 2.);
    rep.setSize(size);
    let image = NSImage::initWithSize(NSImage::alloc(), size);
    image.addRepresentation(&rep);
    Some(DragPicture {
        image,
        front_origin: NSPoint::new(x / 2., (total_height - y - height) / 2.),
        hotspot: (
            (x + width / 2.) / 2.,
            (total_height - y - height * 0.6) / 2.,
        ),
    })
}

/// The in-window stack is made once per preview and theme, then drawn
/// as one translucent image so overlapping cards keep the same opacity.
pub(crate) struct GhostBitmap {
    pub handle: iced::widget::image::Handle,
    pub size: iced::Size,
    pub front_origin: iced::Vector,
}

pub(crate) fn ghost_bitmap(icon: &crate::dnd::Icon) -> Option<GhostBitmap> {
    let picture = page_picture(icon, 255)?;
    let rep = picture
        .image
        .representations()
        .firstObject()?
        .downcast::<NSBitmapImageRep>()
        .ok()?;
    let width = rep.pixelsWide() as u32;
    let height = rep.pixelsHigh() as u32;
    let data = rep.bitmapData();
    if data.is_null() {
        return None;
    }
    // SAFETY: page_picture allocated this packed, RGBA AppKit bitmap.
    let bytes = unsafe { std::slice::from_raw_parts(data, (width * height * 4) as usize) };
    let mut rgba = bytes.to_vec();
    for [r, g, b, a] in rgba.as_chunks_mut::<4>().0 {
        if *a != 0 && *a != 255 {
            for channel in [r, g, b] {
                *channel = ((u16::from(*channel) * 255) / u16::from(*a)).min(255) as u8;
            }
        }
    }
    Some(GhostBitmap {
        handle: iced::widget::image::Handle::from_rgba(width, height, rgba),
        size: iced::Size::new(width as f32 / 2., height as f32 / 2.),
        front_origin: iced::Vector::new(
            picture.front_origin.x as f32,
            picture.front_origin.y as f32,
        ),
    })
}

/// The mouse event the drag starts from: the one AppKit is handling, when
/// it is the button being held, else one made at the pointer.
fn start_event(mtm: MainThreadMarker) -> Option<(Retained<NSEvent>, Retained<NSWindow>)> {
    let app = NSApplication::sharedApplication(mtm);
    if let Some(event) = app.currentEvent()
        && matches!(
            event.r#type(),
            NSEventType::LeftMouseDown | NSEventType::LeftMouseDragged
        )
        && let Some(window) = event.window(mtm)
    {
        return Some((event, window));
    }
    let window = app.keyWindow().or_else(|| app.mainWindow())?;
    let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        NSEventType::LeftMouseDragged,
        window.mouseLocationOutsideOfEventStream(),
        NSEvent::modifierFlags_class(),
        0.0,
        window.windowNumber(),
        None,
        0,
        1,
        1.0,
    )?;
    Some((event, window))
}

/// Starts `drag` from the window the pointer button is held on. AppKit
/// runs it after this returns and reports its end to the source.
pub fn start_drag(drag: Drag) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let Some((event, window)) = start_event(mtm) else {
        return false;
    };
    let Some(view) = window.contentView() else {
        return false;
    };
    let items = items(&drag.data);
    let scale = window.backingScaleFactor().max(1.0);
    let point = view.convertPoint_fromView(event.locationInWindow(), None);
    let picture = drag.icon.as_ref().and_then(|icon| {
        if icon.page.is_some() {
            page_picture(icon, 220)
        } else {
            image(icon, scale).map(|image| DragPicture {
                image,
                front_origin: NSPoint::ZERO,
                hotspot: (
                    f64::from(icon.hotspot.0) / scale,
                    f64::from(icon.hotspot.1) / scale,
                ),
            })
        }
    });
    let file_icon = if picture.is_none() {
        drag.data
            .iter()
            .filter(|(mime, _)| mime == URI_LIST_MIME)
            .flat_map(|(_, bytes)| crate::dnd::parse_uri_list(&String::from_utf8_lossy(bytes)))
            .find_map(|uri| {
                let url = NSURL::URLWithString(&NSString::from_str(&uri))?;
                if !url.isFileURL() {
                    return None;
                }
                let path = url.path()?;
                let icon = objc2_app_kit::NSWorkspace::sharedWorkspace().iconForFile(&path);
                icon.setSize(NSSize::new(48.0, 48.0));
                Some(icon)
            })
    } else {
        None
    };
    let dragging: Vec<Retained<NSDraggingItem>> = items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let dragging = NSDraggingItem::initWithPasteboardWriter(
                NSDraggingItem::alloc(),
                ProtocolObject::from_ref(&**item),
            );
            let (frame, contents) = match (&picture, &file_icon) {
                (Some(picture), _) if index == 0 => {
                    let size = picture.image.size();
                    let (hot_x, hot_y) = picture.hotspot;
                    let y = if view.isFlipped() {
                        point.y - hot_y
                    } else {
                        point.y - (size.height - hot_y)
                    };
                    (
                        NSRect::new(NSPoint::new(point.x - hot_x, y), size),
                        Some(&*picture.image as &AnyObject),
                    )
                }
                (None, Some(icon)) if index == 0 => {
                    let size = icon.size();
                    let y = point.y - size.height / 2.0;
                    (
                        NSRect::new(NSPoint::new(point.x - size.width / 2.0, y), size),
                        Some(&**icon as &AnyObject),
                    )
                }
                _ => (NSRect::new(point, NSSize::new(1.0, 1.0)), None),
            };
            // SAFETY: the contents are an NSImage or nothing.
            unsafe { dragging.setDraggingFrame_contents(frame, contents) };
            dragging
        })
        .collect();
    let source = DragSource::new(mtm, drag.allow_move);
    view.beginDraggingSessionWithItems_event_source(
        &NSArray::from_retained_slice(&dragging),
        &event,
        ProtocolObject::from_ref(&*source),
    );
    SOURCE.with(|slot| *slot.borrow_mut() = Some(source));
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2::ClassType;
    use prev_pdf::engine::{Bitmap, Engine};
    use prev_pdf::geometry::Size;
    use prev_pdf::mupdf_engine::MupdfEngine;

    #[test]
    fn wish_279_screenshot_shortcuts_do_not_send_drops_to_pages() {
        let control = NSEventModifierFlags::Control;
        let command = NSEventModifierFlags::Command;
        assert!(sidebar_modifiers(control));
        assert!(sidebar_modifiers(control | NSEventModifierFlags::Shift));
        assert!(!sidebar_modifiers(command));
        assert!(!sidebar_modifiers(control | command));
        assert!(!sidebar_modifiers(control | command | NSEventModifierFlags::Shift));
    }

    #[test]
    fn native_page_drag_has_a_retina_stack_and_the_front_card_hotspot() {
        let cove_dark =
            crate::ui::scheme::theme("Cove".into(), crate::ui::scheme::COVE_SEED, true, true);
        let front = iced::widget::image::Handle::from_rgba(20, 30, vec![255; 20 * 30 * 4]);
        let single = crate::drag::page_icon(&[Some(&front)], 1, "1".into(), 2. / 3., &cove_dark);
        let stack = crate::drag::page_icon(
            &[Some(&front), None, None],
            3,
            "1".into(),
            2. / 3.,
            &cove_dark,
        );
        assert_eq!((single.count, stack.count), (None, Some(3)));
        assert_eq!(stack.height, 128);
        let single = page_picture(&single, 220).unwrap();
        let ghost = ghost_bitmap(&stack).unwrap();
        let iced::widget::image::Handle::Rgba {
            width,
            height,
            pixels,
            ..
        } = ghost.handle
        else {
            panic!("the in-window ghost needs packed pixels");
        };
        assert_eq!(
            (width as f32, height as f32),
            (2. * ghost.size.width, 2. * ghost.size.height)
        );
        assert!(
            pixels.as_chunks::<4>().0.contains(&[255; 4]),
            "the in-window renderer applies the opacity once"
        );
        let stack = page_picture(&stack, 220).unwrap();
        assert!(stack.image.size().width > single.image.size().width);
        assert!(stack.image.size().height > single.image.size().height);
        assert_eq!(stack.hotspot.0, single.hotspot.0);
        assert!(stack.hotspot.1 > single.hotspot.1);
        let rep = stack
            .image
            .representations()
            .firstObject()
            .unwrap()
            .downcast::<NSBitmapImageRep>()
            .unwrap();
        let width = rep.pixelsWide() as usize;
        let height = rep.pixelsHigh() as usize;
        assert_eq!(width as f64, stack.image.size().width * 2.);
        assert_eq!(height as f64, stack.image.size().height * 2.);
        // SAFETY: this private image has a packed, four-channel bitmap.
        let pixels = unsafe { std::slice::from_raw_parts(rep.bitmapData(), width * height * 4) };
        assert!(
            pixels.as_chunks::<4>().0.contains(&[220; 4]),
            "a white page at 220/255 alpha"
        );
        assert!(
            pixels.as_chunks::<4>().0.iter().any(|p| p[0] >= 150
                && p[1] >= 55
                && p[1] < 130
                && p[2] < 90
                && p[0] > p[1] + 60),
            "a coral count pill"
        );
    }

    #[test]
    fn drag_mask_only_offers_move_inside_cove() {
        for flags in [
            NSEventModifierFlags::empty(),
            NSEventModifierFlags::Command,
            NSEventModifierFlags::Shift,
            NSEventModifierFlags::Command | NSEventModifierFlags::Shift,
        ] {
            for allow_move in [false, true] {
                assert_eq!(
                    source_mask(NSDraggingContext::OutsideApplication, allow_move, || {
                        move_modifiers(flags)
                    }),
                    NSDragOperation::Copy
                );
                assert_eq!(
                    source_mask(NSDraggingContext::WithinApplication, allow_move, || {
                        move_modifiers(flags)
                    }),
                    if allow_move && !flags.is_empty() {
                        NSDragOperation::Move | NSDragOperation::Generic
                    } else {
                        NSDragOperation::Copy | NSDragOperation::Generic
                    }
                );
            }
        }
    }

    #[test]
    fn native_pasteboard_reads_the_dragged_pdf_as_a_file_url() {
        let _turn = crate::paste::pasteboard_turn();
        let source = prev_pdf::image_page_document(
            &Bitmap {
                width: 1,
                height: 1,
                pixels: vec![255; 4],
            },
            Size::new(200., 300.),
        )
        .unwrap();
        let bytes = MupdfEngine
            .open_bytes(&source)
            .unwrap()
            .extract_pages(&[0])
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Grade #1 pâge.pdf");
        std::fs::write(&file, &bytes).unwrap();
        let data = [
            (URI_LIST_MIME.to_owned(), crate::drag::uri_list(&file)),
            (PAGES_MIME.to_owned(), bytes.clone()),
            ("application/pdf".to_owned(), bytes.clone()),
        ];
        let items = items(&data);
        assert_eq!(items.len(), 1);
        let pasteboard = NSPasteboard::pasteboardWithUniqueName();
        let writers = NSArray::from_slice(&[ProtocolObject::from_ref(&*items[0])]);
        assert!(pasteboard.writeObjects(&writers));
        let url_type = NSString::from_str(FILE_URL);
        let url = pasteboard.stringForType(&url_type).unwrap();
        assert!(url.to_string().starts_with("file://"));
        // SAFETY: NSURL conforms to NSPasteboardReading; no reading options.
        let urls = unsafe {
            pasteboard.readObjectsForClasses_options(&NSArray::from_slice(&[NSURL::class()]), None)
        }
        .unwrap();
        assert_eq!(urls.count(), 1);
        let url = urls.firstObject().unwrap().downcast::<NSURL>().unwrap();
        assert!(url.isFileURL());
        let path = url.path().unwrap().to_string();
        assert_eq!(std::path::Path::new(&path), file);
        assert_eq!(std::fs::read(path).unwrap(), bytes);
        for kind in ["com.adobe.pdf", "run.prev.pages"] {
            assert_eq!(
                pasteboard
                    .dataForType(&NSString::from_str(kind))
                    .unwrap()
                    .to_vec(),
                bytes
            );
        }
        pasteboard.clearContents();
    }

    #[test]
    fn pasteboard_prefers_file_url_over_png_while_keeping_pages_first() {
        let _turn = crate::paste::pasteboard_turn();
        crate::dnd::set_accepted_mimes(crate::drag::accepted_types());
        let dir = tempfile::tempdir().unwrap();
        let photo = dir.path().join("lab.png");
        let mut png = Vec::new();
        ::image::RgbaImage::from_pixel(4, 4, ::image::Rgba([20, 40, 80, 255]))
            .write_to(
                &mut std::io::Cursor::new(&mut png),
                ::image::ImageFormat::Png,
            )
            .unwrap();
        std::fs::write(&photo, &png).unwrap();

        // A photo offering both a local file URL and PNG bytes chooses the file URL.
        let pasteboard = NSPasteboard::pasteboardWithUniqueName();
        let item = NSPasteboardItem::new();
        let uri = String::from_utf8(crate::drag::uri_list(&photo)).unwrap();
        let uri = uri.trim_end();
        assert!(item.setString_forType(&NSString::from_str(uri), &NSString::from_str(FILE_URL)));
        assert!(item.setData_forType(
            &objc2_foundation::NSData::with_bytes(&png),
            &NSString::from_str("public.png"),
        ));
        let writers = NSArray::from_slice(&[ProtocolObject::from_ref(&*item)]);
        assert!(pasteboard.writeObjects(&writers));
        assert_eq!(
            choose_pasteboard_mime(&pasteboard).as_deref(),
            Some(URI_LIST_MIME)
        );
        pasteboard.clearContents();

        // A browser image offering PNG + web URL (no local file URL) still chooses PNG.
        let web_item = NSPasteboardItem::new();
        assert!(web_item.setString_forType(
            &NSString::from_str("https://example.com/lab.png"),
            &NSString::from_str(WEB_URL),
        ));
        assert!(web_item.setData_forType(
            &objc2_foundation::NSData::with_bytes(&png),
            &NSString::from_str("public.png"),
        ));
        let writers = NSArray::from_slice(&[ProtocolObject::from_ref(&*web_item)]);
        assert!(pasteboard.writeObjects(&writers));
        assert_eq!(
            choose_pasteboard_mime(&pasteboard).as_deref(),
            Some("image/png")
        );
        pasteboard.clearContents();

        // Cove's own dragged pages stay first even alongside a file URL.
        let pages_item = NSPasteboardItem::new();
        assert!(
            pages_item.setString_forType(&NSString::from_str(uri), &NSString::from_str(FILE_URL))
        );
        assert!(pages_item.setData_forType(
            &objc2_foundation::NSData::with_bytes(b"%PDF-1.7\n"),
            &NSString::from_str("run.prev.pages"),
        ));
        let writers = NSArray::from_slice(&[ProtocolObject::from_ref(&*pages_item)]);
        assert!(pasteboard.writeObjects(&writers));
        assert_eq!(
            choose_pasteboard_mime(&pasteboard).as_deref(),
            Some(PAGES_MIME)
        );
        pasteboard.clearContents();
    }

    #[test]
    fn legacy_filenames_raw_pdf_and_per_surface_drag_isolation_work() {
        let _turn = crate::paste::pasteboard_turn();
        crate::dnd::set_accepted_mimes(crate::drag::accepted_types());
        let dir = tempfile::tempdir().unwrap();
        let pdf = dir.path().join("Essay #2.pdf");
        let bytes = prev_pdf::image_page_document(
            &Bitmap {
                width: 2,
                height: 2,
                pixels: vec![200; 16],
            },
            Size::new(200., 300.),
        )
        .unwrap();
        std::fs::write(&pdf, &bytes).unwrap();

        // 1. Legacy NSFilenamesPboardType-only drag resolves to URI list & path.
        let pb = NSPasteboard::pasteboardWithUniqueName();
        let name = NSString::from_str(&pdf.to_string_lossy());
        let list = NSArray::from_retained_slice(&[name]);
        // SAFETY: NSArray<NSString> is a valid property list for NSFilenamesPboardType.
        unsafe {
            assert!(pb.setPropertyList_forType(&list, &NSString::from_str(FILENAMES_TYPE)));
        }
        assert_eq!(choose_pasteboard_mime(&pb).as_deref(), Some(URI_LIST_MIME));
        let info = payload_info(&pb, Some(URI_LIST_MIME));
        assert_eq!(info.file_count, 1);
        assert!(!info.is_single_image);
        let raw = read(&pb, URI_LIST_MIME);
        let uris = crate::dnd::parse_uri_list(&String::from_utf8_lossy(&raw));
        assert_eq!(uris.len(), 1);
        assert_eq!(
            prev_store::paths::canonical(&crate::dialog::file_uri_to_path(&uris[0]).unwrap()),
            prev_store::paths::canonical(&pdf)
        );
        pb.clearContents();

        // 2. Raw com.adobe.pdf payload (no file URL) chooses application/pdf.
        let pdf_item = NSPasteboardItem::new();
        assert!(pdf_item.setData_forType(
            &objc2_foundation::NSData::with_bytes(&bytes),
            &NSString::from_str(PDF_TYPE),
        ));
        let writers = NSArray::from_slice(&[ProtocolObject::from_ref(&*pdf_item)]);
        assert!(pb.writeObjects(&writers));
        assert_eq!(choose_pasteboard_mime(&pb).as_deref(), Some(PDF_MIME));
        assert_eq!(read(&pb, PDF_MIME), bytes);
        pb.clearContents();

        // 3. Exiting surface A never wipes surface B's cached drag file count.
        set_surface_drag(
            1001,
            DragPayloadInfo {
                file_count: 1,
                is_single_image: false,
            },
        );
        set_surface_drag(
            1002,
            DragPayloadInfo {
                file_count: 2,
                is_single_image: false,
            },
        );
        clear_surface_drag(1001);
        assert_eq!(dragging_info_for(1002).file_count, 2);
        clear_surface_drag(1002);
    }

    /// Wish 275: the green plus (the copy operation) shows only where the
    /// app said a drop adds or opens; elsewhere the drag shows a plain
    /// pointer, entering with the generic operation (no badge) so AppKit
    /// keeps asking with every movement, then none, so a release there is
    /// cancelled. A move still shows as a move where it is taken.
    #[test]
    fn green_plus_only_over_a_spot_that_takes_the_drop() {
        let finder = NSDragOperation::Copy
            | NSDragOperation::Link
            | NSDragOperation::Generic
            | NSDragOperation::Move
            | NSDragOperation::Delete;
        let copy = NSDragOperation::Copy;
        for phase in [Phase::Entered, Phase::Updated] {
            assert_eq!(
                shown_operation(phase, true, true, copy, finder),
                NSDragOperation::Copy,
                "{phase:?}: a spot that takes it shows the plus"
            );
            assert_eq!(
                shown_operation(phase, true, true, NSDragOperation::Move, finder),
                NSDragOperation::Move,
                "{phase:?}: a move stays a move"
            );
            assert_eq!(
                shown_operation(phase, false, true, copy, finder),
                NSDragOperation::None,
                "{phase:?}: nothing the window reads"
            );
            let off = shown_operation(phase, true, false, copy, finder);
            assert!(!off.contains(NSDragOperation::Copy), "{phase:?}: no plus off target");
            assert!(!off.contains(NSDragOperation::Move), "{phase:?}: never a move off target");
        }
        assert_eq!(
            shown_operation(Phase::Entered, true, false, copy, finder),
            NSDragOperation::Generic,
            "entering off target: a plain pointer that keeps the updates coming"
        );
        assert_eq!(
            shown_operation(Phase::Updated, true, false, copy, finder),
            NSDragOperation::Generic,
            "moving off target: plain pointer with no plus, keeping stationary brief-hold drops alive"
        );
        let internal_title = source_mask(NSDraggingContext::WithinApplication, false, || false);
        assert_eq!(
            shown_operation(Phase::Entered, true, false, copy, internal_title),
            NSDragOperation::Generic,
            "entering with Cove's own title drag keeps updates flowing with no green plus"
        );
        // A source that offers no generic operation returns none off target.
        assert_eq!(
            shown_operation(Phase::Entered, true, false, copy, copy),
            NSDragOperation::None
        );

        // The app's answer is per window, and a drag leaving or let go
        // forgets it.
        set_surface_takes_drop(2001, true);
        set_surface_takes_drop(2002, false);
        assert!(surface_takes_drop(2001));
        assert!(!surface_takes_drop(2002));
        set_surface_takes_drop(2001, false);
        assert!(!surface_takes_drop(2001));
    }
}
