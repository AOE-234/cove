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
use std::collections::HashMap;
use std::sync::Mutex;

use iced::keyboard::key::Named;
use muda::accelerator::{Accelerator, Code, Modifiers};
use muda::{AboutMetadata, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};

use crate::shortcuts::{self, Action};

thread_local! {
    /// The menu bar in use; AppKit only borrows it.
    static CLOSE_ITEM: RefCell<Option<MenuItem>> = const { RefCell::new(None) };
    static ITEMS: RefCell<HashMap<&'static str, MenuItem>> = RefCell::new(HashMap::new());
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
    ("combine-files", Action::CombineFiles),
    ("new-window", Action::NewWindow),
    ("new-tab", Action::NewTab),
    ("start-screen", Action::StartScreen),
    ("close-whole-window", Action::CloseWholeWindow),
    ("merge-all-windows", Action::MergeAllWindows),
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
    ("save", Action::Save),
    ("rename", Action::Rename),
    ("reveal", Action::RevealInFinder),
    ("move-to-trash", Action::MoveToTrash),
    ("export", Action::Export),
    ("print", Action::Print),
    ("undo", Action::Undo),
    ("redo", Action::Redo),
    ("copy", Action::Copy),
    ("paste", Action::Paste),
    ("insert-file", Action::InsertPagesFromFile),
    ("insert-blank-page", Action::InsertBlankPage),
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
    ("fit-width", Action::FitWidth),
    ("inspector", Action::Inspector),
    ("slideshow", Action::Slideshow),
    ("laser-pointer", Action::LaserPointer),
    ("split-view", Action::ToggleSplitView),
    ("customize-toolbar", Action::CustomizeToolbar),
    ("first-page", Action::FirstPage),
    ("last-page", Action::LastPage),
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
    ("recognize-text", Action::RecognizeText),
    ("adjust-color", Action::AdjustColor),
    ("tips", Action::Tips),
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

/// The item for action `id`, with its label and shortcut, recorded so
/// [`sync_menu_state`] can enable or disable it dynamically.
fn item(id: &'static str, label: String, items: &mut HashMap<&'static str, MenuItem>) -> MenuItem {
    let key = ACTIONS
        .iter()
        .find(|(candidate, _)| *candidate == id)
        .and_then(|(_, action)| accelerator(*action));
    let entry = MenuItem::with_id(id, label, true, key);
    items.insert(id, entry.clone());
    entry
}

/// Copy, Paste and Select All: the system's own items while they keep
/// their standard shortcuts, so text fields still get those keys; prev's,
/// with the shortcut the settings give, when that changed.
fn standard(
    id: &'static str,
    label: String,
    system: fn(Option<&str>) -> PredefinedMenuItem,
    standard: Code,
    items: &mut HashMap<&'static str, MenuItem>,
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
        Box::new(item(id, label, items))
    }
}

/// Builds the menu bar in the interface's language and puts it up.
/// Called at start and when the language changes; on the main thread.
pub fn install() {
    match build() {
        Ok((menu, window, help)) => {
            menu.init_for_nsapp();
            configure_native_tab_items();
            window.set_as_windows_menu_for_nsapp();
            help.set_as_help_menu_for_nsapp();
            MENU.with(|slot| *slot.borrow_mut() = Some(menu));
            // Populate File > Open in New Window and File > Open in New Tab hover
            // submenus with live recent files plus Open from Finder… (replacing the
            // redundant standalone Open Recent item).
            crate::recents_macos::install_open_submenus(
                "Open in New Window",
                "Open in New Tab",
                "Open from Finder…",
                &crate::fl!("menu-clear-recent"),
            );
            crate::share_macos::install_menu(&crate::fl!("menu-share"), &crate::fl!("menu-export"));
            set_close_whole_window_visible(false);
        }
        Err(error) => eprintln!("prev: no menu bar: {error}"),
    }
}

fn build() -> muda::Result<(Menu, Submenu, Submenu)> {
    use crate::fl;
    let separator = PredefinedMenuItem::separator;
    let mut items = HashMap::new();
    let about = AboutMetadata {
        name: Some("Cove".into()),
        version: Some("0.13.1".into()),
        short_version: Some("Build 13.1".into()),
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
            &item("settings", fl!("menu-settings"), &mut items),
            &separator(),
            &PredefinedMenuItem::services(Some(&fl!("menu-services"))),
            &separator(),
            &PredefinedMenuItem::hide(Some(&fl!("menu-hide"))),
            &PredefinedMenuItem::hide_others(Some(&fl!("menu-hide-others"))),
            &PredefinedMenuItem::show_all(Some(&fl!("menu-show-all"))),
            &separator(),
            &item("quit", fl!("menu-quit"), &mut items),
        ],
    )?;
    let close = item("close", fl!("menu-close"), &mut items);
    let new_window_menu = Submenu::with_items(
        "Open in New Window",
        true,
        &[&item("new-window", "New Empty Window".to_owned(), &mut items)],
    )?;
    let new_tab_menu = Submenu::with_items(
        "Open in New Tab",
        true,
        &[&item("new-tab", "Open from Finder…".to_owned(), &mut items)],
    )?;
    let file = Submenu::with_items(
        fl!("menu-file"),
        true,
        &[
            &item("start-screen", fl!("menu-start-screen"), &mut items),
            &separator(),
            &new_window_menu,
            &new_tab_menu,
            &item("open", fl!("menu-open"), &mut items),
            &item("combine-files", "Combine Files…".to_owned(), &mut items),
            &separator(),
            &close,
            &item(
                "close-whole-window",
                fl!("menu-close-whole-window"),
                &mut items,
            ),
            &separator(),
            &item("save", fl!("menu-save"), &mut items),
            &item("rename", fl!("menu-rename"), &mut items),
            &item("reveal", fl!("menu-reveal"), &mut items),
            &separator(),
            &item("move-to-trash", "Move to Trash".to_owned(), &mut items),
            &separator(),
            &item("export", fl!("menu-export"), &mut items),
            &separator(),
            &item("print", fl!("menu-print"), &mut items),
        ],
    )?;
    let copy = standard(
        "copy",
        fl!("menu-copy"),
        PredefinedMenuItem::copy,
        Code::KeyC,
        &mut items,
    );
    let paste = standard(
        "paste",
        fl!("menu-paste"),
        PredefinedMenuItem::paste,
        Code::KeyV,
        &mut items,
    );
    let select_all = standard(
        "select-all",
        fl!("menu-select-all"),
        PredefinedMenuItem::select_all,
        Code::KeyA,
        &mut items,
    );
    let edit = Submenu::with_items(
        fl!("menu-edit"),
        true,
        &[
            &item("undo", fl!("menu-undo"), &mut items),
            &item("redo", fl!("menu-redo"), &mut items),
            &separator(),
            &PredefinedMenuItem::cut(Some(&fl!("menu-cut"))),
            copy.as_ref(),
            paste.as_ref(),
            select_all.as_ref(),
            &separator(),
            &item(
                "insert-file",
                "Insert Pages from File…".to_owned(),
                &mut items,
            ),
            &item(
                "insert-blank-page",
                "Insert Blank Page".to_owned(),
                &mut items,
            ),
            &separator(),
            &item("find", fl!("menu-find"), &mut items),
            &item("find-next", fl!("menu-find-next"), &mut items),
            &item("find-previous", fl!("menu-find-previous"), &mut items),
        ],
    )?;
    let view = Submenu::with_items(
        fl!("menu-view"),
        true,
        &[
            &item("hide-sidebar", fl!("menu-hide-sidebar"), &mut items),
            &item("thumbnails", fl!("menu-thumbnails"), &mut items),
            &item("contents", fl!("menu-contents"), &mut items),
            &item("notes", fl!("menu-notes"), &mut items),
            &item("bookmarks", fl!("menu-bookmarks"), &mut items),
            &separator(),
            &item("zoom-in", fl!("menu-zoom-in"), &mut items),
            &item("zoom-out", fl!("menu-zoom-out"), &mut items),
            &item("actual-size", fl!("menu-actual-size"), &mut items),
            &item("zoom-to-fit", fl!("menu-zoom-to-fit"), &mut items),
            &item("fit-width", fl!("menu-fit-width"), &mut items),
            &separator(),
            &item("inspector", fl!("menu-inspector"), &mut items),
            &item("split-view", fl!("menu-split-view"), &mut items),
            &item("slideshow", fl!("menu-slideshow"), &mut items),
            &item("laser-pointer", fl!("laser-pointer"), &mut items),
            &PredefinedMenuItem::fullscreen(Some(&fl!("menu-full-screen"))),
            &separator(),
            &item(
                "customize-toolbar",
                fl!("menu-customize-toolbar"),
                &mut items,
            ),
        ],
    )?;
    let go = Submenu::with_items(
        fl!("menu-go"),
        true,
        &[
            &item("back", fl!("menu-back"), &mut items),
            &item("forward", fl!("menu-forward"), &mut items),
            &separator(),
            &item("first-page", fl!("menu-first-page"), &mut items),
            &item("previous-page", fl!("menu-previous-page"), &mut items),
            &item("next-page", fl!("menu-next-page"), &mut items),
            &item("last-page", fl!("menu-last-page"), &mut items),
            &item("go-to-page", fl!("menu-go-to-page"), &mut items),
            &separator(),
            &item("bookmark", fl!("menu-bookmark"), &mut items),
        ],
    )?;
    let tools = Submenu::with_items(
        fl!("menu-tools"),
        true,
        &[
            &item("markup", fl!("menu-markup"), &mut items),
            &separator(),
            &item("rotate-left", fl!("menu-rotate-left"), &mut items),
            &item("rotate-right", fl!("menu-rotate-right"), &mut items),
            &item("crop", fl!("menu-crop"), &mut items),
            &item("adjust-color", fl!("menu-adjust-color"), &mut items),
            &separator(),
            &item(
                "recognize-text",
                "Recognize Text on This Page".to_owned(),
                &mut items,
            ),
        ],
    )?;
    let window = Submenu::with_items(
        fl!("menu-window"),
        true,
        &[
            &PredefinedMenuItem::minimize(Some(&fl!("menu-minimize"))),
            &PredefinedMenuItem::maximize(Some(&fl!("menu-zoom"))),
            &separator(),
            &item("previous-tab", fl!("menu-previous-tab"), &mut items),
            &item("next-tab", fl!("menu-next-tab"), &mut items),
            &item(
                "merge-all-windows",
                fl!("menu-merge-all-windows"),
                &mut items,
            ),
            &separator(),
            &PredefinedMenuItem::bring_all_to_front(Some(&fl!("menu-bring-all-to-front"))),
        ],
    )?;
    let help = Submenu::with_items(
        fl!("menu-help"),
        true,
        &[&item("tips", fl!("reading-tips"), &mut items)],
    )?;
    let menu = Menu::new();
    for submenu in [&app, &file, &edit, &view, &go, &tools, &window, &help] {
        menu.append(submenu)?;
    }
    add_key_only_tab_items(&window)?;
    CLOSE_ITEM.with_borrow_mut(|slot| *slot = Some(close));
    ITEMS.with_borrow_mut(|slot| *slot = items);
    Ok((menu, window, help))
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

/// Live Menu Bar availability derived from the active window and document.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MenuState {
    pub has_window: bool,
    pub multiple_tabs: bool,
    /// Two Cove windows or more whose tabs could share one.
    pub merge_windows: bool,
    pub settings_open: bool,
    pub save: bool,
    pub rename: bool,
    pub reveal: bool,
    /// File > Move to Trash has a file to move: the open one, or files
    /// picked on the Start screen.
    pub trash: bool,
    pub export: bool,
    pub print: bool,
    pub undo: bool,
    pub redo: bool,
    pub find: bool,
    pub find_steps: bool,
    pub hide_sidebar: bool,
    pub thumbnails: bool,
    pub contents: bool,
    pub notes: bool,
    pub bookmarks: bool,
    pub zoom: bool,
    pub inspector: bool,
    pub slideshow: bool,
    pub laser_pointer: bool,
    pub split_view: bool,
    pub customize_toolbar: bool,
    pub history: bool,
    pub pages: bool,
    pub go_to_page: bool,
    pub bookmark: bool,
    pub markup: bool,
    pub rotate: bool,
    pub crop: bool,
    pub insert_pages: bool,
    pub recognize_text: bool,
    pub adjust_color: bool,
    pub tips: bool,
}

impl MenuState {
    pub fn enabled_for(self, id: &str) -> bool {
        if self.settings_open {
            return matches!(
                id,
                "settings" | "quit" | "new-window" | "open" | "close" | "close-whole-window"
            );
        }
        match id {
            "settings" | "quit" | "new-window" | "new-tab" | "open" | "combine-files"
            | "start-screen" => true,
            "close" => self.has_window,
            "close-whole-window" => self.has_window && self.multiple_tabs,
            "previous-tab" | "next-tab" => self.has_window && self.multiple_tabs,
            "merge-all-windows" => self.has_window && self.merge_windows,
            "save" => self.save,
            "rename" => self.rename,
            "reveal" => self.reveal,
            "move-to-trash" => self.trash,
            "export" => self.export,
            "print" => self.print,
            "undo" => self.undo,
            "redo" => self.redo,
            "find" => self.find,
            "find-next" | "find-previous" => self.find_steps,
            "hide-sidebar" => self.hide_sidebar,
            "thumbnails" => self.thumbnails,
            "contents" => self.contents,
            "notes" => self.notes,
            "bookmarks" => self.bookmarks,
            "zoom-in" | "zoom-out" | "actual-size" | "zoom-to-fit" | "fit-width" => self.zoom,
            "inspector" => self.inspector,
            "slideshow" => self.slideshow,
            "laser-pointer" => self.laser_pointer,
            "split-view" => self.split_view,
            "customize-toolbar" => self.customize_toolbar,
            "back" | "forward" => self.history,
            "first-page" | "previous-page" | "next-page" | "last-page" => self.pages,
            "go-to-page" => self.go_to_page,
            "bookmark" => self.bookmark,
            "markup" => self.markup,
            "rotate-left" | "rotate-right" => self.rotate,
            "crop" => self.crop,
            "insert-file" | "insert-blank-page" => self.insert_pages,
            "recognize-text" => self.recognize_text,
            "adjust-color" => self.adjust_color,
            "tips" => self.tips,
            _ => self.has_window,
        }
    }
}

fn set_close_whole_window_visible(visible: bool) {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSEventModifierFlags;

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let Some(file) = native::file_menu(mtm) else {
        return;
    };
    let title = crate::fl!("menu-close-whole-window");
    for item in file.itemArray().iter() {
        let same_title = item.title().to_string() == title;
        let has_shift = item
            .keyEquivalentModifierMask()
            .contains(NSEventModifierFlags::Shift);
        if same_title && has_shift {
            item.setHidden(!visible);
            break;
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
    set_close_whole_window_visible(multiple);
}

pub fn sync_menu_state(state: MenuState) {
    set_close_tab_label(state.multiple_tabs);
    ITEMS.with_borrow(|items| {
        for (&id, item) in items {
            let enabled = state.enabled_for(id);
            if item.is_enabled() != enabled {
                item.set_enabled(enabled);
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
    let Some(menu) = native::file_menu(mtm)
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

/// Marks the macOS window matching `surface` as having unsaved edits so the
/// red close traffic light displays its native dirty dot.
pub fn set_document_edited(surface: usize, edited: bool) {
    use objc2::MainThreadMarker;
    use objc2::rc::Retained;
    use objc2_app_kit::NSApplication;
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    for window in app.windows() {
        if let Some(view) = window.contentView()
            && Retained::as_ptr(&view) as usize == surface
        {
            if window.isDocumentEdited() != edited {
                window.setDocumentEdited(edited);
            }
            break;
        }
    }
}

#[cfg(test)]
mod reading_bar_menu_tests {
    use super::*;

    /// D7: a press on the bar's Share button opens the menu just below the
    /// 54-point bar, from the button's left edge, and leftwards from its
    /// right edge when the window's right side is near, never outside the
    /// window. A right-click menu's Share… still opens at the pointer.
    #[test]
    fn the_share_menu_opens_below_its_button_and_inside_the_window() {
        let bar = Some(54.);
        // Room to the right: from the button's left edge, below the bar.
        assert_eq!(share_menu_origin((400., 27.), 1200., 240., bar), (384., 54.));
        // Near the right edge (the audit's case, 91 points past it): it
        // opens leftwards and ends at the button's right edge.
        let (x, y) = share_menu_origin((1150., 22.), 1200., 240., bar);
        assert_eq!((x, y), (1166. - 240., 54.));
        assert!(x + 240. <= 1200. - 8.);
        // A very narrow window keeps the menu off both sides where it can.
        let (x, _) = share_menu_origin((150., 27.), 300., 280., bar);
        assert_eq!(x, 8.);
        // A press below the bar (a context menu) opens at the pointer.
        assert_eq!(share_menu_origin((500., 300.), 1200., 240., bar), (500., 300.));
        assert_eq!(share_menu_origin((500., 20.), 1200., 240., None), (500., 20.));
    }

    #[test]
    fn commands_moved_from_the_pdf_toolbar_keep_their_mac_menu_bindings() {
        for (identifier, command) in [
            ("open", Action::Open),
            ("settings", Action::Settings),
            ("close", Action::CloseWindow),
            ("save", Action::Save),
            ("rename", Action::Rename),
            ("reveal", Action::RevealInFinder),
            ("zoom-in", Action::ZoomIn),
            ("zoom-out", Action::ZoomOut),
            ("actual-size", Action::ActualSize),
            ("find", Action::Find),
            ("find-next", Action::FindNext),
            ("find-previous", Action::FindPrevious),
            ("go-to-page", Action::GoToPage),
            ("first-page", Action::FirstPage),
            ("last-page", Action::LastPage),
            ("customize-toolbar", Action::CustomizeToolbar),
            ("tips", Action::Tips),
        ] {
            assert!(ACTIONS.contains(&(identifier, command)), "{identifier}");
        }
    }

    #[test]
    fn menu_state_disables_inapplicable_items_and_guards_settings() {
        let settings = MenuState {
            has_window: true,
            settings_open: true,
            rotate: true,
            crop: true,
            ..Default::default()
        };
        assert!(settings.enabled_for("settings"));
        assert!(settings.enabled_for("quit"));
        assert!(settings.enabled_for("close"));
        assert!(!settings.enabled_for("rotate-right"));
        assert!(!settings.enabled_for("crop"));
        assert!(!settings.enabled_for("find"));

        let single_tab = MenuState {
            has_window: true,
            multiple_tabs: false,
            ..Default::default()
        };
        assert!(single_tab.enabled_for("close"));
        assert!(!single_tab.enabled_for("close-whole-window"));
        assert!(!single_tab.enabled_for("next-tab"));

        let no_windows = MenuState::default();
        assert!(no_windows.enabled_for("settings"));
        assert!(no_windows.enabled_for("new-tab"));
        assert!(no_windows.enabled_for("open"));
        assert!(!no_windows.enabled_for("close"));
        assert!(!no_windows.enabled_for("print"));
    }
}
