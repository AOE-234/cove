use super::*;

impl<Message> PageCanvas<'_, Message> {
    /// The cursor for markup tools, annotations and form fields.
    fn editing_interaction(&self, x: f32, y: f32) -> Option<mouse::Interaction> {
        let viewer = self.viewer;
        if self.backdrop.is_some() {
            return None;
        }
        if let Some((_, _, handle, _)) = viewer.typing_handle(x, y) {
            return Some(handle_interaction(handle));
        }
        match viewer.edit.tool {
            Tool::Select => {}
            // The text tool holds a box made earlier as the cursor does.
            Tool::TextBox
                if viewer.dragged_handle().is_some() || viewer.text_box_at(x, y).is_some() => {}
            Tool::Highlight(_) => return Some(mouse::Interaction::Text),
            Tool::Eraser => {
                if viewer.layout.hit(x, y).is_some() {
                    return Some(mouse::Interaction::Hidden);
                }
                return Some(mouse::Interaction::Idle);
            }
            Tool::Area => {
                let handle = viewer
                    .dragged_handle()
                    .or_else(|| viewer.area_handle_at(x, y).map(|(_, _, handle, _)| handle));
                return Some(handle.map_or(mouse::Interaction::Crosshair, handle_interaction));
            }
            Tool::Redact => {
                let handle = viewer
                    .dragged_handle()
                    .or_else(|| viewer.redaction_at(x, y).map(|(_, _, handle, _)| handle));
                return Some(match handle {
                    Some(Handle::Body) => mouse::Interaction::Idle,
                    Some(handle) => handle_interaction(handle),
                    None => mouse::Interaction::Crosshair,
                });
            }
            _ => return Some(mouse::Interaction::Crosshair),
        }
        // A drag keeps its pointer, wherever it goes.
        if let Some(handle) = viewer.dragged_handle() {
            return Some(match handle {
                Handle::Body => mouse::Interaction::Idle,
                handle => handle_interaction(handle),
            });
        }
        let per_pixel = 1.0 / super::super::layout::points_to_pixels(viewer.layout.zoom);
        if let Some((page, annotation)) = viewer.selected_annotation() {
            let point = viewer.layout.to_page(page, x, y)?;
            match markup::hit_handle(annotation, point, per_pixel) {
                Some(Handle::Body) if markup::movable(annotation) => {
                    return Some(mouse::Interaction::Idle);
                }
                Some(Handle::Body) | None => {}
                Some(handle) => return Some(handle_interaction(handle)),
            }
        }
        let (page, point) = viewer.layout.hit(x, y)?;
        let markup = viewer.markup.get(&page)?;
        let slop = markup::HIT_SLOP * per_pixel.max(1.0);
        if markup.hit(point, slop).is_some() {
            return Some(mouse::Interaction::Idle);
        }
        let field = markup
            .fields
            .iter()
            .find(|field| field.rect.contains(point) && !field.read_only)?;
        Some(match field.kind {
            FieldKind::Text { .. } => mouse::Interaction::Text,
            FieldKind::Button | FieldKind::Signature => return None,
            _ => mouse::Interaction::Idle,
        })
    }
}

impl<Message> Widget<Message, Theme, iced::Renderer> for PageCanvas<'_, Message> {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<State>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        let content = self.viewer.layout.content;
        Size::new(Length::Fixed(content.width), Length::Fixed(content.height))
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let content = self.viewer.layout.content;
        layout::Node::new(limits.resolve(
            Length::Fixed(content.width),
            Length::Fixed(content.height),
            Size::new(content.width, content.height),
        ))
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
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();

        // Report the visible area whenever it changes: scrolling and resizing.
        let view = visible_area(bounds, viewport);
        // A cached tab's scroller can have its old offset at exactly the
        // same size. Reconcile it with any position carried from another pane.
        let restoring = self.viewer.place_to_restore.is_some()
            && matches!(event, Event::Window(window::Event::RedrawRequested(_)));
        if (state.reported_view != Some(view) || restoring) && view.width > 0.0 && view.height > 0.0
        {
            state.reported_view = Some(view);
            // The scroller reports precise offsets, including resizes, on redraw.
            // Keep the canvas report for fitting content and for a changed
            // translation already visible to input before that redraw.
            let fits = bounds.width <= viewport.width && bounds.height <= viewport.height;
            let previous = self.viewer.view;
            if self.viewer.place_to_restore.is_some() {
                shell.publish((self.on_message)(PdfMessage::ViewChanged(view)));
            } else if !self.scroller_reports {
                if view != previous {
                    shell.publish((self.on_message)(PdfMessage::ViewChanged(view)));
                }
            } else if (fits || (view.width, view.height) == (previous.width, previous.height))
                && view != previous.drawn()
                && !self.viewer.has_stale_canvas_view(&view)
            {
                shell.publish((self.on_message)(PdfMessage::CanvasView(view)));
            }
        }

        let hand = self.viewer.hand_active()
            || state.command.unwrap_or(self.viewer.command())
            || state.panning.unwrap_or(self.viewer.panning());
        // Where the pages are painted follows where they are.
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            let pane = Rectangle::new(bounds.position(), viewport.size());
            let was = state.pages.pane(pane);
            if state
                .pages
                .advance(self.viewer, view, pane, self.panels, *now)
                || was != state.pages.pane(pane)
            {
                shell.request_redraw();
            }
            state.pointed_box = if hand {
                None
            } else {
                Outline::pointed(self.viewer, cursor, bounds, viewport)
            };
            let pointed = state.pointed_box.as_ref();
            if Outline::follow(&mut state.outlines, self.viewer, pointed, *now) {
                shell.request_redraw();
            }
        } else if glide::takes_hold(event) && state.pages.land() {
            shell.request_redraw();
        }

        let to_document = |point: iced::Point| (point.x - bounds.x, point.y - bounds.y);
        // The viewer's copy is a message behind: a press and its release
        // that come together would otherwise leave a pan going.
        if (matches!(
            event,
            Event::Window(window::Event::Unfocused) | Event::Mouse(mouse::Event::CursorLeft)
        ) && state.panning.unwrap_or(self.viewer.panning()))
            || self.viewer.hand_drag.get() == HandDrag::Interrupted
            || (self.viewer.hand_drag.get() == HandDrag::Held
                && (!self.viewer.hand_active()
                    || matches!(event, Event::Mouse(mouse::Event::CursorLeft))))
        {
            self.viewer.hand_drag.set(HandDrag::Idle);
            state.panning = Some(false);
            shell.publish((self.on_message)(PdfMessage::Panning(false)));
        }
        let panning = state.panning.unwrap_or(self.viewer.panning());
        let pointer = state.pointer;
        match event {
            Event::Window(window::Event::Unfocused) => {
                state.unfocused = true;
                state.modifiers = keyboard::Modifiers::empty();
                if state
                    .command
                    .replace(false)
                    .unwrap_or(self.viewer.command())
                {
                    shell.publish((self.on_message)(PdfMessage::Command(false)));
                }
                if state.shift.replace(false).unwrap_or(self.viewer.shift()) {
                    shell.publish((self.on_message)(PdfMessage::Shift(false)));
                }
            }
            Event::Window(window::Event::Focused) => {
                state.unfocused = false;
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                state.pointer = Some(*position);
                if panning {
                    shell.capture_event();
                    return;
                }
                if !hand
                    && Outline::pointed(self.viewer, cursor, bounds, viewport) != state.pointed_box
                {
                    shell.request_redraw();
                }
                let over = cursor.is_over(*viewport);
                // A pinch zooms only over the page, not lists and sliders.
                // The scroller translates its own cursor and marks it as
                // unavailable over its neighbor. That pane's bounds and the
                // original move both use window coordinates.
                winit::platform::pinch::set_zooms(
                    over || self
                        .pinch_peer
                        .is_some_and(|rect| rect.get().contains(*position)),
                );
                // The Eraser hides the OS cursor over pages and draws its own
                // custom ring/circle in `draw`, so every pointer move must
                // schedule a redraw or the eraser cursor freezes on screen.
                if self.viewer.edit.tool == Tool::Eraser {
                    if over || state.eraser_was_over {
                        shell.request_redraw();
                    }
                    state.eraser_was_over = over;
                } else if state.eraser_was_over {
                    state.eraser_was_over = false;
                    shell.request_redraw();
                }
                if !hand && matches!(self.viewer.edit.tool, Tool::Select | Tool::Note) {
                    let hovered = cursor.position_over(*viewport).and_then(|pos| {
                        let (dx, dy) = to_document(pos);
                        let under = self.viewer.layout.hit(dx, dy).and_then(|(page, pt)| {
                            let markup = self.viewer.markup.get(&page)?;
                            let per_pixel = 1.0
                                / super::super::layout::points_to_pixels(self.viewer.layout.zoom);
                            let note = markup.hit(pt, markup::HIT_SLOP * per_pixel)?;
                            (note.kind == Kind::Note).then(|| (page, note.id.clone()))
                        });
                        // A shown preview stays while the pointer is in its
                        // keep area, as last drawn.
                        under.or_else(|| {
                            let kept = state.note_keep.borrow();
                            let (note, keep) = kept.as_ref()?;
                            let at = iced::Point::new(pos.x - viewport.x, pos.y - viewport.y);
                            (state.hovered_note.as_ref() == Some(note) && keep.contains(at))
                                .then(|| note.clone())
                        })
                    });
                    if hovered != state.hovered_note {
                        state.hovered_note = hovered;
                        shell.request_redraw();
                    }
                } else if state.hovered_note.is_some() {
                    state.hovered_note = None;
                    shell.request_redraw();
                }
            }
            // Positions from before may be in another scale, or stale.
            Event::Mouse(mouse::Event::CursorLeft) | Event::Window(window::Event::Rescaled(_)) => {
                state.pointer = None;
                if state.pointed_box.is_some() {
                    shell.request_redraw();
                }
                if state.eraser_was_over {
                    state.eraser_was_over = false;
                    shell.request_redraw();
                }
                if state.hovered_note.take().is_some() {
                    shell.request_redraw();
                }
                winit::platform::pinch::set_zooms(false);
            }
            _ => {}
        }
        let press_point = || -> Option<(iced::Point, (f64, f64))> {
            let scroll_x = (viewport.x - bounds.x).max(0.0);
            let scroll_y = (viewport.y - bounds.y).max(0.0);
            if let Some(win_p) = pointer {
                let translated = iced::Point::new(win_p.x + scroll_x, win_p.y + scroll_y);
                return viewport
                    .contains(translated)
                    .then_some((translated, (f64::from(win_p.x), f64::from(win_p.y))));
            }
            let over = cursor.position_over(*viewport)?;
            let window_at = crate::lookup_macos::pointer_in_key_window()
                .unwrap_or_else(|| (f64::from(over.x - scroll_x), f64::from(over.y - scroll_y)));
            Some((over, window_at))
        };
        if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Other(
            winit::platform::force_click::BUTTON,
        ))) = event
        {
            state.pressed = false;
            state.last_click = None;
            if panning {
                state.panning = Some(false);
                self.viewer.hand_drag.set(HandDrag::Idle);
                shell.publish((self.on_message)(PdfMessage::Panning(false)));
            }
            shell.publish((self.on_message)(PdfMessage::CancelPress));
            if !state.unfocused
                && let Some((over, window_at)) = press_point()
            {
                let (x, y) = to_document(over);
                if self.viewer.link_at(x, y).is_some() {
                    shell.publish((self.on_message)(PdfMessage::Peek { x, y }));
                } else {
                    let _ = show_lookup_word(self.viewer, x, y, window_at);
                }
            }
            shell.capture_event();
            return;
        }
        if let Some(open) = self.on_context
            && let Event::Mouse(mouse::Event::ButtonPressed(button)) = event
            && super::super::context_macos::secondary(*button, state.modifiers)
            && let Some(at) = cursor.position_over(*viewport)
        {
            let (x, y) = to_document(at);
            if self.viewer.layout.hit(x, y).is_some() {
                shell.publish(open(x, y));
            }
            shell.capture_event();
            return;
        }
        // Control + Command + D (macOS universal Look Up shortcut) looks up
        // the word under the pointer (or the selected text) without engaging
        // Command pan hand or triggering Cmd+D Bookmark.
        if let Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) = event
            && modifiers.control()
            && modifiers.logo()
            && matches!(key.as_ref(), iced::keyboard::Key::Character("d" | "D"))
        {
            let mut shown = false;
            if let Some((over, window_at)) = press_point() {
                let (x, y) = to_document(over);
                shown = show_lookup_word(self.viewer, x, y, window_at);
            }
            if !shown && let Some((text, origin, height)) = self.viewer.selection_lookup_anchor() {
                let scroll_x = (viewport.x - bounds.x).max(0.0);
                let scroll_y = (viewport.y - bounds.y).max(0.0);
                let view_pt = (
                    f64::from(bounds.x + origin.0 - scroll_x),
                    f64::from(bounds.y + origin.1 - scroll_y),
                );
                crate::lookup_macos::show(&text, view_pt, f64::from(height / 1.2));
            }
            shell.capture_event();
            return;
        }
        // Middle click over a PDF word opens macOS Look Up without modifying
        // selection, sending Command, activating Hand panning, following a
        // link preview, or starting middle-button auto-scroll.
        //
        if !state.unfocused
            && let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Middle)) = event
            && let Some((over, window_at)) = press_point()
        {
            if self.viewer.peek.is_some() {
                let inside = peek_rect(self.viewer, bounds, viewport)
                    .is_some_and(|rect| rect.contains(over));
                if inside {
                    shell.capture_event();
                    return;
                }
                shell.publish((self.on_message)(PdfMessage::Unpeek));
            }
            let (x, y) = to_document(over);
            let _ = show_lookup_word(self.viewer, x, y, window_at);
            shell.capture_event();
            return;
        }
        if let Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Middle)) = event
            && press_point().is_some()
        {
            shell.capture_event();
            return;
        }
        if self.viewer.peek.is_some() {
            match event {
                // Hand can dismiss an open link preview, but its left press
                // still belongs to the page pan below and cannot navigate.
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                    if self.viewer.hand_active() =>
                {
                    shell.publish((self.on_message)(PdfMessage::Unpeek));
                }
                // A click in the peek goes there, one elsewhere closes it.
                Event::Mouse(mouse::Event::ButtonPressed(_)) => {
                    let inside = peek_rect(self.viewer, bounds, viewport)
                        .zip(cursor.position())
                        .is_some_and(|(rect, point)| rect.contains(point));
                    shell.publish((self.on_message)(if inside {
                        PdfMessage::OpenPeek
                    } else {
                        PdfMessage::Unpeek
                    }));
                    shell.capture_event();
                    return;
                }
                Event::Mouse(mouse::Event::WheelScrolled { .. })
                | Event::Keyboard(keyboard::Event::KeyPressed { .. }) => {
                    shell.publish((self.on_message)(PdfMessage::Unpeek));
                }
                _ => {}
            }
        }
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                // Compared with what this canvas last told the viewer, as
                // the viewer's copy is a message behind: a key pressed and
                // let go in one batch, as a pinch does with Command, would
                // otherwise send the press and not the release.
                if modifiers.shift() != state.shift.unwrap_or(self.viewer.shift()) {
                    shell.publish((self.on_message)(PdfMessage::Shift(modifiers.shift())));
                }
                // With bare Command (not Control+Command for Look Up or Option+Command),
                // a drag pans and the pointer shows the grab hand over the page.
                let pan_command = modifiers.command() && !modifiers.control() && !modifiers.alt();
                if pan_command != state.command.unwrap_or(self.viewer.command()) {
                    shell.publish((self.on_message)(PdfMessage::Command(pan_command)));
                }
                state.shift = Some(modifiers.shift());
                state.command = Some(pan_command);
                state.modifiers = *modifiers
            }
            // With the command key (Ctrl, ⌘ on macOS), dragging moves the
            // view around whatever tool is chosen. On macOS, middle click
            // over the PDF canvas triggers Look Up above instead of auto-scroll.
            // The canvas's own record comes first: the viewer's copy is a
            // message behind, so a click straight after the key went down
            // would select text instead, and one straight after it came up
            // would pan.
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                if self.viewer.hand_active() || state.command.unwrap_or(self.viewer.command()) =>
            {
                if cursor.position_over(*viewport).is_some() {
                    self.viewer.hand_drag.set(if self.viewer.hand_active() {
                        HandDrag::Held
                    } else {
                        HandDrag::Idle
                    });
                    state.panning = Some(true);
                    shell.publish((self.on_message)(PdfMessage::Panning(true)));
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if panning => {
                self.viewer.hand_drag.set(HandDrag::Idle);
                state.panning = Some(false);
                shell.publish((self.on_message)(PdfMessage::Panning(false)));
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let Some(position) = cursor.position_over(*viewport) else {
                    return;
                };
                let click = Click::new(position, mouse::Button::Left, state.last_click);
                state.last_click = Some(click);
                state.pressed = true;
                state.last_drag = None;
                state.highlight_press = matches!(self.viewer.edit.tool, Tool::Highlight(_))
                    && !self.viewer.is_dragging_selection();
                let clicks = match click.kind() {
                    click::Kind::Single => 1,
                    click::Kind::Double => 2,
                    click::Kind::Triple => 3,
                };
                let (x, y) = to_document(position);
                state.last_ink =
                    matches!(self.viewer.edit.tool, Tool::Draw | Tool::Sketch).then_some((x, y));
                if state.last_ink.is_some() {
                    shell.request_redraw();
                }
                state.last_eraser_drag = (self.viewer.edit.tool == Tool::Eraser).then_some((x, y));
                shell.publish((self.on_message)(PdfMessage::Press {
                    x,
                    y,
                    clicks,
                    link: self.viewer.link_at(x, y),
                }));
                shell.capture_event();
            }
            // Check hardware mouse-button state BEFORE `if state.pressed` so a
            // missed release (e.g. macOS Three-Finger Drag) can never leave an
            // eraser stroke permanently stuck in drag mode.
            Event::Mouse(mouse::Event::CursorMoved { .. })
                if self.viewer.eraser_active() && !left_mouse_button_down() =>
            {
                state.pressed = false;
                state.last_eraser_drag = None;
                shell.publish((self.on_message)(PdfMessage::CancelPress));
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.pressed => {
                // The event has window coordinates; the cursor given to this
                // widget is already moved by the scroll offset. Past the
                // view's edge the scrollable hands it on as levitating; a
                // drag goes on following it there.
                let Some(position) = cursor.land().position() else {
                    return;
                };
                let (x, y) = to_document(position);
                if state.highlight_press && shell.is_empty() && self.viewer.drag_highlight(x, y) {
                    shell.request_redraw();
                    return;
                }
                if self.viewer.edit.tool == Tool::Eraser {
                    if let Some((lx, ly)) = state.last_eraser_drag
                        && (x - lx).hypot(y - ly) < 1.5
                    {
                        return;
                    }
                    state.last_eraser_drag = Some((x, y));
                }
                if state.last_ink.is_some() {
                    if state.last_ink == Some((x, y)) {
                        return;
                    }
                    state.last_ink = Some((x, y));
                    shell.request_redraw();
                    shell.capture_event();
                }
                state.last_drag = Some((x, y));
                shell.publish((self.on_message)(PdfMessage::Drag { x, y }));
            }
            // A drag out of the window took the pointer, and with it the
            // release; the press is over. Finish any active erase cleanly so
            // the eraser can never remain stuck after leaving the window.
            // A mark being made, moved or reshaped goes on: its pointer and
            // its release still come here from outside the window.
            Event::Mouse(mouse::Event::CursorLeft)
                if (state.pressed || self.viewer.eraser_active())
                    && !self.viewer.shaping_mark() =>
            {
                let was_eraser =
                    self.viewer.edit.tool == Tool::Eraser || self.viewer.eraser_active();
                state.pressed = false;
                state.last_eraser_drag = None;
                if let Some((x, y)) = state.last_ink.take() {
                    // AppKit may take the mouse-up outside this window.
                    // Conclude the stroke at the last delivered sample.
                    shell.publish((self.on_message)(PdfMessage::Release { x, y }));
                } else if was_eraser {
                    shell.publish((self.on_message)(PdfMessage::CancelPress));
                }
            }
            Event::Window(window::Event::Unfocused) => {
                state.pointer = None;
                if state.pressed || self.viewer.eraser_active() {
                    state.pressed = false;
                    state.last_ink = None;
                    state.last_eraser_drag = None;
                    shell.publish((self.on_message)(PdfMessage::CancelPress));
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                if state.pressed || self.viewer.eraser_active() =>
            {
                state.pressed = false;
                state.last_eraser_drag = None;
                let ink_end = state.last_ink.take();
                let at = cursor.land().position().map(to_document);
                if let Some((x, y)) = at.or(ink_end).or(state.last_drag) {
                    shell.publish((self.on_message)(PdfMessage::Release { x, y }));
                } else {
                    shell.publish((self.on_message)(PdfMessage::CancelPress));
                }
            }
            // A plain wheel or touchpad brushed during a pan would scroll and
            // fight the drag, while Cmd+wheel still zooms.
            Event::Mouse(mouse::Event::WheelScrolled { .. })
                if panning && !state.modifiers.command() =>
            {
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta })
                if state.modifiers.command()
                    && (self.viewer.locks.zoom
                        || wheel_zoom_ready(&mut state.last_plain_wheel, delta)) =>
            {
                let Some(position) = cursor.position_over(*viewport) else {
                    return;
                };
                let lines = wheel_steps(delta);
                if lines != 0.0 {
                    let factor = LINE_SCROLL_ZOOM.powf(lines);
                    let anchor = (position.x - viewport.x, position.y - viewport.y);
                    self.viewer.wheel_zoom_queued.set(!self.viewer.locks.zoom);
                    shell.publish((self.on_message)(PdfMessage::Zoom(Zoom::By {
                        factor,
                        anchor,
                    })));
                }
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                if !state.modifiers.command() {
                    state.last_plain_wheel = Some(std::time::Instant::now());
                }
                if self.scroller_reports
                    && self.viewer.wheel_zoom_queued.get()
                    && cursor.position_over(*viewport).is_some()
                {
                    // Keep this wheel in message order with the zoom. Scrolling
                    // the widget now would move its old layout, then the pending
                    // zoom operation would overwrite that offset.
                    let travel = iced::widget::scrollable::wheel_distance(
                        *delta,
                        state.modifiers.shift(),
                        self.wheel_speed,
                    );
                    shell.publish((self.on_message)(PdfMessage::ScrollBy {
                        dx: travel.x,
                        dy: travel.y,
                    }));
                    shell.capture_event();
                }
            }
            Event::Window(window::Event::RedrawRequested(now)) => {
                // Keep drawing while the current match's focus settles.
                if self.viewer.match_focusing(*now) {
                    shell.request_redraw();
                }
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<State>();
        if self.laser_active && cursor.is_over(*viewport) {
            return mouse::Interaction::Hidden;
        }
        // A closed hand while panning, an open one with the command key
        // held, as a drag will pan.
        if state.panning.unwrap_or(self.viewer.panning()) {
            return mouse::Interaction::Grabbing;
        }
        if (state.command.unwrap_or(self.viewer.command()) || self.viewer.hand_active())
            && cursor.is_over(*viewport)
        {
            return mouse::Interaction::Grab;
        }
        let Some(position) = cursor.position_over(*viewport) else {
            return mouse::Interaction::None;
        };
        let bounds = layout.bounds();
        let (x, y) = (position.x - bounds.x, position.y - bounds.y);
        if let Some(interaction) = self.editing_interaction(x, y) {
            return interaction;
        }
        if self.viewer.link_at(x, y).is_some() {
            // A pointing hand over links, as in Preview and browsers. The
            // vendored winit shows the arrow for `Pointer`, which iced's
            // buttons ask for, and the pointing hand for `Alias`.
            mouse::Interaction::Alias
        } else if self.viewer.is_over_text(x, y) {
            mouse::Interaction::Text
        } else {
            mouse::Interaction::None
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
        let bounds = layout.bounds();
        let view = visible_area(bounds, viewport);
        let pane = Rectangle::new(bounds.position(), viewport.size());
        state.pages.painted_at(self.viewer, view, pane, self.panels);
        self.viewer.drawn_pictures.borrow_mut().clear();
        let Some(passes) = state.pages.painted(self.viewer, view, pane) else {
            let viewer = self.viewer;
            let pages: Vec<Placed> = viewer
                .layout
                .visible_pages(&view)
                .into_iter()
                .filter_map(|page| {
                    let area = viewer.layout.page_area(page)?;
                    Some(Placed {
                        page,
                        area,
                        rect: snapped_page(bounds, viewport, &area, viewer.device_scale),
                        scale: 1.0,
                        angle: 0.0,
                    })
                })
                .collect();
            self.draw_pages(
                tree, renderer, theme, bounds, cursor, viewport, &pages, true,
            );
            return;
        };
        // While a panel comes or goes the pages show in all of the room it
        // has left, which is more or less than the pane they are laid out in.
        let shift = iced::Vector::new(viewport.x - bounds.x, viewport.y - bounds.y);
        let shown = state.pages.pane(pane) + shift;
        let last = passes.len() - 1;
        for (pass, (alpha, mut pages)) in passes.into_iter().enumerate() {
            for page in &mut pages {
                page.rect = page.rect + shift;
            }
            renderer.with_layer(shown, |renderer| {
                iced::advanced::graphics::afterimage::with_alpha(alpha, || {
                    self.draw_pages(
                        tree,
                        renderer,
                        theme,
                        bounds,
                        cursor,
                        &shown,
                        &pages,
                        pass == last,
                    );
                });
            });
        }
    }
}

pub(super) fn show_lookup_word(viewer: &PdfViewer, x: f32, y: f32, at: (f64, f64)) -> bool {
    let Some((word, origin, height)) = viewer.word_at(x, y) else {
        return false;
    };
    let view = (
        at.0 + f64::from(origin.0 - x),
        at.1 + f64::from(origin.1 - y),
    );
    crate::lookup_macos::show(&word, view, f64::from(height / 1.2));
    true
}
