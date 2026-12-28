use super::*;

impl Widget<Event, Theme, Renderer> for LaserOverlay<'_> {
    crate::delegate_widget!(fill);

    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<LaserOverlayState>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(LaserOverlayState::default())
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &iced::Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Event>,
        _viewport: &Rectangle,
    ) {
        use iced::Event::{Mouse, Window};
        let local = tree.state.downcast_mut::<LaserOverlayState>();
        local.sync(self.state.clear_seq, self.state.tail, self.paused);
        local.sync_motion(self.state.gravity);
        let bounds = layout.bounds();
        // A press on the scroll bar's strip, and everything up to
        // its release, belong to the bar, not the Laser.
        // The veil and overlay must agree even if a menu or a change of
        // pane rebuilds the widget tree in the middle of a drag.
        if self.paused
            || matches!(
                event,
                Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            )
        {
            self.state.bar_hold.set(None);
        }
        if let Some(hold) = self.state.bar_hold.get() {
            // Any button: after a firm press on a trackpad (a force click)
            // the force click's release stands in for the ordinary one.
            if matches!(
                event,
                Mouse(mouse::Event::ButtonReleased(_)) | Window(window::Event::Unfocused)
            ) {
                self.state.bar_hold.set(None);
            }
            match event {
                Window(window::Event::RedrawRequested(_)) => {}
                Mouse(mouse::Event::CursorMoved { position })
                    if hold == Hold::Strip && !bounds.contains(*position) =>
                {
                    return;
                }
                Mouse(_) if hold == Hold::Strip => {
                    shell.capture_event();
                    return;
                }
                _ => return,
            }
        }
        if let Some(split) = &self.split {
            let point = match event {
                Mouse(mouse::Event::CursorMoved { position }) => Some(*position),
                Mouse(mouse::Event::ButtonPressed(_) | mouse::Event::ButtonReleased(_)) => {
                    cursor.land().position()
                }
                _ => None,
            };
            if point.is_some_and(|p| bounds.contains(p) && split.control(p)) {
                if matches!(
                    event,
                    Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                ) {
                    self.state.bar_hold.set(Some(Hold::Control));
                }
                local.hide();
                shell.request_redraw();
                return;
            }
        }
        if !self.paused {
            let in_strip = |p: Point| bounds.contains(p) && self.state.over_bar(&self.bars, p);
            let on_grab = |p: Point| {
                self.bars.iter().any(|zone| zone.grab.contains(p)) || self.state.over_inside(p)
            };
            match event {
                Mouse(mouse::Event::CursorMoved { position }) if in_strip(*position) => {
                    if local.over_controls() {
                        local.prune(Instant::now(), self.state.trail_lifetime());
                        shell.request_redraw();
                    }
                    return;
                }
                // A press on the bar goes through to it. Farther in on a page
                // bar's widening zone, a press still reaches the page under
                // the bar, which with the Laser on is the Laser's:
                // take it, so it neither selects text nor starts a stroke.
                // Either way, until it is let go the Laser draws nothing,
                // even once the pointer has left the bar for the page.
                Mouse(mouse::Event::ButtonPressed(button))
                    if cursor.land().position().is_some_and(in_strip) =>
                {
                    let grips = *button == mouse::Button::Left
                        && cursor.land().position().is_some_and(on_grab);
                    local.hide();
                    if *button == mouse::Button::Left {
                        self.state
                            .bar_hold
                            .set(Some(if grips { Hold::Bar } else { Hold::Strip }));
                    }
                    if !grips {
                        shell.capture_event();
                    }
                    shell.request_redraw();
                    return;
                }
                _ => {}
            }
        }
        // A popover can dismiss itself and pass the same press down the stack.
        // Pausing hides the laser, but the document still belongs to it.
        // The page hears every release: a mark begun before the Laser was
        // switched on by its key ends there.
        let page_gesture = match event {
            Mouse(mouse::Event::ButtonPressed(_)) => {
                cursor.land().position().is_none_or(|p| bounds.contains(p))
            }
            Mouse(mouse::Event::CursorMoved { position }) => bounds.contains(*position),
            _ => false,
        };
        // The PDF and image canvases normally arm native pinch zoom on hover.
        // They do not see a move consumed here, so retain that routing.
        if page_gesture && let Mouse(mouse::Event::CursorMoved { position }) = event {
            let zooms = self.pinch_zoom && cursor.is_over(bounds);
            winit::platform::pinch::set_zooms_at((*position).into(), zooms);
        }
        if page_gesture {
            if let Some(split) = &self.split {
                split.pointed.note(event, cursor.position());
            }
            shell.capture_event();
        }
        if self.paused {
            return;
        }
        let lifetime = self.state.trail_lifetime();
        let origin = Vector::new(bounds.x, bounds.y);
        match event {
            Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let Some(pos) = cursor.position_in(bounds) else {
                    return;
                };
                let now = Instant::now();
                local.flight = None;
                local.cursor = Some(pos);
                local.last_inside = Some(pos);
                local.dragging = true;
                if self.state.tail {
                    local.wake.clear();
                    local.trail.push(pos, now, true);
                }
                local.push_wake(pos, now);
                shell.request_redraw();
            }
            Mouse(mouse::Event::CursorMoved { position }) => {
                let now = Instant::now();
                if bounds.contains(*position) {
                    let pos = *position - origin;
                    local.cursor = Some(pos);
                    local.last_inside = Some(pos);
                    if let Some(flight) = &mut local.flight {
                        flight.attract(pos, now);
                    } else {
                        local.push_wake(pos, now);
                    }
                    if local.dragging && self.state.tail {
                        local.trail.push(pos, now, false);
                    }
                    local.prune(now, lifetime);
                    // Repaint without rebuilding the document view.
                    shell.request_redraw();
                } else if local.over_controls() {
                    local.prune(now, lifetime);
                    shell.request_redraw();
                }
            }
            Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if local.dragging => {
                local.dragging = false;
                shell.capture_event();
                shell.request_redraw();
            }
            Mouse(mouse::Event::CursorLeft) => {
                local.leave_window(Instant::now(), bounds.size(), self.state.gravity);
                shell.request_redraw();
            }
            Window(window::Event::Unfocused) if local.dragging => {
                // A release in a different window may never reach us.
                local.dragging = false;
                shell.request_redraw();
            }
            Window(window::Event::RedrawRequested(now))
                if local.flight.is_some() || !local.trail.is_empty() || !local.wake.is_empty() =>
            {
                local.animate(*now, bounds.size(), self.state.dot_radius());
                local.prune(*now, lifetime);
                if local.flight.is_some_and(|f| f.moving())
                    || !local.trail.is_empty()
                    || !local.wake.is_empty()
                {
                    shell.request_redraw();
                }
            }
            // A native pinch is a Command-wheel. Leave it to the document
            // scrollable underneath, which consumes locked zoom before any
            // axis can move and reports the block to the owning pane.
            _ => {}
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        #[cfg(any(test, feature = "test-support"))]
        if let Some(demo) = &self.state.demo {
            let wake = &demo.wake;
            self.paint(
                renderer,
                bounds,
                &demo.trail,
                wake,
                demo.dot,
                false,
                0.,
                demo.now,
            );
            return;
        }
        let local = tree.state.downcast_ref::<LaserOverlayState>();
        if self.paused || local.seen_clear_seq != self.state.clear_seq {
            return;
        }
        let wake: Vec<_> = local.wake.iter().copied().collect();
        self.paint(
            renderer,
            bounds,
            &local.trail,
            &wake,
            local.dot(),
            local.dragging,
            local.flight.map_or(0., |flight| flight.squash),
            Instant::now(),
        );
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        _layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        // Over a scroll bar too: `veil` shows the pointer there, from
        // outside the stack.
        // Return `None` so Iced's `Stack` does not levitate the cursor over the
        // scrollable underneath (keeping wheel scrolling and pinch-zoom native).
        // `PageCanvas` (PDF) and `laser::veil` (Markdown, Photo, SVG) hide the
        // OS cursor while Laser is active and not paused.
        mouse::Interaction::None
    }
}

impl LaserOverlay<'_> {
    #[expect(
        clippy::too_many_arguments,
        reason = "The live Laser and the picture tests' still one differ in all of these"
    )]
    fn paint(
        &self,
        renderer: &mut Renderer,
        bounds: Rectangle,
        trail: &Trail,
        wake: &[(Point, Instant)],
        dot: Option<Point>,
        dragging: bool,
        squash: f32,
        now: Instant,
    ) {
        if bounds.width <= 0.0 || bounds.height <= 0.0 {
            return;
        }
        let buffers = build_strokes_mesh(
            trail.iter(),
            wake,
            dot,
            dragging,
            self.state.tail,
            self.state.trail_lifetime(),
            self.state.color,
            self.state.size,
            now,
        );

        let core = core_color(self.state.color);
        let dot_radius = self.state.dot_radius();

        // 1. Single GPU Mesh::Solid draw call for trail + moving orb wake (also
        //    supported in `iced_tiny_skia` software rendering).
        if !buffers.indices.is_empty() {
            renderer.with_layer(bounds, |renderer| {
                renderer.draw_mesh(Mesh::Solid {
                    buffers,
                    transformation: Transformation::translate(bounds.x, bounds.y),
                    clip_bounds: Rectangle::with_size(bounds.size()),
                });
            });
        }

        // A brief squash on a bounce. The usual pointer stays circular.
        if let Some(pos) = dot {
            renderer.with_layer(bounds, |renderer| {
                let d = dot_radius * 2.0;
                let stretch = 1. + 0.28 * squash;
                let border = if relative_luminance(self.state.color) > LIGHT_DOT_LUMINANCE_THRESHOLD
                {
                    let rim = Color::from_rgba(core.r * 0.62, core.g * 0.62, core.b * 0.62, 0.70);
                    iced::border::rounded(dot_radius).width(1.0).color(rim)
                } else {
                    iced::border::rounded(dot_radius)
                };
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: Rectangle::new(
                            Point::new(
                                bounds.x + pos.x - dot_radius * stretch,
                                bounds.y + pos.y + dot_radius - d / stretch,
                            ),
                            Size::new(d * stretch, d / stretch),
                        ),
                        border,
                        ..Default::default()
                    },
                    core,
                );
            });
        }
    }
}

/// Transparent cursor-hiding wrapper for Markdown, Photo, and SVG bodies.
/// Passes every event, layout, draw, and overlay straight through to its child
/// and overrides `mouse_interaction` to `Hidden` only while `enabled` and the
/// cursor is inside `bounds`.
struct CursorVeil<'a, M> {
    content: Element<'a, M>,
    enabled: bool,
    /// Scroll bars, over which the pointer shows as an arrow.
    /// Empty while the Laser is paused.
    bars: Vec<BarZone>,
    /// The Laser, whose press on a bar shows the arrow until it is let go.
    laser: &'a LaserState,
    split: Option<SplitCanvases<'a>>,
}

impl<M> Widget<M, Theme, Renderer> for CursorVeil<'_, M> {
    crate::delegate_widget!(
        self.content,
        M => size, size_hint, children, diff, layout, operate, update, overlay
    );

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.laser.inside.borrow_mut().clear();
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let on_bar = |p| {
            self.bars.iter().any(|zone| zone.over.contains(p))
                || (self.enabled && self.laser.over_inside(p))
        };
        if cursor.position().is_some_and(on_bar)
            || (self.laser.active
                && self.laser.bar_hold.get().is_some()
                && cursor.is_over(layout.bounds()))
        {
            return mouse::Interaction::Idle;
        }
        let on_control = cursor
            .position()
            .is_some_and(|p| self.split.as_ref().is_some_and(|split| split.control(p)));
        if self.enabled && !on_control && cursor.is_over(layout.bounds()) {
            return mouse::Interaction::Hidden;
        }
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }
}

/// Wraps a reading body stack (content + laser overlay) so the system cursor
/// hides cleanly over the document while Laser is active and unpaused, and
/// shows as the arrow over a scroll bar and for the whole of a press on one.
pub fn veil<'a, M: 'a>(
    content: Element<'a, M>,
    enabled: bool,
    bars: Vec<BarZone>,
    laser: &'a LaserState,
    controls: Option<&'a ui::reading::split::Bounds>,
) -> Element<'a, M> {
    Element::new(CursorVeil {
        split: controls.map(Into::into),
        content,
        enabled,
        bars,
        laser,
    })
}

/// Shared transparent laser drawing overlay for PDF, Markdown, Photo, and SVG.
/// `bars` are the scroll bars under it, which it leaves to the pointer.
pub fn overlay_with_pinch_zoom<'a>(
    state: &'a LaserState,
    paused: bool,
    pinch_zoom: bool,
    bars: Vec<BarZone>,
    split: Option<SplitCanvases<'a>>,
) -> Element<'a, Event> {
    if !state.active {
        return space().into();
    }
    Element::new(LaserOverlay {
        state,
        paused,
        pinch_zoom,
        bars,
        split,
    })
}
