//! A drop-down under a button, to pick one value, the button showing the
//! one picked, or to choose an action. The button shows its label, cut
//! short with an ellipsis when it has no room, and an arrow; the menu
//! opens under it, as wide as its longest entry and at least as wide as
//! the button, and closes on a choice, a click outside it or Escape; a
//! choice kept open, as a style to try, leaves it open. Besides items and
//! dividers, the menu takes headings, notes, color swatches, connected
//! buttons and pictures. It keeps whether it is open itself, as iced's
//! pick list does, unless the app keeps it, to open it itself.

use iced::advanced::layout::{self, Layout};
use iced::advanced::overlay as iced_overlay;
use iced::advanced::renderer::{self, Quad};
use iced::advanced::text::{self, Renderer as _};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell};
use iced::alignment::Vertical;
use iced::mouse::{self, Cursor};
use iced::widget::text::LineHeight;
use iced::{
    Background, Border, Color, Element, Event, Fill, Font, Length, Pixels, Point, Rectangle, Size,
    Theme, Vector, keyboard, touch,
};

use super::button::Size as Height;
use super::fade::{self, Look as Motion, Presence};
use super::font::{self, Type};
use super::icon::Icon;
use super::{Scheme, component, dir, faded, shape, state_layer};

mod model;
mod overlay;
mod render;

pub use model::*;
use overlay::Menu;
use render::*;

const GAP: f32 = 4.0;
const ARROW: f32 = 18.0;
/// Between the label and the arrow.
const ARROW_GAP: f32 = 4.0;
/// What a menu row adds to its label: its padding either side and room to
/// spare; with an icon, the icon and the gap after it.
const ROW_ROOM: f32 = 2.0 * 16.0 + 8.0;
const ICON_ROOM: f32 = 20.0 + 12.0;
/// What a badge after an item's label adds: its icon and the row's gap.
const BADGE_ROOM: f32 = component::BADGE_SIZE as f32 + 12.0;

/// A drop-down, made with [`pick`], [`menu`] or [`icon_menu`].
pub struct Dropdown<Message> {
    label: String,
    /// The icon an icon button shows in place of a label and arrow.
    glyph: Option<Icon>,
    /// The label stands in for a value not picked yet.
    placeholder: bool,
    /// The label is the value picked, shown as body text, not a label.
    value: bool,
    entries: Vec<Entry<Message>>,
    look: Look,
    width: Length,
    height: Height,
    text: Option<Type>,
    /// A second line on the button, under its label.
    detail: Option<String>,
    /// Shown as selected while closed too, as a tool in use.
    selected: bool,
    /// The button's tooltip.
    tip: Option<String>,
    /// The narrowest the menu gets, for entries text does not size.
    menu_width: f32,
    /// Whether the menu is open, kept by the app, and the message asking
    /// to open or close it; the drop-down keeps it itself without.
    open: Option<(bool, OnToggle<Message>)>,
}

type OnToggle<Message> = std::sync::Arc<dyn Fn(bool) -> Message + Send + Sync>;

/// A drop-down that picks one of `options`, the button showing the one
/// `selected`; `on_pick` makes the message for each.
pub fn pick<T, Message>(
    options: impl IntoIterator<Item = T>,
    selected: Option<T>,
    on_pick: impl Fn(T) -> Message,
) -> Dropdown<Message>
where
    T: ToString + PartialEq,
{
    let entries = options
        .into_iter()
        .map(|option| {
            let checked = selected.as_ref() == Some(&option);
            Entry::item(option.to_string(), on_pick(option)).checked(checked)
        })
        .collect();
    let label = selected.as_ref().map(ToString::to_string);
    Dropdown {
        placeholder: label.is_none(),
        value: true,
        label: label.unwrap_or_default(),
        glyph: None,
        entries,
        look: Look::Quiet,
        width: Length::Shrink,
        height: Height::Small,
        text: None,
        detail: None,
        selected: false,
        tip: None,
        menu_width: 0.0,
        open: None,
    }
}

/// A drop-down of actions under a quiet button labelled `label`.
pub fn menu<Message>(label: impl Into<String>, entries: Vec<Entry<Message>>) -> Dropdown<Message> {
    Dropdown {
        label: label.into(),
        glyph: None,
        placeholder: false,
        value: false,
        entries,
        look: Look::Quiet,
        width: Length::Shrink,
        height: Height::ExtraSmall,
        text: None,
        detail: None,
        selected: false,
        tip: None,
        menu_width: 0.0,
        open: None,
    }
}

/// A drop-down of actions under a round icon button, as one that adds
/// something of a kind picked from the menu.
pub fn icon_menu<Message>(glyph: Icon, entries: Vec<Entry<Message>>) -> Dropdown<Message> {
    Dropdown {
        glyph: Some(glyph),
        ..menu(String::new(), entries)
    }
}

impl<Message> Dropdown<Message> {
    /// What the button shows while nothing is picked.
    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        if self.placeholder {
            self.label = placeholder.into();
        }
        self
    }

    pub fn look(mut self, look: Look) -> Self {
        self.look = look;
        self
    }

    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    /// The button's height: extra small (32 pixels) for headings and bars,
    /// small (40) for forms.
    pub fn size(mut self, height: Height) -> Self {
        self.height = height;
        self
    }

    /// A second line on the button, under its label, as the group a value
    /// picked belongs to.
    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// Shows the button as selected while its menu is closed, as a tool
    /// in use.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// A tooltip on the button, as an icon button's name; hidden while
    /// the app holds the menu open.
    pub fn tip(mut self, label: impl Into<String>) -> Self {
        self.tip = Some(label.into());
        self
    }

    /// The narrowest the menu gets, such as for pictures.
    pub fn menu_width(mut self, width: f32) -> Self {
        self.menu_width = width;
        self
    }

    /// Lets the app keep whether the menu is open, such as to open it
    /// itself: `on_toggle` makes the message asking to open or close it,
    /// sent on a press of the button, a choice, a click outside or Escape.
    pub fn open(
        mut self,
        open: bool,
        on_toggle: impl Fn(bool) -> Message + Send + Sync + 'static,
    ) -> Self {
        self.open = Some((open, std::sync::Arc::new(on_toggle)));
        self
    }

    /// The type style of the button's label: by default body text for a
    /// value picked, smaller on an extra small button, and a label's for a
    /// menu of actions.
    pub fn text(mut self, style: Type) -> Self {
        self.text = Some(style);
        self
    }
}

impl<'a, Message: Clone + 'a> From<Dropdown<Message>> for Element<'a, Message> {
    fn from(dropdown: Dropdown<Message>) -> Self {
        let natural = natural_width(&dropdown.entries).max(dropdown.menu_width);
        let held_open = matches!(dropdown.open, Some((true, _)));
        // Laid out as layout made now is, as a pick list lays itself out.
        let mirrored = dir::mirrored();
        // The menu reads in the interface's direction, even from a bar.
        let _reading = dir::reading();
        let rows = dropdown.entries.into_iter().map(entry_view);
        let rows = iced::widget::Column::with_children(rows).width(Fill);
        let menu = super::popover::surface(component::scroll(rows).width(Fill));
        let widget = Element::new(DropdownWidget {
            text: dropdown
                .text
                .unwrap_or(match (dropdown.value, dropdown.height) {
                    (false, _) => Type::LabelLarge,
                    (true, Height::ExtraSmall) => Type::BodyMedium,
                    (true, Height::Small | Height::Medium) => Type::BodyLarge,
                }),
            padding: match dropdown.height {
                Height::ExtraSmall => 12.0,
                Height::Small | Height::Medium => 16.0,
            },
            label: dropdown.label,
            glyph: dropdown.glyph,
            mirrored,
            placeholder: dropdown.placeholder,
            value: dropdown.value,
            look: dropdown.look,
            width: dropdown.width,
            height: dropdown.height.height(),
            natural,
            detail: dropdown.detail,
            selected: dropdown.selected,
            open: dropdown.open,
            menu,
        });
        // A tooltip would cover the top of a menu the app holds open.
        match dropdown.tip {
            Some(tip) if !held_open => component::tip(widget, tip),
            _ => widget,
        }
    }
}

/// A menu's entries on its surface, for a menu the app places and closes
/// itself, such as a form field's choices over a page; as wide as its
/// widest entry and at least `width`.
pub fn surface<'a, Message: Clone + 'a>(
    entries: Vec<Entry<Message>>,
    width: f32,
) -> Element<'a, Message> {
    super::popover::surface(rows(entries, width))
}

/// The same entries without a surface, for an app that sets them on the
/// surface its other menus share.
pub fn rows<'a, Message: Clone + 'a>(
    entries: Vec<Entry<Message>>,
    width: f32,
) -> Element<'a, Message> {
    let natural = natural_width(&entries).max(width).ceil();
    let _reading = dir::reading();
    let rows = entries.into_iter().map(entry_view);
    let rows = iced::widget::Column::with_children(rows).width(natural);
    Element::from(component::scroll(rows)).map(|pick: Pick<Message>| pick.message)
}

/// What a row of the menu sends: the app's message, and whether it closes
/// the menu.
#[derive(Clone)]
struct Pick<Message> {
    message: Message,
    close: bool,
}

struct DropdownWidget<'a, Message> {
    /// The label is the value picked.
    value: bool,
    label: String,
    glyph: Option<Icon>,
    /// The label at the end and the arrow at the start, in right to left
    /// languages.
    mirrored: bool,
    placeholder: bool,
    look: Look,
    width: Length,
    height: f32,
    padding: f32,
    text: Type,
    /// The width the menu's widest entry needs.
    natural: f32,
    detail: Option<String>,
    selected: bool,
    open: Option<(bool, OnToggle<Message>)>,
    menu: Element<'a, Pick<Message>>,
}

impl<Message> DropdownWidget<'_, Message> {
    fn is_open(&self, state: &State) -> bool {
        match &self.open {
            Some((open, _)) => *open,
            None => state.open,
        }
    }
}

struct State {
    open: bool,
    /// The menu as it comes and goes.
    presence: Presence,
    hovered: bool,
    /// The label last measured, in its type style, and its width.
    measured: Option<(String, Type, f32)>,
    /// The second line last measured, and its width.
    measured_detail: Option<(String, f32)>,
    /// The label as it fits the button.
    shown: String,
    /// The second line as it fits the button.
    shown_detail: String,
}

impl<'a, Message: Clone + 'a> Widget<Message, Theme, iced::Renderer>
    for DropdownWidget<'a, Message>
{
    crate::delegate_widget!(self.menu, Message => children, diff);

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State {
            open: false,
            presence: Presence::new(false, true, &Motion::MENU),
            hovered: false,
            measured: None,
            measured_detail: None,
            shown: String::new(),
            shown_detail: String::new(),
        })
    }

    fn size(&self) -> Size<Length> {
        Size::new(self.width, Length::Fixed(self.height))
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        _renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        if self.glyph.is_some() {
            let side = Length::Fixed(self.height);
            return layout::Node::new(limits.resolve(
                side,
                side,
                Size::new(self.height, self.height),
            ));
        }
        let state = tree.state.downcast_mut::<State>();
        let label_width = match &state.measured {
            Some((label, style, width)) if *label == self.label && *style == self.text => *width,
            _ => {
                let width = font::measure(&self.label, self.text);
                state.measured = Some((self.label.clone(), self.text, width));
                width
            }
        };
        let detail_width = match (&self.detail, &state.measured_detail) {
            (None, _) => 0.0,
            (Some(detail), Some((measured, width))) if detail == measured => *width,
            (Some(detail), _) => {
                let width = font::measure(detail, DETAIL);
                state.measured_detail = Some((detail.clone(), width));
                width
            }
        };
        let around = 2.0 * self.padding + ARROW_GAP + ARROW;
        let size = limits.resolve(
            self.width,
            Length::Fixed(self.height),
            Size::new(label_width.max(detail_width) + around, self.height),
        );
        let room = (size.width - around).max(0.0);
        // A button sized to its label gets back a hair less room after
        // the sums; that much never needs an ellipsis.
        let fitted = |content: &str, style, width: f32| {
            if width <= room + 0.5 {
                content.to_owned()
            } else {
                fit(content, style, room)
            }
        };
        state.shown = fitted(&self.label, self.text, label_width);
        state.shown_detail = match &self.detail {
            Some(detail) => fitted(detail, DETAIL, detail_width),
            None => String::new(),
        };
        layout::Node::new(size)
    }

    fn operate(
        &mut self,
        _tree: &mut Tree,
        layout: Layout<'_>,
        _renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        if self.glyph.is_none() {
            operation.text(None, layout.bounds(), &self.label);
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: Cursor,
        _renderer: &iced::Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let hovered = cursor.is_over(layout.bounds());
        if hovered != state.hovered {
            state.hovered = hovered;
            shell.request_redraw();
        }
        if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
        | Event::Touch(touch::Event::FingerPressed { .. }) = event
            && hovered
        {
            match &self.open {
                Some((open, on_toggle)) => shell.publish(on_toggle(!open)),
                None => {
                    state.open = !state.open;
                    shell.invalidate_layout();
                }
            }
            shell.capture_event();
            shell.request_redraw();
        }
        let open = self.is_open(state);
        state.presence.set(open, &Motion::MENU);
        state.presence.update(event, shell);
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;
        let state = tree.state.downcast_ref::<State>();
        let scheme = Scheme::of(theme);
        let bounds = layout.bounds();
        let open = self.is_open(state);
        // A quiet button is lit while its menu is open, or while selected.
        let lit = open || self.selected;
        let content = match (self.look, lit) {
            _ if self.placeholder => scheme.on_surface_variant,
            (Look::Quiet, true) => scheme.on_secondary_container,
            _ if self.value => scheme.on_surface,
            _ => scheme.on_surface_variant,
        };
        let border = match self.look {
            Look::Quiet => Border {
                radius: (bounds.height / 2.0).into(),
                ..Border::default()
            },
            Look::Outlined => {
                let (color, width) = if open {
                    (scheme.primary, 2.0)
                } else if state.hovered {
                    (scheme.on_surface, 1.0)
                } else {
                    (scheme.outline, 1.0)
                };
                Border {
                    color,
                    width,
                    radius: shape::EXTRA_SMALL.into(),
                }
            }
        };
        let container = match self.look {
            Look::Quiet if lit => scheme.secondary_container,
            _ => Color::TRANSPARENT,
        };
        renderer.fill_quad(
            Quad {
                bounds,
                border,
                ..Quad::default()
            },
            Background::Color(container),
        );
        if self.look == Look::Quiet && state.hovered {
            renderer.fill_quad(
                Quad {
                    bounds,
                    border,
                    ..Quad::default()
                },
                Background::Color(faded(content, state_layer::HOVERED)),
            );
        }

        // Text kept to the part of the button in view: a software renderer
        // can draw text from a scrolled area outside it.
        let Some(clip) = bounds.intersection(viewport) else {
            return;
        };
        if let Some(glyph) = self.glyph {
            let side = Height::ExtraSmall.icon();
            renderer.fill_text(
                text::Text {
                    align_x: text::Alignment::Center,
                    shaping: text::Shaping::Basic,
                    ..line(
                        glyph.codepoint().to_string(),
                        if lit { font::ICONS_FILLED } else { font::ICONS },
                        side,
                        side,
                        side,
                    )
                },
                Point::new(bounds.center_x(), bounds.center_y()),
                content,
                clip,
            );
            return;
        }

        // The label at the start and the arrow at the end.
        let room = (bounds.width - 2.0 * self.padding - ARROW_GAP - ARROW).max(0.0);
        let align_x = if self.mirrored {
            text::Alignment::Right
        } else {
            text::Alignment::Left
        };
        let (label_x, arrow_x) = if self.mirrored {
            (
                bounds.x + bounds.width - self.padding,
                bounds.x + self.padding + ARROW,
            )
        } else {
            (
                bounds.x + self.padding,
                bounds.x + bounds.width - self.padding - ARROW,
            )
        };
        let (size, line_height) = self.text.metrics();
        // With a second line, the two lines are centred together. A lit
        // quiet button colors both alike; otherwise the label stands out
        // from the line under it.
        let (detail_size, detail_height) = DETAIL.metrics();
        let together = lit && self.look == Look::Quiet;
        let (label_y, label_color, detail_color) = match self.detail {
            Some(_) if together => (
                bounds.center_y() - (detail_height + LINE_GAP) / 2.0,
                content,
                content,
            ),
            Some(_) => (
                bounds.center_y() - (detail_height + LINE_GAP) / 2.0,
                scheme.on_surface,
                scheme.on_surface_variant,
            ),
            None => (bounds.center_y(), content, content),
        };
        // The label is fitted already; a box exactly its width would drop
        // its last letter, so the gap before the arrow is spare.
        renderer.fill_text(
            text::Text {
                align_x,
                ..line(
                    state.shown.clone(),
                    self.text.font(false),
                    size,
                    line_height,
                    room + ARROW_GAP,
                )
            },
            Point::new(label_x, label_y),
            label_color,
            clip,
        );
        if self.detail.is_some() {
            renderer.fill_text(
                text::Text {
                    align_x,
                    ..line(
                        state.shown_detail.clone(),
                        DETAIL.font(false),
                        detail_size,
                        detail_height,
                        room + ARROW_GAP,
                    )
                },
                Point::new(
                    label_x,
                    label_y + (line_height + detail_height) / 2.0 + LINE_GAP,
                ),
                detail_color,
                clip,
            );
        }
        // The arrow only when all of it is in view: a software renderer
        // draws a glyph the clip cuts whole.
        let arrow_left = if self.mirrored {
            arrow_x - ARROW
        } else {
            arrow_x
        };
        if arrow_left >= clip.x && arrow_left + ARROW <= clip.x + clip.width {
            renderer.fill_text(
                text::Text {
                    align_x,
                    shaping: text::Shaping::Basic,
                    ..line(
                        Icon::ArrowDropDown.codepoint().to_string(),
                        font::ICONS,
                        ARROW,
                        ARROW,
                        ARROW,
                    )
                },
                Point::new(arrow_x, bounds.center_y()),
                content,
                clip,
            );
        }
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        _renderer: &iced::Renderer,
        _viewport: &Rectangle,
        translation: Vector,
    ) -> Option<iced_overlay::Element<'b, Message, Theme, iced::Renderer>> {
        let Tree {
            state, children, ..
        } = tree;
        let state = state.downcast_mut::<State>();
        let open = self.is_open(state);
        state.presence.set(open, &Motion::MENU);
        if !open {
            return fade::with_leaving(None, &state.presence, Motion::MENU);
        }
        let on_toggle = self.open.as_ref().map(|(_, on_toggle)| on_toggle.clone());
        let bounds = layout.bounds();
        Some(iced_overlay::Element::new(Box::new(Menu {
            content: &mut self.menu,
            tree: &mut children[0],
            open: &mut state.open,
            presence: &state.presence,
            on_toggle,
            natural: self.natural,
            anchor: bounds + translation,
            mirrored: self.mirrored,
        })))
    }
}

/// The type style of a button's second line, and the gap above it.
const DETAIL: Type = Type::BodySmall;
const LINE_GAP: f32 = 2.0;

#[cfg(test)]
mod tests;
