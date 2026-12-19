use super::*;

impl ShareMenu {
    pub(super) fn fill(&self, menu: &NSMenu) {
        menu.removeAllItems();
        let url = self.listed_front_url();
        if let Some(url) = &url {
            // SAFETY: the file URL conforms to NSPasteboardWriting.
            #[expect(
                deprecated,
                reason = "Cove orders individual macOS sharing services for the front file"
            )]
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

    pub(super) fn perform(&self, item: &NSMenuItem) {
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
    pub(super) fn front_url(&self) -> Option<Retained<NSURL>> {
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

    pub(super) fn key_view(&self) -> Option<usize> {
        let view = NSApplication::sharedApplication(self.mtm())
            .keyWindow()?
            .contentView()?;
        Some(Retained::as_ptr(&view) as usize)
    }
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

/// Half the width of a bar button, in points: the pointer is somewhere on
/// the Share button, so its edges are taken as this far either side.
const SHARE_BUTTON_HALF: f64 = 16.;
/// How close to the window's side the Share menu may come, in points.
const SHARE_MENU_MARGIN: f64 = 8.;

/// Where the Share menu's top-left corner goes, measured from the window
/// content's top-left, for a press at `pointer` (also from the top-left) in
/// a content area `width` points wide whose top bar ends at `bar_bottom`.
/// A press on the bar opens the menu just below the bar, starting at the
/// button's left edge; when it would run past the window's right side it
/// opens leftwards, ending at the button's right edge, and never closer to
/// either side than the margin. Any other press (a right-click menu's
/// Share…) opens the menu at the pointer, as before.
pub fn share_menu_origin(
    pointer: (f64, f64),
    width: f64,
    menu_width: f64,
    bar_bottom: Option<f64>,
) -> (f64, f64) {
    let Some(bar_bottom) = bar_bottom.filter(|bottom| pointer.1 <= *bottom) else {
        return pointer;
    };
    let rightwards = pointer.0 - SHARE_BUTTON_HALF;
    let x = if rightwards + menu_width <= width - SHARE_MENU_MARGIN {
        rightwards
    } else {
        pointer.0 + SHARE_BUTTON_HALF - menu_width
    };
    let x = x
        .min(width - SHARE_MENU_MARGIN - menu_width)
        .max(SHARE_MENU_MARGIN);
    (x, bar_bottom)
}

/// Open the existing File > Share submenu in the window whose button was
/// pressed. Its original delegate still lists and performs every service.
/// `bar_bottom` is the height of the window's top bar: a press on the bar
/// opens the menu below it, inside the window (see [`share_menu_origin`]).
pub fn present_share_menu(surface: usize, bar_bottom: Option<f32>) {
    use objc2::{MainThreadMarker, rc::Retained};
    use objc2_app_kit::NSApplication;
    use objc2_foundation::{NSPoint, NSString};
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let Some(window) = NSApplication::sharedApplication(mtm).keyWindow() else {
        return;
    };
    let Some(view) = window.contentView() else {
        return;
    };
    if Retained::as_ptr(&view) as usize != surface {
        return;
    }
    let Some(menu) = file_menu(mtm)
        .and_then(|file| file.itemWithTitle(&NSString::from_str(&crate::fl!("menu-share"))))
        .and_then(|item| item.submenu())
    else {
        return;
    };
    // List the services now, as AppKit would on opening, so the menu's
    // width is known before it is placed.
    crate::share_macos::refresh_menu(&menu);
    let point = view.convertPoint_fromView(window.mouseLocationOutsideOfEventStream(), None);
    let bounds = view.bounds();
    let flipped = view.isFlipped();
    let from_top = |y: f64| if flipped { y } else { bounds.size.height - y };
    let (x, top) = share_menu_origin(
        (point.x, from_top(point.y)),
        bounds.size.width,
        menu.size().width,
        bar_bottom.map(f64::from),
    );
    let at = NSPoint::new(x, from_top(top));
    menu.popUpMenuPositioningItem_atLocation_inView(None, at, Some(&view));
}
