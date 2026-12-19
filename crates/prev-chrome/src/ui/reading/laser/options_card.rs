use super::*;

fn options_hairline(theme: &Theme) -> Color {
    bar::ink(theme).scale_alpha(if theme.extended_palette().is_dark {
        0.18
    } else {
        0.14
    })
}

fn section_heading<'a>(label: String) -> Element<'a, Event> {
    text(label)
        .size(bar::MENU_HEADING_SIZE)
        .font(iced::Font {
            weight: iced::font::Weight::Semibold,
            ..ui::font::TEXT
        })
        .style(|theme| text::Style {
            color: Some(bar::paper_hint(theme)),
        })
        .into()
}

fn section<'a>(label: String, values: impl Into<Element<'a, Event>>) -> Element<'a, Event> {
    Column::new()
        .spacing(8)
        .push(section_heading(label))
        .push(values)
        .into()
}

fn color_dot<'a>(rgb: [u8; 3], name: &'static str, selected: bool) -> Element<'a, Event> {
    let color = core_color(rgb);
    // 26×26 cell, 18 pt dot; 2 pt outer ring with 2 pt gap on selected (matches palette::dot).
    let dot = container(space())
        .width(18.0)
        .height(18.0)
        .style(move |_theme: &Theme| {
            container::Style::default()
                .background(color)
                .border(iced::border::rounded(9.0))
        });
    let btn = button(container(dot).center(26.0))
        .width(26.0)
        .height(26.0)
        .padding(0)
        .on_press(Event::SetColor(rgb))
        .style(move |theme, status| {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(Color::TRANSPARENT.into()),
                border: iced::border::rounded(13.0)
                    .width(if selected {
                        2.0
                    } else if hovered {
                        1.25
                    } else {
                        0.0
                    })
                    .color(if selected {
                        bar::title(theme)
                    } else {
                        bar::ink(theme).scale_alpha(0.35)
                    }),
                ..Default::default()
            }
        });
    bar::hover(btn, name.to_owned())
}

fn segment_button<'a>(
    label: String,
    tip: String,
    selected: bool,
    message: Event,
) -> Element<'a, Event> {
    let btn = button(
        container(text(label).size(bar::MENU_OPTION_SIZE).font(iced::Font {
            weight: iced::font::Weight::Medium,
            ..ui::font::TEXT
        }))
        .width(Fill)
        .height(24.0)
        .center_x(Fill)
        .center_y(24.0),
    )
    .width(Fill)
    .height(24.0)
    .padding(0)
    .on_press(message)
    .style(move |theme, status| bar::segment_style(theme, status, selected));
    bar::popover::explanation(btn, tip, bar::FilePlacement::Menu)
}

fn duration_label(duration: LaserTrailDuration) -> (String, &'static str) {
    match duration {
        LaserTrailDuration::Short => (crate::fl!("laser-short"), "0.7 s"),
        LaserTrailDuration::Medium => (crate::fl!("laser-medium"), "1.5 s"),
        LaserTrailDuration::Long => (crate::fl!("laser-long"), "3 s"),
    }
}

fn size_label(size: LaserSize) -> (String, &'static str) {
    match size {
        LaserSize::Small => (crate::fl!("laser-size-small"), "Small dot & trail"),
        LaserSize::Medium => (crate::fl!("laser-size-medium"), "Standard dot & trail"),
        LaserSize::Large => (
            crate::fl!("laser-size-large"),
            "Large presentation dot & trail",
        ),
    }
}

/// Shared Pen-style Laser Options popover card anchored under the top-bar Laser
/// button across PDF, Markdown, Photo, and SVG.
pub fn options_card<'a>(state: &'a LaserState) -> Element<'a, Event> {
    let mut dots = Row::new().spacing(4).align_y(Center);
    for (rgb, name) in PRESETS {
        dots = dots.push(color_dot(rgb, name, state.color == rgb));
    }

    let well_style = |theme: &Theme| {
        container::Style::default()
            .background(Scheme::of(theme).tab_well)
            .border(
                iced::border::rounded(8.0)
                    .width(1.0)
                    .color(bar::hairline(theme)),
            )
    };

    let mode_well = container(bar::pill::track(
        Row::new()
            .spacing(2)
            .align_y(Center)
            .push(segment_button(
                crate::fl!("laser-trail"),
                crate::fl!("laser-trail-hint"),
                state.tail,
                Event::SetTail(true),
            ))
            .push(segment_button(
                crate::fl!("laser-dot"),
                crate::fl!("laser-dot-hint"),
                !state.tail,
                Event::SetTail(false),
            )),
        2,
        Some(usize::from(!state.tail)),
    ))
    .width(Fill)
    .padding(2)
    .style(well_style);

    let mut size_row = Row::new().spacing(2).align_y(Center);
    for sz in LaserSize::ALL {
        let (label, tip) = size_label(sz);
        size_row = size_row.push(segment_button(
            label,
            tip.to_owned(),
            state.size == sz,
            Event::SetSize(sz),
        ));
    }
    let size_well = container(bar::pill::track(
        size_row,
        LaserSize::ALL.len(),
        LaserSize::ALL.iter().position(|&size| size == state.size),
    ))
    .width(Fill)
    .padding(2)
    .style(well_style);

    let mut panel = Column::new()
        .spacing(12)
        .push(section(crate::fl!("markup-section-color"), dots))
        .push(section(crate::fl!("laser-section-style"), mode_well))
        .push(section(crate::fl!("laser-section-size"), size_well));

    if state.tail {
        let mut dur_row = Row::new().spacing(2).align_y(Center);
        for d in LaserTrailDuration::ALL {
            let (label, tip) = duration_label(d);
            dur_row = dur_row.push(segment_button(
                label,
                tip.to_owned(),
                state.duration == d,
                Event::SetDuration(d),
            ));
        }
        panel = panel.push(section(
            crate::fl!("laser-section-length"),
            container(bar::pill::track(
                dur_row,
                LaserTrailDuration::ALL.len(),
                LaserTrailDuration::ALL
                    .iter()
                    .position(|&duration| duration == state.duration),
            ))
            .width(Fill)
            .padding(2)
            .style(well_style),
        ));
    }

    panel = panel.push(section(
        crate::fl!("laser-edge-bounce"),
        container(bar::pill::track(
            iced::widget::row![
                segment_button(
                    "On".into(),
                    "Let the laser dot bounce and settle at the window edge.".into(),
                    state.gravity,
                    Event::SetGravity(true)
                ),
                segment_button(
                    "Off".into(),
                    "Hide the laser dot when the pointer leaves the window.".into(),
                    !state.gravity,
                    Event::SetGravity(false)
                ),
            ]
            .spacing(2),
            2,
            Some(usize::from(!state.gravity)),
        ))
        .width(Fill)
        .padding(2)
        .style(well_style),
    ));

    let hint = text(crate::fl!("laser-hint"))
        .size(10.5)
        .style(|theme| text::Style {
            color: Some(bar::paper_hint(theme)),
        });

    let divider = bar::rule();

    let turn_off = button(
        Row::new()
            .height(Fill)
            .align_y(Center)
            .spacing(7)
            .push(bar::laser_icon(15, bar::SymbolTint::Ink))
            .push(text(crate::fl!("laser-turn-off")).size(12.0))
            .push(iced::widget::space::horizontal())
            .push(
                text(
                    crate::shortcuts::label(crate::shortcuts::Action::LaserPointer)
                        .unwrap_or_default(),
                )
                .size(bar::MENU_SHORTCUT_SIZE)
                .style(|theme| text::Style {
                    color: Some(bar::paper_hint(theme)),
                }),
            ),
    )
    .width(Fill)
    .height(28.0)
    .padding([0, 7])
    .style(|theme, status| bar::menu_row_style(theme, status, false))
    .on_press(Event::SetActive(false));

    panel = panel.push(hint).push(divider).push(turn_off);

    container(panel)
        .width(236.0)
        .padding(14)
        .style(|theme| {
            let mut style = bar::menu_surface(theme);
            style.border.color = options_hairline(theme);
            style.shadow.offset.y = 6.0;
            style.shadow.blur_radius = 18.0;
            style
        })
        .into()
}
