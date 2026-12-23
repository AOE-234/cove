use super::*;

/// The width the widest entry needs.
pub(super) fn natural_width<Message>(entries: &[Entry<Message>]) -> f32 {
    entries
        .iter()
        .map(|entry| match entry {
            Entry::Item { icon, label, .. } => {
                font::measure(label, Type::LabelLarge)
                    + ROW_ROOM
                    + if icon.is_some() { ICON_ROOM } else { 0.0 }
            }
            Entry::Heading(label) => font::measure(label, Type::LabelMedium) + 2.0 * 16.0,
            Entry::Note(note) => font::measure(note, Type::BodyMedium) + 2.0 * 16.0,
            Entry::Divider | Entry::Picture { .. } => 0.0,
        })
        .fold(0.0, f32::max)
}

/// A line of the menu.
pub(super) fn entry_view<'a, Message: Clone + 'a>(
    entry: Entry<Message>,
) -> Element<'a, Pick<Message>> {
    use iced::widget::{column, container};
    let quiet = |label: String, style: Type| {
        crate::aligned(crate::styled(label, style).style(crate::style::on_surface_variant))
    };
    match entry {
        Entry::Item {
            icon,
            label,
            message,
            checked,
        } => component::list_row(
            icon,
            label,
            checked,
            Pick {
                message,
                close: true,
            },
        )
        .into(),
        Entry::Divider => container(iced::widget::rule::horizontal(1).style(crate::style::divider))
            .padding([4, 0])
            .into(),
        Entry::Heading(label) => container(quiet(label, Type::LabelMedium))
            .padding(iced::Padding {
                top: 8.0,
                right: 16.0,
                bottom: 4.0,
                left: 16.0,
            })
            .into(),
        Entry::Note(note) => container(quiet(note, Type::BodyMedium))
            .padding([8, 16])
            .into(),
        Entry::Picture {
            image,
            label,
            message,
            action,
        } => {
            let preview = container(
                iced::widget::image(image)
                    .height(36)
                    .content_fit(iced::ContentFit::Contain),
            )
            .width(Fill)
            .height(44)
            .align_y(Vertical::Center)
            .padding([4, 8])
            // On white, as the picture will be on a page.
            .style(|_| iced::widget::container::Style {
                background: Some(Color::WHITE.into()),
                border: iced::border::rounded(shape::SMALL),
                ..Default::default()
            });
            let entry = crate::button::custom(
                crate::button::Kind::Row,
                column![preview, quiet(label, Type::LabelMedium)]
                    .spacing(4)
                    .padding([6, 0]),
            )
            .height(76.0)
            .width(Fill)
            .shape(crate::button::Shape::Square)
            .on_press(Pick {
                message,
                close: true,
            });
            let line: Element<'a, Pick<Message>> = match action {
                Some(action) => crate::row![
                    entry,
                    component::tip(
                        crate::icon_button(action.icon)
                            .size(Height::ExtraSmall)
                            .on_press(Pick {
                                message: action.message,
                                close: false,
                            }),
                        action.label,
                    )
                ]
                .spacing(4)
                .align_y(Vertical::Center)
                .into(),
                None => entry.into(),
            };
            container(line).padding([0, 8]).into()
        }
    }
}

/// `content` cut short with an ellipsis to fit `room` pixels.
pub(super) fn fit(content: &str, style: Type, room: f32) -> String {
    if font::measure(content, style) <= room {
        return content.to_owned();
    }
    // Where each prefix of `content` ends, shortest first.
    let ends: Vec<usize> = content
        .char_indices()
        .map(|(index, _)| index)
        .skip(1)
        .chain(std::iter::once(content.len()))
        .collect();
    let cut = |count: usize| format!("{}…", content[..ends[count - 1]].trim_end());
    // The most characters that fit, found by halving.
    let (mut low, mut high) = (0, ends.len() - 1);
    while low < high {
        let middle = (low + high).div_ceil(2);
        if font::measure(&cut(middle), style) <= room {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    if low == 0 { "…".to_owned() } else { cut(low) }
}

/// One line of text laid out as the button draws it.
pub(super) fn line(
    content: String,
    font: Font,
    size: f32,
    line_height: f32,
    width: f32,
) -> text::Text {
    text::Text {
        content,
        bounds: Size::new(width, line_height),
        size: Pixels(size),
        line_height: LineHeight::Absolute(Pixels(line_height)),
        font,
        align_x: text::Alignment::Left,
        align_y: Vertical::Center,
        shaping: text::Shaping::Advanced,
        wrapping: text::Wrapping::None,
    }
}
