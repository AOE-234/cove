//! Confirmation and scoped bulk deletion for the two sidebar lists.

use super::markup_ui::note_kind;
use super::*;
use crate::ui::reading as bar;

/// A sidebar list's utility row: its count on the left, then `extra`, then
/// the list's "…" actions button at the end, the same 32-point row and
/// 28-point button as the Notes sidebar's Markup Actions.
pub(super) fn header<'a>(
    count: String,
    extra: Option<Element<'a, Message>>,
    actions: Element<'a, Message>,
) -> Element<'a, Message> {
    container(
        row![
            iced::widget::text(count)
                .size(11)
                .style(|theme| iced::widget::text::Style {
                    color: Some(bar::paper_hint(theme))
                }),
            space::horizontal(),
            extra.unwrap_or_else(|| space().into()),
            actions,
        ]
        .width(Fill)
        .spacing(4)
        .align_y(Center),
    )
    .width(Fill)
    .padding(iced::Padding {
        top: 4.,
        right: 8.,
        bottom: 0.,
        left: 14.,
    })
    .height(super::markup_ui::NOTE_UTILITY_ROW)
    .align_y(Center)
    .into()
}

/// A sidebar's 28-point "…" button and its menu, as in the Notes sidebar:
/// `rows` first, then a divider, then the destructive `last` row, which
/// still asks for confirmation before removing anything.
pub(super) fn actions_button<'a>(
    tooltip: String,
    open: bool,
    toggle: fn(bool) -> Message,
    rows: Vec<(String, Option<Message>)>,
    last: (String, Option<Message>),
) -> Element<'a, Message> {
    let size = super::markup_ui::NOTE_ACTION_SIZE;
    let anchor = iced::widget::button(
        container(bar::sf_symbol(
            "ellipsis",
            Icon::MoreVert,
            13.0,
            16,
            false,
            bar::SymbolTint::Ink,
        ))
        .center(size),
    )
    .width(size)
    .height(size)
    .padding(0)
    .on_press(toggle(!open))
    .style(move |theme, status| bar::menu_row_style(theme, status, open));
    let anchor = bar::hover(anchor, tooltip);
    let menu = open.then(|| {
        let item = |(label, message): (String, Option<Message>)| -> Element<'a, Message> {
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
        let divider = container(
            container(space().width(Fill).height(1))
                .style(|t| container::Style::default().background(bar::hairline(t))),
        )
        .padding([4, 8]);
        let mut menu = column(rows.into_iter().map(item)).width(Fill);
        menu = menu.push(divider).push(item(last));
        container(menu)
            .padding(6)
            .width(Fill)
            .style(bar::menu_surface)
            .into()
    });
    bar::popover::anchored_popover(
        anchor,
        menu,
        // Wide enough for "Remove Bookmark from This Page" with a right
        // margin at least as wide as its left one.
        bar::popover::Placement::BelowEnd { width: 240. },
        true,
        toggle(false),
    )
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
