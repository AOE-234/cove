//! Cove's own right-click menus in a PDF window: what each one offers for
//! the spot clicked, and how it is drawn.
//!
//! Every menu here is drawn on the same Warm Cream / Dark menu surface as
//! the ⋯ menu and the Markdown, Photo and SVG right-click menus,
//! with a 15-point icon on every row and the live keyboard shortcut on the
//! right. Each menu opens with the few
//! things done with what was clicked, Copy beside Paste, then marking up
//! and adding a note or text, then finding out more; the rarer page and
//! document commands wait in two submenus named for what is in them. No
//! row ends in "…".

mod entries;
mod render;

pub(super) use entries::{
    annotation_entries, bookmark_entries, delete_entry, folder_entries, note_color_entry,
    note_entries, page_menu, page_note_entries, thumbnail_entries, toolbar_entries,
    without_ellipses,
};
pub(super) use render::{area, view};

#[cfg(test)]
use entries::{context_items, page_entries, word_entries};
use render::{INSET, need};

use crate::ui::reading::sharpen;
use iced::widget::{button, column, container, row, space, text};
use iced::{Center, Element, Fill};

use super::layout::{MAX_ZOOM, MIN_ZOOM};
use super::viewer::PdfViewer;
use crate::shortcuts::{self, Action};
use crate::ui::Icon;
use crate::ui::reading::{self as bar, document as doc};

type Message = super::window::Message;

use bar::context_menu::{
    self as context, MAX_WIDTH, MIN_WIDTH, look_up_label, measure, row_icon, row_need,
};
pub(super) use context::secondary;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Ask,
    Image(ImageAction),
    Copy,
    CopyArea,
    CropSelection,
    LookUp,
    SearchWeb,
    Highlight,
    Underline,
    Strikethrough,
    OpenLink,
    CopyLink,
    AddNote,
    AddText,
    Paste,
    Bookmark,
    RemoveBookmark,
    RotateLeft,
    RotateRight,
    RecognizeText,
    RerecognizeText,
    UseNativeText,
    ZoomIn,
    ZoomOut,
    ActualSize,
    ZoomFit,
    Back,
    Forward,
    Share,
    Print,
}

impl Command {
    fn label(self, text: &str) -> String {
        match self {
            Self::Ask => "Ask Assistant…".into(),
            Self::Image(action) => action.label(),
            Self::Copy | Self::CopyArea => crate::fl!("menu-copy"),
            Self::CropSelection => crate::fl!("menu-crop"),
            Self::LookUp => look_up_label(text),
            Self::SearchWeb => crate::fl!("pdf-search-web"),
            Self::Highlight => crate::fl!("markup-tool-highlight"),
            Self::Underline => crate::fl!("markup-style-underline"),
            Self::Strikethrough => crate::fl!("markup-style-strikethrough"),
            Self::AddNote => crate::fl!("pdf-context-add-note"),
            Self::AddText => crate::fl!("pdf-context-add-text"),
            Self::Paste => crate::fl!("menu-paste"),
            Self::Bookmark => crate::fl!("pdf-context-bookmark"),
            Self::RemoveBookmark => crate::fl!("pdf-context-remove-bookmark"),
            Self::RotateLeft => crate::fl!("menu-rotate-left"),
            Self::RotateRight => crate::fl!("menu-rotate-right"),
            Self::RecognizeText => crate::fl!("pdf-context-recognize-text"),
            Self::RerecognizeText => crate::fl!("pdf-context-rerecognize-text"),
            Self::UseNativeText => crate::fl!("pdf-context-own-text"),
            Self::ActualSize => crate::fl!("menu-actual-size"),
            // The PDF bar, ⋯ and Mac menu call it Fit Page.
            Self::ZoomFit => crate::fl!("reading-fit-page"),
            Self::Share => crate::fl!("pdf-context-share"),
            Self::Print => crate::fl!("menu-print"),
            Self::OpenLink => crate::fl!("pdf-open-link"),
            Self::CopyLink => crate::fl!("pdf-context-copy-link"),
            Self::ZoomIn => crate::fl!("menu-zoom-in"),
            Self::ZoomOut => crate::fl!("menu-zoom-out"),
            Self::Back => crate::fl!("menu-back"),
            Self::Forward => crate::fl!("menu-forward"),
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Ask => Icon::SmartToy,
            Self::Image(action) => action.icon(),
            Self::Copy | Self::CopyArea => Icon::ContentCopy,
            Self::CropSelection => Icon::Crop,
            Self::LookUp => Icon::AutoStories,
            Self::SearchWeb => Icon::Language,
            Self::Highlight => Icon::InkHighlighter,
            Self::Underline => Icon::FormatUnderlined,
            Self::Strikethrough => Icon::FormatStrikethrough,
            Self::OpenLink => Icon::OpenInNew,
            Self::CopyLink => Icon::Link,
            Self::AddNote => Icon::StickyNote,
            Self::AddText => Icon::TextFields,
            Self::Paste => Icon::ContentPaste,
            Self::Bookmark => Icon::BookmarkAdd,
            Self::RemoveBookmark => Icon::Bookmark,
            Self::RotateLeft => Icon::RotateLeft,
            Self::RotateRight => Icon::RotateRight,
            Self::RecognizeText => Icon::TextFormat,
            Self::RerecognizeText => Icon::Refresh,
            Self::UseNativeText => Icon::Draft,
            Self::ZoomIn => Icon::ZoomIn,
            Self::ZoomOut => Icon::ZoomOut,
            Self::ActualSize => Icon::OneToOne,
            Self::ZoomFit => Icon::FitPage,
            Self::Back => Icon::ArrowBack,
            Self::Forward => Icon::ArrowForward,
            Self::Share => Icon::Upload,
            Self::Print => Icon::Print,
        }
    }

    /// The live shortcut that does the same thing, when there is one.
    fn shortcut(self) -> Option<String> {
        let action = match self {
            Self::Copy | Self::CopyArea => Action::Copy,
            // Look Up is the system's own key, as the Markdown menu shows.
            Self::LookUp => return Some("⌃⌘D".to_owned()),
            Self::Paste => Action::Paste,
            Self::Bookmark | Self::RemoveBookmark => Action::ToggleBookmark,
            Self::RotateLeft => Action::RotateLeft,
            Self::RotateRight => Action::RotateRight,
            Self::RecognizeText => Action::RecognizeText,
            Self::CropSelection => Action::Crop,
            Self::ZoomIn => Action::ZoomIn,
            Self::ZoomOut => Action::ZoomOut,
            Self::ActualSize => Action::ActualSize,
            Self::ZoomFit => Action::ZoomToFit,
            Self::Back => Action::Back,
            Self::Forward => Action::Forward,
            Self::Print => Action::Print,
            _ => return None,
        };
        shortcuts::label(action)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entry {
    Item(Command, bool),
    /// Highlight, Underline and Strikethrough as three tiles on one strip.
    Markup,
    /// The clicked page's own commands, in a submenu named Page Tools with
    /// the page's name beside it.
    PageTools,
    /// Zoom, Back and Forward, Share and Print, in one submenu.
    View(ViewState),
    Divider,
}

/// Which of the view's commands can act now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ViewState {
    zoom_out: bool,
    zoom_in: bool,
    actual_size: bool,
    fit_page: bool,
    back: bool,
    forward: bool,
}

impl ViewState {
    fn of(viewer: &PdfViewer) -> Self {
        Self {
            zoom_out: viewer.layout.zoom > MIN_ZOOM,
            zoom_in: viewer.layout.zoom < MAX_ZOOM,
            actual_size: viewer.fit != super::layout::Fit::Zoom(1.),
            fit_page: viewer.fit != super::layout::Fit::Page,
            back: viewer.can_go_back(),
            forward: viewer.can_go_forward(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SelectedText {
    Empty,
    UnloadedPages,
    Ready,
}

/// What the right-click landed on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Clicked {
    text: SelectedText,
    link: bool,
    copy_link: bool,
    area: bool,
    view: ViewState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuPick {
    Page(Command),
    GoToNote,
    EditNote,
    CopyNote,
    DeleteNote,
    SetNoteColor(usize),
    CustomNoteColor,
    ApplyRedactions,
    CopyPages,
    PastePages,
    InsertBlank,
    InsertFile,
    ExportPages,
    DeletePages,
    DeleteBookmark,
    MoveNote(Option<u64>),
    RenameFolder,
    DeleteFolder,
    RenameBookmark,
    CustomizeToolbar,
}

impl MenuPick {
    fn icon(self) -> Icon {
        match self {
            Self::Page(command) => command.icon(),
            Self::GoToNote => Icon::ArrowRightAlt,
            Self::EditNote | Self::RenameFolder | Self::RenameBookmark => Icon::Edit,
            Self::CopyNote | Self::CopyPages => Icon::ContentCopy,
            Self::DeleteNote | Self::DeletePages | Self::DeleteBookmark | Self::DeleteFolder => {
                Icon::Delete
            }
            Self::SetNoteColor(_) => Icon::Circle,
            Self::CustomNoteColor => Icon::Add,
            Self::ApplyRedactions => Icon::CheckCircle,
            Self::PastePages => Icon::ContentPaste,
            Self::InsertBlank => Icon::NoteAdd,
            Self::InsertFile => Icon::FileOpen,
            Self::ExportPages => Icon::FileExport,
            Self::MoveNote(Some(_)) => Icon::FolderOpen,
            Self::MoveNote(None) => Icon::Remove,
            Self::CustomizeToolbar => Icon::Tune,
        }
    }

    fn shortcut(self) -> String {
        use super::window::PageAction;
        let action = match self {
            Self::Page(command) => return command.shortcut().unwrap_or_default(),
            Self::CopyPages => Action::Copy,
            Self::PastePages => Action::Paste,
            Self::InsertBlank => Action::InsertBlankPage,
            Self::InsertFile => Action::InsertPagesFromFile,
            Self::ExportPages => Action::Export,
            Self::DeletePages => Action::Page(PageAction::Delete),
            Self::CustomizeToolbar => Action::CustomizeToolbar,
            _ => return String::new(),
        };
        shortcuts::label(action).unwrap_or_default()
    }
}

/// One command of a paired row or a tile strip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Choice {
    pub id: MenuPick,
    pub label: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum MenuEntry {
    Item {
        id: MenuPick,
        label: String,
        enabled: bool,
    },
    Check {
        id: MenuPick,
        label: String,
        checked: bool,
    },
    /// A row that opens its choices in place of the menu, with a row back:
    /// its icon, its name, a quiet word on what it acts on (or nothing).
    Submenu {
        icon: Icon,
        label: String,
        hint: String,
        items: Vec<MenuEntry>,
    },
    /// Commands drawn as tiles, an icon above each name, on one strip.
    Tiles(Vec<Choice>),
    /// The six note colors as swatches, with Custom… after them; `current`
    /// is the note's own.
    Colors {
        current: Option<usize>,
    },
    Divider,
}

impl MenuEntry {
    pub(super) fn check(id: MenuPick, label: String, checked: bool) -> Self {
        Self::Check { id, label, checked }
    }

    pub(super) fn item(id: MenuPick, label: String) -> Self {
        Self::Item {
            id,
            label,
            enabled: true,
        }
    }

    /// Every command the entry offers, its submenu's included.
    pub(super) fn picks(&self) -> Vec<MenuPick> {
        match self {
            Self::Item {
                id, enabled: true, ..
            }
            | Self::Check { id, .. } => vec![*id],
            Self::Item { .. } | Self::Divider => Vec::new(),
            Self::Submenu { items, .. } => items.iter().flat_map(Self::picks).collect(),
            Self::Tiles(tiles) => tiles.iter().filter(|c| c.enabled).map(|c| c.id).collect(),
            Self::Colors { .. } => (0..super::window::markup_ui::palette::NOTES.len())
                .map(MenuPick::SetNoteColor)
                .chain([MenuPick::CustomNoteColor])
                .collect(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageAction {
    CopyImage,
    /// Sharpen it if it is not yet, and open the panel with the choices.
    Sharpen,
    Restore,
    Clear,
    Save,
}

impl ImageAction {
    pub(super) fn label(self) -> String {
        match self {
            Self::CopyImage => crate::fl!("reading-copy-image"),
            Self::Sharpen => crate::fl!("context-sharpen"),
            Self::Restore => crate::fl!("context-sharpen-restore"),
            Self::Clear => crate::fl!("context-sharpen-clear"),
            Self::Save => crate::fl!("context-sharpen-save"),
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::CopyImage => Icon::ContentCopy,
            Self::Sharpen => sharpen::ICON,
            Self::Restore => Icon::History,
            Self::Clear => Icon::ResetAll,
            Self::Save => Icon::FileExport,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct ImageMenu {
    /// A picture. Diagrams drawn with lines are sharp already.
    pub picture: bool,
    pub sharpened: bool,
    /// Other pictures in this document are sharpened too.
    pub multiple: bool,
}
impl ImageMenu {
    fn items(self) -> Vec<Entry> {
        use ImageAction::*;
        let mut actions = vec![CopyImage];
        if self.picture {
            actions.push(Sharpen);
        }
        if self.sharpened {
            actions.push(Restore);
            if self.multiple {
                actions.push(Clear);
            }
            actions.push(Save);
        }
        actions
            .into_iter()
            .map(|a| Entry::Item(Command::Image(a), true))
            .collect()
    }

    /// The menu over the second pane of a split, in the page menu's order:
    /// the selected words' commands, the figure's and Ask act there.
    pub(super) fn split_entries(
        image: Option<Self>,
        ask: Option<String>,
        text: &str,
    ) -> Vec<MenuEntry> {
        let item = |command: Command| MenuEntry::item(MenuPick::Page(command), command.label(text));
        let words = |command| (!text.trim().is_empty()).then(|| item(command));
        let figure = image.map_or_else(Vec::new, Self::items);
        context::grouped(
            vec![
                context::lookup_search_ask_group(
                    words(Command::LookUp),
                    None,
                    words(Command::SearchWeb),
                    ask.map(|label| MenuEntry::item(MenuPick::Page(Command::Ask), label)),
                ),
                (figure.into_iter())
                    .filter_map(|entry| match entry {
                        Entry::Item(command, _) => Some(item(command)),
                        _ => None,
                    })
                    .collect(),
                words(Command::Copy).into_iter().collect(),
            ],
            || MenuEntry::Divider,
        )
    }
}

pub(super) struct PageMenuActions {
    /// The clicked page's label, as the page box shows it.
    pub page: String,
    pub ask: Option<String>,
    pub image: Option<ImageMenu>,
    pub paste: bool,
    pub bookmarked: bool,
    pub image_mode: bool,
    pub ocr_active: bool,
    pub has_native_text: bool,
    pub share: bool,
    pub print: bool,
}

pub(super) fn note_edit_label(kind: &prev_pdf::annotation::Kind) -> Option<String> {
    use prev_pdf::annotation::Kind;
    match kind {
        Kind::Note => Some(crate::fl!("reading-edit-note")),
        Kind::FreeText => Some(crate::fl!("reading-edit-text")),
        _ => None,
    }
}

/// The menu's width: wide enough for its longest row and its tiles, its
/// submenus' rows included so a submenu opens at the menu's own width,
/// within [`MIN_WIDTH`] and [`MAX_WIDTH`].
pub(super) fn width(entries: &[MenuEntry]) -> f32 {
    (need(entries) + 2. * INSET).clamp(MIN_WIDTH, MAX_WIDTH)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod sidebar_tests;
