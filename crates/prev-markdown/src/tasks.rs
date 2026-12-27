//! The box beside a task: pressed to tick it while editing, and only drawn
//! while reading.
use super::*;
use iced::widget::button;

fn face(theme: &Theme, done: bool, hovered: bool) -> container::Style {
    let style = container::Style::default().border(iced::border::rounded(4.5));
    let accent = bar::accent(theme);
    if done {
        return style
            .background(accent.scale_alpha(if hovered { 0.85 } else { 1. }))
            .color(chrome_style::on_accent(theme));
    }
    let edge = if hovered {
        accent
    } else {
        bar::ink(theme).scale_alpha(0.6)
    };
    style.border(style.border.width(1.5).color(edge))
}

pub(super) fn marker<'a>(done: bool, zoom: f32, press: Option<Message>) -> Element<'a, Message> {
    let mark: Element<'a, Message> = if done {
        ui::icon(Icon::Check, 12).into()
    } else {
        iced::widget::space().into()
    };
    let mark = container(mark).center(16);
    let mark: Element<'a, Message> = match press {
        Some(message) => button(mark)
            .padding(0)
            .on_press(message)
            .style(move |theme, status| {
                let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
                let face = face(theme, done, hovered);
                button::Style {
                    background: face.background,
                    border: face.border,
                    text_color: face.text_color.unwrap_or_default(),
                    ..button::Style::default()
                }
            })
            .into(),
        None => mark.style(move |theme| face(theme, done, false)).into(),
    };
    container(mark).padding(padding::top(5. * zoom)).into()
}
