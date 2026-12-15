use std::sync::OnceLock;

use iced::font::Weight;
use iced::gradient::Linear;
use iced::widget::canvas;
use iced::widget::{button, image, mouse_area, responsive, sensor, text_input};
use iced::{Background, Border, Padding, Radians, Shadow, Vector, border};
use prev::column;
use prev::ui::reading as bar;
use ui::font::TEXT;

use super::*;

const RING_INSET: f32 = 5.0;
/// Room beside the recent files for their scroll bar: its 6-point width,
/// 2-point margins on each side and 2 points to spare.
const BAR_ROOM: f32 = 12.0;

#[derive(Clone, Copy)]
struct Palette {
    dark: bool,
    card: Color,
    hint: Color,
    ink: Color,
    title: Color,
    accent: Color,
    stage_edge: Color,
    doc_edge: Color,
    chip_shadow: Color,
    doc_near: Color,
    doc_far: Color,
}

impl Palette {
    fn new(theme: &Theme) -> Self {
        let dark = theme.extended_palette().is_dark;
        Self {
            dark,
            card: bar::menu_fill(theme),
            hint: bar::paper_hint(theme),
            ink: bar::ink(theme),
            title: bar::title(theme),
            accent: bar::accent(theme),
            stage_edge: bar::hairline(theme),
            doc_edge: if dark {
                Color::BLACK.scale_alpha(0.35)
            } else {
                Color::BLACK.scale_alpha(0.10)
            },
            chip_shadow: if dark {
                Color::BLACK.scale_alpha(0.30)
            } else {
                Color::BLACK.scale_alpha(0.08)
            },
            doc_near: if dark {
                Color::BLACK.scale_alpha(0.30)
            } else {
                Color::BLACK.scale_alpha(0.10)
            },
            doc_far: if dark {
                Color::BLACK.scale_alpha(0.42)
            } else {
                Color::BLACK.scale_alpha(0.12)
            },
        }
    }

    fn stage(self, theme: &Theme, hover: bool) -> Background {
        let s = ui::Scheme::of(theme);
        if hover {
            s.hover.into()
        } else {
            s.surface_container_highest.into()
        }
    }

    fn lift(self) -> Color {
        if self.dark {
            Color::BLACK.scale_alpha(0.32)
        } else {
            Color::BLACK.scale_alpha(0.11)
        }
    }
}

fn rgb(color: u32) -> Color {
    Color::from_rgb8((color >> 16) as u8, (color >> 8) as u8, color as u8)
}

fn gradient(top: Color, bottom: Color) -> Background {
    Linear::new(Radians(0.0))
        .add_stop(0.0, top)
        .add_stop(1.0, bottom)
        .into()
}

fn edge(radius: impl Into<border::Radius>, width: f32, color: Color) -> Border {
    Border {
        radius: radius.into(),
        width,
        color,
    }
}

fn shadow(color: Color, y: f32, blur_radius: f32) -> Shadow {
    Shadow {
        color,
        offset: Vector::new(0.0, y),
        blur_radius,
    }
}

fn box_style(fill: impl Into<Background>, border: Border, shadow: Shadow) -> container::Style {
    container::Style::default()
        .background(fill)
        .border(border)
        .shadow(shadow)
}

/// A recent file's name is fitted and drawn at the 14 pt title style in
/// both Grid and List, so it keeps its size when the view changes.
pub(crate) const NAME_SIZE: f32 = 14.0;
/// The grid's two-line name: line height in points.
pub(crate) const GRID_NAME_LINE: f32 = 17.0;
/// Space between a Grid card's name and its date and folder line.
pub(crate) const GRID_CAPTION_GAP: f32 = 6.0;
/// The date and folder line under it, with room for its descenders.
const GRID_FOLDER_LINE: f32 = 16.0;
/// Space between a Grid card's picture and its name.
const GRID_NAME_GAP: f32 = 5.0;
/// Everything under a Grid card's picture: the gap to a name of two lines,
/// the name, and the date and folder line. The button that holds a card is
/// RING_INSET taller than the card, and the picture keeps that much free on
/// both sides for the ring, so the card itself needs one more.
pub(crate) const GRID_CAPTION: f32 =
    RING_INSET + GRID_NAME_GAP + 2.0 * GRID_NAME_LINE + GRID_CAPTION_GAP + GRID_FOLDER_LINE;

fn label<'a>(
    s: impl Into<String>,
    size: f32,
    weight: Weight,
) -> text::Text<'a, Theme, iced::Renderer> {
    text(s.into())
        .size(size)
        .font(iced::Font { weight, ..TEXT })
}

fn tint(get: fn(Palette) -> Color) -> impl Fn(&Theme) -> text::Style {
    move |theme| text::Style {
        color: Some(get(Palette::new(theme))),
    }
}

fn action_tip(action: Action) -> String {
    let name = action_name(action);
    shortcuts::label(action).map_or_else(|| name.clone(), |key| format!("{name}  {key}"))
}

fn chrome_button(theme: &Theme, status: button::Status, radius: f32, clear: bool) -> button::Style {
    let s = ui::Scheme::of(theme);
    let color = if clear { s.hint } else { s.on_surface_variant };
    let (hover, pressed) = if clear {
        let shade = s.on_surface_variant.scale_alpha(0.10);
        (shade, shade)
    } else {
        (s.hover, s.pressed)
    };
    button::Style {
        text_color: color,
        background: bar::shade::fill(status, hover, pressed).map(Into::into),
        border: border::rounded(radius),
        ..Default::default()
    }
}

fn bottom_open_capsule(id: window::Id) -> Element<'static, Message> {
    let height = 40.0;
    let control = button(
        container(
            row![
                icon::icon(Icon::FolderOpen, 17.0),
                label(prev::fl!("app-start-open"), 15.0, Weight::Semibold),
            ]
            .spacing(8.0)
            .align_y(Center),
        )
        .center_x(Fill)
        .center_y(height),
    )
    .width(iced::Length::Fixed(164.0))
    .height(height)
    .padding(Padding {
        left: 16.0,
        right: 20.0,
        ..Padding::ZERO
    })
    .on_press(Message::Perform(id, Action::Open))
    .style(move |theme, status| {
        let s = ui::Scheme::of(theme);
        let fill = bar::cta_fill(theme, status);
        button::Style {
            background: Some(fill.into()),
            text_color: bar::cta_ink(theme),
            border: border::rounded(height / 2.0),
            shadow: shadow(
                Color::BLACK.scale_alpha(if s.dark { 0.30 } else { 0.16 }),
                1.0,
                2.0,
            ),
            ..Default::default()
        }
    });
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
    bar::hover(wrapped, action_tip(Action::Open))
}

fn toolbar<'a>(
    id: window::Id,
    start: &'a Start,
    selected: Option<Target>,
    show_recents: bool,
    view: StartView,
    width: f32,
) -> Element<'a, Message> {
    let left_pad = if cfg!(target_os = "macos") {
        90.0
    } else {
        SIDE
    };
    let brand = row![
        brand_image(20.0),
        label("Cove", 15.0, Weight::Semibold).style(tint(|p| p.title)),
    ]
    .spacing(7)
    .align_y(Center);
    let settings = bar::hover(
        bar::shade::eased(button(
            container(icon::icon(Icon::Settings, 16))
                .center_x(30)
                .center_y(30),
        )
        .padding(0)
        .on_press(Message::Perform(id, Action::Settings))
        .style(|theme, status| chrome_button(theme, status, 8.0, false))),
        action_tip(Action::Settings),
    );
    let mut right = row![].align_y(Center).spacing(8);
    if show_recents {
        right = right.push(view_switch(id, view));
    }
    right = right.push(settings);

    let drag_layer: Element<'a, Message> = {
        #[cfg(target_os = "macos")]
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
        #[cfg(not(target_os = "macos"))]
        {
            space().width(Fill).height(Fill).into()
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
        // Wish #145 (the reader: "please make sure all versions and everything is
        // equally spaced"): Search sits centred between the Cove mark's ink
        // and the view switch's edge, so the space before it equals the
        // space after it.
        let mark_end = left_pad
            + 20.0
            + 7.0
            + bar::text_ink("Cove", 15.0, bar::name_font()).map_or(36.0, |(_, right)| right);
        let controls = width - 10.0 - 30.0 - 8.0 - 60.0;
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
    let light = LIGHT.get_or_init(|| decode(include_bytes!("../../../assets/cove-icon-light.png")));
    let dark = DARK.get_or_init(|| decode(include_bytes!("../../../assets/cove-icon-dark.png")));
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
        contents = contents.push(bar::hover(bar::shade::eased(clear), prev::fl!("app-start-clear-filter")));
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
            bar::shade::eased(button(container(icon::icon(glyph, 14)).center_x(28).center_y(24))
                .padding(0)
                .on_press(Message::StartView(id, choice))
                .style(move |theme, status| {
                    if selected {
                        bar::pill::resting(view_pill(theme), true)
                    } else {
                        chrome_button(theme, status, 6.0, false)
                    }
                })),
            title,
        )
    };
    container(bar::pill::track(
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
    .pill(view_pill))
    .center_x(60)
    .center_y(28)
    .style(|theme| {
        container::Style::default()
            .background(bar::tab_well(theme))
            .border(edge(8.0, 1.0, bar::hairline(theme)))
    })
    .into()
}

fn pills(id: window::Id, recent: &[RecentFile], kind: Kind) -> Element<'static, Message> {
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

pub(super) fn page<'a>(
    id: window::Id,
    recent: &'a [RecentFile],
    pictures: Pictures<'a>,
    start: &'a Start,
    view: StartView,
    title_bar: f32,
    modifiers: keyboard::Modifiers,
) -> Element<'a, Message> {
    responsive(move |size| {
        let files: Vec<_> = found(recent, &start.query, start.kind).collect();
        let selected = start.selection(&files);
        let top = toolbar(
            id,
            start,
            selected.map(|file| Target::new(file, pictures.of(file))),
            !recent.is_empty(),
            view,
            size.width,
        );
        let body = if recent.is_empty() {
            welcome(id, start.cleared_here, size.height + title_bar, size.width)
        } else {
            let heading = row![
                label(prev::fl!("app-start-heading"), 28.0, Weight::Semibold)
                    .style(tint(|p| p.title)),
                space().width(Fill),
                pills(id, recent, start.kind),
            ]
            .height(40)
            .align_y(Center);
            let content = if files.is_empty() {
                no_matches(id, &start.query)
            } else {
                let selected = selected.map(|f| f.path.as_path());
                let layout = Layout::new(view, size.width);
                let mut rows = column![].spacing(if view == StartView::Grid {
                    layout.gap - RING_INSET
                } else {
                    layout.gap
                });
                for group in files.chunks(layout.columns) {
                    let tiles = group.iter().map(|file| {
                        let target = Target::new(file, pictures.of(file));
                        let pressed = start.pressed.as_deref() == Some(&file.path);
                        let hover = !pressed && start.hovered.as_deref() == Some(&file.path);
                        // The files picked show the selection ring; with
                        // none picked, the file Return opens does. The
                        // Return key shows while one file is chosen.
                        let cursor = selected == Some(&file.path);
                        let chosen = if start.picked.is_empty() {
                            cursor
                        } else {
                            start.picked.contains(&file.path)
                        };
                        let returns = chosen && cursor && start.picked.len() <= 1;
                        let tile = match view {
                            StartView::Grid => cover_tile(
                                file,
                                pictures.of(file),
                                layout,
                                (chosen, returns),
                                hover,
                                pressed,
                                target.clone().open(id),
                            ),
                            StartView::List => list_row(
                                file,
                                pictures.of(file),
                                layout.width,
                                (chosen, returns),
                                target.clone().open(id),
                            ),
                        };
                        recent_target(id, file, target, tile, modifiers, view == StartView::Grid, cursor)
                    });
                    rows = rows.push(row(tiles).spacing(24.0 - 2.0 * RING_INSET));
                }
                let inset = if view == StartView::Grid {
                    0.0
                } else {
                    RING_INSET
                };
                let grid_top = if view == StartView::Grid {
                    SCROLL_TOP - RING_INSET
                } else {
                    SCROLL_TOP
                };
                let grid_bottom = if view == StartView::Grid {
                    SCROLL_BOTTOM - RING_INSET
                } else {
                    SCROLL_BOTTOM
                };
                // The scroll bar floats over the content's right edge, so the
                // content keeps `BAR_ROOM` clear there, taken from the side
                // margin: the cards stay where they were and the bar sits
                // beside the right column instead of over it.
                let scroll = component::scroll(container(rows).width(Fill).padding(Padding {
                    top: grid_top,
                    bottom: grid_bottom,
                    left: inset,
                    right: inset + BAR_ROOM,
                }))
                .id(start.scroll.clone())
                .width(Fill)
                .height(Fill)
                .on_scroll(move |v| Message::StartScrolled(id, v.absolute_offset().y));
                container(
                    sensor(scroll).on_resize(move |size| Message::StartViewport(id, size.height)),
                )
                .padding(Padding {
                    top: 0.0,
                    bottom: 0.0,
                    left: SIDE - RING_INSET,
                    right: SIDE - RING_INSET - BAR_ROOM,
                })
                .into()
            };
            column![
                space().height(18),
                container(heading).padding([0.0, SIDE]),
                space().height(12),
                content,
                space().height(12)
            ]
            .height(Fill)
            .into()
        };
        let rows = rows_of(id, start, size.width, view);
        let stale = pictures.on
            && shown_files(recent, &rows)
                .iter()
                .any(|f| pictures.previews.tile_revealed(&f.path));
        let _ = title_bar;
        container(
            column![
                top,
                body,
                bottom_open_bar(
                    id,
                    recent.is_empty(),
                    stale,
                    size.width,
                    start.scrolled > 0.5
                ),
            ]
            .width(Fill)
            .height(Fill),
        )
        .style(bar::canvas)
        .into()
    })
    .into()
}

fn no_matches<'a>(id: window::Id, query: &str) -> Element<'a, Message> {
    let title = if query.is_empty() {
        prev::fl!("app-start-cleared")
    } else {
        prev::fl!("app-start-no-match", query = query.to_owned())
    };
    container(
        column![
            icon::icon(Icon::Search, 30).style(tint(|p| p.hint)),
            space().height(10),
            label(title, 15.0, Weight::Medium).style(tint(|p| p.ink)),
            space().height(8),
            footer_button(
                prev::fl!("app-start-clear-filter"),
                Message::StartClearFilter(id),
                true,
            ),
        ]
        .align_x(Center),
    )
    .center(Fill)
    .into()
}

fn footer_button(label_text: String, message: Message, accent: bool) -> Element<'static, Message> {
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

fn bottom_open_bar(
    id: window::Id,
    empty: bool,
    stale: bool,
    width: f32,
    scrolled: bool,
) -> Element<'static, Message> {
    let cue = if stale {
        prev::fl!("app-preview-stale")
    } else {
        prev::fl!("app-start-drop-cue")
    };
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
    let centered = container(bottom_open_capsule(id))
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

fn keycap<'a>(value: String, selected: bool) -> Element<'a, Message> {
    let width = if selected {
        24.0
    } else {
        (value.chars().count() as f32 * 8.0 + 12.0).max(26.0)
    };
    container(label(
        value,
        if selected { 13.0 } else { 11.5 },
        Weight::Medium,
    ))
    .center_x(width)
    .center_y(if selected { 22.0 } else { 20.0 })
    .style(move |theme| {
        let p = Palette::new(theme);
        let selink = bar::active_ink(theme);
        box_style(
            p.card,
            if selected {
                edge(6.0, 1.0, selink.scale_alpha(0.35))
            } else {
                edge(5.0, 1.0, bar::search_outline(theme))
            },
            if selected {
                Shadow::default()
            } else {
                shadow(
                    Color::BLACK.scale_alpha(if p.dark { 0.45 } else { 0.12 }),
                    1.0,
                    0.0,
                )
            },
        )
        .color(if selected { selink } else { p.ink })
    })
    .into()
}

fn recent_target<'a>(
    id: window::Id,
    file: &RecentFile,
    target: Target,
    (tile, hidden): (Element<'a, Message>, bool),
    modifiers: keyboard::Modifiers,
    grid: bool,
    current: bool,
) -> Element<'a, Message> {
    let bound: Element<'_, Message> = ui::bound::Bound::new(target.clone(), tile).into();
    // Cards and list rows alike: the ring follows the pointer (wish 277).
    let tile: Element<'_, Message> = mouse_area(bound)
        .on_enter(Message::StartHover(id, file.path.clone(), true))
        .on_exit(Message::StartHover(id, file.path.clone(), false))
        .into();
    let tile = stack![
        tile,
        canvas(RecentPress {
            id,
            target,
            modifiers,
            grid,
            current,
        })
        .width(Fill)
        .height(Fill)
    ];
    if hidden && !ui::component::tooltips_suppressed() {
        bar::file_reveal(
            tile,
            file.name(),
            Some(file.folder()),
            bar::FilePlacement::Below,
        )
    } else {
        tile.into()
    }
}

struct RecentPress {
    id: window::Id,
    target: Target,
    /// The modifier keys the app saw last, until this canvas sees them
    /// change itself.
    modifiers: keyboard::Modifiers,
    grid: bool,
    /// Whether this file is the one Return opens now: a pointer moving
    /// over it need not say so again (wish 277).
    current: bool,
}

impl canvas::Program<Message> for RecentPress {
    type State = Option<keyboard::Modifiers>;

    fn update(
        &self,
        held: &mut Self::State,
        event: &Event,
        bounds: iced::Rectangle,
        cursor: iced::mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        use iced::mouse::{Button, Event as Mouse};
        if let Event::Keyboard(keyboard::Event::ModifiersChanged(new)) = event {
            *held = Some(*new);
        }
        // Wish 277: the ring follows the pointer itself. Only a real move
        // reaches here as `CursorMoved`; a list scrolled or filtered under a
        // resting pointer sends none, so the keys keep the ring.
        if let Event::Mouse(Mouse::CursorMoved { .. }) = event {
            return (!self.current && cursor.is_over(bounds)).then(|| {
                canvas::Action::publish(Message::StartPointed(
                    self.id,
                    self.target.path.clone(),
                ))
            });
        }
        let Event::Mouse(Mouse::ButtonPressed(button)) = event else {
            return None;
        };
        if !cursor.is_over(bounds) {
            return None;
        }
        let modifiers = held.unwrap_or(self.modifiers);
        #[cfg(target_os = "macos")]
        if *button == Button::Right || (*button == Button::Left && modifiers.control()) {
            let at = cursor.position()?;
            return Some(
                canvas::Action::publish(Message::StartContext(self.id, self.target.clone(), at))
                    .and_capture(),
            );
        }
        // ⌘-click and ⇧-click pick files instead of opening one (wish 173).
        if *button == Button::Left && (modifiers.command() || modifiers.shift()) {
            let how = if modifiers.command() {
                super::Pick::Toggle
            } else {
                super::Pick::Extend
            };
            return Some(
                canvas::Action::publish(Message::StartPick(self.id, self.target.path.clone(), how))
                    .and_capture(),
            );
        }
        (self.grid && *button == Button::Left).then(|| {
            canvas::Action::publish(Message::StartPress(self.id, self.target.path.clone()))
        })
    }

    fn draw(
        &self,
        _: &Self::State,
        _: &iced::Renderer,
        _: &Theme,
        _: iced::Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        Vec::new()
    }
}

/// Measure the actual two-line caption on a cache miss. Three words can
/// need three lines even when their total width suggests two.
pub(super) fn grid_name_fits(content: &str, width: f32) -> bool {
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

fn cover_tile<'a>(
    file: &RecentFile,
    picture: Option<(&preview::Key, &preview::Picture)>,
    layout: Layout,
    (selected, returns): (bool, bool),
    hover: bool,
    pressed: bool,
    open: Message,
) -> (Element<'a, Message>, bool) {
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
    let (name, hidden_name) = fitted(
        file.name(),
        (width - 4.0).max(0.),
        Type::TitleSmall,
        Cut::Grid,
    );
    let date = file.date();
    let date_width = ui::font::measure(&date, Type::BodySmall);
    let (folder, hidden_folder) = fitted(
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
    let tile = button(content)
        .width(width + 2.0 * RING_INSET)
        .height(layout.height + RING_INSET)
        .padding(0)
        .on_press(open)
        .style(|theme, _| button::Style {
            text_color: bar::title(theme),
            ..Default::default()
        })
        .into();
    (tile, hidden_name || hidden_folder)
}

fn list_row<'a>(
    file: &RecentFile,
    picture: Option<(&preview::Key, &preview::Picture)>,
    width: f32,
    (selected, returns): (bool, bool),
    open: Message,
) -> (Element<'a, Message>, bool) {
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
    let available = (width - 194.0).max(0.0);
    let (name, hidden_name) = fitted(file.name(), available, Type::TitleSmall, Cut::Middle);
    let kind_text = kind.name_of(&file.path);
    let (folder, hidden_folder) = fitted(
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
        .style(tint(if selected { |p: Palette| p.ink } else { |p: Palette| p.hint }));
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
    let tile = button(content)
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
        .into();
    (tile, hidden_name || hidden_folder)
}

/// The outline of a picked or chosen row in the List view (wish 177), which
/// the outline and the search results share (wish 272).
pub(super) fn picked_outline(theme: &Theme) -> Color {
    let scheme = ui::Scheme::of(theme);
    ui::style::picked_outline(&scheme, scheme.surface)
}

/// `top` laid over the opaque `under`.
#[cfg(test)]
pub(super) fn over(top: Color, under: Color) -> Color {
    Color {
        r: top.r * top.a + under.r * (1.0 - top.a),
        g: top.g * top.a + under.g * (1.0 - top.a),
        b: top.b * top.a + under.b * (1.0 - top.a),
        a: 1.0,
    }
}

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

fn cover_object<'a>(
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

fn welcome<'a>(id: window::Id, cleared: bool, height: f32, width: f32) -> Element<'a, Message> {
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

const DROP_PADDING: Padding = Padding {
    top: 36.0,
    left: 10.0,
    right: 10.0,
    bottom: 10.0,
};

pub(in crate::app) fn inside_drop_ring(size: Size, at: iced::Point) -> bool {
    iced::Rectangle::new(iced::Point::ORIGIN, size)
        .shrink(DROP_PADDING)
        .contains(at)
}

pub(in crate::app) fn drop_ring(opaque: bool) -> Element<'static, Message> {
    let disc = container(icon::filled(Icon::FileOpen, 30).style(tint(|p| p.accent)))
        .center_x(60)
        .center_y(60)
        .style(|theme| {
            container::Style::default()
                .background(bar::accent(theme).scale_alpha(0.18))
                .border(border::rounded(30))
        });
    let ring = container(
        column![
            disc,
            space().height(14),
            label(prev::fl!("app-start-drop-here"), 18.0, Weight::Semibold)
                .style(tint(|p| p.title)),
            space().height(4),
            label(prev::fl!("app-start-drop-kinds"), 13.0, Weight::Normal).style(tint(|p| p.ink)),
        ]
        .align_x(Center),
    )
    .center(Fill)
    .style(move |theme| {
        let p = Palette::new(theme);
        let paper = bar::tone(theme, 0xf2f3f5, 0x1a1b1d);
        let fill = Color::from_rgba(
            paper.r * 0.93 + p.accent.r * 0.07,
            paper.g * 0.93 + p.accent.g * 0.07,
            paper.b * 0.93 + p.accent.b * 0.07,
            if opaque { 1.0 } else { 0.9 },
        );
        container::Style::default()
            .background(fill)
            .border(edge(16.0, 2.0, p.accent))
    });
    container(iced::widget::opaque(ring))
        .width(Fill)
        .height(Fill)
        .padding(DROP_PADDING)
        .into()
}
