//! One Rename card with two kinds of field. The document worker supplies its
//! own current file identity after saving. Direct moves use the stamp from open.
use super::{self as bar, document as doc};
use iced::widget::{Id, column, container, text};
use iced::{Element, Fill, Task};
use std::path::Path;
use {
    iced::{
        Color, Theme,
        widget::{text_editor, text_input},
    },
    prev_pdf::worker::{FileStamp, RenameMove},
    std::path::PathBuf,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenamePhase {
    Editing,
    WaitingToSettle { target: PathBuf, wait_id: u64 },
    Renaming { target: PathBuf },
}

pub struct StampedName {
    draft: String,
    stamp: Option<FileStamp>,
}

pub struct RenameController<T = StampedName> {
    pub content: T,
    pub phase: RenamePhase,
    pub error: Option<String>,
}

pub fn filename(path: &Path) -> &str {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
}

/// Anchor a document title control with its optional Rename popover below the bar.
pub fn anchor_popover<'a, M: Clone + 'a>(
    anchor: Element<'a, M>,
    panel: Option<Element<'a, M>>,
    bar_bottom: f32,
    dismissible: bool,
    close: M,
    escape: Option<M>,
) -> Element<'a, M> {
    let placement = bar::popover::Placement::Name { bar_bottom };
    match escape {
        Some(on_escape) => bar::popover::anchored_popover_escape(
            anchor,
            panel,
            placement,
            dismissible,
            close,
            on_escape,
        ),
        None => bar::popover::anchored_popover(anchor, panel, placement, dismissible, close),
    }
}

impl RenameController {
    pub fn toggle<'a, M: Send + 'static>(
        slot: &mut Option<Self>,
        open: bool,
        path: impl FnOnce() -> &'a Path,
        id: Id,
    ) -> Task<M> {
        if !open {
            *slot = None;
            return Task::none();
        }
        let path = path();
        let name = filename(path);
        let controller = Self::editing(StampedName {
            draft: name.to_owned(),
            stamp: FileStamp::of_path(path).ok(),
        });
        *slot = Some(controller);
        doc::focus_name_stem(id, name)
    }
}

impl<T> RenameController<T> {
    fn editing(content: T) -> Self {
        Self {
            content,
            phase: RenamePhase::Editing,
            error: None,
        }
    }

    pub fn reveal(slot: &mut Option<Self>, path: &Path) {
        *slot = None;
        crate::recents_macos::reveal(path);
    }

    pub fn transition(&mut self, phase: RenamePhase) {
        self.phase = phase;
        self.error = None;
    }

    pub fn refuse(&mut self, error: String) {
        self.phase = RenamePhase::Editing;
        self.error = Some(error);
    }

    fn card<'a, M: Clone + 'a>(
        &'a self,
        field: Element<'a, M>,
        path: &Path,
        draft: &str,
        submit: M,
        reveal: M,
    ) -> Element<'a, M> {
        use doc::NameLeft::{Reveal, Status};
        let (left, button) = match self.phase {
            RenamePhase::WaitingToSettle { .. } => (Status(crate::fl!("rename-saving")), None),
            RenamePhase::Renaming { .. } => (Status(crate::fl!("rename-renaming")), None),
            RenamePhase::Editing => (
                Reveal(reveal),
                doc::name_can_rename(draft, filename(path)).then_some(submit),
            ),
        };
        let mut content = column![doc::name_title(), field]
            .spacing(bar::NAME_POPOVER_GAP)
            .width(Fill);
        if let (RenamePhase::Editing, Some(message)) = (&self.phase, &self.error) {
            content = content.push(
                text(message.as_str())
                    .size(11)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .style(|t| text::Style {
                        color: Some(bar::accent(t)),
                    }),
            );
        }
        container(content.push(doc::name_actions(path, left, button)))
            .width(Fill)
            .padding(bar::NAME_POPOVER_PADDING)
            .style(bar::menu_surface)
            .into()
    }
}

fn destination(path: &Path, draft: &str, current: &str) -> Result<Option<PathBuf>, String> {
    use crate::rename::{NameChoice, validate_name};
    Ok(match validate_name(draft, current)? {
        NameChoice::Unchanged => None,
        NameChoice::Rename(name) => Some(path.with_file_name(name)),
    })
}

fn field_style(t: &Theme, read_only: bool) -> text_input::Style {
    let mut style = bar::search_input_style(t, text_input::Status::Active);
    style.background = bar::field(t).into();
    style.selection = Color {
        a: if t.extended_palette().is_dark {
            0.34
        } else {
            0.24
        },
        ..bar::accent(t)
    };
    style.border = iced::border::rounded(6)
        .width(1)
        .color(bar::name_field_border(t, !read_only));
    if read_only {
        style.value = Color {
            a: 0.65,
            ..bar::title(t)
        };
    }
    style
}

impl RenameController {
    pub fn input(slot: &mut Option<Self>, value: String) {
        if let Some(name) = slot
            && name.phase == RenamePhase::Editing
        {
            name.content.draft = value;
        }
    }

    /// Called only after the owning window has checked sharing and pending edits.
    /// Only a started move reserves a target or increments a window's task count.
    pub fn submit<M: Send + 'static>(
        slot: &mut Option<Self>,
        path: &Path,
        done: impl FnOnce(PathBuf, RenameMove) -> M + Send + 'static,
    ) -> Result<Option<Task<M>>, String> {
        let Some(name) = slot.as_mut().filter(|n| n.phase == RenamePhase::Editing) else {
            return Ok(None);
        };
        let Some(target) = destination(path, &name.content.draft, filename(path))? else {
            *slot = None;
            return Ok(None);
        };
        name.transition(RenamePhase::Renaming {
            target: target.clone(),
        });
        let stamp = name.content.stamp;
        let from = path.to_owned();
        let requested = from.clone();
        Ok(Some(Task::perform(
            crate::bg::spawn(move || crate::rename_macos::rename_file(&from, &target, stamp)),
            move |result| {
                done(
                    requested,
                    result.unwrap_or_else(|_| RenameMove::Refused(crate::fl!("rename-failed"))),
                )
            },
        )))
    }

    pub fn panel<'a, M: Clone + 'a>(
        &'a self,
        path: &Path,
        input_id: Id,
        on_input: fn(String) -> M,
        on_submit: M,
        on_reveal: M,
    ) -> Element<'a, M> {
        let saving = self.phase != RenamePhase::Editing;
        let draft = &self.content.draft;
        let mut input = text_input(&crate::fl!("reading-rename-file"), draft)
            .id(input_id)
            .size(13)
            .padding(doc::NAME_FIELD_PADDING)
            .width(Fill)
            .style(move |t, _| field_style(t, saving));
        if !saving {
            input = input.on_input(on_input).on_submit(on_submit.clone());
        }
        self.card(input.into(), path, draft, on_submit, on_reveal)
    }
}

impl RenameController<text_editor::Content> {
    pub fn wrapped(text: &str) -> Self {
        let mut content = text_editor::Content::with_text(text);
        let stem_end = crate::rename::stem_end_bytes(text);
        content.move_to(text_editor::Cursor {
            position: text_editor::Position {
                line: 0,
                column: stem_end,
            },
            selection: Some(text_editor::Position { line: 0, column: 0 }),
        });
        Self::editing(content)
    }

    pub fn target(&self, path: &Path) -> Result<Option<PathBuf>, String> {
        let current = path.file_name().unwrap_or_default().to_string_lossy();
        destination(path, &self.content.text(), &current)
    }

    pub fn edit(&mut self, action: text_editor::Action) {
        use text_editor::{Action as EditorAction, Edit};
        if self.phase != RenamePhase::Editing {
            return;
        }
        match action {
            EditorAction::Edit(Edit::Enter)
            | EditorAction::Edit(Edit::Insert('\r' | '\n' | '\t')) => {}
            EditorAction::Edit(Edit::Paste(text)) => {
                let cleaned: String = text
                    .chars()
                    .filter(|&c| !matches!(c, '\r' | '\n'))
                    .collect();
                self.content
                    .perform(EditorAction::Edit(Edit::Paste(cleaned.into())));
                self.error = None;
            }
            EditorAction::Edit(edit) => {
                self.content.perform(EditorAction::Edit(edit));
                self.error = None;
            }
            other => self.content.perform(other),
        }
    }

    /// Wrap up to four lines, then scroll. Return submits and Escape cancels.
    pub fn wrapped_panel<'a, M: Clone + 'a>(
        &'a self,
        path: &Path,
        id: Id,
        edit: fn(text_editor::Action) -> M,
        submit: M,
        close: M,
        reveal: M,
    ) -> Element<'a, M> {
        use iced::keyboard::{Key, key::Named};
        let read_only = self.phase != RenamePhase::Editing;
        let mut editor = text_editor(&self.content)
            .id(id)
            .font(crate::ui::font::TEXT)
            .size(13.)
            .line_height(iced::widget::text::LineHeight::Relative(1.3))
            .padding(0)
            .height(iced::Length::Shrink)
            .max_height(68.)
            .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
            .style(move |t, _| {
                let style = field_style(t, read_only);
                text_editor::Style {
                    background: Color::TRANSPARENT.into(),
                    border: iced::Border::default(),
                    placeholder: style.placeholder,
                    value: style.value,
                    selection: if read_only {
                        Color::TRANSPARENT
                    } else {
                        style.selection
                    },
                }
            });
        if !read_only {
            let enter = submit.clone();
            editor = editor
                .on_action(edit)
                .key_binding(move |press| match press.key.as_ref() {
                    Key::Named(Named::Enter) => Some(text_editor::Binding::Custom(enter.clone())),
                    Key::Named(Named::Escape) => Some(text_editor::Binding::Custom(close.clone())),
                    Key::Named(Named::Tab) => Some(text_editor::Binding::Sequence(Vec::new())),
                    _ => text_editor::Binding::from_key_press(press),
                });
        }

        let field = container(editor)
            .width(iced::Length::Fill)
            .padding(doc::NAME_FIELD_PADDING)
            .style(move |t| {
                let style = field_style(t, read_only);
                container::Style::default()
                    .background(style.background)
                    .border(style.border)
            });

        self.card(field.into(), path, &self.content.text(), submit, reveal)
    }
}
