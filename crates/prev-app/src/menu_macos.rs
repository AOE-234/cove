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

use prev_chrome::native_macos as native;
pub use prev_chrome::share_macos::{present_share_menu, share_menu_origin};

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Mutex;

use iced::keyboard::key::Named;
use muda::accelerator::{Accelerator, Code, Modifiers};
use muda::{AboutMetadata, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};

use crate::image::window::CanvasBackdrop;
use crate::pdf::PaperMode;
use crate::pdf::window::PageAction;
use crate::shortcuts::{self, Action, Format};
use crate::ui::reading::controls::{
    Control, LOCKS, Layout, MODES, Panel, Reading, SPEED_HEADING, SPEEDS,
};
use crate::ui::reading::controls::{Pane, Rate, SIDE_BY_SIDE, SWAP_SIDES, TOP_AND_BOTTOM};
use crate::ui::reading::folder::{Edge as FolderEdge, Mode as FolderMode};
use prev_store::settings::{SplitOrientation, WidthMargins};

thread_local! {
    static LAST_MENU_STATE: Cell<Option<MenuState>> = const { Cell::new(None) };
    static TOOL_KEYS: RefCell<Vec<(shortcuts::ToolKey, muda::CheckMenuItem)>> = const { RefCell::new(Vec::new()) };
    static FULL_SCREEN: RefCell<Option<PredefinedMenuItem>> = const { RefCell::new(None) };
    static CLOSE_ITEM: RefCell<Option<MenuItem>> = const { RefCell::new(None) };
    static ITEMS: RefCell<HashMap<&'static str, MenuItem>> = RefCell::new(HashMap::new());
    static READING: RefCell<Vec<(Control, muda::CheckMenuItem)>> = const { RefCell::new(Vec::new()) };
    static PAPER: RefCell<Vec<(PaperMode, muda::CheckMenuItem)>> = const { RefCell::new(Vec::new()) };
    static LAYOUT: RefCell<Vec<(Layout, muda::CheckMenuItem)>> = const { RefCell::new(Vec::new()) };
    static GROUPS: RefCell<Option<FormatMenus>> = const { RefCell::new(None) };
    static CHOICES: RefCell<Vec<(&'static str, muda::CheckMenuItem)>> = const { RefCell::new(Vec::new()) };
    /// The menu bar in use; AppKit only borrows it.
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
    inspector: [MenuItem; 2],
    current: usize,
}

/// Keep the first two commands stable. Additional controls belong only
/// to the open split and expand as soon as the reader turns on linking.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
struct SplitChoices {
    active: Option<SplitOrientation>,
    reading: bool,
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
            reading: state.reading_split(),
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
            if next.reading {
                self.menu.append(&self.swap)?;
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
        // Text Size already contains the zoom commands in Markdown.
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
        let id = event.id.as_ref();
        let name = id.split_once(':').map_or(id, |(name, _)| name);
        #[cfg(feature = "public-updates")]
        if name == "updates" {
            crate::post(crate::External::Updates(crate::app::updates::Event::Act));
            return;
        }
        let Some(action) = menu_action(name) else {
            return;
        };
        if let Some(handler) = &*HANDLER.lock().unwrap_or_else(|e| e.into_inner()) {
            handler(action);
        }
    }));
}

fn menu_action(id: &str) -> Option<Action> {
    if let Some(key) = id.strip_prefix("markup-tool-") {
        return shortcuts::NAMES
            .iter()
            .find_map(|&(a, n)| (key == n && matches!(a, Action::Tool(_))).then_some(a));
    }
    let formats = shortcuts::NAMES.iter().map(|(a, name)| (name, a));
    ACTIONS
        .iter()
        .map(|(name, a)| (name, a))
        .chain(formats.filter(|(_, a)| matches!(a, Action::Format(_))))
        .find(|(name, _)| **name == id)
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
    ("open-folder", Action::OpenFolder),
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
    ("revert-to", Action::RevertTo),
    ("move-to-trash", Action::MoveToTrash),
    ("export", Action::Export),
    (
        "export-flattened",
        Action::Page(PageAction::ExportFlattened),
    ),
    ("export-clean", Action::Page(PageAction::ExportClean)),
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
    ("larger-text", Action::ZoomIn),
    ("smaller-text", Action::ZoomOut),
    ("actual-size", Action::ActualSize),
    ("zoom-to-fit", Action::ZoomToFit),
    ("image-fit", Action::ZoomToFit),
    ("fit-width", Action::FitWidth),
    ("inspector", Action::Inspector),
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
    ("folder-always", Action::FolderBar(FolderMode::Always)),
    ("folder-auto", Action::FolderBar(FolderMode::AutoHide)),
    ("folder-off", Action::FolderBar(FolderMode::Off)),
    ("folder-bottom", Action::FolderEdge(FolderEdge::Bottom)),
    ("folder-top", Action::FolderEdge(FolderEdge::Top)),
    ("folder-left", Action::FolderEdge(FolderEdge::Left)),
    ("folder-right", Action::FolderEdge(FolderEdge::Right)),
    ("folder-sidebar", Action::FolderSidebar),
    ("folder-checkmarks", Action::FolderCheckmarks),
    ("folder-skip", Action::FolderSkip),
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
    ("link-scrolling", Action::LinkScrolling),
    ("scroll-slow", Action::Reading(SPEEDS[0])),
    ("scroll-normal", Action::Reading(SPEEDS[1])),
    ("scroll-fast", Action::Reading(SPEEDS[2])),
    ("equal-distance", Action::Reading(MODES[0])),
    ("match-page", Action::Reading(MODES[1])),
    ("lock-zoom", Action::Reading(Control::Zoom)),
    ("lock-horizontal", Action::Reading(Control::Horizontal)),
    ("lock-vertical", Action::Reading(Control::Vertical)),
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
        "margins-medium",
        Action::Layout(Layout::Margins(WidthMargins::Medium)),
    ),
    (
        "margins-wide",
        Action::Layout(Layout::Margins(WidthMargins::Wide)),
    ),
    (
        "margins-extra-wide",
        Action::Layout(Layout::Margins(WidthMargins::ExtraWide)),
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
    ("next-file", Action::NextFile),
    ("previous-file", Action::PreviousFile),
    ("bookmark", Action::ToggleBookmark),
    ("markup", Action::ShowMarkup),
    ("rotate-left", Action::RotateLeft),
    ("rotate-right", Action::RotateRight),
    ("crop", Action::Crop),
    ("recognize-text", Action::RecognizeText),
    ("adjust-color", Action::AdjustColor),
    ("sharpen", Action::Sharpen),
    ("tips", Action::Tips),
];

/// The key equivalent for `action`'s shortcut, when it has one a menu can
/// show.
fn accelerator(action: Action) -> Option<Accelerator> {
    native_accelerator(&shortcuts::binding(action)?)
}

fn native_accelerator(binding: &shortcuts::Binding) -> Option<Accelerator> {
    // AppKit resolves key equivalents before the focused field sees text.
    // This includes Shift+letter and all key-only tab aliases. Option also
    // composes text and moves by word, so route it through iced.
    let sideways = matches!(binding.named(), Some(Named::ArrowLeft | Named::ArrowRight));
    let in_text = binding.character().is_some() || sideways;
    if !binding.command() && !binding.control() && (!binding.alt() || in_text) {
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

mod build;
mod item;
mod state_sync;

pub use build::{PAGE_TOOLS, build, install};
use state_sync::set_close_whole_window_visible;
pub use state_sync::{
    FolderSwitches, MenuState, set_close_tab_label, set_document_edited, sync_menu_state,
};

#[cfg(test)]
#[path = "menu_macos/tests.rs"]
mod reading_bar_menu_tests;
#[cfg(test)]
mod shortcut_tests;

#[cfg(feature = "public-updates")]
pub fn update_item(title: &str, enabled: bool) {
    ITEMS.with_borrow(|items| {
        if let Some(item) = items.get("updates") {
            if item.text() != title {
                item.set_text(title);
            }
            if item.is_enabled() != enabled {
                item.set_enabled(enabled);
            }
        }
    });
}
