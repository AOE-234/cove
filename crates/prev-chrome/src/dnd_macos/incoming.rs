use super::*;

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

/// The accepted type to take from `offered`, if any.
fn choose_mime(offered: &[String]) -> Option<String> {
    let accepted = ACCEPTED.read().unwrap_or_else(|poison| poison.into_inner());
    accepted
        .iter()
        .find(|wanted| offered.contains(wanted))
        .cloned()
}

/// The files as they stand on the pasteboard, some by their number on the
/// disk. `file_uri` finds out where such a file is.
pub(crate) fn item_urls(pasteboard: &NSPasteboard) -> Vec<String> {
    let items = pasteboard.pasteboardItems();
    let url = |item: &NSPasteboardItem| item.stringForType(&NSString::from_str(FILE_URL));
    items.map_or_else(Vec::new, |items| {
        let urls = items.iter().filter_map(|item| url(&item));
        urls.map(|url| url.to_string()).collect()
    })
}

/// Reads local file URIs from `pasteboard` across modern `public.file-url`
/// items, `NSURL` objects, and legacy `NSFilenamesPboardType` property lists.
pub(crate) fn read_file_urls(pasteboard: &NSPasteboard) -> Vec<String> {
    let from_items: Vec<String> = item_urls(pasteboard)
        .iter()
        .map(|url| file_uri(url))
        .filter(|uri| uri.starts_with("file://"))
        .collect();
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
pub(super) fn is_raster_image_uri(uri: &str) -> bool {
    let Some(path) = crate::dialog::file_uri_to_path(uri) else {
        return false;
    };
    let ext = path.extension().and_then(|ext| ext.to_str());
    ext.is_some_and(|ext| {
        (crate::dialog::photos().iter()).any(|photo| ext.eq_ignore_ascii_case(photo))
    })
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
                string(WEB_URL).map(web_address).into_iter().collect()
            } else {
                files
            };
            uris.iter()
                .map(|uri| format!("{}\r\n", first_line(uri)))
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

/// One address of a list is one line. More lines in it are not more addresses.
fn first_line(uri: &str) -> &str {
    uri.lines().next().unwrap_or_default()
}

/// The address a drag gives as text, which can hold more than one line.
fn web_address(text: String) -> String {
    let web = text
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("https://") || line.starts_with("http://"));
    web.unwrap_or_else(|| first_line(&text)).to_owned()
}

/// The drag's data as `mime`, or a list where it holds several things: files,
/// web addresses, and pictures as `data:` addresses, each as chosen alone.
pub(super) fn read_all(pasteboard: &NSPasteboard, mime: String) -> (String, Vec<u8>) {
    let picture = |mime: &str| mime.starts_with("image/");
    let items = pasteboard
        .pasteboardItems()
        .filter(|items| items.count() > 1);
    let Some(items) = items.filter(|_| mime == URI_LIST_MIME || picture(&mime)) else {
        return (mime.clone(), read(pasteboard, &mime));
    };
    let one = |item: Retained<NSPasteboardItem>| {
        let string = |name: &str| item.stringForType(&NSString::from_str(name));
        if let Some(file) = string(FILE_URL) {
            return Some(first_line(&file_uri(&file.to_string())).to_owned());
        }
        let types: Vec<String> = item.types().iter().map(|name| name.to_string()).collect();
        let offered: Vec<String> = (TYPES.iter())
            .filter(|(_, name)| types.iter().any(|offered| offered == name))
            .map(|(mime, _)| (*mime).to_owned())
            .collect();
        let chosen = choose_mime(&offered)?;
        if chosen == URI_LIST_MIME {
            return string(WEB_URL).map(|url| web_address(url.to_string()));
        }
        let (_, name) = TYPES
            .iter()
            .find(|(mime, _)| *mime == chosen && picture(mime))?;
        let bytes = item.dataForType(&NSString::from_str(name))?;
        let text = bytes.base64EncodedStringWithOptions(NSDataBase64EncodingOptions::empty());
        Some(format!("data:{chosen};base64,{text}"))
    };
    let all: Vec<String> = items.iter().filter_map(one).collect();
    if all.len() < 2 || all.iter().all(|uri| uri.starts_with("file://")) {
        return (mime.clone(), read(pasteboard, &mime));
    }
    (
        URI_LIST_MIME.to_owned(),
        (all.join("\r\n") + "\r\n").into_bytes(),
    )
}

/// `url` as a plain `file://` URI. Finder puts file reference URLs on the
/// drag and copy pasteboards, as `file:///.file/id=…`, which name the file by its
/// id; they are resolved to its path.
pub(crate) fn file_uri(url: &str) -> String {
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

/// Whether Shift or Command, the keys that move, is held now. Moving takes
/// pages out of a PDF, so no earlier event or key message counts: Cove
/// hears no key changes during a drag.
pub(super) fn move_held() -> bool {
    move_modifiers(NSEvent::modifierFlags_class())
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
    choose_operation(info.draggingSourceOperationMask(), move_held())
}

/// Whether pages offered to be moved would be, if dropped now.
#[cfg(feature = "test-support")]
pub fn drop_moves_pages() -> bool {
    let offered = source_mask(NSDraggingContext::WithinApplication, true, false, || true);
    choose_operation(offered, move_held()) == NSDragOperation::Move
}

fn choose_operation(allowed: NSDragOperation, moving: bool) -> NSDragOperation {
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
            let (mime, data) = read_all(&pasteboard, mime);
            emit(DragEvent::Dropped {
                surface,
                x,
                y,
                data,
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
