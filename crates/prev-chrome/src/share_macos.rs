//! File > Share offers the system's services for the front window's file.
//!
//! A file is handed to a service only while it exists and the window
//! reports ([`ShareStatus`]) that every acknowledged edit is written and
//! nothing it shows is missing from the file: no caption not yet applied,
//! and no markup over an image, exported or not.
//!
//! When the window's only lack is edits it can write itself (edits not
//! yet saved, or text being typed in a PDF's note or field, which counts
//! as one), the services are listed all the same. Choosing a service
//! always asks the app to write the window's edits first
//! ([`set_save_handler`]), which also catches an edit the document thread
//! has not answered for yet; the file is handed over once the app reports
//! them written ([`share_pending`]), checked again as when chosen. If the
//! write fails or takes too long, nothing is shared ([`drop_pending`]).
//!
//! Once a whole-document PDF export (no page selection: plain, with a
//! password, flattened or reduced alike) has been asked for in a PDF
//! window, from the export dialog or the automation tool, Share stays off
//! for that window until it closes. The rule is unconditional, because
//! the engine's whole-document export changes the open document in ways
//! the window cannot see: it can take a pending edit with it so the file
//! never receives it, and on a password-protected PDF it removes the
//! encryption entry, so a later save of the original, even one made long
//! after a clean export, writes it without its password and with notes
//! unreadable. Whether the export succeeded, what was unwritten when it
//! was asked for, and any acknowledgement that arrives later therefore do
//! not matter. Exports of selected pages and to images do not write the
//! open document and leave Share as it was.
//!
//! Not caught: the file itself after such an export (Share is off in that
//! window, but a later save can still damage the original on disk, and
//! closing and reopening it, another prev window with the same file open,
//! the Finder and other apps all share it as it is); two writes of the
//! same image that overlap and finish in the other order, leaving older
//! pixels in the file; an ink stroke or shape still being drawn; a
//! caption draft left behind when the inspector closes; and writes from
//! elsewhere, by another app or another prev window with the same file
//! open.

#![allow(
    unsafe_code,
    reason = "Calls macOS NSSharingService Objective-C FFI for the Share menu"
)]

mod menu;
mod services;

pub use menu::*;
pub use services::*;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::{Mutex, OnceLock};

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message as _, define_class,
    msg_send, sel,
};
use objc2_app_kit::{
    NSApplication, NSBitmapImageRep, NSCompositingOperation, NSDeviceRGBColorSpace,
    NSGraphicsContext, NSImage, NSMenu, NSMenuDelegate, NSMenuItem, NSRunningApplication,
    NSSharingService, NSSharingServiceDelegate, NSSharingServiceNameComposeEmail,
    NSSharingServiceNameComposeMessage, NSSharingServiceNameSendViaAirDrop, NSWorkspace,
    NSWorkspaceOpenConfiguration,
};
use objc2_foundation::{
    NSArray, NSBundle, NSError, NSFileManager, NSPoint, NSRect, NSSize, NSString, NSURL,
};

use crate::native_macos::{file_menu, file_url, menu_item, show_image};

thread_local! {
    static DELEGATE: RefCell<Option<Retained<ShareMenu>>> = const { RefCell::new(None) };
    /// How the app last settled a Share waiting for its file's edits:
    /// handed over (true) or dropped, for the tests, which have no menu.
    static SETTLED: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// How the app last settled a Share waiting for its file's edits, since
/// asked last: handed over or dropped. For tests.
pub fn take_settled() -> Option<bool> {
    SETTLED.take()
}

/// What a window reports about its file, for File > Share.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct ShareStatus {
    /// The window's latest acknowledged edit; text being typed in a PDF's
    /// note or field counts as one more, as the window writes it when asked.
    pub edited: u64,
    /// The latest of those edits written to the file.
    pub saved: u64,
    /// Something shown that the file does not hold and the window cannot
    /// write when asked: a caption not yet applied, or markup over an
    /// image.
    pub draft: bool,
    /// A whole-document PDF export was asked for in the window, after
    /// which the file may hold neither its edits nor its password intact.
    pub stale: bool,
}

impl ShareStatus {
    pub fn permits(self, file_exists: bool) -> bool {
        file_exists && !self.draft && !self.stale && self.edited == self.saved
    }

    /// Whether the file lacks only edits the window can write when asked,
    /// after which it may be shared.
    pub fn waits_for_save(self, file_exists: bool) -> bool {
        file_exists && !self.draft && !self.stale && self.edited > self.saved
    }
}

type SaveHandler = Box<dyn Fn() + Send>;
static SAVE_HANDLER: std::sync::Mutex<Option<SaveHandler>> = std::sync::Mutex::new(None);

/// Calls `handler` when a service is chosen for a file whose window has
/// edits to write first; the app then writes the front window's edits
/// and calls [`share_pending`] once they are written.
pub fn set_save_handler(handler: impl Fn() + Send + 'static) {
    *SAVE_HANDLER.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(handler));
}

enum ShareTarget {
    Service(Retained<NSSharingService>),
    App(PathBuf),
}

struct Pending {
    target: ShareTarget,
    path: PathBuf,
}

#[derive(Debug, Clone)]
pub enum Event {
    Customize,
    Notice { path: PathBuf, text: String },
}

type EventHandler = Box<dyn Fn(Event) + Send>;
static EVENTS: std::sync::Mutex<Option<EventHandler>> = std::sync::Mutex::new(None);

pub fn set_event_handler(handler: impl Fn(Event) + Send + 'static) {
    *EVENTS.lock().unwrap_or_else(|error| error.into_inner()) = Some(Box::new(handler));
}

fn emit(event: Event) {
    if let Some(handler) = &*EVENTS.lock().unwrap_or_else(|error| error.into_inner()) {
        handler(event);
    }
}

type PhotoFolder = std::sync::Arc<tempfile::TempDir>;

struct Transfer {
    service: Retained<NSSharingService>,
    url: Retained<NSURL>,
    // The menu can be rebuilt while the service is still using the file.
    _delegate: Retained<ShareMenu>,
    _folder: PhotoFolder,
}

thread_local! {
    static TRANSFERS: RefCell<Vec<Transfer>> = const { RefCell::new(Vec::new()) };
    // A web wrapper only reveals the file in Finder. There is no callback
    // for when the reader finishes dragging it into the web application.
    static REVEALED: RefCell<Vec<PhotoFolder>> = const { RefCell::new(Vec::new()) };
}

fn finish_transfer(service: &NSSharingService, items: &NSArray) {
    TRANSFERS.with_borrow_mut(|transfers| {
        transfers.retain(|t| !std::ptr::eq(&*t.service, service) || !items.containsObject(&t.url));
    });
}

struct State {
    item: Retained<NSMenuItem>,
    document: RefCell<Option<(usize, PathBuf, ShareStatus)>>,
    listed_url: RefCell<Option<Retained<NSURL>>>,
    apps: RefCell<Vec<PathBuf>>,
    order: RefCell<Vec<String>>,
    hidden: RefCell<Vec<String>>,
    /// A service chosen for a file whose edits are being written first.
    pending: RefCell<Option<Pending>>,
    /// While the button presents a rendered photo instead of its original.
    photo_copy: RefCell<Option<PhotoFolder>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PrevShareMenu"]
    #[ivars = State]
    struct ShareMenu;

    unsafe impl NSObjectProtocol for ShareMenu {}

    unsafe impl NSSharingServiceDelegate for ShareMenu {
        #[unsafe(method(sharingService:didShareItems:))]
        unsafe fn shared(&self, service: &NSSharingService, items: &NSArray) {
            finish_transfer(service, items);
        }

        #[unsafe(method(sharingService:didFailToShareItems:error:))]
        unsafe fn failed(&self, service: &NSSharingService, items: &NSArray, _error: &NSError) {
            finish_transfer(service, items);
        }
    }

    unsafe impl NSMenuDelegate for ShareMenu {
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_needs_update(&self, _menu: &NSMenu) {
            if let Some(share) = self.ivars().item.submenu() {
                self.fill(&share);
                self.ivars().item.setEnabled(share.numberOfItems() > 0);
            }
        }
    }

    impl ShareMenu {
        #[unsafe(method(shareFile:))]
        fn share_file(&self, item: &NSMenuItem) {
            self.perform(item);
        }

        #[unsafe(method(customizeShare:))]
        fn customize_share(&self, _: &NSMenuItem) {
            emit(Event::Customize);
        }
    }
);

/// The URL chosen by the menu, before any later window or tab switch.
pub fn pending_path() -> Option<PathBuf> {
    DELEGATE.with_borrow(|slot| {
        let delegate = slot.as_ref()?;
        let pending = delegate.ivars().pending.borrow();
        pending.as_ref().map(|pending| pending.path.clone())
    })
}

/// The app validated the originating document after its writes. Check
/// the original selection again and hand over the file's verified URL,
/// which may have changed due to a rename of that same document.
pub fn share_pending(requested: &Path, saved: &Path) {
    let shared = DELEGATE.with_borrow(|slot| {
        let Some(delegate) = slot else { return true };
        let Some(pending) = delegate.ivars().pending.take() else {
            return false;
        };
        if pending.path != requested {
            return false;
        }
        let Some(url) = file_url(saved) else {
            return false;
        };
        match pending.target {
            ShareTarget::Service(service) => hand_over_service(&service, &url),
            ShareTarget::App(app) => {
                if delegate.front_url().as_ref() != Some(&url) {
                    return false;
                }
                return hand_over_app(&app, saved, &url, None);
            }
        }
        true
    });
    SETTLED.set(Some(shared));
}

/// The edits could not be written: nothing is shared.
pub fn drop_pending() {
    SETTLED.set(Some(false));
    DELEGATE.with_borrow(|slot| {
        if let Some(delegate) = slot {
            delegate.ivars().pending.replace(None);
        }
    });
}

/// Whether a service chosen is waiting for its file's edits.
pub fn is_pending() -> bool {
    DELEGATE.with_borrow(|slot| {
        slot.as_ref()
            .is_some_and(|delegate| delegate.ivars().pending.borrow().is_some())
    })
}

/// The file to share: the reported document's, when it belongs to the key
/// window's content view at `key_view`, exists, and its window's status
/// permits it.
fn front_file(key_view: usize, document: Option<&(usize, PathBuf, ShareStatus)>) -> Option<&Path> {
    let (surface, path, status) = document?;
    (*surface == key_view && status.permits(path.is_file())).then_some(path.as_path())
}

/// The file to list services for: the front file, or the reported
/// document's when its window has edits to write before it may be shared.
fn listed_file(key_view: usize, document: Option<&(usize, PathBuf, ShareStatus)>) -> Option<&Path> {
    let (surface, path, status) = document?;
    let exists = path.is_file();
    (*surface == key_view && (status.permits(exists) || status.waits_for_save(exists)))
        .then_some(path.as_path())
}

/// Follows focus, the Settings overlay and the selection in an image window.
pub fn set_document(target: Option<(usize, &Path, ShareStatus)>) {
    DELEGATE.with_borrow(|slot| {
        let Some(delegate) = slot else { return };
        let state = delegate.ivars();
        let mut document = state.document.borrow_mut();
        if document
            .as_ref()
            .map(|(surface, path, status)| (*surface, path.as_path(), *status))
            == target
        {
            return;
        }
        *document = target.map(|(surface, path, status)| (surface, path.to_owned(), status));
        state.listed_url.replace(None);
        state.item.setEnabled(false);
    });
}

/// Lists the services in the Share submenu `menu` now, as AppKit does when
/// it opens, so its size is known before it is placed.
pub fn refresh_menu(menu: &NSMenu) {
    let Some(delegate) = DELEGATE.with_borrow(|slot| slot.clone()) else {
        return;
    };
    delegate.fill(menu);
}

/// Present the same service menu with a rendered photo as its attachment.
pub fn present_photo_copy(surface: usize, path: &Path, folder: std::sync::Arc<tempfile::TempDir>) {
    // Release the thread-local borrow while AppKit tracks the pop-up so its
    // delegate can reenter during menu validation and perform the choice.
    let Some(delegate) = DELEGATE.with_borrow(|slot| slot.clone()) else {
        return;
    };
    if delegate.key_view() != Some(surface) || !path.is_file() {
        return;
    }
    let state = delegate.ivars();
    let previous = state
        .document
        .replace(Some((surface, path.to_owned(), ShareStatus::default())));
    let previous_copy = state.photo_copy.replace(Some(folder));
    present_share_menu(surface, Some(crate::title_bar_macos::PDF_BAR_HEIGHT));
    state.photo_copy.replace(previous_copy);
    state.document.replace(previous);
    state.listed_url.replace(None);
}

pub fn set_prefs(apps: &[PathBuf], order: &[String], hidden: &[String]) {
    DELEGATE.with_borrow(|slot| {
        if let Some(delegate) = slot {
            let state = delegate.ivars();
            if state.apps.borrow().as_slice() == apps
                && state.order.borrow().as_slice() == order
                && state.hidden.borrow().as_slice() == hidden
            {
                return;
            }
            let mut stored_apps = state.apps.borrow_mut();
            if stored_apps.as_slice() != apps {
                *stored_apps = apps.to_vec();
            }
            let mut stored_order = state.order.borrow_mut();
            if stored_order.as_slice() != order {
                *stored_order = order.to_vec();
            }
            let mut stored_hidden = state.hidden.borrow_mut();
            if stored_hidden.as_slice() != hidden {
                *stored_hidden = hidden.to_vec();
            }
        }
    });
}

#[cfg(test)]
mod tests;
