use super::{column, *};

/// Measure the actual two-line caption on a cache miss. Three words can
/// need three lines even when their total width suggests two.
pub(in super::super) fn grid_name_fits(content: &str, width: f32) -> bool {
    use iced::advanced::graphics::text::Paragraph;
    use iced::advanced::text::{self, Paragraph as _};
    let paragraph = Paragraph::with_text(text::Text {
        content,
        bounds: Size::new(width, f32::INFINITY),
        size: iced::Pixels(NAME_SIZE),
        line_height: text::LineHeight::Absolute(GRID_NAME_LINE.into()),
        font: Type::TitleSmall.font(false),
        align_x: Default::default(),
        align_y: iced::alignment::Vertical::Top,
        shaping: text::Shaping::default(),
        wrapping: text::Wrapping::WordOrGlyph,
    });
    paragraph.min_height() <= 2. * GRID_NAME_LINE
}

pub(super) fn cover_tile<'a>(
    file: &RecentFile,
    picture: Option<(&preview::Key, &preview::Picture)>,
    layout: Layout,
    (selected, returns): (bool, bool),
    (hover, pressed): (bool, bool),
    circle: Option<Circle>,
    open: Message,
) -> Element<'a, Message> {
    let width = layout.width;
    let kind = Kind::of(&file.path);
    let tray = container(cover_object(
        file,
        kind,
        picture.map(|(_, pic)| pic),
        Size::new(width - 48.0, layout.tray - 34.0),
        false,
        hover,
    ))
    .width(width)
    .height(layout.tray)
    .align_x(Center)
    .align_y(iced::alignment::Vertical::Bottom)
    .padding(Padding {
        bottom: if hover { 19.0 } else { 16.0 },
        ..Padding::ZERO
    })
    .style(move |theme| {
        let p = Palette::new(theme);
        box_style(
            if pressed {
                bar::pressed_fill(theme).into()
            } else {
                p.stage(theme, hover)
            },
            edge(14.0, 1.0, p.stage_edge),
            if hover {
                shadow(p.lift(), 8.0, 20.0)
            } else {
                Shadow::default()
            },
        )
    });
    let tray = stack![
        tray,
        container(if returns {
            keycap("↩".into(), true)
        } else {
            space().into()
        })
        .width(Fill)
        .height(Fill)
        .align_x(iced::alignment::Horizontal::Right)
        .padding(10),
        // The selection circle takes the corner opposite the Return key,
        // clear of the name below and of the picture's middle.
        container(circle.map_or_else(|| space().into(), |c| selection_circle(c, 22.0)))
            .width(Fill)
            .height(Fill)
            .padding(10),
    ];
    let tray = container(tray).padding(RING_INSET).style(move |theme| {
        container::Style::default().border(edge(
            19.0,
            2.0,
            if selected {
                bar::accent(theme)
            } else {
                Color::TRANSPARENT
            },
        ))
    });
    let (name, _) = fitted(
        file.name(),
        (width - 4.0).max(0.),
        Type::TitleSmall,
        Cut::Grid,
    );
    let date = file.date();
    let date_width = ui::font::measure(&date, Type::BodySmall);
    let (folder, _) = fitted(
        file.folder(),
        (width - 18.0 - date_width).max(0.0),
        Type::BodySmall,
        Cut::Start,
    );
    let mut caption = row![].align_y(Center).spacing(5);
    if !date.is_empty() {
        caption = caption
            .push(label(date, 12.0, Weight::Medium).style(tint(|p| p.ink)))
            .push(label("·", 12.0, Weight::Normal).style(tint(|p| p.hint)));
    }
    let caption = caption.push(
        label(folder, 12.0, Weight::Normal)
            .wrapping(text::Wrapping::None)
            .style(tint(|p| p.hint)),
    );
    let content = column![
        tray,
        space().height(GRID_NAME_GAP),
        // The name takes the lines it needs (at most two), so the date and
        // folder line sits GRID_CAPTION_GAP below it rather than below an
        // empty second line.
        container(
            label(name, NAME_SIZE, Weight::Medium)
                .line_height(text::LineHeight::Absolute(GRID_NAME_LINE.into()))
                .wrapping(text::Wrapping::WordOrGlyph)
                .style(tint(|p| p.title))
        )
        .width(width)
        .max_height(2.0 * GRID_NAME_LINE)
        .padding([0, 2])
        .clip(true),
        space().height(GRID_CAPTION_GAP),
        container(caption)
            .width(width)
            .height(GRID_FOLDER_LINE)
            .padding([0, 2])
            .clip(true),
    ]
    .align_x(Center);
    button(content)
        .width(width + 2.0 * RING_INSET)
        .height(layout.height + RING_INSET)
        .padding(0)
        .on_press(open)
        .style(|theme, _| button::Style {
            text_color: bar::title(theme),
            ..Default::default()
        })
        .into()
}
