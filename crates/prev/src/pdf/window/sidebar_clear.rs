//! Confirmation and scoped bulk deletion for the two sidebar lists.

use super::markup_ui::note_kind;
use super::*;
use crate::ui::reading as bar;

pub(super) fn header(
    count: String,
    extra: Option<Element<'_, Message>>,
    clear: Option<Message>,
) -> Element<'_, Message> {
    let clear =
        iced::widget::button(iced::widget::text(crate::fl!("sidebar-clear-all")).size(11.5))
            .padding([3, 8])
            .on_press_maybe(clear)
            .style(|theme, status| {
                use iced::widget::button::Status;
                let mut style = sidebar_cards::control_style(theme, status, true);
                style.background = match status {
                    Status::Hovered => Some(bar::hover_fill(theme).into()),
                    Status::Pressed => Some(bar::pressed_fill(theme).into()),
                    _ => None,
                };
                if status == Status::Disabled {
                    style.text_color = bar::paper_hint(theme);
                }
                style
            });
    container(
        row![
            iced::widget::text(count)
                .size(11)
                .style(|theme| iced::widget::text::Style {
                    color: Some(bar::paper_hint(theme))
                }),
            space::horizontal(),
            extra.unwrap_or_else(|| space().into()),
            clear,
        ]
        .width(Fill)
        .spacing(4)
        .align_y(Center),
    )
    .width(Fill)
    .padding(iced::Padding {
        top: 6.,
        right: 10.,
        bottom: 0.,
        left: 14.,
    })
    .height(30)
    .align_y(Center)
    .into()
}

impl PdfWindow {
    fn current_file_name(&self) -> String {
        self.path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }

    pub(super) fn clear_bookmarks(&mut self) -> Task<Message> {
        if self.bookmarks.is_empty() || self.rename_in_progress() {
            return Task::none();
        }
        let Some(path) = bookmarks::default_path() else {
            self.notice = Some(crate::fl!("pdf-bookmarks-no-home"));
            return Task::none();
        };
        let mut store = BookmarkStore::load_from(&path);
        let count = store.get(&self.path).len();
        if count > 0
            && confirm(
                &crate::fl!("bookmarks-clear-title", count = count),
                &crate::fl!("bookmarks-clear-detail", file = self.current_file_name()),
                &crate::fl!("bookmarks-clear-confirm"),
            )
        {
            store.clear(&self.path);
            if self.save_bookmarks(&path, &store) {
                self.editing_bookmark = None;
                self.pending_bookmark_titles.clear();
            }
        }
        Task::none()
    }

    pub(super) fn clear_notes(&mut self) -> Task<Message> {
        if self.image_mode
            || self.rename_in_progress()
            || self.viewer().is_none_or(PdfViewer::page_change_pending)
        {
            return Task::none();
        }
        let commit = self.commit_typing();
        let Some(viewer) = self.viewer() else {
            return commit;
        };
        let edits = viewer.edits_sent();
        let snapshot = viewer.handle.all_annotations();
        Task::batch([
            commit,
            Task::perform(snapshot, move |result| {
                Message::ConfirmClearNotes(edits, flatten(result).map_err(|error| error.describe()))
            }),
        ])
    }

    pub(super) fn confirm_clear_notes(
        &mut self,
        edits: u64,
        notes: prev_pdf::worker::DocumentAnnotations,
    ) -> Task<Message> {
        if self.rename_in_progress()
            || self.viewer().is_none_or(|viewer| {
                viewer.edits_sent() != edits
                    || viewer.page_change_pending()
                    || viewer.edit.text.is_some()
                    || viewer.edit.field.is_some()
            })
        {
            return Task::none();
        }
        let mut counts = std::collections::BTreeMap::new();
        let mut targets = Vec::new();
        let mut notes_only = true;
        for (page, entries) in notes {
            for annotation in entries.iter().filter(|a| Self::note_in_sidebar(a)) {
                *counts
                    .entry(note_kind(&annotation.kind).1.to_lowercase())
                    .or_insert(0_usize) += 1;
                notes_only &= annotation.kind == prev_pdf::annotation::Kind::Note;
                targets.push((page, annotation.id.clone()));
            }
        }
        let count = targets.len();
        if count == 0 {
            return Task::none();
        }
        let title = if notes_only {
            crate::fl!("notes-clear-title", count = count)
        } else {
            crate::fl!("notes-clear-markups-title", count = count)
        };
        let mut kinds: Vec<_> = counts
            .into_iter()
            .map(|(kind, count)| {
                let kind = if kind == "text box" && count != 1 {
                    "text boxes".to_owned()
                } else if count != 1 {
                    format!("{kind}s")
                } else {
                    kind
                };
                format!("{count} {kind}")
            })
            .collect();
        let last = kinds.pop().unwrap_or_default();
        let breakdown = if kinds.is_empty() {
            last
        } else {
            format!("{} and {last}", kinds.join(", "))
        };
        if !confirm(
            &title,
            &crate::fl!(
                "notes-clear-detail",
                file = self.current_file_name(),
                breakdown = breakdown
            ),
            &crate::fl!("notes-clear-confirm"),
        ) {
            return Task::none();
        }
        let task = self.viewer_mut().unwrap().remove_annotations(targets);
        self.viewer_task(task)
    }
}

#[cfg(target_os = "macos")]
fn confirm(title: &str, detail: &str, destructive: &str) -> bool {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSAlert, NSAlertSecondButtonReturn};
    use objc2_foundation::NSString;
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(detail));
    let cancel = alert.addButtonWithTitle(&NSString::from_str(&crate::fl!("common-cancel")));
    cancel.setKeyEquivalent(&NSString::from_str("\r"));
    let clear = alert.addButtonWithTitle(&NSString::from_str(destructive));
    clear.setHasDestructiveAction(true);
    alert.runModal() == NSAlertSecondButtonReturn
}

#[cfg(not(target_os = "macos"))]
fn confirm(title: &str, detail: &str, destructive: &str) -> bool {
    rfd::MessageDialog::new()
        .set_title(title)
        .set_description(detail)
        .set_buttons(rfd::MessageButtons::OkCancelCustom(
            destructive.into(),
            crate::fl!("common-cancel"),
        ))
        .show()
        == rfd::MessageDialogResult::Custom(destructive.into())
}
