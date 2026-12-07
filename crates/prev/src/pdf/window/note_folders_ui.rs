//! Sidebar-only organization using durable annotation names.

use super::*;
use crate::ui::reading as bar;
use iced::Rectangle;
use iced::widget::{button, canvas, pin, responsive, text};
use prev_pdf::annotation::Annotation;
use prev_store::note_folders::{self, NoteFolder, NoteFolderStore};

pub(super) struct NoteDrag {
    page: usize,
    id: String,
    start: iced::Point,
    position: iced::Point,
    moving: bool,
    over: Option<Option<u64>>,
}

impl PdfWindow {
    pub fn reload_note_folders(&mut self) {
        self.note_folders.clear();
        let Some(path) = note_folders::default_path() else {
            return;
        };
        match NoteFolderStore::load_from(&path) {
            Ok(store) => self.note_folders = store.get(&self.path).to_vec(),
            Err(error) => self.folder_error(error),
        }
    }

    fn folder_error(&mut self, error: impl std::fmt::Display) {
        self.notice = Some(crate::fl!(
            "notes-folders-save-failed",
            error = error.to_string()
        ));
    }

    fn change_folders(&mut self, change: impl FnOnce(&mut Vec<NoteFolder>)) -> bool {
        let Some(path) = note_folders::default_path() else {
            self.folder_error(crate::fl!("pdf-bookmarks-no-home"));
            return false;
        };
        let result = NoteFolderStore::load_from(&path).and_then(|mut store| {
            let mut folders = store.get(&self.path).to_vec();
            change(&mut folders);
            // Keep memberships for entries that Undo can bring back. Discard
            // missing names from replaced documents on the next folder write.
            if let Some(viewer) = self.viewer()
                && !viewer.has_edits_in_flight()
                && self.notes_current_at == Some(viewer.edits_sent())
            {
                let present: std::collections::HashSet<&str> = self
                    .notes
                    .iter()
                    .flat_map(|(_, notes)| notes)
                    .filter(|note| note.named)
                    .map(|note| note.id.as_str())
                    .collect();
                for folder in &mut folders {
                    folder.notes.retain(|id| {
                        present.contains(id.as_str()) || viewer.edit.history.retains_note(id)
                    });
                }
            }
            store.replace(&self.path, folders.clone());
            store.save_to(&path)?;
            Ok(folders)
        });
        match result {
            Ok(folders) => {
                self.note_folders = folders;
                true
            }
            Err(error) => {
                self.folder_error(error);
                false
            }
        }
    }

    fn named_note(&self, page: usize, id: &str) -> Option<&Annotation> {
        self.notes
            .iter()
            .find(|(p, _)| *p == page)?
            .1
            .iter()
            .find(|note| note.named && note.id == id && Self::note_in_sidebar(note))
    }

    fn note_folder(&self, id: &str) -> Option<u64> {
        self.note_folders
            .iter()
            .find(|folder| folder.notes.iter().any(|note| note == id))
            .map(|folder| folder.id)
    }

    pub fn cancel_note_gesture(&mut self) -> bool {
        let drag = self.note_drag.take().is_some();
        self.editing_note_folder.take().is_some() || drag
    }

    pub(super) fn note_folder_update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::NewNoteFolder => {
                if self.image_mode || self.sidebar != Some(Sidebar::Notes) {
                    return Task::none();
                }
                let mut created = None;
                if self.change_folders(|folders| {
                    let id = folders.iter().map(|folder| folder.id).max().unwrap_or(0) + 1;
                    let first = crate::fl!("notes-folder-default");
                    let name = std::iter::once(first.clone())
                        .chain((2..).map(|index| format!("{first} {index}")))
                        .find(|name| !folders.iter().any(|folder| &folder.name == name))
                        .unwrap_or(first);
                    folders.insert(
                        0,
                        NoteFolder {
                            id,
                            name,
                            collapsed: false,
                            notes: Vec::new(),
                        },
                    );
                    created = Some(id);
                }) && let Some(id) = created
                {
                    return self.note_folder_update(Message::RenameNoteFolder(id));
                }
            }
            Message::ToggleNoteFolder(id) => {
                self.change_folders(|folders| {
                    if let Some(folder) = folders.iter_mut().find(|folder| folder.id == id) {
                        folder.collapsed = !folder.collapsed;
                    }
                });
            }
            Message::RenameNoteFolder(id) => {
                if let Some(folder) = self.note_folders.iter().find(|folder| folder.id == id) {
                    self.editing_note_folder = Some((id, folder.name.clone()));
                    return Task::batch([
                        operation::focus(self.note_folder_input_id.clone()),
                        operation::select_all(self.note_folder_input_id.clone()),
                    ]);
                }
            }
            Message::NoteFolderName(name) => {
                if let Some((_, input)) = &mut self.editing_note_folder {
                    *input = name;
                }
            }
            Message::SaveNoteFolderName => {
                if let Some((id, name)) = self.editing_note_folder.take()
                    && !name.trim().is_empty()
                {
                    self.change_folders(|folders| {
                        if let Some(folder) = folders.iter_mut().find(|folder| folder.id == id) {
                            folder.name = name.trim().to_owned();
                        }
                    });
                }
            }
            Message::DeleteNoteFolder(id) => {
                if self.change_folders(|folders| folders.retain(|folder| folder.id != id))
                    && self
                        .editing_note_folder
                        .as_ref()
                        .is_some_and(|(editing, _)| *editing == id)
                {
                    self.editing_note_folder = None;
                }
            }
            Message::MoveNote(page, id, to) => {
                if self.named_note(page, &id).is_some() && !self.rename_in_progress() {
                    self.change_folders(|folders| {
                        if to.is_some_and(|to| !folders.iter().any(|folder| folder.id == to)) {
                            return;
                        }
                        for folder in folders {
                            folder.notes.retain(|note| note != &id);
                            if Some(folder.id) == to {
                                folder.notes.push(id.clone());
                            }
                        }
                    });
                }
            }
            Message::NoteCardPressed(page, id, position) => {
                if self.named_note(page, &id).is_some() {
                    self.note_drag = Some(NoteDrag {
                        page,
                        id,
                        start: position,
                        position,
                        moving: false,
                        over: None,
                    });
                }
            }
            Message::NoteDragMoved(point) => {
                if let Some(drag) = &mut self.note_drag {
                    drag.position = point;
                    drag.moving |= drag.start.distance(point) > 4.;
                }
            }
            Message::NoteFolderHovered(target, entered) => {
                if let Some(drag) = &mut self.note_drag {
                    if entered {
                        drag.over = Some(target);
                    } else if drag.over == Some(target) {
                        drag.over = None;
                    }
                }
            }
            Message::NoteCardReleased(page, id) => {
                if self
                    .note_drag
                    .as_ref()
                    .is_some_and(|drag| !drag.moving && drag.page == page && drag.id == id)
                {
                    self.note_drag = None;
                    return self.update(Message::ToggleNoteExpanded(page, id));
                }
            }
            Message::NoteDragReleased => {
                if let Some(drag) = self.note_drag.take()
                    && drag.moving
                    && let Some(target) = drag.over
                {
                    return self.note_folder_update(Message::MoveNote(drag.page, drag.id, target));
                }
            }
            _ => {}
        }
        Task::none()
    }

    #[cfg(target_os = "macos")]
    pub(super) fn folder_context(&self, surface: usize, id: u64) -> Option<Message> {
        use crate::pdf::context_macos::{self, MenuEntry, MenuPick};
        self.note_folders
            .iter()
            .any(|folder| folder.id == id)
            .then_some(())?;
        match context_macos::show(
            surface,
            &[
                MenuEntry::item(MenuPick::RenameFolder, crate::fl!("notes-folder-rename")),
                MenuEntry::item(
                    MenuPick::DeleteFolder,
                    crate::fl!("notes-folder-delete-action"),
                ),
            ],
        )? {
            MenuPick::RenameFolder => Some(Message::RenameNoteFolder(id)),
            MenuPick::DeleteFolder => Some(Message::DeleteNoteFolder(id)),
            _ => None,
        }
    }

    #[cfg(target_os = "macos")]
    pub(super) fn note_folder_menu(
        &self,
        annotation: &Annotation,
        items: &mut Vec<crate::pdf::context_macos::MenuEntry>,
    ) {
        use crate::pdf::context_macos::{MenuEntry, MenuPick};
        if !annotation.named || self.note_folders.is_empty() {
            return;
        }
        let current = self.note_folder(&annotation.id);
        let mut folders: Vec<_> = self
            .note_folders
            .iter()
            .map(|folder| {
                MenuEntry::check(
                    MenuPick::MoveNote(Some(folder.id)),
                    folder.name.clone(),
                    current == Some(folder.id),
                )
            })
            .collect();
        folders.push(MenuEntry::Divider);
        folders.push(MenuEntry::check(
            MenuPick::MoveNote(None),
            crate::fl!("notes-folder-none"),
            current.is_none(),
        ));
        items.push(MenuEntry::Submenu {
            label: crate::fl!("notes-move-folder"),
            items: folders,
        });
    }

    pub(super) fn note_folder_button(&self) -> Element<'_, Message> {
        component::tip(
            button(container(folder_icon(16., true)).center(26))
                .padding(0)
                .on_press(Message::NewNoteFolder)
                .style(|theme, status| sidebar_cards::control_style(theme, status, true)),
            crate::fl!("notes-new-folder"),
        )
    }

    pub(super) fn is_note_dragged(&self, page: usize, id: &str) -> bool {
        self.note_drag
            .as_ref()
            .is_some_and(|drag| drag.moving && drag.page == page && drag.id == id)
    }

    pub(super) fn note_drop_outside_folder(&self) -> Option<Element<'_, Message>> {
        let drag = self.note_drag.as_ref()?;
        if !drag.moving || self.note_folder(&drag.id).is_none() {
            return None;
        }
        let over = drag.over == Some(None);
        let target = container(text(crate::fl!("notes-folder-unfile")).size(11.5))
            .center_y(30)
            .padding([0, 8])
            .width(Fill)
            .style(move |theme| {
                container::Style::default()
                    .color(bar::paper_hint(theme))
                    .background(if over {
                        bar::document::selected(theme)
                    } else {
                        Color::TRANSPARENT
                    })
                    .border(iced::border::rounded(8))
            });
        let target =
            iced::widget::stack![target, canvas(UnfileOutline(over)).width(Fill).height(Fill)];
        Some(
            mouse_area(target)
                .on_enter(Message::NoteFolderHovered(None, true))
                .on_exit(Message::NoteFolderHovered(None, false))
                .into(),
        )
    }

    pub(super) fn note_folder_header<'a>(
        &'a self,
        folder: &'a NoteFolder,
        count: usize,
    ) -> Element<'a, Message> {
        let id = folder.id;
        let over = self
            .note_drag
            .as_ref()
            .is_some_and(|drag| drag.moving && drag.over == Some(Some(id)));
        let editing = self
            .editing_note_folder
            .as_ref()
            .filter(|(edited, _)| *edited == id);
        let name: Element<'_, Message> = if let Some((_, draft)) = editing {
            text_input("", draft)
                .id(self.note_folder_input_id.clone())
                .size(12.5)
                .padding([3, 6])
                .on_input(Message::NoteFolderName)
                .on_submit(Message::SaveNoteFolderName)
                .into()
        } else {
            let name = responsive(move |size| {
                let label = fit_folder_name(&folder.name, size.width);
                text(label)
                    .size(12.5)
                    .wrapping(text::Wrapping::None)
                    .style(|theme| text::Style {
                        color: Some(bar::title(theme)),
                    })
                    .into()
            })
            .width(Fill)
            .height(Length::Shrink);
            mouse_area(name)
                .on_double_click(Message::RenameNoteFolder(id))
                .into()
        };
        let actions = sidebar_cards::Actions::default();
        let disclosure = if folder.collapsed {
            Icon::ChevronRight
        } else {
            Icon::ExpandMore
        };
        let glyph: Element<'_, Message> = if folder.collapsed {
            folder_icon(15., false).into()
        } else {
            icon::icon(Icon::FolderOpen, 15).into()
        };
        let row = row![
            container(icon::icon(disclosure, 14)).width(16),
            glyph,
            name,
            text(count.to_string()).size(11).style(|theme| text::Style {
                color: Some(bar::paper_hint(theme))
            }),
            row![
                actions.icon(
                    Icon::Edit,
                    crate::fl!("notes-folder-rename"),
                    Message::RenameNoteFolder(id),
                    22.
                ),
                actions.icon(
                    Icon::Delete,
                    crate::fl!("notes-folder-delete"),
                    Message::DeleteNoteFolder(id),
                    22.
                ),
            ],
        ]
        .spacing(6)
        .align_y(Center);
        let row = actions.folder(
            row,
            over,
            editing.is_none().then_some(Message::ToggleNoteFolder(id)),
        );
        let row = mouse_area(row)
            .on_enter(Message::NoteFolderHovered(Some(id), true))
            .on_exit(Message::NoteFolderHovered(Some(id), false));
        #[cfg(target_os = "macos")]
        return crate::pdf::context_macos::area(
            row.into(),
            self.modifiers,
            Message::SidebarContext(ContextTarget::Folder(id)),
        );
        #[cfg(not(target_os = "macos"))]
        row.into()
    }

    pub(super) fn note_drag_layer(&self) -> Option<Element<'_, Message>> {
        let drag = self.note_drag.as_ref()?;
        let layer = canvas(TrackDrag).width(Fill).height(Fill);
        if !drag.moving {
            return Some(layer.into());
        }
        let note = self.named_note(drag.page, &drag.id)?;
        let viewer = self.viewer()?;
        let card = super::markup_ui::note_entry(
            self,
            viewer,
            (drag.page, drag.id.clone()),
            note,
            false,
            super::markup_ui::NoteCardMode::Ghost,
        );
        let card = container(card)
            .width((self.sidebar_width.value - 24.).max(100.))
            .style(bar::note_ghost_surface);
        let at = drag.position;
        Some(
            iced::widget::stack![
                layer,
                pin(card)
                    .x(at.x + 10.)
                    .y(at.y + 10.)
                    .width(Fill)
                    .height(Fill)
            ]
            .into(),
        )
    }
}

pub(super) fn note_gesture<'a>(
    content: Element<'a, Message>,
    page: usize,
    id: String,
) -> Element<'a, Message> {
    let hit = canvas(CardPress { page, id }).height(Fill).width(Fill);
    iced::widget::stack![content].push_under(hit).into()
}

struct CardPress {
    page: usize,
    id: String,
}

#[derive(Default)]
struct CardPressState {
    position: Option<iced::Point>,
    last_click: Option<iced::advanced::mouse::click::Click>,
}

impl canvas::Program<Message> for CardPress {
    type State = CardPressState;

    fn update(
        &self,
        state: &mut Self::State,
        event: &iced::Event,
        bounds: Rectangle,
        cursor: iced::mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        use iced::advanced::mouse::click::{Click, Kind};
        use iced::mouse::{Button, Event};
        let iced::Event::Mouse(event) = event else {
            return None;
        };
        match event {
            Event::CursorMoved { position: at } => {
                state.position = Some(*at);
                None
            }
            Event::ButtonPressed(Button::Left) if cursor.is_over(bounds) => {
                let at = state.position.or(cursor.position())?;
                let click = Click::new(at, Button::Left, state.last_click);
                state.last_click = Some(click);
                if matches!(click.kind(), Kind::Double) {
                    return Some(
                        canvas::Action::publish(Message::EditSidebarNote(
                            self.page,
                            self.id.clone(),
                        ))
                        .and_capture(),
                    );
                }
                Some(
                    canvas::Action::publish(Message::NoteCardPressed(
                        self.page,
                        self.id.clone(),
                        at,
                    ))
                    .and_capture(),
                )
            }
            Event::ButtonReleased(Button::Left) if cursor.is_over(bounds) => Some(
                canvas::Action::publish(Message::NoteCardReleased(self.page, self.id.clone())),
            ),
            _ => None,
        }
    }

    fn draw(
        &self,
        _: &Self::State,
        _: &iced::Renderer,
        _: &iced::Theme,
        _: Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        Vec::new()
    }
}

struct UnfileOutline(bool);

impl canvas::Program<Message> for UnfileOutline {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &iced::Renderer,
        theme: &iced::Theme,
        bounds: Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let outline = canvas::Path::rounded_rectangle(
            iced::Point::new(0.75, 0.75),
            iced::Size::new((bounds.width - 1.5).max(0.), (bounds.height - 1.5).max(0.)),
            8.0.into(),
        );
        let stroke = if self.0 {
            canvas::Stroke::default()
                .with_width(1.5)
                .with_color(bar::accent(theme))
        } else {
            canvas::Stroke {
                line_dash: canvas::LineDash {
                    segments: &[3., 3.],
                    offset: 0,
                },
                ..canvas::Stroke::default().with_color(bar::search_outline(theme))
            }
        };
        frame.stroke(&outline, stroke);
        vec![frame.into_geometry()]
    }
}

struct TrackDrag;

impl canvas::Program<Message> for TrackDrag {
    type State = ();

    fn update(
        &self,
        _: &mut (),
        event: &iced::Event,
        _: Rectangle,
        _: iced::mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        match event {
            iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
                Some(canvas::Action::publish(Message::NoteDragMoved(*position)))
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        _: &(),
        _: &iced::Renderer,
        _: &iced::Theme,
        _: Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        Vec::new()
    }
}

fn fit_folder_name(name: &str, width: f32) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    let measure = |text| ui::font::measure(text, Type::BodySmall) * (12.5 / 12.);
    if measure(name) <= width {
        return name.to_owned();
    }
    let remaining = width - measure("…");
    let end = name
        .grapheme_indices(true)
        .map(|(i, grapheme)| i + grapheme.len())
        .take_while(|&end| measure(&name[..end]) <= remaining)
        .last()
        .unwrap_or(0);
    format!("{}…", &name[..end])
}

fn folder_icon(size: f32, add: bool) -> canvas::Canvas<FolderIcon, Message> {
    canvas(FolderIcon(add)).width(size).height(size)
}

struct FolderIcon(bool);

impl canvas::Program<Message> for FolderIcon {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &iced::Renderer,
        theme: &iced::Theme,
        bounds: Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        use canvas::{Frame, Path, Stroke};
        let mut frame = Frame::new(renderer, bounds.size());
        frame.scale(bounds.width / 16.);
        let at = iced::Point::new;
        let folder = Path::new(|path| {
            path.move_to(at(1.4, 3.));
            path.line_to(at(6.5, 3.));
            path.line_to(at(8., 5.));
            path.line_to(at(14.6, 5.));
            path.line_to(at(14.6, 13.));
            path.line_to(at(1.4, 13.));
            path.close();
        });
        let stroke = Stroke::default()
            .with_color(bar::ink(theme))
            .with_width(1.2);
        frame.stroke(&folder, stroke);
        if self.0 {
            frame.stroke(&Path::line(at(5.5, 9.), at(10.5, 9.)), stroke);
            frame.stroke(&Path::line(at(8., 6.5), at(8., 11.5)), stroke);
        }
        vec![frame.into_geometry()]
    }
}
