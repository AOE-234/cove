use super::*;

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

pub(super) fn payload_info(pasteboard: &NSPasteboard, chosen: Option<&str>) -> DragPayloadInfo {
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
pub(super) fn choose_pasteboard_mime(pasteboard: &NSPasteboard) -> Option<String> {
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
pub(super) fn read(pasteboard: &NSPasteboard, mime: &str) -> Vec<u8> {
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
pub(super) fn move_held() -> bool {
    let current = MainThreadMarker::new()
        .and_then(|mtm| NSApplication::sharedApplication(mtm).currentEvent())
        .is_some_and(|event| move_modifiers(event.modifierFlags()));
    current || move_modifiers(NSEvent::modifierFlags_class())
}

pub(super) fn move_modifiers(flags: NSEventModifierFlags) -> bool {
    flags.intersects(NSEventModifierFlags::Shift | NSEventModifierFlags::Command)
}

/// Whether Control, which sends a drop to the sidebar, is held. Asked of
/// the keyboard: while another app's drag is under way, prev is not the
/// active app and hears no key changes.
pub fn control_held() -> bool {
    sidebar_modifiers(NSEvent::modifierFlags_class())
}

pub(super) fn sidebar_modifiers(flags: NSEventModifierFlags) -> bool {
    flags.contains(NSEventModifierFlags::Control) && !flags.contains(NSEventModifierFlags::Command)
}

/// What the drop would do: move with Shift or Command when the source
/// allows it, else copy. AppKit narrows what other apps offer while a key
/// is held (Control to a link, Command to a generic operation); prev
/// takes those as copies, since it reads what is dropped either way.
fn operation(info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
    let allowed = info.draggingSourceOperationMask();
    // Finder owns the keyboard during an external drag. Cove's last key
    // event may still have Command down after switching to Finder.
    let moving = if info.draggingSource().is_none() {
        move_modifiers(NSEvent::modifierFlags_class())
    } else {
        move_held() || PREFER_MOVE.load(Ordering::Relaxed)
    };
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

pub(super) fn over_window(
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
                surface_badge_at(surface, iced::Point::new(x as f32, y as f32)),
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
            if has_chosen && surface_drag(surface).is_none() {
                let chosen = CHOSEN.with(|slot| slot.borrow().clone());
                set_surface_drag(surface, payload_info(&pasteboard, chosen.as_deref()));
            }
            let (x, y) = local(window, info);
            emit(DragEvent::Moved { surface, x, y });
            shown_operation(
                phase,
                has_chosen,
                surface_badge_at(surface, iced::Point::new(x as f32, y as f32)),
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
