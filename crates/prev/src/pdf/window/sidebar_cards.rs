//! Shared styling and hit areas for bookmark and note cards.

use std::cell::Cell;
use std::rc::Rc;

use iced::widget::{button, container, row, space};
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
    button::Style {
        background: (visible
            && matches!(status, button::Status::Hovered | button::Status::Pressed))
        .then(|| bar::field(theme).into()),
        text_color: if visible {
            bar::ink(theme)
        } else {
            Color::TRANSPARENT
        },
        border: iced::border::rounded(6),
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
