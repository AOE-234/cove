//! A view onto something larger than itself. The wheel, fingers on a
//! touchpad, its scroll bars and a closed hand move it.
use crate::container;
use crate::core::border::{self, Border};
use crate::core::keyboard;
use crate::core::layout;
use crate::core::mouse;
use crate::core::overlay;
use crate::core::renderer;
use crate::core::text;
use crate::core::time::{Duration, Instant};
use crate::core::widget;
use crate::core::widget::operation::{self, Operation};
use crate::core::widget::tree::{self, Tree};
use crate::core::window;
use crate::core::{
    Background, Clipboard, Color, Element, Event, InputMethod, Layout, Length,
    Padding, Pixels, Point, Rectangle, Shell, Size, Theme, Vector, Widget,
};

pub use operation::scrollable::{AbsoluteOffset, RelativeOffset};

mod hand;

/// Transfer only the document position into a newly laid out scroller.
/// A horizontal offset hidden while the page fit must not reappear.
pub fn carry_position(before: &Tree, after: &mut Tree, width_fit: bool) {
    let tag = tree::Tag::of::<State>();
    if before.tag == tag && after.tag == tag {
        let old = before.state.downcast_ref::<State>();
        let new = after.state.downcast_mut::<State>();
        new.offset_y = old.offset_y;
        new.offset_x = if width_fit {
            Offset::Absolute(0.0)
        } else {
            old.offset_x
        };
    }
}

/// How far the wheel moves what is under it, in points. The same for what
/// scrolls at once and what Cove scrolls later.
pub fn wheel_distance(
    delta: mouse::ScrollDelta,
    shift: bool,
    speed: f32,
) -> Vector {
    match delta {
        // Shift turns the wheel to scroll sideways.
        mouse::ScrollDelta::Lines { x, y } => {
            let (x, y) = if shift { (y, x) } else { (x, y) };
            Vector::new(-x, -y) * (60.0 * speed)
        }
        // Fingers say which way they go themselves.
        mouse::ScrollDelta::Pixels { x, y } => Vector::new(-x, -y) * speed,
    }
}

/// A view onto something larger than itself.
pub struct Scrollable<
    'a,
    Message,
    Theme = crate::Theme,
    Renderer = crate::Renderer,
> where
    Theme: Catalog,
    Renderer: text::Renderer,
{
    id: Option<widget::Id>,
    width: Length,
    height: Length,
    direction: Direction,
    from_bottom: bool,
    grab_pan: bool,
    content: Element<'a, Message, Theme, Renderer>,
    lock_horizontal: bool,
    lock_vertical: bool,
    split_page: bool,
    lock_zoom: bool,
    wheel_speed: f32,
    initial_offset: AbsoluteOffset,
    on_blocked: Option<Box<dyn Fn() -> Message + 'a>>,
    on_scroll: Option<Box<dyn Fn(Viewport) -> Message + 'a>>,
    class: Theme::Class<'a>,
    last_status: Option<Status>,
}

impl<'a, Message, Theme, Renderer> Scrollable<'a, Message, Theme, Renderer>
where
    Theme: Catalog,
    Renderer: text::Renderer,
{
    /// Creates a new vertical [`Scrollable`].
    pub fn new(
        content: impl Into<Element<'a, Message, Theme, Renderer>>,
    ) -> Self {
        Scrollable {
            id: None,
            width: Length::Shrink,
            height: Length::Shrink,
            direction: Direction::default(),
            from_bottom: false,
            grab_pan: false,
            content: content.into(),
            on_scroll: None,
            lock_horizontal: false,
            lock_vertical: false,
            split_page: false,
            lock_zoom: false,
            wheel_speed: 1.0,
            initial_offset: AbsoluteOffset::default(),
            on_blocked: None,
            class: Theme::default(),
            last_status: None,
        }
        .enclose()
    }

    fn enclose(mut self) -> Self {
        let size_hint = self.content.as_widget().size_hint();

        if self.direction.horizontal().is_none() {
            self.width = self.width.enclose(size_hint.width);
        }

        if self.direction.vertical().is_none() {
            self.height = self.height.enclose(size_hint.height);
        }

        self
    }

    /// Sets the [`Direction`] of the [`Scrollable`].
    pub fn direction(mut self, direction: impl Into<Direction>) -> Self {
        self.direction = direction.into();
        self.enclose()
    }

    /// Sets the [`widget::Id`] of the [`Scrollable`].
    pub fn id(mut self, id: impl Into<widget::Id>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Sets the width of the [`Scrollable`].
    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    /// Sets the height of the [`Scrollable`].
    pub fn height(mut self, height: impl Into<Length>) -> Self {
        self.height = height.into();
        self
    }

    /// Sets a function to call when the [`Scrollable`] is scrolled.
    ///
    /// The function takes the [`Viewport`] of the [`Scrollable`]
    pub fn on_scroll(mut self, f: impl Fn(Viewport) -> Message + 'a) -> Self {
        self.on_scroll = Some(Box::new(f));
        self
    }

    /// Let a document that takes a left press with a closed hand move
    /// this viewport directly. Other gestures stay with the document.
    pub fn grab_pan(mut self) -> Self {
        self.grab_pan = true;
        self
    }

    /// Delegate the page rails to a surrounding split divider. Keep the
    /// original viewport, clipping, wheel handling and programmatic scroll.
    pub fn split_page(mut self, enabled: bool) -> Self {
        self.split_page = enabled;
        self
    }

    /// Set the position of a newly created viewport, before it can report
    /// its first frame. Existing widget state and gestures are unaffected.
    pub fn initial_offset(mut self, offset: AbsoluteOffset) -> Self {
        self.initial_offset = offset;
        self
    }

    /// Restrict direct input, leaving explicit scroll operations available.
    pub fn lock_horizontal(mut self, locked: bool) -> Self {
        self.lock_horizontal = locked;
        self
    }

    /// Restrict direct input, leaving explicit scroll operations available.
    pub fn lock_vertical(mut self, locked: bool) -> Self {
        self.lock_vertical = locked;
        self
    }

    /// Keep the wheel with Ctrl held, and a pinch, which arrives as that,
    /// from what is inside.
    pub fn lock_zoom(mut self, locked: bool) -> Self {
        self.lock_zoom = locked;
        self
    }

    /// Scale what the wheel and a touchpad scroll.
    pub fn wheel_speed(mut self, multiplier: f32) -> Self {
        self.wheel_speed = multiplier;
        self
    }

    /// Notify the owner when direct input hits a lock.
    pub fn on_blocked(mut self, f: impl Fn() -> Message + 'a) -> Self {
        self.on_blocked = Some(Box::new(f));
        self
    }

    /// Measures the vertical position from the bottom, so that a view at
    /// the end of a growing text stays there.
    pub fn anchor_bottom(mut self) -> Self {
        self.from_bottom = true;
        self
    }

    /// Embeds the [`Scrollbar`] into the [`Scrollable`], instead of floating on top of the
    /// content.
    ///
    /// The `spacing` provided will be used as space between the [`Scrollbar`] and the contents
    /// of the [`Scrollable`].
    pub fn spacing(mut self, new_spacing: impl Into<Pixels>) -> Self {
        match &mut self.direction {
            Direction::Horizontal(scrollbar)
            | Direction::Vertical(scrollbar) => {
                scrollbar.spacing = Some(new_spacing.into().0);
            }
            Direction::Both { .. } => {}
        }

        self
    }

    /// Sets the style of this [`Scrollable`].
    #[must_use]
    pub fn style(mut self, style: impl Fn(&Theme, Status) -> Style + 'a) -> Self
    where
        Theme::Class<'a>: From<StyleFn<'a, Theme>>,
    {
        self.class = (Box::new(style) as StyleFn<'a, Theme>).into();
        self
    }

    fn frame(&self, layout: Layout<'_>) -> Frame {
        Frame {
            direction: self.direction,
            from_bottom: self.from_bottom,
            bounds: layout.bounds(),
            content: layout.children().next().unwrap().bounds(),
        }
    }

    fn bars(&self, frame: Frame, state: &State) -> Bars {
        if self.split_page {
            Bars { y: None, x: None }
        } else {
            frame.bars(state)
        }
    }
}

/// The direction of [`Scrollable`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Direction {
    /// Vertical scrolling
    Vertical(Scrollbar),
    /// Horizontal scrolling
    Horizontal(Scrollbar),
    /// Both vertical and horizontal scrolling
    Both {
        /// The properties of the vertical scrollbar.
        vertical: Scrollbar,
        /// The properties of the horizontal scrollbar.
        horizontal: Scrollbar,
    },
}

impl Direction {
    fn horizontal(&self) -> Option<&Scrollbar> {
        match self {
            Self::Horizontal(scrollbar) => Some(scrollbar),
            Self::Both { horizontal, .. } => Some(horizontal),
            Self::Vertical(_) => None,
        }
    }

    fn vertical(&self) -> Option<&Scrollbar> {
        match self {
            Self::Vertical(scrollbar) => Some(scrollbar),
            Self::Both { vertical, .. } => Some(vertical),
            Self::Horizontal(_) => None,
        }
    }
}

impl Default for Direction {
    fn default() -> Self {
        Self::Vertical(Scrollbar::default())
    }
}

/// A scrollbar within a [`Scrollable`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scrollbar {
    width: f32,
    margin: f32,
    scroller_width: f32,
    spacing: Option<f32>,
}

impl Default for Scrollbar {
    fn default() -> Self {
        Self {
            width: 10.0,
            margin: 0.0,
            scroller_width: 10.0,
            spacing: None,
        }
    }
}

impl Scrollbar {
    /// Creates new [`Scrollbar`] for use in a [`Scrollable`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a [`Scrollbar`] with zero width to allow a [`Scrollable`] to scroll without a visible
    /// scroller.
    pub fn hidden() -> Self {
        Self::default().width(0).scroller_width(0)
    }

    /// Sets the scrollbar width of the [`Scrollbar`] .
    pub fn width(mut self, width: impl Into<Pixels>) -> Self {
        self.width = width.into().0.max(0.0);
        self
    }

    /// Sets the scrollbar margin of the [`Scrollbar`] .
    pub fn margin(mut self, margin: impl Into<Pixels>) -> Self {
        self.margin = margin.into().0;
        self
    }

    /// Sets the scroller width of the [`Scrollbar`] .
    pub fn scroller_width(mut self, scroller_width: impl Into<Pixels>) -> Self {
        self.scroller_width = scroller_width.into().0.max(0.0);
        self
    }

    /// Sets whether the [`Scrollbar`] should be embedded in the [`Scrollable`], using
    /// the given spacing between itself and the contents.
    ///
    /// An embedded [`Scrollbar`] will always be displayed, will take layout space,
    /// and will not float over the contents.
    pub fn spacing(mut self, spacing: impl Into<Pixels>) -> Self {
        self.spacing = Some(spacing.into().0);
        self
    }
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for Scrollable<'_, Message, Theme, Renderer>
where
    Theme: Catalog,
    Renderer: text::Renderer,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        let mut state = State::new();
        state.scroll_to(self.initial_offset.into());
        tree::State::new(state)
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        Size {
            width: self.width,
            height: self.height,
        }
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let is_horizontal = self.direction.horizontal().is_some();
        let is_vertical = self.direction.vertical().is_some();

        let mut layout = |beside: f32| {
            layout::padded(
                limits,
                self.width,
                self.height,
                Padding {
                    right: if is_vertical { beside } else { 0.0 },
                    bottom: if is_vertical { 0.0 } else { beside },
                    ..Padding::ZERO
                },
                |limits| {
                    let child_limits = layout::Limits::with_compression(
                        limits.min(),
                        Size::new(
                            if is_horizontal {
                                f32::INFINITY
                            } else {
                                limits.max().width
                            },
                            if is_vertical {
                                f32::INFINITY
                            } else {
                                limits.max().height
                            },
                        ),
                        Size::new(is_horizontal, is_vertical),
                    );

                    self.content.as_widget_mut().layout(
                        &mut tree.children[0],
                        renderer,
                        &child_limits,
                    )
                },
            )
        };

        let (Direction::Vertical(Scrollbar {
            width,
            margin,
            spacing: Some(spacing),
            ..
        })
        | Direction::Horizontal(Scrollbar {
            width,
            margin,
            spacing: Some(spacing),
            ..
        })) = self.direction
        else {
            return layout(0.0);
        };

        let state = tree.state.downcast_mut::<State>();
        let beside = |is_visible: bool| {
            if is_visible {
                width + margin * 2.0 + spacing
            } else {
                0.0
            }
        };

        let status_quo = layout(beside(state.is_scrollbar_visible));
        let view = status_quo.size();
        let content = status_quo.children()[0].size();
        let is_scrollbar_visible = if is_vertical {
            content.height > view.height
        } else {
            content.width > view.width
        };

        if state.is_scrollbar_visible == is_scrollbar_visible {
            status_quo
        } else {
            state.is_scrollbar_visible = is_scrollbar_visible;
            layout(beside(is_scrollbar_visible))
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let frame = self.frame(layout);
        let bounds = frame.bounds;
        let translation = frame.translation(state);

        if self.split_page {
            let mut page = SplitPage {
                height: bounds.height,
                y: translation.y,
                extent: (frame.content.height - bounds.height).max(0.0),
                locked: self.lock_vertical,
                request: None,
            };
            operation.custom(self.id.as_ref(), bounds, &mut page);
            if let Some((gesture, y)) = page.request
                && !self.lock_vertical
                && y.is_finite()
            {
                state.offset_y = Offset::Absolute(y.clamp(0.0, page.extent));
                state.hand.stop_glide();
                state.direct = Some(gesture);
            }
        }

        operation.scrollable(
            self.id.as_ref(),
            bounds,
            frame.content,
            translation,
            state,
        );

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
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let frame = self.frame(layout);
        let bounds = frame.bounds;
        let content = layout.children().next().unwrap();
        let cursor_over_scrollable = cursor.position_over(bounds);

        let bars = self.bars(frame, state);
        let bar_under_mouse = bars.under(cursor);

        // Report a direct move before interpreting a subsequent wheel event.
        // The latter starts with a fresh baseline and no gesture tag.
        if state.direct.is_some() {
            let _ = notify_viewport(state, &self.on_scroll, frame, shell);
            state.direct = None;
        }

        let last_offsets = (state.offset_x, state.offset_y);

        if let Some(last_scrolled) = state.last_scrolled {
            let clear_transaction = match event {
                Event::Mouse(
                    mouse::Event::ButtonPressed(_)
                    | mouse::Event::ButtonReleased(_)
                    | mouse::Event::CursorLeft,
                ) => true,
                Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                    last_scrolled.elapsed() > Duration::from_millis(100)
                }
                // A new modifier starts a new gesture, such as Ctrl and the
                // wheel to zoom, which the content handles.
                Event::Keyboard(keyboard::Event::ModifiersChanged(_)) => true,
                _ => last_scrolled.elapsed() > Duration::from_millis(1500),
            };

            if clear_transaction {
                state.last_scrolled = None;
            }
        }

        let blocked = |shell: &mut Shell<'_, Message>| {
            if let Some(f) = &self.on_blocked {
                shell.publish(f());
            }
            shell.capture_event();
        };
        let allowed = |delta: Vector| {
            Vector::new(
                if self.lock_horizontal { 0.0 } else { delta.x },
                if self.lock_vertical { 0.0 } else { delta.y },
            )
        };
        if self.grab_pan {
            match event {
                Event::Window(window::Event::RedrawRequested(now)) => {
                    if let Some(delta) = state.hand.advance(*now) {
                        state.scroll(frame.align(allowed(delta)), frame);
                        if last_offsets == (state.offset_x, state.offset_y)
                            && delta != Vector::ZERO
                        {
                            state.hand = hand::Hand::default();
                        } else {
                            let _ = notify_viewport(
                                state,
                                &self.on_scroll,
                                frame,
                                shell,
                            );
                            shell.request_redraw();
                        }
                    }
                }
                Event::Mouse(
                    mouse::Event::ButtonPressed(_) | mouse::Event::CursorLeft,
                )
                | Event::Window(
                    window::Event::Unfocused
                    | window::Event::Resized(_)
                    | window::Event::Rescaled(_),
                ) => state.hand = hand::Hand::default(),
                Event::Mouse(mouse::Event::WheelScrolled { .. })
                    if state.hand.dragging()
                        && !state.keyboard_modifiers.command() =>
                {
                    shell.capture_event();
                    return;
                }
                Event::Mouse(mouse::Event::WheelScrolled { .. })
                | Event::Keyboard(keyboard::Event::KeyPressed { .. }) => {
                    state.hand.stop_glide();
                }
                _ => {}
            }
        }
        if self.lock_zoom
            && state.keyboard_modifiers.command()
            && cursor_over_scrollable.is_some()
            && matches!(event, Event::Mouse(mouse::Event::WheelScrolled { .. }))
        {
            blocked(shell);
            return;
        }

        // A new press says that the last release never arrived.
        if matches!(
            event,
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
        ) {
            state.grabbed = None;
        }

        let mut update = || {
            let grab = match (event, state.grabbed, bar_under_mouse) {
                (
                    Event::Mouse(mouse::Event::CursorMoved { .. }),
                    Some((axis, at)),
                    _,
                ) => cursor
                    .land()
                    .position()
                    .zip(bars.on(axis))
                    .map(|(position, bar)| (axis, at, position, bar)),
                (
                    Event::Mouse(mouse::Event::ButtonPressed(
                        mouse::Button::Left,
                    )),
                    None,
                    Some(axis),
                ) => cursor.position().zip(bars.on(axis)).map(
                    |(position, bar)| {
                        (axis, bar.grab(axis, position), position, bar)
                    },
                ),
                _ => None,
            };

            if let Some((axis, at, position, bar)) = grab {
                if match axis {
                    Axis::Y => self.lock_vertical,
                    Axis::X => self.lock_horizontal,
                } {
                    blocked(shell);
                    return;
                }

                let part = bar.part(axis, at, position);
                state.grabbed = Some((axis, at));
                state.scroll_bar_to(axis, part, frame);
                let _ = notify_scroll(state, &self.on_scroll, frame, shell);
                shell.capture_event();
            }

            if state.last_scrolled.is_none()
                || !matches!(
                    event,
                    Event::Mouse(mouse::Event::WheelScrolled { .. })
                )
            {
                let translation = frame.translation(state);

                let cursor = match cursor_over_scrollable {
                    Some(cursor_position) if bar_under_mouse.is_none() => {
                        mouse::Cursor::Available(cursor_position + translation)
                    }
                    _ => cursor.levitate() + translation,
                };

                let had_input_method = shell.input_method().is_enabled();
                let viewport = bounds + translation;

                self.content.as_widget_mut().update(
                    &mut tree.children[0],
                    event,
                    content,
                    cursor,
                    renderer,
                    clipboard,
                    shell,
                    &viewport,
                );

                if self.grab_pan {
                    match event {
                        Event::Mouse(mouse::Event::ButtonReleased(
                            mouse::Button::Left,
                        )) => {
                            if state.hand.release(Instant::now()) {
                                shell.request_redraw();
                            }
                        }
                        Event::Mouse(
                            mouse::Event::ButtonPressed(mouse::Button::Left)
                            | mouse::Event::CursorMoved { .. },
                        ) if state.hand.dragging()
                            || matches!(
                                event,
                                Event::Mouse(mouse::Event::ButtonPressed(_))
                            ) =>
                        {
                            // The canvas decides who owns the press (selection, laser,
                            // crop handles, links, etc.) and can interrupt a held hand.
                            let grabbing =
                                self.content.as_widget().mouse_interaction(
                                    &tree.children[0],
                                    content,
                                    cursor,
                                    &viewport,
                                    renderer,
                                ) == mouse::Interaction::Grabbing;
                            if !grabbing {
                                state.hand = hand::Hand::default();
                            } else if let Event::Mouse(
                                mouse::Event::CursorMoved { position },
                            ) = event
                            {
                                let delta =
                                    state.hand.drag(*position, Instant::now());
                                let movement = allowed(delta);
                                if movement != delta {
                                    blocked(shell);
                                }
                                state.scroll(frame.align(movement), frame);
                                let _ = notify_viewport(
                                    state,
                                    &self.on_scroll,
                                    frame,
                                    shell,
                                );
                                shell.capture_event();
                                return;
                            } else if let Some(origin) = cursor_over_scrollable
                            {
                                state.hand =
                                    hand::Hand::press(origin, Instant::now());
                                shell.request_redraw();
                            }
                        }
                        _ => {}
                    }
                }

                if !had_input_method
                    && let InputMethod::Enabled { cursor, .. } =
                        shell.input_method_mut()
                {
                    *cursor = *cursor - translation;
                }
            }

            if matches!(
                event,
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            ) {
                state.grabbed = None;
                return;
            }

            if shell.is_event_captured() {
                return;
            }

            match event {
                Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                    if cursor_over_scrollable.is_none() {
                        return;
                    }

                    let delta = wheel_distance(
                        *delta,
                        state.keyboard_modifiers.shift(),
                        self.wheel_speed,
                    );
                    let movement = allowed(delta);
                    if movement != delta {
                        blocked(shell);
                        if movement == Vector::ZERO {
                            return;
                        }
                    }
                    state.scroll(frame.align(movement), frame);

                    let has_scrolled =
                        notify_scroll(state, &self.on_scroll, frame, shell);

                    if has_scrolled || state.last_scrolled.is_some() {
                        shell.capture_event();
                    }
                }
                Event::Keyboard(keyboard::Event::ModifiersChanged(
                    modifiers,
                )) => {
                    state.keyboard_modifiers = *modifiers;
                }
                Event::Window(window::Event::RedrawRequested(_)) => {
                    let _ =
                        notify_viewport(state, &self.on_scroll, frame, shell);
                }
                _ => {}
            }
        };

        update();

        let status = if let Some((axis, _)) = state.grabbed {
            Status::Dragged {
                is_horizontal_scrollbar_dragged: axis == Axis::X,
                is_vertical_scrollbar_dragged: axis == Axis::Y,
            }
        } else if cursor_over_scrollable.is_some() {
            Status::Hovered {
                is_horizontal_scrollbar_hovered: bar_under_mouse
                    == Some(Axis::X),
                is_vertical_scrollbar_hovered: bar_under_mouse == Some(Axis::Y),
            }
        } else {
            Status::Active
        };

        if let Event::Window(window::Event::RedrawRequested(_)) = event {
            self.last_status = Some(status);
        }

        if last_offsets != (state.offset_x, state.offset_y)
            || self
                .last_status
                .is_some_and(|last_status| last_status != status)
        {
            shell.request_redraw();
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        defaults: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let frame = self.frame(layout);
        let bounds = frame.bounds;
        let content_layout = layout.children().next().unwrap();

        let Some(visible_bounds) = bounds.intersection(viewport) else {
            return;
        };

        let bars = self.bars(frame, state);
        let translation = frame.translation(state);

        let cursor = match cursor.position_over(bounds) {
            Some(cursor_position) if bars.under(cursor).is_none() => {
                mouse::Cursor::Available(cursor_position + translation)
            }
            _ => mouse::Cursor::Unavailable,
        };

        let style = theme
            .style(&self.class, self.last_status.unwrap_or(Status::Active));

        container::draw_background(renderer, &style.container, bounds);

        let draw_content = |renderer: &mut Renderer| {
            self.content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                defaults,
                content_layout,
                cursor,
                &(visible_bounds + translation),
            );
        };

        if !self.split_page && bars.x.is_none() && bars.y.is_none() {
            draw_content(renderer);
            return;
        }

        renderer.with_layer(visible_bounds, |renderer| {
            renderer.with_translation(
                Vector::new(-translation.x, -translation.y),
                draw_content,
            );
        });

        let corner = match (bars.x, bars.y) {
            (Some(x), Some(y)) => style
                .gap
                .or(style.container.background)
                .filter(|_| y.rail.width > 0.0 && x.rail.height > 0.0)
                .map(|background| {
                    let corner = Rectangle {
                        x: y.rail.x,
                        y: x.rail.y,
                        width: y.rail.width,
                        height: x.rail.height,
                    };
                    (corner, Border::default(), background)
                }),
            _ => None,
        };
        let parts = [
            bars.y.map(|bar| bar.parts(style.vertical_rail)),
            bars.x.map(|bar| bar.parts(style.horizontal_rail)),
        ];
        let mut parts = parts
            .into_iter()
            .flatten()
            .flatten()
            .flatten()
            .chain(corner)
            .peekable();

        // A layer costs a pass of its own, also when nothing shows in it.
        if parts.peek().is_none() {
            return;
        }

        renderer.with_layer(
            Rectangle {
                width: (visible_bounds.width + 2.0).min(viewport.width),
                height: (visible_bounds.height + 2.0).min(viewport.height),
                ..visible_bounds
            },
            |renderer| {
                for (bounds, border, background) in parts {
                    renderer.fill_quad(
                        renderer::Quad {
                            bounds,
                            border,
                            ..renderer::Quad::default()
                        },
                        background,
                    );
                }
            },
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<State>();
        let frame = self.frame(layout);

        if state.grabbed.is_some() {
            return mouse::Interaction::None;
        }

        if self.bars(frame, state).under(cursor).is_some() {
            return mouse::Interaction::AllScroll;
        }

        let translation = frame.translation(state);

        let cursor = match cursor.position_over(frame.bounds) {
            Some(cursor_position) => {
                mouse::Cursor::Available(cursor_position + translation)
            }
            None => cursor.levitate() + translation,
        };

        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout.children().next().unwrap(),
            cursor,
            &(frame.bounds + translation),
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let state = tree.state.downcast_ref::<State>();
        let frame = self.frame(layout);
        let visible_bounds =
            frame.bounds.intersection(viewport).unwrap_or(*viewport);
        let offset = frame.translation(state);

        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout.children().next().unwrap(),
            renderer,
            &visible_bounds,
            translation - offset,
        )
    }
}

impl<'a, Message, Theme, Renderer>
    From<Scrollable<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: 'a + Catalog,
    Renderer: 'a + text::Renderer,
{
    fn from(
        scrollable: Scrollable<'a, Message, Theme, Renderer>,
    ) -> Element<'a, Message, Theme, Renderer> {
        Element::new(scrollable)
    }
}

fn notify_scroll<Message>(
    state: &mut State,
    on_scroll: &Option<Box<dyn Fn(Viewport) -> Message + '_>>,
    frame: Frame,
    shell: &mut Shell<'_, Message>,
) -> bool {
    let notified = notify_viewport(state, on_scroll, frame, shell);
    if notified {
        state.last_scrolled = Some(Instant::now());
    }
    notified
}

fn notify_viewport<Message>(
    state: &mut State,
    on_scroll: &Option<Box<dyn Fn(Viewport) -> Message + '_>>,
    frame: Frame,
    shell: &mut Shell<'_, Message>,
) -> bool {
    let (bounds, content_bounds) = (frame.bounds, frame.content);
    if content_bounds.width <= bounds.width
        && content_bounds.height <= bounds.height
    {
        return false;
    }

    let viewport = Viewport {
        direct: state.direct,
        hand: state.hand.active(),
        offset_x: state.offset_x,
        offset_y: state.offset_y,
        bounds,
        content_bounds,
    };

    // Don't publish redundant viewports to shell
    if let Some(last_notified) = state.last_notified {
        let last = last_notified.absolute_offset();
        let current = viewport.absolute_offset();

        if last_notified.bounds == bounds
            && last_notified.content_bounds == content_bounds
            && (last.x - current.x).abs() <= f32::EPSILON
            && (last.y - current.y).abs() <= f32::EPSILON
        {
            return false;
        }
    }

    state.last_notified = Some(viewport);

    if let Some(on_scroll) = on_scroll {
        shell.publish(on_scroll(viewport));
    }

    true
}

#[derive(Debug, Clone, Copy)]
struct State {
    offset_y: Offset,
    offset_x: Offset,
    /// The scroll bar that the mouse holds, and where along its handle.
    grabbed: Option<(Axis, f32)>,
    hand: hand::Hand,
    keyboard_modifiers: keyboard::Modifiers,
    last_notified: Option<Viewport>,
    direct: Option<u64>,
    last_scrolled: Option<Instant>,
    is_scrollbar_visible: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Axis {
    X,
    Y,
}

impl operation::Scrollable for State {
    fn snap_to(&mut self, offset: RelativeOffset<Option<f32>>) {
        self.hand.stop_glide();

        if let Some(x) = offset.x {
            self.offset_x = Offset::Relative(x.clamp(0.0, 1.0));
        }

        if let Some(y) = offset.y {
            self.offset_y = Offset::Relative(y.clamp(0.0, 1.0));
        }
    }

    fn scroll_to(&mut self, offset: AbsoluteOffset<Option<f32>>) {
        self.hand.stop_glide();
        State::scroll_to(self, offset);
    }

    fn scroll_by(
        &mut self,
        offset: AbsoluteOffset,
        bounds: Rectangle,
        content_bounds: Rectangle,
    ) {
        self.hand.stop_glide();
        self.offset_y
            .move_by(offset.y, bounds.height, content_bounds.height);
        self.offset_x
            .move_by(offset.x, bounds.width, content_bounds.width);
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Offset {
    Absolute(f32),
    Relative(f32),
}

impl Offset {
    fn absolute(self, viewport: f32, content: f32) -> f32 {
        match self {
            Offset::Absolute(absolute) => {
                absolute.min((content - viewport).max(0.0))
            }
            Offset::Relative(percentage) => {
                ((content - viewport) * percentage).max(0.0)
            }
        }
    }

    fn move_by(&mut self, distance: f32, viewport: f32, content: f32) {
        if viewport < content {
            *self = Offset::Absolute(
                (self.absolute(viewport, content) + distance)
                    .clamp(0.0, content - viewport),
            );
        }
    }
}

/// One document viewport exposed only to a split divider operation.
#[derive(Debug, Clone, Copy)]
pub struct SplitPage {
    /// Visible viewport height.
    pub height: f32,
    /// Current vertical offset.
    pub y: f32,
    /// Maximum vertical offset.
    pub extent: f32,
    /// Whether vertical scrolling is locked.
    pub locked: bool,
    /// Optional gesture identifier and target offset.
    pub request: Option<(u64, f32)>,
}

/// The current [`Viewport`] of the [`Scrollable`].
#[derive(Debug, Clone, Copy)]
pub struct Viewport {
    hand: bool,
    direct: Option<u64>,
    offset_x: Offset,
    offset_y: Offset,
    bounds: Rectangle,
    content_bounds: Rectangle,
}

impl Viewport {
    /// Direct hand input, including the release glide.
    pub fn hand_pan(&self) -> bool {
        self.hand
    }

    /// The divider gesture that caused this acknowledgement, if any.
    pub fn direct_gesture(&self) -> Option<u64> {
        self.direct
    }

    /// Returns the [`AbsoluteOffset`] of the current [`Viewport`].
    pub fn absolute_offset(&self) -> AbsoluteOffset {
        AbsoluteOffset {
            x: self
                .offset_x
                .absolute(self.bounds.width, self.content_bounds.width),
            y: self
                .offset_y
                .absolute(self.bounds.height, self.content_bounds.height),
        }
    }

    /// Returns the bounds of the current [`Viewport`].
    pub fn bounds(&self) -> Rectangle {
        self.bounds
    }

    /// Returns the content bounds of the current [`Viewport`].
    pub fn content_bounds(&self) -> Rectangle {
        self.content_bounds
    }
}

impl State {
    fn new() -> Self {
        Self {
            offset_y: Offset::Absolute(0.0),
            offset_x: Offset::Absolute(0.0),
            grabbed: None,
            hand: hand::Hand::default(),
            keyboard_modifiers: keyboard::Modifiers::default(),
            last_notified: None,
            direct: None,
            last_scrolled: None,
            is_scrollbar_visible: true,
        }
    }

    fn scroll(&mut self, delta: Vector, frame: Frame) {
        let (view, content) = (frame.bounds, frame.content);
        self.offset_y.move_by(delta.y, view.height, content.height);
        self.offset_x.move_by(delta.x, view.width, content.width);
    }

    /// Moves to the given part of the way, from 0 to 1.
    fn scroll_bar_to(&mut self, axis: Axis, part: f32, frame: Frame) {
        let (view, content) = (frame.bounds, frame.content);
        *match axis {
            Axis::Y => &mut self.offset_y,
            Axis::X => &mut self.offset_x,
        } = Offset::Relative(part.clamp(0.0, 1.0));

        self.offset_y = Offset::Absolute(
            self.offset_y.absolute(view.height, content.height),
        );
        self.offset_x =
            Offset::Absolute(self.offset_x.absolute(view.width, content.width));
    }

    fn scroll_to(&mut self, offset: AbsoluteOffset<Option<f32>>) {
        if let Some(x) = offset.x {
            self.offset_x = Offset::Absolute(x.max(0.0));
        }

        if let Some(y) = offset.y {
            self.offset_y = Offset::Absolute(y.max(0.0));
        }
    }
}

/// Where the view and what it shows are.
#[derive(Debug, Clone, Copy)]
struct Frame {
    direction: Direction,
    from_bottom: bool,
    bounds: Rectangle,
    content: Rectangle,
}

impl Frame {
    /// A movement of what is shown, as one of the offset.
    fn align(&self, movement: Vector) -> Vector {
        if self.from_bottom {
            Vector::new(movement.x, -movement.y)
        } else {
            movement
        }
    }

    /// How far what is shown is moved, in whole points.
    fn translation(&self, state: &State) -> Vector {
        let (view, content) = (self.bounds, self.content);

        let x = if self.direction.horizontal().is_some() {
            state.offset_x.absolute(view.width, content.width)
        } else {
            0.0
        };
        let y = if self.direction.vertical().is_some() {
            let y = state.offset_y.absolute(view.height, content.height);
            if self.from_bottom {
                ((content.height - view.height).max(0.0) - y).max(0.0)
            } else {
                y
            }
        } else {
            0.0
        };

        Vector::new(x.round(), y.round())
    }

    /// The scroll bars for the sides on which there is more to see.
    fn bars(&self, state: &State) -> Bars {
        let (view, content) = (self.bounds, self.content);
        let translation = self.translation(state);
        let right = view.x + view.width;
        let bottom = view.y + view.height;

        let vertical = self
            .direction
            .vertical()
            .filter(|_| content.height > view.height);
        let horizontal = self
            .direction
            .horizontal()
            .filter(|_| content.width > view.width);

        let y = vertical.map(|bar| {
            // The horizontal bar keeps the corner's height to itself.
            let below = horizontal
                .map_or(0.0, |h| h.width.max(h.scroller_width) + h.margin);
            let whole = bar.width.max(bar.scroller_width) + 2.0 * bar.margin;
            let length = (view.height - below).max(0.0);
            let ratio = view.height / content.height;
            let offset = translation.y * ratio * length / view.height;

            Bar {
                area: Rectangle {
                    x: right - whole,
                    y: view.y,
                    width: whole,
                    height: length,
                },
                rail: Rectangle {
                    x: right - whole / 2.0 - bar.width / 2.0,
                    y: view.y,
                    width: bar.width,
                    height: length,
                },
                handle: Rectangle {
                    x: right - whole / 2.0 - bar.scroller_width / 2.0,
                    y: (view.y + offset).max(0.0),
                    width: bar.scroller_width,
                    height: (length * ratio).max(2.0),
                },
                from_end: self.from_bottom,
            }
        });

        let x = horizontal.map(|bar| {
            let beside = y.map_or(0.0, |y| y.area.width);
            let whole = bar.width.max(bar.scroller_width) + 2.0 * bar.margin;
            let length = (view.width - beside).max(0.0);
            let ratio = view.width / content.width;
            let offset = translation.x * ratio * length / view.width;

            Bar {
                area: Rectangle {
                    x: view.x,
                    y: bottom - whole,
                    width: length,
                    height: whole,
                },
                rail: Rectangle {
                    x: view.x,
                    y: bottom - whole / 2.0 - bar.width / 2.0,
                    width: length,
                    height: bar.width,
                },
                handle: Rectangle {
                    x: (view.x + offset).max(0.0),
                    y: bottom - whole / 2.0 - bar.scroller_width / 2.0,
                    width: (length * ratio).max(2.0),
                    height: bar.scroller_width,
                },
                from_end: false,
            }
        });

        Bars { y, x }
    }
}

struct Bars {
    y: Option<Bar>,
    x: Option<Bar>,
}

impl Bars {
    fn on(&self, axis: Axis) -> Option<Bar> {
        match axis {
            Axis::Y => self.y,
            Axis::X => self.x,
        }
    }

    fn under(&self, cursor: mouse::Cursor) -> Option<Axis> {
        let position = cursor.position()?;
        [Axis::Y, Axis::X].into_iter().find(|axis| {
            self.on(*axis)
                .is_some_and(|bar| bar.area.contains(position))
        })
    }
}

#[derive(Debug, Clone, Copy)]
struct Bar {
    /// Where the mouse takes hold of it.
    area: Rectangle,
    rail: Rectangle,
    handle: Rectangle,
    from_end: bool,
}

impl Bar {
    /// Where along the handle a press holds it: a press beside it brings
    /// its middle there.
    fn grab(&self, axis: Axis, position: Point) -> f32 {
        if !self.handle.contains(position) {
            return 0.5;
        }
        match axis {
            Axis::Y => (position.y - self.handle.y) / self.handle.height,
            Axis::X => (position.x - self.handle.x) / self.handle.width,
        }
    }

    /// How much of the way the handle has gone, from 0 to 1, when it is held
    /// at `at` and the mouse is at `position`.
    fn part(&self, axis: Axis, at: f32, position: Point) -> f32 {
        let (from, way, handle) = match axis {
            Axis::Y => (
                position.y - self.rail.y,
                self.rail.height,
                self.handle.height,
            ),
            Axis::X => {
                (position.x - self.rail.x, self.rail.width, self.handle.width)
            }
        };
        let part = (from - handle * at) / (way - handle);
        if self.from_end { 1.0 - part } else { part }
    }

    /// The rail and the handle, where they can be seen.
    fn parts(
        &self,
        style: Rail,
    ) -> [Option<(Rectangle, Border, Background)>; 2] {
        let clear = Background::Color(Color::TRANSPARENT);
        let shown = |bounds: Rectangle, border: Border, background| {
            let outlined =
                border.color != Color::TRANSPARENT && border.width > 0.0;
            (bounds.width > 0.0
                && bounds.height > 0.0
                && (background != clear || outlined))
                .then_some((bounds, border, background))
        };
        [
            shown(self.rail, style.border, style.background.unwrap_or(clear)),
            shown(
                self.handle,
                style.scroller.border,
                style.scroller.background,
            ),
        ]
    }
}

/// The possible status of a [`Scrollable`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// The [`Scrollable`] can be interacted with.
    Active,
    /// The [`Scrollable`] is being hovered.
    Hovered {
        /// Indicates if the horizontal scrollbar is being hovered.
        is_horizontal_scrollbar_hovered: bool,
        /// Indicates if the vertical scrollbar is being hovered.
        is_vertical_scrollbar_hovered: bool,
    },
    /// The [`Scrollable`] is being dragged.
    Dragged {
        /// Indicates if the horizontal scrollbar is being dragged.
        is_horizontal_scrollbar_dragged: bool,
        /// Indicates if the vertical scrollbar is being dragged.
        is_vertical_scrollbar_dragged: bool,
    },
}

/// The appearance of a scrollable.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    /// The [`container::Style`] of a scrollable.
    pub container: container::Style,
    /// The vertical [`Rail`] appearance.
    pub vertical_rail: Rail,
    /// The horizontal [`Rail`] appearance.
    pub horizontal_rail: Rail,
    /// The [`Background`] of the gap between a horizontal and vertical scrollbar.
    pub gap: Option<Background>,
}

/// The appearance of the scrollbar of a scrollable.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rail {
    /// The [`Background`] of a scrollbar.
    pub background: Option<Background>,
    /// The [`Border`] of a scrollbar.
    pub border: Border,
    /// The appearance of the [`Scroller`] of a scrollbar.
    pub scroller: Scroller,
}

/// The appearance of the scroller of a scrollable.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scroller {
    /// The [`Background`] of the scroller.
    pub background: Background,
    /// The [`Border`] of the scroller.
    pub border: Border,
}

/// The theme catalog of a [`Scrollable`].
pub trait Catalog {
    /// The item class of the [`Catalog`].
    type Class<'a>;

    /// The default class produced by the [`Catalog`].
    fn default<'a>() -> Self::Class<'a>;

    /// The [`Style`] of a class with the given status.
    fn style(&self, class: &Self::Class<'_>, status: Status) -> Style;
}

/// A styling function for a [`Scrollable`].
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

/// The default style of a [`Scrollable`].
pub fn default(theme: &Theme, status: Status) -> Style {
    let palette = theme.extended_palette();

    let rail = |color: Option<Color>| Rail {
        background: Some(palette.background.weak.color.into()),
        border: border::rounded(2),
        scroller: Scroller {
            background: color
                .unwrap_or(palette.background.strongest.color)
                .into(),
            border: border::rounded(2),
        },
    };

    let (color, horizontal, vertical) = match status {
        Status::Active => (palette.primary.base.color, false, false),
        Status::Hovered {
            is_horizontal_scrollbar_hovered,
            is_vertical_scrollbar_hovered,
        } => (
            palette.primary.strong.color,
            is_horizontal_scrollbar_hovered,
            is_vertical_scrollbar_hovered,
        ),
        Status::Dragged {
            is_horizontal_scrollbar_dragged,
            is_vertical_scrollbar_dragged,
        } => (
            palette.primary.base.color,
            is_horizontal_scrollbar_dragged,
            is_vertical_scrollbar_dragged,
        ),
    };

    Style {
        container: container::Style::default(),
        vertical_rail: rail(vertical.then_some(color)),
        horizontal_rail: rail(horizontal.then_some(color)),
        gap: None,
    }
}
