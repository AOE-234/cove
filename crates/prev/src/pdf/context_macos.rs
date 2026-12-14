//! Native menus opened by a secondary click in a PDF window.

#![allow(unsafe_code)]

use std::cell::Cell;

use muda::{CheckMenuItem, ContextMenu, Menu, MenuItem, PredefinedMenuItem, Submenu};
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::NSApplication;

use super::layout::{MAX_ZOOM, MIN_ZOOM};
use super::viewer::PdfViewer;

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
pub(super) enum Command {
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
            Self::LookUp => crate::fl!("pdf-look-up", text = excerpt(text)),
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entry {
    Item(Command, bool),
    Divider,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SelectedText {
    Empty,
    UnloadedPages,
    Ready,
}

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
    } else if text != SelectedText::Empty {
        entries.push(Item(Copy, true));
    }
    if !area && text == SelectedText::Ready {
        entries.extend([
            Item(LookUp, true),
            Item(SearchWeb, true),
            Item(Highlight, true),
            Item(Underline, true),
            Item(Strikethrough, true),
        ]);
    }
    if link {
        entries.push(Item(OpenLink, true));
        if copy_link {
            entries.push(Item(CopyLink, true));
        }
    }
    if !entries.is_empty() {
        entries.push(Divider);
    }
    entries.extend([
        Item(ZoomIn, zoom < MAX_ZOOM),
        Item(ZoomOut, zoom > MIN_ZOOM),
        Item(ActualSize, true),
        Item(ZoomFit, true),
        Item(Back, back),
        Item(Forward, forward),
    ]);
    entries
}

const PREFIX: &str = "prev-pdf-context-";

thread_local! {
    /// muda delivers the selected item while the native popup is tracking.
    static PICKED: Cell<Option<usize>> = const { Cell::new(None) };
}

pub(crate) fn handle_event(id: &str) -> bool {
    let Some(index) = id.strip_prefix(PREFIX).and_then(|n| n.parse().ok()) else {
        return false;
    };
    PICKED.set(Some(index));
    true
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
    use Command::*;
    use Entry::*;
    let text = viewer.selected_text().unwrap_or_default();
    if text.trim().is_empty() {
        return page_entries(viewer, link, copy_link);
    }
    let mut entries = vec![
        Item(Copy, true),
        Item(LookUp, true),
        Item(SearchWeb, true),
        Divider,
        Item(Highlight, true),
        Item(Underline, true),
        Item(Strikethrough, true),
    ];
    if link {
        entries.push(Divider);
        entries.push(Item(OpenLink, true));
        if copy_link {
            entries.push(Item(CopyLink, true));
        }
    }
    (text, entries)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MenuPick {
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

#[derive(Debug, PartialEq, Eq)]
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
    Submenu {
        label: String,
        items: Vec<MenuEntry>,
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
}

fn append(
    entries: &[MenuEntry],
    picks: &mut Vec<Option<MenuPick>>,
    add: &mut dyn FnMut(&dyn muda::IsMenuItem) -> muda::Result<()>,
) -> muda::Result<()> {
    for entry in entries {
        match entry {
            MenuEntry::Divider => add(&PredefinedMenuItem::separator())?,
            MenuEntry::Item { id, label, enabled } => {
                let index = picks.len();
                picks.push(enabled.then_some(*id));
                add(&MenuItem::with_id(
                    format!("{PREFIX}{index}"),
                    label.replace('&', "&&"),
                    *enabled,
                    None,
                ))?;
            }
            MenuEntry::Check { id, label, checked } => {
                let index = picks.len();
                picks.push(Some(*id));
                add(&CheckMenuItem::with_id(
                    format!("{PREFIX}{index}"),
                    label.replace('&', "&&"),
                    true,
                    *checked,
                    None,
                ))?;
            }
            MenuEntry::Submenu { label, items } => {
                let submenu = Submenu::new(label.replace('&', "&&"), true);
                append(items, picks, &mut |item| submenu.append(item))?;
                add(&submenu)?;
            }
        }
    }
    Ok(())
}

fn window_view(surface: usize) -> Option<Retained<objc2_app_kit::NSView>> {
    let app = NSApplication::sharedApplication(MainThreadMarker::new()?);
    let view = app.keyWindow()?.contentView()?;
    (Retained::as_ptr(&view) as usize == surface).then_some(view)
}

pub(super) fn show(surface: usize, entries: &[MenuEntry]) -> Option<MenuPick> {
    let view = window_view(surface)?;
    let menu = Menu::new();
    let mut picks = Vec::new();
    append(entries, &mut picks, &mut |item| menu.append(item)).ok()?;
    PICKED.set(None);
    // SAFETY: the retained content view belongs to this window on the main thread.
    unsafe { menu.show_context_menu_for_nsview(Retained::as_ptr(&view).cast(), None) };
    picks.get(PICKED.take()?).copied().flatten()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ImageAction {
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

    pub(super) fn choose_split(
        image: Option<Self>,
        surface: usize,
        ask: Option<String>,
    ) -> Option<Command> {
        let mut entries = Vec::new();
        if let Some(image) = image {
            for entry in image.items() {
                if let Entry::Item(command, _) = entry {
                    entries.push(MenuEntry::item(MenuPick::Page(command), command.label("")));
                }
            }
        }
        if let Some(label) = ask {
            entries.push(MenuEntry::item(MenuPick::Page(Command::Ask), label));
        }
        if entries.is_empty() {
            return None;
        }
        match show(surface, &entries)? {
            MenuPick::Page(command) => Some(command),
            _ => None,
        }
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
    fn insert(&self, entries: &mut Vec<Entry>) {
        use Command::*;
        use Entry::*;
        let at = entries
            .iter()
            .position(|entry| matches!(entry, Item(ZoomIn, _)))
            .unwrap_or(entries.len());
        if !self.image_mode {
            let mut page_items = vec![
                Item(AddNote, true),
                Item(AddText, true),
                Item(Paste, self.paste),
                Divider,
                Item(
                    if self.bookmarked {
                        RemoveBookmark
                    } else {
                        Bookmark
                    },
                    true,
                ),
                Item(RotateLeft, true),
                Item(RotateRight, true),
                Divider,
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
        entries.extend([Divider, Item(Share, self.share), Item(Print, self.print)]);
    }
}

pub(super) fn delete_entry(kind: &prev_pdf::annotation::Kind) -> MenuEntry {
    MenuEntry::item(
        MenuPick::DeleteNote,
        super::window::markup_ui::note_delete_label(kind),
    )
}

pub(super) fn note_color_submenu(current: Option<prev_pdf::annotation::Rgb>) -> MenuEntry {
    let notes = super::window::markup_ui::palette::NOTES;
    let active_idx = current.and_then(super::window::markup_ui::palette::note_index);
    let mut items: Vec<MenuEntry> = notes
        .iter()
        .enumerate()
        .map(|(index, &(_, name))| {
            MenuEntry::check(
                MenuPick::SetNoteColor(index),
                name.to_owned(),
                active_idx == Some(index),
            )
        })
        .collect();
    items.push(MenuEntry::Divider);
    items.push(MenuEntry::item(
        MenuPick::CustomNoteColor,
        crate::fl!("color-picker-custom"),
    ));
    MenuEntry::Submenu {
        label: crate::fl!("notes-change-color"),
        items,
    }
}

pub(super) fn page_note_entries(
    annotation: &prev_pdf::annotation::Annotation,
    can_copy: bool,
) -> Vec<MenuEntry> {
    let mut entries = vec![
        MenuEntry::item(MenuPick::EditNote, crate::fl!("notes-edit")),
        note_color_submenu(annotation.style.color),
    ];
    if can_copy {
        entries.push(MenuEntry::item(
            MenuPick::CopyNote,
            crate::fl!("notes-copy"),
        ));
    }
    entries.push(MenuEntry::Divider);
    entries.push(MenuEntry::item(
        MenuPick::DeleteNote,
        crate::fl!("notes-delete-note"),
    ));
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
    let mut items = vec![
        MenuEntry::item(
            MenuPick::Page(Command::RotateLeft),
            Command::RotateLeft.label(""),
        ),
        MenuEntry::item(
            MenuPick::Page(Command::RotateRight),
            Command::RotateRight.label(""),
        ),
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
    if actions.ask.is_some() {
        let at = entries
            .iter()
            .position(|e| *e == Entry::Divider)
            .unwrap_or(entries.len());
        entries.insert(at, Entry::Item(Command::Ask, true));
    }
    if let Some(image) = actions.image {
        entries.splice(0..0, image.items().into_iter().chain([Entry::Divider]));
    }
    entries
        .into_iter()
        .map(|entry| match entry {
            Entry::Divider => MenuEntry::Divider,
            Entry::Item(command, enabled) => MenuEntry::Item {
                id: MenuPick::Page(command),
                label: if command == Command::Ask {
                    actions.ask.clone().unwrap_or_default()
                } else {
                    command.label(text)
                },
                enabled,
            },
        })
        .collect()
}

/// Shows the page or focused-word context menu; Look Up anchors on `lookup_anchor`
/// (the selected word's baseline in window coordinates) when available so the
/// macOS Look Up popover stays directly on the word instead of drifting.
pub(super) fn choose(
    surface: usize,
    viewer: &PdfViewer,
    link: bool,
    copy_link: bool,
    actions: PageMenuActions,
    word_only: bool,
    lookup_anchor: Option<((f64, f64), f64)>,
) -> Option<Command> {
    let view = window_view(surface)?;
    let window = view.window()?;
    let at = view.convertPoint_fromView(window.mouseLocationOutsideOfEventStream(), None);
    let (text, entries) = if word_only {
        word_entries(viewer, link, copy_link)
    } else {
        let (text, mut entries) = page_entries(viewer, link, copy_link);
        actions.insert(&mut entries);
        (text, entries)
    };
    let entries = context_items(entries, &text, &actions);
    let MenuPick::Page(command) = show(surface, &entries)? else {
        return None;
    };
    if command == Command::LookUp {
        let (pos, size) = lookup_anchor.unwrap_or(((at.x, at.y), 14.0));
        crate::lookup_macos::show(&text, pos, size);
    }
    Some(command)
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

pub(super) fn toolbar_entries() -> [MenuEntry; 1] {
    [MenuEntry::item(
        MenuPick::CustomizeToolbar,
        crate::fl!("toolbar-customize"),
    )]
}

/// A transparent layer receives Control-click even over a primary button
/// or text field. Right and trackpad secondary clicks use iced's right press.
pub(super) fn area<'a>(
    content: iced::Element<'a, super::window::Message>,
    modifiers: iced::keyboard::Modifiers,
    message: super::window::Message,
) -> iced::Element<'a, super::window::Message> {
    use super::window::Message;
    use iced::widget::{canvas, mouse_area, stack};
    use iced::{Event, Fill, keyboard, mouse};

    struct ControlClick {
        initial: keyboard::Modifiers,
        message: Message,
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
            (matches!(
                event,
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            ) && secondary(mouse::Button::Left, state.unwrap_or(self.initial))
                && cursor.is_over(bounds))
            .then(|| canvas::Action::publish(self.message.clone()).and_capture())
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
        message: message.clone(),
    })
    .width(Fill)
    .height(Fill);
    stack![content, mouse_area(control).on_right_press(message)].into()
}

#[cfg(test)]
mod tests {
    use super::Command::*;
    use super::Entry::*;
    use super::*;

    #[test]
    fn page_menu_follows_selection_link_zoom_and_history() {
        use SelectedText::*;
        let navigation = [
            Item(ZoomIn, true),
            Item(ZoomOut, true),
            Item(ActualSize, true),
            Item(ZoomFit, true),
            Item(Back, false),
            Item(Forward, false),
        ];
        for (text, link, copy_link, area, mut expected) in [
            (Empty, false, false, false, vec![]),
            (
                UnloadedPages,
                false,
                false,
                false,
                vec![Item(Copy, true), Divider],
            ),
            (
                Ready,
                false,
                false,
                false,
                vec![
                    Item(Copy, true),
                    Item(LookUp, true),
                    Item(SearchWeb, true),
                    Item(Highlight, true),
                    Item(Underline, true),
                    Item(Strikethrough, true),
                    Divider,
                ],
            ),
            (
                Empty,
                true,
                false,
                false,
                vec![Item(OpenLink, true), Divider],
            ),
            (
                Empty,
                true,
                true,
                false,
                vec![Item(OpenLink, true), Item(CopyLink, true), Divider],
            ),
            (
                Empty,
                false,
                false,
                true,
                vec![Item(CopyArea, true), Item(CropSelection, true), Divider],
            ),
            (
                Ready,
                true,
                false,
                false,
                vec![
                    Item(Copy, true),
                    Item(LookUp, true),
                    Item(SearchWeb, true),
                    Item(Highlight, true),
                    Item(Underline, true),
                    Item(Strikethrough, true),
                    Item(OpenLink, true),
                    Divider,
                ],
            ),
        ] {
            expected.extend(navigation);
            assert_eq!(
                entries(text, link, copy_link, area, 1.0, false, false),
                expected
            );
        }
        assert_eq!(
            entries(Empty, false, false, false, MIN_ZOOM, true, false),
            [
                Item(ZoomIn, true),
                Item(ZoomOut, false),
                Item(ActualSize, true),
                Item(ZoomFit, true),
                Item(Back, true),
                Item(Forward, false)
            ]
        );
        assert_eq!(
            entries(Empty, false, false, false, MAX_ZOOM, false, true),
            [
                Item(ZoomIn, false),
                Item(ZoomOut, true),
                Item(ActualSize, true),
                Item(ZoomFit, true),
                Item(Back, false),
                Item(Forward, true)
            ]
        );
    }

    #[test]
    fn ask_menu_labels_reach_native_page_selection_word_and_image_entries() {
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
    fn cove_05_pkg_b_default_page_menu_groups_actions_with_live_availability() {
        let mut menu = entries(SelectedText::Ready, true, true, false, 1., true, false);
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
                Item(Copy, true),
                Item(LookUp, true),
                Item(SearchWeb, true),
                Item(Highlight, true),
                Item(Underline, true),
                Item(Strikethrough, true),
                Item(OpenLink, true),
                Item(CopyLink, true),
                Divider,
                Item(AddNote, true),
                Item(AddText, true),
                Item(Paste, false),
                Divider,
                Item(RemoveBookmark, true),
                Item(RotateLeft, true),
                Item(RotateRight, true),
                Divider,
                Item(RecognizeText, true),
                Divider,
                Item(ZoomIn, true),
                Item(ZoomOut, true),
                Item(ActualSize, true),
                Item(ZoomFit, true),
                Item(Back, true),
                Item(Forward, false),
                Divider,
                Item(Share, false),
                Item(Print, false),
            ]
        );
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
                assert!(entries.contains(&Item(ZoomIn, true)), "{editor}");
                assert!(entries.contains(&Item(Back, false)), "{editor}");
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
                Item(Highlight, true),
                Item(Underline, true),
                Item(Strikethrough, true),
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
                Item(Highlight, true),
                Item(Underline, true),
                Item(Strikethrough, true),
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
