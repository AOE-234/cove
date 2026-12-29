//! A PDF window's open right-click menu.
//!
//! Cove's menu stays open as window state
//! (docs/decisions/0007-custom-context-menu-and-hover-aim.md), so everything a
//! command acts on is noted when the menu opens, and checked again when a
//! command is chosen: the same document, the same page numbering, no edit
//! since, the same selection, chosen pages and view. If anything moved, the
//! menu closes and nothing runs. A repeatable submenu command can advance
//! its own snapshot, but cannot adopt another edit or a different document.

use super::*;
use crate::pdf::context_macos::{self as context, Command, ImageMenu, MenuEntry, MenuPick};
use prev_pdf::engine::Figure;
use prev_pdf::geometry::Point;

pub(in crate::pdf) struct OpenMenu {
    /// The click, in window points: the menu's corner.
    pub(in crate::pdf) at: iced::Point,
    pub(in crate::pdf) entries: Vec<MenuEntry>,
    /// The row showing a submenu beside the right-click menu.
    pub(in crate::pdf) drill: Option<usize>,
    target: Target,
    guard: Option<Guard>,
    /// Only our own page edit can accept another turn or insert while busy.
    pending: bool,
    repeats: std::collections::VecDeque<MenuPick>,
}

enum Target {
    Page(Box<PageClick>),
    Split(Box<SplitClick>),
    PageNote {
        page: usize,
        id: String,
        copy_text: Option<String>,
        color: Option<prev_pdf::annotation::Rgb>,
    },
    Sidebar(ContextTarget),
}

struct PageClick {
    page: usize,
    actions: context::PageMenuActions,
    clicked: context::Clicked,
    original_click: bool,
    recognizing: bool,
    point: Point,
    link: Option<prev_pdf::engine::LinkTarget>,
    capture: Option<Box<ask::Capture>>,
    image: Option<(Figure, ImageMenu)>,
    /// The selection Look Up shows, and where it shows it.
    text: String,
    lookup: ((f64, f64), f64),
}

struct SplitClick {
    page: usize,
    capture: Option<Box<ask::Capture>>,
    image: Option<(Figure, ImageMenu)>,
}

/// What a command acts on, as it was when the menu opened.
#[derive(Debug, Clone)]
pub(super) struct Guard {
    pub(super) split: bool,
    ticket: prev_pdf::worker::Ticket,
    epoch: u64,
    edits: u64,
    view: Area,
    selection: Option<crate::pdf::viewer::TextSelection>,
    area: Option<(usize, prev_pdf::geometry::Rect)>,
    pages: std::collections::BTreeSet<usize>,
}

impl Guard {
    pub(super) fn of(viewer: &PdfViewer, split: bool) -> Self {
        Self {
            split,
            ticket: viewer.alive.clone(),
            epoch: viewer.page_map(),
            edits: viewer.edits_sent(),
            view: viewer.view,
            selection: viewer.selection(),
            area: viewer.edit.area,
            pages: viewer.selected_pages.clone(),
        }
    }

    fn matches(&self, viewer: &PdfViewer) -> bool {
        self.ticket.is(&viewer.alive)
            && self.epoch == viewer.page_map()
            && self.edits == viewer.edits_sent()
            && self.view == viewer.view
            && self.selection == viewer.selection()
            && self.area == viewer.edit.area
            && self.pages == viewer.selected_pages
    }
}

fn search_web(viewer: Option<&PdfViewer>) -> Task<Message> {
    viewer
        .and_then(PdfViewer::selected_text)
        .and_then(|text| crate::portal::web_search_url(&text))
        .map_or_else(Task::none, |url| {
            Task::perform(crate::portal::open_uri(url), Message::OpenUriFinished)
        })
}

impl PdfWindow {
    /// Whether a right-click menu is open.
    pub fn context_open(&self) -> bool {
        self.context.is_some()
    }

    /// The page the open menu's page commands act on, and where on it the
    /// right-click landed: the page clicked, never another.
    #[cfg(any(test, feature = "test-support"))]
    pub fn context_target(&self) -> Option<(usize, Option<(f32, f32)>)> {
        match &self.context.as_ref()?.target {
            Target::Page(click) => Some((click.page, Some((click.point.x, click.point.y)))),
            Target::Split(click) => Some((click.page, None)),
            Target::PageNote { page, .. } => Some((*page, None)),
            Target::Sidebar(ContextTarget::Thumbnail(page)) => Some((*page, None)),
            Target::Sidebar(_) => None,
        }
    }

    /// The open menu, drawn over the window at the click.
    pub(super) fn with_context_menu<'a>(
        &'a self,
        body: Element<'a, Message>,
    ) -> Element<'a, Message> {
        let point = self.context.as_ref().map(|menu| menu.at);
        ui::reading::document::context_overlay(
            body,
            point,
            move || match self.context.as_deref() {
                Some(menu) => {
                    context::view(&menu.entries, menu.drill, &|index| self.note_swatch(index))
                }
                None => space().into(),
            },
            Message::ContextClose,
        )
    }

    /// A note color as the user has set it in the palette.
    fn note_swatch(&self, index: usize) -> prev_pdf::annotation::Rgb {
        let default = markup_ui::palette::NOTES.get(index).map_or(
            prev_pdf::annotation::Rgb::from_channels(prev_store::settings::CREAM_CORAL),
            |&(c, _)| c,
        );
        self.color_prefs
            .resolved(markup_ui::ColorPalette::Note, index, default)
    }

    /// The click at document point `(x, y)` of the page, in window points.
    fn window_point(&self, viewer: &PdfViewer, split: bool, (x, y): (f32, f32)) -> iced::Point {
        let canvas = if split {
            self.split_canvas_bounds.get()
        } else {
            self.canvas_bounds.get()
        };
        iced::Point::new(canvas.x + x - viewer.view.x, canvas.y + y - viewer.view.y)
    }

    fn open_menu(
        &mut self,
        at: iced::Point,
        entries: Vec<MenuEntry>,
        target: Target,
        guard: Option<Guard>,
    ) {
        if entries.iter().all(|entry| entry.picks().is_empty()) {
            self.context = None;
            return;
        }
        // No right-click row ends in "…".
        let entries = context::without_ellipses(entries);
        self.context = Some(Box::new(OpenMenu {
            at,
            entries,
            drill: None,
            target,
            guard,
            pending: false,
            repeats: Default::default(),
        }));
    }

    pub(super) fn close_context_menu(&mut self) {
        self.context = None;
    }

    pub(super) fn drill_context_menu(&mut self, index: usize, open: bool) {
        let Some(menu) = self.context.as_mut() else {
            return;
        };
        if open && matches!(menu.entries.get(index), Some(MenuEntry::Submenu { .. })) {
            menu.drill = Some(index);
        } else if !open && menu.drill == Some(index) {
            menu.drill = None;
        }
    }

    /// The menu over a note or markup on the page.
    pub(super) fn open_page_note_menu(
        &mut self,
        page: usize,
        (x, y): (f32, f32),
        annotation: &prev_pdf::annotation::Annotation,
    ) {
        let id = annotation.id.clone();
        let copy_text = super::note_copy_text(annotation);
        let entries = if annotation.kind == prev_pdf::annotation::Kind::Note {
            context::page_note_entries(annotation, copy_text.is_some())
        } else {
            context::annotation_entries(&annotation.kind)
        };
        let color = annotation.style.color;
        let Some(viewer) = self.viewer() else {
            return;
        };
        let at = self.window_point(viewer, false, (x, y));
        let guard = Guard::of(viewer, false);
        self.open_menu(
            at,
            entries,
            Target::PageNote {
                page,
                id,
                copy_text,
                color,
            },
            Some(guard),
        );
    }

    /// The page, selection or word menu, once the page's text and display
    /// are at hand.
    pub(super) fn open_page_menu(
        &mut self,
        x: f32,
        y: f32,
        word_only: bool,
        capture: Option<Box<ask::Capture>>,
        image: Option<(Figure, ImageMenu)>,
    ) {
        use crate::pdf::context_macos::PageMenuActions;
        let Some(viewer) = self.viewer() else {
            return;
        };
        if !viewer.view.contains(x, y) || viewer.page_change_pending() || self.rename_in_progress()
        {
            return;
        }
        let Some((page, point)) = viewer.layout.hit_nearest(x, y) else {
            return;
        };
        let link = viewer.link_at(x, y);
        let copy_link = matches!(&link, Some(prev_pdf::engine::LinkTarget::Uri(_)));
        if capture.as_ref().is_some_and(|c| !c.matches_menu(self)) {
            return;
        }
        let actions = PageMenuActions {
            page: viewer.page_label(page),
            ask: capture.as_ref().map(|c| c.destination.label()),
            image: image.as_ref().map(|(_, menu)| *menu),
            paste: !self.image_mode && crate::paste::can_paste_markup(),
            bookmarked: self.bookmarks().iter().any(|b| b.page == page),
            image_mode: self.image_mode,
            ocr_active: viewer.is_page_ocr(page),
            has_native_text: viewer.page_has_native_text(page),
            share: self.share_available(),
            print: self.print_available(),
        };
        let at = self.window_point(viewer, false, (x, y));
        let lookup = viewer
            .selection_lookup_anchor()
            .map(|(_, origin, h)| self.lookup_window_point(viewer, origin, h))
            .unwrap_or(((f64::from(at.x), f64::from(at.y)), 14.0));
        let (text, clicked) = context::page_menu(viewer, link.is_some(), copy_link, word_only);
        let entries = clicked.rows(viewer, &actions, &text, true, true);
        let guard = Guard::of(viewer, false);
        let click = PageClick {
            page,
            actions,
            clicked,
            original_click: true,
            recognizing: false,
            point,
            link,
            capture,
            image,
            text,
            lookup,
        };
        self.open_menu(at, entries, Target::Page(Box::new(click)), Some(guard));
    }

    /// The menu over the second pane of a split: its words, figure and Ask.
    pub(super) fn open_split_menu(
        &mut self,
        (x, y): (f32, f32),
        page: usize,
        capture: Option<Box<ask::Capture>>,
        image: Option<(Figure, ImageMenu)>,
    ) {
        let Some(split) = self.split_viewer.as_deref() else {
            return;
        };
        let label = capture.as_ref().map(|c| c.destination.label());
        let text = split.selected_text().unwrap_or_default();
        let entries = ImageMenu::split_entries(image.map(|(_, menu)| menu), label, &text);
        let at = self.window_point(split, true, (x, y));
        let guard = Guard::of(split, true);
        self.open_menu(
            at,
            entries,
            Target::Split(Box::new(SplitClick {
                page,
                capture,
                image,
            })),
            Some(guard),
        );
    }

    /// The menu over a sidebar row, a bookmark, a folder or a toolbar.
    pub fn sidebar_context(&mut self, target: ContextTarget, at: iced::Point) -> Task<Message> {
        self.context = None;
        if self.rename_in_progress() {
            return Task::none();
        }
        let entries = match &target {
            ContextTarget::Bookmark(page) => {
                if !self
                    .bookmarks()
                    .iter()
                    .any(|bookmark| bookmark.page == *page)
                {
                    return Task::none();
                }
                context::bookmark_entries().into()
            }
            ContextTarget::Note(page, id) => {
                let Some(entries) = self.sidebar_note_entries(*page, id) else {
                    return Task::none();
                };
                entries
            }
            ContextTarget::Thumbnail(page) => {
                let page = *page;
                if self.image_mode || self.sidebar != Some(Sidebar::Thumbnails) {
                    return Task::none();
                }
                let Some(viewer) = self.viewer_mut() else {
                    return Task::none();
                };
                if viewer.page_change_pending() || page >= viewer.page_count() {
                    return Task::none();
                }
                if !viewer.selected_pages.contains(&page) {
                    viewer.pick_page(page, crate::pdf::viewer::Pick::Only);
                }
                let count = viewer.selected_pages.len();
                let can_delete = count < viewer.page_count();
                self.pages_focus = true;
                self.search_focused = false;
                let bookmarked = self.bookmarks().iter().any(|b| b.page == page);
                let paste_pages = pages_ui::clipboard().map(|(_, pages)| pages);
                context::thumbnail_entries(bookmarked, count, can_delete, paste_pages)
            }
            ContextTarget::Folder(id) => {
                if !self.note_folders.iter().any(|folder| folder.id == *id) {
                    return Task::none();
                }
                context::folder_entries().into()
            }
            ContextTarget::Toolbar => {
                if !self.toolbar_context_available() {
                    return Task::none();
                }
                context::toolbar_entries().into()
            }
            ContextTarget::MarkupToolbar => {
                if !self.markup_toolbar_context_available() {
                    return Task::none();
                }
                context::toolbar_entries().into()
            }
        };
        let guard = self.viewer().map(|viewer| Guard::of(viewer, false));
        self.open_menu(at, entries, Target::Sidebar(target), guard);
        Task::none()
    }

    fn sidebar_note_entries(&self, page: usize, id: &str) -> Option<Vec<MenuEntry>> {
        let (_, notes) = self.notes.iter().find(|(number, _)| *number == page)?;
        let annotation = notes.iter().find(|note| note.id == id)?;
        let label = self.viewer()?.page_label(page);
        let copy_text = super::note_copy_text(annotation);
        let mut items = context::note_entries(&label, &annotation.kind, copy_text.is_some());
        self.note_folder_menu(annotation, &mut items);
        if annotation.kind == prev_pdf::annotation::Kind::Note {
            items.extend([
                MenuEntry::Divider,
                context::note_color_entry(annotation.style.color),
            ]);
        }
        items.extend([MenuEntry::Divider, context::delete_entry(&annotation.kind)]);
        Some(items)
    }

    /// Whether what the menu's commands act on is as it was when it opened.
    pub(super) fn menu_holds(&self, guard: Option<&Guard>) -> bool {
        if self.rename_in_progress() || !self.tab_active {
            return false;
        }
        let Some(guard) = guard else {
            return true;
        };
        let viewer = if guard.split {
            if self.page_commands_wait() {
                return false;
            }
            self.split_viewer.as_deref()
        } else {
            self.viewer()
        };
        viewer.is_some_and(|viewer| guard.matches(viewer) && !viewer.page_change_pending())
    }

    /// Keep only the repeatable choices inside a submenu. For example, a
    /// thumbnail's top-level Rotate still acts once on the selected pages.
    pub(super) fn context_pick(&mut self, pick: MenuPick) -> Task<Message> {
        let Some(mut menu) = self.context.take() else {
            return Task::none();
        };
        if !menu
            .entries
            .iter()
            .any(|entry| entry.picks().contains(&pick))
        {
            return Task::none();
        }
        let page_edit = matches!(
            (&menu.target, pick),
            (
                Target::Page(_),
                MenuPick::Page(Command::RotateLeft | Command::RotateRight)
            ) | (
                Target::Sidebar(ContextTarget::Thumbnail(_)),
                MenuPick::InsertBlank
            )
        );
        if menu.pending {
            if page_edit && self.pending_context_holds(&menu) {
                menu.repeats.push_back(pick);
                self.context = Some(menu);
            }
            return Task::none();
        }
        if !self.menu_holds(menu.guard.as_ref()) {
            return Task::none();
        }
        let repeat = match (&menu.target, pick) {
            (Target::Page(click), MenuPick::Page(command)) => {
                let view = matches!(
                    command,
                    Command::ZoomIn
                        | Command::ZoomOut
                        | Command::ActualSize
                        | Command::ZoomFit
                        | Command::Back
                        | Command::Forward
                );
                if !view
                    && !matches!(command, Command::Share | Command::Print)
                    && !self
                        .viewer()
                        .is_some_and(|v| v.layout.visible_pages(&v.view).contains(&click.page))
                {
                    return Task::none();
                }
                view || page_edit
                    || matches!(
                        command,
                        Command::Bookmark
                            | Command::RemoveBookmark
                            | Command::RecognizeText
                            | Command::RerecognizeText
                            | Command::UseNativeText
                    )
            }
            (Target::Sidebar(ContextTarget::Note(..)), MenuPick::MoveNote(_)) => true,
            _ => page_edit,
        };
        if repeat {
            let task = match &mut menu.target {
                Target::Page(click) => self.page_pick(click, pick),
                Target::Sidebar(target) => {
                    let Some(message) = self.sidebar_pick(target.clone(), pick) else {
                        return Task::none();
                    };
                    self.update(message)
                }
                _ => return Task::none(),
            };
            if let Some(viewer) = self.viewer() {
                menu.pending = page_edit && viewer.page_change_pending();
                if menu.pending {
                    // This call sent the edit. Keep the OLD page map until
                    // the matching worker reply arrives.
                    if let Some(guard) = &mut menu.guard
                        && guard.ticket.is(&viewer.alive)
                        && guard.epoch == viewer.page_map()
                        && guard.edits != viewer.edits_sent()
                    {
                        guard.edits = viewer.edits_sent();
                        self.context = Some(menu);
                    }
                } else {
                    self.refresh_context(menu, false);
                }
            }
            return task;
        }
        let OpenMenu { target, .. } = *menu;
        match target {
            Target::Page(mut click) => self.page_pick(&mut click, pick),
            Target::Split(click) => {
                let SplitClick {
                    page,
                    capture,
                    image,
                } = *click;
                match pick {
                    MenuPick::Page(Command::Ask) => {
                        capture.map_or_else(Task::none, |c| c.prepare(self))
                    }
                    MenuPick::Page(Command::Image(action)) => image
                        .map_or_else(Task::none, |(id, _)| {
                            self.image_action(page, id, action, true)
                        }),
                    MenuPick::Page(Command::Copy) => (self.split_viewer.as_deref_mut())
                        .map_or_else(Task::none, |split| {
                            split.copy_selection().map(Message::SplitViewer)
                        }),
                    MenuPick::Page(Command::LookUp) => {
                        if let Some(split) = self.split_viewer.as_deref()
                            && let Some((text, origin, height)) = split.selection_lookup_anchor()
                        {
                            let (at, size) = self.lookup_window_point(split, origin, height);
                            crate::lookup_macos::show(&text, at, size);
                        }
                        Task::none()
                    }
                    MenuPick::Page(Command::SearchWeb) => search_web(self.split_viewer.as_deref()),
                    _ => Task::none(),
                }
            }
            Target::PageNote {
                page,
                id,
                copy_text,
                color,
            } => self.page_note_pick(page, id, copy_text, color, pick),
            Target::Sidebar(target) => self
                .sidebar_pick(target, pick)
                .map_or_else(Task::none, Task::done),
        }
    }

    fn pending_context_holds(&self, menu: &OpenMenu) -> bool {
        self.tab_active
            && !self.rename_in_progress()
            && menu.pending
            && self.viewer().is_some_and(|v| {
                v.page_change_pending() && menu.guard.as_ref().is_some_and(|guard| guard.matches(v))
            })
    }

    /// Check the snapshot both before and after the worker updates the
    /// layout. Only one page operation may be in flight in this viewer.
    pub(super) fn context_viewer_update(&mut self, message: PdfMessage) -> Task<Message> {
        let Some(menu) = self.context.as_deref() else {
            return self.viewer_update(message);
        };
        let pages = matches!(message, PdfMessage::Restructured(_, Ok(_)));
        if menu.pending
            && matches!(message, PdfMessage::Restructured(..))
            && (!pages || !self.pending_context_holds(menu))
        {
            self.close_context_menu();
            return self.viewer_update(message);
        }
        let ocr = |m: &PdfMessage| {
            matches!(m, PdfMessage::OcrReady { page, manual: true, .. }
            if matches!(&menu.target, Target::Page(click) if click.recognizing && click.page == *page))
        };
        let recognize =
            ocr(&message) || matches!(&message, PdfMessage::Fresh(_, inner) if ocr(inner));
        if !(pages && self.pending_context_holds(menu)
            || recognize && self.menu_holds(menu.guard.as_ref()))
        {
            return self.viewer_update(message);
        }
        let mut menu = self.context.take().unwrap();
        let task = self.viewer_update(message);
        if let Target::Page(click) = &mut menu.target {
            click.recognizing = false;
        }
        menu.pending = false;
        let next = menu.repeats.pop_front();
        self.refresh_context(menu, pages);
        if let Some(pick) = next {
            return Task::batch([task, self.context_pick(pick)]);
        }
        task
    }

    fn refresh_context(&mut self, mut menu: Box<OpenMenu>, pages_changed: bool) {
        let (Some(viewer), Some(guard)) = (self.viewer(), menu.guard.as_ref()) else {
            return;
        };
        if !guard.ticket.is(&viewer.alive)
            || viewer.page_change_pending()
            || guard.edits != viewer.edits_sent()
            || guard.epoch.wrapping_add(u64::from(pages_changed)) != viewer.page_map()
        {
            return;
        }
        match &mut menu.target {
            Target::Page(click) => {
                let page = click.page;
                click.original_click &= !pages_changed
                    && guard.selection == viewer.selection()
                    && guard.area == viewer.edit.area;
                click.actions.bookmarked = self.bookmarks().iter().any(|b| b.page == page);
                click.actions.ocr_active = viewer.is_page_ocr(page);
                click.actions.has_native_text = viewer.page_has_native_text(page);
                click.actions.share = self.share_available();
                click.actions.print = self.print_available();
                let visible = viewer.layout.visible_pages(&viewer.view).contains(&page);
                menu.entries = click.clicked.rows(
                    viewer,
                    &click.actions,
                    &click.text,
                    visible,
                    click.original_click,
                );
            }
            Target::Sidebar(ContextTarget::Note(page, id)) => {
                let Some(entries) = self.sidebar_note_entries(*page, id) else {
                    return;
                };
                menu.entries = context::without_ellipses(entries);
            }
            Target::Sidebar(ContextTarget::Thumbnail(page)) if pages_changed => {
                // An insert selects its new page. Never leave the old
                // thumbnail's label or bookmark pointing at the new target.
                let Some(&inserted) = viewer.selected_pages.first() else {
                    return;
                };
                if viewer.selected_pages.len() != 1
                    || guard.pages.last().copied() != inserted.checked_sub(1)
                {
                    return;
                }
                *page = inserted;
                menu.entries = context::thumbnail_entries(
                    self.bookmarks().iter().any(|b| b.page == inserted),
                    1,
                    viewer.page_count() > 1,
                    pages_ui::clipboard().map(|(_, pages)| pages),
                );
            }
            _ => return,
        }
        menu.guard = Some(Guard::of(viewer, false));
        self.context = Some(menu);
    }

    fn page_note_pick(
        &mut self,
        page: usize,
        id: String,
        copy_text: Option<String>,
        color: Option<prev_pdf::annotation::Rgb>,
        pick: MenuPick,
    ) -> Task<Message> {
        match pick {
            MenuPick::EditNote => self.edit_page_note(page, &id),
            MenuPick::SetNoteColor(index) if index < markup_ui::palette::NOTES.len() => {
                let color = self.note_swatch(index);
                self.update(Message::SetNoteColor(page, id, color))
            }
            MenuPick::CustomNoteColor => {
                let initial = color.unwrap_or(prev_pdf::annotation::Rgb::from_channels(
                    prev_store::settings::CREAM_CORAL,
                ));
                let show = self.update(Message::ShowSidebar(Some(Sidebar::Notes)));
                Task::batch([
                    show,
                    self.update(Message::OpenNoteCustomColor(page, id, initial)),
                ])
            }
            MenuPick::CopyNote => copy_text
                .map(|text| self.update(Message::CopyNoteText(text)))
                .unwrap_or_else(Task::none),
            MenuPick::ApplyRedactions => self.page_action(PageAction::Redact),
            MenuPick::DeleteNote => self.update(Message::DeleteNote(page, id)),
            _ => Task::none(),
        }
    }

    fn sidebar_pick(&mut self, target: ContextTarget, pick: MenuPick) -> Option<Message> {
        match target {
            ContextTarget::Bookmark(page) => match pick {
                MenuPick::RenameBookmark => Some(Message::RenameBookmark(page)),
                MenuPick::DeleteBookmark => Some(Message::ToggleBookmark(page)),
                _ => None,
            },
            ContextTarget::Note(page, id) => {
                let (_, notes) = self.notes.iter().find(|(number, _)| *number == page)?;
                let annotation = notes.iter().find(|note| note.id == id)?;
                let copy_text = super::note_copy_text(annotation);
                let current_color = annotation.style.color;
                match pick {
                    MenuPick::GoToNote => Some(Message::ShowAnnotation(page, id)),
                    MenuPick::EditNote => Some(Message::EditSidebarNote(page, id)),
                    MenuPick::SetNoteColor(index) if index < markup_ui::palette::NOTES.len() => {
                        Some(Message::SetNoteColor(page, id, self.note_swatch(index)))
                    }
                    MenuPick::CustomNoteColor => {
                        let initial =
                            current_color.unwrap_or(prev_pdf::annotation::Rgb::from_channels(
                                prev_store::settings::CREAM_CORAL,
                            ));
                        Some(Message::OpenNoteCustomColor(page, id, initial))
                    }
                    MenuPick::CopyNote => copy_text.map(Message::CopyNoteText),
                    MenuPick::DeleteNote => Some(Message::DeleteNote(page, id)),
                    MenuPick::MoveNote(folder) => Some(Message::MoveNote(page, id, folder)),
                    _ => None,
                }
            }
            ContextTarget::Thumbnail(page) => {
                if self.image_mode || self.sidebar != Some(Sidebar::Thumbnails) {
                    return None;
                }
                match pick {
                    MenuPick::Page(Command::RotateLeft) => {
                        Some(Message::PageAction(PageAction::RotateLeft))
                    }
                    MenuPick::Page(Command::RotateRight) => {
                        Some(Message::PageAction(PageAction::RotateRight))
                    }
                    MenuPick::Page(Command::Bookmark | Command::RemoveBookmark) => {
                        Some(Message::ToggleBookmark(page))
                    }
                    MenuPick::CopyPages => Some(Message::PageAction(PageAction::Copy)),
                    MenuPick::PastePages => Some(Message::PageAction(PageAction::Paste)),
                    MenuPick::InsertBlank => Some(Message::PageAction(PageAction::InsertBlank)),
                    MenuPick::InsertFile => Some(Message::PageAction(PageAction::InsertFile)),
                    MenuPick::ExportPages => Some(Message::PageAction(PageAction::Export)),
                    MenuPick::DeletePages => Some(Message::PageAction(PageAction::Delete)),
                    _ => None,
                }
            }
            ContextTarget::Folder(id) => match pick {
                MenuPick::RenameFolder => Some(Message::RenameNoteFolder(id)),
                MenuPick::DeleteFolder => Some(Message::DeleteNoteFolder(id)),
                _ => None,
            },
            ContextTarget::Toolbar | ContextTarget::MarkupToolbar => {
                (pick == MenuPick::CustomizeToolbar).then_some(Message::Customize(Customize::Open))
            }
        }
    }

    fn page_pick(&mut self, click: &mut PageClick, pick: MenuPick) -> Task<Message> {
        use prev_pdf::annotation::TextMarkup;
        let (page, point) = (click.page, click.point);
        let MenuPick::Page(command) = pick else {
            return Task::none();
        };
        let message = match command {
            Command::Ask => {
                return click
                    .capture
                    .take()
                    .map_or_else(Task::none, |c| c.prepare(self));
            }
            Command::Image(action) => {
                let Some((id, _)) = click.image.take() else {
                    return Task::none();
                };
                return self.image_action(page, id, action, false);
            }
            Command::Copy => {
                return self
                    .viewer_mut()
                    .unwrap()
                    .copy_selection()
                    .map(Message::Viewer);
            }
            Command::CopyArea => {
                return self
                    .viewer_mut()
                    .unwrap()
                    .copy_area()
                    .map_or_else(Task::none, |task| task.map(Message::Viewer));
            }
            Command::CropSelection => return self.page_action(PageAction::Crop),
            Command::LookUp => {
                let (pos, size) = click.lookup;
                crate::lookup_macos::show(&click.text, pos, size);
                return Task::none();
            }
            command @ (Command::Highlight | Command::Underline | Command::Strikethrough) => {
                let style = match command {
                    Command::Underline => TextMarkup::Underline,
                    Command::Strikethrough => TextMarkup::StrikeOut,
                    _ => TextMarkup::Highlight,
                };
                let commit = self.commit_typing();
                let task = self.viewer_mut().unwrap().highlight_selection(style);
                return Task::batch([commit, self.viewer_task(task)]);
            }
            Command::OpenLink => match click.link.take() {
                Some(target) => PdfMessage::FollowLink(target),
                None => return Task::none(),
            },
            Command::CopyLink => {
                return match click.link.take() {
                    Some(prev_pdf::engine::LinkTarget::Uri(url)) => iced::clipboard::write(url),
                    _ => Task::none(),
                };
            }
            command @ (Command::AddNote | Command::AddText) => {
                PdfMessage::Editing(EditMessage::CreateContextText {
                    page,
                    point,
                    note: command == Command::AddNote,
                })
            }
            Command::Paste => {
                if let Some(files) = crate::paste::copied_files()
                    && let Some(viewer) = self.viewer()
                {
                    let at = viewer.layout.to_document(page, point);
                    let at = at.map(|at| self.window_point(viewer, false, at));
                    let spot = drag_ui::MenuPlace::on(viewer, page, point);
                    return Task::done(Message::PasteFiles(files, spot, at));
                }
                let commit = self.commit_typing();
                let viewer = self.viewer().unwrap();
                let edits = viewer.edits_sent();
                let at = drag_ui::ImageDrop::on(viewer, page, point);
                return Task::batch([
                    commit,
                    self.read_markup_clipboard(move |result| {
                        Message::PastedOnPage(at, edits, result)
                    }),
                ]);
            }
            Command::Bookmark | Command::RemoveBookmark => return self.toggle_bookmark(page),
            command @ (Command::RotateLeft | Command::RotateRight) => {
                let action = if command == Command::RotateLeft {
                    PageAction::RotateLeft
                } else {
                    PageAction::RotateRight
                };
                return self.page_action_at(action, Some(page));
            }
            Command::RecognizeText | Command::RerecognizeText => {
                click.recognizing = true;
                PdfMessage::RecognizePageText(page)
            }
            Command::UseNativeText => {
                click.recognizing = false;
                PdfMessage::UseNativePageText(page)
            }
            Command::Back => PdfMessage::Back,
            Command::Forward => PdfMessage::Forward,
            Command::ZoomIn => PdfMessage::Zoom(Zoom::In),
            Command::ZoomOut => PdfMessage::Zoom(Zoom::Out),
            Command::ActualSize => PdfMessage::Zoom(Zoom::ActualSize),
            Command::ZoomFit => PdfMessage::Zoom(Zoom::FitPage),
            Command::Share => return Task::done(Message::ShowShareMenu),
            Command::Print => return self.update(Message::ReadingShortcut(Action::Print)),
            Command::SearchWeb => return search_web(self.viewer()),
        };
        if matches!(
            message,
            PdfMessage::Editing(EditMessage::CreateContextText { .. })
        ) {
            let commit = self.commit_typing();
            return Task::batch([commit, self.viewer_update(message)]);
        }
        self.viewer_update(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A deterministic reply for the clicked display, independent of the
    /// availability and language settings of the Mac's Vision service.
    #[test]
    fn right_click_submenu_tracks_recognition_and_reverting_to_native_text() {
        use crate::pdf::viewer::SharedDisplay;
        use iced::futures::executor::block_on;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("recognize.pdf");
        std::fs::write(&path, crate::pdf::test_fixtures::navigation_fixture()).unwrap();
        let (mut pdf, task) = PdfWindow::open(path);
        let _ = pdf.update(super::super::tests::test_output(task));
        let viewer = pdf.viewer_mut().unwrap();
        let display = flatten(block_on(viewer.handle.display(0))).unwrap();
        let text = Arc::new(display.text().unwrap());
        let _ = viewer.update(PdfMessage::DisplayReady(0, Some(SharedDisplay(display))));
        viewer.texts.insert(0, text.clone());
        let read_from = SharedDisplay(viewer.image_display(0).unwrap());
        let (x, y) = viewer.layout.to_document(0, Point::new(100., 90.)).unwrap();
        pdf.open_page_menu(x, y, false, None, None);
        let offers = |pdf: &PdfWindow, command| {
            pdf.context
                .as_ref()
                .unwrap()
                .entries
                .iter()
                .any(|row| row.picks().contains(&MenuPick::Page(command)))
        };
        assert!(offers(&pdf, Command::RecognizeText));
        let _ = pdf.context_pick(MenuPick::Page(Command::RecognizeText));
        let ticket = pdf.viewer().unwrap().ocr_in_flight[&0].wanted.clone();
        let _ = pdf.update(Message::Viewer(PdfMessage::OcrReady {
            page: 0,
            read_from,
            result: Ok(text),
            manual: true,
            ticket,
        }));
        assert!(offers(&pdf, Command::RerecognizeText));
        assert!(offers(&pdf, Command::UseNativeText));
        let _ = pdf.context_pick(MenuPick::Page(Command::UseNativeText));
        assert!(offers(&pdf, Command::RecognizeText));
        assert!(!pdf.viewer().unwrap().is_page_ocr(0));
    }
}
