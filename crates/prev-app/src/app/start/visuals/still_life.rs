use super::{column, *};

fn paper_color(theme: &Theme) -> Color {
    bar::tone(theme, 0xffffff, 0xf0f1f3)
}
fn back_color(theme: &Theme) -> Color {
    bar::tone(theme, 0xedeff2, 0xd5d8de)
}
fn note_color(theme: &Theme) -> Color {
    bar::tone(theme, 0xfefcf5, 0xede9dc)
}

fn object<'a>(
    content: impl Into<Element<'a, Message>>,
    size: Size,
    radius: f32,
    fill: impl Fn(&Theme) -> Background + 'a,
    mini: bool,
    lifted: bool,
) -> Element<'a, Message> {
    let framed = container(content)
        .width(size.width)
        .height(size.height)
        .style(move |theme| {
            let p = Palette::new(theme);
            box_style(
                fill(theme),
                edge(radius, 1.0, p.doc_edge),
                if mini {
                    shadow(p.doc_far, 2.0, 5.0)
                } else {
                    shadow(p.doc_near, 1.0, 2.0)
                },
            )
        });
    if mini {
        return framed.into();
    }
    container(framed)
        .style(move |theme| {
            let p = Palette::new(theme);
            let shade = if lifted {
                p.doc_far
                    .scale_alpha(if p.dark { 1.25 } else { 0.20 / 0.14 })
            } else {
                p.doc_far
            };
            container::Style::default()
                .border(border::rounded(radius))
                .shadow(shadow(
                    shade,
                    if lifted { 10.0 } else { 6.0 },
                    if lifted { 22.0 } else { 14.0 },
                ))
        })
        .into()
}

fn backs<'a>(size: Size) -> Element<'a, Message> {
    container(space())
        .width(size.width)
        .height(size.height)
        .style(|theme| {
            let p = Palette::new(theme);
            box_style(
                back_color(theme),
                edge(3.0, 1.0, p.doc_edge),
                shadow(p.doc_near, 1.0, 2.0),
            )
        })
        .into()
}

pub(super) fn cover_object<'a>(
    file: &RecentFile,
    kind: Kind,
    picture: Option<&preview::Picture>,
    bounds: Size,
    mini: bool,
    hover: bool,
) -> Element<'a, Message> {
    if let Some(picture) = picture
        && let image::Handle::Rgba { width, height, .. } = picture.handle
    {
        let back = kind == Kind::Pdf && picture.pages >= 2 && !mini;
        let scale = (bounds.width / width as f32).min(bounds.height / height as f32);
        let size = Size::new(
            (width as f32 * scale).round(),
            (height as f32 * scale).round(),
        );
        let radius = match (kind, mini) {
            (Kind::Photo, true) => 4.0,
            (Kind::Photo, false) => 8.0,
            (_, true) => 2.0,
            _ => 3.0,
        };
        // A drawing is shown on the paper, as the filmstrip shows it; its
        // clear parts would otherwise take the tray's colour.
        let drawing = is_svg(&file.path);
        let picture = object(
            image(picture.handle.clone())
                .width(size.width)
                .height(size.height)
                .border_radius(radius),
            size,
            radius,
            move |theme| {
                if drawing {
                    paper_color(theme).into()
                } else {
                    Color::TRANSPARENT.into()
                }
            },
            mini,
            hover,
        );
        return if back {
            stack![
                space().width(size.width).height(size.height),
                place(5.0, -5.0, backs(size)),
                picture,
            ]
            .into()
        } else {
            picture
        };
    }
    let height = bounds.height;
    let note_size = Size::new((height * 0.77).round(), height);
    let kind_size = Size::new(
        if kind == Kind::Photo {
            (height * 4.0 / 3.0).round().min(bounds.width)
        } else {
            note_size.width
        },
        if mini && kind == Kind::Photo {
            33.0
        } else {
            height
        },
    );
    match kind {
        Kind::Markdown => note_sheet(note_size, mini, false, hover),
        Kind::Photo => {
            let contents = designed_label(
                Icon::Image,
                if mini { 16.0 } else { 30.0 },
                kind.name_of(&file.path).to_uppercase(),
                mini,
            );
            object(
                container(contents).center(Fill).style(|theme| {
                    container::Style::default().color(bar::tone(theme, 0x2f5e9e, 0x8db4e8))
                }),
                kind_size,
                if mini { 4.0 } else { 8.0 },
                |theme| {
                    gradient(
                        bar::tone(theme, 0xdce6f2, 0x263240),
                        bar::tone(theme, 0xcddaea, 0x212b37),
                    )
                },
                mini,
                hover,
            )
        }
        _ => {
            let pdf = kind == Kind::Pdf;
            let tag = if pdf {
                "PDF".into()
            } else {
                file.path
                    .extension()
                    .map(|ext| {
                        ext.to_string_lossy()
                            .chars()
                            .take(4)
                            .collect::<String>()
                            .to_uppercase()
                    })
                    .unwrap_or_default()
            };
            let glyph = icon::filled(
                if pdf { Icon::PictureAsPdf } else { Icon::Draft },
                if mini { 16 } else { 21 },
            );
            let mark = container(glyph)
                .center_x(if mini { 24 } else { 40 })
                .center_y(if mini { 24 } else { 40 })
                .style(move |_| {
                    container::Style::default()
                        .border(border::rounded(20))
                        .background(if pdf { rgb(0xf4e6e1) } else { rgb(0xeceef0) })
                        .color(if pdf { rgb(0xa6462b) } else { rgb(0x5a6069) })
                });
            let mut contents = column![mark].align_x(Center).spacing(7);
            if !mini {
                contents = contents.push(label(tag, 8.5, Weight::Bold).color(if pdf {
                    rgb(0x9e4229)
                } else {
                    rgb(0x5a6069)
                }));
            }
            object(
                container(contents).center(Fill),
                kind_size,
                3.0,
                |theme| paper_color(theme).into(),
                mini,
                hover,
            )
        }
    }
}

fn designed_label<'a>(glyph: Icon, size: f32, tag: String, mini: bool) -> Element<'a, Message> {
    let mut contents = column![icon::filled(glyph, size)]
        .align_x(Center)
        .spacing(7);
    if !mini {
        contents = contents.push(label(tag, 8.5, Weight::Bold));
    }
    contents.into()
}

fn note_sheet<'a>(size: Size, mini: bool, desk: bool, hover: bool) -> Element<'a, Message> {
    let green = rgb(0x2e7048);
    let glyph = icon::filled(Icon::StickyNote, if mini || desk { 15 } else { 17 }).color(green);
    if mini {
        return object(
            container(glyph).center(Fill),
            size,
            3.0,
            |theme| note_color(theme).into(),
            true,
            false,
        );
    }
    let (first, step, count) = if desk {
        (26.0, 10.0, 7)
    } else {
        (28.0, 11.0, 9)
    };
    let mut note = stack![
        space().width(size.width).height(size.height),
        place(
            if desk { 8.0 } else { 9.0 },
            if desk { 7.0 } else { 8.0 },
            glyph
        ),
        place(
            if desk { 27.0 } else { size.width - 22.0 },
            10.0,
            label("MD", if desk { 8.0 } else { 8.5 }, Weight::Bold).color(green)
        ),
    ];
    for index in 0..count {
        note = note.push(place(
            0.0,
            first + index as f32 * step,
            container(space())
                .width(size.width)
                .height(1)
                .style(|theme| {
                    container::Style::default().background(
                        rgb(0x1c1e21).scale_alpha(if Palette::new(theme).dark {
                            0.13
                        } else {
                            0.10
                        }),
                    )
                }),
        ));
    }
    object(
        note,
        size,
        4.0,
        |theme| note_color(theme).into(),
        false,
        hover,
    )
}

pub(super) fn welcome<'a>(
    id: window::Id,
    cleared: bool,
    height: f32,
    width: f32,
) -> Element<'a, Message> {
    let slack = height - 114.0 - 312.0;
    let top = (slack / 2.0 - 16.0).max((slack / 2.0).min(12.0)).max(0.0);
    let desk = container(still_life())
        .width(456.0_f32.min(width - 2.0 * SIDE))
        .height(164)
        .align_x(Center)
        .align_y(iced::alignment::Vertical::Bottom)
        .padding(Padding {
            bottom: 20.0,
            ..Padding::ZERO
        })
        .style(|theme| {
            let p = Palette::new(theme);
            box_style(
                p.stage(theme, false),
                edge(20.0, 1.0, p.stage_edge),
                shadow(
                    Color::BLACK.scale_alpha(if p.dark { 0.25 } else { 0.06 }),
                    1.0,
                    2.0,
                ),
            )
        });
    let heading = if cleared {
        prev::fl!("app-start-cleared")
    } else {
        prev::fl!("app-start-welcome")
    };
    let _ = (id, top);
    container(
        column![
            desk,
            space().height(24),
            container(label(heading, 24.0, Weight::Semibold).style(tint(|p| p.title))).center_y(32),
            space().height(6),
            container(
                label(prev::fl!("app-start-subtitle"), 14.0, Weight::Normal).style(tint(|p| p.ink))
            )
            .center_y(20),
        ]
        .align_x(Center),
    )
    .center(Fill)
    .into()
}

fn place<'a>(x: f32, y: f32, content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content)
        .padding(Padding {
            left: x,
            top: y,
            ..Padding::ZERO
        })
        .into()
}

fn block<'a>(
    width: f32,
    height: f32,
    radius: impl Into<border::Radius>,
    fill: impl Fn(&Theme) -> Color + 'a,
) -> Element<'a, Message> {
    let radius = radius.into();
    container(space())
        .width(width)
        .height(height)
        .style(move |theme| {
            container::Style::default()
                .background(fill(theme))
                .border(edge(radius, 0.0, Color::TRANSPARENT))
        })
        .into()
}

fn still_life<'a>() -> Element<'a, Message> {
    let note = note_sheet(Size::new(78.0, 100.0), false, true, false);
    let photo = stack![
        space().width(128).height(90),
        place(
            88.0,
            14.0,
            block(18.0, 18.0, 9.0, |t| bar::tone(t, 0xf2c14e, 0xe9b649))
        ),
        place(
            0.0,
            50.0,
            block(
                84.0,
                40.0,
                border::Radius {
                    top_left: 42.0,
                    top_right: 42.0,
                    bottom_right: 0.0,
                    bottom_left: 8.0
                },
                |t| bar::tone(t, 0xa9cfb0, 0x93bc9c)
            )
        ),
        place(
            34.0,
            58.0,
            block(
                94.0,
                32.0,
                border::Radius {
                    top_left: 47.0,
                    top_right: 47.0,
                    bottom_right: 8.0,
                    bottom_left: 0.0
                },
                |t| bar::tone(t, 0x6fa884, 0x5e9672)
            )
        ),
    ];
    let photo = object(
        photo,
        Size::new(128.0, 90.0),
        8.0,
        |t| {
            gradient(
                bar::tone(t, 0xc9dcec, 0xa9c2d8),
                bar::tone(t, 0xeef1ec, 0xd9dfda),
            )
        },
        false,
        false,
    );

    let mark = |_: &Theme| rgb(0xb8573b);
    let tint_line = |_: &Theme| rgb(0xddbbad);
    let mut contents = stack![
        space().width(90).height(116),
        place(10.0, 12.0, block(38.0, 4.0, 2.0, mark)),
        place(10.0, 20.0, block(24.0, 2.5, 1.25, tint_line)),
        place(10.0, 58.0, block(70.0, 20.0, 2.0, |_| rgb(0xfbede6))),
        place(10.0, 58.0, block(2.0, 20.0, 1.0, mark)),
        place(15.0, 63.0, block(52.0, 2.5, 1.25, tint_line)),
        place(15.0, 69.0, block(44.0, 2.5, 1.25, tint_line)),
        place(64.0, 6.0, icon::icon(Icon::Check, 19).color(rgb(0xb8573b))),
        place(
            38.0,
            96.0,
            icon::icon(Icon::Gesture, 16).color(rgb(0xb8573b))
        ),
    ];
    for (width, y) in [
        (70.0, 31.0),
        (64.0, 37.0),
        (70.0, 43.0),
        (52.0, 49.0),
        (70.0, 86.0),
        (58.0, 92.0),
        (66.0, 98.0),
    ] {
        contents = contents.push(place(10.0, y, block(width, 2.5, 1.25, |_| rgb(0xd9d1c9))));
    }
    let dimensions = Size::new(90.0, 116.0);
    let page = object(
        contents,
        dimensions,
        3.0,
        |theme| paper_color(theme).into(),
        false,
        true,
    );
    stack![
        space().width(262).height(126),
        place(0.0, 26.0, note),
        place(134.0, 36.0, photo),
        place(67.0, 0.0, backs(dimensions)),
        place(61.0, 6.0, page),
    ]
    .into()
}
