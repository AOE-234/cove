//! Cove's own right-click menus in a PDF window: what each one offers for
//! the spot clicked, and how it is drawn.
//!
//! Every menu here is drawn on the same Warm Cream / Dark menu surface as
//! the ⋯ menu and the Markdown, Photo and SVG right-click menus (wish #281),
//! with a 15-point icon on every row, the live keyboard shortcut on the
//! right, short related commands paired on one row, and only the commands
//! that act on what was clicked: a selection or a word gets its own short
//! menu instead of the whole page's.

use iced::widget::{button, column, container, row, space, text};
use iced::{Center, Element, Fill};

use super::layout::{MAX_ZOOM, MIN_ZOOM};
use super::viewer::PdfViewer;
use crate::shortcuts::{self, Action};
use crate::ui::Icon;
use crate::ui::reading::{self as bar, document as doc};

type Message = super::window::Message;

/// The top layer over a PDF's page editors receives secondary presses before
/// the text input interprets Control-click as a primary caret movement.
pub(super) struct EditorMenu<'a> {
    pub viewer: &'a PdfViewer,
    pub modifiers: iced::keyboard::Modifiers,
}

impl iced::widget::canvas::Program<super::window::Message> for EditorMenu<'_> {
    type State = Option<iced::keyboard::Modifiers>;

    fn update(
        &self,
        modifiers: &mut Self::State,
        event: &iced::Event,
        bounds: iced::Rectangle,
        cursor: iced::mouse::Cursor,
    ) -> Option<iced::widget::canvas::Action<super::window::Message>> {
        use iced::widget::canvas::Action;
        use iced::{Event, keyboard, mouse};
        if let Event::Keyboard(keyboard::Event::ModifiersChanged(new)) = event {
            *modifiers = Some(*new);
        }
        let Event::Mouse(mouse::Event::ButtonPressed(button)) = event else {
            return None;
        };
        if !secondary(*button, modifiers.unwrap_or(self.modifiers)) {
            return None;
        }
        let at = cursor.position_in(bounds)?;
        let x = at.x + self.viewer.view.x;
        let y = at.y + self.viewer.view.y;
        Some(if self.viewer.layout.hit(x, y).is_some() {
            Action::publish(super::window::Message::ContextMenu { x, y }).and_capture()
        } else {
            Action::capture()
        })
    }

    fn draw(
        &self,
        _: &Self::State,
        _: &iced::Renderer,
        _: &iced::Theme,
        _: iced::Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<iced::widget::canvas::Geometry> {
        Vec::new()
    }
}

pub(super) fn secondary(button: iced::mouse::Button, modifiers: iced::keyboard::Modifiers) -> bool {
    button == iced::mouse::Button::Right
        || (button == iced::mouse::Button::Left && modifiers.control())
}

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
            Self::Image(action) => action.label().into(),
            Self::Copy | Self::CopyArea => crate::fl!("menu-copy"),
            Self::CropSelection => crate::fl!("pdf-context-crop-selection"),
            Self::LookUp => crate::fl!("pdf-look-up", text = fit_excerpt(text)),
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
            Self::RecognizeText => "Recognize Text on This Page".to_owned(),
            Self::RerecognizeText => "Re-recognize Text on This Page".to_owned(),
            Self::UseNativeText => "Use the PDF’s Own Text".to_owned(),
            Self::ActualSize => crate::fl!("menu-actual-size"),
            Self::ZoomFit => crate::fl!("menu-zoom-to-fit"),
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

fn excerpt(text: &str) -> String {
    let mut chars = text
        .split_whitespace()
        .flat_map(|word| word.chars().chain([' ']));
    let mut preview: String = chars.by_ref().take(40).collect();
    preview.truncate(preview.trim_end().len());
    if chars.any(|c| c != ' ') {
        preview.push('…');
    }
    preview
}

/// The most of the selection Look Up quotes: its row keeps its icon, the
/// quoted words and ⌃⌘D on one line of the menu.
const LOOK_UP_ROOM: f32 = 96.;

/// The selection's opening words, shortened at a word or character with an
/// ellipsis to fit [`LOOK_UP_ROOM`].
fn fit_excerpt(text: &str) -> String {
    let full = excerpt(text);
    let font = crate::ui::font::TEXT;
    if doc::measure(&full, 12., font) <= LOOK_UP_ROOM {
        return full;
    }
    let chars: Vec<char> = full.trim_end_matches('…').chars().collect();
    let mut keep = chars.len();
    while keep > 1 {
        keep -= 1;
        let mut shown: String = chars[..keep].iter().collect();
        shown.truncate(shown.trim_end().len());
        shown.push('…');
        if doc::measure(&shown, 12., font) <= LOOK_UP_ROOM {
            return shown;
        }
    }
    full
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entry {
    Item(Command, bool),
    /// Two short related commands side by side on one row, as Undo and
    /// Redo share one in ⋯.
    Pair((Command, bool), (Command, bool)),
    /// Highlight, Underline and Strikethrough as three tiles on one strip.
    Markup,
    Divider,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SelectedText {
    Empty,
    UnloadedPages,
    Ready,
}

/// What the right-click is on, from the most focused menu to the page's.
fn entries(
    text: SelectedText,
    link: bool,
    copy_link: bool,
    area: bool,
    zoom: f32,
    back: bool,
    forward: bool,
) -> Vec<Entry> {
    use Command::*;
    use Entry::*;
    let mut entries = Vec::new();
    if area {
        entries.extend([Item(CopyArea, true), Item(CropSelection, true)]);
    } else if text == SelectedText::Ready {
        entries.extend([
            Item(Copy, true),
            Item(LookUp, true),
            Item(SearchWeb, true),
            Divider,
            Markup,
        ]);
    } else if text == SelectedText::UnloadedPages {
        entries.push(Item(Copy, true));
    }
    if link {
        if !entries.is_empty() {
            entries.push(Divider);
        }
        entries.push(Item(OpenLink, true));
        if copy_link {
            entries.push(Item(CopyLink, true));
        }
    }
    // A selection or an area is what the right-click is for: its menu
    // stays short, and the page's commands wait for a click beside it.
    if area || text != SelectedText::Empty {
        return entries;
    }
    if !entries.is_empty() {
        entries.push(Divider);
    }
    entries.extend([
        Pair((ZoomOut, zoom > MIN_ZOOM), (ZoomIn, zoom < MAX_ZOOM)),
        Pair((ActualSize, true), (ZoomFit, true)),
        Pair((Back, back), (Forward, forward)),
    ]);
    entries
}

fn page_entries(viewer: &PdfViewer, link: bool, copy_link: bool) -> (String, Vec<Entry>) {
    // Over a note or form field being edited, the menu leaves out what
    // acts on the page's selection, which is not the editor's.
    let editing = viewer.edit.text.is_some() || viewer.edit.field.is_some();
    let area = !editing && viewer.edit.area.is_some();
    // Copy fetches missing pages. Look Up and Highlight need the complete selection.
    let missing = !editing
        && !area
        && viewer.selection.is_some_and(|s| {
            let (a, b) = (s.anchor.0, s.focus.0);
            (a.min(b)..=a.max(b)).any(|page| !viewer.texts.contains_key(&page))
        });
    let text = if missing || editing || area {
        None
    } else {
        viewer.selected_text()
    }
    .unwrap_or_default();
    let selection = if missing {
        SelectedText::UnloadedPages
    } else if text.trim().is_empty() {
        SelectedText::Empty
    } else {
        SelectedText::Ready
    };
    let entries = entries(
        selection,
        link,
        copy_link,
        area,
        viewer.layout.zoom,
        viewer.can_go_back(),
        viewer.can_go_forward(),
    );
    (text, entries)
}

/// Focused word-only context menu shown when right-clicking a single word on
/// a PDF page: highlights that word and offers only actions for that word.
fn word_entries(viewer: &PdfViewer, link: bool, copy_link: bool) -> (String, Vec<Entry>) {
    let text = viewer.selected_text().unwrap_or_default();
    if text.trim().is_empty() {
        return page_entries(viewer, link, copy_link);
    }
    let entries = entries(SelectedText::Ready, link, copy_link, false, 1., false, false);
    (text, entries)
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
    /// A row that opens its choices in place of the menu, with a row back.
    Submenu {
        label: String,
        items: Vec<MenuEntry>,
    },
    /// Two short related commands on one row.
    Pair(Choice, Choice),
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
            Self::Item { id, enabled: true, .. } | Self::Check { id, .. } => vec![*id],
            Self::Item { .. } | Self::Divider => Vec::new(),
            Self::Submenu { items, .. } => items.iter().flat_map(Self::picks).collect(),
            Self::Pair(a, b) => [a, b]
                .into_iter()
                .filter(|c| c.enabled)
                .map(|c| c.id)
                .collect(),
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
    Sharpen,
    More,
    Restore,
    Clear,
    Save,
}

impl ImageAction {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::CopyImage => "Copy Image",
            Self::Sharpen => "Sharpen Image",
            Self::More => "Sharpen More",
            Self::Restore => "Restore Original Image",
            Self::Clear => "Clear All Sharpened Images",
            Self::Save => "Save Enhanced Copy…",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::CopyImage => Icon::ContentCopy,
            Self::Sharpen | Self::More => Icon::Tune,
            Self::Restore => Icon::History,
            Self::Clear => Icon::ResetAll,
            Self::Save => Icon::FileExport,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct ImageMenu {
    pub copy_only: bool,
    pub strength: Option<prev_pdf::sharpen::Strength>,
    pub multiple: bool,
}
impl ImageMenu {
    fn items(self) -> Vec<Entry> {
        use ImageAction::*;
        let mut actions = vec![CopyImage];
        match self.strength {
            _ if self.copy_only => {}
            None => actions.push(Sharpen),
            Some(strength) => {
                if strength == prev_pdf::sharpen::Strength::Normal {
                    actions.push(More);
                }
                actions.push(Restore);
                if self.multiple {
                    actions.push(Clear);
                }
                actions.push(Save);
            }
        }
        actions
            .into_iter()
            .map(|a| Entry::Item(Command::Image(a), true))
            .collect()
    }

    /// The menu over the second pane of a split: the figure's commands and
    /// Ask, which are all that act there.
    pub(super) fn split_entries(image: Option<Self>, ask: Option<String>) -> Vec<MenuEntry> {
        let mut entries = Vec::new();
        if let Some(image) = image {
            for entry in image.items() {
                if let Entry::Item(command, _) = entry {
                    entries.push(MenuEntry::item(MenuPick::Page(command), command.label("")));
                }
            }
        }
        if let Some(label) = ask {
            if !entries.is_empty() {
                entries.push(MenuEntry::Divider);
            }
            entries.push(MenuEntry::item(MenuPick::Page(Command::Ask), label));
        }
        entries
    }
}

pub(super) struct PageMenuActions {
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

impl PageMenuActions {
    /// The page's own commands, for a right-click on the page itself: what
    /// to add there, then the page, then the view, then sending it on.
    fn insert(&self, entries: &mut Vec<Entry>) {
        use Command::*;
        use Entry::*;
        let at = entries
            .iter()
            .position(|entry| matches!(entry, Pair((ZoomOut, _), _)))
            .unwrap_or(entries.len());
        if at == entries.len() {
            // A selection's menu has no page commands.
            return;
        }
        if !self.image_mode {
            let mut page_items = vec![
                Pair((AddNote, true), (AddText, true)),
                Item(Paste, self.paste),
                Divider,
                Pair((RotateLeft, true), (RotateRight, true)),
                Item(
                    if self.bookmarked {
                        RemoveBookmark
                    } else {
                        Bookmark
                    },
                    true,
                ),
            ];
            if self.ocr_active {
                if self.has_native_text {
                    page_items.push(Item(UseNativeText, true));
                }
                page_items.push(Item(RerecognizeText, true));
            } else {
                page_items.push(Item(RecognizeText, true));
            }
            page_items.push(Divider);
            entries.splice(at..at, page_items);
        }
        entries.extend([Divider, Pair((Share, self.share), (Print, self.print))]);
    }
}

pub(super) fn delete_entry(kind: &prev_pdf::annotation::Kind) -> MenuEntry {
    MenuEntry::item(
        MenuPick::DeleteNote,
        super::window::markup_ui::note_delete_label(kind),
    )
}

/// The note's color, chosen from swatches in the menu itself.
pub(super) fn note_color_entry(current: Option<prev_pdf::annotation::Rgb>) -> MenuEntry {
    MenuEntry::Colors {
        current: current.and_then(super::window::markup_ui::palette::note_index),
    }
}

pub(super) fn page_note_entries(
    annotation: &prev_pdf::annotation::Annotation,
    can_copy: bool,
) -> Vec<MenuEntry> {
    let mut entries = vec![MenuEntry::item(MenuPick::EditNote, crate::fl!("notes-edit"))];
    if can_copy {
        entries.push(MenuEntry::item(
            MenuPick::CopyNote,
            crate::fl!("notes-copy"),
        ));
    }
    entries.extend([
        MenuEntry::Divider,
        note_color_entry(annotation.style.color),
        MenuEntry::Divider,
        MenuEntry::item(MenuPick::DeleteNote, crate::fl!("notes-delete-note")),
    ]);
    entries
}

pub(super) fn annotation_entries(kind: &prev_pdf::annotation::Kind) -> Vec<MenuEntry> {
    let mut entries = Vec::new();
    if let Some(label) = note_edit_label(kind) {
        entries.extend([
            MenuEntry::item(MenuPick::EditNote, label),
            MenuEntry::Divider,
        ]);
    } else if *kind == prev_pdf::annotation::Kind::Redact {
        entries.extend([
            MenuEntry::item(
                MenuPick::ApplyRedactions,
                crate::fl!("pages-apply-redactions"),
            ),
            MenuEntry::Divider,
        ]);
    }
    entries.push(delete_entry(kind));
    entries
}

pub(super) fn thumbnail_entries(
    bookmarked: bool,
    count: usize,
    can_delete: bool,
    paste_pages: Option<usize>,
) -> Vec<MenuEntry> {
    let rotate = |command: Command| Choice {
        id: MenuPick::Page(command),
        label: command.label(""),
        enabled: true,
    };
    let mut items = vec![
        MenuEntry::Pair(rotate(Command::RotateLeft), rotate(Command::RotateRight)),
        MenuEntry::item(
            MenuPick::Page(Command::Bookmark),
            if bookmarked {
                Command::RemoveBookmark
            } else {
                Command::Bookmark
            }
            .label(""),
        ),
        MenuEntry::Divider,
        MenuEntry::item(MenuPick::CopyPages, crate::fl!("pages-copy", count = count)),
    ];
    if let Some(paste_count) = paste_pages {
        items.push(MenuEntry::item(
            MenuPick::PastePages,
            crate::fl!("pages-paste", count = paste_count),
        ));
    }
    items.extend([
        MenuEntry::item(MenuPick::InsertBlank, crate::fl!("pages-insert-blank")),
        MenuEntry::item(MenuPick::InsertFile, crate::fl!("pages-insert-file")),
        MenuEntry::item(MenuPick::ExportPages, crate::fl!("menu-export")),
        MenuEntry::Divider,
        MenuEntry::Item {
            id: MenuPick::DeletePages,
            label: crate::fl!("pdf-context-delete-pages", count = count),
            enabled: can_delete,
        },
    ]);
    items
}

fn context_items(mut entries: Vec<Entry>, text: &str, actions: &PageMenuActions) -> Vec<MenuEntry> {
    let focused = !entries.iter().any(|e| matches!(e, Entry::Pair((Command::ZoomOut, _), _)));
    if actions.ask.is_some() {
        // Ask closes a selection's short menu, in a group of its own, and
        // follows the figure's commands over a figure.
        if focused {
            if !entries.is_empty() {
                entries.push(Entry::Divider);
            }
            entries.push(Entry::Item(Command::Ask, true));
        } else {
            entries.splice(0..0, [Entry::Item(Command::Ask, true), Entry::Divider]);
        }
    }
    if let Some(image) = actions.image {
        let mut figure = image.items();
        if !entries.is_empty() && !matches!(entries.first(), Some(Entry::Item(Command::Ask, _))) {
            figure.push(Entry::Divider);
        }
        entries.splice(0..0, figure);
    }
    let label = |command: Command| {
        if command == Command::Ask {
            actions.ask.clone().unwrap_or_default()
        } else {
            command.label(text)
        }
    };
    let choice = |(command, enabled): (Command, bool)| Choice {
        id: MenuPick::Page(command),
        label: label(command),
        enabled,
    };
    // One divider between groups, never at an end or two together.
    entries.dedup_by(|b, a| *a == Entry::Divider && *b == Entry::Divider);
    while entries.first() == Some(&Entry::Divider) {
        entries.remove(0);
    }
    while entries.last() == Some(&Entry::Divider) {
        entries.pop();
    }
    entries
        .into_iter()
        .map(|entry| match entry {
            Entry::Divider => MenuEntry::Divider,
            Entry::Item(command, enabled) => MenuEntry::Item {
                id: MenuPick::Page(command),
                label: label(command),
                enabled,
            },
            Entry::Pair(a, b) => MenuEntry::Pair(choice(a), choice(b)),
            Entry::Markup => MenuEntry::Tiles(
                [Command::Highlight, Command::Underline, Command::Strikethrough]
                    .map(|c| choice((c, true)))
                    .into(),
            ),
        })
        .collect()
}

/// The page, selection or focused-word menu for a right-click, and the
/// selected text Look Up would show.
pub(super) fn page_menu(
    viewer: &PdfViewer,
    link: bool,
    copy_link: bool,
    actions: &PageMenuActions,
    word_only: bool,
) -> (String, Vec<MenuEntry>) {
    let (text, entries) = if word_only {
        word_entries(viewer, link, copy_link)
    } else {
        let (text, mut entries) = page_entries(viewer, link, copy_link);
        actions.insert(&mut entries);
        (text, entries)
    };
    let entries = context_items(entries, &text, actions);
    (text, entries)
}

pub(super) fn note_entries(
    label: &str,
    kind: &prev_pdf::annotation::Kind,
    can_copy: bool,
) -> Vec<MenuEntry> {
    let mut items = vec![MenuEntry::item(
        MenuPick::GoToNote,
        crate::fl!("reading-go-to-note-page", page = label),
    )];
    if let Some(label) = note_edit_label(kind) {
        items.push(MenuEntry::item(MenuPick::EditNote, label));
    }
    if can_copy {
        items.push(MenuEntry::item(MenuPick::CopyNote, crate::fl!("menu-copy")));
    }
    items
}

pub(super) fn note_edit_label(kind: &prev_pdf::annotation::Kind) -> Option<String> {
    use prev_pdf::annotation::Kind;
    match kind {
        Kind::Note => Some(crate::fl!("reading-edit-note")),
        Kind::FreeText => Some(crate::fl!("reading-edit-text")),
        _ => None,
    }
}

pub(super) fn bookmark_entries() -> [MenuEntry; 2] {
    [
        MenuEntry::item(
            MenuPick::RenameBookmark,
            crate::fl!("reading-rename-bookmark"),
        ),
        MenuEntry::item(
            MenuPick::DeleteBookmark,
            crate::fl!("reading-delete-bookmark"),
        ),
    ]
}

pub(super) fn folder_entries() -> [MenuEntry; 2] {
    [
        MenuEntry::item(MenuPick::RenameFolder, crate::fl!("notes-folder-rename")),
        MenuEntry::item(
            MenuPick::DeleteFolder,
            crate::fl!("notes-folder-delete-action"),
        ),
    ]
}

pub(super) fn toolbar_entries() -> [MenuEntry; 1] {
    [MenuEntry::item(
        MenuPick::CustomizeToolbar,
        crate::fl!("toolbar-customize"),
    )]
}

// ---------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------

/// The narrowest and widest a right-click menu is drawn, in points.
pub(super) const MIN_WIDTH: f32 = 200.;
pub(super) const MAX_WIDTH: f32 = 272.;
/// The menu surface's inset around its rows, as in ⋯.
const INSET: f32 = 9.;
/// A row's sides, icon and the gaps between icon, name and shortcut.
const ROW_CHROME: f32 = 50.;
/// The least room between a name and its shortcut.
const HINT_GAP: f32 = 14.;
const PAIR_GAP: f32 = 2.;
const TILE_HEIGHT: f32 = 44.;
const SWATCH: f32 = 18.;
const SWATCH_CELL: f32 = 26.;

fn measure(label: &str, size: f32) -> f32 {
    doc::measure(label, size, crate::ui::font::TEXT)
}

/// Room a row needs for its name, and for its shortcut when it shows one.
fn row_need(label: &str, hint: &str) -> f32 {
    ROW_CHROME
        + measure(label, 12.)
        + if hint.is_empty() {
            0.
        } else {
            HINT_GAP + measure(hint, bar::MENU_SHORTCUT_SIZE)
        }
}

/// How a paired row fits the menu's inner width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum PairFit {
    /// Both names and shortcuts; the first cell is this wide.
    Shortcuts(f32),
    /// Both names without shortcuts; the first cell is this wide.
    Names(f32),
    /// One under the other, as two full rows.
    Stacked,
}

fn pair_fit(a: &Choice, b: &Choice, inner: f32) -> PairFit {
    let half = (inner - PAIR_GAP) / 2.;
    let split = |left: f32, right: f32| half.max(left).min(inner - PAIR_GAP - right);
    let (ha, hb) = (a.id.shortcut(), b.id.shortcut());
    let (la, lb) = (row_need(&a.label, &ha), row_need(&b.label, &hb));
    if la + lb + PAIR_GAP <= inner {
        return PairFit::Shortcuts(split(la, lb));
    }
    let (na, nb) = (row_need(&a.label, ""), row_need(&b.label, ""));
    if na + nb + PAIR_GAP <= inner {
        PairFit::Names(split(na, nb))
    } else {
        PairFit::Stacked
    }
}

/// Whether tiles fit their names in `inner` points, one beside another.
fn tiles_fit(tiles: &[Choice], inner: f32) -> bool {
    let n = tiles.len().max(1) as f32;
    let tile = (inner - 4. - PAIR_GAP * (n - 1.)) / n;
    tiles
        .iter()
        .all(|c| measure(&c.label, bar::MENU_SHORTCUT_SIZE) + 8. <= tile)
}

/// The menu's width: wide enough for its longest row, its paired rows'
/// names and its tiles, within [`MIN_WIDTH`] and [`MAX_WIDTH`].
pub(super) fn width(entries: &[MenuEntry]) -> f32 {
    let need = entries
        .iter()
        .map(|entry| match entry {
            MenuEntry::Item { id, label, .. } => row_need(label, &id.shortcut()),
            MenuEntry::Check { label, .. } => row_need(label, "✓"),
            MenuEntry::Submenu { label, .. } => row_need(label, "›"),
            MenuEntry::Pair(a, b) => {
                row_need(&a.label, "") + row_need(&b.label, "") + PAIR_GAP
            }
            MenuEntry::Tiles(tiles) => {
                let widest = tiles
                    .iter()
                    .map(|c| measure(&c.label, bar::MENU_SHORTCUT_SIZE))
                    .fold(0., f32::max);
                (widest + 8.) * tiles.len() as f32
                    + PAIR_GAP * (tiles.len().saturating_sub(1)) as f32
                    + 4.
            }
            MenuEntry::Colors { .. } => {
                SWATCH_CELL * (super::window::markup_ui::palette::NOTES.len() + 1) as f32 + 12.
            }
            MenuEntry::Divider => 0.,
        })
        .fold(0., f32::max);
    (need + 2. * INSET).clamp(MIN_WIDTH, MAX_WIDTH)
}

/// A 15-point row icon, the Assistant's drawn as the bars draw it.
fn row_icon<'a>(icon: Icon) -> Element<'a, Message> {
    let glyph: Element<'a, Message> = if icon == Icon::SmartToy {
        bar::sf_symbol(
            doc::ASSISTANT_SYMBOL,
            icon,
            13.,
            15,
            false,
            bar::SymbolTint::Ink,
        )
    } else {
        crate::ui::icon(icon, 15.).into()
    };
    container(glyph).width(15).center_x(15).into()
}

fn row_button<'a>(
    icon: Icon,
    label: String,
    trailing: Element<'a, Message>,
    message: Option<Message>,
) -> Element<'a, Message> {
    button(
        row![
            row_icon(icon),
            text(label).size(12).wrapping(text::Wrapping::None),
            space().width(Fill),
            trailing,
        ]
        .spacing(7)
        .height(Fill)
        .align_y(Center),
    )
    .height(26)
    .width(Fill)
    .padding([0, 7])
    .on_press_maybe(message)
    .style(|t, status| bar::menu_row_style(t, status, false))
    .into()
}

fn hint<'a>(shortcut: String, enabled: bool) -> Element<'a, Message> {
    text(shortcut)
        .size(bar::MENU_SHORTCUT_SIZE)
        .wrapping(text::Wrapping::None)
        .style(move |t| text::Style {
            color: Some(doc::row_hint(t, enabled)),
        })
        .into()
}

fn item<'a>(id: MenuPick, label: &str, enabled: bool, shortcut: bool) -> Element<'a, Message> {
    let keys = if shortcut { id.shortcut() } else { String::new() };
    row_button(
        id.icon(),
        label.to_owned(),
        hint(keys, enabled),
        enabled.then_some(Message::ContextPick(id)),
    )
}

fn pair<'a>(a: &Choice, b: &Choice, inner: f32) -> Element<'a, Message> {
    match pair_fit(a, b, inner) {
        PairFit::Stacked => column![
            item(a.id, &a.label, a.enabled, true),
            item(b.id, &b.label, b.enabled, true),
        ]
        .into(),
        PairFit::Shortcuts(first) | PairFit::Names(first) => {
            let shortcuts = matches!(pair_fit(a, b, inner), PairFit::Shortcuts(_));
            row![
                container(item(a.id, &a.label, a.enabled, shortcuts)).width(first),
                item(b.id, &b.label, b.enabled, shortcuts),
            ]
            .spacing(PAIR_GAP)
            .into()
        }
    }
}

fn tiles<'a>(choices: &[Choice], inner: f32) -> Element<'a, Message> {
    if !tiles_fit(choices, inner) {
        return column(choices.iter().map(|c| item(c.id, &c.label, c.enabled, true))).into();
    }
    let strip = row(choices.iter().map(|c| {
        let enabled = c.enabled;
        button(
            column![
                row_icon(c.id.icon()),
                text(c.label.clone())
                    .size(bar::MENU_SHORTCUT_SIZE)
                    .wrapping(text::Wrapping::None),
            ]
            .spacing(3)
            .align_x(Center),
        )
        .width(Fill)
        .height(TILE_HEIGHT)
        .padding([6, 2])
        .on_press_maybe(enabled.then_some(Message::ContextPick(c.id)))
        .style(|t, status| bar::menu_row_style(t, status, false))
        .into()
    }))
    .spacing(PAIR_GAP);
    container(strip)
        .padding(2)
        .style(|t| {
            iced::widget::container::Style::default()
                .background(bar::field(t))
                .border(iced::border::rounded(9))
        })
        .into()
}

fn colors<'a>(
    current: Option<usize>,
    swatch: &dyn Fn(usize) -> prev_pdf::annotation::Rgb,
) -> Element<'a, Message> {
    use super::window::markup_ui::palette;
    let mut swatches = row![].spacing(2).align_y(Center);
    for (index, &(_, name)) in palette::NOTES.iter().enumerate() {
        swatches = swatches.push(palette::dot(
            swatch(index),
            current == Some(index),
            SWATCH,
            SWATCH_CELL,
            1.5,
            Message::ContextPick(MenuPick::SetNoteColor(index)),
            name.to_owned(),
        ));
    }
    let custom = button(container(crate::ui::icon(Icon::Add, 15.)).center(SWATCH_CELL))
        .width(SWATCH_CELL)
        .height(SWATCH_CELL)
        .padding(0)
        .on_press(Message::ContextPick(MenuPick::CustomNoteColor))
        .style(|t, status| bar::choice_style(t, status, false));
    let custom = bar::hover(custom, crate::fl!("color-picker-custom"));
    column![
        doc::menu_label(crate::fl!("notes-change-color")),
        container(swatches.push(custom)).padding([1, 3]),
    ]
    .spacing(3)
    .padding(iced::Padding::default().left(5).top(3).bottom(2))
    .into()
}

fn check<'a>(id: MenuPick, label: &str, checked: bool) -> Element<'a, Message> {
    let mark: Element<'a, Message> = if checked {
        crate::ui::icon(Icon::Check, 15.)
            .style(|t| text::Style {
                color: Some(bar::accent(t)),
            })
            .into()
    } else {
        space().width(15).into()
    };
    row_button(id.icon(), label.to_owned(), mark, Some(Message::ContextPick(id)))
}

fn entry<'a>(
    index: usize,
    entry: &MenuEntry,
    inner: f32,
    swatch: &dyn Fn(usize) -> prev_pdf::annotation::Rgb,
) -> Element<'a, Message> {
    match entry {
        MenuEntry::Item { id, label, enabled } => item(*id, label, *enabled, true),
        MenuEntry::Check { id, label, checked } => check(*id, label, *checked),
        MenuEntry::Submenu { label, .. } => row_button(
            Icon::FolderOpen,
            label.clone(),
            crate::ui::icon(Icon::ChevronRight, 15.)
                .style(|t| text::Style {
                    color: Some(doc::menu_hint(t)),
                })
                .into(),
            Some(Message::ContextDrill(Some(index))),
        ),
        MenuEntry::Pair(a, b) => pair(a, b, inner),
        MenuEntry::Tiles(choices) => tiles(choices, inner),
        MenuEntry::Colors { current } => colors(*current, swatch),
        MenuEntry::Divider => doc::divider(),
    }
}

/// The menu for `entries`, or for the submenu at `drill` with a row back
/// to the rest. `swatch` gives each note color as the user has set it.
pub(super) fn view<'a>(
    entries: &[MenuEntry],
    drill: Option<usize>,
    swatch: &dyn Fn(usize) -> prev_pdf::annotation::Rgb,
) -> Element<'a, Message> {
    let width = width(entries);
    let inner = width - 2. * INSET;
    let mut rows = column![];
    match drill.and_then(|index| entries.get(index)) {
        Some(MenuEntry::Submenu { label, items }) => {
            rows = rows
                .push(row_button(
                    Icon::ChevronLeft,
                    label.clone(),
                    space().into(),
                    Some(Message::ContextDrill(None)),
                ))
                .push(doc::divider());
            for (index, sub) in items.iter().enumerate() {
                rows = rows.push(entry(index, sub, inner, swatch));
            }
        }
        _ => {
            for (index, top) in entries.iter().enumerate() {
                rows = rows.push(entry(index, top, inner, swatch));
            }
        }
    }
    doc::menu_padded(rows, width, INSET)
}

/// A transparent layer receives Control-click even over a primary button
/// or text field, and a right or trackpad secondary click, and opens the
/// menu for `target` where the pointer is.
pub(super) fn area<'a>(
    content: iced::Element<'a, super::window::Message>,
    modifiers: iced::keyboard::Modifiers,
    target: super::window::ContextTarget,
) -> iced::Element<'a, super::window::Message> {
    use super::window::{ContextTarget, Message};
    use iced::widget::{canvas, stack};
    use iced::{Event, Fill, keyboard, mouse};

    struct ControlClick {
        initial: keyboard::Modifiers,
        target: ContextTarget,
    }
    impl canvas::Program<Message> for ControlClick {
        type State = Option<keyboard::Modifiers>;
        fn update(
            &self,
            state: &mut Self::State,
            event: &Event,
            bounds: iced::Rectangle,
            cursor: mouse::Cursor,
        ) -> Option<canvas::Action<Message>> {
            if let Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) = event {
                *state = Some(*modifiers);
            }
            let Event::Mouse(mouse::Event::ButtonPressed(button)) = event else {
                return None;
            };
            let at = cursor.position_over(bounds)?;
            secondary(*button, state.unwrap_or(self.initial)).then(|| {
                canvas::Action::publish(Message::SidebarContext(self.target.clone(), at))
                    .and_capture()
            })
        }

        fn draw(
            &self,
            _: &Self::State,
            _: &iced::Renderer,
            _: &iced::Theme,
            _: iced::Rectangle,
            _: mouse::Cursor,
        ) -> Vec<canvas::Geometry> {
            Vec::new()
        }
    }
    let control = canvas(ControlClick {
        initial: modifiers,
        target,
    })
    .width(Fill)
    .height(Fill);
    stack![content, control].into()
}

#[cfg(test)]
mod tests {
    use super::Command::*;
    use super::Entry::*;
    use super::*;

    fn nav(zoom_out: bool, zoom_in: bool, back: bool, forward: bool) -> [Entry; 3] {
        [
            Pair((ZoomOut, zoom_out), (ZoomIn, zoom_in)),
            Pair((ActualSize, true), (ZoomFit, true)),
            Pair((Back, back), (Forward, forward)),
        ]
    }

    #[test]
    fn page_menu_follows_selection_link_zoom_and_history() {
        use SelectedText::*;
        let selection = || vec![Item(Copy, true), Item(LookUp, true), Item(SearchWeb, true), Divider, Markup];
        for (text, link, copy_link, area, expected) in [
            (Empty, false, false, false, nav(true, true, false, false).to_vec()),
            (UnloadedPages, false, false, false, vec![Item(Copy, true)]),
            (Ready, false, false, false, selection()),
            (
                Empty,
                true,
                false,
                false,
                [vec![Item(OpenLink, true), Divider], nav(true, true, false, false).to_vec()].concat(),
            ),
            (
                Empty,
                true,
                true,
                false,
                [
                    vec![Item(OpenLink, true), Item(CopyLink, true), Divider],
                    nav(true, true, false, false).to_vec(),
                ]
                .concat(),
            ),
            (Empty, false, false, true, vec![Item(CopyArea, true), Item(CropSelection, true)]),
            (
                Ready,
                true,
                false,
                false,
                [selection(), vec![Divider, Item(OpenLink, true)]].concat(),
            ),
        ] {
            assert_eq!(entries(text, link, copy_link, area, 1.0, false, false), expected);
        }
        assert_eq!(
            entries(Empty, false, false, false, MIN_ZOOM, true, false),
            nav(false, true, true, false)
        );
        assert_eq!(
            entries(Empty, false, false, false, MAX_ZOOM, false, true),
            nav(true, false, false, true)
        );
    }

    /// Wish #281: a selection's menu is only what acts on the selection.
    #[test]
    fn a_selection_menu_leaves_the_page_commands_for_the_page() {
        let actions = PageMenuActions {
            ask: Some("Ask Gemini…".into()),
            image: None,
            paste: true,
            bookmarked: false,
            image_mode: false,
            ocr_active: false,
            has_native_text: false,
            share: true,
            print: true,
        };
        let mut raw = entries(SelectedText::Ready, false, false, false, 1., true, true);
        actions.insert(&mut raw);
        let menu = context_items(raw, "phrons, and both kidneys combined filter", &actions);
        let picks: Vec<_> = menu.iter().flat_map(MenuEntry::picks).collect();
        for page_only in [
            ZoomIn, ZoomOut, ActualSize, ZoomFit, Back, Forward, RotateLeft, RotateRight, Print,
            Share, AddNote, AddText, Paste, Bookmark, RecognizeText,
        ] {
            assert!(!picks.contains(&MenuPick::Page(page_only)), "{page_only:?} on a selection");
        }
        for wanted in [Copy, LookUp, SearchWeb, Highlight, Underline, Strikethrough, Ask] {
            assert!(picks.contains(&MenuPick::Page(wanted)), "{wanted:?} missing");
        }
        // Copy, Look Up, Search, the markup strip and Ask: five rows.
        assert_eq!(rows(&menu), 5, "{menu:#?}");
        assert!(matches!(menu.last(), Some(MenuEntry::Item { id: MenuPick::Page(Ask), label, .. }) if label == "Ask Gemini…"));
    }

    /// The rows a menu draws: a pair or a strip is one row.
    fn rows(menu: &[MenuEntry]) -> usize {
        menu.iter().filter(|e| !matches!(e, MenuEntry::Divider)).count()
    }

    /// Wish #281: the page's own menu keeps every command in a dozen rows
    /// or fewer, short related commands paired.
    #[test]
    fn the_page_menu_is_short_and_keeps_every_command() {
        for ocr in [false, true] {
            let actions = PageMenuActions {
                ask: None,
                image: None,
                paste: true,
                bookmarked: false,
                image_mode: false,
                ocr_active: ocr,
                has_native_text: ocr,
                share: true,
                print: true,
            };
            let mut raw = entries(SelectedText::Empty, true, true, false, 1., true, true);
            actions.insert(&mut raw);
            let menu = context_items(raw, "", &actions);
            let picks: Vec<_> = menu.iter().flat_map(MenuEntry::picks).collect();
            let mut every = vec![
                OpenLink, CopyLink, AddNote, AddText, Paste, RotateLeft, RotateRight, Bookmark,
                ZoomIn, ZoomOut, ActualSize, ZoomFit, Back, Forward, Share, Print,
            ];
            every.extend(if ocr { vec![UseNativeText, RerecognizeText] } else { vec![RecognizeText] });
            for command in every {
                assert!(picks.contains(&MenuPick::Page(command)), "{command:?} missing (OCR {ocr})");
            }
            assert!(rows(&menu) <= if ocr { 12 } else { 11 }, "{} rows: {menu:#?}", rows(&menu));
            assert!(!matches!(menu.first(), Some(MenuEntry::Divider)));
            assert!(!matches!(menu.last(), Some(MenuEntry::Divider)));
            assert!(!menu.windows(2).any(|w| matches!(w, [MenuEntry::Divider, MenuEntry::Divider])));
        }
    }

    #[test]
    fn ask_menu_labels_reach_page_selection_word_and_image_entries() {
        let menu = PageMenuActions {
            ask: Some("Ask Study Buddy…".into()),
            image: Some(ImageMenu {
                copy_only: false,
                strength: Some(prev_pdf::sharpen::Strength::Normal),
                multiple: false,
            }),
            paste: false,
            bookmarked: false,
            image_mode: false,
            ocr_active: false,
            has_native_text: false,
            share: true,
            print: true,
        };
        let mut page = entries(SelectedText::Empty, false, false, false, 1., false, false);
        menu.insert(&mut page);
        let selection = entries(SelectedText::Ready, false, false, false, 1., true, false);
        let word = vec![
            Item(Copy, true),
            Item(LookUp, true),
            Item(SearchWeb, true),
            Divider,
        ];
        for raw in [page, selection, word] {
            let items = context_items(raw, "tide", &menu);
            let labels: Vec<_> = items
                .iter()
                .filter_map(|item| match item {
                    MenuEntry::Item {
                        id: MenuPick::Page(Ask | Image(_)),
                        label,
                        enabled: true,
                    } => Some(label.as_str()),
                    _ => None,
                })
                .collect();
            assert_eq!(
                labels,
                [
                    "Copy Image",
                    "Sharpen More",
                    "Restore Original Image",
                    "Save Enhanced Copy…",
                    "Ask Study Buddy…"
                ]
            );
            assert!(!matches!(items.first(), Some(MenuEntry::Divider)));
            assert!(!items.windows(2).any(|w| matches!(w, [MenuEntry::Divider, MenuEntry::Divider])));
        }
    }

    #[test]
    fn sharpen_context_actions_match_the_selected_instance() {
        use ImageAction::*;
        use prev_pdf::sharpen::Strength;
        let items = |strength, multiple| ImageMenu { strength, multiple, copy_only: false }.items();
        let item = |a| Entry::Item(Command::Image(a), true);
        assert_eq!(ImageMenu { strength: None, multiple: false, copy_only: true }.items(), [item(CopyImage)]);
        assert_eq!(items(None, false), [item(CopyImage), item(Sharpen)]);
        assert_eq!(
            items(Some(Strength::Normal), false),
            [item(CopyImage), item(More), item(Restore), item(Save)]
        );
        assert_eq!(
            items(Some(Strength::Strong), true),
            [item(CopyImage), item(Restore), item(Clear), item(Save)]
        );
    }

    #[test]
    fn the_page_menu_groups_actions_with_live_availability() {
        let mut menu = entries(SelectedText::Empty, true, true, false, 1., true, false);
        PageMenuActions {
            ask: None,
            image: None,
            paste: false,
            bookmarked: true,
            image_mode: false,
            ocr_active: false,
            has_native_text: false,
            share: false,
            print: false,
        }
        .insert(&mut menu);
        assert_eq!(
            menu,
            [
                Item(OpenLink, true),
                Item(CopyLink, true),
                Divider,
                Pair((AddNote, true), (AddText, true)),
                Item(Paste, false),
                Divider,
                Pair((RotateLeft, true), (RotateRight, true)),
                Item(RemoveBookmark, true),
                Item(RecognizeText, true),
                Divider,
                Pair((ZoomOut, true), (ZoomIn, true)),
                Pair((ActualSize, true), (ZoomFit, true)),
                Pair((Back, true), (Forward, false)),
                Divider,
                Pair((Share, false), (Print, false)),
            ]
        );
        // A PDF shown as a picture keeps the view and sending it on.
        let mut picture = entries(SelectedText::Empty, false, false, false, 1., false, false);
        PageMenuActions {
            ask: None,
            image: None,
            paste: true,
            bookmarked: false,
            image_mode: true,
            ocr_active: false,
            has_native_text: false,
            share: true,
            print: true,
        }
        .insert(&mut picture);
        assert_eq!(
            picture,
            [nav(true, true, false, false).to_vec(), vec![Divider, Pair((Share, true), (Print, true))]].concat()
        );
    }

    /// Rows show the same live shortcut the menu bar and ⋯ show.
    #[test]
    fn rows_show_their_live_shortcuts_and_icons() {
        for (command, action) in [
            (Copy, Action::Copy),
            (Paste, Action::Paste),
            (Bookmark, Action::ToggleBookmark),
            (RotateLeft, Action::RotateLeft),
            (ZoomIn, Action::ZoomIn),
            (Back, Action::Back),
            (Print, Action::Print),
        ] {
            assert_eq!(command.shortcut(), shortcuts::label(action), "{command:?}");
        }
        assert_eq!(LookUp.shortcut().as_deref(), Some("⌃⌘D"));
        assert_eq!(Highlight.shortcut(), None);
        assert_eq!(MenuPick::CustomizeToolbar.shortcut(), shortcuts::label(Action::CustomizeToolbar).unwrap_or_default());
        assert_eq!(Ask.icon(), Icon::SmartToy);
        assert_eq!(LookUp.icon(), Icon::AutoStories);
        assert_eq!(SearchWeb.icon(), Icon::Language);
    }

    #[test]
    fn menus_take_their_width_from_their_rows_within_limits() {
        let short = toolbar_entries();
        assert!((MIN_WIDTH..=MAX_WIDTH).contains(&width(&short)));
        let long = [MenuEntry::item(MenuPick::GoToNote, "x".repeat(400))];
        assert_eq!(width(&long), MAX_WIDTH);
        assert_eq!(width(&[]), MIN_WIDTH);
    }

    #[test]
    fn native_page_entries_examine_the_selected_pages_in_the_viewer() {
        let (_dir, pdf) = super::super::window::tests::open_test_pdf();
        let mut viewer = super::super::window::tests::test_viewer(pdf);
        viewer.select_all();
        viewer.texts.clear();
        let (text, entries) = page_entries(&viewer, false, false);
        assert!(text.is_empty());
        assert!(entries.contains(&Item(Copy, true)));
        assert!(!entries.contains(&Item(LookUp, true)));
        assert!(!entries.contains(&Item(SearchWeb, true)));
        assert!(!entries.contains(&Item(Highlight, true)));
    }

    #[test]
    fn over_an_editor_the_menu_leaves_out_the_page_selection() {
        use crate::pdf::viewer::editing::{FieldEdit, TextEdit};
        use prev_pdf::annotation::{Annotation, Field, FieldKind, Kind};
        use prev_pdf::geometry::Rect;
        let (_dir, pdf) = super::super::window::tests::open_test_pdf();
        let mut viewer = super::super::window::tests::test_viewer(pdf);
        viewer.select_all();
        let (_, selecting) = page_entries(&viewer, false, false);
        assert!(selecting.contains(&Item(Copy, true)));
        let field = FieldEdit {
            page: 0,
            value: "B+".into(),
            field: Field {
                id: 1,
                name: "Grade".into(),
                kind: FieldKind::Text {
                    multiline: false,
                    password: false,
                },
                rect: Rect::new(40., 40., 150., 80.),
                value: "B+".into(),
                on_value: None,
                read_only: false,
                font_size: 12.0,
            },
        };
        let note = || {
            let mut annotation = Annotation::new("note", Kind::Note, Rect::new(10., 10., 25., 25.));
            annotation.contents = "Grade".into();
            TextEdit {
                page: 0,
                annotation,
                content: iced::widget::text_editor::Content::with_text("Grade"),
                runs: vec![],
                fresh: false,
                title: String::new(),
                unwritten_box: false,
            }
        };
        for editor in ["field", "note"] {
            if editor == "field" {
                viewer.edit.field = Some(field.clone());
            } else {
                viewer.edit.field = None;
                viewer.edit.text = Some(note());
            }
            for link in [false, true] {
                let (text, entries) = page_entries(&viewer, link, false);
                assert!(text.is_empty(), "{editor}");
                for command in [Copy, LookUp, SearchWeb, Highlight] {
                    assert!(
                        !entries
                            .iter()
                            .any(|entry| matches!(entry, Item(c, _) if *c == command)),
                        "{editor}: {command:?}"
                    );
                }
                assert_eq!(entries.contains(&Item(OpenLink, true)), link, "{editor}");
                assert!(entries.contains(&Pair((ZoomOut, true), (ZoomIn, true))), "{editor}");
                assert!(entries.contains(&Pair((Back, false), (Forward, false))), "{editor}");
            }
        }
    }

    #[test]
    fn lookup_preview_keeps_one_line_and_bounds_long_words() {
        assert_eq!(excerpt("  selected\n\t words "), "selected words");
        assert_eq!(excerpt(&"界".repeat(42)), format!("{}…", "界".repeat(40)));
    }

    #[test]
    fn right_click_single_word_entries_show_only_word_actions() {
        use prev_pdf::geometry::{Point, Rect};
        use prev_pdf::text::{TextChar, TextLayout, TextLine};

        let (_dir, pdf) = super::super::window::tests::open_test_pdf();
        let mut viewer = super::super::window::tests::test_viewer(pdf);
        let chars: Vec<TextChar> = "Aldosterone regulates"
            .chars()
            .enumerate()
            .map(|(i, c)| {
                let x = 20.0 + i as f32 * 8.0;
                TextChar {
                    character: c,
                    quad: Rect::new(x, 20.0, x + 8.0, 34.0).into(),
                }
            })
            .collect();
        let line = TextLine {
            bounds: Rect::new(20.0, 20.0, 20.0 + chars.len() as f32 * 8.0, 34.0),
            chars,
        };
        viewer
            .texts
            .insert(0, std::sync::Arc::new(TextLayout { lines: vec![line] }));
        let (doc_x, doc_y) = viewer
            .layout
            .to_document(0, Point::new(50.0, 27.0))
            .unwrap();
        assert_eq!(
            viewer.select_word_at(doc_x, doc_y).as_deref(),
            Some("Aldosterone")
        );
        let (text, items) = word_entries(&viewer, false, false);
        assert_eq!(text, "Aldosterone");
        assert_eq!(
            items,
            vec![
                Item(Copy, true),
                Item(LookUp, true),
                Item(SearchWeb, true),
                Divider,
                Markup,
            ]
        );
        let (_, link_items) = word_entries(&viewer, true, true);
        assert_eq!(
            link_items,
            vec![
                Item(Copy, true),
                Item(LookUp, true),
                Item(SearchWeb, true),
                Divider,
                Markup,
                Divider,
                Item(OpenLink, true),
                Item(CopyLink, true),
            ]
        );
    }
}

#[cfg(test)]
mod sidebar_tests {
    use super::*;
    use prev_pdf::annotation::Kind;

    #[test]
    fn package_a_menus_only_navigate_or_open_editors() {
        let item = |id, label: &str| MenuEntry::item(id, label.to_owned());
        assert_eq!(
            note_entries("23", &Kind::Note, true),
            [
                item(MenuPick::GoToNote, "Go to Page 23"),
                item(MenuPick::EditNote, "Edit Note"),
                item(MenuPick::CopyNote, "Copy"),
            ]
        );
        assert_eq!(
            note_entries("iv", &Kind::FreeText, false),
            [
                item(MenuPick::GoToNote, "Go to Page iv"),
                item(MenuPick::EditNote, "Edit Text")
            ]
        );
        assert_eq!(
            note_entries("3", &Kind::Square, false),
            [item(MenuPick::GoToNote, "Go to Page 3")]
        );
        assert_eq!(
            bookmark_entries(),
            [
                item(MenuPick::RenameBookmark, "Rename Bookmark"),
                item(MenuPick::DeleteBookmark, "Remove Bookmark")
            ]
        );
        assert_eq!(
            toolbar_entries(),
            [item(MenuPick::CustomizeToolbar, "Customize Toolbar…")]
        );
        assert_eq!(
            annotation_entries(&Kind::Redact),
            [
                item(MenuPick::ApplyRedactions, "Apply Redactions…"),
                MenuEntry::Divider,
                item(MenuPick::DeleteNote, "Delete Redaction"),
            ]
        );
        let thumbs = thumbnail_entries(false, 2, true, Some(1));
        assert!(thumbs.contains(&item(MenuPick::CopyPages, "Copy Pages")));
        assert!(thumbs.contains(&item(MenuPick::PastePages, "Paste Page")));
        assert!(thumbs.contains(&item(MenuPick::InsertBlank, "Insert Blank Page")));
        assert!(thumbs.contains(&item(MenuPick::InsertFile, "Insert from File…")));
        assert!(thumbs.contains(&item(MenuPick::ExportPages, "Export…")));
    }
}
