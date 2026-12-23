//! Where the menu shows: under the ≡ button at the left of the title bar,
//! also opened by Alt or F10. It is filled in with recent files and the
//! places to share to each time it opens.
use super::*;
use muda::{ContextMenu as _, IconMenuItem, MenuItemKind};
use prev_chrome::recents;
use std::path::PathBuf;

/// What the ids of the recent files start with, before their number.
const NEW_WINDOW: &str = "recent-window:";
const NEW_TAB: &str = "recent-tab:";
const EXPLORER: &str = "recent-explorer";
const CLEAR: &str = "recent-clear";

thread_local! {
    /// Open in New Window and Open in New Tab, and the item each keeps.
    static OPEN_IN: RefCell<Vec<(Submenu, MenuItem)>> = const { RefCell::new(Vec::new()) };
    /// The recent files as last listed.
    static LISTED: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
}

/// Adds Share to the File menu and finds the two menus of recent files.
pub(super) fn fill() {
    let Some(file) =
        MENU.with_borrow(|menu| submenu(&menu.as_ref()?.items(), &crate::fl!("menu-file")))
    else {
        return;
    };
    let items = file.items();
    let share = prev_chrome::share::make_menu(&crate::fl!("menu-share"));
    let export = items.iter().position(|item| item.id().as_ref() == "export");
    let _ = file.insert(&share, export.unwrap_or(items.len()));
    let open_in = ["Open in New Window", "Open in New Tab"]
        .into_iter()
        .filter_map(|title| {
            let menu = submenu(&items, title)?;
            let own = menu.items().first()?.as_menuitem()?.clone();
            Some((menu, own))
        });
    OPEN_IN.set(open_in.collect());
}

fn submenu(items: &[MenuItemKind], title: &str) -> Option<Submenu> {
    items
        .iter()
        .filter_map(MenuItemKind::as_submenu)
        .find(|menu| menu.text() == title)
        .cloned()
}

/// Lists the recent files as they are now.
fn list_recents() {
    let files = recents::menu_files();
    let enabled = recents::open_enabled();
    // One icon a kind of file, asked of Windows once.
    thread_local! {
        static ICONS: RefCell<HashMap<String, Option<muda::Icon>>> = RefCell::new(HashMap::new());
    }
    let icon = |path: &PathBuf| {
        let kind = path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
        ICONS.with_borrow_mut(|icons| {
            icons
                .entry(kind)
                .or_insert_with(|| {
                    let kind = path.extension().unwrap_or_default().to_string_lossy();
                    let (width, height, pixels) = prev_windows::shell::kind_icon(&kind)?;
                    muda::Icon::from_rgba(pixels, width, height).ok()
                })
                .clone()
        })
    };
    OPEN_IN.with_borrow(|menus| {
        for (at, (menu, own)) in menus.iter().enumerate() {
            while menu.remove_at(0).is_some() {}
            let prefix = if at == 0 { NEW_WINDOW } else { NEW_TAB };
            for (number, (path, title)) in files.iter().enumerate() {
                let id = format!("{prefix}{number}");
                let title = title.replace('&', "&&");
                let _ = menu.append(&IconMenuItem::with_id(id, title, enabled, icon(path), None));
            }
            let line = PredefinedMenuItem::separator;
            if !files.is_empty() {
                let _ = menu.append(&line());
            }
            if at == 0 {
                let title = "Open from File Explorer…";
                let _ = menu.append(&MenuItem::with_id(EXPLORER, title, enabled, None));
            }
            let _ = menu.append(own);
            let _ = menu.append(&line());
            let clear = crate::fl!("menu-clear-recent");
            let _ = menu.append(&MenuItem::with_id(CLEAR, clear, !files.is_empty(), None));
        }
    });
    LISTED.set(files.into_iter().map(|(path, _)| path).collect());
}

/// Opens the menu in a window, at a point of it, until something is chosen.
#[expect(
    unsafe_code,
    reason = "The menu library asks for a live window of this thread"
)]
pub(super) fn open(surface: usize, (x, y): (f64, f64)) {
    list_recents();
    prev_chrome::share::refresh_menu();
    // The menu is let go first: what is chosen may build it anew.
    let menu = MENU.with_borrow(Clone::clone);
    let at = muda::dpi::Position::Logical(muda::dpi::LogicalPosition::new(x, y));
    if let Some(menu) = menu {
        // SAFETY: Windows gave the window, on the thread that made it.
        unsafe { menu.show_context_menu_for_hwnd(surface as isize, Some(at)) };
    }
}

/// An item was chosen: whether it is dealt with already, as a recent file
/// or a place to share to.
pub(super) fn chosen(id: &str) -> bool {
    use recents::Event;
    let file = |number: &str| {
        let at: usize = number.parse().ok()?;
        LISTED.with_borrow(|files| files.get(at).cloned())
    };
    let event = if let Some(number) = id.strip_prefix(NEW_WINDOW) {
        file(number).map(Event::OpenInNewWindow)
    } else if let Some(number) = id.strip_prefix(NEW_TAB) {
        file(number).map(Event::OpenInNewTab)
    } else if id == EXPLORER {
        Some(Event::OpenExplorerInNewWindow)
    } else if id == CLEAR {
        recents::clear();
        Some(Event::Cleared)
    } else {
        return prev_chrome::share::chosen(id);
    };
    if let Some(event) = event {
        recents::emit(event);
    }
    true
}

/// Marks the window as having unsaved edits, with a dot by its Close
/// button.
pub fn set_document_edited(surface: usize, edited: bool) {
    prev_windows::window::set_edited(surface, edited);
}
