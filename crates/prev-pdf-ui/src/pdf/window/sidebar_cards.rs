//! Shared styling and hit areas for bookmark and note cards.

use std::cell::Cell;
use std::rc::Rc;

use iced::widget::{button, container, row, space, text};
use iced::{Center, Color, Element, Fill, Padding, Theme};

use super::Message;
use crate::ui::reading as bar;
use crate::ui::{Icon, component, icon};

#[derive(Clone, Default)]
pub(super) struct Actions(Rc<Cell<bool>>);

impl Actions {
    pub fn card<'a>(
        self,
        content: impl Into<Element<'a, Message>>,
        current: bool,
        keep_actions: bool,
        on_press: Option<Message>,
    ) -> Element<'a, Message> {
        button(content)
            .width(Fill)
            .padding(Padding {
                top: 8.,
                right: 6.,
                bottom: 6.,
                left: 10.,
            })
            .on_press_maybe(on_press)
            .style(move |theme, status| {
                self.0.set(
                    keep_actions
                        || matches!(status, button::Status::Hovered | button::Status::Pressed),
                );
                bar::sidebar_row_style(theme, status, current)
            })
            .into()
    }

    pub fn folder<'a>(
        self,
        content: impl Into<Element<'a, Message>>,
        over: bool,
        action: Option<Message>,
    ) -> Element<'a, Message> {
        let editing = action.is_none();
        button(content)
            .width(Fill)
            .height(30)
            .padding([0, 8])
            .on_press_maybe(action)
            .style(move |theme, status| {
                self.0.set(
                    editing || matches!(status, button::Status::Hovered | button::Status::Pressed),
                );
                let mut style = bar::sidebar_row_style(theme, status, over);
                if over {
                    style.border.width = 1.5;
                    style.border.color = bar::accent(theme);
                }
                style
            })
            .into()
    }

    pub fn icon<'a>(
        &self,
        glyph: Icon,
        tooltip: String,
        on_press: Message,
        width: f32,
    ) -> Element<'a, Message> {
        let visible = self.0.clone();
        component::tip(
            button(
                container(icon::icon(glyph, 13))
                    .center_x(width)
                    .center_y(22),
            )
            .width(width)
            .height(22)
            .padding(0)
            .on_press(on_press)
            .style(move |theme, status| control_style(theme, status, visible.get())),
            tooltip,
        )
    }
}

pub(super) fn control_style(theme: &Theme, status: button::Status, visible: bool) -> button::Style {
    let dark = theme.extended_palette().is_dark;
    let s = crate::ui::Scheme::of(theme);
    let (background, border_color, border_width, text_color) = if !visible {
        (None, Color::TRANSPARENT, 0.0, Color::TRANSPARENT)
    } else {
        match status {
            button::Status::Pressed => (
                Some(bar::pressed_fill(theme).into()),
                if dark {
                    Color::WHITE.scale_alpha(0.18)
                } else {
                    bar::hairline(theme)
                },
                1.0,
                bar::title(theme),
            ),
            button::Status::Hovered => (
                Some(
                    if dark {
                        s.surface_container_highest
                    } else {
                        Color::WHITE
                    }
                    .into(),
                ),
                if dark {
                    Color::WHITE.scale_alpha(0.18)
                } else {
                    bar::hairline(theme)
                },
                1.0,
                bar::title(theme),
            ),
            _ => (None, Color::TRANSPARENT, 0.0, bar::ink(theme)),
        }
    };
    button::Style {
        background,
        text_color,
        border: iced::border::rounded(6)
            .width(border_width)
            .color(border_color),
        ..Default::default()
    }
}

pub(super) fn meta<'a>(
    left: Element<'a, Message>,
    first: Element<'a, Message>,
    second: Element<'a, Message>,
) -> Element<'a, Message> {
    row![left, space::horizontal(), first, second]
        .height(22)
        .align_y(Center)
        .into()
}

/// The small coral pill that says a card opens or closes.
pub(super) fn chip<'a>(label: String, glyph: Icon) -> Element<'a, Message> {
    container(
        row![
            text(label).font(bar::name_font()).size(10.5),
            icon::icon(glyph, 10),
        ]
        .spacing(2)
        .align_y(Center),
    )
    .padding([0, 6])
    .height(16)
    .align_y(Center)
    .style(|theme| {
        let dark = theme.extended_palette().is_dark;
        let accent = bar::accent(theme);
        container::Style::default()
            .color(accent)
            .background(accent.scale_alpha(if dark { 0.18 } else { 0.12 }))
            .border(iced::border::rounded(8))
    })
    .into()
}
