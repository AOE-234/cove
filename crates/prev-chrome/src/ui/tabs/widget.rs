use super::*;

impl Widget<StripMessage, Theme, iced::Renderer> for Row<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Pointer>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Pointer::default())
    }

    fn children(&self) -> Vec<Tree> {
        self.children.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.children);
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn iced::advanced::widget::Operation,
    ) {
        for ((child, state), layout) in self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            child
                .as_widget_mut()
                .operate(state, layout, renderer, operation);
        }
    }

    fn size(&self) -> Size<Length> {
        Size::new(Fill, HEIGHT.into())
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let size = limits.resolve(Fill, HEIGHT, Size::ZERO);
        let places = self.places();
        let mut nodes = Vec::with_capacity(self.children.len());
        for (index, (children, states)) in self
            .children
            .chunks_mut(2)
            .zip(tree.children.chunks_mut(2))
            .enumerate()
        {
            if index == self.pills.len() {
                let bounds = self.geometry.plus(Point::ORIGIN);
                nodes.push(place(&mut children[0], &mut states[0], renderer, bounds));
                break;
            }
            // A tab pulled out of the row keeps its parts, out of sight.
            let pill = places[index].map_or_else(
                || rect(-10_000.0, 4.0, self.geometry.pill, PILL_HEIGHT),
                |place| self.geometry.pill(place, Point::ORIGIN),
            );
            nodes.push(place(
                &mut children[0],
                &mut states[0],
                renderer,
                rect(pill.x + 24.0, pill.y, pill.width - 48.0, PILL_HEIGHT),
            ));
            nodes.push(place(
                &mut children[1],
                &mut states[1],
                renderer,
                rect(pill.x + pill.width - 20.0, pill.y + 6.0, 12.0, 12.0),
            ));
        }
        layout::Node::with_children(size, nodes)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let at = bounds.position();
        self.strip.bounds.set(bounds.intersection(viewport));
        let well = bar::tab_well(theme);
        let opacity = self.strip.opacity();
        quad(renderer, bounds, 0.0, well);
        // While a tab is carried, no tab under it lights up as pointed at.
        let carried = self
            .strip
            .drag
            .get()
            .filter(|drag| drag.lifted)
            .map(|drag| drag.doc);
        let hit = if carried.is_some() || self.strip.incoming().is_some() {
            None
        } else {
            self.hit(bounds, cursor)
        };
        let places = self.places();
        let held = self.strip.pressed.get();
        let row = self.geometry.row(at);
        let children: Vec<_> = self
            .children
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .collect();
        if let Some(clip) = row.intersection(viewport) {
            renderer.with_layer(clip, |renderer| {
                // The carried tab is drawn raised above the row, by
                // `overlay`, over the ones sliding aside.
                let edges = self.strip.edges.get() * opacity;
                let order =
                    (0..self.pills.len()).filter(|&index| Some(self.pills[index].doc) != carried);
                for index in order {
                    let pill = &self.pills[index];
                    let Some(place) = places[index] else {
                        continue;
                    };
                    // Laid out at its place; drawn where it has got to.
                    let home = self.geometry.pill(place, at);
                    let bounds = self
                        .strip
                        .drawn(pill.doc)
                        .map_or(home, |drawn| drawn + Vector::new(at.x, at.y));
                    let shift = bounds.x - home.x;
                    let hover = matches!(hit, Some(Hit::Pill(i) | Hit::Close(i)) if i == index);
                    // While a tab is carried, each tab shows where it
                    // begins and ends.
                    if edges > 0.0 && index != self.active {
                        bordered_pill(
                            renderer,
                            bounds,
                            bar::tab_hover(theme, false).scale_alpha(edges),
                            bar::tab_outline(theme).scale_alpha(edges),
                        );
                    }
                    if index == self.active {
                        bordered_pill(
                            renderer,
                            bounds,
                            bar::tab_active(theme).scale_alpha(opacity),
                            bar::tab_outline(theme).scale_alpha(opacity),
                        );
                    }
                    if hover {
                        let press = held == Some(Press::Pill(pill.doc));
                        quad(
                            renderer,
                            bounds,
                            7.0,
                            bar::tab_hover(theme, press).scale_alpha(opacity),
                        );
                    }
                    if hover || index == self.active {
                        let close = close_at(bounds);
                        if hit == Some(Hit::Close(index)) && !pill.closing {
                            let press = held == Some(Press::Close(pill.doc));
                            quad(
                                renderer,
                                close,
                                8.0,
                                bar::tab_hover(theme, press).scale_alpha(opacity),
                            );
                        }
                        cross(
                            renderer,
                            close,
                            bar::ink(theme)
                                .scale_alpha(opacity * if pill.closing { 0.5 } else { 1.0 }),
                        );
                    }
                    let name = if index == self.active {
                        bar::title(theme)
                    } else {
                        bar::ink(theme)
                    };
                    let name = name.scale_alpha(opacity * if pill.closing { 0.5 } else { 1.0 });
                    let shown = Rectangle {
                        x: clip.x - shift,
                        ..clip
                    };
                    renderer.with_translation(Vector::new(shift, 0.0), |renderer| {
                        for (&((widget, state), layout), color) in children
                            [2 * index..2 * index + 2]
                            .iter()
                            .zip([name, bar::accent(theme).scale_alpha(opacity)])
                        {
                            widget.as_widget().draw(
                                state,
                                renderer,
                                theme,
                                &renderer::Style { text_color: color },
                                layout,
                                cursor,
                                &shown,
                            );
                        }
                    });
                    if pill.badge == Badge::Dirty {
                        quad(
                            renderer,
                            rect(bounds.x + bounds.width - 14.0, bounds.y + 9.0, 6.0, 6.0),
                            3.0,
                            bar::accent(theme).scale_alpha(opacity),
                        );
                    }
                }
            });
            let fade_area = rect(row.x, row.y, row.width, HEIGHT - 1.0);
            if (self.geometry.faded_left() || self.geometry.faded_right())
                && let Some(fade_clip) = fade_area.intersection(viewport)
            {
                // Draw edge fades in a subsequent layer above the scrolling row
                // so they cover clipped tab text (which iced renders after quads
                // within the same layer) without touching the 1-pt bottom hairline.
                renderer.with_layer(fade_clip, |renderer| {
                    let width = FADE.min(row.width);
                    if self.geometry.faded_left() {
                        fade(
                            renderer,
                            rect(row.x, row.y, width, HEIGHT - 1.0),
                            well,
                            false,
                        );
                    }
                    if self.geometry.faded_right() {
                        fade(
                            renderer,
                            rect(row.x + row.width - width, row.y, width, HEIGHT - 1.0),
                            well,
                            true,
                        );
                    }
                });
            }
        }
        if hit == Some(Hit::Plus) || self.strip.plus_menu != PlusMenu::Closed {
            quad(
                renderer,
                self.geometry.plus(at),
                7.0,
                bar::tab_hover(
                    theme,
                    held == Some(Press::Plus(self.active_doc()))
                        || self.strip.plus_menu == PlusMenu::Pinned,
                )
                .scale_alpha(opacity),
            );
        }
        if let Some(&((widget, state), layout)) = children.get(2 * self.pills.len()) {
            widget.as_widget().draw(
                state,
                renderer,
                theme,
                &renderer::Style {
                    text_color: bar::ink(theme).scale_alpha(opacity),
                },
                layout,
                cursor,
                viewport,
            );
        }
        quad(
            renderer,
            rect(bounds.x, bounds.y + HEIGHT - 1.0, bounds.width, 1.0),
            0.0,
            bar::scrolled_edge(theme, 1.0),
        );
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, StripMessage>,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let position = cursor.position_over(bounds);
        let was_over = self.strip.over.replace(position.is_some());
        let row = self.geometry.row(bounds.position());
        let hit = self.hit(bounds, cursor);
        let state = tree.state.downcast_mut::<Pointer>();
        if matches!(
            event,
            Event::Window(iced::window::Event::RedrawRequested(_))
        ) {
            // Tabs can slide under a stationary pointer.
            state.hover = hit;
        }
        let mut publish = None;
        // A lifted tab changes the overlay group even when its slot stays
        // None (a direct pull out of the row, or a lost release).
        let drag_layout = || {
            self.strip
                .drag
                .get()
                .filter(|drag| drag.lifted)
                .map(|drag| (drag.pulled, drag.slot))
        };
        let before = drag_layout();
        // The pointer moves with the button up. The Mac sends a move with
        // each release, just before it, when the button already reads up;
        // so this waits for the frame after. If no release came by then, it
        // was lost: the press and any drag end, so nothing follows the
        // pointer and the next release goes where its press did.
        let waiting = self.strip.drag.get().is_some() || self.strip.pressed.get().is_some();
        if matches!(event, Event::Mouse(mouse::Event::CursorMoved { .. }))
            && waiting
            && !left_button_down()
        {
            self.strip.up_seen.set(true);
            shell.request_redraw();
        }
        if matches!(
            event,
            Event::Mouse(mouse::Event::ButtonPressed(_) | mouse::Event::ButtonReleased(_))
        ) {
            self.strip.up_seen.set(false);
        }
        if matches!(
            event,
            Event::Window(iced::window::Event::RedrawRequested(_))
        ) && self.strip.up_seen.take()
            && waiting
            && !left_button_down()
        {
            if let Some(drag) = self.strip.drag.get().filter(|drag| drag.pulled) {
                shell.publish(StripMessage::Carry {
                    doc: drag.doc,
                    at: None,
                    grab: drag.grab,
                });
            }
            self.strip.end_drag();
            shell.request_redraw();
        }
        // Tabs sliding aside for one carried along the row, or home.
        if let Event::Window(iced::window::Event::RedrawRequested(now)) = event
            && self.tick(bounds.position(), *now, shell)
        {
            shell.request_redraw();
        }
        // Another window's tab coming up in its gap, or firming up there.
        if let Event::Window(iced::window::Event::RedrawRequested(now)) = event
            && self.strip.firm_up(*now)
        {
            shell.request_redraw();
        }
        match event {
            Event::Window(iced::window::Event::RedrawRequested(_))
                if self.strip.opacity() < 1.0 =>
            {
                shell.request_redraw();
            }
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                state.modifiers = *modifiers
            }
            Event::Mouse(mouse::Event::CursorMoved { position: moved })
                if self.strip.drag.get().is_some() =>
            {
                if let Some(mut drag) = self.strip.drag.get() {
                    let at = *moved;
                    let was_pulled = drag.pulled;
                    drag.at = at;
                    drag.lifted |= at.distance(drag.from) > LIFT;
                    // In full screen a tab can still fill its own window’s blank pane.
                    drag.pulled = drag.lifted
                        && (self.detach.is_some() || self.strip.defer_selection.get())
                        && beyond_row(bounds, at);
                    // Over its own window, the app decides where it goes.
                    let window =
                        Rectangle::new(Point::ORIGIN, self.detach.unwrap_or(Size::INFINITE));
                    drag.out = drag.pulled && !window.contains(at);
                    // Off the row (in full screen, where nothing is pulled
                    // out), letting go leaves the order as it was.
                    drag.slot = (drag.lifted && !drag.pulled && !beyond_row(bounds, at))
                        .then(|| {
                            let origin = bounds.position();
                            self.slot_at(self.carried_x(&drag, origin), origin)
                        })
                        .flatten();
                    self.strip.drag.set(Some(drag));
                    // Out of the row, the app follows it over its windows,
                    // whose rows open a gap for it; back in, or
                    // let go, they close up.
                    if drag.pulled || was_pulled {
                        publish = Some(StripMessage::Carry {
                            doc: drag.doc,
                            at: drag.pulled.then_some(at),
                            grab: drag.grab,
                        });
                    }
                }
                shell.request_redraw();
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(keyboard::key::Named::Escape),
                ..
            }) if self.strip.drag.get().is_some_and(|drag| drag.lifted) => {
                if let Some(drag) = self.strip.drag.take().filter(|drag| drag.pulled) {
                    publish = Some(StripMessage::Carry {
                        doc: drag.doc,
                        at: None,
                        grab: drag.grab,
                    });
                }
                shell.capture_event();
                shell.request_redraw();
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let now_plus = hit == Some(Hit::Plus);
                if now_plus != state.over_plus {
                    state.over_plus = now_plus;
                    if now_plus && self.strip.plus_menu == PlusMenu::Closed {
                        publish = Some(StripMessage::PlusHover(self.active_doc()));
                    }
                }
                let previous = std::mem::replace(&mut state.hover, hit);
                if previous != hit || was_over != position.is_some() || waiting {
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if position.is_some() => {
                let (x, y, factor) = match *delta {
                    mouse::ScrollDelta::Lines { x, y } => (x, y, 32.0),
                    mouse::ScrollDelta::Pixels { x, y } => (x, y, 1.0),
                };
                let delta = if x.abs() > y.abs() { x } else { y };
                let next =
                    (self.geometry.scroll - delta * factor).clamp(0.0, self.geometry.max_scroll);
                if (next - self.geometry.scroll).abs() > 0.01 {
                    publish = Some(StripMessage::Scroll(self.active_doc(), next));
                }
                shell.capture_event();
            }
            // A new press: any earlier one on the row is over, its release
            // lost, and this press's release is not the row's.
            Event::Mouse(mouse::Event::ButtonPressed(_)) if position.is_none() => {
                self.strip.end_drag();
            }
            Event::Mouse(mouse::Event::ButtonPressed(button)) if position.is_some() => {
                self.strip.end_drag();
                let secondary = *button == mouse::Button::Right || state.modifiers.control();
                if secondary {
                    if let (Some(Hit::Pill(index) | Hit::Close(index)), Some(at)) = (hit, position)
                    {
                        publish = Some(StripMessage::Context(self.pills[index].doc, at));
                    }
                } else if *button == mouse::Button::Left {
                    match hit {
                        Some(Hit::Pill(index)) => {
                            let doc = self.pills[index].doc;
                            self.strip.pressed.set(Some(Press::Pill(doc)));
                            // A tab wholly in view stays under the pointer
                            // when chosen: the row keeps its place rather
                            // than following it.
                            let pill = self.geometry.pill(index, bounds.position());
                            let row = self.geometry.row(bounds.position());
                            let whole = pill.x >= row.x - 0.5
                                && pill.x + pill.width <= row.x + row.width + 0.5;
                            self.strip
                                .kept_scroll
                                .set(whole.then_some((doc, self.geometry.scroll)));
                            if !self.pills[index].closing
                                && let Some(at) = position
                            {
                                let pill = self.geometry.pill(index, bounds.position());
                                self.strip.drag.set(Some(TabDrag {
                                    doc,
                                    from: at,
                                    at,
                                    grab: at - pill.position(),
                                    size: pill.size(),
                                    lifted: false,
                                    pulled: false,
                                    out: false,
                                    slot: None,
                                }));
                            }
                            if !self.strip.defer_selection.get() {
                                publish = Some(StripMessage::Select(doc));
                            }
                        }
                        Some(Hit::Close(index)) if !self.pills[index].closing => {
                            self.strip
                                .pressed
                                .set(Some(Press::Close(self.pills[index].doc)));
                        }
                        Some(Hit::Plus) => {
                            self.strip.pressed.set(Some(Press::Plus(self.active_doc())))
                        }
                        _ => {}
                    }
                }
                shell.capture_event();
                shell.request_redraw();
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let dragged = self.strip.drag.take();
                if let Some(press) = self.strip.pressed.take() {
                    publish = match (hit, press) {
                        (Some(Hit::Pill(index)), Press::Pill(doc))
                            if self.strip.defer_selection.get()
                                && self.pills[index].doc == doc
                                && dragged.is_none_or(|d| !d.lifted) =>
                        {
                            Some(StripMessage::Select(doc))
                        }
                        (Some(Hit::Close(index)), Press::Close(doc))
                            if self.pills[index].doc == doc && !self.pills[index].closing =>
                        {
                            Some(StripMessage::Close(doc))
                        }
                        (Some(Hit::Plus), Press::Plus(doc)) if self.active_doc() == doc => {
                            Some(StripMessage::PlusTogglePin(doc))
                        }
                        _ => None,
                    };
                    shell.capture_event();
                    shell.request_redraw();
                }
                // Let go along the row, over another tab's place: it goes
                // there.
                if let Some(drag) = dragged
                    && drag.lifted
                    && !drag.pulled
                    && let Some(to) = drag.slot
                    && let Some(from) = self.pills.iter().position(|pill| pill.doc == drag.doc)
                    && to != from
                {
                    publish = Some(StripMessage::Reorder { doc: drag.doc, to });
                    shell.capture_event();
                }
                if dragged.is_some_and(|drag| drag.lifted) {
                    shell.request_redraw();
                }
                // Let go away from the row: the app sees where, over which
                // window's row or page, or over none, and takes
                // the tab there or leaves it. A drag that came back to the
                // row ends as its click did.
                if let Some(drag) = dragged
                    && drag.pulled
                    && self.pills.iter().any(|pill| pill.doc == drag.doc)
                {
                    let at = cursor.position().unwrap_or(drag.at);
                    publish = Some(StripMessage::DragOut {
                        doc: drag.doc,
                        from: drag.from,
                        to: at,
                    });
                    shell.capture_event();
                    shell.request_redraw();
                }
            }
            _ => {}
        }
        if drag_layout() != before {
            shell.invalidate_layout();
        }
        if let Some(message) = publish {
            shell.publish(message);
        }
        let row_clip = row.intersection(viewport).unwrap_or_default();
        // While a tab is carried, the tabs under it are not pointed at: no
        // hover card opens over the drag, and one already open
        // closes. They see the pointer again once it is let go.
        let carried = self.strip.drag.get().is_some_and(|drag| drag.lifted);
        for (index, ((child, state), layout)) in self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
            .enumerate()
        {
            let plus = index == self.pills.len() * 2;
            let clip = if plus { *viewport } else { row_clip };
            let cursor = if !carried && cursor.is_over(clip) {
                cursor
            } else {
                mouse::Cursor::Unavailable
            };
            child.as_widget_mut().update(
                state, event, layout, cursor, renderer, clipboard, shell, &clip,
            );
        }
    }

    fn mouse_interaction(
        &self,
        _: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Rectangle,
        _: &iced::Renderer,
    ) -> mouse::Interaction {
        if self.strip.drag.get().is_some_and(|drag| drag.lifted) {
            mouse::Interaction::Grabbing
        } else if self.hit(layout.bounds(), cursor).is_some() {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::None
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, StripMessage, Theme, iced::Renderer>> {
        let row = self.geometry.row(layout.bounds().position());
        let clip = row.intersection(viewport).unwrap_or_default();
        let ghost = self
            .strip
            .drag
            .get()
            .filter(|drag| drag.pulled)
            .and_then(|drag| {
                let pill = self.pills.iter().find(|pill| pill.doc == drag.doc)?;
                let label =
                    self.strip
                        .label(pill, (drag.size.width - 48.0).max(0.0), bar::name_font());
                Some(overlay::Element::new(Box::new(Ghost {
                    strip: self.strip,
                    label,
                })))
            });
        // The tab carried along this row, or another window's tab over the
        // gap opened for it: raised on a soft shadow above the row, which
        // would clip the shadow.
        let origin = layout.bounds().position() + translation;
        let carried = self.carried().map(|drag| drag.doc).and_then(|doc| {
            let pill = self.pills.iter().find(|pill| pill.doc == doc)?.clone();
            Some(vec![(pill, self.strip.drawn(doc)?)])
        });
        // Every tab a window brings, each where it waits.
        let waiting = || {
            let Mode::Incoming(..) = self.mode else {
                return Vec::new();
            };
            let Some(incoming) = self.strip.incoming.borrow().clone() else {
                return Vec::new();
            };
            incoming
                .members()
                .into_iter()
                .filter_map(|(doc, name)| {
                    let drawn = self.strip.drawn(doc)?;
                    let pill = Pill {
                        doc,
                        name,
                        folder: None,
                        closing: false,
                        badge: Badge::None,
                    };
                    Some((pill, drawn))
                })
                .collect()
        };
        let incoming_strength = self.strip.incoming_strength.get();
        let raised: Vec<_> = carried
            .unwrap_or_else(waiting)
            .into_iter()
            .map(|(pill, drawn)| {
                let label =
                    self.strip
                        .label(&pill, (drawn.width - 48.0).max(0.0), bar::name_font());
                let opacity = if self.carried().is_some_and(|drag| drag.doc == pill.doc) {
                    1.0
                } else {
                    incoming_strength
                };
                overlay::Element::new(Box::new(Raised {
                    pill: drawn + Vector::new(origin.x, origin.y),
                    label,
                    opacity,
                }))
            })
            .collect();
        let overlays: Vec<_> = self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
            .enumerate()
            .filter_map(|(index, ((child, state), layout))| {
                let viewport = if index == self.pills.len() * 2 {
                    viewport
                } else {
                    &clip
                };
                child
                    .as_widget_mut()
                    .overlay(state, layout, renderer, viewport, translation)
            })
            .chain(ghost)
            .chain(raised)
            .collect();
        (!overlays.is_empty()).then(|| overlay::Group::with_children(overlays).overlay())
    }
}

fn place(
    child: &mut Element<'_, StripMessage>,
    state: &mut Tree,
    renderer: &iced::Renderer,
    bounds: Rectangle,
) -> layout::Node {
    let size = bounds.size();
    child
        .as_widget_mut()
        .layout(state, renderer, &layout::Limits::new(size, size))
        .move_to(bounds.position())
}

fn quad(
    renderer: &mut iced::Renderer,
    bounds: Rectangle,
    radius: f32,
    color: impl Into<Background>,
) {
    renderer.fill_quad(
        renderer::Quad {
            bounds,
            border: border::rounded(radius),
            ..Default::default()
        },
        color,
    );
}

fn bordered_pill(renderer: &mut iced::Renderer, bounds: Rectangle, fill: Color, outline: Color) {
    renderer.fill_quad(
        renderer::Quad {
            bounds,
            border: Border {
                color: outline,
                width: 1.0,
                radius: 7.0.into(),
            },
            ..renderer::Quad::default()
        },
        fill,
    );
}

fn cross(renderer: &mut iced::Renderer, bounds: Rectangle, ink: Color) {
    let mut frame = canvas::Frame::new(renderer, bounds.size());
    for (from, to) in [
        (Point::new(4.0, 4.0), Point::new(12.0, 12.0)),
        (Point::new(12.0, 4.0), Point::new(4.0, 12.0)),
    ] {
        frame.stroke(
            &canvas::Path::line(from, to),
            canvas::Stroke::default().with_width(1.25).with_color(ink),
        );
    }
    renderer.with_translation(Vector::new(bounds.x, bounds.y), |renderer| {
        renderer.draw_geometry(frame.into_geometry());
    });
}

fn fade(renderer: &mut iced::Renderer, bounds: Rectangle, well: Color, right: bool) {
    let (start, end) = if right {
        (well.scale_alpha(0.0), well)
    } else {
        (well, well.scale_alpha(0.0))
    };
    let gradient = iced::gradient::Linear::new(iced::Radians::PI.0 / 2.0)
        .add_stop(0.0, start)
        .add_stop(1.0, end);
    quad(renderer, bounds, 0.0, Background::Gradient(gradient.into()));
}
