use super::*;

/// The width the widest entry needs.
pub(super) fn natural_width<Message>(entries: &[Entry<Message>]) -> f32 {
    entries
        .iter()
        .map(|entry| match entry {
            Entry::Item {
                icon, label, badge, ..
            } => {
                font::measure(label, Type::LabelLarge)
                    + ROW_ROOM
                    + if icon.is_some() { ICON_ROOM } else { 0.0 }
                    + if badge.is_some() { BADGE_ROOM } else { 0.0 }
            }
            Entry::Heading(label) => font::measure(label, Type::LabelMedium) + 2.0 * 16.0,
            Entry::Note(note) => font::measure(note, Type::BodyMedium) + 2.0 * 16.0,
            Entry::Swatches {
                swatches, columns, ..
            } => {
                let across = (*columns).min(swatches.len()) as f32;
                across * SWATCH + (across - 1.0).max(0.0) * SWATCH_GAP + 2.0 * 12.0
            }
            Entry::Segments { segments, .. } => {
                segments
                    .iter()
                    .map(|segment| match segment.icon {
                        Some(_) => 32.0,
                        None => font::measure(&segment.label, Type::LabelLarge) + 2.0 * 12.0,
                    })
                    .sum::<f32>()
                    + 2.0 * segments.len() as f32
                    + 2.0 * 12.0
            }
            Entry::Divider | Entry::Picture { .. } => 0.0,
        })
        .fold(0.0, f32::max)
}

/// The width of a swatch, and the gap between swatches.
pub(super) const SWATCH: f32 = component::SWATCH_WIDTH;
pub(super) const SWATCH_GAP: f32 = 2.0;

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
            stays,
            badge,
        } => component::list_row_badged(
            icon,
            label,
            badge,
            0.0,
            checked,
            Some(Pick {
                message,
                close: !stays,
            }),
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
        Entry::Swatches {
            swatches,
            columns,
            stays,
        } => {
            let mut grid = column![].spacing(SWATCH_GAP).padding([4, 12]);
            let mut swatches = swatches.into_iter().peekable();
            while swatches.peek().is_some() {
                let line = swatches.by_ref().take(columns).map(|one| {
                    component::swatch(
                        one.color,
                        one.selected,
                        Pick {
                            message: one.message,
                            close: !stays,
                        },
                    )
                });
                grid = grid.push(crate::dir::row(line).spacing(SWATCH_GAP));
            }
            grid.into()
        }
        Entry::Segments { segments, stays } => container(component::connected(
            segments
                .into_iter()
                .map(|segment| {
                    let button = match segment.icon {
                        Some(glyph) => crate::icon_button(glyph),
                        None => crate::button(crate::button::Kind::Tonal, segment.label),
                    };
                    button
                        .kind(crate::button::Kind::Tonal)
                        .size(Height::ExtraSmall)
                        .selected(segment.selected)
                        .on_press(Pick {
                            message: segment.message,
                            close: !stays,
                        })
                })
                .collect(),
        ))
        .padding([4, 12])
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
