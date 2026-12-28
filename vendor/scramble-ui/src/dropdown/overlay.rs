use super::*;

pub(super) struct Menu<'a, 'b, Message> {
    pub(super) content: &'a mut Element<'b, Pick<Message>>,
    pub(super) tree: &'a mut Tree,
    pub(super) open: &'a mut bool,
    pub(super) presence: &'a Presence,
    /// Asks the app to close the menu, when the app keeps whether it is
    /// open.
    pub(super) on_toggle: Option<OnToggle<Message>>,
    /// The width the widest entry needs.
    pub(super) natural: f32,
    pub(super) anchor: Rectangle,
    pub(super) top_room: f32,
}

impl<Message> Menu<'_, '_, Message> {
    fn close(&mut self, shell: &mut Shell<'_, Message>) {
        match &self.on_toggle {
            Some(on_toggle) => shell.publish(on_toggle(false)),
            None => {
                *self.open = false;
                shell.invalidate_layout();
            }
        }
        shell.request_redraw();
    }
}

impl<Message: Clone> iced_overlay::Overlay<Message, Theme, iced::Renderer>
    for Menu<'_, '_, Message>
{
    fn layout(&mut self, renderer: &iced::Renderer, bounds: Size) -> layout::Node {
        // As wide as the longest item and at least the button, within the
        // window; as tall as its items or the room on the roomier side.
        let width = self.natural.max(self.anchor.width).min(bounds.width).ceil();
        let below = bounds.height - (self.anchor.y + self.anchor.height + GAP);
        let above = self.anchor.y - GAP - self.top_room;
        let limits = layout::Limits::new(
            Size::new(width, 0.0),
            Size::new(width, below.max(above).max(0.0)),
        );
        let node = self
            .content
            .as_widget_mut()
            .layout(self.tree, renderer, &limits);
        let size = node.size();
        let x = if dir::rtl() {
            self.anchor.x + self.anchor.width - size.width
        } else {
            self.anchor.x
        };
        let x = x.min(bounds.width - size.width).max(0.0);
        let y = if size.height <= below || below >= above {
            self.anchor.y + self.anchor.height + GAP
        } else {
            self.anchor.y - GAP - size.height
        };
        node.move_to(Point::new(x, y.max(0.0)))
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: Cursor,
    ) {
        let bounds = layout.bounds();
        self.presence
            .draw(renderer, &Motion::MENU, bounds, |renderer| {
                self.content
                    .as_widget()
                    .draw(self.tree, renderer, theme, style, layout, cursor, &bounds);
            });
    }

    fn operate(
        &mut self,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(self.tree, layout, renderer, operation);
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
    ) {
        let bounds = layout.bounds();
        match event {
            // A press on the button closes the menu through the button.
            Event::Mouse(mouse::Event::ButtonPressed(_))
                if !cursor.is_over(bounds) && !cursor.is_over(self.anchor) =>
            {
                self.close(shell);
                return;
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(keyboard::key::Named::Escape),
                ..
            }) => {
                shell.capture_event();
                self.close(shell);
                return;
            }
            Event::Window(window::Event::Unfocused) => self.close(shell),
            _ => {}
        }
        // The rows' choices, each saying whether it closes the menu.
        let mut picked = Vec::new();
        let mut local = Shell::new(&mut picked);
        self.content.as_widget_mut().update(
            self.tree, event, layout, cursor, renderer, clipboard, &mut local, &bounds,
        );
        let closes = std::cell::Cell::new(false);
        shell.merge(local, |pick: Pick<Message>| {
            closes.set(closes.get() || pick.close);
            pick.message
        });
        if closes.get() {
            self.close(shell);
        }
        // Presses and scrolls stay in the menu; moves go on, so what lies
        // under it, such as the button's tooltip, sees the pointer leave.
        // Keys stay too, or Delete would act on the page under the menu.
        let kept = match event {
            Event::Mouse(
                mouse::Event::ButtonPressed(_)
                | mouse::Event::ButtonReleased(_)
                | mouse::Event::WheelScrolled { .. },
            ) => cursor.is_over(bounds),
            Event::Keyboard(keyboard::Event::KeyPressed { .. }) => true,
            _ => false,
        };
        if kept {
            shell.capture_event();
        }
    }

    fn overlay<'c>(
        &'c mut self,
        layout: Layout<'c>,
        renderer: &iced::Renderer,
    ) -> Option<iced_overlay::Element<'c, Message, Theme, iced::Renderer>> {
        // A row's own overlay, such as a tooltip, sends nothing to close.
        self.content
            .as_widget_mut()
            .overlay(self.tree, layout, renderer, &layout.bounds(), Vector::ZERO)
            .map(|overlay| overlay.map(&|pick: Pick<Message>| pick.message))
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let interaction = self.content.as_widget().mouse_interaction(
            self.tree,
            layout,
            cursor,
            &layout.bounds(),
            renderer,
        );
        // Over a heading or the surface, the pointer is the menu's, not
        // what lies under it.
        if interaction == mouse::Interaction::None && cursor.is_over(layout.bounds()) {
            mouse::Interaction::Idle
        } else {
            interaction
        }
    }
}
