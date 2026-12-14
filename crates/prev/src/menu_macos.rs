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

use crate::image::window::CanvasBackdrop;
use crate::pdf::PaperMode;
use crate::pdf::window::PageAction;
use crate::shortcuts::{self, Action};
use crate::ui::reading::controls::{
    Control, LOCKS, Layout, MODES, Panel, Reading, SPEED_HEADING, SPEEDS,
};
use crate::ui::reading::controls::{Pane, Rate, SIDE_BY_SIDE, SWAP_SIDES, TOP_AND_BOTTOM};
use prev_store::settings::{SplitOrientation, WidthMargins};

thread_local! {
    static LAST_MENU_STATE: Cell<Option<MenuState>> = const { Cell::new(None) };
    /// The menu bar in use; AppKit only borrows it.
    static TOOL_KEYS: RefCell<Vec<(shortcuts::ToolKey, MenuItem)>> = const { RefCell::new(Vec::new()) };
    static CLOSE_ITEM: RefCell<Option<MenuItem>> = const { RefCell::new(None) };
    static ITEMS: RefCell<HashMap<&'static str, MenuItem>> = RefCell::new(HashMap::new());
    static READING: RefCell<Vec<(Control, muda::CheckMenuItem)>> = const { RefCell::new(Vec::new()) };
    static PAPER: RefCell<Vec<(PaperMode, muda::CheckMenuItem)>> = const { RefCell::new(Vec::new()) };
    static LAYOUT: RefCell<Vec<(Layout, muda::CheckMenuItem)>> = const { RefCell::new(Vec::new()) };
    static GROUPS: RefCell<Option<FormatMenus>> = const { RefCell::new(None) };
    static CHOICES: RefCell<Vec<(&'static str, muda::CheckMenuItem)>> = const { RefCell::new(Vec::new()) };
    static TAB_CONTEXT: Cell<Option<bool>> = const { Cell::new(None) };
    static MENU: RefCell<Option<Menu>> = const { RefCell::new(None) };
}

/// Only replace format-specific submenus on a format change. Keep native
/// File, Edit (including the responder chain), Window and Help intact.
struct FormatMenus {
    view: Submenu,
    tools: Submenu,
    layouts: [Submenu; 3],
    papers: [Submenu; 3],
    split: SplitMenu,
    actions: [Submenu; 3],
    zoom: [MenuItem; 2],
    inspector: MenuItem,
    current: usize,
}

/// Keep the first two commands stable. Additional controls belong only
/// to the open split and expand as soon as the reader turns on linking.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
struct SplitChoices {
    active: Option<SplitOrientation>,
    swap: bool,
    link: bool,
    linked: bool,
}

struct SplitMenu {
    menu: Submenu,
    visible: SplitChoices,
    swap: MenuItem,
    link: muda::CheckMenuItem,
    modes: [muda::CheckMenuItem; 2],
    rates: [Submenu; 2],
}

impl SplitMenu {
    fn refresh(&mut self, state: MenuState) -> muda::Result<()> {
        let next = SplitChoices {
            active: state.split_active,
            swap: state.can_swap(),
            link: state.linkable_pair || state.markdown_linkable || state.linked,
            linked: state.linked,
        };
        if next == self.visible {
            return Ok(());
        }
        for index in (2..self.menu.items().len()).rev() {
            self.menu.remove_at(index);
        }
        if let Some(layout) = next.active {
            let separator = PredefinedMenuItem::separator;
            if next.swap {
                self.menu.append(&self.swap)?;
            }
            if next.link {
                self.menu.append_items(&[&separator(), &self.link])?;
                if next.linked {
                    for mode in &self.modes {
                        self.menu.append(mode)?;
                    }
                    for pane in [Pane::First, Pane::Second] {
                        let rates = &self.rates[pane as usize];
                        rates.set_text(format!("{} speed", pane.name(layout)));
                        self.menu.append(rates)?;
                    }
                }
            }
        }
        self.visible = next;
        Ok(())
    }
}

// Stable identifiers survive label and orientation changes.
const RATE_IDS: [[&str; 6]; 2] = [
    [
        "first-50",
        "first-75",
        "first-100",
        "first-125",
        "first-150",
        "first-200",
    ],
    [
        "second-50",
        "second-75",
        "second-100",
        "second-125",
        "second-150",
        "second-200",
    ],
];

fn rate_controls(pane: Pane) -> impl Iterator<Item = (&'static str, Control)> {
    RATE_IDS[pane as usize]
        .into_iter()
        .zip(Rate::ALL)
        .map(move |(id, rate)| (id, Control::PaneSpeed(pane, rate)))
}

impl FormatMenus {
    fn select(&mut self, next: usize) -> muda::Result<()> {
        if self.current == next {
            return Ok(());
        }
        for (parent, choices) in [
            (&self.view, &self.layouts),
            (&self.view, &self.papers),
            (&self.tools, &self.actions),
        ] {
            if choices[self.current].id() == choices[next].id() {
                continue;
            }
            if let Some(at) = parent
                .items()
                .iter()
                .position(|child| child.id() == choices[self.current].id())
            {
                parent.insert(&choices[next], at)?;
                parent.remove(&choices[self.current])?;
            }
        }
        // Text Size already contains the zoom commands in Markdown, and
        // Image Display contains Details. Keep each accelerator unique.
        let index = |id: &str| {
            self.view
                .items()
                .iter()
                .position(|child| child.id().as_ref() == id)
        };
        if next == 1 {
            for zoom in &self.zoom {
                self.view.remove(zoom)?;
            }
        } else if self.current == 1
            && let Some(at) = index(self.layouts[next].id().as_ref())
        {
            self.view
                .insert_items(&[&self.zoom[0], &self.zoom[1]], at)?;
        }
        if next == 2 {
            self.view.remove(&self.inspector)?;
        } else if self.current == 2
            && let Some(at) = index("slideshow")
        {
            self.view.insert(&self.inspector, at)?;
        }
        self.current = next;
        Ok(())
    }
}

type Handler = Box<dyn Fn(Action) + Send>;
static HANDLER: Mutex<Option<Handler>> = Mutex::new(None);

/// Calls `handler` with the action of each menu item chosen.
pub fn set_handler(handler: impl Fn(Action) + Send + 'static) {
    *HANDLER.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(handler));
    MenuEvent::set_event_handler(Some(|event: MenuEvent| {
        // AppKit may have toggled a checkmark even when the action is a no-op.
        LAST_MENU_STATE.set(None);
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
        let Some(action) = menu_action(name)
        else {
            return;
        };
        if let Some(handler) = &*HANDLER.lock().unwrap_or_else(|e| e.into_inner()) {
            handler(action);
        }
    }));
}

fn menu_action(id: &str) -> Option<Action> {
    if let Some(key) = id.strip_prefix("markup-tool-") {
        return shortcuts::NAMES.iter().find_map(|&(a, n)|
            (key == n && matches!(a, Action::Tool(_))).then_some(a));
    }
    ACTIONS
        .iter()
        .find(|(name, _)| *name == id)
        .map(|(_, a)| *a)
        .or_else(|| {
            [Pane::First, Pane::Second]
                .into_iter()
                .flat_map(rate_controls)
                .find_map(|(key, control)| (id == key).then_some(Action::Reading(control)))
        })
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
    ("reopen-closed-tab", Action::ReopenClosedTab),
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
    ("show-all-results", Action::ShowAllResults),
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
    ("image-fit", Action::ZoomToFit),
    ("fit-width", Action::FitWidth),
    ("inspector", Action::Inspector),
    ("image-details", Action::Inspector),
    ("slideshow", Action::Slideshow),
    ("laser-pointer", Action::LaserPointer),
    ("split-view", Action::ToggleSplitView),
    (
        "split-side",
        Action::SplitOrientation(SplitOrientation::Vertical),
    ),
    (
        "split-stack",
        Action::SplitOrientation(SplitOrientation::Horizontal),
    ),
    ("swap-sides", Action::SwapSides),
    ("width-focused", Action::ReadingWidth(false)),
    ("width-full", Action::ReadingWidth(true)),
    ("pointer-cursor", Action::Pointer(false)),
    ("pointer-hand", Action::Pointer(true)),
    (
        "backdrop-warm",
        Action::CanvasBackdrop(CanvasBackdrop::Warm),
    ),
    (
        "backdrop-light",
        Action::CanvasBackdrop(CanvasBackdrop::Light),
    ),
    (
        "backdrop-dark",
        Action::CanvasBackdrop(CanvasBackdrop::Dark),
    ),
    (
        "backdrop-check",
        Action::CanvasBackdrop(CanvasBackdrop::Check),
    ),
    ("resize-image", Action::ResizeImage),
    ("flip-horizontal", Action::FlipHorizontal),
    ("flip-vertical", Action::FlipVertical),
    ("copy-pages", Action::Page(PageAction::Copy)),
    ("paste-pages", Action::Page(PageAction::Paste)),
    ("select-pages", Action::Page(PageAction::SelectAll)),
    ("delete-pages", Action::Page(PageAction::Delete)),
    ("redact", Action::Page(PageAction::Redact)),
    ("compare-tabs", Action::CompareTabs),
    ("link-scrolling", Action::LinkScrolling),
    ("scroll-slow", Action::Reading(SPEEDS[0])),
    ("scroll-normal", Action::Reading(SPEEDS[1])),
    ("scroll-fast", Action::Reading(SPEEDS[2])),
    ("equal-distance", Action::Reading(MODES[0])),
    ("match-page", Action::Reading(MODES[1])),
    ("lock-zoom", Action::Reading(Control::Zoom)),
    ("lock-horizontal", Action::Reading(Control::Horizontal)),
    ("lock-vertical", Action::Reading(Control::Vertical)),
    ("unlock-all", Action::Reading(Control::Unlock)),
    ("one-page", Action::Layout(Layout::OnePage)),
    ("two-pages", Action::Layout(Layout::TwoPages)),
    (
        "margins-edge",
        Action::Layout(Layout::Margins(WidthMargins::Edge)),
    ),
    (
        "margins-small",
        Action::Layout(Layout::Margins(WidthMargins::Small)),
    ),
    (
        "margins-wide",
        Action::Layout(Layout::Margins(WidthMargins::Wide)),
    ),
    ("paper-original", Action::Paper(PaperMode::Original)),
    ("paper-night", Action::Paper(PaperMode::Night)),
    ("paper-hearth", Action::Paper(PaperMode::Hearth)),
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
    // AppKit resolves key equivalents before the focused field sees text.
    // This includes Shift+letter and all key-only tab aliases. Option by
    // itself also composes text on macOS, so route it through iced.
    if !binding.command() && !binding.control() && (!binding.alt() || binding.character().is_some()) {
        return None;
    }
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

/// Construct the native hierarchy on the main thread without installing it.
/// The headless parity test walks the same menu objects used at startup.
pub fn build() -> muda::Result<(Menu, Submenu, Submenu)> {
    LAST_MENU_STATE.set(None);
    use crate::fl;
    let separator = PredefinedMenuItem::separator;
    let mut items = HashMap::new();
    let about = AboutMetadata {
        name: Some("Cove".into()),
        version: Some(env!("COVE_VERSION").into()),
        short_version: Some(concat!("Build ", env!("COVE_BUILD")).into()),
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
            &item(
                "reopen-closed-tab",
                fl!("menu-reopen-closed-tab"),
                &mut items,
            ),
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
            &Submenu::with_items(
                fl!("menu-find"),
                true,
                &[
                    &item("find", fl!("menu-find"), &mut items),
                    &item("show-all-results", "Show All Results".into(), &mut items),
                    &item("find-next", fl!("menu-find-next"), &mut items),
                    &item("find-previous", fl!("menu-find-previous"), &mut items),
                ],
            )?,
        ],
    )?;
    let paper = Submenu::new(Panel::Paper.label(), true);
    let mut choices = Vec::new();
    for (id, mode, label) in [
        ("paper-original", PaperMode::Original, fl!("menu-paper-original")),
        ("paper-night", PaperMode::Night, fl!("menu-paper-night")),
        ("paper-hearth", PaperMode::Hearth, fl!("menu-paper-hearth")),
    ] {
        let entry = muda::CheckMenuItem::with_id(id, label, false, false, accelerator(Action::Paper(mode)));
        paper.append(&entry)?;
        choices.push((mode, entry));
    }
    PAPER.with_borrow_mut(|items| *items = choices);
    // View ▸ Page Layout: the same choices as `…` ▸ Page Layout.
    let mut layouts = Vec::new();
    let mut layout = |id: &'static str, choice: Layout, label: String| {
        let entry = muda::CheckMenuItem::with_id(id, label, false, false, accelerator(Action::Layout(choice)));
        layouts.push((choice, entry.clone()));
        entry
    };
    let one_page = layout("one-page", Layout::OnePage, fl!("reading-one-page"));
    let two_pages = layout("two-pages", Layout::TwoPages, fl!("pdf-view-two-pages"));
    let edge = layout(
        "margins-edge",
        Layout::Margins(WidthMargins::Edge),
        fl!("settings-width-edge"),
    );
    let small = layout(
        "margins-small",
        Layout::Margins(WidthMargins::Small),
        fl!("settings-width-small"),
    );
    let wide = layout(
        "margins-wide",
        Layout::Margins(WidthMargins::Wide),
        fl!("settings-width-wide"),
    );
    LAYOUT.with_borrow_mut(|items| *items = layouts);
    let margins =
        Submenu::with_items(fl!("settings-width-margins"), true, &[&edge, &small, &wide])?;
    let actual = item("actual-size", fl!("menu-actual-size"), &mut items);
    let fit = item("zoom-to-fit", fl!("reading-fit-page"), &mut items);
    let width = item("fit-width", fl!("menu-fit-width"), &mut items);
    let inspector = item("inspector", fl!("menu-inspector"), &mut items);
    let zoom_in = item("zoom-in", fl!("menu-zoom-in"), &mut items);
    let zoom_out = item("zoom-out", fl!("menu-zoom-out"), &mut items);
    let page_layout = Submenu::with_items(
        Panel::Layout.label(),
        true,
        &[
            &one_page,
            &two_pages,
            &separator(),
            &width,
            &fit,
            &actual,
            &separator(),
            &margins,
        ],
    )?;
    let mut choices = Vec::new();
    let mut check = |id: &'static str, label: String| {
        let action = ACTIONS.iter().find(|(key, _)| *key == id).unwrap().1;
        let entry = muda::CheckMenuItem::with_id(id, label, false, false, accelerator(action));
        choices.push((id, entry.clone()));
        entry
    };
    let text_size = Submenu::with_items(
        fl!("reading-text-size"),
        true,
        &[&zoom_in, &zoom_out, &actual],
    )?;
    let reading_width = Submenu::with_items(
        fl!("reading-width-label"),
        true,
        &[
            &check("width-focused", fl!("reading-width-focused")),
            &check("width-full", fl!("reading-width-full")),
        ],
    )?;
    let pointer = Submenu::with_items(
        fl!("reading-pointer"),
        true,
        &[
            &check("pointer-cursor", fl!("reading-pointer-cursor")),
            &check("pointer-hand", fl!("reading-pointer-hand")),
        ],
    )?;
    let markdown_layout = Submenu::with_items(
        Panel::Layout.label(),
        true,
        &[&text_size, &reading_width, &pointer],
    )?;
    let image_fit = item("image-fit", fl!("menu-zoom-to-fit"), &mut items);
    let details = item("image-details", fl!("reading-image-details"), &mut items);
    let image_layout = Submenu::with_items(
        Panel::Display.label(),
        true,
        &[&image_fit, &actual, &details],
    )?;
    let backdrop = Submenu::new(Panel::Backdrop.label(), true);
    for (id, value) in [
        ("backdrop-warm", CanvasBackdrop::Warm),
        ("backdrop-light", CanvasBackdrop::Light),
        ("backdrop-dark", CanvasBackdrop::Dark),
        ("backdrop-check", CanvasBackdrop::Check),
    ] {
        backdrop.append(&check(id, value.label()))?;
    }
    let mut reading = Vec::new();
    let mut control_item = |control: Control| {
        let action = Action::Reading(control);
        let id = ACTIONS.iter().find(|(_, a)| *a == action).unwrap().0;
        let entry =
            muda::CheckMenuItem::with_id(id, control.label(), false, false, accelerator(action));
        reading.push((control, entry.clone()));
        entry
    };
    let speed = Submenu::new(SPEED_HEADING, true);
    for control in SPEEDS {
        speed.append(&control_item(control))?;
    }
    let modes = MODES.map(&mut control_item);
    let toggle_split = check("split-view", Panel::Split.label().into());
    let side = check("split-side", SIDE_BY_SIDE.into());
    let stack = check("split-stack", TOP_AND_BOTTOM.replace('&', "&&"));
    let link = check("link-scrolling", fl!("menu-link-scrolling"));
    let swap = item("swap-sides", SWAP_SIDES.into(), &mut items);
    let split = Submenu::with_items("Split View Options", true, &[&side, &stack])?;
    CHOICES.with_borrow_mut(|slot| *slot = choices);
    let locks = Submenu::new(Panel::Locks.label(), true);
    for &control in &LOCKS {
        locks.append(&control_item(control))?;
    }
    locks.append(&item(
        "unlock-all",
        Control::Unlock.label().to_owned(),
        &mut items,
    ))?;
    let rates = [
        Submenu::new("Left speed", true),
        Submenu::new("Right speed", true),
    ];
    for pane in [Pane::First, Pane::Second] {
        for (id, control) in rate_controls(pane) {
            let entry = muda::CheckMenuItem::with_id(id, control.label(), true, false, None);
            rates[pane as usize].append(&entry)?;
            reading.push((control, entry));
        }
    }
    READING.with_borrow_mut(|items| *items = reading);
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
            &zoom_in,
            &zoom_out,
            &page_layout,
            &paper,
            &separator(),
            &toggle_split,
            &split,
            &locks,
            &speed,
            &separator(),
            &inspector,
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
    let left = item("rotate-left", fl!("menu-rotate-left"), &mut items);
    let right = item("rotate-right", fl!("menu-rotate-right"), &mut items);
    let crop = item("crop", fl!("menu-crop"), &mut items);
    let page_tools = Submenu::with_items(
        PAGE_TOOLS,
        true,
        &[
            &left,
            &right,
            &separator(),
            &item("insert-blank-page", fl!("pages-insert-blank"), &mut items),
            &item("insert-file", fl!("pages-insert-file"), &mut items),
            &item("copy-pages", "Copy Pages".into(), &mut items),
            &item("paste-pages", "Paste Pages".into(), &mut items),
            &item("select-pages", fl!("pages-select-all"), &mut items),
            &item("delete-pages", "Delete Pages".into(), &mut items),
            &separator(),
            &crop,
            &item("recognize-text", "Recognize Text".into(), &mut items),
            &item("redact", fl!("pages-apply-redactions"), &mut items),
        ],
    )?;
    let image_tools = Submenu::with_items(
        Panel::Tools.label(),
        true,
        &[
            &crop,
            &item("adjust-color", fl!("menu-adjust-color"), &mut items),
            &item("resize-image", fl!("reading-resize"), &mut items),
            &separator(),
            &left,
            &right,
            &item(
                "flip-horizontal",
                fl!("reading-flip-horizontal"),
                &mut items,
            ),
            &item("flip-vertical", fl!("reading-flip-vertical"), &mut items),
        ],
    )?;
    let tools = Submenu::with_items(
        fl!("menu-tools"),
        true,
        &[
            &item("markup", fl!("menu-markup"), &mut items),
            &separator(),
            &page_tools,
        ],
    )?;
    // Add a single submenu only for tools with native equivalents. Use a
    // separate ID namespace: marking a redaction must never apply one.
    let mut tool_keys = Vec::new();
    for &(action, name) in shortcuts::NAMES {
        if let Action::Tool(tool) = action && let Some(key) = accelerator(action) {
            let entry = MenuItem::with_id(format!("markup-tool-{name}"), shortcuts::title(action), false, Some(key));
            tool_keys.push((tool, entry));
        }
    }
    if !tool_keys.is_empty() {
        let submenu = Submenu::new("Tool Shortcuts", true);
        for (_, entry) in &tool_keys { submenu.append(entry)?; }
        tools.insert(&submenu, 1)?;
    }
    TOOL_KEYS.with_borrow_mut(|keys| *keys = tool_keys);
    GROUPS.with_borrow_mut(|slot| {
        *slot = Some(FormatMenus {
            view: view.clone(),
            tools: tools.clone(),
            layouts: [page_layout, markdown_layout, image_layout],
            papers: [paper.clone(), paper, backdrop],
            split: SplitMenu {
                menu: split,
                visible: SplitChoices::default(),
                swap,
                link,
                modes,
                rates,
            },
            actions: [page_tools.clone(), page_tools, image_tools],
            zoom: [zoom_in, zoom_out],
            inspector,
            current: 0,
        })
    });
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

/// Tools ▸ Page Tools, matching `…` ▸ Page Tools; Image Tools while a
/// picture is in front, matching its `…` ▸ Image Tools.
pub const PAGE_TOOLS: &str = "Page Tools";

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
    pub reopen_closed: bool,
    /// Two Cove windows or more whose tabs could share one.
    pub merge_windows: bool,
    pub settings_open: bool,
    /// A choice such as Combine, Share customization or a permission prompt.
    pub dialog_open: bool,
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
    pub show_all_results: bool,
    pub hide_sidebar: bool,
    pub thumbnails: bool,
    pub contents: bool,
    pub notes: bool,
    pub bookmarks: bool,
    pub zoom: bool,
    pub reading: Reading,
    pub horizontal: bool,
    pub inspector: bool,
    pub slideshow: bool,
    pub laser_pointer: bool,
    pub split_view: bool,
    pub paper: Option<PaperMode>,
    /// Some while a PDF shows pages: whether two show side by side.
    pub two_pages: Option<bool>,
    /// Some while a PDF shows pages: the margin preference.
    pub margins: Option<WidthMargins>,
    /// A picture is in front, so Tools ▸ Page Tools reads Image Tools.
    pub backdrop: Option<CanvasBackdrop>,
    pub markdown_width: Option<bool>,
    pub hand: bool,
    pub split_active: Option<SplitOrientation>,
    pub linked: bool,
    pub markdown_linkable: bool,
    pub delete_pages: bool,
    pub paste_pages: bool,
    pub redact: bool,
    pub compare_tabs: bool,
    pub paired: bool,
    pub linkable_pair: bool,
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
    // In the Markdown editor the source and preview occupy fixed roles.
    fn can_swap(self) -> bool {
        self.split_active.is_some()
            && (self.markdown_width.is_none()
                || self.markdown_linkable
                || self.reading.comparison.is_some())
    }

    fn format(self) -> usize {
        if self.backdrop.is_some() {
            2
        } else if self.markdown_width.is_some() {
            1
        } else {
            0
        }
    }

    fn checked(self, id: &str) -> bool {
        match id {
            "split-view" => self.split_active.is_some(),
            "split-side" => self.split_active == Some(SplitOrientation::Vertical),
            "split-stack" => self.split_active == Some(SplitOrientation::Horizontal),
            "link-scrolling" => self.linked,
            "compare-tabs" => self.paired,
            "width-focused" => self.markdown_width == Some(false),
            "width-full" => self.markdown_width == Some(true),
            "pointer-cursor" => self.markdown_width.is_some() && !self.hand,
            "pointer-hand" => self.hand,
            "backdrop-warm" => self.backdrop == Some(CanvasBackdrop::Warm),
            "backdrop-light" => self.backdrop == Some(CanvasBackdrop::Light),
            "backdrop-dark" => self.backdrop == Some(CanvasBackdrop::Dark),
            "backdrop-check" => self.backdrop == Some(CanvasBackdrop::Check),
            _ => false,
        }
    }

    pub fn enabled_for(self, id: &str) -> bool {
        if self.dialog_open {
            return matches!(id, "quit" | "new-window" | "close");
        }
        if self.settings_open {
            return matches!(
                id,
                "settings" | "quit" | "new-window" | "open" | "close" | "close-whole-window"
            );
        }
        match id {
            "settings" | "quit" | "new-window" | "new-tab" | "open" | "combine-files"
            | "start-screen" => true,
            "reopen-closed-tab" => self.reopen_closed,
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
            "show-all-results" => self.show_all_results,
            "find-next" | "find-previous" => self.find_steps,
            "hide-sidebar" => self.hide_sidebar,
            "thumbnails" => self.thumbnails,
            "contents" => self.contents,
            "notes" => self.notes,
            "bookmarks" => self.bookmarks,
            "zoom-in" | "zoom-out" | "actual-size" | "image-fit" | "zoom-to-fit" | "fit-width" => {
                self.zoom && !self.reading.locks.zoom
            }
            "inspector" | "image-details" => self.inspector,
            "slideshow" => self.slideshow,
            "laser-pointer" => self.laser_pointer,
            "split-view" => self.split_view,
            "paper-original" | "paper-night" | "paper-hearth" => self.paper.is_some(),
            "one-page" | "two-pages" => self.two_pages.is_some(),
            "margins-edge" | "margins-small" | "margins-wide" => self.margins.is_some(),
            "compare-tabs" => self.compare_tabs,
            "link-scrolling" => self.linkable_pair || self.markdown_linkable || self.linked,
            "split-side" | "split-stack" => self.split_view,
            "swap-sides" => self.can_swap(),
            "width-focused" | "width-full" | "pointer-hand" | "pointer-cursor" => {
                self.markdown_width.is_some()
            }
            "backdrop-warm" | "backdrop-dark" | "backdrop-light" | "backdrop-check" => {
                self.backdrop.is_some()
            }
            "copy-pages" | "select-pages" => self.insert_pages,
            "delete-pages" => self.delete_pages,
            "paste-pages" => self.paste_pages,
            "redact" => self.redact,
            "resize-image" | "flip-horizontal" | "flip-vertical" => self.adjust_color,
            "equal-distance" | "match-page" => self.linked,
            "lock-horizontal" => self.zoom && self.horizontal,
            "unlock-all" => self.zoom && self.reading.locks.any(),
            "scroll-slow" | "scroll-normal" | "scroll-fast" | "lock-zoom" | "lock-vertical" => {
                self.zoom
            }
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
    if LAST_MENU_STATE.replace(Some(state)) == Some(state) {
        return;
    }
    crate::recents_macos::set_open_enabled(state.enabled_for("open"));
    set_close_tab_label(state.multiple_tabs);
    TOOL_KEYS.with_borrow(|items| {
        for (tool, item) in items {
            let enabled = state.enabled_for("markup") && (state.backdrop.is_none() || tool.photo());
            if item.is_enabled() != enabled { item.set_enabled(enabled); }
        }
    });
    LAYOUT.with_borrow(|items| {
        for (choice, item) in items {
            let chosen = match choice {
                Layout::OnePage => state.two_pages == Some(false),
                Layout::TwoPages => state.two_pages == Some(true),
                Layout::Margins(margins) => state.margins == Some(*margins),
            };
            // As with Paper: the chosen entry stays checked, not toggled off.
            let enabled = !chosen && state.enabled_for(item.id().as_ref());
            if item.is_enabled() != enabled {
                item.set_enabled(enabled);
            }
            if item.is_checked() != chosen {
                item.set_checked(chosen);
            }
        }
    });
    GROUPS.with_borrow_mut(|slot| {
        if let Some(groups) = slot
            && !state.settings_open
            && !state.dialog_open
            && let Err(error) = groups
                .select(state.format())
                .and_then(|()| groups.split.refresh(state))
        {
            eprintln!("Could not update the reading menus: {error}");
        }
    });
    CHOICES.with_borrow(|items| {
        for (id, item) in items {
            let enabled = state.enabled_for(id);
            let checked = state.checked(id);
            if item.is_enabled() != enabled {
                item.set_enabled(enabled);
            }
            if item.is_checked() != checked {
                item.set_checked(checked);
            }
        }
    });
    READING.with_borrow(|items| {
        for (control, item) in items {
            let checked = state.reading.selected(*control);
            let enabled = state.enabled_for(item.id().as_ref())
                && !(checked
                    && matches!(
                        control,
                        Control::Speed(_) | Control::Link(_) | Control::PaneSpeed(..)
                    ))
                && (!matches!(control, Control::PaneSpeed(..)) || state.linked);
            if item.is_enabled() != enabled {
                item.set_enabled(enabled);
            }
            if item.is_checked() != checked {
                item.set_checked(checked);
            }
        }
    });
    PAPER.with_borrow(|items| {
        for (mode, item) in items {
            let chosen = state.paper == Some(*mode);
            // CheckMenuItem toggles itself on click. Keep the chosen entry
            // checked even if the window state would otherwise be unchanged.
            let enabled = !chosen && state.enabled_for(item.id().as_ref());
            if item.is_enabled() != enabled {
                item.set_enabled(enabled);
            }
            if item.is_checked() != chosen {
                item.set_checked(chosen);
            }
        }
    });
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
            ("show-all-results", Action::ShowAllResults),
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
        assert!(ACTIONS.contains(&("reopen-closed-tab", Action::ReopenClosedTab)));
        let settings = MenuState {
            has_window: true,
            settings_open: true,
            reopen_closed: true,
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
        assert!(!settings.enabled_for("reopen-closed-tab"));

        let single_tab = MenuState {
            has_window: true,
            multiple_tabs: false,
            ..Default::default()
        };
        assert!(single_tab.enabled_for("close"));
        assert!(!single_tab.enabled_for("close-whole-window"));
        assert!(!single_tab.enabled_for("next-tab"));
        assert!(!single_tab.enabled_for("reopen-closed-tab"));

        let no_windows = MenuState::default();
        assert!(no_windows.enabled_for("settings"));
        assert!(no_windows.enabled_for("new-tab"));
        assert!(no_windows.enabled_for("open"));
        assert!(!no_windows.enabled_for("close"));
        assert!(!no_windows.enabled_for("print"));
    }
}

#[cfg(test)]
mod shortcut_tests {
    use super::*;

    #[test]
    fn shortcuts_conflict_updates_the_native_menu_accelerator() {
        // Use a separate process because the live key map is shared.
        const CHILD: &str = "COVE_NATIVE_CONFLICT_TEST";
        if std::env::var_os(CHILD).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .env(CHILD, "1")
                .arg("--exact")
                .arg(std::thread::current().name().unwrap())
                .output().unwrap();
            assert!(output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"));
            return;
        }
        let eraser = Action::Tool(shortcuts::ToolKey::Eraser);
        let mut draft = shortcuts::propose(
            &toml::Table::new(),
            Action::Tool(shortcuts::ToolKey::Pen),
            shortcuts::Change::Set(shortcuts::Binding::parse("E").unwrap()),
        ).unwrap();
        draft.resolve_next(Some(shortcuts::Binding::parse("⇧⌘J").unwrap())).unwrap();
        assert_eq!(accelerator(eraser), None);
        assert!(shortcuts::configure(&draft.keys).is_empty());
        assert_eq!(accelerator(eraser), Some(Accelerator::new(Modifiers::SHIFT | Modifiers::META, Code::KeyJ)));
    }

    #[test]
    fn shortcuts_leave_printable_letters_to_the_focused_view() {
        assert_eq!(menu_action("markup-tool-redact"), Some(Action::Tool(shortcuts::ToolKey::Redact)));
        assert_eq!(menu_action("redact"), Some(Action::Page(PageAction::Redact)));
        for letter in 'a'..='z' {
            for prefix in ["", "Shift+", "Alt+"] {
                let key = shortcuts::Binding::parse(&format!("{prefix}{letter}")).unwrap();
                assert!(native_accelerator(&key).is_none(), "{key:?}");
            }
        }
        let key = shortcuts::Binding::parse("⇧⌘J").unwrap();
        assert_eq!(native_accelerator(&key), Some(Accelerator::new(Modifiers::SHIFT | Modifiers::META, Code::KeyJ)));
    }
}
