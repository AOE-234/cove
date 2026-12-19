use super::*;

pub(super) fn attached_sheet<'a>(
    top: Element<'a, Message>,
    contents: Element<'a, Message>,
    size: Size,
    highlight_remove: bool,
) -> Element<'a, Message> {
    let sheet_card = container(contents)
        .width(size.width)
        .height(size.height)
        .clip(true)
        .style(move |theme| {
            let dark = theme.extended_palette().is_dark;
            container::Style {
                background: Some(bar::menu_fill(theme).into()),
                border: iced::Border {
                    color: if highlight_remove {
                        bar::accent(theme)
                    } else {
                        bar::hairline(theme)
                    },
                    width: if highlight_remove { 1.5 } else { 1.0 },
                    radius: iced::border::Radius {
                        top_left: 0.0,
                        top_right: 0.0,
                        bottom_right: 14.0,
                        bottom_left: 14.0,
                    },
                },
                shadow: Shadow {
                    color: Color::BLACK.scale_alpha(if dark { 0.45 } else { 0.18 }),
                    offset: Vector::new(0.0, 10.0),
                    blur_radius: 30.0,
                },
                ..Default::default()
            }
        });

    let scrim_and_sheet = container(container(sheet_card).width(Fill).align_x(Center))
        .width(Fill)
        .height(Fill)
        .style(|theme| {
            let dark = theme.extended_palette().is_dark;
            container::Style::default().background(Color::BLACK.scale_alpha(if dark {
                0.30
            } else {
                0.09
            }))
        });

    iced::widget::column![top, scrim_and_sheet]
        .width(Fill)
        .height(Fill)
        .into()
}

pub(super) fn section_heading<'a>(label: String) -> Element<'a, Message> {
    container(text(label).size(13).font(semibold()).style(title_style))
        .height(SECTION_HEADING_H)
        .align_y(Center)
        .into()
}

fn in_bar_badge<'a>() -> Element<'a, Message> {
    container(
        text("✓")
            .size(9.5)
            .font(semibold())
            .style(|theme| text::Style {
                color: Some(bar::accent_badge(theme).1),
            }),
    )
    .center(16.0)
    .style(|theme| {
        container::Style::default()
            .background(bar::accent_badge(theme).0)
            .border(iced::border::rounded(8.0))
    })
    .into()
}

pub(super) fn card_container<'a>(
    content: Element<'a, Message>,
    width: f32,
    height: f32,
    on_bar: bool,
    lifted: bool,
) -> Element<'a, Message> {
    let base = container(content)
        .width(width)
        .height(height)
        .center_x(width)
        .center_y(height)
        .style(move |theme| {
            let s = Scheme::of(theme);
            let bg = if lifted {
                Color::TRANSPARENT
            } else if on_bar {
                if s.dark {
                    s.surface_container_low
                } else {
                    s.surface_container
                }
            } else if s.dark {
                s.chrome
            } else {
                s.surface_container_low
            };
            container::Style::default().background(bg).border(
                iced::border::rounded(12.0).width(1.0).color(if lifted {
                    bar::accent(theme).scale_alpha(0.55)
                } else if on_bar {
                    bar::accent(theme).scale_alpha(0.28)
                } else {
                    bar::hairline(theme)
                }),
            )
        });
    let card: Element<'a, Message> = if on_bar && !lifted {
        let badge_layer = container(in_bar_badge())
            .width(width)
            .height(height)
            .padding(iced::Padding {
                top: 5.0,
                right: 5.0,
                bottom: 0.0,
                left: 0.0,
            })
            .align_x(iced::alignment::Horizontal::Right)
            .align_y(iced::alignment::Vertical::Top);
        stack![base, badge_layer].width(width).height(height).into()
    } else {
        base.into()
    };
    iced::widget::mouse_area(card)
        .interaction(mouse::Interaction::Grab)
        .into()
}

pub(super) fn setting_card<'a>(
    window: &'a PdfWindow,
    viewer: &'a PdfViewer,
    item: Item,
    width: f32,
    on_bar: bool,
    lifted: bool,
) -> Element<'a, Message> {
    let face = capsules::card_face(window, item, viewer);
    let label = text(capsules::label(item))
        .size(11)
        .style(move |theme| text::Style {
            color: Some(if on_bar {
                bar::paper_hint(theme)
            } else {
                bar::ink(theme)
            }),
        });
    let content = Column::new()
        .align_x(Center)
        .spacing(6)
        .push(face)
        .push(label);
    card_container(content.into(), width, SETTING_CARD_H, on_bar, lifted)
}

pub(super) fn default_set_well<'a>(
    viewer: &'a PdfViewer,
    inner_width: f32,
) -> Element<'a, Message> {
    let default_bar = MarkupBar::default();
    let fit = Fit::new(&default_bar, (inner_width - 16.0).max(200.0) + super::LEAD);
    let mut row = Row::new().spacing(4).align_y(Center);
    for slot in &fit.slots {
        row = row.push(capsules::tool_face(
            slot.item, viewer, fit.named, slot.width,
        ));
    }
    bar::hover(
        button(
            container(row)
                .width(inner_width)
                .height(DEFAULT_WELL_H)
                .padding([0, 8])
                .align_y(Center)
                .clip(true),
        )
        .padding(0)
        .style(|theme, status| bar::choice_style(theme, status, false))
        .on_press(Message::Customize(Customize::ResetStrip)),
        crate::fl!("toolbar-reset-strip"),
    )
}

pub(super) fn sheet_header<'a>(
    window: &PdfWindow,
    state: &crate::pdf::window::Customizing,
    removing: Option<String>,
    width: f32,
) -> Element<'a, Message> {
    let full = state.target == TargetBar::FullScreen;
    let title = if full {
        crate::fl!("toolbar-customize-title-full-screen")
    } else {
        crate::fl!("toolbar-customize-title")
    };
    let heading = text(title).size(15).font(semibold()).style(title_style);
    let mut top = Row::new().align_y(Center).push(heading);
    if full && width > 700. {
        top = top
            .push(space().width(16.))
            .push(text(crate::fl!("toolbar-customize-full-screen-hint")).size(11.5))
            .push(space().width(5.))
            .push(text(crate::fl!("toolbar-shared-markup")).size(11.5));
    }
    let accent = removing.is_some();
    let tip = if let Some(item) = removing {
        crate::fl!("markup-customize-drop-remove", item = item)
    } else if let Some(item) = state.tray_selected {
        crate::fl!("toolbar-tray-keys", tool = window.tool_name(item))
    } else if let Some(item) = state.selected {
        let row = if state.strip_selected {
            crate::fl!("toolbar-markup-row")
        } else {
            crate::fl!("toolbar-main-row")
        };
        crate::fl!("toolbar-row-keys", row = row, tool = window.tool_name(item))
    } else if width > 650. {
        crate::fl!("toolbar-unified-hint")
    } else {
        crate::fl!("toolbar-unified-hint-short")
    };
    let subtitle = text(crate::pdf::window::reading_bar::fit_text(
        &tip,
        12.,
        width - 2. * PAD_X,
    ))
    .size(12)
    .wrapping(text::Wrapping::None)
    .style(move |theme| text::Style {
        color: Some(if accent {
            bar::accent(theme)
        } else {
            bar::paper_hint(theme)
        }),
    });
    container(Column::new().spacing(3).push(top).push(subtitle))
        .width(Fill)
        .height(HEADER_H)
        .padding([0., PAD_X])
        .align_y(Center)
        .into()
}

pub(super) fn sheet_footer<'a>(can_reset: bool) -> Element<'a, Message> {
    let reset = button(
        container(text(crate::fl!("toolbar-reset")).size(12.5))
            .height(28)
            .align_y(Center),
    )
    .height(28)
    .padding([0, 12])
    .on_press_maybe(can_reset.then_some(Message::Customize(Customize::Reset)))
    .style(move |theme, status| {
        let s = Scheme::of(theme);
        if !can_reset {
            return button::Style {
                background: Some(bar::field(theme).into()),
                text_color: s.disabled,
                border: iced::border::rounded(8.0),
                ..Default::default()
            };
        }
        let bg = match status {
            button::Status::Pressed => s.pressed,
            button::Status::Hovered => s.hover,
            _ => bar::field(theme),
        };
        button::Style {
            background: Some(bg.into()),
            text_color: bar::title(theme),
            border: iced::border::rounded(8.0)
                .width(1.0)
                .color(bar::hairline(theme)),
            ..Default::default()
        }
    });
    let done = button(
        container(text(crate::fl!("toolbar-done")).size(12.5).font(semibold()))
            .height(28)
            .align_y(Center),
    )
    .height(28)
    .padding([0, 18])
    .on_press(Message::Customize(Customize::Done))
    .style(|theme, status| button::Style {
        background: Some(bar::cta_fill(theme, status).into()),
        text_color: bar::cta_ink(theme),
        border: iced::border::rounded(8.0),
        ..Default::default()
    });
    container(
        Row::new()
            .align_y(Center)
            .push(reset)
            .push(space().width(8.))
            .push(bar::hover(
                favorites::small_button(crate::fl!("toolbar-new-favorite"), FavoriteEvent::New),
                crate::fl!("toolbar-favorite-keys"),
            ))
            .push(space::horizontal())
            .push(done),
    )
    .width(Fill)
    .height(FOOTER_H)
    .padding([0.0, PAD_X])
    .align_y(Center)
    .into()
}
