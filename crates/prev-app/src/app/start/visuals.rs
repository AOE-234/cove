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
    pub fn new(theme: &Theme) -> Self {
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

mod grid;
mod list;
mod still_life;
mod toolbar;
#[cfg(feature = "public-updates")]
mod update_button;

use grid::cover_tile;
pub(super) use grid::grid_name_fits;
use list::list_row;
use still_life::{cover_object, welcome};
use toolbar::{bottom_open_bar, footer_button, pills, toolbar};

pub fn page<'a>(
    id: window::Id,
    recent: &'a [RecentFile],
    pictures: Pictures<'a>,
    start: &'a Start,
    view: StartView,
    (title_bar, fullscreen): (f32, bool),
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
            fullscreen,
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
                let picking = start.picking();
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
                        // The selection circle shows on the card
                        // under the pointer, and on every card while files
                        // are picked, when a plain click picks too.
                        let pick = Message::StartPick(id, file.path.clone(), super::Pick::Circle);
                        let circle = (picking || start.hovered.as_deref() == Some(&file.path))
                            .then(|| Circle {
                                picked: picking && start.picked.contains(&file.path),
                                pick: pick.clone(),
                            });
                        let click = if picking {
                            pick
                        } else {
                            target.clone().open(id)
                        };
                        let tile = match view {
                            StartView::Grid => cover_tile(
                                file,
                                pictures.of(file),
                                layout,
                                (chosen, returns),
                                (hover, pressed),
                                circle,
                                click,
                            ),
                            StartView::List => list_row(
                                file,
                                pictures.of(file),
                                layout.width,
                                (chosen, returns),
                                circle,
                                click,
                            ),
                        };
                        recent_target(
                            id,
                            file,
                            target,
                            tile,
                            modifiers,
                            view == StartView::Grid,
                            cursor,
                        )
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
                let rows = ui::bound::Bound::new(start.drag_generation, rows);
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
            // A click on empty space lets go of the files picked.
            mouse_area(
                column![
                    space().height(18),
                    container(heading).padding([0.0, SIDE]),
                    space().height(12),
                    content,
                    space().height(12)
                ]
                .height(Fill),
            )
            .on_press(Message::StartLetGo(id))
            .into()
        };
        let _ = title_bar;
        container(
            column![
                top,
                body,
                bottom_open_bar(
                    id,
                    recent.is_empty(),
                    size.width,
                    start.scrolled > 0.5,
                    start.picked_shown(recent).len(),
                    toolbar::choices_at(size),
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

/// A recent file's selection circle.
#[derive(Clone)]
struct Circle {
    picked: bool,
    pick: Message,
}

/// The selection circle, `size` points across: a quiet outline, or the
/// accent with a check mark once picked. A click on it picks the file
/// without opening it.
fn selection_circle<'a>(circle: Circle, size: f32) -> Element<'a, Message> {
    let picked = circle.picked;
    let mark: Element<'a, Message> = if picked {
        icon::icon(Icon::Check, (size * 0.66).round())
            .style(|theme| text::Style {
                color: Some(bar::accent_badge(theme).1),
            })
            .into()
    } else {
        space().into()
    };
    button(container(mark).center(size))
        .width(size)
        .height(size)
        .padding(0)
        .on_press(circle.pick)
        .style(move |theme, status| {
            let p = Palette::new(theme);
            let over = matches!(status, button::Status::Hovered | button::Status::Pressed);
            let (fill, border) = if picked {
                let accent = bar::accent_badge(theme).0;
                (accent, edge(size / 2.0, 1.5, accent))
            } else {
                let ring = p.ink.scale_alpha(if over { 0.85 } else { 0.55 });
                (p.card.scale_alpha(0.92), edge(size / 2.0, 1.5, ring))
            };
            button::Style {
                background: Some(fill.into()),
                border,
                shadow: shadow(p.chip_shadow, 1.0, 3.0),
                ..Default::default()
            }
        })
        .into()
}

fn recent_target<'a>(
    id: window::Id,
    file: &RecentFile,
    target: Target,
    tile: Element<'a, Message>,
    modifiers: keyboard::Modifiers,
    grid: bool,
    current: bool,
) -> Element<'a, Message> {
    // Cards and list rows alike: the ring follows the pointer.
    let tile: Element<'_, Message> = mouse_area(tile)
        .on_enter(Message::StartHover(id, file.path.clone(), true))
        .on_exit(Message::StartHover(id, file.path.clone(), false))
        .into();
    let tile = stack![
        tile,
        canvas(RecentPress {
            id,
            target: target.clone(),
            modifiers,
            grid,
            current,
        })
        .width(Fill)
        .height(Fill)
    ];
    let tile = ui::bound::Bound::new(target, tile);
    // Every recent file shows where it lives on hover.
    if ui::component::tooltips_suppressed() {
        return tile.into();
    }
    let (location, missing) = bar::open_menu::recent_detail(&file.path);
    bar::recent_reveal(
        tile,
        file.name(),
        location,
        missing,
        bar::FilePlacement::Below,
    )
}

struct RecentPress {
    id: window::Id,
    target: Target,
    /// The modifier keys the app saw last, until this canvas sees them
    /// change itself.
    modifiers: keyboard::Modifiers,
    grid: bool,
    /// Whether this file is the one Return opens now: a pointer moving
    /// over it need not say so again.
    current: bool,
}

#[derive(Default)]
struct PressState {
    modifiers: Option<keyboard::Modifiers>,
    down: Option<iced::Point>,
    dragged: bool,
}

impl canvas::Program<Message> for RecentPress {
    type State = PressState;

    fn update(
        &self,
        held: &mut Self::State,
        event: &Event,
        bounds: iced::Rectangle,
        cursor: iced::mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        use iced::mouse::{Button, Event as Mouse};
        if let Event::Keyboard(keyboard::Event::ModifiersChanged(new)) = event {
            held.modifiers = Some(*new);
        }
        match event {
            Event::Mouse(Mouse::ButtonReleased(Button::Left)) => {
                held.down = None;
                return std::mem::take(&mut held.dragged).then(canvas::Action::capture);
            }
            Event::Window(window::Event::Unfocused) | Event::Mouse(Mouse::ButtonPressed(_)) => {
                held.down = None;
                held.dragged = false;
            }
            Event::Mouse(Mouse::CursorMoved { position })
                if held.down.is_some_and(|at| at.distance(*position) >= 5.) =>
            {
                held.down = None;
                if bar::left_mouse_button_down() {
                    held.dragged = true;
                    let data = prev::drag::file_data(&self.target.path);
                    return Some(
                        canvas::Action::publish(Message::StartDrag(self.id, data)).and_capture(),
                    );
                }
            }
            _ => {}
        }
        // The ring follows the pointer itself. Only a real move
        // reaches here as `CursorMoved`; a list scrolled or filtered under a
        // resting pointer sends none, so the keys keep the ring.
        if let Event::Mouse(Mouse::CursorMoved { .. }) = event {
            return (!self.current && cursor.is_over(bounds)).then(|| {
                canvas::Action::publish(Message::StartPointed(self.id, self.target.path.clone()))
            });
        }
        let Event::Mouse(Mouse::ButtonPressed(button)) = event else {
            return None;
        };
        if !cursor.is_over(bounds) {
            return None;
        }
        let modifiers = held.modifiers.unwrap_or(self.modifiers);
        if *button == Button::Right || (*button == Button::Left && modifiers.control()) {
            let at = cursor.position()?;
            return Some(
                canvas::Action::publish(Message::StartContext(self.id, self.target.clone(), at))
                    .and_capture(),
            );
        }
        // ⌘-click and ⇧-click pick files instead of opening one.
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
        if *button == Button::Left {
            held.down = cursor.position();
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

/// The outline of a picked or chosen row in the List view, which
/// the outline and the search results share.
pub fn picked_outline(theme: &Theme) -> Color {
    let scheme = ui::Scheme::of(theme);
    ui::style::picked_outline(&scheme, scheme.surface)
}

/// `top` laid over the opaque `under`.
#[cfg(headless)]
pub fn over(top: Color, under: Color) -> Color {
    Color {
        r: top.r * top.a + under.r * (1.0 - top.a),
        g: top.g * top.a + under.g * (1.0 - top.a),
        b: top.b * top.a + under.b * (1.0 - top.a),
        a: 1.0,
    }
}

const DROP_PADDING: Padding = Padding {
    top: 36.0,
    left: 10.0,
    right: 10.0,
    bottom: 10.0,
};

pub fn inside_drop_ring(size: Size, at: iced::Point) -> bool {
    iced::Rectangle::new(iced::Point::ORIGIN, size)
        .shrink(DROP_PADDING)
        .contains(at)
}

pub fn drop_ring(opaque: bool) -> Element<'static, Message> {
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
