//! The macOS menu bar, laid out like Preview's: the app menu, then File,
//! Edit, View, Go, Tools and Window. Each item runs the same action as
//! its shortcut, and shows that shortcut.
//!
//! A menu item with a key equivalent takes the key before the window
//! sees it. Cut, Copy, Paste and Select All are therefore the system's
//! own items, which only take their keys when something answers
//! `copy:` and the like; prev's window does not, so the keys reach its
//! text fields, pages and images as before. Items show the shortcuts in
//! effect, the settings' `[keys]` included.

pub(crate) mod native;

use std::cell::{Cell, RefCell};
use std::sync::Mutex;

use iced::keyboard::key::Named;
use muda::accelerator::{Accelerator, Code, Modifiers};
use muda::{AboutMetadata, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};

use crate::shortcuts::{self, Action};

thread_local! {
    /// The menu bar in use; AppKit only borrows it.
    static CLOSE_ITEM: RefCell<Option<MenuItem>> = const { RefCell::new(None) };
    static TAB_CONTEXT: Cell<Option<bool>> = const { Cell::new(None) };
    static MENU: RefCell<Option<Menu>> = const { RefCell::new(None) };
}

type Handler = Box<dyn Fn(Action) + Send>;
static HANDLER: Mutex<Option<Handler>> = Mutex::new(None);

/// Calls `handler` with the action of each menu item chosen.
pub fn set_handler(handler: impl Fn(Action) + Send + 'static) {
    *HANDLER.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(handler));
    MenuEvent::set_event_handler(Some(|event: MenuEvent| {
        winit::platform::macos::flush_document_scroll();
        if crate::pdf::context_macos::handle_event(event.id.as_ref())
            || crate::recents_macos::handle_context_event(event.id.as_ref())
        {
            return;
        }
        let id = event.id.as_ref();
        if id == "tab-context-close" || id == "tab-context-others" {
            TAB_CONTEXT.set(Some(id == "tab-context-others"));
            return;
        }
        let name = id.split_once(':').map_or(id, |(name, _)| name);
        let Some(action) = ACTIONS
            .iter()
            .find(|(id, _)| *id == name)
            .map(|(_, action)| *action)
        else {
            return;
        };
        if let Some(handler) = &*HANDLER.lock().unwrap_or_else(|e| e.into_inner()) {
            handler(action);
        }
    }));
}

/// Menu item id and action. Each item shows the action's shortcut in
/// effect, from the settings' `[keys]` or the defaults.
const ACTIONS: &[(&str, Action)] = &[
    ("settings", Action::Settings),
    ("quit", Action::Quit),
    ("open", Action::Open),
    ("new-window", Action::NewWindow),
    ("new-tab", Action::NewTab),
    ("close-whole-window", Action::CloseWholeWindow),
    ("previous-tab", Action::PreviousTab),
    ("next-tab", Action::NextTab),
    ("select-tab-1", Action::SelectTab(1)),
    ("select-tab-2", Action::SelectTab(2)),
    ("select-tab-3", Action::SelectTab(3)),
    ("select-tab-4", Action::SelectTab(4)),
    ("select-tab-5", Action::SelectTab(5)),
    ("select-tab-6", Action::SelectTab(6)),
    ("select-tab-7", Action::SelectTab(7)),
    ("select-tab-8", Action::SelectTab(8)),
    ("close", Action::CloseWindow),
    ("export", Action::Export),
    ("print", Action::Print),
    ("undo", Action::Undo),
    ("redo", Action::Redo),
    ("copy", Action::Copy),
    ("paste", Action::Paste),
    ("select-all", Action::SelectAll),
    ("find", Action::Find),
    ("find-next", Action::FindNext),
    ("find-previous", Action::FindPrevious),
    ("hide-sidebar", Action::HideSidebar),
    ("thumbnails", Action::Thumbnails),
    ("contents", Action::Contents),
    ("notes", Action::NotesSidebar),
    ("bookmarks", Action::BookmarksSidebar),
    ("zoom-in", Action::ZoomIn),
    ("zoom-out", Action::ZoomOut),
    ("actual-size", Action::ActualSize),
    ("zoom-to-fit", Action::ZoomToFit),
    ("inspector", Action::Inspector),
    ("slideshow", Action::Slideshow),
    ("next-page", Action::NextPage),
    ("previous-page", Action::PreviousPage),
    ("back", Action::Back),
    ("forward", Action::Forward),
    ("go-to-page", Action::GoToPage),
    ("bookmark", Action::ToggleBookmark),
    ("markup", Action::ShowMarkup),
    ("rotate-left", Action::RotateLeft),
    ("rotate-right", Action::RotateRight),
    ("crop", Action::Crop),
    ("adjust-color", Action::AdjustColor),
];

/// The key equivalent for `action`'s shortcut, when it has one a menu can
/// show.
fn accelerator(action: Action) -> Option<Accelerator> {
    native_accelerator(&shortcuts::binding(action)?)
}

fn native_accelerator(binding: &shortcuts::Binding) -> Option<Accelerator> {
    let mut modifiers = Modifiers::empty();
    if binding.command() {
        modifiers |= Modifiers::META;
    }
    if binding.control() {
        modifiers |= Modifiers::CONTROL;
    }
    if binding.shift() {
        modifiers |= Modifiers::SHIFT;
    }
    if binding.alt() {
        modifiers |= Modifiers::ALT;
    }
    let code = match (binding.character(), binding.named()) {
        (Some(character), _) => character_code(character)?,
        (None, Some(named)) => named_code(named)?,
        (None, None) => return None,
    };
    Some(Accelerator::new(modifiers, code))
}

fn character_code(character: &str) -> Option<Code> {
    let mut chars = character.chars();
    let (Some(character), None) = (chars.next(), chars.next()) else {
        return None;
    };
    const LETTERS: [Code; 26] = [
        Code::KeyA,
        Code::KeyB,
        Code::KeyC,
        Code::KeyD,
        Code::KeyE,
        Code::KeyF,
        Code::KeyG,
        Code::KeyH,
        Code::KeyI,
        Code::KeyJ,
        Code::KeyK,
        Code::KeyL,
        Code::KeyM,
        Code::KeyN,
        Code::KeyO,
        Code::KeyP,
        Code::KeyQ,
        Code::KeyR,
        Code::KeyS,
        Code::KeyT,
        Code::KeyU,
        Code::KeyV,
        Code::KeyW,
        Code::KeyX,
        Code::KeyY,
        Code::KeyZ,
    ];
    const DIGITS: [Code; 10] = [
        Code::Digit0,
        Code::Digit1,
        Code::Digit2,
        Code::Digit3,
        Code::Digit4,
        Code::Digit5,
        Code::Digit6,
        Code::Digit7,
        Code::Digit8,
        Code::Digit9,
    ];
    Some(match character {
        'a'..='z' => LETTERS[(character as u8 - b'a') as usize],
        '0'..='9' => DIGITS[(character as u8 - b'0') as usize],
        ',' => Code::Comma,
        '.' => Code::Period,
        '-' => Code::Minus,
        '=' => Code::Equal,
        '/' => Code::Slash,
        ';' => Code::Semicolon,
        '\'' => Code::Quote,
        '[' => Code::BracketLeft,
        ']' => Code::BracketRight,
        '\\' => Code::Backslash,
        '`' => Code::Backquote,
        ' ' => Code::Space,
        _ => return None,
    })
}

fn named_code(named: Named) -> Option<Code> {
    Some(match named {
        Named::ArrowUp => Code::ArrowUp,
        Named::ArrowDown => Code::ArrowDown,
        Named::ArrowLeft => Code::ArrowLeft,
        Named::ArrowRight => Code::ArrowRight,
        Named::Home => Code::Home,
        Named::End => Code::End,
        Named::PageUp => Code::PageUp,
        Named::PageDown => Code::PageDown,
        Named::Enter => Code::Enter,
        Named::Tab => Code::Tab,
        Named::Space => Code::Space,
        Named::Escape => Code::Escape,
        Named::Backspace => Code::Backspace,
        Named::Delete => Code::Delete,
        Named::Insert => Code::Insert,
        Named::F1 => Code::F1,
        Named::F2 => Code::F2,
        Named::F3 => Code::F3,
        Named::F4 => Code::F4,
        Named::F5 => Code::F5,
        Named::F6 => Code::F6,
        Named::F7 => Code::F7,
        Named::F8 => Code::F8,
        Named::F9 => Code::F9,
        Named::F10 => Code::F10,
        Named::F11 => Code::F11,
        Named::F12 => Code::F12,
        _ => return None,
    })
}

/// The item for action `id`, with its label and shortcut.
fn item(id: &str, label: String) -> MenuItem {
    let key = ACTIONS
        .iter()
        .find(|(candidate, _)| *candidate == id)
        .and_then(|(_, action)| accelerator(*action));
    MenuItem::with_id(id, label, true, key)
}

/// Copy, Paste and Select All: the system's own items while they keep
/// their standard shortcuts, so text fields still get those keys; prev's,
/// with the shortcut the settings give, when that changed.
fn standard(
    id: &str,
    label: String,
    system: fn(Option<&str>) -> PredefinedMenuItem,
    standard: Code,
) -> Box<dyn IsMenuItem> {
    let action = ACTIONS
        .iter()
        .find(|(candidate, _)| *candidate == id)
        .map(|(_, action)| *action);
    let unchanged = action
        .and_then(accelerator)
        .is_some_and(|key| key == Accelerator::new(Modifiers::META, standard));
    if unchanged {
        Box::new(system(Some(&label)))
    } else {
        Box::new(item(id, label))
    }
}

/// Builds the menu bar in the interface's language and puts it up.
/// Called at start and when the language changes; on the main thread.
pub fn install() {
    match build() {
        Ok((menu, window)) => {
            menu.init_for_nsapp();
            configure_native_tab_items();
            window.set_as_windows_menu_for_nsapp();
            MENU.with(|slot| *slot.borrow_mut() = Some(menu));
            // AppKit's own submenu, after Open…; made anew with the bar.
            crate::recents_macos::install_menu(
                &crate::fl!("menu-open-recent"),
                &crate::fl!("menu-clear-recent"),
                2,
            );
            crate::share_macos::install_menu(&crate::fl!("menu-share"), &crate::fl!("menu-export"));
        }
        Err(error) => eprintln!("prev: no menu bar: {error}"),
    }
}

fn build() -> muda::Result<(Menu, Submenu)> {
    use crate::fl;
    let separator = PredefinedMenuItem::separator;
    let about = AboutMetadata {
        name: Some("Cove".into()),
        version: Some("0.6".into()),
        short_version: Some("Build 6".into()),
        credits: Some(
            "Built on prev by Scramble Tools (AGPL-3.0-or-later)\nhttps://github.com/AOE-234/cove"
                .into(),
        ),
        license: Some("AGPL-3.0-or-later".into()),
        website: Some("https://github.com/AOE-234/cove".into()),
        ..AboutMetadata::default()
    };
    let app = Submenu::with_items(
        "Cove",
        true,
        &[
            &PredefinedMenuItem::about(Some(&fl!("menu-about")), Some(about)),
            &separator(),
            &item("settings", fl!("menu-settings")),
            &separator(),
            &PredefinedMenuItem::services(Some(&fl!("menu-services"))),
            &separator(),
            &PredefinedMenuItem::hide(Some(&fl!("menu-hide"))),
            &PredefinedMenuItem::hide_others(Some(&fl!("menu-hide-others"))),
            &PredefinedMenuItem::show_all(Some(&fl!("menu-show-all"))),
            &separator(),
            &item("quit", fl!("menu-quit")),
        ],
    )?;
    let close = item("close", fl!("menu-close"));
    let file = Submenu::with_items(
        fl!("menu-file"),
        true,
        &[
            &item("new-window", fl!("menu-new-window")),
            &item("new-tab", fl!("menu-new-tab")),
            &item("open", fl!("menu-open")),
            &close,
            &item("close-whole-window", fl!("menu-close-whole-window")),
            &separator(),
            &item("export", fl!("menu-export")),
            &separator(),
            &item("print", fl!("menu-print")),
        ],
    )?;
    let copy = standard(
        "copy",
        fl!("menu-copy"),
        PredefinedMenuItem::copy,
        Code::KeyC,
    );
    let paste = standard(
        "paste",
        fl!("menu-paste"),
        PredefinedMenuItem::paste,
        Code::KeyV,
    );
    let select_all = standard(
        "select-all",
        fl!("menu-select-all"),
        PredefinedMenuItem::select_all,
        Code::KeyA,
    );
    let edit = Submenu::with_items(
        fl!("menu-edit"),
        true,
        &[
            &item("undo", fl!("menu-undo")),
            &item("redo", fl!("menu-redo")),
            &separator(),
            &PredefinedMenuItem::cut(Some(&fl!("menu-cut"))),
            copy.as_ref(),
            paste.as_ref(),
            select_all.as_ref(),
            &separator(),
            &item("find", fl!("menu-find")),
            &item("find-next", fl!("menu-find-next")),
            &item("find-previous", fl!("menu-find-previous")),
        ],
    )?;
    let view = Submenu::with_items(
        fl!("menu-view"),
        true,
        &[
            &item("hide-sidebar", fl!("menu-hide-sidebar")),
            &item("thumbnails", fl!("menu-thumbnails")),
            &item("contents", fl!("menu-contents")),
            &item("notes", fl!("menu-notes")),
            &item("bookmarks", fl!("menu-bookmarks")),
            &separator(),
            &item("zoom-in", fl!("menu-zoom-in")),
            &item("zoom-out", fl!("menu-zoom-out")),
            &item("actual-size", fl!("menu-actual-size")),
            &item("zoom-to-fit", fl!("menu-zoom-to-fit")),
            &separator(),
            &item("inspector", fl!("menu-inspector")),
            &item("slideshow", fl!("menu-slideshow")),
            &PredefinedMenuItem::fullscreen(Some(&fl!("menu-full-screen"))),
        ],
    )?;
    let go = Submenu::with_items(
        fl!("menu-go"),
        true,
        &[
            &item("back", fl!("menu-back")),
            &item("forward", fl!("menu-forward")),
            &separator(),
            &item("next-page", fl!("menu-next-page")),
            &item("previous-page", fl!("menu-previous-page")),
            &item("go-to-page", fl!("menu-go-to-page")),
            &separator(),
            &item("bookmark", fl!("menu-bookmark")),
        ],
    )?;
    let tools = Submenu::with_items(
        fl!("menu-tools"),
        true,
        &[
            &item("markup", fl!("menu-markup")),
            &separator(),
            &item("rotate-left", fl!("menu-rotate-left")),
            &item("rotate-right", fl!("menu-rotate-right")),
            &item("crop", fl!("menu-crop")),
            &item("adjust-color", fl!("menu-adjust-color")),
        ],
    )?;
    let window = Submenu::with_items(
        fl!("menu-window"),
        true,
        &[
            &PredefinedMenuItem::minimize(Some(&fl!("menu-minimize"))),
            &PredefinedMenuItem::maximize(Some(&fl!("menu-zoom"))),
            &separator(),
            &item("previous-tab", fl!("menu-previous-tab")),
            &item("next-tab", fl!("menu-next-tab")),
            &separator(),
            &PredefinedMenuItem::bring_all_to_front(Some(&fl!("menu-bring-all-to-front"))),
        ],
    )?;
    let menu = Menu::new();
    for submenu in [&app, &file, &edit, &view, &go, &tools, &window] {
        menu.append(submenu)?;
    }
    add_key_only_tab_items(&window)?;
    CLOSE_ITEM.with_borrow_mut(|item| *item = Some(close));
    Ok((menu, window))
}

const KEY_ONLY_PREFIX: &str = "Cove tab key ";

// Extra equivalents also run before a focused editor sees the keys.
fn add_key_only_tab_items(window: &Submenu) -> muda::Result<()> {
    for &(id, action) in ACTIONS.iter().filter(|(_, action)| action.switches_tabs()) {
        let skip = usize::from(!matches!(action, Action::SelectTab(_)));
        for (index, key) in shortcuts::bindings(action)
            .iter()
            .skip(skip)
            .filter_map(native_accelerator)
            .enumerate()
        {
            let item = MenuItem::with_id(
                format!("{id}:{index}"),
                format!("{KEY_ONLY_PREFIX}{id}:{index}"),
                true,
                Some(key),
            );
            window.append(&item)?;
        }
    }
    Ok(())
}

// muda gives the installed bar its own copy of each submenu. Hide the
// key-only entries on that copy while retaining their native equivalents.
fn configure_native_tab_items() {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSEventModifierFlags};
    use objc2_foundation::NSString;

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let Some(window) = NSApplication::sharedApplication(mtm)
        .mainMenu()
        .and_then(|menu| menu.itemWithTitle(&NSString::from_str(&crate::fl!("menu-window"))))
        .and_then(|item| item.submenu())
    else {
        return;
    };
    for item in window.itemArray().iter() {
        // AppKit compares these keys against their shifted characters,
        // including the backtab character used for Shift-Tab.
        let modifiers = item.keyEquivalentModifierMask();
        if modifiers.contains(NSEventModifierFlags::Shift) {
            let shifted = match item.keyEquivalent().to_string().as_str() {
                "\t" => Some("\u{19}"),
                "[" => Some("{"),
                "]" => Some("}"),
                _ => None,
            };
            if let Some(key) = shifted {
                item.setKeyEquivalent(&NSString::from_str(key));
                item.setKeyEquivalentModifierMask(modifiers);
            }
        }
        if item.title().to_string().starts_with(KEY_ONLY_PREFIX) {
            item.setAllowsKeyEquivalentWhenHidden(true);
            item.setHidden(true);
        }
    }
}

pub fn set_close_tab_label(multiple: bool) {
    CLOSE_ITEM.with_borrow(|slot| {
        if let Some(item) = slot {
            let label = if multiple {
                crate::fl!("menu-close-tab")
            } else {
                crate::fl!("menu-close")
            };
            if item.text() != label {
                item.set_text(label);
            }
        }
    });
}

/// Shows the tab's context menu. `true` means closing the other tabs.
#[allow(unsafe_code)]
pub fn choose_tab_context(surface: usize, closing: bool) -> Option<bool> {
    use muda::ContextMenu;
    use objc2::{MainThreadMarker, rc::Retained};
    use objc2_app_kit::NSApplication;

    let app = NSApplication::sharedApplication(MainThreadMarker::new()?);
    let view = app.keyWindow()?.contentView()?;
    if Retained::as_ptr(&view) as usize != surface {
        return None;
    }
    let menu = Menu::new();
    menu.append(&MenuItem::with_id(
        "tab-context-close",
        crate::fl!("menu-close-tab"),
        !closing,
        None,
    ))
    .ok()?;
    menu.append(&MenuItem::with_id(
        "tab-context-others",
        crate::fl!("menu-close-other-tabs"),
        true,
        None,
    ))
    .ok()?;
    TAB_CONTEXT.set(None);
    // SAFETY: the retained view belongs to this menu's window.
    unsafe { menu.show_context_menu_for_nsview(Retained::as_ptr(&view).cast(), None) };
    TAB_CONTEXT.take()
}

/// Open the existing File > Share submenu in the window whose button was
/// pressed. Its original delegate still lists and performs every service.
pub fn present_share_menu(surface: usize) {
    use objc2::{MainThreadMarker, rc::Retained};
    use objc2_app_kit::NSApplication;
    use objc2_foundation::NSString;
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
    let Some(menu) = native::file_menu(mtm)
        .and_then(|file| file.itemWithTitle(&NSString::from_str(&crate::fl!("menu-share"))))
        .and_then(|item| item.submenu())
    else {
        return;
    };
    let point = view.convertPoint_fromView(window.mouseLocationOutsideOfEventStream(), None);
    menu.popUpMenuPositioningItem_atLocation_inView(None, point, Some(&view));
}

#[cfg(test)]
mod reading_bar_menu_tests {
    use super::*;

    #[test]
    fn commands_moved_from_the_pdf_toolbar_keep_their_mac_menu_bindings() {
        for (identifier, command) in [
            ("open", Action::Open),
            ("settings", Action::Settings),
            ("close", Action::CloseWindow),
            ("zoom-in", Action::ZoomIn),
            ("zoom-out", Action::ZoomOut),
            ("actual-size", Action::ActualSize),
            ("find", Action::Find),
            ("find-next", Action::FindNext),
            ("find-previous", Action::FindPrevious),
            ("go-to-page", Action::GoToPage),
        ] {
            assert!(ACTIONS.contains(&(identifier, command)), "{identifier}");
        }
    }
}
