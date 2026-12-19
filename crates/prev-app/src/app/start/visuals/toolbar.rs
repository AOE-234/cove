use super::{column, *};

const OPEN_HEIGHT: f32 = 40.0;
/// The ▾ part of Open Both (Open 3, …), and the whole button's width.
const CHOICES_WIDTH: f32 = 38.0;
const SEVERAL_WIDTH: f32 = 196.0;

/// Where the ▾'s menu opens, in window points, for a Start page `size`
/// (the whole window): its bottom 6 points above the button, its left
/// edge at the button's.
pub fn choices_at(size: Size) -> iced::Point {
    iced::Point::new(
        (size.width - SEVERAL_WIDTH) / 2.0,
        size.height - (72.0 + OPEN_HEIGHT) / 2.0 - 6.0,
    )
}

fn cta_style(
    theme: &Theme,
    status: button::Status,
    radius: border::Radius,
    lifted: bool,
) -> button::Style {
    let s = ui::Scheme::of(theme);
    button::Style {
        background: Some(bar::cta_fill(theme, status).into()),
        text_color: bar::cta_ink(theme),
        border: Border {
            radius,
            ..Border::default()
        },
        shadow: if lifted {
            shadow(
                Color::BLACK.scale_alpha(if s.dark { 0.30 } else { 0.16 }),
                1.0,
                2.0,
            )
        } else {
            Shadow::default()
        },
        ..Default::default()
    }
}

/// Open…, or with `several` recent files picked, Open Both (Open 3, …):
/// one button that opens them the saved way, and a ▾ beside it with the
/// three ways.
fn bottom_open_capsule(
    id: window::Id,
    several: usize,
    choices: iced::Point,
) -> Element<'static, Message> {
    let height = OPEN_HEIGHT;
    let round = height / 2.0;
    let face = |name: String| {
        container(
            row![
                icon::icon(Icon::FolderOpen, 17.0),
                label(name, 15.0, Weight::Semibold),
            ]
            .spacing(8.0)
            .align_y(Center),
        )
        .center_x(Fill)
        .center_y(height)
    };
    let control: Element<'static, Message> = if several > 1 {
        let name = if several == 2 {
            prev::fl!("app-start-open-both")
        } else {
            prev::fl!("app-start-open-count", count = several)
        };
        let main = button(face(name))
            .width(Fill)
            .height(height)
            .padding(Padding {
                left: 16.0,
                right: 8.0,
                ..Padding::ZERO
            })
            .on_press(Message::StartOpenSeveral(id, None))
            .style(move |theme, status| {
                cta_style(theme, status, border::Radius::default().left(round), false)
            });
        let more = button(
            container(icon::icon(Icon::ExpandMore, 18.0))
                .center_x(Fill)
                .center_y(height),
        )
        .width(CHOICES_WIDTH)
        .height(height)
        .padding(Padding {
            right: 4.0,
            ..Padding::ZERO
        })
        .on_press(Message::StartOpenChoices(id, choices))
        .style(move |theme, status| {
            cta_style(theme, status, border::Radius::default().right(round), false)
        });
        let more = bar::hover(more, prev::fl!("app-start-open-choices"));
        let seam = container(space().width(1).height(22)).style(|theme| {
            container::Style::default().background(bar::cta_ink(theme).scale_alpha(0.28))
        });
        let parts = row![main, container(seam).center_y(height), more].align_y(Center);
        container(parts)
            .width(SEVERAL_WIDTH)
            .height(height)
            .style(move |theme| {
                let s = ui::Scheme::of(theme);
                container::Style::default()
                    .background(bar::cta_fill(theme, button::Status::Active))
                    .border(border::rounded(round))
                    .shadow(shadow(
                        Color::BLACK.scale_alpha(if s.dark { 0.30 } else { 0.16 }),
                        1.0,
                        2.0,
                    ))
            })
            .into()
    } else {
        button(face(prev::fl!("app-start-open")))
            .width(iced::Length::Fixed(164.0))
            .height(height)
            .padding(Padding {
                left: 16.0,
                right: 20.0,
                ..Padding::ZERO
            })
            .on_press(Message::Perform(id, Action::Open))
            .style(move |theme, status| cta_style(theme, status, round.into(), true))
            .into()
    };
    let wrapped = container(control).style(move |theme| {
        let s = ui::Scheme::of(theme);
        container::Style::default()
            .border(border::rounded(height / 2.0))
            .shadow(shadow(
                s.filled.scale_alpha(if s.dark { 0.22 } else { 0.28 }),
                6.0,
                16.0,
            ))
    });
    if several > 1 {
        wrapped.into()
    } else {
        bar::hover(wrapped, action_tip(Action::Open))
    }
}

pub(super) fn toolbar<'a>(
    id: window::Id,
    start: &'a Start,
    selected: Option<Target>,
    show_recents: bool,
    view: StartView,
    width: f32,
) -> Element<'a, Message> {
    let left_pad = 90.0;
    let brand = row![
        brand_image(20.0),
        label("Cove", 15.0, Weight::Semibold).style(tint(|p| p.title)),
    ]
    .spacing(7)
    .align_y(Center);
    let settings = bar::hover(
        bar::shade::eased(
            button(
                container(icon::icon(Icon::Settings, 16))
                    .center_x(30)
                    .center_y(30),
            )
            .padding(0)
            .on_press(Message::Perform(id, Action::Settings))
            .style(|theme, status| chrome_button(theme, status, 8.0, false)),
        ),
        action_tip(Action::Settings),
    );
    let mut right = row![].align_y(Center).spacing(8);
    if show_recents {
        right = right.push(view_switch(id, view));
    }
    #[cfg(feature = "public-updates")]
    if let Some(update) = super::update_button::button_view() {
        right = right.push(update);
    }
    right = right.push(settings);

    let drag_layer: Element<'a, Message> = {
        {
            container(
                mouse_area(space().width(Fill).height(Fill)).on_press(Message::StartBarPressed(id)),
            )
            .padding(Padding {
                top: 2.0,
                ..Padding::ZERO
            })
            .width(Fill)
            .height(Fill)
            .into()
        }
    };

    let sides = container(
        row![
            brand,
            space().width(Fill),
            ui::drag_region::no_drag(iced::widget::opaque(right)),
        ]
        .width(Fill)
        .align_y(Center),
    )
    .padding(Padding {
        left: left_pad,
        right: 10.0,
        ..Padding::ZERO
    })
    .width(Fill)
    .height(Fill)
    .align_y(Center);

    let search_width = (width * 0.36)
        .clamp(220.0, 340.0)
        .min((width - 340.0).max(180.0));
    let mut layers = stack![drag_layer, sides];
    if show_recents && width >= 560.0 {
        // Search sits centred between the Cove mark's ink
        // and the view switch's edge, so the space before it equals the
        // space after it.
        let mark_end = left_pad
            + 20.0
            + 7.0
            + bar::text_ink("Cove", 15.0, bar::name_font()).map_or(36.0, |(_, right)| right);
        let controls = width - 10.0 - 30.0 - 8.0 - 60.0;
        #[cfg(feature = "public-updates")]
        let controls = controls
            - if super::update_button::shown() {
                38.0
            } else {
                0.0
            };
        let shift = (mark_end + controls) / 2.0 - width / 2.0;
        let centered_search = container(ui::drag_region::no_drag(iced::widget::opaque(search(
            id,
            start,
            selected,
            search_width,
        ))))
        .padding(Padding {
            left: (2.0 * shift).max(0.0),
            right: (-2.0 * shift).max(0.0),
            ..Padding::ZERO
        })
        .width(Fill)
        .height(Fill)
        .center_x(Fill)
        .center_y(Fill);
        layers = layers.push(centered_search);
    }

    let scrolled = if start.scrolled > 0.5 { 1.0 } else { 0.0 };
    column![
        container(layers).width(Fill).height(54.0).style(bar::paper),
        container(space().width(Fill).height(1)).style(move |theme| {
            container::Style::default().background(bar::scrolled_edge(theme, scrolled))
        }),
    ]
    .width(Fill)
    .into()
}

fn brand_image<'a>(size: f32) -> Element<'a, Message> {
    static LIGHT: OnceLock<image::Handle> = OnceLock::new();
    static DARK: OnceLock<image::Handle> = OnceLock::new();
    let decode = |bytes: &[u8]| {
        let pixels = ::image::load_from_memory_with_format(bytes, ::image::ImageFormat::Png)
            .expect("bundled Cove toolbar icon")
            .into_rgba8();
        image::Handle::from_rgba(pixels.width(), pixels.height(), pixels.into_raw())
    };
    let light = LIGHT.get_or_init(|| {
        decode(include_bytes!(
            "../../../../../prev/assets/cove-icon-light.png"
        ))
    });
    let dark = DARK.get_or_init(|| {
        decode(include_bytes!(
            "../../../../../prev/assets/cove-icon-dark.png"
        ))
    });
    Element::new(themed_image::ThemedIcon {
        light: light.clone(),
        dark: dark.clone(),
        size,
    })
}

mod themed_image {
    use super::*;
    use iced::advanced::{
        Widget,
        image::{Image, Renderer as _},
        layout, renderer,
        widget::Tree,
    };

    pub(super) struct ThemedIcon {
        pub light: image::Handle,
        pub dark: image::Handle,
        pub size: f32,
    }

    impl Widget<Message, Theme, iced::Renderer> for ThemedIcon {
        fn size(&self) -> Size<iced::Length> {
            Size::new(self.size.into(), self.size.into())
        }

        fn layout(
            &mut self,
            _: &mut Tree,
            _: &iced::Renderer,
            limits: &layout::Limits,
        ) -> layout::Node {
            layout::Node::new(limits.resolve(self.size, self.size, Size::new(self.size, self.size)))
        }

        fn draw(
            &self,
            _: &Tree,
            renderer: &mut iced::Renderer,
            theme: &Theme,
            _: &renderer::Style,
            layout: layout::Layout<'_>,
            _: iced::mouse::Cursor,
            clip: &iced::Rectangle,
        ) {
            let handle = if theme.extended_palette().is_dark {
                &self.dark
            } else {
                &self.light
            };
            renderer.draw_image(Image::new(handle.clone()), layout.bounds(), *clip);
        }
    }
}

fn search<'a>(
    id: window::Id,
    start: &'a Start,
    selected: Option<Target>,
    width: f32,
) -> Element<'a, Message> {
    let typed = !start.query.is_empty();
    let focused = start.search_focused;
    let ringed = focused && start.search_engaged;
    let mut field = text_input(&prev::fl!("app-start-filter"), &start.query)
        .id(start.search.clone())
        .on_input(move |query| Message::StartQuery(id, query))
        .align_x(ui::dir::input_align(&start.query))
        .size(bar::SEARCH_TEXT)
        .padding(0)
        .width(Fill)
        .style(move |theme, status| {
            let mut style = bar::search_input_style(theme, status);
            if !typed {
                style.value = bar::accent(theme);
            }
            style
        });
    if let Some(target) = selected {
        field = field.on_submit(Message::StartOpenSelected(
            id,
            start.query.clone(),
            start.kind,
            target,
        ));
    }
    let field = ui::text_field::watch_focus_and_press(
        field,
        focused,
        move |on| Message::StartSearchFocus(id, on),
        Message::StartSearchEngaged(id),
    );
    let mut contents = row![bar::search_glass(), field]
        .spacing(bar::SEARCH_SPACING)
        .align_y(Center);
    if typed {
        let clear = button(
            container(icon::icon(Icon::Close, 16))
                .center_x(20)
                .center_y(20),
        )
        .padding(0)
        .on_press(Message::StartQuery(id, String::new()))
        .style(|theme, status| chrome_button(theme, status, 5.0, true));
        contents = contents.push(bar::hover(
            bar::shade::eased(clear),
            prev::fl!("app-start-clear-filter"),
        ));
    } else if width >= 200.0
        && let Some(keys) = shortcuts::label(Action::Find)
    {
        contents = contents.push(label(keys, bar::SEARCH_KEYS, Weight::Normal));
    }
    container(contents)
        .width(width)
        .height(bar::SEARCH_HEIGHT)
        .align_y(Center)
        .padding([0.0, bar::SEARCH_PADDING])
        .style(move |theme| {
            let (width, color) = if ringed {
                (2.0, bar::search_focus_ring(theme))
            } else {
                (1.0, bar::search_outline(theme))
            };
            container::Style::default()
                .background(bar::field(theme))
                .color(bar::field_hint(theme))
                .border(edge(bar::SEARCH_RADIUS, width, color))
        })
        .into()
}

fn view_pill(theme: &Theme) -> button::Style {
    let s = ui::Scheme::of(theme);
    button::Style {
        background: Some(s.menu.into()),
        border: edge(6.0, 0.0, Color::TRANSPARENT),
        shadow: shadow(Palette::new(theme).chip_shadow, 1.0, 2.0),
        text_color: s.primary,
        ..Default::default()
    }
}

fn view_switch(id: window::Id, view: StartView) -> Element<'static, Message> {
    let segment = |choice, glyph, title| {
        let selected = choice == view;
        bar::hover(
            bar::shade::eased(
                button(container(icon::icon(glyph, 14)).center_x(28).center_y(24))
                    .padding(0)
                    .on_press(Message::StartView(id, choice))
                    .style(move |theme, status| {
                        if selected {
                            bar::pill::resting(view_pill(theme), true)
                        } else {
                            chrome_button(theme, status, 6.0, false)
                        }
                    }),
            ),
            title,
        )
    };
    container(
        bar::pill::track(
            row![
                segment(
                    StartView::Grid,
                    Icon::GridView,
                    prev::fl!("app-start-view-grid")
                ),
                segment(
                    StartView::List,
                    Icon::ViewList,
                    prev::fl!("app-start-view-list")
                ),
            ]
            .spacing(2)
            .align_y(Center),
            2,
            Some(usize::from(view == StartView::List)),
        )
        .pill(view_pill),
    )
    .center_x(60)
    .center_y(28)
    .style(|theme| {
        container::Style::default()
            .background(bar::tab_well(theme))
            .border(edge(8.0, 1.0, bar::hairline(theme)))
    })
    .into()
}

pub(super) fn pills(
    id: window::Id,
    recent: &[RecentFile],
    kind: Kind,
) -> Element<'static, Message> {
    let kinds = [Kind::Pdf, Kind::Photo, Kind::Markdown, Kind::Other];
    if kinds
        .into_iter()
        .filter(|kind| kind_present(recent, *kind))
        .count()
        < 2
    {
        return space().into();
    }
    let mut pills = row![].spacing(4).align_y(Center);
    for (choice, title) in [
        (Kind::All, prev::fl!("app-start-kind-all")),
        (Kind::Pdf, prev::fl!("app-start-kind-pdfs")),
        (Kind::Photo, prev::fl!("app-start-kind-photos")),
        (Kind::Markdown, prev::fl!("app-start-kind-markdown")),
    ] {
        if !kind_present(recent, choice) {
            continue;
        }
        let active = choice == kind;
        pills = pills.push(bar::shade::eased(
            button(
                container(label(
                    title,
                    13.0,
                    if active {
                        Weight::Semibold
                    } else {
                        Weight::Medium
                    },
                ))
                .center_y(28),
            )
            .padding([0, 12])
            .on_press(Message::StartKind(id, choice))
            .style(move |theme, status| {
                let p = Palette::new(theme);
                if active {
                    button::Style {
                        background: Some(p.card.into()),
                        border: edge(14.0, 1.0, bar::search_outline(theme)),
                        shadow: shadow(p.chip_shadow, 1.0, 2.0),
                        text_color: p.title,
                        ..Default::default()
                    }
                } else {
                    chrome_button(theme, status, 14.0, false)
                }
            }),
        ));
    }
    pills.into()
}

pub(super) fn footer_button(
    label_text: String,
    message: Message,
    accent: bool,
) -> Element<'static, Message> {
    button(container(label(label_text, 12.0, Weight::Medium)).center_y(22))
        .on_press(message)
        .padding([0, 6])
        .style(move |theme, status| {
            let mut style = chrome_button(theme, status, 6.0, false);
            if accent {
                style.text_color = bar::active_ink(theme);
            }
            style
        })
        .into()
}

pub(super) fn bottom_open_bar(
    id: window::Id,
    empty: bool,
    width: f32,
    scrolled: bool,
    several: usize,
    choices: iced::Point,
) -> Element<'static, Message> {
    let cue = prev::fl!("app-start-drop-cue");
    let left: Element<'_, Message> = if empty {
        space().into()
    } else {
        footer_button(prev::fl!("app-start-clear"), Message::StartClear(id), false)
    };
    let right: Element<'_, Message> = if width >= 720.0 {
        label(cue, 12.0, Weight::Normal)
            .style(tint(|p| p.hint))
            .into()
    } else {
        space().into()
    };
    // `footer_button` adds 6 pt horizontal padding inside its hover pill, so
    // inset the left edge by `SIDE - 6` to keep left and right text margins symmetric.
    let sides = container(row![left, space().width(Fill), right].align_y(Center))
        .padding(Padding {
            top: 0.0,
            right: SIDE,
            bottom: 0.0,
            left: if empty { SIDE } else { SIDE - 6.0 },
        })
        .width(Fill)
        .height(Fill)
        .align_y(Center);
    let centered = container(bottom_open_capsule(id, several, choices))
        .width(Fill)
        .height(Fill)
        .center_x(Fill)
        .center_y(Fill);
    let edge_alpha = if scrolled { 1.0 } else { 0.0 };
    column![
        container(space().width(Fill).height(1)).style(move |theme| {
            container::Style::default().background(bar::scrolled_edge(theme, edge_alpha))
        }),
        container(stack![sides, centered])
            .width(Fill)
            .height(72.0)
            .style(bar::canvas),
    ]
    .width(Fill)
    .into()
}
