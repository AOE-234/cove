//! M3 Expressive buttons and icon buttons: state layers, keyboard focus,
//! and corners that spring to a new shape when pressed or selected.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::operation::Focusable;
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, overlay};
use iced::keyboard::{self, key};
use iced::mouse::{self, Cursor};
use iced::{
    Background, Border, Color, Element, Event, Length, Padding, Rectangle, Theme, Vector, window,
};

use super::font::Type;
use super::icon::{self, Icon};
use super::motion::{Motion, Spring};
use super::{Scheme, state_layer};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Filled,
    Tonal,
    Outlined,
    Text,
    /// Icon buttons without a container.
    Standard,
    /// A list row: no container until selected.
    Row,
    /// A tab: the label turns primary when selected.
    Tab,
    /// A place in a document's contents: the one the reader is in has a
    /// quiet fill and a thin edge in the accent.
    Place,
    /// A choice in a switch. The switch draws the pill under the chosen one.
    Segment,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    ExtraSmall,
    Small,
    Medium,
}

impl Size {
    pub fn height(self) -> f32 {
        match self {
            Size::ExtraSmall => 32.0,
            Size::Small => 40.0,
            Size::Medium => 56.0,
        }
    }

    pub fn icon(self) -> f32 {
        match self {
            Size::ExtraSmall | Size::Small => 20.0,
            Size::Medium => 24.0,
        }
    }

    fn label(self) -> Type {
        match self {
            Size::ExtraSmall | Size::Small => Type::LabelLarge,
            Size::Medium => Type::TitleMedium,
        }
    }

    fn padding(self) -> f32 {
        match self {
            Size::ExtraSmall => 12.0,
            Size::Small => 16.0,
            Size::Medium => 24.0,
        }
    }

    /// Corner radius of the square shape.
    fn square(self) -> f32 {
        match self {
            Size::ExtraSmall | Size::Small => 12.0,
            Size::Medium => 16.0,
        }
    }

    /// Corner radius while pressed.
    fn pressed(self) -> f32 {
        match self {
            Size::ExtraSmall | Size::Small => 8.0,
            Size::Medium => 12.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Round,
    Square,
    /// No rounding in any state, for tabs.
    Flat,
}

/// Side padding of tab labels, kept small so fixed tabs fit narrow panels.
const TAB_PADDING: f32 = 4.0;

/// Corner radius of a place in the contents, and of a switch's choice.
const PLACE_CORNER: f32 = 8.0;
pub const SEGMENT_CORNER: f32 = 7.0;
/// The least room on each side of a switch's labels.
const SEGMENT_PADDING: f32 = 6.0;

enum Content<'a, Message> {
    Icon(Icon),
    Label(Option<Icon>, String),
    Custom(Element<'a, Message>),
}

pub struct Button<'a, Message> {
    content: Content<'a, Message>,
    kind: Kind,
    size: Size,
    shape: Shape,
    icon_only: bool,
    selected: Option<bool>,
    width: Length,
    height: Option<f32>,
    on_press: Option<Message>,
}

/// A button with a text label.
pub fn button<'a, Message: Clone + 'a>(
    kind: Kind,
    label: impl Into<String>,
) -> Button<'a, Message> {
    Button::new(Content::Label(None, label.into()), kind, Size::Small)
}

/// A button with a leading icon and a label.
pub fn with_icon<'a, Message: Clone + 'a>(
    kind: Kind,
    icon: Icon,
    label: impl Into<String>,
) -> Button<'a, Message> {
    Button::new(Content::Label(Some(icon), label.into()), kind, Size::Small)
}

pub fn icon_button<'a, Message: Clone + 'a>(icon: Icon) -> Button<'a, Message> {
    Button::new(Content::Icon(icon), Kind::Standard, Size::Small)
}

/// A button around any content, such as a list row.
pub fn custom<'a, Message: Clone + 'a>(
    kind: Kind,
    content: impl Into<Element<'a, Message>>,
) -> Button<'a, Message> {
    Button::new(Content::Custom(content.into()), kind, Size::Small)
}

impl<'a, Message: Clone + 'a> Button<'a, Message> {
    fn new(content: Content<'a, Message>, kind: Kind, size: Size) -> Self {
        let icon_only = matches!(content, Content::Icon(_));
        Self {
            content,
            kind,
            size,
            shape: Shape::Round,
            icon_only,
            selected: None,
            width: Length::Shrink,
            height: None,
            on_press: None,
        }
    }

    fn build(self) -> Built<'a, Message> {
        let icon_size = self.size.icon();
        let content = match self.content {
            Content::Icon(glyph) => {
                if self.selected == Some(true) {
                    icon::filled(glyph, icon_size).into()
                } else {
                    icon::icon(glyph, icon_size).into()
                }
            }
            Content::Label(glyph, label) => {
                let label = super::font::styled(label, self.size.label());
                match glyph {
                    Some(glyph) => crate::row![icon::icon(glyph, icon_size), label]
                        .spacing(8)
                        .align_y(iced::Center)
                        .into(),
                    None => label.into(),
                }
            }
            Content::Custom(element) => element,
        };
        Built {
            content,
            look: Look {
                kind: self.kind,
                size: self.size,
                shape: self.shape,
                icon_only: self.icon_only,
                selected: self.selected,
                width: self.width,
                height: self.height.unwrap_or(self.size.height()),
            },
            on_press: self.on_press,
        }
    }

    pub fn size(mut self, size: Size) -> Self {
        self.size = size;
        self
    }

    pub fn kind(mut self, kind: Kind) -> Self {
        self.kind = kind;
        self
    }

    pub fn shape(mut self, shape: Shape) -> Self {
        self.shape = shape;
        self
    }

    /// Makes this a toggle button, selected or not.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }

    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    /// Lays custom content out as an icon's, centred without padding, so
    /// a narrow button such as a color swatch keeps its content whole.
    pub fn unpadded(mut self) -> Self {
        self.icon_only = true;
        self
    }

    /// Overrides the height the size gives.
    pub fn height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }

    pub fn on_press(mut self, message: Message) -> Self {
        self.on_press = Some(message);
        self
    }

    pub fn on_press_maybe(mut self, message: Option<Message>) -> Self {
        self.on_press = message;
        self
    }
}

/// How a button looks, apart from its content.
#[derive(Clone, Copy)]
struct Look {
    kind: Kind,
    size: Size,
    shape: Shape,
    icon_only: bool,
    selected: Option<bool>,
    width: Length,
    height: f32,
}

/// The widget a [`Button`] turns into.
struct Built<'a, Message> {
    content: Element<'a, Message>,
    look: Look,
    on_press: Option<Message>,
}

impl<Message> Built<'_, Message> {
    fn enabled(&self) -> bool {
        self.on_press.is_some()
    }
}

impl Look {
    /// The corner radius for the current state.
    fn corner(&self, height: f32, pressed: bool) -> f32 {
        let selected = self.selected == Some(true);
        match (self.kind, self.shape) {
            (_, Shape::Flat) => 0.0,
            (Kind::Place, _) => PLACE_CORNER,
            (Kind::Segment, _) => SEGMENT_CORNER,
            _ if pressed => self.size.pressed(),
            // Toggle buttons trade shapes when selected.
            (_, shape) if (shape == Shape::Square) != selected => self.size.square(),
            _ => height / 2.0,
        }
    }
}

/// Container, content and outline colors.
struct Colors {
    container: Option<Color>,
    content: Color,
    outline: Option<Color>,
}

fn colors(scheme: &Scheme, kind: Kind, selected: Option<bool>, enabled: bool) -> Colors {
    if !enabled {
        let faded = |alpha: f32| Color {
            a: alpha,
            ..scheme.on_surface
        };
        let contained = matches!(kind, Kind::Filled | Kind::Tonal);
        return Colors {
            container: contained.then(|| faded(0.1)),
            content: faded(0.38),
            outline: (kind == Kind::Outlined).then(|| faded(0.12)),
        };
    }
    let plain = |container, content| Colors {
        container,
        content,
        outline: None,
    };
    match (kind, selected) {
        (Kind::Filled, None | Some(true)) => plain(Some(scheme.filled), scheme.on_filled),
        (Kind::Filled, Some(false)) => {
            plain(Some(scheme.surface_container), scheme.on_surface_variant)
        }
        (Kind::Tonal, None | Some(false)) => plain(
            Some(scheme.secondary_container),
            scheme.on_secondary_container,
        ),
        (Kind::Tonal, Some(true)) => plain(Some(scheme.secondary), scheme.on_secondary),
        (Kind::Outlined, None | Some(false)) => Colors {
            container: None,
            content: if selected.is_some() {
                scheme.on_surface_variant
            } else {
                scheme.primary
            },
            outline: Some(scheme.outline_variant),
        },
        (Kind::Outlined, Some(true)) => {
            plain(Some(scheme.inverse_surface), scheme.inverse_on_surface)
        }
        (Kind::Text, _) => plain(None, scheme.primary),
        (Kind::Standard, None | Some(false)) => plain(None, scheme.on_surface_variant),
        // Selected toolbar tools get a tonal container, as in M3 toolbars.
        (Kind::Standard, Some(true)) => plain(
            Some(scheme.secondary_container),
            scheme.on_secondary_container,
        ),
        (Kind::Tab, None | Some(false)) => plain(None, scheme.on_surface_variant),
        (Kind::Tab, Some(true)) => plain(None, scheme.primary),
        (Kind::Row, None | Some(false)) => plain(None, scheme.on_surface_variant),
        (Kind::Row, Some(true)) => plain(
            Some(scheme.secondary_container),
            scheme.on_secondary_container,
        ),
        (Kind::Place, None | Some(false)) => plain(None, scheme.on_surface_variant),
        (Kind::Place, Some(true)) => Colors {
            outline: Some(super::style::picked_outline(scheme, scheme.chrome)),
            ..plain(Some(scheme.tool_sel), scheme.on_surface)
        },
        (Kind::Segment, None | Some(false)) => plain(None, scheme.on_surface_variant),
        (Kind::Segment, Some(true)) => plain(None, scheme.primary),
    }
}

struct State {
    pressed: bool,
    focused: bool,
    /// Focus came from the keyboard, so the focus ring shows.
    focus_visible: bool,
    corner: Spring,
    layer: Spring,
    started: bool,
}

impl State {
    fn new() -> Self {
        Self {
            pressed: false,
            focused: false,
            focus_visible: false,
            corner: Spring::new(0.0, Motion::FAST_SPATIAL).precision(0.1),
            layer: Spring::new(0.0, Motion::FAST_EFFECTS).precision(0.002),
            started: false,
        }
    }

    fn moving(&self) -> bool {
        !self.corner.is_settled() || !self.layer.is_settled()
    }
}

impl Focusable for State {
    fn is_focused(&self) -> bool {
        self.focused
    }

    fn focus(&mut self) {
        self.focused = true;
        self.focus_visible = true;
    }

    fn unfocus(&mut self) {
        self.focused = false;
        self.focus_visible = false;
    }
}

impl<'a, Message: Clone + 'a> Widget<Message, Theme, iced::Renderer> for Built<'a, Message> {
    crate::delegate_widget!(self.content, Message => children, diff);

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::new())
    }

    fn size(&self) -> iced::Size<Length> {
        iced::Size::new(self.look.width, Length::Fixed(self.look.height))
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let height = self.look.height;
        let padding = if self.look.icon_only {
            0.0
        } else if self.look.kind == Kind::Tab {
            TAB_PADDING
        } else if self.look.kind == Kind::Segment {
            SEGMENT_PADDING
        } else {
            self.look.size.padding()
        };
        let content_limits = limits
            .height(height)
            .shrink(Padding::from([0.0, padding]))
            .loose();
        let content =
            self.content
                .as_widget_mut()
                .layout(&mut tree.children[0], renderer, &content_limits);
        let content_size = content.size();
        let natural = if self.look.icon_only {
            height
        } else {
            content_size.width + 2.0 * padding
        };
        let size = limits.resolve(
            self.look.width,
            Length::Fixed(height),
            iced::Size::new(natural, height),
        );
        let x = if matches!(self.look.kind, Kind::Row | Kind::Place) {
            padding
        } else {
            ((size.width - content_size.width) / 2.0).max(0.0)
        };
        let offset = Vector::new(x, ((size.height - content_size.height) / 2.0).max(0.0));
        layout::Node::with_children(size, vec![content.translate(offset)])
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        if self.enabled() {
            let state = tree.state.downcast_mut::<State>();
            operation.focusable(None, layout.bounds(), state);
        }
        operation.container(None, layout.bounds());
        operation.traverse(&mut |operation| {
            self.content.as_widget_mut().operate(
                &mut tree.children[0],
                layout.children().next().unwrap(),
                renderer,
                operation,
            );
        });
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout.children().next().unwrap(),
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        let bounds = layout.bounds();
        let enabled = self.enabled();
        let state = tree.state.downcast_mut::<State>();
        if !shell.is_event_captured() {
            match event {
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                    if enabled && cursor.is_over(bounds) {
                        state.pressed = true;
                        state.focus_visible = false;
                        shell.capture_event();
                    }
                }
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                    if state.pressed {
                        state.pressed = false;
                        if cursor.is_over(bounds)
                            && let Some(message) = &self.on_press
                        {
                            shell.publish(message.clone());
                        }
                        shell.capture_event();
                    }
                }
                Event::Keyboard(keyboard::Event::KeyPressed {
                    key: keyboard::Key::Named(key::Named::Enter | key::Named::Space),
                    modifiers,
                    repeat,
                    ..
                }) if state.focused && modifiers.is_empty() => {
                    if let Some(message) = &self.on_press {
                        // Holding the key must not press a second time.
                        if !repeat {
                            state.pressed = true;
                            shell.publish(message.clone());
                        }
                        shell.capture_event();
                    }
                }
                Event::Keyboard(keyboard::Event::KeyReleased {
                    key: keyboard::Key::Named(key::Named::Enter | key::Named::Space),
                    ..
                }) if state.focused && state.pressed => {
                    state.pressed = false;
                    shell.capture_event();
                }
                _ => {}
            }
        }

        // Aim the springs at the current state.
        let hovered = enabled && cursor.is_over(bounds);
        let corner = self.look.corner(bounds.height, state.pressed);
        let layer = if !enabled {
            0.0
        } else if state.pressed {
            state_layer::PRESSED
        } else if state.focused && state.focus_visible {
            state_layer::FOCUSED
        } else if hovered && !(self.look.kind == Kind::Segment && self.look.selected == Some(true))
        {
            // The chosen part of a switch is already where a click leads.
            state_layer::HOVERED
        } else {
            0.0
        };
        // A look that changed needs drawing again, even with reduced
        // motion, where the springs jump and so never ask for a frame.
        let changed = state.layer.target != layer || state.corner.target != corner;
        if !state.started {
            state.started = true;
            state.corner.jump_to(corner);
            state.layer.jump_to(layer);
        } else {
            state.corner.go_to(corner);
            state.layer.go_to(layer);
            if changed {
                shell.request_redraw();
            }
        }

        match event {
            Event::Window(window::Event::RedrawRequested(now)) => {
                let corner_moves = state.corner.advance(*now);
                if state.layer.advance(*now) || corner_moves {
                    shell.request_redraw();
                }
            }
            _ if state.moving() => shell.request_redraw(),
            _ => {}
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;
        let state = tree.state.downcast_ref::<State>();
        let scheme = Scheme::of(theme);
        let bounds = layout.bounds();
        let colors = colors(&scheme, self.look.kind, self.look.selected, self.enabled());
        let radius = state.corner.value.clamp(0.0, bounds.height / 2.0);
        let border = Border {
            color: colors.outline.unwrap_or(Color::TRANSPARENT),
            width: if colors.outline.is_some() { 1.0 } else { 0.0 },
            radius: radius.into(),
        };
        if colors.container.is_some() || colors.outline.is_some() {
            renderer.fill_quad(
                Quad {
                    bounds,
                    border,
                    ..Quad::default()
                },
                Background::Color(colors.container.unwrap_or(Color::TRANSPARENT)),
            );
        }
        if state.layer.value > 0.001 {
            // Accent-filled pills darken on hover/press like being pressed
            // rather than washing white text out with a white tint.
            let layer_color = match (self.look.kind, self.look.selected) {
                (Kind::Filled, None | Some(true)) | (Kind::Tonal, Some(true)) => Color::BLACK,
                _ => colors.content,
            };
            renderer.fill_quad(
                Quad {
                    bounds,
                    border: Border {
                        width: 0.0,
                        ..border
                    },
                    ..Quad::default()
                },
                Background::Color(Color {
                    a: state.layer.value,
                    ..layer_color
                }),
            );
        }
        if state.focused && state.focus_visible {
            // A switch's ring stays inside it, clear of the next choice.
            let (out, width) = if self.look.kind == Kind::Segment {
                (0.0, 2.0)
            } else {
                (2.0 + FOCUS_RING / 2.0, FOCUS_RING)
            };
            renderer.fill_quad(
                Quad {
                    bounds: bounds.expand(out),
                    border: Border {
                        color: scheme.secondary,
                        width,
                        radius: (radius + out).into(),
                    },
                    ..Quad::default()
                },
                Background::Color(Color::TRANSPARENT),
            );
        }
        // Content too wide for the button, such as a long label in a
        // narrow sidebar, is cut off at the button's edge.
        let Some(clip) = bounds.intersection(viewport) else {
            return;
        };
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            &renderer::Style {
                text_color: colors.content,
            },
            layout.children().next().unwrap(),
            cursor,
            &clip,
        );
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if self.enabled() && cursor.is_over(layout.bounds()) {
            mouse::Interaction::Idle
        } else {
            mouse::Interaction::default()
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout.children().next().unwrap(),
            renderer,
            viewport,
            translation,
        )
    }
}

/// M3 focus indicator thickness.
const FOCUS_RING: f32 = 3.0;

impl<'a, Message: Clone + 'a> From<Button<'a, Message>> for Element<'a, Message> {
    fn from(button: Button<'a, Message>) -> Self {
        Element::new(button.build())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::advanced::clipboard;
    use iced::advanced::renderer::Headless as _;
    use iced::advanced::widget::operation::{Outcome, focusable};
    use iced_runtime::UserInterface;

    /// Alt+Space opens the window's own menu and a held key repeats: neither
    /// may press the button that has the keyboard, such as one that closes
    /// a file without saving.
    #[test]
    fn a_focused_button_is_pressed_once_and_only_by_the_key_alone() {
        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            super::super::font::TEXT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .unwrap();
        let mut ui = UserInterface::build(
            Element::from(button(Kind::Filled, "Discard").on_press(())),
            iced::Size::new(200.0, 80.0),
            Default::default(),
            &mut renderer,
        );
        // Counts what can be focused, then focuses the next.
        let mut focus: Box<dyn Operation> = Box::new(focusable::focus_next::<()>());
        while let Outcome::Chain(next) = {
            ui.operate(&renderer, focus.as_mut());
            focus.finish()
        } {
            focus = next;
        }
        let mut press = |modifiers, repeat| {
            let mut messages: Vec<()> = Vec::new();
            let space = keyboard::Key::Named(key::Named::Space);
            let _ = ui.update(
                &[Event::Keyboard(keyboard::Event::KeyPressed {
                    key: space.clone(),
                    modified_key: space,
                    physical_key: key::Physical::Code(key::Code::Space),
                    location: keyboard::Location::Standard,
                    modifiers,
                    text: None,
                    repeat,
                })],
                Cursor::Unavailable,
                &mut renderer,
                &mut clipboard::Null,
                &mut messages,
            );
            messages.len()
        };
        assert_eq!(press(keyboard::Modifiers::ALT, false), 0, "Alt+Space");
        assert_eq!(press(keyboard::Modifiers::CTRL, false), 0, "Ctrl+Space");
        assert_eq!(press(keyboard::Modifiers::empty(), false), 1, "Space");
        assert_eq!(press(keyboard::Modifiers::empty(), true), 0, "held Space");
    }
}
