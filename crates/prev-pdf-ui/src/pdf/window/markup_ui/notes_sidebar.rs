use super::{column, *};

fn fetch_page_annotation(
    viewer: &PdfViewer,
    page: usize,
    id: String,
    make: impl FnOnce(Option<Box<Annotation>>) -> Message + Send + 'static,
) -> Task<Message> {
    let markup = viewer.handle.markup(page);
    Task::perform(
        async move {
            let annotation = prev_pdf::worker::flatten(markup.await)
                .ok()
                .and_then(|markup| markup.annotations.into_iter().find(|note| note.id == id))
                .map(Box::new);
            make(annotation)
        },
        |message| message,
    )
}

fn redactions(notes: &[Annotation]) -> usize {
    notes.iter().filter(|a| a.kind == Kind::Redact).count()
}

impl PdfWindow {
    pub(in crate::pdf::window) fn replace_notes(
        &mut self,
        edits: u64,
        notes: prev_pdf::worker::DocumentAnnotations,
    ) {
        self.redaction_marks = notes.iter().map(|(_, page)| redactions(page)).sum();
        self.expanded_notes.retain(|(page, id)| {
            notes
                .iter()
                .any(|(index, items)| index == page && items.iter().any(|a| a.id == *id))
        });
        self.notes = notes;
        self.notes_current_at = Some(edits);
    }

    /// Patch a complete, consecutive snapshot. With a gap, a page command
    /// or a shared history, ask the worker for the complete list as usual.
    pub(in crate::pdf::window) fn notes_after_edit(
        &mut self,
        page: Option<usize>,
    ) -> Task<Message> {
        let Some(page) = page else {
            return self.load_notes();
        };
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        let Some(markup) = viewer.markup.get(&page) else {
            return self.load_notes();
        };
        let items = &markup.annotations;
        let at = match self.notes.binary_search_by_key(&page, |(p, _)| *p) {
            Ok(at) => {
                self.redaction_marks -= redactions(&self.notes[at].1);
                self.notes.remove(at);
                at
            }
            Err(at) => at,
        };
        if !items.is_empty() {
            self.redaction_marks += redactions(items);
            self.notes.insert(at, (page, items.clone()));
        }
        self.expanded_notes
            .retain(|(p, id)| *p != page || items.iter().any(|a| a.id == *id));
        self.notes_current_at = Some(viewer.edits_sent());
        Task::none()
    }

    fn can_edit_page_note(&self, page: usize) -> bool {
        !self.rename_in_progress()
            && self
                .viewer()
                .is_some_and(|viewer| !viewer.page_change_pending() && page < viewer.page_count())
    }

    /// Reloads the notes sidebar when it shows.
    pub(in crate::pdf::window) fn load_notes(&self) -> Task<Message> {
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        // Listing every page's annotations can be slow, so only while
        // something shows them: the notes sidebar, the markup bar with
        // its count of redaction marks, or the Page Tools submenu.
        if self.sidebar != Some(Sidebar::Notes)
            && !self.markup_bar
            && self.export_dialog.is_none()
            && self.menu != Some(Menu::Pages)
        {
            return Task::none();
        }
        let edits = viewer.edits_sent();
        let generation = self.viewer_generation;
        Task::perform(
            viewer.handle.all_annotations(),
            move |result| match prev_pdf::worker::flatten(result) {
                Ok(notes) => Message::NotesLoaded(generation, edits, notes),
                Err(error) => Message::NotesLoadFailed(generation, error.describe()),
            },
        )
    }

    pub(in crate::pdf::window) fn delete_note(&mut self, page: usize, id: String) -> Task<Message> {
        if self.rename_in_progress() {
            return Task::none();
        }
        let known = self
            .notes
            .iter()
            .any(|(p, notes)| *p == page && notes.iter().any(|note| note.id == id));
        let Some(viewer) = self.viewer_mut() else {
            return Task::none();
        };
        if viewer.page_change_pending() {
            return Task::none();
        }
        if viewer
            .edit
            .text
            .as_ref()
            .is_some_and(|edit| edit.page == page && edit.annotation.id == id)
        {
            viewer.edit.selected = Some((page, id));
            return self.update(Message::Edit(EditMessage::Delete));
        }
        if known
            || viewer
                .annotation(page, &id)
                .is_some_and(|a| a.kind.is_editable())
        {
            let task = viewer.remove_annotation(page, &id);
            return self.viewer_task(task);
        }
        Task::none()
    }

    /// Both note menus can start editing without a press on the canvas.
    /// Cancel Find at the user's choice, before a sidebar lookup can wait.
    fn begin_note_edit(&mut self, page: usize, id: &str) -> Option<Task<Message>> {
        let viewer = self.viewer_mut()?;
        viewer.search.cancel_pending_jump();
        let edit = viewer.edit.text.as_ref()?;
        (edit.page == page && edit.annotation.id == id)
            .then(|| operation::focus(self.text_editor_id.clone()))
    }

    pub(in crate::pdf::window) fn edit_page_note(
        &mut self,
        page: usize,
        id: &str,
    ) -> Task<Message> {
        if let Some(focus) = self.begin_note_edit(page, id) {
            return focus;
        }
        let commit = self.commit_typing();
        let Some(viewer) = self.viewer_mut() else {
            return commit;
        };
        if let Some(annotation) = viewer.annotation(page, id).cloned()
            && viewer.open_text(page, &annotation)
        {
            self.search_focused = false;
            return Task::batch([commit, operation::focus(self.text_editor_id.clone())]);
        }
        commit
    }

    pub(in crate::pdf::window) fn note_in_sidebar(annotation: &Annotation) -> bool {
        annotation.kind.is_editable()
    }

    pub(super) fn show_annotation(&mut self, page: usize, id: &str) -> Task<Message> {
        let Some(viewer) = self.viewer() else {
            return Task::none();
        };
        let point = viewer
            .annotation(page, id)
            .or_else(|| {
                self.notes
                    .iter()
                    .find(|(index, _)| *index == page)
                    .and_then(|(_, notes)| notes.iter().find(|note| note.id == id))
            })
            .map(|note| prev_pdf::geometry::Point::new(0., (note.rect.y0 - 72.).max(0.)));
        self.expanded_notes.clear();
        self.expanded_notes.insert((page, id.to_owned()));
        if let Some(viewer) = self.viewer_mut() {
            viewer.edit.selected = Some((page, id.to_owned()));
        }
        self.viewer_update(PdfMessage::GoTo { page, point })
    }

    pub(super) fn apply_note_color(
        &mut self,
        page: usize,
        id: String,
        color: Rgb,
    ) -> Task<Message> {
        if !self.can_edit_page_note(page) {
            return Task::none();
        }
        self.note_color_ticket = self.note_color_ticket.wrapping_add(1);
        let ticket = self.note_color_ticket;
        self.latest_note_color
            .insert((page, id.clone()), (ticket, color));
        // Optimistically reflect the chosen colour in the sidebar snapshot immediately.
        if let Some((_, notes)) = self.notes.iter_mut().find(|(p, _)| *p == page)
            && let Some(note) = notes.iter_mut().find(|n| n.id == id)
        {
            note.style.color = Some(color);
        }
        if self
            .viewer()
            .and_then(|viewer| viewer.annotation(page, &id))
            .is_some()
        {
            return self.viewer_update(PdfMessage::Editing(EditMessage::SetNoteColor {
                page,
                id,
                color,
            }));
        }
        // Off-screen page not cached yet: ask the PDF worker for the exact annotation,
        // and count this accepted edit as pending until NoteColorReady lands so Close,
        // Quit, Export, Print and native Share all wait for it.
        let Some(viewer) = self.viewer() else {
            return Task::none();
        };
        let task_id = id.clone();
        let task = fetch_page_annotation(viewer, page, id, move |annotation| {
            Message::NoteColorReady {
                page,
                id: task_id,
                color,
                ticket,
                annotation,
            }
        });
        self.pending_note_colors += 1;
        task
    }

    pub(super) fn edit_sidebar_note(&mut self, page: usize, id: String) -> Task<Message> {
        if !self.can_edit_page_note(page) {
            return Task::none();
        }
        self.note_color_strip = None;
        self.note_custom_picker = None;
        if let Some(focus) = self.begin_note_edit(page, &id) {
            return focus;
        }
        let commit = self.commit_typing();
        // Edit in place without jumping or scrolling the user away from their reading page.
        self.expanded_notes.clear();
        self.expanded_notes.insert((page, id.clone()));
        let Some(viewer) = self.viewer_mut() else {
            return commit;
        };
        viewer.edit.selected = Some((page, id.clone()));
        if !viewer.has_edits_in_flight()
            && let Some(annotation) = viewer.annotation(page, &id).cloned()
        {
            viewer.open_text(page, &annotation);
            return Task::batch([commit, operation::focus(self.text_editor_id.clone())]);
        }
        let edit_count = viewer.edits_sent();
        let task_id = id.clone();
        let open = fetch_page_annotation(viewer, page, id, move |annotation| {
            Message::SidebarNoteReady {
                page,
                id: task_id,
                edit_count,
                annotation,
            }
        });
        Task::batch([commit, open])
    }

    pub(in crate::pdf::window) fn notes_view<'a>(
        &'a self,
        viewer: &'a PdfViewer,
    ) -> Element<'a, Message> {
        let all_notes: Vec<_> = self
            .notes
            .iter()
            .flat_map(|(page, notes)| {
                notes
                    .iter()
                    .filter(|annotation| Self::note_in_sidebar(annotation))
                    .map(move |note| (*page, note))
            })
            .collect();
        let total_count = all_notes.len();
        if total_count == 0 && self.note_folders.is_empty() {
            return component::empty_state(
                Icon::StickyNote,
                crate::fl!("markup-notes-empty"),
                crate::fl!("markup-notes-empty-hint"),
            );
        }
        let notes: Vec<_> = all_notes
            .iter()
            .copied()
            .filter(|(_, note)| self.note_filter.matches(&note.kind))
            .collect();
        let shown_count = notes.len();
        let card = |page, annotation: &'a Annotation| {
            let id = annotation.id.clone();
            let expanded = self.expanded_notes.contains(&(page, id.clone()));
            let mode = if self.is_note_dragged(page, &id) {
                NoteCardMode::Dimmed
            } else {
                NoteCardMode::Normal
            };
            let card = note_entry(self, viewer, (page, id.clone()), annotation, expanded, mode);
            crate::pdf::context_macos::area(
                card,
                self.modifiers,
                super::super::ContextTarget::Note(page, id),
            )
        };
        let mut rows = column![].spacing(4);
        let mut filed = std::collections::HashSet::new();
        for folder in &self.note_folders {
            let entries: Vec<_> = notes
                .iter()
                .copied()
                .filter(|(_, note)| {
                    note.named && folder.notes.contains(&note.id) && filed.insert(note.id.as_str())
                })
                .collect();
            if self.note_filter != super::super::NoteFilter::All && entries.is_empty() {
                continue;
            }
            rows = rows.push(self.note_folder_header(folder, entries.len()));
            if !folder.collapsed {
                rows = rows.extend(entries.into_iter().map(|(page, note)| {
                    container(card(page, note))
                        .padding(iced::Padding::ZERO.left(14))
                        .width(Fill)
                        .into()
                }));
            }
        }
        rows = rows.extend(
            notes
                .into_iter()
                .filter(|(_, note)| !note.named || !filed.contains(note.id.as_str()))
                .map(|(page, note)| card(page, note)),
        );
        if shown_count == 0 && self.note_filter != super::super::NoteFilter::All {
            let clear_filter = iced::widget::button(
                container(text("Show All").size(12))
                    .padding([4, 10])
                    .align_y(Center),
            )
            .padding(0)
            .on_press(Message::SetNoteFilter(super::super::NoteFilter::All))
            .style(|theme, status| bar::choice_style(theme, status, false));
            rows = rows.push(
                container(
                    column![
                        text(format!(
                            "No {} on this PDF",
                            self.note_filter.label().to_lowercase()
                        ))
                        .size(12)
                        .style(hint_style),
                        clear_filter,
                    ]
                    .spacing(8)
                    .align_x(Center),
                )
                .width(Fill)
                .padding([24, 12])
                .center_x(Fill),
            );
        }
        if let Some(target) = self.note_drop_outside_folder() {
            rows = rows.push(target);
        }
        let count = if self.note_filter == super::super::NoteFilter::All {
            total_count
        } else {
            shown_count
        };
        let filter_trigger = iced::widget::button(
            row![
                text(format!("{} ({count})", self.note_filter.label()))
                    .size(12)
                    .wrapping(text::Wrapping::None)
                    .font(medium()),
                bar::sf_symbol(
                    "chevron.down",
                    Icon::ExpandMore,
                    9.5,
                    12,
                    true,
                    bar::SymbolTint::Hint,
                ),
            ]
            .height(Fill)
            .spacing(6)
            .align_y(Center),
        )
        .height(NOTE_ACTION_SIZE)
        .padding([0, 8])
        .on_press(Message::ToggleNoteFilter)
        .style(|theme, status| {
            let mut style = bar::menu_row_style(theme, status, false);
            style.text_color = bar::title(theme);
            style
        });
        let filter_menu = self.note_filter_open.then(|| {
            let items = super::super::NoteFilter::ALL.into_iter().map(|option| {
                let count_for = all_notes
                    .iter()
                    .filter(|(_, note)| option.matches(&note.kind))
                    .count();
                let active = self.note_filter == option;
                let check: Element<'_, Message> = if active {
                    bar::sf_symbol(
                        "checkmark",
                        Icon::Check,
                        11.0,
                        14,
                        true,
                        bar::SymbolTint::Active,
                    )
                } else {
                    space().width(14).into()
                };
                iced::widget::button(
                    row![
                        container(check).center_x(16).center_y(16),
                        text(option.label()).size(12.5),
                        space::horizontal(),
                        text(format!("{count_for}")).size(11).style(hint_style),
                    ]
                    .height(Fill)
                    .spacing(6)
                    .align_y(Center),
                )
                .width(Fill)
                .height(28)
                .padding([0, 8])
                .style(move |theme, status| bar::menu_row_style(theme, status, active))
                .on_press(Message::SetNoteFilter(option))
                .into()
            });
            container(
                iced::widget::Column::with_children(items)
                    .spacing(2)
                    .width(196),
            )
            .padding(5)
            .style(bar::menu_surface)
            .into()
        });
        let filter = ui::popover::popover(filter_trigger, filter_menu, Message::ToggleNoteFilter);
        let actions: Element<'_, Message> = if self.image_mode {
            space().into()
        } else {
            self.note_actions_button(total_count)
        };
        let utility = container(
            row![filter, space::horizontal(), actions]
                .width(Fill)
                .align_y(Center),
        )
        .width(Fill)
        .height(NOTE_UTILITY_ROW)
        .align_y(Center)
        .padding(iced::Padding {
            top: 4.0,
            right: 8.0,
            bottom: 0.0,
            left: 6.0,
        });
        let list =
            self.sidebar_scroll(component::scroll(rows.padding(12).width(Fill)).height(Fill));
        column![utility, list].into()
    }

    /// The Notes sidebar's 28-point "…" button and its Markup Actions menu:
    /// "New Folder…", a divider, then "Delete All…", which still asks for
    /// confirmation before removing anything.
    fn note_actions_button(&self, total_count: usize) -> Element<'_, Message> {
        let open = self.note_actions_open;
        let anchor = bar::hover(
            iced::widget::button(
                container(bar::sf_symbol(
                    "ellipsis",
                    Icon::MoreVert,
                    13.0,
                    16,
                    false,
                    bar::SymbolTint::Ink,
                ))
                .center(NOTE_ACTION_SIZE),
            )
            .width(NOTE_ACTION_SIZE)
            .height(NOTE_ACTION_SIZE)
            .padding(0)
            .on_press(Message::NoteActions(!open))
            .style(move |theme, status| bar::menu_row_style(theme, status, open)),
            crate::fl!("markup-actions"),
        );
        let menu = open.then(|| {
            let item = |label: String, message: Option<Message>| -> Element<'_, Message> {
                iced::widget::button(
                    container(text(label).size(13).wrapping(text::Wrapping::None))
                        .height(Fill)
                        .align_y(Center),
                )
                .width(Fill)
                .height(28)
                .padding([0, 8])
                .on_press_maybe(message)
                .style(|theme, status| bar::menu_row_style(theme, status, false))
                .into()
            };
            container(
                column![
                    item(
                        crate::fl!("markup-actions-new-folder"),
                        Some(Message::NewNoteFolder)
                    ),
                    container(hairline_h(bar::hairline)).padding([4, 8]),
                    item(
                        crate::fl!("markup-actions-delete-all"),
                        (total_count > 0).then_some(Message::ClearNotes)
                    ),
                ]
                .width(Fill),
            )
            .padding(6)
            .width(Fill)
            .style(bar::menu_surface)
            .into()
        });
        bar::popover::anchored_popover(
            anchor,
            menu,
            bar::popover::Placement::BelowEnd { width: 200. },
            true,
            Message::NoteActions(false),
        )
    }
}

pub(super) fn note_pin_color(annotation: &Annotation) -> Rgb {
    annotation.style.color.unwrap_or(Rgb::CREAM_CORAL)
}

pub(super) fn note_row_tint(annotation: &Annotation, theme: &Theme) -> Color {
    annotation
        .style
        .color
        .map(to_color)
        .unwrap_or_else(|| Scheme::of(theme).on_surface_variant)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::pdf::window) enum NoteCardMode {
    Normal,
    Dimmed,
    Ghost,
}

pub(in crate::pdf::window) fn note_entry<'a>(
    window: &'a PdfWindow,
    viewer: &'a PdfViewer,
    key: (usize, String),
    annotation: &'a Annotation,
    expanded: bool,
    mode: NoteCardMode,
) -> Element<'a, Message> {
    let (page, id) = key;
    let (glyph, fallback) = note_kind(&annotation.kind);
    let title = crate::pdf::viewer::editing::note_title(annotation);
    let titled = !title.is_empty();
    let marker: Element<'a, Message> = if annotation.kind == Kind::Note {
        let pin_rgb = note_pin_color(annotation);
        let pin = crate::pdf::overlay::note_glyph(pin_rgb);
        if mode == NoteCardMode::Ghost {
            pin
        } else {
            let strip_open = window
                .note_color_strip
                .as_ref()
                .is_some_and(|(p, nid)| *p == page && nid == &id);
            let picker_state = window
                .note_custom_picker
                .as_ref()
                .filter(|(p, nid, _)| *p == page && nid == &id)
                .map(|(_, _, s)| s);
            let dot_btn = bar::hover(
                iced::widget::button(container(pin).center_x(20).center_y(20))
                    .width(20)
                    .height(20)
                    .padding(0)
                    .style(|theme, status| bar::choice_style(theme, status, false))
                    .on_press(Message::ToggleNoteColorStrip(page, id.clone())),
                crate::fl!("notes-change-color"),
            );
            let strip_content = strip_open.then(|| {
                let panel = options::color_strip(
                    window,
                    options::SwatchStrip {
                        palette: ColorPalette::Note,
                        swatches: &palette::NOTES,
                        current: pin_rgb,
                        note: false,
                        diameter: 16.0,
                        cell: 24.0,
                        ring: 1.5,
                        spacing: 2.0,
                        divider: false,
                        spectrum_inner: 16.0,
                        allow_replace: false,
                        picker: picker_state,
                        open_picker: Message::OpenNoteCustomColor(page, id.clone(), pin_rgb),
                        picker_action: Message::NoteCustomColorAction,
                    },
                    |_, color| Message::SetNoteColor(page, id.clone(), color),
                );
                container(panel)
                    .padding(8)
                    .style(|theme| {
                        let mut style = bar::menu_surface(theme);
                        style.border.radius = 12.0.into();
                        style
                    })
                    .into()
            });
            ui::popover::popover(dot_btn, strip_content, Message::CloseNoteColorStrip)
        }
    } else {
        icon::icon(glyph, 16)
            .style(move |theme| text::Style {
                color: Some(note_row_tint(annotation, theme)),
            })
            .into()
    };
    let body: Element<'_, Message> = if annotation.contents.trim().is_empty() {
        snippet_line(fallback, titled).style(hint_style).into()
    } else if expanded {
        snippet_line(annotation.contents.as_str(), titled)
            .wrapping(text::Wrapping::WordOrGlyph)
            .into()
    } else {
        responsive(move |size| {
            iced::widget::lazy(
                (
                    &annotation.contents,
                    size.width.to_bits(),
                    titled,
                    crate::fl!("reading-note-more"),
                ),
                move |_| note_snippet(&annotation.contents, size.width, titled),
            )
            .into()
        })
        .width(Fill)
        .height(Length::Shrink)
        .into()
    };
    let body: Element<'_, Message> = if titled {
        column![
            note_line(title)
                .font(semibold())
                .wrapping(text::Wrapping::Word),
            body
        ]
        .into()
    } else {
        body
    };
    let selected = viewer
        .edit
        .selected
        .as_ref()
        .is_some_and(|(index, selected)| *index == page && selected == &id);
    if mode == NoteCardMode::Ghost {
        let page = text(crate::fl!(
            "markup-notes-page",
            page = viewer.page_label(page)
        ))
        .size(11)
        .style(hint_style);
        return container(
            row![
                marker,
                column![body, container(page).center_y(22).padding([0, 6])]
                    .width(Fill)
                    .spacing(2)
            ]
            .spacing(10),
        )
        .padding(iced::Padding {
            top: 8.,
            right: 6.,
            bottom: 8.,
            left: 10.,
        })
        .width(Fill)
        .into();
    }
    let actions = sidebar_cards::Actions::default();
    let edit = match annotation.kind {
        Kind::Note => Some(crate::fl!("reading-edit-note")),
        Kind::FreeText => Some(crate::fl!("reading-edit-text")),
        _ => None,
    }
    .map_or_else(
        || space().width(22).into(),
        |tip| {
            actions.icon(
                Icon::Edit,
                tip,
                Message::EditSidebarNote(page, id.clone()),
                22.,
            )
        },
    );
    let page_label = viewer.page_label(page);
    let chevron = std::rc::Rc::new(std::cell::Cell::new(false));
    let show_chevron = chevron.clone();
    let link = component::tip(
        iced::widget::button(
            row![
                text(crate::fl!("markup-notes-page", page = page_label.as_str())).size(11),
                icon::icon(Icon::ChevronRight, 10).style(move |theme| text::Style {
                    color: Some(bar::accent(theme).scale_alpha(if chevron.get() {
                        1.
                    } else {
                        0.
                    })),
                }),
            ]
            .spacing(2)
            .align_y(Center),
        )
        .on_press(Message::ShowAnnotation(page, id.clone()))
        .padding(iced::Padding {
            top: 2.0,
            right: 6.0,
            bottom: 2.0,
            left: 0.0,
        })
        .style(move |theme, status| {
            show_chevron.set(status != iced::widget::button::Status::Active);
            let mut style = sidebar_cards::control_style(theme, status, true);
            style.text_color = if status == iced::widget::button::Status::Active {
                bar::paper_hint(theme)
            } else {
                bar::accent(theme)
            };
            style
        }),
        crate::fl!("reading-go-to-note-page", page = page_label),
    );
    let delete = actions.icon(
        Icon::Close,
        note_delete_label(&annotation.kind),
        Message::DeleteNote(page, id.clone()),
        22.,
    );
    let meta = sidebar_cards::meta(link, edit, delete);
    let content = row![marker, column![body, meta].width(Fill).spacing(2)].spacing(10);
    let content: Element<'_, Message> = if annotation.named {
        note_folders_ui::note_gesture(content.into(), page, id.clone())
    } else {
        content.into()
    };
    let content = actions.card(
        content,
        expanded || selected,
        expanded || selected,
        Some(Message::ToggleNoteExpanded(page, id)),
    );
    if mode == NoteCardMode::Dimmed {
        let veil = container(space()).width(Fill).height(Fill).style(|theme| {
            container::Style::default()
                .background(Scheme::of(theme).chrome.scale_alpha(0.55))
                .border(iced::border::rounded(8))
        });
        stack![content, veil].into()
    } else {
        content
    }
}

pub(in crate::pdf::window) fn note_kind(kind: &Kind) -> (Icon, String) {
    match kind {
        Kind::Markup { style, .. } => {
            let (label, glyph) = markup_label(*style);
            (glyph, label)
        }
        Kind::Note => (Icon::StickyNote, crate::fl!("markup-kind-note")),
        Kind::FreeText => (Icon::TextFields, crate::fl!("markup-kind-text-box")),
        Kind::Stamp => (Icon::Signature, crate::fl!("markup-kind-stamp")),
        Kind::Redact => (Icon::RemoveSelection, crate::fl!("markup-kind-redaction")),
        _ => (Icon::Shapes, crate::fl!("markup-kind-shape")),
    }
}

pub(in crate::pdf) fn note_delete_label(kind: &Kind) -> String {
    crate::fl!("notes-delete", kind = note_kind(kind).1)
}

fn snippet_line<'a>(content: impl text::IntoFragment<'a>, titled: bool) -> text::Text<'a> {
    let line = note_line(content);
    if titled {
        line.size(12)
            .line_height(text::LineHeight::Absolute(iced::Pixels(17.)))
            .style(|theme| text::Style {
                color: Some(bar::ink(theme)),
            })
    } else {
        line
    }
}

fn note_line<'a>(content: impl text::IntoFragment<'a>) -> text::Text<'a> {
    text(content)
        .font(ui::font::TEXT)
        .size(13)
        .line_height(text::LineHeight::Absolute(iced::Pixels(18.)))
        .shaping(text::Shaping::Advanced)
}

const NOTE_LINES: usize = 4;
pub(super) const MORE_GAP: f32 = 6.;
pub(super) const FADE: [f32; 3] = [0.72, 0.48, 0.28];

pub(super) fn note_width(s: &str) -> f32 {
    ui::font::measure(s, Type::BodySmall) * (13. / 12.)
}

fn cut_to_width(s: &str, width: f32, measure: impl Fn(&str) -> f32) -> &str {
    use unicode_segmentation::UnicodeSegmentation;
    let ends: Vec<_> = s.grapheme_indices(true).map(|(i, g)| i + g.len()).collect();
    let count = ends.partition_point(|&end| measure(&s[..end]) <= width);
    &s[..count.checked_sub(1).map_or(0, |i| ends[i])]
}

pub(super) fn collapsed_note(
    contents: &str,
    width: f32,
    chip_width: f32,
    titled: bool,
) -> (Vec<String>, bool) {
    let limit = if titled { 2 } else { NOTE_LINES };
    let measure = |s: &str| note_width(s) * if titled { 12. / 13. } else { 1. };
    let mut lines = Vec::with_capacity(limit);
    let mut line = String::new();
    let mut overflow = false;
    for word in contents.split_whitespace() {
        if !line.is_empty() {
            let candidate = format!("{line} {word}");
            if measure(&candidate) <= width {
                line = candidate;
                continue;
            }
            lines.push(std::mem::take(&mut line));
            if lines.len() == limit {
                overflow = true;
                break;
            }
        }
        let visible = if measure(word) <= width {
            word
        } else {
            cut_to_width(word, width, measure)
        };
        line.push_str(visible);
        overflow |= visible.len() != word.len();
    }
    if lines.len() < limit && (!line.is_empty() || overflow) {
        lines.push(line);
    }
    if overflow && let Some(last) = lines.last_mut() {
        let available = (width - MORE_GAP - chip_width).max(0.);
        while measure(last) > available {
            if let Some((prefix, _)) = last.rsplit_once(' ') {
                last.truncate(prefix.len());
            } else {
                last.truncate(cut_to_width(last, available, measure).len());
                break;
            }
        }
    }
    (lines, overflow)
}

pub(super) fn fade_words(line: &str) -> impl Iterator<Item = (&str, f32)> {
    let words = line.split_whitespace();
    let count = words.clone().count();
    words.enumerate().map(move |(index, word)| {
        let from_end = count - index;
        (
            word,
            if from_end <= FADE.len() {
                FADE[FADE.len() - from_end]
            } else {
                1.
            },
        )
    })
}

fn note_snippet(contents: &str, width: f32, titled: bool) -> Element<'static, Message> {
    let more = crate::fl!("reading-note-more");
    let chip_width = ui::font::measure(&more, Type::LabelSmall) * (10.5 / 11.) + 24.;
    let (mut lines, overflow) = collapsed_note(contents, width, chip_width, titled);
    let last = overflow.then(|| lines.pop()).flatten();
    let result = column(lines.into_iter().map(|line| {
        snippet_line(line, titled)
            .wrapping(text::Wrapping::None)
            .into()
    }));
    let Some(last) = last else {
        return result.into();
    };
    let chip = container(
        row![
            text(more).font(semibold()).size(10.5),
            icon::icon(Icon::ChevronRight, 10),
        ]
        .spacing(2)
        .align_y(Center),
    )
    .padding([0, 6])
    .height(16)
    .align_y(Center)
    .style(|theme| {
        let accent = bar::accent(theme);
        container::Style::default()
            .color(accent)
            .background(accent.scale_alpha(if theme.extended_palette().is_dark {
                0.18
            } else {
                0.12
            }))
            .border(iced::border::rounded(8))
    });
    let mut words = row![];
    let plain = last.split_whitespace().count().saturating_sub(FADE.len());
    if plain > 0 {
        let start = last.split_whitespace().nth(plain).unwrap();
        let offset = start.as_ptr() as usize - last.as_ptr() as usize;
        words = words.push(
            snippet_line(last[..offset].trim_end().to_owned(), titled)
                .wrapping(text::Wrapping::None),
        );
    }
    for (index, (word, alpha)) in fade_words(&last).enumerate().skip(plain) {
        let word = snippet_line(word.to_owned(), titled)
            .wrapping(text::Wrapping::None)
            .style(move |theme| text::Style {
                color: Some(
                    (if titled {
                        bar::ink(theme)
                    } else {
                        bar::title(theme)
                    })
                    .scale_alpha(alpha),
                ),
            });
        if index > 0 {
            words = words.push(space().width(note_width("a a") - note_width("aa")));
        }
        words = words.push(word);
    }
    result
        .push(row![words, chip].spacing(MORE_GAP).align_y(Center))
        .into()
}
