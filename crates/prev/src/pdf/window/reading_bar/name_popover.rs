//! The filename popover below the reading bar, in the Rename card layout every
//! format shares: the "Rename File" title, a field that wraps the full filename
//! onto up to four lines (then scrolls) with the stem before the extension
//! selected on open, any coral error, then "Show in Finder" and the Rename
//! button. Return renames; Esc or an outside click cancels.

use iced::keyboard::{Key, key::Named};
use iced::widget::{container, text as label, text_editor};
use iced::{Color, Element, Length, Theme};

use super::super::{Message, NamePopoverState, PdfWindow, RenamePhase};
use crate::ui::reading as bar;
use crate::ui::reading::document as doc;

pub(super) use crate::ui::reading::popover::{Placement, anchored_popover};

const FIELD_SIZE: f32 = 13.0;
const FIELD_LINE_HEIGHT: f32 = 1.3;
/// Four wrapped lines at 13 pt (1.3× line height), after which the field scrolls.
const FIELD_MAX_HEIGHT: f32 = 68.0;
const SUBTITLE_SIZE: f32 = 11.0;

impl PdfWindow {
    pub(super) fn name_popover_panel<'a>(
        &'a self,
        popover: &'a NamePopoverState,
    ) -> Element<'a, Message> {
        let read_only = !matches!(popover.phase, RenamePhase::Editing);
        let mut editor = text_editor(&popover.content)
            .id(self.name_popover_id.clone())
            .font(crate::ui::font::TEXT)
            .size(FIELD_SIZE)
            .line_height(iced::widget::text::LineHeight::Relative(FIELD_LINE_HEIGHT))
            .padding(0)
            .height(Length::Shrink)
            .max_height(FIELD_MAX_HEIGHT)
            .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
            .style(move |t: &Theme, _status| {
                let dark = t.extended_palette().is_dark;
                let value = if read_only {
                    Color {
                        a: 0.65,
                        ..bar::title(t)
                    }
                } else {
                    bar::title(t)
                };
                text_editor::Style {
                    background: Color::TRANSPARENT.into(),
                    border: iced::Border::default(),
                    placeholder: bar::field_hint(t),
                    value,
                    selection: if read_only {
                        Color::TRANSPARENT
                    } else {
                        Color {
                            a: if dark { 0.34 } else { 0.24 },
                            ..bar::accent(t)
                        }
                    },
                }
            });
        if !read_only {
            editor = editor
                .on_action(Message::NamePopoverAction)
                .key_binding(|press| match press.key.as_ref() {
                    Key::Named(Named::Enter) => {
                        Some(text_editor::Binding::Custom(Message::RenameSubmitted))
                    }
                    Key::Named(Named::Escape) => {
                        Some(text_editor::Binding::Custom(Message::CloseNamePopover))
                    }
                    Key::Named(Named::Tab) => Some(text_editor::Binding::Sequence(Vec::new())),
                    _ => text_editor::Binding::from_key_press(press),
                });
        }

        let field = container(editor)
            .width(Length::Fill)
            .padding(doc::NAME_FIELD_PADDING)
            .style(move |t| {
                container::Style::default()
                    .background(bar::field(t))
                    .border(
                        iced::border::rounded(6)
                            .width(1)
                            .color(bar::name_field_border(t, !read_only)),
                    )
            });

        let current = self
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        let actions = match &popover.phase {
            RenamePhase::WaitingToSettle { .. } => doc::name_actions(
                &self.path,
                doc::NameLeft::Status(crate::fl!("rename-saving")),
                None,
            ),
            RenamePhase::Renaming { .. } => doc::name_actions(
                &self.path,
                doc::NameLeft::Status(crate::fl!("rename-renaming")),
                None,
            ),
            RenamePhase::Editing => doc::name_actions(
                &self.path,
                doc::NameLeft::Reveal(Message::RevealInFinder),
                doc::name_can_rename(&popover.content.text(), current)
                    .then_some(Message::RenameSubmitted),
            ),
        };
        let mut content = iced::widget::column![doc::name_title(), field]
            .spacing(bar::NAME_POPOVER_GAP)
            .width(Length::Fill);
        // A refused name is explained between the field and the buttons, so
        // the name can be corrected and renamed again.
        if let (RenamePhase::Editing, Some(message)) = (&popover.phase, &popover.error) {
            content = content.push(
                label(message.as_str())
                    .size(SUBTITLE_SIZE)
                    .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
                    .style(|t| iced::widget::text::Style {
                        color: Some(bar::accent(t)),
                    }),
            );
        }
        let content = content.push(actions);

        container(content)
            .width(Length::Fill)
            .padding(bar::NAME_POPOVER_PADDING)
            .style(bar::menu_surface)
            .into()
    }
}
