//! One single-line Rename card for every reader. The PDF document worker
//! supplies its own file identity after saving; the other readers give theirs
//! when the name is submitted.
use super::{self as bar, document as doc};
use iced::widget::{Id, column, container, row, text, text_input};
use iced::{Color, Element, Fill, Task, Theme};
use prev_pdf::worker::RenameMove;
use prev_store::atomic::FileIdentity;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenamePhase {
    Editing,
    WaitingToSettle { target: PathBuf, wait_id: u64 },
    Renaming { target: PathBuf },
}

pub struct RenameController {
    draft: String,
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
        let name = filename(path());
        *slot = Some(Self::named(name));
        doc::focus_name_stem(id, name)
    }

    pub fn named(text: &str) -> Self {
        Self {
            draft: text.to_owned(),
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

    /// One line: the name field, with Rename inside it once the name has
    /// changed, then "Show in Finder" (or a status). Errors appear under it.
    fn card<'a, M: Clone + 'a>(
        &'a self,
        field: Element<'a, M>,
        path: &Path,
        draft: &str,
        submit: M,
        reveal: M,
    ) -> Element<'a, M> {
        use doc::NameLeft::{Reveal, Status};
        let editing = self.phase == RenamePhase::Editing;
        let left = match self.phase {
            RenamePhase::WaitingToSettle { .. } => Status(crate::fl!("rename-saving")),
            RenamePhase::Renaming { .. } => Status(crate::fl!("rename-renaming")),
            RenamePhase::Editing => Reveal(reveal),
        };
        let confirm = (editing && doc::name_can_rename(draft, filename(path)))
            .then(|| doc::name_confirm(submit));
        let field = container(row![field].extend(confirm).align_y(iced::Center).spacing(4))
            .width(Fill)
            .padding(iced::padding::right(4))
            .style(move |t| {
                let style = field_style(t, !editing);
                container::Style::default()
                    .background(bar::field(t))
                    .border(style.border)
            });
        let mut content = column![
            row![field, doc::name_side(path, left)]
                .align_y(iced::Center)
                .spacing(6)
        ]
        .spacing(4)
        .width(Fill);
        if let (true, Some(message)) = (editing, &self.error) {
            content = content.push(
                text(message.as_str())
                    .size(11.5)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .style(|t| text::Style {
                        color: Some(bar::accent(t)),
                    }),
            );
        }
        container(content)
            .width(Fill)
            .padding(bar::NAME_POPOVER_PADDING)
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
    style.selection = Color {
        a: if t.extended_palette().is_dark {
            0.34
        } else {
            0.24
        },
        ..bar::accent(t)
    };
    style.border = iced::border::rounded(7)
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

/// Takes a renamed file's versions along, or says why it could not.
fn move_versions(from: &Path, to: &Path) -> Option<String> {
    let store = prev_store::versions::VersionStore::default_location()?;
    let error = store.relocate(from, to).err()?;
    Some(crate::fl!(
        "rename-versions-failed",
        error = error.to_string()
    ))
}

impl RenameController {
    pub fn draft(&self) -> &str {
        &self.draft
    }

    pub fn target(&self, path: &Path) -> Result<Option<PathBuf>, String> {
        destination(path, &self.draft, filename(path))
    }

    /// File names are one line: a pasted line break is dropped.
    pub fn input(slot: &mut Option<Self>, value: String) {
        if let Some(name) = slot
            && name.phase == RenamePhase::Editing
        {
            name.draft = value
                .chars()
                .filter(|c| !matches!(c, '\r' | '\n'))
                .collect();
            name.error = None;
        }
    }

    /// Called only after the owning window has checked sharing and pending edits.
    /// Only a started move reserves a target or increments a window's task count.
    /// `opened` is the file as this window read or last wrote it: whatever else
    /// has its name by now is not renamed. The kept versions go along before
    /// `done` hears of the move, with what to say when they could not.
    pub fn submit<M: Send + 'static>(
        slot: &mut Option<Self>,
        path: &Path,
        opened: Option<FileIdentity>,
        done: impl FnOnce(PathBuf, RenameMove, Option<String>) -> M + Send + 'static,
    ) -> Result<Option<Task<M>>, String> {
        let Some(name) = slot.as_mut().filter(|n| n.phase == RenamePhase::Editing) else {
            return Ok(None);
        };
        let Some(target) = destination(path, &name.draft, filename(path))? else {
            *slot = None;
            return Ok(None);
        };
        name.transition(RenamePhase::Renaming {
            target: target.clone(),
        });
        let stamp = opened.map(crate::saving::pdf_file_stamp);
        let from = path.to_owned();
        let requested = from.clone();
        Ok(Some(Task::perform(
            crate::bg::spawn(move || {
                let result = crate::rename_macos::rename_file(&from, &target, stamp);
                let problem = match &result {
                    RenameMove::Moved { path, .. } => move_versions(&from, path),
                    _ => None,
                };
                (result, problem)
            }),
            move |result| {
                let (result, problem) = result
                    .unwrap_or_else(|_| (RenameMove::Refused(crate::fl!("rename-failed")), None));
                done(requested, result, problem)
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
        let draft = &self.draft;
        let mut input = text_input(&crate::fl!("reading-rename-file"), draft)
            .id(input_id)
            .size(13)
            .padding(doc::NAME_FIELD_PADDING)
            .width(Fill)
            .style(move |t, _| text_input::Style {
                border: iced::Border::default(),
                ..field_style(t, saving)
            });
        if !saving {
            input = input.on_input(on_input).on_submit(on_submit.clone());
        }
        self.card(input.into(), path, draft, on_submit, on_reveal)
    }
}
