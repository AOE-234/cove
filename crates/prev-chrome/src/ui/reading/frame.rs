//! Shared reader window framing: panel fade slots, companion wrapping,
//! snackbar overlay, and modal dialog stacking across PDF, Photo, and Markdown.
use iced::widget::{Column, Row, Stack, container, space};
use iced::{Element, Fill};

use super::split;
use crate::ui::fade;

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
    panels: u8,
    send: fn(crate::ui::Outside) -> M,
) -> Element<'a, M> {
    match companion {
        Some(pane) => pane.view(body, panels, send),
        None => body,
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

/// `base` under the one sheet in front, if any, and an optional trailing overlay.
pub fn with_dialog<'a, M: 'a>(
    base: Element<'a, M>,
    dialog: Option<Element<'a, M>>,
    tail: Option<Element<'a, M>>,
) -> Element<'a, M> {
    Stack::new()
        .push(base)
        .push(dialog_slot(dialog))
        .extend(tail)
        .into()
}
