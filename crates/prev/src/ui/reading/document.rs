//! The reading chrome shared by Markdown, photographs and SVG.

use iced::widget::{
    Row, button, column, container, mouse_area, row, scrollable, space, stack, text,
};
use iced::{Center, Color, Element, Fill, Theme};

use super::{self as bar, BarScale, Glyph};
use crate::ui::Icon;

pub const HEIGHT: f32 = 54.;
#[cfg(target_os = "macos")]
pub const TRAFFIC_LIGHT_ROOM: f32 = crate::title_bar_macos::BUTTONS_END;
#[cfg(not(target_os = "macos"))]
pub const TRAFFIC_LIGHT_ROOM: f32 = 4.;
pub const LEADING: f32 = 44.;
pub const PITCH: f32 = 42.;
pub const END: f32 = 10.;
pub const NAME_GAP: f32 = 16.;
pub const NAME_FIRST: f32 = 100.;
pub const SCALE: BarScale = BarScale::Windowed;

pub(crate) fn bar<'a, M: Clone + 'a>(
    controls: Row<'a, M>,
    drag: Option<M>,
    scrolled: bool,
) -> Element<'a, M> {
    let surface = mouse_area(space().width(Fill).height(Fill));
    let surface = match drag {
        Some(message) => surface.on_press(message),
        None => surface,
    };
    let surface = container(surface)
        .padding(iced::Padding::default().top(5).left(5).right(5))
        .width(Fill)
        .height(Fill);
    let mut bar = stack![surface, controls.push(space().width(END)).align_y(Center)]
        .width(Fill)
        .height(HEIGHT);
    if scrolled {
        let hairline = container(space().width(Fill).height(1.))
            .style(|theme| container::Style::default().background(bar::scrolled_edge(theme, 1.)));
        bar = bar.push(container(hairline).width(Fill).align_bottom(HEIGHT));
    }
    container(bar).style(bar::paper).into()
}

pub fn leading<'a, M: Clone + 'a>(control: Option<Element<'a, M>>) -> Row<'a, M> {
    let row = row![space().width(TRAFFIC_LIGHT_ROOM)];
    let row = if let Some(control) = control {
        row.push(control)
    } else {
        row
    };
    row.push(space().width(8))
}

pub fn tool<'a, M: Clone + 'a>(
    glyph: Glyph,
    label: impl Into<String>,
    message: Option<M>,
    active: bool,
    pitch: f32,
) -> Element<'a, M> {
    bar::glyph_button_with_tail(
        glyph,
        label.into(),
        message,
        active,
        pitch - glyph.width_at(SCALE),
        0.,
        SCALE,
        false,
    )
}

pub fn measure(content: &str, size: f32, font: iced::Font) -> f32 {
    use iced::advanced::graphics::text::Paragraph;
    use iced::advanced::text::{self as layout, Paragraph as _};
    Paragraph::with_text(layout::Text {
        content,
        bounds: iced::Size::INFINITE,
        size: iced::Pixels(size),
        line_height: Default::default(),
        font,
        align_x: Default::default(),
        align_y: iced::alignment::Vertical::Top,
        shaping: layout::Shaping::Advanced,
        wrapping: layout::Wrapping::None,
    })
    .min_width()
}

pub fn heading<'a, M: Clone + 'a>(
    name: &str,
    subtitle: Element<'a, M>,
    width: f32,
    on_press: M,
    active: bool,
) -> Element<'a, M> {
    let font = bar::name_font();
    let name = bar::fit_name(name, |s| measure(s, 15., font).ceil() + 1. <= width);
    let label = text(name)
        .size(15)
        .font(font)
        .wrapping(text::Wrapping::None)
        .style(|t| text::Style {
            color: Some(bar::title(t)),
        });
    let two_lines = button(column![label, subtitle])
        .padding(0)
        .style(|_, _| button::Style::default())
        .on_press(on_press);
    let tile: Element<'a, M> = two_lines.into();
    #[cfg(target_os = "macos")]
    let tile = bar::title_tile(tile, active, SCALE);
    #[cfg(not(target_os = "macos"))]
    let _ = active;
    container(tile).width(width).clip(true).into()
}

pub fn subtitle<'a, M: 'a>(label: String) -> Element<'a, M> {
    text(label)
        .size(12.5)
        .wrapping(text::Wrapping::None)
        .style(|t| text::Style {
            color: Some(bar::paper_hint(t)),
        })
        .into()
}

pub fn menu_hint(theme: &Theme) -> Color {
    bar::tone(theme, 0x7b6d62, 0xa39588)
}

pub fn link(theme: &Theme) -> Color {
    bar::tone(theme, 0x9a4027, 0xf0947a)
}

pub fn selected(theme: &Theme) -> Color {
    bar::tone(theme, 0xf4ddd3, 0x3d2a22)
}

pub fn on_accent(theme: &Theme) -> Color {
    bar::tone(theme, 0xffffff, 0x2a1308)
}

pub fn content_rule(theme: &Theme) -> Color {
    bar::ink(theme).scale_alpha(if theme.extended_palette().is_dark {
        0.20
    } else {
        0.18
    })
}

pub fn field(theme: &Theme) -> container::Style {
    container::Style::default()
        .background(bar::field(theme))
        .border(iced::border::rounded(9))
}

pub fn menu<'a, M: Clone + 'a>(content: iced::widget::Column<'a, M>) -> Element<'a, M> {
    container(scrollable(container(content.width(236)).padding([9, 0])).width(Fill))
        .padding([0, 9])
        .width(super::popover::MORE_WIDTH)
        .style(bar::menu_surface)
        .into()
}

pub fn menu_label<'a, M: 'a>(label: String) -> Element<'a, M> {
    container(text(label).size(10).style(|t| text::Style {
        color: Some(menu_hint(t)),
    }))
    .padding(iced::Padding::default().left(2).bottom(2))
    .into()
}

pub fn menu_row<'a, M: Clone + 'a>(
    icon: Icon,
    label: impl Into<String>,
    hint: &str,
    message: Option<M>,
) -> Element<'a, M> {
    button(
        row![
            crate::ui::icon(icon, 15.),
            text(label.into()).size(12),
            space().width(Fill),
            text(hint.to_owned()).size(10.5).style(|t| text::Style {
                color: Some(menu_hint(t))
            }),
        ]
        .spacing(7)
        .align_y(Center),
    )
    .height(26)
    .width(Fill)
    .padding([0, 7])
    .on_press_maybe(message)
    .style(|t, status| bar::menu_row_style(t, status, false))
    .into()
}

pub fn divider<'a, M: 'a>() -> Element<'a, M> {
    container(
        container(space().width(Fill).height(1))
            .style(|t| container::Style::default().background(content_rule(t))),
    )
    .padding([3, 0])
    .into()
}

pub fn segment<'a, M: Clone + 'a>(
    content: impl Into<Element<'a, M>>,
    chosen: bool,
    message: M,
) -> Element<'a, M> {
    button(container(content).center_x(Fill))
        .padding([5, 1])
        .on_press(message)
        .style(move |t, status| bar::segment_style(t, status, chosen))
        .into()
}

pub fn commit_on_outside<'a, M: Clone + 'a>(
    input: Element<'a, M>,
    commit: M,
    cancel: M,
) -> Element<'a, M> {
    use iced::keyboard::{self, Key, key::Named};
    use iced::{Event, mouse};
    Element::new(
        crate::ui::bound::Bound::new((), input).observe(move |event, cursor, bounds| match event {
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(Named::Escape),
                ..
            }) => Some((cancel.clone(), true)),
            Event::Mouse(mouse::Event::ButtonPressed(_)) if !cursor.is_over(bounds) => {
                Some((commit.clone(), false))
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(Named::Tab),
                ..
            })
            | Event::Window(iced::window::Event::Unfocused) => Some((commit.clone(), false)),
            _ => None,
        }),
    )
}

/// Open a menu at the click's window coordinates, independently of the
/// image or text's scroll offset. Children may refine its contents.
pub fn with_context<'a, M: Clone + 'a>(
    content: Element<'a, M>,
    point: Option<iced::Point>,
    menu: impl FnOnce() -> Element<'a, M>,
    context: impl Fn(Option<iced::Point>) -> M + 'a,
) -> Element<'a, M> {
    use iced::{Event, Point, mouse};
    let dismiss = context(None);
    let anchor = Element::new(crate::ui::bound::Bound::new((), content).observe(
        move |event, cursor, bounds| {
            if matches!(
                event,
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right))
            ) {
                cursor
                    .position_over(bounds)
                    .map(|at| (context(Some(at)), false))
            } else {
                None
            }
        },
    ));
    super::popover::anchored_popover(
        anchor,
        point.map(|_| menu()),
        super::popover::Placement::Context(point.unwrap_or(Point::ORIGIN)),
        true,
        dismiss,
    )
}

pub fn sheet<'a, M: Clone + 'a>(
    title: String,
    content: Element<'a, M>,
    width: f32,
    close: M,
    resize: impl Fn(crate::ui::resize::Drag) -> M + 'a,
) -> Element<'a, M> {
    let close = bar::hover(
        button(crate::ui::icon(Icon::Close, 16))
            .padding(5)
            .on_press(close)
            .style(|t, status| bar::menu_row_style(t, status, false)),
        crate::fl!("menu-close"),
    );
    let header = row![
        text(title).size(15).font(bar::name_font()),
        space().width(Fill),
        close,
    ]
    .align_y(Center)
    .padding([8, 12]);
    let content = scrollable(container(content).padding([4, 12])).height(Fill);
    crate::ui::resize::on_left_edge(
        container(column![header, content])
            .width(width)
            .height(Fill)
            .style(|t| {
                container::Style::default()
                    .background(bar::menu_fill(t))
                    .color(bar::ink(t))
            }),
        resize,
    )
}

pub fn fact<'a, M: 'a>(label: String, value: String) -> Element<'a, M> {
    row![
        text(label).size(11).width(104).style(|t| text::Style {
            color: Some(menu_hint(t))
        }),
        text(value).size(12).wrapping(text::Wrapping::WordOrGlyph),
    ]
    .spacing(8)
    .into()
}

pub fn grouped_number(value: impl ToString) -> String {
    let digits = value.to_string();
    let mut grouped = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}
