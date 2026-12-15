//! A PDF window's open right-click menu (wish #281).
//!
//! The menu used to be AppKit's own, which held the app until a command was
//! chosen. Cove's menu stays open as window state instead, so everything a
//! command acts on is noted when the menu opens, and checked again when a
//! command is chosen: the same document, the same page numbering, no edit
//! since, the same selection, chosen pages and view. If anything moved, the
//! menu closes and nothing runs, so a command never reaches a page the user
//! did not right-click.

use super::*;
use crate::pdf::context_macos::{self as context, Command, ImageMenu, MenuEntry, MenuPick};
use prev_pdf::geometry::Point;
use prev_pdf::sharpen::ImageId;

pub(in crate::pdf) struct OpenMenu {
    /// The click, in window points: the menu's corner.
    pub(in crate::pdf) at: iced::Point,
    pub(in crate::pdf) entries: Vec<MenuEntry>,
    /// The submenu shown in place of the menu, by its row.
    pub(in crate::pdf) drill: Option<usize>,
    target: Target,
    guard: Option<Guard>,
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
    point: Point,
    link: Option<prev_pdf::engine::LinkTarget>,
    capture: Option<Box<ask::Capture>>,
    image: Option<(ImageId, ImageMenu)>,
    /// The selection Look Up shows, and where it shows it.
    text: String,
    lookup: ((f64, f64), f64),
}

struct SplitClick {
    page: usize,
    capture: Option<Box<ask::Capture>>,
    image: Option<(ImageId, ImageMenu)>,
}

/// What a command acts on, as it was when the menu opened.
struct Guard {
    split: bool,
    ticket: prev_pdf::worker::Ticket,
    epoch: u64,
    edits: u64,
    view: Area,
    selection: Option<crate::pdf::viewer::TextSelection>,
    area: Option<(usize, prev_pdf::geometry::Rect)>,
    pages: std::collections::BTreeSet<usize>,
}

impl Guard {
    fn of(viewer: &PdfViewer, split: bool) -> Self {
        Self {
            split,
            ticket: viewer.alive.clone(),
            epoch: viewer.page_map(),
            edits: viewer.edits_sent(),
            view: viewer.view,
            selection: viewer.selection,
            area: viewer.edit.area,
            pages: viewer.selected_pages.clone(),
        }
    }

    fn holds(&self, viewer: &PdfViewer) -> bool {
        self.ticket.is(&viewer.alive)
            && self.epoch == viewer.page_map()
            && self.edits == viewer.edits_sent()
            && self.view == viewer.view
            && self.selection == viewer.selection
            && self.area == viewer.edit.area
            && self.pages == viewer.selected_pages
            && !viewer.page_change_pending()
    }
}

impl PdfWindow {
    /// Whether a right-click menu is open.
    pub fn context_open(&self) -> bool {
        self.context.is_some()
    }

    /// The open menu, drawn over the window at the click.
    pub(super) fn with_context_menu<'a>(&'a self, body: Element<'a, Message>) -> Element<'a, Message> {
        let point = self.context.as_ref().map(|menu| menu.at);
        ui::reading::document::context_overlay(
            body,
            point,
            move || match self.context.as_deref() {
                Some(menu) => context::view(&menu.entries, menu.drill, &|index| self.note_swatch(index)),
                None => space().into(),
            },
            Message::ContextClose,
        )
    }

    /// A note color as the user has set it in the palette.
    fn note_swatch(&self, index: usize) -> prev_pdf::annotation::Rgb {
        let default = markup_ui::palette::NOTES
            .get(index)
            .map_or(prev_pdf::annotation::Rgb::from_channels(prev_store::settings::CREAM_CORAL), |&(c, _)| c);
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

    fn open_menu(&mut self, at: iced::Point, entries: Vec<MenuEntry>, target: Target, guard: Option<Guard>) {
        if entries.iter().all(|entry| entry.picks().is_empty()) {
            self.context = None;
            return;
        }
        self.context = Some(Box::new(OpenMenu {
            at,
            entries,
            drill: None,
            target,
            guard,
        }));
    }

    pub(super) fn close_context_menu(&mut self) {
        self.context = None;
    }

    pub(super) fn drill_context_menu(&mut self, drill: Option<usize>) {
        if let Some(menu) = self.context.as_mut() {
            menu.drill = drill.filter(|&index| {
                matches!(menu.entries.get(index), Some(MenuEntry::Submenu { .. }))
            });
        }
    }

    /// The menu over a note or markup on the page.
    pub(super) fn open_page_note_menu(&mut self, page: usize, (x, y): (f32, f32), annotation: &prev_pdf::annotation::Annotation) {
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
        self.open_menu(at, entries, Target::PageNote { page, id, copy_text, color }, Some(guard));
    }

    /// The page, selection or word menu, once the page's text and display
    /// are at hand.
    pub(super) fn open_page_menu(&mut self, x: f32, y: f32, word_only: bool, capture: Option<Box<ask::Capture>>) {
        use crate::pdf::context_macos::PageMenuActions;
        let Some(viewer) = self.viewer() else {
            return;
        };
        if !viewer.view.contains(x, y) || viewer.page_change_pending() || self.rename_in_progress() {
            return;
        }
        let Some((page, point)) = viewer.layout.hit(x, y) else {
            return;
        };
        let link = viewer.link_at(x, y);
        let copy_link = matches!(&link, Some(prev_pdf::engine::LinkTarget::Uri(_)));
        if capture.as_ref().is_some_and(|c| !c.matches_menu(self)) {
            return;
        }
        let image = if self.image_mode {
            None
        } else {
            capture
                .as_deref()
                .and_then(ask::Capture::figure)
                .map(|id| Self::menu_for_image(viewer, page, id))
                .or_else(|| Self::image_menu(viewer, page, point))
        };
        let actions = PageMenuActions {
            ask: capture.as_ref().map(|c| c.destination.label()),
            image: image.as_ref().map(|(_, menu)| *menu),
            paste: !self.image_mode && crate::paste::can_paste_markup(),
            bookmarked: self.bookmarks.iter().any(|b| b.page == page),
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
        let (text, entries) = context::page_menu(viewer, link.is_some(), copy_link, &actions, word_only);
        let guard = Guard::of(viewer, false);
        let click = PageClick {
            page,
            point,
            link,
            capture,
            image,
            text,
            lookup,
        };
        self.open_menu(at, entries, Target::Page(Box::new(click)), Some(guard));
    }

    /// The menu over the second pane of a split: its figure and Ask.
    pub(super) fn open_split_menu(&mut self, (x, y): (f32, f32), page: usize, capture: Option<Box<ask::Capture>>, image: Option<(ImageId, ImageMenu)>) {
        let Some(split) = self.split_viewer.as_deref() else {
            return;
        };
        let label = capture.as_ref().map(|c| c.destination.label());
        let entries = ImageMenu::split_entries(image.map(|(_, menu)| menu), label);
        let at = self.window_point(split, true, (x, y));
        let guard = Guard::of(split, true);
        self.open_menu(at, entries, Target::Split(Box::new(SplitClick { page, capture, image })), Some(guard));
    }

    /// The menu over a sidebar row, a bookmark, a folder or a toolbar.
    pub fn sidebar_context(&mut self, target: ContextTarget, at: iced::Point) -> Task<Message> {
        self.context = None;
        if self.rename_in_progress() {
            return Task::none();
        }
        let entries = match &target {
            ContextTarget::Bookmark(page) => {
                if !self.bookmarks.iter().any(|bookmark| bookmark.page == *page) {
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
                let bookmarked = self.bookmarks.iter().any(|b| b.page == page);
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
            items.extend([MenuEntry::Divider, context::note_color_entry(annotation.style.color)]);
        }
        items.extend([MenuEntry::Divider, context::delete_entry(&annotation.kind)]);
        Some(items)
    }

    /// Whether what the menu's commands act on is as it was when it opened.
    fn menu_holds(&self, guard: Option<&Guard>) -> bool {
        if self.rename_in_progress() || !self.tab_active {
            return false;
        }
        let Some(guard) = guard else {
            return true;
        };
        let viewer = if guard.split {
            self.split_viewer.as_deref()
        } else {
            self.viewer()
        };
        viewer.is_some_and(|viewer| guard.holds(viewer))
    }

    /// Runs the command chosen from the open menu, which then closes.
    pub(super) fn context_pick(&mut self, pick: MenuPick) -> Task<Message> {
        let Some(menu) = self.context.take() else {
            return Task::none();
        };
        let OpenMenu { entries, target, guard, .. } = *menu;
        // Only a command the menu offered, on what it was offered for.
        if !entries.iter().any(|entry| entry.picks().contains(&pick))
            || !self.menu_holds(guard.as_ref())
        {
            return Task::none();
        }
        match target {
            Target::Page(click) => self.page_pick(*click, pick),
            Target::Split(click) => {
                let SplitClick { page, capture, image } = *click;
                match pick {
                    MenuPick::Page(Command::Ask) => capture.map_or_else(Task::none, |c| c.prepare(self)),
                    MenuPick::Page(Command::Image(action)) => image.map_or_else(Task::none, |(id, _)| {
                        self.image_action(page, id, action, true)
                    }),
                    _ => Task::none(),
                }
            }
            Target::PageNote { page, id, copy_text, color } => self.page_note_pick(page, id, copy_text, color, pick),
            Target::Sidebar(target) => self
                .sidebar_pick(target, pick)
                .map_or_else(Task::none, Task::done),
        }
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
                Task::batch([show, self.update(Message::OpenNoteCustomColor(page, id, initial))])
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
                        let initial = current_color.unwrap_or(prev_pdf::annotation::Rgb::from_channels(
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
                    MenuPick::Page(Command::RotateLeft) => Some(Message::PageAction(PageAction::RotateLeft)),
                    MenuPick::Page(Command::RotateRight) => Some(Message::PageAction(PageAction::RotateRight)),
                    MenuPick::Page(Command::Bookmark | Command::RemoveBookmark) => Some(Message::ToggleBookmark(page)),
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
            ContextTarget::Toolbar | ContextTarget::MarkupToolbar => (pick == MenuPick::CustomizeToolbar)
                .then_some(Message::Customize(Customize::Open)),
        }
    }

    fn page_pick(&mut self, click: PageClick, pick: MenuPick) -> Task<Message> {
        use prev_pdf::annotation::TextMarkup;
        let PageClick { page, point, link, capture, image, text, lookup } = click;
        let MenuPick::Page(command) = pick else {
            return Task::none();
        };
        let message = match command {
            Command::Ask => return capture.map_or_else(Task::none, |c| c.prepare(self)),
            Command::Image(action) => {
                let Some((id, _)) = image else {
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
                let (pos, size) = lookup;
                crate::lookup_macos::show(&text, pos, size);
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
            Command::OpenLink => match link {
                Some(target) => PdfMessage::FollowLink(target),
                None => return Task::none(),
            },
            Command::CopyLink => {
                return match link {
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
                let commit = self.commit_typing();
                let edit_count = self.viewer().unwrap().edits_sent();
                return Task::batch([
                    commit,
                    self.read_markup_clipboard()
                        .map(move |result| Message::PastedOnPage(page, point, edit_count, result)),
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
            Command::RecognizeText | Command::RerecognizeText => PdfMessage::RecognizePageText(page),
            Command::UseNativeText => PdfMessage::UseNativePageText(page),
            Command::Back => PdfMessage::Back,
            Command::Forward => PdfMessage::Forward,
            Command::ZoomIn => PdfMessage::Zoom(Zoom::In),
            Command::ZoomOut => PdfMessage::Zoom(Zoom::Out),
            Command::ActualSize => PdfMessage::Zoom(Zoom::ActualSize),
            Command::ZoomFit => PdfMessage::Zoom(Zoom::FitPage),
            Command::Share => return Task::done(Message::ShowShareMenu),
            Command::Print => return self.update(Message::ReadingShortcut(Action::Print)),
            Command::SearchWeb => {
                let query = self
                    .viewer()
                    .and_then(|viewer| viewer.selected_text())
                    .and_then(|text| crate::portal::web_search_url(&text));
                return match query {
                    Some(url) => Task::perform(crate::portal::open_uri(url), Message::OpenUriFinished),
                    None => Task::none(),
                };
            }
        };
        if matches!(message, PdfMessage::Editing(EditMessage::CreateContextText { .. })) {
            let commit = self.commit_typing();
            return Task::batch([commit, self.viewer_update(message)]);
        }
        self.viewer_update(message)
    }
}
