//! A field of one line to type in.
mod cursor;
mod editor;
mod value;

use cursor::Cursor;
use editor::{Editor, Motion};
use value::Value;

use crate::core::alignment;
use crate::core::clipboard::{self, Clipboard};
use crate::core::input_method;
use crate::core::keyboard;
use crate::core::keyboard::key::Named;
use crate::core::layout;
use crate::core::mouse::{self, click};
use crate::core::renderer;
use crate::core::text::paragraph::{self, Paragraph as _};
use crate::core::text::{self, Text};
use crate::core::time::{Duration, Instant};
use crate::core::widget;
use crate::core::widget::operation::{self, Operation};
use crate::core::widget::tree::{self, Tree};
use crate::core::window;
use crate::core::{
    Alignment, Background, Border, Color, Element, Event, InputMethod, Layout,
    Length, Padding, Pixels, Point, Rectangle, Shell, Size, Theme, Vector,
    Widget,
};

use std::borrow::Cow;

/// A field of one line to type in.
pub struct TextInput<
    'a,
    Message,
    Theme = crate::Theme,
    Renderer = crate::Renderer,
> where
    Theme: Catalog,
    Renderer: text::Renderer,
{
    id: Option<widget::Id>,
    placeholder: String,
    value: Value,
    is_secure: bool,
    font: Option<Renderer::Font>,
    width: Length,
    padding: Padding,
    size: Option<Pixels>,
    line_height: text::LineHeight,
    alignment: alignment::Horizontal,
    /// When it differs from that of the text.
    placeholder_alignment: Option<alignment::Horizontal>,
    on_input: Option<Box<dyn Fn(String) -> Message + 'a>>,
    on_submit: Option<Message>,
    class: Theme::Class<'a>,
    last_status: Option<Status>,
}

/// What a secure field shows for each character.
const DOT: &str = "\u{2022}";

/// The room kept for the cursor after the text.
const CURSOR_ROOM: f32 = 5.0;

const BLINK: u128 = 500;

impl<'a, Message, Theme, Renderer> TextInput<'a, Message, Theme, Renderer>
where
    Message: Clone,
    Theme: Catalog,
    Renderer: text::Renderer,
{
    /// A field that shows `value`, or `placeholder` while that is empty.
    pub fn new(placeholder: &str, value: &str) -> Self {
        TextInput {
            id: None,
            placeholder: String::from(placeholder),
            value: Value::new(String::from(value)),
            is_secure: false,
            font: None,
            width: Length::Fill,
            padding: Padding::new(5.0),
            size: None,
            line_height: text::LineHeight::default(),
            alignment: alignment::Horizontal::Left,
            placeholder_alignment: None,
            on_input: None,
            on_submit: None,
            class: Theme::default(),
            last_status: None,
        }
    }

    /// Sets the [`widget::Id`] of the [`TextInput`].
    pub fn id(mut self, id: impl Into<widget::Id>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Shows dots for what is typed, and lets none of it be copied.
    pub fn secure(mut self, is_secure: bool) -> Self {
        self.is_secure = is_secure;
        self
    }

    /// Sets the message for each change of the text. Without one, nothing
    /// can be typed.
    pub fn on_input(
        mut self,
        on_input: impl Fn(String) -> Message + 'a,
    ) -> Self {
        self.on_input = Some(Box::new(on_input));
        self
    }

    /// Sets the message for Enter.
    pub fn on_submit(self, message: Message) -> Self {
        self.on_submit_maybe(Some(message))
    }

    /// Sets the message for Enter, if `Some`.
    pub fn on_submit_maybe(mut self, on_submit: Option<Message>) -> Self {
        self.on_submit = on_submit;
        self
    }

    /// Sets the font of the [`TextInput`].
    pub fn font(mut self, font: Renderer::Font) -> Self {
        self.font = Some(font);
        self
    }

    /// Sets the width of the [`TextInput`].
    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    /// Sets the [`Padding`] of the [`TextInput`].
    pub fn padding<P: Into<Padding>>(mut self, padding: P) -> Self {
        self.padding = padding.into();
        self
    }

    /// Sets the text size of the [`TextInput`].
    pub fn size(mut self, size: impl Into<Pixels>) -> Self {
        self.size = Some(size.into());
        self
    }

    /// Sets the [`text::LineHeight`] of the [`TextInput`].
    pub fn line_height(
        mut self,
        line_height: impl Into<text::LineHeight>,
    ) -> Self {
        self.line_height = line_height.into();
        self
    }

    /// Sets the horizontal alignment of the [`TextInput`].
    pub fn align_x(
        mut self,
        alignment: impl Into<alignment::Horizontal>,
    ) -> Self {
        self.alignment = alignment.into();
        self
    }

    /// Sets where the placeholder sits, apart from the text: in a right to
    /// left interface on the right, while the cursor of an empty field
    /// follows the language typed in.
    pub fn placeholder_align(
        mut self,
        alignment: impl Into<alignment::Horizontal>,
    ) -> Self {
        self.placeholder_alignment = Some(alignment.into());
        self
    }

    /// Sets the style of the [`TextInput`].
    #[must_use]
    pub fn style(mut self, style: impl Fn(&Theme, Status) -> Style + 'a) -> Self
    where
        Theme::Class<'a>: From<StyleFn<'a, Theme>>,
    {
        self.class = (Box::new(style) as StyleFn<'a, Theme>).into();
        self
    }

    /// Lays out the letters, in a box of this height.
    fn shape(
        &self,
        state: &mut State<Renderer::Paragraph>,
        renderer: &Renderer,
        height: f32,
    ) {
        let shown = if self.is_secure {
            Cow::Owned(DOT.repeat(self.value.len()))
        } else {
            Cow::Borrowed(self.value.as_str())
        };
        let text = |content| Text {
            content,
            bounds: Size::new(f32::INFINITY, height),
            size: self.size.unwrap_or_else(|| renderer.default_size()),
            line_height: self.line_height,
            font: self.font.unwrap_or_else(|| renderer.default_font()),
            align_x: text::Alignment::Default,
            align_y: alignment::Vertical::Center,
            shaping: text::Shaping::Advanced,
            wrapping: text::Wrapping::default(),
        };

        let _ = state.placeholder.update(text(self.placeholder.as_str()));
        let _ = state.value.update(text(shown.as_ref()));
    }

    fn is_right_to_left(&self) -> bool {
        !self.is_secure && self.value.is_right_to_left()
    }

    /// The place in the text nearest to `x` in the window.
    fn place_at(
        &self,
        state: &State<Renderer::Paragraph>,
        bounds: Rectangle,
        x: f32,
    ) -> usize {
        let text = state.value.raw();
        let x = x
            - bounds.x
            - aligned(bounds.width, text.min_width(), self.alignment)
            + state.scroll(&self.value, bounds.width);

        if x <= 0.0 && self.is_right_to_left() {
            // Left of right to left text is its end.
            return self.value.len();
        }

        let byte = text
            .hit_test(Point::new(x, bounds.height / 2.0))
            .map_or(0, text::Hit::cursor);

        if self.is_secure {
            byte / DOT.len()
        } else {
            self.value.place(byte)
        }
    }

    /// What was copied, on one line: a copied line often brings its end
    /// along, and a key or password can come broken in two.
    fn one_line(&self, text: &str) -> String {
        let lines: Vec<_> =
            text.trim_end_matches(['\r', '\n']).lines().collect();

        lines
            .join(if self.is_secure { "" } else { " " })
            .replace('\t', " ")
            .replace(char::is_control, "")
    }

    /// Changes the text and tells of it, unless nothing can be typed.
    fn edit(
        &mut self,
        state: &mut State<Renderer::Paragraph>,
        renderer: &Renderer,
        layout: Layout<'_>,
        shell: &mut Shell<'_, Message>,
        edit: impl FnOnce(&mut Editor<'_>),
    ) {
        let Some(on_input) = &self.on_input else {
            return;
        };

        edit(&mut Editor {
            value: &mut self.value,
            cursor: &mut state.cursor,
        });

        shell.publish(on_input(self.value.as_str().to_owned()));
        shell.capture_event();

        state.show_cursor();
        self.shape(state, renderer, text_bounds(layout).height);
    }

    fn input_method<'b>(
        &self,
        state: &'b State<Renderer::Paragraph>,
        bounds: Rectangle,
    ) -> InputMethod<&'b str> {
        let place = state
            .cursor
            .selection(&self.value)
            .map_or(state.cursor.head(&self.value), |range| range.start);

        let x = (bounds.x + state.x_of(place)).floor()
            - state.scroll(&self.value, bounds.width)
            + aligned(bounds.width, state.value.min_width(), self.alignment);

        InputMethod::Enabled {
            cursor: Rectangle::new(
                Point::new(x, bounds.y),
                Size::new(1.0, bounds.height),
            ),
            purpose: if self.is_secure {
                input_method::Purpose::Secure
            } else {
                input_method::Purpose::Normal
            },
            preedit: state.preedit.as_ref().map(input_method::Preedit::as_ref),
        }
    }
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for TextInput<'_, Message, Theme, Renderer>
where
    Message: Clone,
    Theme: Catalog,
    Renderer: text::Renderer,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State<Renderer::Paragraph>>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::<Renderer::Paragraph>::default())
    }

    fn size(&self) -> Size<Length> {
        Size {
            width: self.width,
            height: Length::Shrink,
        }
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let padding = self.padding.fit(Size::ZERO, limits.max());
        let height = self
            .line_height
            .to_absolute(self.size.unwrap_or_else(|| renderer.default_size()));
        let bounds = limits.width(self.width).shrink(padding).resolve(
            self.width,
            height,
            Size::ZERO,
        );

        self.shape(tree.state.downcast_mut(), renderer, bounds.height);

        layout::Node::with_children(
            bounds.expand(padding),
            vec![
                layout::Node::new(bounds)
                    .move_to(Point::new(padding.left, padding.top)),
            ],
        )
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        _renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let state = tree.state.downcast_mut::<State<Renderer::Paragraph>>();

        operation.text_input(self.id.as_ref(), layout.bounds(), state);
        operation.focusable(self.id.as_ref(), layout.bounds(), state);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State<Renderer::Paragraph>>();
        let bounds = text_bounds(layout);

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(position) = cursor.position_over(layout.bounds()) {
                    let click = mouse::Click::new(
                        position,
                        mouse::Button::Left,
                        state.last_click,
                    );

                    // By what is on the screen, before the field moves its
                    // text to show the cursor.
                    let place = self.place_at(state, bounds, position.x);
                    let before = state.cursor;

                    state.is_dragging = None;
                    state.cursor = match click.kind() {
                        click::Kind::Single => {
                            state.is_dragging = Some(Drag::Letters);

                            if state.is_shift_held {
                                Cursor::select(
                                    state.cursor.anchor(&self.value),
                                    place,
                                )
                            } else {
                                Cursor::at(place)
                            }
                        }
                        click::Kind::Double if !self.is_secure => {
                            state.is_dragging =
                                Some(Drag::Words { anchor: place });

                            let word = self.value.word_at(place);
                            Cursor::select(word.start, word.end)
                        }
                        click::Kind::Double | click::Kind::Triple => {
                            Cursor::select(0, self.value.len())
                        }
                    };

                    state.focus = Some(Focus::now());
                    state.last_click = Some(click);

                    if before != state.cursor {
                        shell.request_redraw();
                    }

                    shell.capture_event();
                } else {
                    state.focus = None;
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                state.is_dragging = None;
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if let Some(drag) = state.is_dragging
                    && let Some(position) = cursor.land().position()
                {
                    let place = self.place_at(state, bounds, position.x);
                    let before = state.cursor;

                    state.cursor = match drag {
                        Drag::Letters => Cursor::select(
                            state.cursor.anchor(&self.value),
                            place,
                        ),
                        Drag::Words { anchor } => {
                            let first = self.value.word_at(anchor);
                            let last = self.value.word_at(place);

                            if place < anchor {
                                Cursor::select(first.end, last.start)
                            } else {
                                Cursor::select(first.start, last.end)
                            }
                        }
                    };

                    state.show_cursor();

                    if before != state.cursor {
                        shell.request_redraw();
                    }

                    shell.capture_event();
                }
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key,
                text,
                modified_key,
                physical_key,
                modifiers,
                ..
            }) if state.focus.is_some() => {
                let is_shortcut = modifiers.command() && !modifiers.alt();

                match key.to_latin(*physical_key).filter(|_| is_shortcut) {
                    Some(key @ ('c' | 'x')) if !self.is_secure => {
                        if key == 'x' && self.on_input.is_none() {
                            return;
                        }

                        if let Some(selection) =
                            state.cursor.selection(&self.value)
                        {
                            clipboard.write(
                                clipboard::Kind::Standard,
                                self.value.select(selection).to_owned(),
                            );

                            if key == 'x' {
                                self.edit(
                                    state,
                                    renderer,
                                    layout,
                                    shell,
                                    |editor| editor.insert(""),
                                );
                            }
                        }

                        shell.capture_event();
                        return;
                    }
                    Some('v') => {
                        let copied = clipboard
                            .read(clipboard::Kind::Standard)
                            .unwrap_or_default();
                        let copied = self.one_line(&copied);

                        // A copied picture has no words to take the place of
                        // those selected.
                        if !copied.is_empty() {
                            self.edit(
                                state,
                                renderer,
                                layout,
                                shell,
                                |editor| editor.insert(&copied),
                            );
                        } else if self.on_input.is_some() {
                            shell.capture_event();
                        }
                        return;
                    }
                    Some('a') => {
                        let before = state.cursor;

                        state.cursor = Cursor::select(0, self.value.len());

                        if before != state.cursor {
                            state.show_cursor();
                            shell.request_redraw();
                        }

                        shell.capture_event();
                        return;
                    }
                    _ => {}
                }

                if let Some(text) = text {
                    if self.on_input.is_none() {
                        return;
                    }

                    // An accent and a letter that do not go together come
                    // as two characters.
                    let typed = text.replace(char::is_control, "");

                    if !typed.is_empty() {
                        self.edit(state, renderer, layout, shell, |editor| {
                            editor.insert(&typed);
                        });
                        return;
                    }
                }

                let keyboard::Key::Named(named) = modified_key else {
                    return;
                };

                // The arrows move the cursor the way they point, which in
                // right to left text is against the reading.
                let backwards = match named {
                    Named::Backspace => true,
                    Named::ArrowLeft => !self.is_right_to_left(),
                    Named::ArrowRight => self.is_right_to_left(),
                    _ => false,
                };
                let motion = match (named, backwards) {
                    (Named::Home, _) => Motion::Start,
                    (Named::End, _) => Motion::End,
                    // Dots do not show where the words are.
                    (_, true) if modifiers.jump() && self.is_secure => {
                        Motion::Start
                    }
                    (_, false) if modifiers.jump() && self.is_secure => {
                        Motion::End
                    }
                    (_, true) if modifiers.jump() => Motion::WordBack,
                    (_, false) if modifiers.jump() => Motion::WordForward,
                    (_, true) => Motion::Back,
                    (_, false) => Motion::Forward,
                };

                match named {
                    Named::Enter => {
                        if let Some(on_submit) = self.on_submit.clone() {
                            shell.publish(on_submit);
                            shell.capture_event();
                        }
                    }
                    Named::Backspace | Named::Delete => {
                        self.edit(state, renderer, layout, shell, |editor| {
                            editor.delete(motion);
                        });
                        return;
                    }
                    Named::Home
                    | Named::End
                    | Named::ArrowLeft
                    | Named::ArrowRight => {
                        let before = state.cursor;

                        Editor {
                            value: &mut self.value,
                            cursor: &mut state.cursor,
                        }
                        .go(motion, modifiers.shift());

                        if before != state.cursor {
                            state.show_cursor();
                            shell.request_redraw();
                        }

                        shell.capture_event();
                    }
                    Named::Escape => {
                        state.focus = None;
                        state.is_dragging = None;

                        shell.capture_event();
                    }
                    _ => {}
                }
            }
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                state.is_shift_held = modifiers.shift();
            }
            Event::InputMethod(input_method::Event::Opened) => {
                state.preedit = Some(input_method::Preedit::new());
                shell.request_redraw();
            }
            Event::InputMethod(input_method::Event::Closed) => {
                state.preedit = None;
                shell.request_redraw();
            }
            Event::InputMethod(input_method::Event::Preedit(
                content,
                selection,
            )) if state.focus.is_some() => {
                state.preedit = Some(input_method::Preedit {
                    content: content.to_owned(),
                    selection: selection.clone(),
                    text_size: self.size,
                });

                shell.request_redraw();
            }
            Event::InputMethod(input_method::Event::Commit(text))
                if state.focus.is_some() =>
            {
                self.edit(state, renderer, layout, shell, |editor| {
                    editor.insert(text);
                });
            }
            Event::Window(window::Event::Unfocused) => {
                if let Some(focus) = &mut state.focus {
                    focus.is_window_focused = false;
                }
            }
            Event::Window(window::Event::Focused) => {
                if state.focus.is_some() {
                    state.focus = Some(Focus::now());
                    shell.request_redraw();
                }
            }
            Event::Window(window::Event::RedrawRequested(now)) => {
                state.scroll = state.scroll(&self.value, bounds.width);

                if let Some(focus) = &mut state.focus {
                    focus.now = *now;

                    if focus.is_window_focused
                        && self.on_input.is_some()
                        && state.cursor.selection(&self.value).is_none()
                    {
                        let shown = (*now - focus.updated_at).as_millis();

                        shell.request_redraw_at(
                            *now + Duration::from_millis(
                                (BLINK - shown % BLINK) as u64,
                            ),
                        );
                    }

                    // Also while another window has the keyboard, so that
                    // composing goes on where it was left.
                    shell.request_input_method(
                        &self.input_method(state, bounds),
                    );
                }
            }
            _ => {}
        }

        let is_hovered = cursor.is_over(layout.bounds());

        let status = if self.on_input.is_none() {
            Status::Disabled
        } else if state.is_focused() {
            Status::Focused { is_hovered }
        } else if is_hovered {
            Status::Hovered
        } else {
            Status::Active
        };

        if let Event::Window(window::Event::RedrawRequested(_)) = event {
            self.last_status = Some(status);
        } else if self
            .last_status
            .is_some_and(|last_status| status != last_status)
        {
            shell.request_redraw();
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State<Renderer::Paragraph>>();
        let bounds = text_bounds(layout);

        let style = theme
            .style(&self.class, self.last_status.unwrap_or(Status::Disabled));

        renderer.fill_quad(
            renderer::Quad {
                bounds: layout.bounds(),
                border: style.border,
                ..renderer::Quad::default()
            },
            style.background,
        );

        let scroll = state.scroll(&self.value, bounds.width);
        let selection = state.cursor.selection(&self.value);

        // By the text, not the placeholder: an empty field on the right has
        // its cursor at the right edge, where typing starts.
        let text_x =
            aligned(bounds.width, state.value.min_width(), self.alignment)
                - scroll;

        let mark = |x: f32, width| renderer::Quad {
            bounds: Rectangle {
                x: x + text_x,
                y: bounds.y,
                width,
                height: bounds.height,
            },
            ..renderer::Quad::default()
        };

        let mark = match (&state.focus, &selection) {
            (Some(focus), Some(range)) if focus.is_window_focused => {
                // The start of right to left text is on the right.
                let start = state.x_of(range.start);
                let end = state.x_of(range.end);

                Some((
                    mark(bounds.x + start.min(end), (end - start).abs()),
                    style.selection,
                ))
            }
            (Some(focus), None)
                if focus.is_cursor_visible() && self.on_input.is_some() =>
            {
                let x = state.x_of(state.cursor.head(&self.value));

                Some((mark((bounds.x + x).floor(), 1.0), style.value))
            }
            _ => None,
        };

        let is_empty = self.value.len() == 0;
        let is_composing = state
            .preedit
            .as_ref()
            .is_some_and(|preedit| !preedit.content.is_empty());

        let (paragraph, x) = if is_empty && !is_composing {
            let placeholder = state.placeholder.raw();
            let alignment =
                self.placeholder_alignment.unwrap_or(self.alignment);

            (
                placeholder,
                aligned(bounds.width, placeholder.min_width(), alignment)
                    - scroll,
            )
        } else {
            (state.value.raw(), text_x)
        };

        let draw = |renderer: &mut Renderer, clip_bounds| {
            if let Some((mark, color)) = mark {
                renderer.fill_quad(mark, color);
            }

            renderer.fill_paragraph(
                paragraph,
                bounds.anchor(
                    paragraph.min_bounds(),
                    Alignment::Start,
                    Alignment::Center,
                ) + Vector::new(x, 0.0),
                if is_empty {
                    style.placeholder
                } else {
                    style.value
                },
                clip_bounds,
            );
        };

        if selection.is_some() {
            renderer.with_layer(bounds, |renderer| draw(renderer, *viewport));
        } else {
            draw(renderer, bounds);
        }
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        if !cursor.is_over(layout.bounds()) {
            mouse::Interaction::default()
        } else if self.on_input.is_none() {
            mouse::Interaction::Idle
        } else {
            mouse::Interaction::Text
        }
    }
}

impl<'a, Message, Theme, Renderer> From<TextInput<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: Clone + 'a,
    Theme: Catalog + 'a,
    Renderer: text::Renderer + 'a,
{
    fn from(
        text_input: TextInput<'a, Message, Theme, Renderer>,
    ) -> Element<'a, Message, Theme, Renderer> {
        Element::new(text_input)
    }
}

/// The state of a [`TextInput`].
#[derive(Debug, Default)]
pub struct State<P: text::Paragraph> {
    value: paragraph::Plain<P>,
    placeholder: paragraph::Plain<P>,
    focus: Option<Focus>,
    is_dragging: Option<Drag>,
    preedit: Option<input_method::Preedit>,
    last_click: Option<mouse::Click>,
    cursor: Cursor,
    /// How far to the left the text was last drawn.
    scroll: f32,
    is_shift_held: bool,
}

#[derive(Debug, Clone, Copy)]
struct Focus {
    updated_at: Instant,
    now: Instant,
    is_window_focused: bool,
}

impl Focus {
    fn now() -> Self {
        let now = Instant::now();

        Self {
            updated_at: now,
            now,
            is_window_focused: true,
        }
    }

    fn is_cursor_visible(&self) -> bool {
        self.is_window_focused
            && ((self.now - self.updated_at).as_millis() / BLINK)
                .is_multiple_of(2)
    }
}

/// What is selected as the pointer moves.
#[derive(Debug, Clone, Copy)]
enum Drag {
    Letters,
    Words { anchor: usize },
}

impl<P: text::Paragraph> State<P> {
    /// Whether what is typed goes to this field.
    pub fn is_focused(&self) -> bool {
        self.focus.is_some()
    }

    /// Lets typing go to this field, after its text.
    pub fn focus(&mut self) {
        self.focus = Some(Focus::now());
        self.move_cursor_to_end();
    }

    /// Lets typing go to this field no longer.
    pub fn unfocus(&mut self) {
        self.focus = None;
    }

    /// Moves the cursor after the text.
    pub fn move_cursor_to_end(&mut self) {
        self.cursor = Cursor::at(usize::MAX);
    }

    /// Starts the blinking of the cursor anew, as it moved.
    fn show_cursor(&mut self) {
        if let Some(focus) = &mut self.focus {
            focus.updated_at = Instant::now();
        }
    }

    /// Where a place in the text is, from its left.
    fn x_of(&self, place: usize) -> f32 {
        self.value
            .raw()
            .grapheme_position(0, place)
            .map_or(0.0, |position| position.x)
    }

    /// How far to the left the text is drawn: just enough for the cursor to
    /// be in sight, from where it was.
    fn scroll(&self, value: &Value, width: f32) -> f32 {
        if self.focus.is_none() {
            return 0.0;
        }

        let cursor = self.x_of(self.cursor.head(value));
        let most = self.value.min_width() + CURSOR_ROOM - width;

        self.scroll
            .min(most)
            .min(cursor)
            .max(cursor + CURSOR_ROOM - width)
            .max(0.0)
    }
}

impl<P: text::Paragraph> operation::Focusable for State<P> {
    fn is_focused(&self) -> bool {
        State::is_focused(self)
    }

    fn focus(&mut self) {
        State::focus(self);
    }

    fn unfocus(&mut self) {
        State::unfocus(self);
    }
}

impl<P: text::Paragraph> operation::TextInput for State<P> {
    fn text(&self) -> &str {
        if self.value.content().is_empty() {
            self.placeholder.content()
        } else {
            self.value.content()
        }
    }

    fn move_cursor_to_front(&mut self) {
        self.move_cursor_to(0);
    }

    fn move_cursor_to_end(&mut self) {
        State::move_cursor_to_end(self);
    }

    fn move_cursor_to(&mut self, position: usize) {
        self.cursor = Cursor::at(position);
    }

    fn select_all(&mut self) {
        self.select_range(0, usize::MAX);
    }

    fn select_range(&mut self, start: usize, end: usize) {
        self.cursor = Cursor::select(start, end);
    }
}

/// The box of the letters within the field.
fn text_bounds(layout: Layout<'_>) -> Rectangle {
    layout.child(0).bounds()
}

/// How far from the left of its box a text of this width starts.
fn aligned(
    width: f32,
    text_width: f32,
    alignment: alignment::Horizontal,
) -> f32 {
    let room = (width - text_width).max(0.0);

    match alignment {
        alignment::Horizontal::Left => 0.0,
        alignment::Horizontal::Center => room / 2.0,
        alignment::Horizontal::Right => room,
    }
}

/// The possible status of a [`TextInput`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// The [`TextInput`] can be interacted with.
    Active,
    /// The [`TextInput`] is being hovered.
    Hovered,
    /// The [`TextInput`] is focused.
    Focused {
        /// Whether the [`TextInput`] is hovered, while focused.
        is_hovered: bool,
    },
    /// The [`TextInput`] cannot be interacted with.
    Disabled,
}

/// The appearance of a text input.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    /// The [`Background`] of the text input.
    pub background: Background,
    /// The [`Border`] of the text input.
    pub border: Border,
    /// The [`Color`] of the placeholder of the text input.
    pub placeholder: Color,
    /// The [`Color`] of the value of the text input.
    pub value: Color,
    /// The [`Color`] of the selection of the text input.
    pub selection: Color,
}

/// The theme catalog of a [`TextInput`].
pub trait Catalog: Sized {
    /// The item class of the [`Catalog`].
    type Class<'a>;

    /// The default class produced by the [`Catalog`].
    fn default<'a>() -> Self::Class<'a>;

    /// The [`Style`] of a class with the given status.
    fn style(&self, class: &Self::Class<'_>, status: Status) -> Style;
}

/// A styling function for a [`TextInput`].
///
/// This is just a boxed closure: `Fn(&Theme, Status) -> Style`.
pub type StyleFn<'a, Theme> = Box<dyn Fn(&Theme, Status) -> Style + 'a>;

impl Catalog for Theme {
    type Class<'a> = StyleFn<'a, Self>;

    fn default<'a>() -> Self::Class<'a> {
        Box::new(default)
    }

    fn style(&self, class: &Self::Class<'_>, status: Status) -> Style {
        class(self, status)
    }
}

/// The default style of a [`TextInput`].
pub fn default(theme: &Theme, status: Status) -> Style {
    let palette = theme.extended_palette();

    let active = Style {
        background: Background::Color(palette.background.base.color),
        border: Border {
            radius: 2.0.into(),
            width: 1.0,
            color: palette.background.strong.color,
        },
        placeholder: palette.secondary.base.color,
        value: palette.background.base.text,
        selection: palette.primary.weak.color,
    };

    match status {
        Status::Active => active,
        Status::Hovered => Style {
            border: Border {
                color: palette.background.base.text,
                ..active.border
            },
            ..active
        },
        Status::Focused { .. } => Style {
            border: Border {
                color: palette.primary.strong.color,
                ..active.border
            },
            ..active
        },
        Status::Disabled => Style {
            background: Background::Color(palette.background.weak.color),
            value: active.placeholder,
            placeholder: palette.background.strongest.color,
            ..active
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Renderer;
    use crate::core::Font;
    use crate::core::renderer::Headless;

    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    const NAME: &str = "A long name of a file, with many words in it.pdf";

    struct Field {
        renderer: Renderer,
        tree: Tree,
        /// What the field says it holds, when the last event changed that.
        said: Vec<String>,
    }

    impl Field {
        fn new() -> Self {
            let renderer = pin!(<Renderer as Headless>::new(
                Font::DEFAULT,
                16.into(),
                Some("tiny-skia")
            ));
            let Poll::Ready(Some(renderer)) =
                renderer.poll(&mut Context::from_waker(Waker::noop()))
            else {
                panic!("nothing to draw with");
            };
            let field = Self::field();

            Self {
                renderer,
                tree: Tree::new(&field as &dyn Widget<String, Theme, Renderer>),
                said: Vec::new(),
            }
        }

        fn field() -> TextInput<'static, String> {
            TextInput::new("", NAME).on_input(|text| text)
        }

        /// Tells the field of `event` and has it drawn, then gives where the
        /// cursor is and how far the text is moved.
        fn after(&mut self, event: Event, x: f32) -> (usize, f32) {
            let mut field = Self::field();
            let limits =
                layout::Limits::new(Size::ZERO, Size::new(120.0, 40.0));
            let node = Widget::layout(
                &mut field,
                &mut self.tree,
                &self.renderer,
                &limits,
            );
            let mut messages = Vec::new();

            for event in [
                event,
                Event::Window(window::Event::RedrawRequested(Instant::now())),
            ] {
                field.update(
                    &mut self.tree,
                    &event,
                    Layout::new(&node),
                    mouse::Cursor::Available(Point::new(x, 10.0)),
                    &self.renderer,
                    &mut clipboard::Null,
                    &mut Shell::new(&mut messages),
                    &node.bounds(),
                );
            }

            let state: &State<<Renderer as text::Renderer>::Paragraph> =
                self.tree.state.downcast_ref();
            self.said = messages;
            (state.cursor.head(&field.value), state.scroll)
        }

        fn press(&mut self, x: f32) -> (usize, f32) {
            let button = mouse::Button::Left;
            let _ = self
                .after(Event::Mouse(mouse::Event::ButtonReleased(button)), x);
            self.after(Event::Mouse(mouse::Event::ButtonPressed(button)), x)
        }

        fn key(&mut self, named: Named) -> (usize, f32) {
            self.keys(keyboard::Key::Named(named), keyboard::Modifiers::empty())
        }

        fn keys(
            &mut self,
            key: keyboard::Key,
            modifiers: keyboard::Modifiers,
        ) -> (usize, f32) {
            self.after(
                Event::Keyboard(keyboard::Event::KeyPressed {
                    modified_key: key.clone(),
                    key,
                    physical_key: keyboard::key::Physical::Unidentified(
                        keyboard::key::NativeCode::Unidentified,
                    ),
                    location: keyboard::Location::Standard,
                    modifiers,
                    text: None,
                    repeat: false,
                }),
                60.0,
            )
        }
    }

    #[test]
    fn a_long_name_stays_where_it_was_pressed() {
        let mut field = Field::new();

        let (middle, scroll) = field.press(60.0);
        assert!(0 < middle && middle < NAME.len());
        assert_eq!(scroll, 0.0);

        let (end, scroll) = field.key(Named::End);
        assert_eq!(end, NAME.len());
        assert!(scroll > 0.0);

        // The text in sight stays while the cursor goes back through it.
        let (place, after) = field.key(Named::ArrowLeft);
        assert_eq!((place, after), (end - 1, scroll));
        let (place, after) = field.press(20.0);
        assert!(middle < place && place < end - 1);
        assert_eq!(after, scroll);

        assert_eq!(field.key(Named::Home), (0, 0.0));
    }

    #[test]
    fn pasting_what_has_no_words_leaves_the_name() {
        let ctrl = |field: &mut Field, key: &str| {
            field.keys(
                keyboard::Key::Character(key.into()),
                keyboard::Modifiers::CTRL,
            )
        };
        let mut field = Field::new();
        let _ = field.press(60.0);
        let (end, _) = ctrl(&mut field, "a");
        assert_eq!(end, NAME.len());

        // The clipboard of these tests has nothing to read.
        assert_eq!(ctrl(&mut field, "v").0, end);
        assert_eq!(field.said, [""; 0]);

        let _ = field.key(Named::Delete);
        assert_eq!(field.said, [""]);
    }
}
