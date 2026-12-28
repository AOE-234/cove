use super::*;

impl<M> iced_overlay::Overlay<M, Theme, iced::Renderer> for Surface<'_, '_, M> {
    fn layout(&mut self, renderer: &iced::Renderer, bounds: Size) -> layout::Node {
        let placement = match self.layer {
            Layer::Menu(ref menu) => menu.placement,
            Layer::Attached(Attachment::Status { overlap }) => {
                return self.status_layout(renderer, bounds, overlap);
            }
            Layer::Attached(Attachment::Hover {
                placement,
                explanation,
            }) => {
                return self.file_layout(renderer, bounds, placement, explanation);
            }
        };
        let limits = match placement {
            Placement::Name { bar_bottom } => {
                // Room for as much of the name as the bar shows above it.
                let wanted = (self.anchor.width + NAME_ACTIONS).max(POPOVER_WIDTH);
                let width = (bounds.width - 2.0 * WINDOW_INSET).clamp(0.0, wanted);
                let max_height =
                    (bounds.height - bar_bottom - POPOVER_BAR_GAP - WINDOW_INSET).max(0.0);
                layout::Limits::new(Size::new(width, 0.0), Size::new(width, max_height))
            }
            Placement::More => layout::Limits::new(Size::ZERO, bounds),
            // A short window scrolls the menu inside its edges.
            Placement::Context(_) | Placement::ContextSubmenu { .. } => layout::Limits::new(
                Size::ZERO,
                Size::new(
                    (bounds.width - 2. * CONTEXT_MARGIN).max(0.),
                    (bounds.height - 2. * CONTEXT_MARGIN).max(0.),
                ),
            ),
            Placement::MarkupMore => {
                let top = self.anchor.y + self.anchor.height + POPOVER_BAR_GAP;
                layout::Limits::new(
                    Size::ZERO,
                    Size::new(bounds.width, (bounds.height - top - 8.).max(0.)),
                )
            }
            Placement::DocumentMore => layout::Limits::new(
                Size::ZERO,
                Size::new(bounds.width, (bounds.height - 66.).max(0.)),
            ),
            Placement::ToolCard => layout::Limits::new(
                Size::ZERO,
                Size::new((bounds.width - 8.).max(0.), (bounds.height - 64.).max(0.)),
            ),
            Placement::Search { top } => layout::Limits::new(
                Size::ZERO,
                Size::new(bounds.width, (bounds.height - top - 8.).max(0.)),
            ),
            Placement::Submenu { width, inset, .. } => {
                // All first-level menus fit to the left of More even at
                // 420 points. Nested recents use the next column when it
                // fits, and share the left column on a small screen.
                let available = if inset >= 9. {
                    (self.anchor.x - inset + OVERLAP).max(162.)
                } else {
                    width
                };
                let width = width.min(available).min((bounds.width - 16.).max(0.));
                let height = (bounds.height - super::super::document::HEIGHT - 10.).max(0.);
                layout::Limits::new(Size::new(width, 0.), Size::new(width, height))
            }
            Placement::AnchoredCenter { width } | Placement::BelowEnd { width } => {
                let width = width.min((bounds.width - 16.).max(0.));
                layout::Limits::new(
                    Size::new(width, 0.),
                    Size::new(width, (bounds.height - 66.).max(0.)),
                )
            }
        };
        let mut node = self
            .content
            .as_widget_mut()
            .layout(self.tree, renderer, &limits);
        // Measure first. Only reverse the rows when the menu opens upward,
        // and only shrink a flyout if neither side of its parent has room.
        let size = node.size();
        let max_x = (bounds.width - size.width).max(0.);
        let max_y = (bounds.height - size.height).max(0.);
        let mut reverse = false;
        let mut height = size.height;
        let position = match placement {
            // On the Retina pixel grid, so its outline is as crisp under
            // every reader's name wherever the name falls.
            Placement::Name { bar_bottom } => Point::new(
                ((self.anchor.x * 2.).round() / 2.)
                    .clamp(WINDOW_INSET, (max_x - WINDOW_INSET).max(WINDOW_INSET)),
                bar_bottom + POPOVER_BAR_GAP,
            ),
            Placement::More => {
                let inset = if bounds.width >= size.width + 16. {
                    8.
                } else {
                    0.
                };
                let right_limit = (max_x - inset).max(inset);
                let x = if crate::ui::dir::rtl() {
                    (self.anchor.x + self.anchor.width - size.width).clamp(inset, right_limit)
                } else {
                    self.anchor.x.clamp(inset, right_limit)
                };
                Point::new(x, below_or_above(self.anchor, &mut height, bounds.height))
            }
            Placement::MarkupMore => Point::new(
                (max_x - 8.).max(0.),
                (self.anchor.y + self.anchor.height + POPOVER_BAR_GAP).min(max_y),
            ),
            Placement::DocumentMore => Point::new((max_x - 8.).max(0.), 58.),
            Placement::Context(point) => {
                let (corner, upward) = context_place(point, size, bounds);
                reverse = upward;
                corner
            }
            Placement::ContextSubmenu { upward, position } => {
                let (area, order) =
                    context_submenu_place(self.anchor, size, bounds, upward, position);
                reverse = order;
                height = area.height;
                area.position()
            }
            Placement::Search { top } => Point::new(self.anchor.x.clamp(0., max_x), top),
            Placement::ToolCard => {
                // A full palette can be wider than the free column. When
                // possible, clear the clicked row above or below as well.
                let left = self.anchor.x - 9. + OVERLAP - size.width;
                let top = super::super::document::HEIGHT.min(max_y);
                let bottom = (max_y - 6.).max(top);
                let below = self.anchor.y + self.anchor.height;
                let above = self.anchor.y - size.height;
                let y = if left < 0. && below <= bottom {
                    below
                } else if left < 0. && above >= top {
                    above
                } else {
                    self.anchor.y.clamp(top, bottom)
                };
                Point::new(left.clamp(0., max_x), y)
            }
            Placement::Submenu { inset, .. } => {
                let x = self.anchor.x - inset - size.width + OVERLAP;
                let y = self.anchor.y.clamp(
                    super::super::document::HEIGHT.min(max_y),
                    (max_y - 6.).max(super::super::document::HEIGHT.min(max_y)),
                );
                Point::new(x.clamp(0., max_x), y)
            }
            Placement::BelowEnd { .. } => {
                let x = if crate::ui::dir::rtl() {
                    self.anchor.x
                } else {
                    self.anchor.x + self.anchor.width - size.width
                };
                let right_limit = (max_x - 8.).max(0.);
                Point::new(
                    x.clamp(8_f32.min(right_limit), right_limit),
                    below_or_above(self.anchor, &mut height, bounds.height),
                )
            }
            Placement::AnchoredCenter { .. } => {
                let inset = if bounds.width >= size.width + 16. {
                    8.
                } else {
                    0.
                };
                let centered = self.anchor.x + (self.anchor.width - size.width) / 2.0;
                let right_limit = (max_x - inset).max(inset);
                Point::new(
                    centered.clamp(inset, right_limit),
                    below_or_above(self.anchor, &mut height, bounds.height),
                )
            }
        };
        if reverse || height < size.height {
            let previous = UPWARD.replace(reverse);
            node = self.content.as_widget_mut().layout(
                self.tree,
                renderer,
                &limits.max_height(height),
            );
            UPWARD.set(previous);
        }
        node.move_to(position)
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
        let draw = |renderer: &mut iced::Renderer| {
            self.content
                .as_widget()
                .draw(self.tree, renderer, theme, style, layout, cursor, &bounds);
        };
        if let Layer::Menu(menu) = &self.layer
            && let Some(presence) = &menu.state.presence
        {
            presence.draw(renderer, &Look::MENU, bounds, draw);
        } else {
            draw(renderer);
        }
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
        shell: &mut Shell<'_, M>,
    ) {
        let bounds = layout.bounds();
        let menu = match &self.layer {
            Layer::Menu(menu) => menu,
            Layer::Attached(Attachment::Hover { .. }) => return,
            Layer::Attached(Attachment::Status { .. }) => {
                self.content.as_widget_mut().update(
                    self.tree, event, layout, cursor, renderer, clipboard, shell, &bounds,
                );
                return;
            }
        };
        if matches!(
            menu.placement,
            Placement::Submenu { .. } | Placement::ContextSubmenu { .. }
        ) {
            let pinned = matches!(menu.placement, Placement::Submenu { pinned: true, .. });
            let context = matches!(menu.placement, Placement::ContextSubmenu { .. });
            // Bridge the inset between the parent row and the flyout,
            // including a diagonal crossing to the first or last choice.
            let (bridge_x, other_x) = if context && bounds.x >= self.anchor.x + self.anchor.width {
                (bounds.x, self.anchor.x + self.anchor.width)
            } else if context && bounds.x + bounds.width > self.anchor.x {
                // A narrow window stacks the menus with no gap to bridge.
                (self.anchor.x, self.anchor.x)
            } else {
                (bounds.x + bounds.width, self.anchor.x)
            };
            let bridge_top = self.anchor.y.min(bounds.y);
            let bridge_bottom = (self.anchor.y + self.anchor.height).max(bounds.y + bounds.height);
            let bridge = Rectangle {
                x: bridge_x.min(other_x),
                y: bridge_top,
                width: (other_x - bridge_x).abs(),
                height: (bridge_bottom - bridge_top).max(self.anchor.height),
            };
            let bridge = if context {
                stacked_bridge(self.anchor, bounds).unwrap_or(bridge)
            } else {
                bridge
            };
            // Aim takes only the hover: a click or a scroll on the way goes
            // to the menu beneath, handed the real pointer as if this flyout
            // had not answered there.
            if let Event::Mouse(
                mouse::Event::ButtonPressed(_)
                | mouse::Event::ButtonReleased(_)
                | mouse::Event::WheelScrolled { .. },
            ) = event
                && let Some(at) = cursor.position()
                && menu.aimed(at, self.anchor, bounds)
                && let Some(handback) = &menu.beneath.handback
            {
                handback.set(Some(at));
            }
            // A pointer cutting the corner toward the flyout keeps it, and
            // the rows it crosses do not take the hover (see `Aim`).
            let mut aim = menu.state.aim.get();
            let mut lapsed = false;
            // A flyout opens a frame after the pointer reached its row: start
            // the trail there, so a quick diagonal out of the row still counts.
            if aim.last().is_none()
                && let Some(at) = cursor.position()
                && self.anchor.contains(at)
            {
                aim.trail[2] = Some(at);
            }
            match event {
                Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                    if let Some(to) = cursor.position() {
                        // A menu's padding rim holds no row, so it is gap too.
                        let in_gap = context
                            && !bounds.contains(to)
                            && !menu.beneath.surfaces.iter().any(|surface| {
                                surface
                                    .shrink(super::super::document::MENU_INSET)
                                    .contains(to)
                            });
                        if let Some(until) =
                            aim.step(to, self.anchor, bounds, in_gap, iced::time::Instant::now())
                        {
                            shell.request_redraw_at(until);
                        }
                    }
                    // Adjacent right-click rows touch. Use the latest leg
                    // so a vertical turn or a return from inside the child
                    // cannot inherit the approach from an earlier sample.
                    if context {
                        aim.trail[..2].fill(None);
                    }
                }
                Event::Mouse(mouse::Event::CursorLeft) => aim = Aim::default(),
                Event::Window(iced::window::Event::RedrawRequested(now))
                    if aim.until.is_some_and(|until| *now >= until) =>
                {
                    // Stopped on the way: the row beneath gets the hover on
                    // the next frame, and an unpinned flyout closes now.
                    aim.until = None;
                    lapsed = true;
                    shell.request_redraw();
                }
                _ => {}
            }
            menu.state.aim.set(aim);
            if !pinned
                && (lapsed
                    || matches!(
                        event,
                        Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft)
                    ))
                && aim.until.is_none()
                && ![bounds, self.anchor, bridge].into_iter().any(|region| {
                    // Only hover has grace. A press still reaches the real button underneath.
                    // Right-click rows touch. Extending the hover area
                    // upward would swallow the row above, especially in
                    // a menu whose order is reversed.
                    let grace = if context { 0. } else { region.y.clamp(0., 20.) };
                    cursor.is_over(Rectangle {
                        y: region.y - grace,
                        height: region.height + grace,
                        ..region
                    })
                })
            {
                shell.publish((menu.dismiss)(false));
            }
            // A field in a flyout (Markdown text size) must get its
            // keystrokes and focus changes even with the pointer elsewhere.
            // Escape reaches More only when the field did not use it.
            if matches!(
                event,
                Event::Keyboard(_) | Event::Window(iced::window::Event::Unfocused)
            ) {
                self.content.as_widget_mut().update(
                    self.tree, event, layout, cursor, renderer, clipboard, shell, &bounds,
                );
                return;
            }
            // The parent More overlay owns outside presses.
            // Still notify inner MouseAreas with Cursor::Unavailable on outside
            // mouse moves so row hover state resets cleanly instead of getting
            // stuck when returning to Open in New Tab / Open in New Window.
            if !cursor.is_over(bounds) {
                if matches!(
                    event,
                    Event::Mouse(
                        mouse::Event::CursorMoved { .. }
                            | mouse::Event::CursorLeft
                            | mouse::Event::ButtonPressed(_)
                    )
                ) {
                    self.content.as_widget_mut().update(
                        self.tree,
                        event,
                        layout,
                        Cursor::Unavailable,
                        renderer,
                        clipboard,
                        shell,
                        &bounds,
                    );
                }
                return;
            }
        }
        if matches!(menu.placement, Placement::DocumentMore)
            && matches!(
                event,
                Event::Keyboard(keyboard::Event::KeyPressed {
                    key: Key::Named(Named::Escape),
                    ..
                })
            )
        {
            // A focused field cancels its pending value before More handles Escape.
            self.content.as_widget_mut().update(
                self.tree, event, layout, cursor, renderer, clipboard, shell, &bounds,
            );
            if shell.is_event_captured() {
                return;
            }
        }
        if matches!(menu.placement, Placement::Context(_)) {
            // As with a macOS menu, the page beneath neither scrolls nor
            // takes keys while a right-click menu is open, and the menu
            // closes when the window is left.
            match event {
                Event::Window(iced::window::Event::Unfocused) => {
                    shell.publish((menu.dismiss)(false));
                    return;
                }
                Event::Mouse(mouse::Event::WheelScrolled { .. }) if !cursor.is_over(bounds) => {
                    shell.capture_event();
                    return;
                }
                Event::Keyboard(keyboard::Event::KeyPressed { key, .. })
                    if *key != Key::Named(Named::Escape) =>
                {
                    // For the arrows and Return of a `choice_menu`.
                    self.content.as_widget_mut().update(
                        self.tree, event, layout, cursor, renderer, clipboard, shell, &bounds,
                    );
                    shell.capture_event();
                    return;
                }
                _ => {}
            }
        }
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(_)) if !cursor.is_over(bounds) => {
                if !menu.dismissible {
                    shell.capture_event();
                    return;
                }
                let context = matches!(menu.placement, Placement::Context(_));
                if context || !cursor.is_over(self.anchor) {
                    shell.publish((menu.dismiss)(false));
                }
                // As with a macOS menu, the click that closes a right-click
                // menu presses nothing. Another right-click opens the next.
                if context
                    && matches!(
                        event,
                        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                    )
                {
                    shell.capture_event();
                }
                return;
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(Named::Escape),
                ..
            }) => {
                if menu.dismissible {
                    shell.publish((menu.dismiss)(true));
                }
                shell.capture_event();
                return;
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(Named::Tab),
                ..
            }) if matches!(menu.placement, Placement::Name { .. }) => {
                shell.capture_event();
                return;
            }
            _ => {}
        }
        self.content.as_widget_mut().update(
            self.tree, event, layout, cursor, renderer, clipboard, shell, &bounds,
        );
        if let Event::Mouse(_) = event
            && cursor.is_over(bounds)
        {
            shell.capture_event();
        }
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let bounds = layout.bounds();
        if matches!(self.layer, Layer::Attached(Attachment::Hover { .. })) {
            return mouse::Interaction::None;
        }
        let interaction = self
            .content
            .as_widget()
            .mouse_interaction(self.tree, layout, cursor, &bounds, renderer);
        let Layer::Menu(menu) = &self.layer else {
            return interaction;
        };
        // A flyout the pointer is heading for answers over the menus beneath
        // along the way, so they neither highlight nor open the rows it
        // crosses. Clicks and scrolls there still reach them (`update`).
        if cursor
            .position()
            .is_some_and(|at| menu.aimed(at, self.anchor, bounds))
        {
            return interaction.max(mouse::Interaction::Idle);
        }
        if matches!(menu.placement, Placement::ContextSubmenu { .. })
            && stacked_bridge(self.anchor, bounds).is_some_and(|bridge| cursor.is_over(bridge))
        {
            return interaction.max(mouse::Interaction::Idle);
        }
        // Every popover takes the clicks over its surface (see `update`), so
        // it owns the pointer there too, headings, dividers and greyed-out
        // rows included: never what the page beneath asks for.
        claim(interaction, cursor, &[bounds])
    }

    fn overlay<'c>(
        &'c mut self,
        layout: Layout<'c>,
        renderer: &iced::Renderer,
    ) -> Option<iced_overlay::Element<'c, M, Theme, iced::Renderer>> {
        if matches!(self.layer, Layer::Attached(Attachment::Hover { .. })) {
            return None;
        }
        let bounds = layout.bounds();
        self.content
            .as_widget_mut()
            .overlay(self.tree, layout, renderer, &bounds, Vector::ZERO)
    }
}
