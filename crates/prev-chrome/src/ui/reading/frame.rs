//! Shared reader window framing: panel fade slots, companion wrapping,
//! snackbar overlay, and modal dialog stacking across PDF, Photo, and Markdown.
use iced::widget::{Column, Row, Stack, container, space};
use iced::{Element, Fill};

use super::split;
use crate::ui::{component, fade};

pub fn full_layer<'a, M: 'a>() -> Element<'a, M> {
    space().width(Fill).height(Fill).into()
}

pub fn left_panel<'a, M: 'a>(panel: Option<Element<'a, M>>) -> Element<'a, M> {
    fade::slot(panel, fade::Look::FROM_LEFT).settled().into()
}

/// The line between a left sidebar and the page.
pub const SIDEBAR_DIVIDER: f32 = 1.0;

/// A left sidebar `width` points wide, its divider included.
pub fn sidebar<'a, M: 'a>(content: impl Into<Element<'a, M>>, width: f32) -> Element<'a, M> {
    Row::with_children([
        container(content)
            .clip(true)
            .width(Fill)
            .height(Fill)
            .style(crate::ui::style::chrome)
            .into(),
        container(space())
            .width(SIDEBAR_DIVIDER)
            .height(Fill)
            .style(|t| container::Style::default().background(super::hairline(t)))
            .into(),
    ])
    .width(width)
    .height(Fill)
    .into()
}

pub fn right_panel<'a, M: 'a>(panel: Option<Element<'a, M>>) -> Element<'a, M> {
    fade::slot(panel, fade::Look::FROM_RIGHT).settled().into()
}

pub fn top_strip<'a, M: 'a>(strip: Option<Element<'a, M>>) -> Element<'a, M> {
    fade::slot(strip, fade::Look::FROM_ABOVE).settled().into()
}

pub fn dialog_slot<'a, M: 'a>(dialog: Option<Element<'a, M>>) -> Element<'a, M> {
    fade::slot(dialog, fade::Look::DIALOG).into()
}

pub fn with_companion<'a, M: Clone + 'a>(
    body: Element<'a, M>,
    companion: Option<split::Companion<'a>>,
    send: fn(crate::ui::Outside) -> M,
) -> Element<'a, M> {
    match companion {
        Some(pane) => pane.view(body, send),
        None => body,
    }
}

pub fn with_notice<'a, M: Clone + 'a>(
    page: Element<'a, M>,
    notice: Option<&'a str>,
    dismiss: M,
    above_bar: bool,
) -> Element<'a, M> {
    match notice {
        Some(text) => component::snackbar_above_bar(page, text, dismiss, above_bar),
        None => page,
    }
}

/// Standard reader window frame: stacked top bars over a full-height row of
/// optional left sidebar, central body, optional right panel, and optional
/// assistant side panel, wrapped on reading paper.
pub fn compose_window<'a, M: 'a>(
    top_bars: Vec<Element<'a, M>>,
    left: Option<Element<'a, M>>,
    body: Element<'a, M>,
    right: Option<Element<'a, M>>,
    side: Option<Element<'a, M>>,
) -> Element<'a, M> {
    let mut content = Row::new().height(Fill);
    if let Some(left) = left {
        content = content.push(left);
    }
    content = content
        .push(body)
        .push(right_panel(right))
        .push(right_panel(side));
    let mut window = Column::new();
    for bar in top_bars {
        window = window.push(bar);
    }
    container(window.push(content))
        .width(Fill)
        .height(Fill)
        .style(super::paper)
        .into()
}

/// Stack `base` underneath zero or more dialog fade slots and an optional trailing overlay.
pub fn stack_dialogs<'a, M: 'a>(
    base: Element<'a, M>,
    dialogs: impl IntoIterator<Item = Option<Element<'a, M>>>,
    tail: Option<Element<'a, M>>,
) -> Element<'a, M> {
    let mut stack = Stack::new().push(base);
    for dialog in dialogs {
        stack = stack.push(dialog_slot(dialog));
    }
    if let Some(tail) = tail {
        stack = stack.push(tail);
    }
    stack.into()
}
