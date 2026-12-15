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

#![allow(unsafe_code)]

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
    NSApplication, NSBitmapImageFileType, NSBitmapImageRep, NSCompositingOperation,
    NSDeviceRGBColorSpace, NSGraphicsContext, NSImage, NSMenu, NSMenuDelegate, NSMenuItem,
    NSRunningApplication, NSSharingService, NSSharingServiceDelegate,
    NSSharingServiceNameComposeEmail, NSSharingServiceNameComposeMessage,
    NSSharingServiceNameSendViaAirDrop, NSWorkspace, NSWorkspaceOpenConfiguration,
};
use objc2_foundation::{
    NSArray, NSBundle, NSDictionary, NSError, NSFileManager, NSPoint, NSRect, NSSize, NSString,
    NSURL,
};

use crate::menu_macos::native::{file_menu, file_url, menu_item, show_image};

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

/// The named system services, in their preferred menu order.
fn preferred_services() -> Vec<Retained<NSSharingService>> {
    // SAFETY: these AppKit constants are available since macOS 10.8.
    unsafe {
        [
            NSSharingServiceNameSendViaAirDrop,
            NSSharingServiceNameComposeEmail,
            NSSharingServiceNameComposeMessage,
        ]
    }
    .into_iter()
    .filter_map(NSSharingService::sharingServiceNamed)
    .collect()
}

/// A single local file URL is the complete payload for discovery and delivery.
fn attachment(url: &NSURL) -> Retained<NSArray> {
    NSArray::from_slice(&[url])
}

/// Stable identifier for a system sharing service in `share-order` / `share-hidden`.
pub fn service_id(service: &NSSharingService) -> String {
    let preferred = preferred_services();
    const KNOWN: [&str; 3] = ["airdrop", "mail", "messages"];
    for (idx, known) in preferred.iter().enumerate() {
        if **known == *service
            && let Some(id) = KNOWN.get(idx)
        {
            return (*id).to_owned();
        }
    }
    format!("service:{}", service.title())
}

/// Stable identifier for a user-added app in `share-order` / `share-hidden`.
pub fn app_id(path: &Path) -> String {
    format!("app:{}", path.display())
}

/// One row shown inside the inline Share Menu Customizer sheet.
#[derive(Debug, Clone)]
pub struct ShareEntry {
    pub id: String,
    pub label: String,
    pub sf_symbol: Option<&'static str>,
    pub app_path: Option<PathBuf>,
    pub kind: Option<AppKind>,
    pub present: bool,
}

/// Builds the ordered list of Share targets (built-in macOS services plus
/// user-added apps) for the inline Share Customizer sheet.
pub fn customizer_entries(apps: &[PathBuf], order: &[String]) -> Vec<ShareEntry> {
    let mut entries = vec![
        ShareEntry {
            id: "airdrop".to_owned(),
            label: "AirDrop".to_owned(),
            sf_symbol: Some("airplayaudio"),
            app_path: None,
            kind: None,
            present: true,
        },
        ShareEntry {
            id: "mail".to_owned(),
            label: "Mail".to_owned(),
            sf_symbol: Some("envelope"),
            app_path: None,
            kind: None,
            present: true,
        },
        ShareEntry {
            id: "messages".to_owned(),
            label: "Messages".to_owned(),
            sf_symbol: Some("message"),
            app_path: None,
            kind: None,
            present: true,
        },
    ];
    for path in apps {
        let kind = app_kind(path);
        entries.push(ShareEntry {
            id: app_id(path),
            label: app_name(path),
            sf_symbol: None,
            app_path: Some(path.clone()),
            kind: Some(kind),
            present: kind != AppKind::Missing,
        });
    }
    order_entries(&mut entries, order);
    entries
}

pub fn order_entries<T>(entries: &mut [T], order: &[String])
where
    T: ShareKeyed,
{
    if order.is_empty() {
        return;
    }
    entries.sort_by_key(|entry| {
        order
            .iter()
            .position(|id| id == entry.share_id())
            .unwrap_or(usize::MAX)
    });
}

pub trait ShareKeyed {
    fn share_id(&self) -> &str;
}

impl ShareKeyed for ShareEntry {
    fn share_id(&self) -> &str {
        &self.id
    }
}

impl ShareMenu {
    fn fill(&self, menu: &NSMenu) {
        menu.removeAllItems();
        let url = self.listed_front_url();
        if let Some(url) = &url {
            // SAFETY: the file URL conforms to NSPasteboardWriting.
            #[expect(deprecated, reason = "Cove orders individual macOS sharing services for the front file")]
            let offered = unsafe { NSSharingService::sharingServicesForItems(&attachment(url)) };
            let preferred = preferred_services();
            let order = self.ivars().order.borrow();
            let hidden = self.ivars().hidden.borrow();
            let apps = self.ivars().apps.borrow();

            enum ItemTarget {
                Service(String, Retained<NSSharingService>, usize),
                App(String, PathBuf, usize),
            }
            impl ItemTarget {
                fn id(&self) -> &str {
                    match self {
                        Self::Service(id, _, _) | Self::App(id, _, _) => id,
                    }
                }
                fn default_rank(&self) -> usize {
                    match self {
                        Self::Service(_, _, rank) | Self::App(_, _, rank) => *rank,
                    }
                }
            }

            let mut items: Vec<ItemTarget> = Vec::new();
            for (idx, service) in offered.iter().enumerate() {
                let id = service_id(&service);
                if hidden.iter().any(|h| h == &id) {
                    continue;
                }
                let pref_rank = preferred
                    .iter()
                    .position(|s| s == &service)
                    .unwrap_or(preferred.len() + idx);
                items.push(ItemTarget::Service(id, service, pref_rank));
            }
            for (idx, app) in apps.iter().enumerate() {
                if app_kind(app) == AppKind::Missing {
                    continue;
                }
                let id = app_id(app);
                if hidden.iter().any(|h| h == &id) {
                    continue;
                }
                items.push(ItemTarget::App(id, app.clone(), 1000 + idx));
            }
            items.sort_by_key(|target| {
                let custom = order
                    .iter()
                    .position(|id| id == target.id())
                    .unwrap_or(usize::MAX);
                (custom, target.default_rank())
            });
            let mut saw_service = false;
            let mut added_sep_between = false;
            for target in items {
                match target {
                    ItemTarget::Service(_, service, _) => {
                        saw_service = true;
                        self.add_service(menu, &service);
                    }
                    ItemTarget::App(_, app, _) => {
                        if order.is_empty() && saw_service && !added_sep_between {
                            menu.addItem(&NSMenuItem::separatorItem(self.mtm()));
                            added_sep_between = true;
                        }
                        self.add_app(menu, &app);
                    }
                }
            }
            if menu.numberOfItems() > 0 {
                menu.addItem(&NSMenuItem::separatorItem(self.mtm()));
            }
            let customize = menu_item(
                self.mtm(),
                &crate::fl!("share-customize"),
                Some(sel!(customizeShare:)),
            );
            // SAFETY: ShareMenu exports customizeShare: above.
            unsafe {
                customize.setTarget(Some(self));
            }
            menu.addItem(&customize);
        }
        self.ivars().listed_url.replace(url);
    }

    fn perform(&self, item: &NSMenuItem) {
        if self.ivars().pending.borrow().is_some() {
            return;
        }
        let Some(object) = item.representedObject() else {
            return;
        };
        let target = match object.downcast::<NSSharingService>() {
            Ok(service) => ShareTarget::Service(service),
            Err(object) => {
                let Some(app) = object
                    .downcast::<NSURL>()
                    .ok()
                    .filter(|url| url.isFileURL())
                    .and_then(|url| url.path())
                    .map(|path| PathBuf::from(path.to_string()))
                else {
                    return;
                };
                if app_kind(&app) == AppKind::Missing || !self.ivars().apps.borrow().contains(&app)
                {
                    return;
                }
                ShareTarget::App(app)
            }
        };
        let Some(path) = self.listed_front_path() else {
            return;
        };
        let Some(url) = file_url(&path) else {
            return;
        };
        if self.ivars().listed_url.borrow().as_ref() != Some(&url) {
            return;
        }
        let photo = self.ivars().photo_copy.borrow().clone();
        if let Some(folder) = photo {
            match target {
                ShareTarget::Service(service) => {
                    let items = attachment(&url);
                    // SAFETY: the payload is the single local URL checked above.
                    if unsafe { service.canPerformWithItems(Some(&items)) } {
                        service.setDelegate(Some(ProtocolObject::from_ref(self)));
                        TRANSFERS.with_borrow_mut(|transfers| {
                            transfers.push(Transfer {
                                service: service.clone(),
                                url,
                                _delegate: self.retain(),
                                _folder: folder,
                            })
                        });
                        // Register first. Some services complete synchronously.
                        unsafe { service.performWithItems(&items) };
                    }
                }
                ShareTarget::App(app) => {
                    hand_over_app(&app, &path, &url, Some(folder));
                }
            }
            return;
        }
        // The window writes what it holds first, edits the document
        // thread has not answered for yet included; with nothing to write
        // that takes a moment.
        let handler = SAVE_HANDLER.lock().unwrap_or_else(|e| e.into_inner());
        match &*handler {
            Some(handler) => {
                self.ivars().pending.replace(Some(Pending { target, path }));
                handler();
            }
            None => {
                if let ShareTarget::Service(service) = &target
                    && self.front_url().as_ref() == Some(&url)
                {
                    hand_over_service(service, &url);
                }
            }
        }
    }

    fn add_service(&self, menu: &NSMenu, service: &NSSharingService) {
        let item = menu_item(
            self.mtm(),
            &service.title().to_string(),
            Some(sel!(shareFile:)),
        );
        // SAFETY: the delegate answers shareFile: and reads the represented NSSharingService.
        unsafe {
            item.setTarget(Some(self));
            item.setRepresentedObject(Some(service));
        }
        item.setImage(Some(&service.image()));
        show_image(&item);
        menu.addItem(&item);
    }

    fn add_app(&self, menu: &NSMenu, app: &Path) {
        let Some(url) = file_url(app) else { return };
        let item = menu_item(self.mtm(), &app_name(app), Some(sel!(shareFile:)));
        // SAFETY: represented NSURL is read by shareFile: on this delegate.
        unsafe {
            item.setTarget(Some(self));
            item.setRepresentedObject(Some(&url));
        }
        let image = app_icon(app);
        image.setSize(NSSize::new(16., 16.));
        item.setImage(Some(&image));
        show_image(&item);
        menu.addItem(&item);
    }

    /// iced supplies its content view and path. Check the key window again
    /// while the native menu tracks, before handing a file to another app.
    fn front_url(&self) -> Option<Retained<NSURL>> {
        let view = self.key_view()?;
        let target = self.ivars().document.borrow();
        file_url(front_file(view, target.as_ref())?)
    }

    /// The front window's file, to list services for: one it may share
    /// now, or once its edits are written.
    fn listed_front_url(&self) -> Option<Retained<NSURL>> {
        file_url(&self.listed_front_path()?)
    }

    fn listed_front_path(&self) -> Option<PathBuf> {
        let view = self.key_view()?;
        let target = self.ivars().document.borrow();
        listed_file(view, target.as_ref()).map(Path::to_path_buf)
    }

    fn key_view(&self) -> Option<usize> {
        let view = NSApplication::sharedApplication(self.mtm())
            .keyWindow()?
            .contentView()?;
        Some(Retained::as_ptr(&view) as usize)
    }
}

fn hand_over_service(service: &NSSharingService, url: &NSURL) {
    let items = attachment(url);
    // SAFETY: both calls take the same single file URL.
    unsafe {
        if service.canPerformWithItems(Some(&items)) {
            service.performWithItems(&items);
        }
    }
}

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
    crate::menu_macos::present_share_menu(
        surface,
        Some(crate::title_bar_macos::PDF_BAR_HEIGHT),
    );
    state.photo_copy.replace(previous_copy);
    state.document.replace(previous);
    state.listed_url.replace(None);
}

pub fn set_apps(apps: &[PathBuf]) {
    DELEGATE.with_borrow(|slot| {
        if let Some(delegate) = slot {
            let mut stored = delegate.ivars().apps.borrow_mut();
            if stored.as_slice() != apps {
                *stored = apps.to_vec();
            }
        }
    });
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppKind {
    Web,
    Browser,
    Ordinary,
    Missing,
}

fn bundle_kind(id: &str) -> AppKind {
    if id.starts_with("com.google.Chrome.app.") || id.starts_with("com.apple.Safari.WebApp.") {
        AppKind::Web
    } else if [
        "com.google.Chrome",
        "com.apple.Safari",
        "org.mozilla.firefox",
        "com.microsoft.edgemac",
        "company.thebrowser.Browser",
    ]
    .contains(&id)
    {
        AppKind::Browser
    } else {
        AppKind::Ordinary
    }
}

pub fn app_kind(path: &Path) -> AppKind {
    if !path.is_dir()
        || !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
    {
        return AppKind::Missing;
    }
    let Some(bundle) = path
        .to_str()
        .and_then(|path| NSBundle::bundleWithPath(&NSString::from_str(path)))
    else {
        return AppKind::Missing;
    };
    bundle
        .bundleIdentifier()
        .map_or(AppKind::Missing, |id| bundle_kind(&id.to_string()))
}

pub fn app_name(path: &Path) -> String {
    if path.is_dir() {
        let name = NSFileManager::defaultManager()
            .displayNameAtPath(&NSString::from_str(&path.to_string_lossy()))
            .to_string();
        name.strip_suffix(".app").unwrap_or(&name).to_owned()
    } else {
        path.file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }
}

fn app_icon(path: &Path) -> Retained<NSImage> {
    NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(&path.to_string_lossy()))
}

fn app_icon_cache() -> &'static Mutex<HashMap<PathBuf, Option<iced::widget::image::Handle>>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Option<iced::widget::image::Handle>>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Drops any cached Retina app icon handle for `path` (e.g. when removed or re-added).
pub fn invalidate_app_icon_cache(path: &Path) {
    if let Ok(mut map) = app_icon_cache().lock() {
        map.remove(path);
    }
}

/// Rasterizes an app's macOS icon once at 40x40 px (20x20 pt at 2x Retina) and
/// caches the RGBA `image::Handle` in memory so reordering rows never encodes
/// 1024 px PNGs or hits disk on the main thread.
pub fn app_icon_handle(path: &Path) -> Option<iced::widget::image::Handle> {
    if let Some(cached) = app_icon_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(path)
    {
        return cached.clone();
    }
    let rendered = render_app_icon_rgba(path, 40);
    app_icon_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(path.to_path_buf(), rendered.clone());
    rendered
}

fn render_app_icon_rgba(path: &Path, side_px: usize) -> Option<iced::widget::image::Handle> {
    autoreleasepool(|_| {
        let icon = app_icon(path);
        let bytes_per_row = side_px.checked_mul(4)?;
        // SAFETY: Passing null planes lets AppKit allocate and own the RGBA buffer.
        let rep = unsafe {
            NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
                NSBitmapImageRep::alloc(),
                ptr::null_mut(),
                side_px as isize,
                side_px as isize,
                8,
                4,
                true,
                false,
                NSDeviceRGBColorSpace,
                bytes_per_row as isize,
                32,
            )
        }?;
        let data = rep.bitmapData();
        if data.is_null() {
            return None;
        }
        let bpr = usize::try_from(rep.bytesPerRow()).ok()?;
        let total = bpr.checked_mul(side_px)?;
        // SAFETY: `rep` owns `bpr * side_px` writable bytes at `data`.
        unsafe {
            std::slice::from_raw_parts_mut(data, total).fill(0);
        }
        let side_pt = side_px as f64 / 2.0;
        rep.setSize(NSSize::new(side_pt, side_pt));
        let ctx = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;
        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(Some(&ctx));
        icon.drawInRect_fromRect_operation_fraction(
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(side_pt, side_pt)),
            NSRect::ZERO,
            NSCompositingOperation::SourceOver,
            1.0,
        );
        ctx.flushGraphics();
        NSGraphicsContext::restoreGraphicsState_class();

        // SAFETY: `rep` owns `bpr * side_px` initialized premultiplied RGBA bytes.
        let raw = unsafe { std::slice::from_raw_parts(data, total) };
        let mut rgba = Vec::with_capacity(side_px * side_px * 4);
        for y in 0..side_px {
            let row = &raw[y * bpr..y * bpr + side_px * 4];
            for px in row.as_chunks::<4>().0 {
                let a = px[3];
                if a == 0 {
                    rgba.extend_from_slice(&[0, 0, 0, 0]);
                } else if a == 255 {
                    rgba.extend_from_slice(px);
                } else {
                    let a16 = u16::from(a);
                    let unpremul = |c: u8| -> u8 {
                        ((u16::from(c) * 255 + a16 / 2) / a16).min(255) as u8
                    };
                    rgba.extend_from_slice(&[unpremul(px[0]), unpremul(px[1]), unpremul(px[2]), a]);
                }
            }
        }
        Some(iced::widget::image::Handle::from_rgba(
            side_px as u32,
            side_px as u32,
            rgba,
        ))
    })
}

pub fn app_icon_png(path: &Path) -> Option<Vec<u8>> {
    let tiff = app_icon(path).TIFFRepresentation()?;
    let bitmap = NSBitmapImageRep::imageRepWithData(&tiff)?;
    // SAFETY: an empty properties dictionary accepts the PNG defaults.
    let png = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }?;
    Some(png.to_vec())
}

#[derive(Debug, PartialEq, Eq)]
enum AppHandoff<'a> {
    OpenWith(&'a Path),
    OpenAndReveal(&'a Path),
}

fn app_handoff(kind: AppKind, file: &Path) -> Option<AppHandoff<'_>> {
    match kind {
        AppKind::Web => Some(AppHandoff::OpenAndReveal(file)),
        AppKind::Browser | AppKind::Ordinary => Some(AppHandoff::OpenWith(file)),
        AppKind::Missing => None,
    }
}

fn hand_over_app(app: &Path, file: &Path, url: &NSURL, folder: Option<PhotoFolder>) -> bool {
    let Some(handoff) = app_handoff(app_kind(app), file) else {
        return false;
    };
    let Some(app_url) = file_url(app) else {
        return false;
    };
    let workspace = NSWorkspace::sharedWorkspace();
    let config = NSWorkspaceOpenConfiguration::new();
    config.setActivates(true);
    let web = matches!(handoff, AppHandoff::OpenAndReveal(_));
    let file = match handoff {
        AppHandoff::OpenWith(file) | AppHandoff::OpenAndReveal(file) => file.to_owned(),
    };
    let name = app_name(app);
    let callback =
        block2::RcBlock::new(move |_: *mut NSRunningApplication, error: *mut NSError| {
            // Capturing the folder holds a native attachment until Workspace
            // finishes the open request, including its error path.
            if web
                && error.is_null()
                && let Some(folder) = &folder
            {
                // Workspace can complete on a short-lived worker queue.
                let folder = folder.clone();
                let hold = block2::RcBlock::new(move || {
                    REVEALED.with_borrow_mut(|folders| folders.push(folder.clone()));
                });
                // SAFETY: the queue copies the block, which owns its folder.
                unsafe {
                    objc2_foundation::NSOperationQueue::mainQueue().addOperationWithBlock(&hold)
                };
            }
            let leaf = file.file_name().unwrap_or_default().to_string_lossy();
            // SAFETY: Workspace supplies a live NSError for the duration of the block.
            let text = if let Some(error) = unsafe { error.as_ref() } {
                crate::fl!(
                    "share-app-failed",
                    file = leaf.as_ref(),
                    app = name.as_str(),
                    error = error.localizedDescription().to_string()
                )
            } else if web {
                let Some(url) = file_url(&file) else { return };
                NSWorkspace::sharedWorkspace()
                    .activateFileViewerSelectingURLs(&NSArray::from_slice(&[&*url]));
                crate::fl!(
                    "share-web-app-notice",
                    app = name.as_str(),
                    file = leaf.as_ref()
                )
            } else {
                return;
            };
            emit(Event::Notice {
                path: file.clone(),
                text,
            });
        });
    if web {
        workspace.openApplicationAtURL_configuration_completionHandler(
            &app_url,
            &config,
            Some(&callback),
        );
    } else {
        workspace.openURLs_withApplicationAtURL_configuration_completionHandler(
            &NSArray::from_slice(&[url]),
            &app_url,
            &config,
            Some(&callback),
        );
    }
    true
}

/// Installs a native submenu immediately after Export.
pub fn install_menu(title: &str, export: &str) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let Some(file) = file_menu(mtm) else { return };
    let after = file.indexOfItemWithTitle(&NSString::from_str(export));
    if after < 0 {
        return;
    }
    let item = menu_item(mtm, title, None);
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
    menu.setAutoenablesItems(false);
    let delegate: Retained<ShareMenu> = {
        let this = ShareMenu::alloc(mtm).set_ivars(State {
            item: item.clone(),
            document: RefCell::new(None),
            listed_url: RefCell::new(None),
            apps: RefCell::new(Vec::new()),
            order: RefCell::new(Vec::new()),
            hidden: RefCell::new(Vec::new()),
            pending: RefCell::new(None),
            photo_copy: RefCell::new(None),
        });
        unsafe { msg_send![super(this), init] }
    };
    menu.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    file.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    item.setSubmenu(Some(&menu));
    item.setEnabled(false);
    file.insertItem_atIndex(&item, after + 1);
    DELEGATE.with_borrow_mut(|slot| *slot = Some(delegate));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cove_05_pkg_b_share_distinguishes_web_wrappers_and_normal_apps() {
        let file = Path::new("/tmp/graded.pdf");
        for bundle in [
            "com.google.Chrome.app.gmail",
            "com.apple.Safari.WebApp.calendar",
        ] {
            assert_eq!(
                app_handoff(bundle_kind(bundle), file),
                Some(AppHandoff::OpenAndReveal(file))
            );
        }
        for bundle in ["com.google.Chrome", "com.apple.Safari", "com.openai.chat"] {
            assert_eq!(
                app_handoff(bundle_kind(bundle), file),
                Some(AppHandoff::OpenWith(file))
            );
        }
        assert_eq!(app_handoff(AppKind::Missing, file), None);
    }

    #[test]
    fn share_requires_an_existing_file_with_all_acknowledged_edits_saved() {
        let clean = ShareStatus {
            edited: 3,
            saved: 3,
            draft: false,
            stale: false,
        };
        assert!(clean.permits(true));
        assert!(!clean.permits(false));
        assert!(
            !ShareStatus {
                draft: true,
                ..clean
            }
            .permits(true)
        );
        // A PDF redaction or image edit advances the edit generation. The saved
        // generation stays behind during the delay, during the write and on error.
        let unsaved = ShareStatus { edited: 4, ..clean };
        assert!(!unsaved.permits(true));
        assert!(
            ShareStatus {
                saved: 4,
                ..unsaved
            }
            .permits(true)
        );
        // After an export that may leave the file without its edits, the
        // window's file stays unshared, saved generations or not.
        assert!(
            !ShareStatus {
                stale: true,
                ..clean
            }
            .permits(true)
        );
    }

    /// The native menu asks [`front_file`] for the file each time it fills
    /// and again when a service is chosen; that check holds the key
    /// window, the file and the window's status together.
    #[test]
    fn the_front_file_needs_the_key_window_the_file_and_a_permitting_status() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("graded.pdf");
        std::fs::write(&path, "sample").unwrap();
        let clean = ShareStatus::default();
        let document = |status| Some((7, path.clone(), status));
        assert_eq!(
            front_file(7, document(clean).as_ref()),
            Some(path.as_path())
        );
        assert_eq!(front_file(8, document(clean).as_ref()), None);
        assert_eq!(front_file(7, None), None);
        for status in [
            ShareStatus { edited: 1, ..clean },
            ShareStatus {
                draft: true,
                ..clean
            },
            ShareStatus {
                stale: true,
                ..clean
            },
        ] {
            assert!(!status.permits(true));
            assert_eq!(front_file(7, document(status).as_ref()), None);
        }
        let missing = Some((7, dir.path().join("gone.pdf"), clean));
        assert_eq!(front_file(7, missing.as_ref()), None);
    }

    /// Edits the window can write itself leave the services listed;
    /// choosing one then waits for the write, and the file is handed over
    /// only once [`front_file`] permits it. Text not applied, markup and
    /// the export latch keep Share off as before.
    #[test]
    fn share_lists_services_for_edits_the_window_writes_first() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("form.pdf");
        std::fs::write(&path, "sample").unwrap();
        let clean = ShareStatus::default();
        let document = |status| Some((7, path.clone(), status));
        let unsaved = ShareStatus {
            edited: 2,
            saved: 1,
            ..clean
        };
        assert!(unsaved.waits_for_save(true));
        assert!(!unsaved.waits_for_save(false));
        assert_eq!(
            listed_file(7, document(unsaved).as_ref()),
            Some(path.as_path())
        );
        assert_eq!(front_file(7, document(unsaved).as_ref()), None);
        assert_eq!(listed_file(8, document(unsaved).as_ref()), None);
        // Written: listed, and handed over.
        let written = ShareStatus {
            saved: 2,
            ..unsaved
        };
        assert_eq!(
            front_file(7, document(written).as_ref()),
            Some(path.as_path())
        );
        for status in [
            ShareStatus {
                draft: true,
                ..unsaved
            },
            ShareStatus {
                stale: true,
                ..unsaved
            },
            ShareStatus {
                stale: true,
                ..clean
            },
        ] {
            assert!(!status.waits_for_save(true));
            assert_eq!(listed_file(7, document(status).as_ref()), None);
        }
        let missing = Some((7, dir.path().join("gone.pdf"), unsaved));
        assert_eq!(listed_file(7, missing.as_ref()), None);
    }

    #[test]
    fn the_only_shared_item_is_the_local_file_url() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Notes #1 — 50%.md");
        std::fs::write(&path, "sample").unwrap();
        let url = file_url(&path).unwrap();
        let items = attachment(&url);
        assert_eq!(items.count(), 1);
        let file = items.objectAtIndex(0).downcast::<NSURL>().unwrap();
        assert!(file.isFileURL());
        assert_eq!(file.path().unwrap().to_string(), path.to_string_lossy());
    }
}
