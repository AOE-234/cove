//! M3 components built from iced widgets and this crate's buttons.

use std::time::Duration;

use crate::dir::row;
use crate::{column, row};
use iced::widget::{Space, container, opaque, rule, space, stack, text, text_input, tooltip};
use iced::{Center, Element, Fill, Length, Padding, Theme};

use super::button::{self, Button, Kind, Position, Shape};
use super::font::{self, Type};
use super::icon::{self, Icon};
use super::{Scheme, fade, shape, style};

const SIDE_SHEET_WIDTH: f32 = 320.0;
/// A resizable side sheet's width: the default, and the narrowest and
/// widest its edge can be dragged to.
pub const SIDE_SHEET_RESIZE: super::resize::Width =
    super::resize::Width::new(SIDE_SHEET_WIDTH, 280.0, 560.0);
const TOOLTIP_DELAY: Duration = Duration::from_millis(500);

/// M3 floating toolbar: a pill in the container color at elevation 3.
const FLOATING_TOOLBAR_HEIGHT: f32 = 64.0;
/// Floating bars' inset from the window edges, and the gap between them.
pub const FLOATING_MARGIN: f32 = 16.0;
const FLOATING_GAP: f32 = 8.0;

static FLOATING_BARS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

thread_local! {
    static FLOATING_BARS_THREAD: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Makes document windows float their toolbars over the content and hide
/// them while the pointer is outside the window.
pub fn set_floating_bars(floating: bool) {
    FLOATING_BARS.store(floating, std::sync::atomic::Ordering::Relaxed);
}

/// Overrides [`floating_bars_enabled`] on the current thread only, keeping
/// parallel tests isolated from one another.
pub fn set_floating_bars_for_thread(floating: bool) {
    FLOATING_BARS_THREAD.with(|cell| cell.set(Some(floating)));
}

/// Restores the current thread's floating-bars override when dropped.
pub struct FloatingBarsGuard(Option<bool>);

impl Drop for FloatingBarsGuard {
    fn drop(&mut self) {
        FLOATING_BARS_THREAD.with(|cell| cell.set(self.0));
    }
}

/// Temporarily overrides [`floating_bars_enabled`] on the current thread until
/// the returned guard drops.
pub fn scoped_floating_bars(floating: bool) -> FloatingBarsGuard {
    let previous = FLOATING_BARS_THREAD.with(|cell| cell.replace(Some(floating)));
    FloatingBarsGuard(previous)
}

pub fn floating_bars_enabled() -> bool {
    FLOATING_BARS_THREAD
        .with(|cell| cell.get())
        .unwrap_or_else(|| FLOATING_BARS.load(std::sync::atomic::Ordering::Relaxed))
}

/// Room floating bars take at an edge: the bar and its margins.
pub fn floating_room(bar: bool) -> f32 {
    if bar && floating_bars_enabled() {
        FLOATING_MARGIN + FLOATING_TOOLBAR_HEIGHT + FLOATING_GAP
    } else {
        0.0
    }
}

/// Width of an icon button in a toolbar.
pub const TOOL_WIDTH: f32 = 40.0;
/// A standard button group: related buttons with a small gap.
pub fn group<'a, Message: Clone + 'a>(
    buttons: impl IntoIterator<Item = Element<'a, Message>>,
) -> Element<'a, Message> {
    row(buttons).spacing(4).align_y(Center).into()
}

/// A connected button group, where one choice is selected, as M3
/// Expressive uses in place of segmented buttons.
pub fn connected<'a, Message: Clone + 'a>(
    buttons: Vec<Button<'a, Message>>,
) -> Element<'a, Message> {
    connected_with_tips(buttons.into_iter().map(|button| (button, None)).collect())
}

/// A connected button group where each button has its own tooltip.
pub fn connected_with_tips<'a, Message: Clone + 'a>(
    buttons: Vec<(Button<'a, Message>, Option<text::Fragment<'a>>)>,
) -> Element<'a, Message> {
    let count = buttons.len();
    row(buttons
        .into_iter()
        .enumerate()
        .map(|(index, (button, label))| {
            let position = match (index, count) {
                (_, 1) => Position::Alone,
                (0, _) => Position::First,
                (index, count) if index + 1 == count => Position::Last,
                _ => Position::Middle,
            };
            let button = button.position(position);
            match label {
                Some(label) => tip(button, label),
                None => button.into(),
            }
        }))
    .spacing(2)
    .align_y(Center)
    .into()
}

thread_local! {
    static SUPPRESS_TOOLTIPS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether tooltips are suppressed while a popover, menu, or sheet is open in
/// the window currently being laid out.
pub fn tooltips_suppressed() -> bool {
    SUPPRESS_TOOLTIPS.with(std::cell::Cell::get)
}

/// Runs `f` with window-wide tooltip suppression set to `suppressed`, restoring
/// the previous flag even on unwind.
pub fn with_tooltips_suppressed<R>(suppressed: bool, f: impl FnOnce() -> R) -> R {
    struct Guard(bool);
    impl Drop for Guard {
        fn drop(&mut self) {
            SUPPRESS_TOOLTIPS.with(|flag| flag.set(self.0));
        }
    }
    let previous = SUPPRESS_TOOLTIPS.with(|flag| flag.replace(suppressed));
    let _guard = Guard(previous);
    f()
}

/// A plain tooltip below `content`.
pub fn tip<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    label: impl text::IntoFragment<'a>,
) -> Element<'a, Message> {
    if tooltips_suppressed() {
        return content.into();
    }
    tooltip(
        content,
        container(font::styled(label, Type::BodySmall))
            .padding([4, 8])
            .style(style::tooltip),
        tooltip::Position::Bottom,
    )
    .gap(4)
    .delay(TOOLTIP_DELAY)
    .into()
}

/// A plain tooltip above `content`, for controls over something the
/// tooltip would cover below, such as a bar over a text field.
pub fn tip_above<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    label: impl text::IntoFragment<'a>,
) -> Element<'a, Message> {
    if tooltips_suppressed() {
        return content.into();
    }
    tooltip(
        content,
        container(font::styled(label, Type::BodySmall))
            .padding([4, 8])
            .style(style::tooltip),
        tooltip::Position::Top,
    )
    .gap(4)
    .delay(TOOLTIP_DELAY)
    .into()
}

/// An icon button with a tooltip naming it.
pub fn tool<'a, Message: Clone + 'a>(
    glyph: Icon,
    label: impl text::IntoFragment<'a>,
    message: Option<Message>,
) -> Element<'a, Message> {
    tip(button::icon_button(glyph).on_press_maybe(message), label)
}

/// A toggle icon button with a tooltip.
pub fn toggle_tool<'a, Message: Clone + 'a>(
    glyph: Icon,
    label: impl text::IntoFragment<'a>,
    selected: bool,
    message: Message,
) -> Element<'a, Message> {
    tip(
        button::icon_button(glyph)
            .selected(selected)
            .on_press(message),
        label,
    )
}

pub struct Tab<'a, Message> {
    pub label: &'a str,
    /// Shows the icon instead of the label, which becomes a tooltip.
    pub icon: Option<Icon>,
    pub selected: bool,
    pub on_press: Message,
}

/// Primary tabs with an indicator under the selected one.
pub fn tabs<'a, Message: Clone + 'a>(tabs: Vec<Tab<'a, Message>>) -> Element<'a, Message> {
    let tabs = row(tabs.into_iter().map(|tab| {
        let selected = tab.selected;
        let label: Element<'a, Message> = match tab.icon {
            Some(glyph) if selected => icon::filled(glyph, 22).into(),
            Some(glyph) => icon::icon(glyph, 22).into(),
            None => font::styled(tab.label, Type::TitleSmall).into(),
        };
        let indicator = container(space().height(3))
            .width(Fill)
            .padding([0, 12])
            .style(move |theme: &Theme| {
                let scheme = Scheme::of(theme);
                if selected {
                    iced::widget::container::Style {
                        background: Some(scheme.primary.into()),
                        border: iced::border::rounded(iced::border::top(3)),
                        ..Default::default()
                    }
                } else {
                    Default::default()
                }
            });
        let body = button::custom(Kind::Tab, label)
            .shape(Shape::Flat)
            .selected(selected)
            .height(45.0)
            .width(Fill)
            .on_press(tab.on_press);
        let body: Element<'a, Message> = match tab.icon {
            Some(_) => tip(body, tab.label),
            None => body.into(),
        };
        column![body, indicator].width(Fill).into()
    }));
    column![tabs, rule::horizontal(1).style(style::divider)].into()
}

/// A heading for a group of controls in a sheet.
pub fn section<'a, Message: 'a>(label: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    container(font::styled(label, Type::TitleSmall).style(style::primary_text))
        .padding(Padding {
            top: 12.0,
            bottom: 4.0,
            ..Padding::ZERO
        })
        .into()
}

/// A basic dialog over a scrim, on top of `base`.
pub fn dialog<'a, Message: Clone + 'a>(
    base: impl Into<Element<'a, Message>>,
    glyph: Option<Icon>,
    headline: impl text::IntoFragment<'a>,
    supporting: impl text::IntoFragment<'a>,
    actions: Vec<Element<'a, Message>>,
) -> Element<'a, Message> {
    let supporting =
        font::aligned(font::styled(supporting, Type::BodyMedium).style(style::on_surface_variant));
    dialog_with(base, glyph, headline, supporting, actions)
}

/// [`dialog`] around any content.
pub fn dialog_with<'a, Message: Clone + 'a>(
    base: impl Into<Element<'a, Message>>,
    glyph: Option<Icon>,
    headline: impl text::IntoFragment<'a>,
    content: Element<'a, Message>,
    actions: Vec<Element<'a, Message>>,
) -> Element<'a, Message> {
    let mut body = column![].spacing(16).width(Fill);
    if let Some(glyph) = glyph {
        body = body.push(
            container(icon::icon(glyph, 24).style(|theme: &Theme| text::Style {
                color: Some(Scheme::of(theme).secondary),
            }))
            .center_x(Fill),
        );
    }
    let headline = font::styled(headline, Type::HeadlineSmall);
    body = body.push(if glyph.is_some() {
        Element::from(container(headline.center()).center_x(Fill))
    } else {
        headline.into()
    });
    body = body.push(content).push(
        container(row(actions).spacing(8))
            .align_right(Fill)
            .padding(Padding {
                top: 8.0,
                ..Padding::ZERO
            }),
    );
    // As wide as the dialog frame: its text lines up on the reading
    // side, so it fills the width rather than giving the card one.
    let card = container(body).padding(24).width(Fill).style(style::dialog);
    stack![
        base.into(),
        opaque(
            container(container(card).width(Length::Fixed(DIALOG_WIDTH)))
                .center(Fill)
                .style(style::scrim)
        )
    ]
    .into()
}

const DIALOG_WIDTH: f32 = 420.0;

/// The `message`, if any, at the bottom of `base`, clear of the `room` bars take.
pub fn snackbar<'a, Message: Clone + 'a>(
    base: impl Into<Element<'a, Message>>,
    message: Option<&'a str>,
    on_dismiss: Message,
    room: iced::Padding,
) -> Element<'a, Message> {
    let bar = message.map(|message| {
        let text = font::aligned(font::styled(message, Type::BodyMedium));
        let close = button::icon_button(Icon::Close)
            .size(button::Size::ExtraSmall)
            .kind(Kind::Standard)
            .on_press(on_dismiss);
        container(row![text, close].spacing(8).align_y(Center))
            .padding(super::dir::padding(6.0, 8.0, 6.0, 16.0))
            .max_width(600)
            .style(style::snackbar)
            .into()
    });
    stack![
        base.into(),
        container(fade::slot(bar, fade::Look::NOTICE))
            .align_bottom(Fill)
            .center_x(Fill)
            .padding(iced::Padding {
                top: 16.0,
                right: room.right.max(16.0),
                bottom: room.bottom.max(16.0),
                left: room.left.max(16.0),
            })
    ]
    .into()
}

/// Which surface a field sits on, for the notch behind its label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backdrop {
    Surface,
    ContainerLow,
    ContainerHigh,
}

impl Backdrop {
    pub fn color(self, scheme: &Scheme) -> iced::Color {
        match self {
            Backdrop::Surface => scheme.surface,
            // Side panels and dialogs, which are in the chrome color.
            Backdrop::ContainerLow | Backdrop::ContainerHigh => scheme.chrome,
        }
    }
}

/// The room a [`text_field`] keeps above its box for its raised label.
const FIELD_LABEL_ROOM: f32 = 8.0;

/// `content` beside a [`text_field`] in a row centred across, such as the
/// field's button: with the room above it the field keeps for its label,
/// it centres on the field's box rather than a little above it.
pub fn beside_field<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    container(content)
        .padding(Padding {
            top: FIELD_LABEL_ROOM,
            ..Padding::ZERO
        })
        .into()
}

/// An outlined text field whose label stands in for the placeholder, and
/// moves into the outline once the field has the keyboard focus or text.
pub fn text_field<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    value: &'a str,
    backdrop: Backdrop,
    configure: impl FnOnce(text_input::TextInput<'a, Message>) -> text_input::TextInput<'a, Message>,
) -> Element<'a, Message> {
    let label = label.into_fragment();
    let input = configure(text_input("", value))
        .align_x(super::dir::input_align(value))
        .padding([12, 16])
        .size(Type::BodyLarge.size())
        .font(Type::BodyLarge.font(false))
        .style(style::outlined_field);
    // Over the outline at the field's start, on a patch of the backdrop
    // that cuts the outline.
    let raised = |color: fn(&Theme) -> text::Style| {
        container(
            container(font::styled(label.clone(), Type::BodySmall).style(color))
                .padding([0, 4])
                .style(move |theme: &Theme| iced::widget::container::Style {
                    background: Some(backdrop.color(&Scheme::of(theme)).into()),
                    ..Default::default()
                }),
        )
        .padding(super::dir::padding(0.0, 12.0, 0.0, 12.0))
        .width(Fill)
        .align_x(super::dir::horizontal_start())
    };
    // Where the placeholder would be: the field's padding, below the room
    // left for the raised label.
    let resting =
        container(font::styled(label.clone(), Type::BodyLarge).style(style::on_surface_variant))
            .padding(super::dir::padding(
                FIELD_LABEL_ROOM + 12.0,
                16.0,
                0.0,
                16.0,
            ))
            .width(Fill)
            .align_x(super::dir::horizontal_start());
    super::field::labelled(
        container(input).padding(Padding {
            top: FIELD_LABEL_ROOM,
            ..Padding::ZERO
        }),
        raised(style::on_surface_variant),
        raised(style::primary_text),
        resting,
        value.is_empty(),
    )
    .into()
}

/// A prompt in a search bar's pill, with `action`, an extra-small icon
/// button such as Send, where the search icon is; its glyph lines up
/// with that icon.
pub fn prompt_bar<'a, Message: Clone + 'a>(
    action: impl Into<Element<'a, Message>>,
    input: text_input::TextInput<'a, Message>,
    width: impl Into<Length>,
) -> Element<'a, Message> {
    // A text input reads in the interface's direction even inside a bar:
    // the icon at its start, the placeholder on the interface's side.
    let _reading = super::dir::reading();
    let input = input
        .style(style::bare_field)
        .padding([0, 4])
        .size(Type::BodyLarge.size())
        .font(Type::BodyLarge.font(false))
        .placeholder_align(super::dir::horizontal_start());
    let content = crate::line![action.into(), input]
        .spacing(4)
        .align_y(Center)
        .padding(super::dir::padding(0.0, 12.0, 0.0, 6.0));
    container(content)
        .height(40)
        .width(width)
        .align_y(Center)
        .style(|theme: &Theme| {
            let scheme = Scheme::of(theme);
            iced::widget::container::Style {
                background: Some(scheme.surface_container_highest.into()),
                border: iced::border::rounded(shape::FULL),
                text_color: Some(scheme.on_surface),
                ..Default::default()
            }
        })
        .into()
}

pub const SWATCH_WIDTH: f32 = 32.0;

/// A round color button, as in a color menu: `color`, ringed when
/// selected; without a color, a cross for none.
pub fn swatch<'a, Message: Clone + 'a>(
    color: Option<iced::Color>,
    selected: bool,
    message: Message,
) -> Element<'a, Message> {
    let dot = container(Space::new().width(18).height(18)).style(move |theme: &Theme| {
        let scheme = Scheme::of(theme);
        let (border_width, border_color) = if color.is_none() {
            (1.0, scheme.outline_variant)
        } else {
            (0.0, iced::Color::TRANSPARENT)
        };
        iced::widget::container::Style {
            background: color.map(iced::Background::Color),
            border: iced::Border {
                color: border_color,
                width: border_width,
                radius: shape::FULL.into(),
            },
            ..Default::default()
        }
    });
    let inner: Element<'a, Message> = match color {
        Some(_) => dot.into(),
        None => stack![dot, container(icon::icon(Icon::Close, 14)).center(18)].into(),
    };
    let content: Element<'a, Message> = container(inner)
        .center(24)
        .style(move |theme: &Theme| {
            let scheme = Scheme::of(theme);
            iced::widget::container::Style {
                border: iced::Border {
                    color: if selected {
                        scheme.on_surface
                    } else {
                        iced::Color::TRANSPARENT
                    },
                    width: if selected { 2.0 } else { 0.0 },
                    radius: shape::FULL.into(),
                },
                ..Default::default()
            }
        })
        .into();
    button::custom(Kind::Standard, content)
        .size(button::Size::ExtraSmall)
        .unpadded()
        .width(SWATCH_WIDTH)
        .on_press(message)
        .into()
}

/// A navigation style list row with `badge`, a small icon in the accent
/// color right after its label, marking what kind of item it is.
pub(crate) fn list_row_badged<'a, Message: Clone + 'a>(
    leading: Option<Icon>,
    label: impl text::IntoFragment<'a>,
    badge: Option<Icon>,
    indent: f32,
    selected: bool,
    on_press: Option<Message>,
) -> Button<'a, Message> {
    let label = label.into_fragment();
    let children = list_row_children(leading, label, badge, indent);
    list_row_button(super::dir::row(children), selected, on_press)
}

/// A compact Contents row. The caller fits explicit lines to the available
/// width. Keep the disclosure button separate from the document destination.
pub fn outline_row<'a, Message: Clone + 'a>(
    label: String,
    indent: f32,
    size: f32,
    disclosure: Option<(bool, Message)>,
    selected: bool,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    let rtl = super::dir::text_is_rtl(&label);
    let line_height = size + 4.;
    let height = label.lines().count().max(1) as f32 * line_height + 7.;
    let mut parts: Vec<Element<'a, Message>> = vec![Space::new().width(indent).into()];
    if let Some((collapsed, toggle)) = disclosure {
        let icon = match (collapsed, rtl) {
            (false, _) => Icon::ArrowDropDown,
            (true, true) => Icon::ChevronLeft,
            (true, false) => Icon::ChevronRight,
        };
        parts.push(
            button::custom(Kind::Text, icon::icon(icon, 16))
                .unpadded()
                .width(18)
                .height(24.)
                .on_press(toggle)
                .into(),
        );
    }
    let title = text(label)
        .font(Type::LabelLarge.font(false))
        .size(size)
        .line_height(iced::advanced::text::LineHeight::Absolute(iced::Pixels(
            line_height,
        )))
        .shaping(text::Shaping::Advanced)
        .wrapping(text::Wrapping::None);
    let content = container(title)
        .padding([0, 6])
        .width(Fill)
        .align_x(if rtl { iced::Right } else { iced::Left });
    parts.push(
        button::custom(Kind::Place, content)
            .unpadded()
            .selected(selected)
            .width(Fill)
            .height(height)
            .on_press_maybe(on_press)
            .into(),
    );
    if rtl {
        parts.reverse();
    }
    iced::widget::Row::with_children(parts).width(Fill).into()
}

/// A list row's parts in reading order: indent, icon, label, badge, then a
/// space that keeps them at the start.
fn list_row_children<'a, Message: 'a>(
    leading: Option<Icon>,
    label: text::Fragment<'a>,
    badge: Option<Icon>,
    indent: f32,
) -> Vec<Element<'a, Message>> {
    let mut children = Vec::new();
    if indent > 0.0 {
        children.push(Space::new().width(indent).into());
    }
    if let Some(glyph) = leading {
        children.push(icon::icon(glyph, 20).into());
    }
    // The row's order places the label; iced's right alignment would move
    // it out of view.
    children.push(
        font::styled(label, Type::LabelLarge)
            .wrapping(text::Wrapping::None)
            .into(),
    );
    if let Some(glyph) = badge {
        children.push(
            icon::icon(glyph, BADGE_SIZE)
                .style(super::style::primary_text)
                .into(),
        );
    }
    children.push(Space::new().width(Fill).into());
    children
}

/// The size of a list row's badge.
pub(crate) const BADGE_SIZE: u32 = 18;

fn list_row_button<'a, Message: Clone + 'a>(
    row: iced::widget::Row<'a, Message>,
    selected: bool,
    on_press: Option<Message>,
) -> Button<'a, Message> {
    button::custom(Kind::Row, row.spacing(12).align_y(Center).width(Fill))
        .selected(selected)
        .height(40.0)
        .width(Fill)
        .on_press_maybe(on_press)
}

/// A vertical scrollable with a thin M3 style scrollbar.
pub fn scroll<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> iced::widget::Scrollable<'a, Message> {
    iced::widget::scrollable(content)
        .direction(iced::widget::scrollable::Direction::Vertical(
            thin_scrollbar(),
        ))
        .style(style::scrollbar)
}

pub fn thin_scrollbar() -> iced::widget::scrollable::Scrollbar {
    iced::widget::scrollable::Scrollbar::default()
        .width(6)
        .scroller_width(6)
        .margin(2)
}

/// A centred message with an icon, for empty and error states.
pub fn empty_state<'a, Message: 'a>(
    glyph: Icon,
    headline: impl text::IntoFragment<'a>,
    supporting: impl text::IntoFragment<'a>,
) -> Element<'a, Message> {
    empty_state_with(glyph, headline, supporting, [])
}

/// An empty state with what the reader can do about it beneath.
pub fn empty_state_with<'a, Message: 'a>(
    glyph: Icon,
    headline: impl text::IntoFragment<'a>,
    supporting: impl text::IntoFragment<'a>,
    actions: impl IntoIterator<Item = Element<'a, Message>>,
) -> Element<'a, Message> {
    container(
        column![
            icon::icon(glyph, 48).style(style::on_surface_variant),
            font::styled(headline, Type::TitleLarge).center(),
            font::styled(supporting, Type::BodyMedium)
                .style(style::on_surface_variant)
                .center(),
        ]
        .extend(actions)
        .spacing(12)
        .align_x(Center)
        .max_width(420),
    )
    .center(Fill)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Content that zooms with Ctrl and the wheel, as a document view
    /// does: it takes the wheel only with Ctrl held, and leaves it to the
    /// scrollable otherwise.
    #[derive(Default)]
    struct Zoomable {
        ctrl: std::cell::Cell<bool>,
    }

    impl iced::advanced::Widget<&'static str, Theme, iced::Renderer> for Zoomable {
        fn size(&self) -> iced::Size<Length> {
            iced::Size::new(Length::Fixed(300.0), Length::Fixed(3000.0))
        }

        fn layout(
            &mut self,
            _tree: &mut iced::advanced::widget::Tree,
            _renderer: &iced::Renderer,
            limits: &iced::advanced::layout::Limits,
        ) -> iced::advanced::layout::Node {
            iced::advanced::layout::Node::new(limits.resolve(
                Length::Fixed(300.0),
                Length::Fixed(3000.0),
                iced::Size::new(300.0, 3000.0),
            ))
        }

        fn draw(
            &self,
            _tree: &iced::advanced::widget::Tree,
            _renderer: &mut iced::Renderer,
            _theme: &Theme,
            _style: &iced::advanced::renderer::Style,
            _layout: iced::advanced::Layout<'_>,
            _cursor: iced::mouse::Cursor,
            _viewport: &iced::Rectangle,
        ) {
        }

        fn update(
            &mut self,
            _tree: &mut iced::advanced::widget::Tree,
            event: &iced::Event,
            _layout: iced::advanced::Layout<'_>,
            _cursor: iced::mouse::Cursor,
            _renderer: &iced::Renderer,
            _clipboard: &mut dyn iced::advanced::Clipboard,
            shell: &mut iced::advanced::Shell<'_, &'static str>,
            _viewport: &iced::Rectangle,
        ) {
            match event {
                iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(modifiers)) => {
                    self.ctrl.set(modifiers.command());
                }
                iced::Event::Mouse(iced::mouse::Event::WheelScrolled { .. }) if self.ctrl.get() => {
                    shell.publish("zoom");
                    shell.capture_event();
                }
                _ => {}
            }
        }
    }

    /// A scrollable just scrolled keeps the wheel from its content for a
    /// moment; a modifier pressed in between hands it back, so Ctrl and
    /// the wheel reach a view that zooms with them.
    #[test]
    fn a_modifier_hands_the_wheel_back_to_the_content() {
        use iced::mouse::{self, ScrollDelta};
        use iced::{Event, Size, keyboard};
        let scroll = iced::widget::scrollable(Element::new(Zoomable::default())).height(200);
        let mut simulator = iced_test::Simulator::with_size(
            iced::Settings::default(),
            Size::new(300.0, 200.0),
            scroll,
        );
        simulator.point_at(iced::Point::new(150.0, 100.0));
        let wheel = Event::Mouse(mouse::Event::WheelScrolled {
            delta: ScrollDelta::Lines { x: 0.0, y: -1.0 },
        });
        // A plain notch scrolls, starting the scrollable's transaction.
        let _ = simulator.simulate([wheel.clone()]);
        // Command/Ctrl pressed, then the wheel: the content zooms.
        let _ = simulator.simulate([
            Event::Keyboard(keyboard::Event::ModifiersChanged(
                keyboard::Modifiers::COMMAND,
            )),
            wheel,
        ]);
        assert_eq!(simulator.into_messages().collect::<Vec<_>>(), ["zoom"]);
    }
}
