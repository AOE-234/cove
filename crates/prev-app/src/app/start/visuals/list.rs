use super::{column, *};

pub(super) fn list_row<'a>(
    file: &RecentFile,
    picture: Option<(&preview::Key, &preview::Picture)>,
    width: f32,
    (selected, returns): (bool, bool),
    circle: Option<Circle>,
    open: Message,
) -> Element<'a, Message> {
    let kind = Kind::of(&file.path);
    let slot = container(cover_object(
        file,
        kind,
        picture.map(|(_, pic)| pic),
        Size::new(44.0, 44.0),
        true,
        false,
    ))
    .center_x(44)
    .center_y(44);
    // The selection circle sits on the thumbnail's top-left corner.
    let slot = stack![
        slot,
        circle.map_or_else(|| space().into(), |c| selection_circle(c, 18.0)),
    ];
    let available = (width - 194.0).max(0.0);
    let (name, _) = fitted(file.name(), available, Type::TitleSmall, Cut::Middle);
    let kind_text = kind.name_of(&file.path);
    let (folder, _) = fitted(
        file.folder(),
        (available - 12.0 - ui::font::measure(&kind_text, Type::BodySmall)).max(0.0),
        Type::BodySmall,
        Cut::Start,
    );
    let date = file.date();
    // The selected row keeps its date, in the stronger secondary ink so it
    // reads at 4.5:1 or better on the selection, beside the Return key.
    let date = label(date, 12.0, Weight::Normal)
        .wrapping(text::Wrapping::None)
        .style(tint(if selected {
            |p: Palette| p.ink
        } else {
            |p: Palette| p.hint
        }));
    let tail: Element<'_, Message> = if returns {
        row![date, keycap("↩".into(), true)]
            .spacing(8)
            .align_y(Center)
            .into()
    } else {
        date.into()
    };
    let content = row![
        slot,
        column![
            label(name, NAME_SIZE, Weight::Medium)
                .style(tint(|p| p.title))
                .wrapping(text::Wrapping::None),
            row![
                label(kind_text, 12.0, Weight::Normal).style(tint(|p| p.ink)),
                label("·", 12.0, Weight::Normal).style(tint(|p| p.hint)),
                label(folder, 12.0, Weight::Normal)
                    .style(tint(|p| p.ink))
                    .wrapping(text::Wrapping::None),
            ]
            .spacing(5),
        ]
        .spacing(3),
        space().width(Fill),
        tail,
    ]
    .spacing(12)
    .align_y(Center)
    .height(LIST_HEIGHT);
    button(content)
        .padding(Padding {
            left: 10.0,
            right: 14.0,
            ..Padding::ZERO
        })
        .width(width)
        .height(LIST_HEIGHT)
        .on_press(open)
        .style(move |theme, status| {
            let p = Palette::new(theme);
            let pressed = status == button::Status::Pressed;
            let hovered = status == button::Status::Hovered && !selected;
            let fill = if pressed {
                Some(bar::pressed_fill(theme).into())
            } else if selected {
                Some(bar::tool_sel_fill(theme).into())
            } else {
                hovered.then_some(p.card.into())
            };
            button::Style {
                background: fill,
                text_color: p.title,
                border: if selected {
                    edge(12.0, 1.0, picked_outline(theme))
                } else if hovered {
                    edge(12.0, 1.0, p.stage_edge)
                } else {
                    border::rounded(12)
                },
                shadow: if hovered {
                    shadow(p.lift(), 4.0, 12.0)
                } else {
                    Shadow::default()
                },
                ..Default::default()
            }
        })
        .into()
}
