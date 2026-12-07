//! The filename popover below the reading bar: wraps the full filename onto up
//! to four lines (then scrolls), selects the stem before the extension on open,
//! shows the folder name (or status / coral error) underneath, and submits on
//! Return or cancels on Esc / outside click.

use std::path::Path;

use iced::keyboard::{Key, key::Named};
use iced::widget::{container, text as label, text_editor};
use iced::{Color, Element, Length, Theme};

use super::super::{Message, NamePopoverState, PdfWindow, RenamePhase};
use crate::ui::reading as bar;

pub(super) use crate::ui::reading::popover::{Placement, anchored_popover};

const POPOVER_RADIUS: f32 = 10.0;
const POPOVER_PADDING: f32 = 12.0;
const LINE_GAP: f32 = 6.0;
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
                    placeholder: bar::muted(t),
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
            .padding([5, 7])
            .style(move |t| {
                let border_color = if read_only {
                    bar::search_outline(t)
                } else {
                    Color {
                        a: 0.45,
                        ..bar::accent(t)
                    }
                };
                container::Style::default()
                    .background(bar::field(t))
                    .border(iced::border::rounded(6).width(1).color(border_color))
            });

        let line_two: Element<'a, Message> = match &popover.phase {
            RenamePhase::WaitingToSettle { .. } => label(crate::fl!("rename-saving"))
                .size(SUBTITLE_SIZE)
                .wrapping(iced::widget::text::Wrapping::None)
                .style(|t| iced::widget::text::Style {
                    color: Some(bar::muted(t)),
                })
                .into(),
            RenamePhase::Renaming { .. } => label(crate::fl!("rename-renaming"))
                .size(SUBTITLE_SIZE)
                .wrapping(iced::widget::text::Wrapping::None)
                .style(|t| iced::widget::text::Style {
                    color: Some(bar::muted(t)),
                })
                .into(),
            RenamePhase::Editing => match &popover.error {
                Some(message) => label(message.as_str())
                    .size(SUBTITLE_SIZE)
                    .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
                    .style(|t| iced::widget::text::Style {
                        color: Some(bar::accent(t)),
                    })
                    .into(),
                None => {
                    let reveal = iced::widget::button(
                        container(label(crate::fl!("reading-reveal-file")).size(SUBTITLE_SIZE))
                            .height(Length::Fill)
                            .align_y(iced::Center),
                    )
                    .height(24)
                    .padding([0, 7])
                    .on_press(Message::RevealInFinder)
                    .style(|t, status| bar::menu_row_style(t, status, false));
                    iced::widget::row![
                        folder_line(&self.path),
                        iced::widget::space::horizontal(),
                        reveal,
                    ]
                    .align_y(iced::Center)
                    .spacing(8)
                    .into()
                }
            },
        };

        let content = iced::widget::column![field, line_two]
            .spacing(LINE_GAP)
            .width(Length::Fill);

        container(content)
            .width(Length::Fill)
            .padding(POPOVER_PADDING)
            .style(|t| {
                container::Style::default()
                    .background(bar::menu_fill(t))
                    .color(bar::ink(t))
                    .border(
                        iced::border::rounded(POPOVER_RADIUS)
                            .width(1)
                            .color(bar::hairline(t)),
                    )
                    .shadow(iced::Shadow {
                        color: Color::BLACK.scale_alpha(if t.extended_palette().is_dark {
                            0.45
                        } else {
                            0.14
                        }),
                        offset: iced::Vector::new(0., 4.),
                        blur_radius: 12.,
                    })
            })
            .into()
    }
}

fn folder_line<'a>(path: &Path) -> Element<'a, Message> {
    let (short, full) = crate::rename::folder_labels(path);
    let text = label(short)
        .size(SUBTITLE_SIZE)
        .wrapping(iced::widget::text::Wrapping::None)
        .style(|t| iced::widget::text::Style {
            color: Some(bar::muted(t)),
        });
    if full.is_empty() {
        text.into()
    } else {
        bar::hover(text, full)
    }
}
