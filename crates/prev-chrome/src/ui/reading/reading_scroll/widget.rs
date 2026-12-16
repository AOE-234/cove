use super::*;

impl<M> Widget<M, Theme, iced::Renderer> for ReadingScroll<'_, M> {
    crate::delegate_widget!(
        self.child,
        M => children, diff, size, size_hint, layout, mouse_interaction, overlay
    );

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }
    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        r: &iced::Renderer,
        op: &mut dyn Operation,
    ) {
        let child = self.child.as_widget_mut();
        child.operate(&mut tree.children[0], layout, r, op);
        let mut offset = Offset::default();
        child.operate(&mut tree.children[0], layout, r, &mut offset);
        tree.state.downcast_mut::<State>().offset = offset.0;
    }
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: Cursor,
        r: &iced::Renderer,
        cb: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let now = match event {
            Event::Window(window::Event::RedrawRequested(t)) => *t,
            _ => Instant::now(),
        };
        let rail = Rail::from_layout(layout, state.offset, self.kind);
        let mut immediate = false;
        match event {
            Event::Window(window::Event::Unfocused) => {
                state.focused = false;
                state.grabbed = None;
                immediate = true;
            }
            Event::Window(window::Event::Focused) => {
                state.focused = true;
            }
            Event::Mouse(mouse::Event::CursorLeft) => {
                state.pointer_left = true;
                immediate = true;
            }
            Event::Mouse(
                mouse::Event::CursorEntered
                | mouse::Event::CursorMoved { .. }
                | mouse::Event::ButtonPressed(_),
            ) => {
                state.pointer_left = false;
            }
            _ => {}
        }
        let listening = state.focused && !state.pointer_left;
        let over = listening && rail.as_ref().is_some_and(|g| cursor.is_over(g.hover));
        let mut input = cursor;
        if let Some(g) = &rail
            && let Some(p) = cursor.position()
        {
            match event {
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                    if listening && cursor.is_over(g.grab) =>
                {
                    let within = (p.y - g.position) / g.thumb;
                    let grab = if (0. ..=1.).contains(&within) {
                        within
                    } else {
                        0.5
                    };
                    state.grabbed = Some(grab);
                    input = g.native_cursor(p.y, grab);
                }
                Event::Mouse(mouse::Event::CursorMoved { .. })
                    if let Some(grab) = state.grabbed =>
                {
                    input = g.native_cursor(p.y, grab);
                }
                _ => {}
            }
        }
        let mut released_drag = false;
        if matches!(
            event,
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
        ) {
            released_drag = state.grabbed.take().is_some();
        }
        let engaged = state.grabbed.is_some() || over;
        state.motion.tick(
            now,
            engaged,
            immediate || !state.focused || state.pointer_left,
            released_drag,
            shell,
        );
        let child = self.child.as_widget_mut();
        child.update(
            &mut tree.children[0],
            event,
            layout,
            input,
            r,
            cb,
            shell,
            viewport,
        );
        if state.grabbed.is_some()
            || released_drag
            || matches!(
                event,
                Event::Mouse(mouse::Event::WheelScrolled { .. } | mouse::Event::ButtonPressed(_))
                    | Event::Touch(_)
                    | Event::Window(window::Event::RedrawRequested(_))
            )
        {
            let mut offset = Offset::default();
            child.operate(&mut tree.children[0], layout, r, &mut offset);
            state.offset = offset.0;
        }
    }
    fn draw(
        &self,
        tree: &Tree,
        r: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
    ) {
        self.child
            .as_widget()
            .draw(&tree.children[0], r, theme, style, layout, cursor, viewport);
        let state = tree.state.downcast_ref::<State>();
        let Some(g) = Rail::from_layout(layout, state.offset, self.kind) else {
            return;
        };
        let Some(clip) = g.native_track.intersection(viewport) else {
            return;
        };
        if self.kind == Kind::Menu {
            menu_fades(r, theme, layout, state.offset, viewport);
        }
        let t = state.motion.value;
        let (track, thumb_rect, radius) = g.geometry(t);
        let quad = |bounds| renderer::Quad {
            bounds,
            border: iced::border::rounded(radius),
            ..Default::default()
        };
        r.with_layer(clip, |r| {
            let dragged = state.grabbed.is_some();
            let under = rail(theme, self.kind, t, dragged);
            if under.a > 0. {
                r.fill_quad(quad(track), under);
            }
            let accent = crate::ui::reading::accent(theme);
            let alpha = thumb_alpha(theme, self.kind, t, dragged);
            // Page and sidebar thumbs are the coral blended onto their solid
            // rail, so what shows is exactly the measured colour.
            let thumb: iced::Background = match self.kind {
                Kind::Page | Kind::Sidebar => crate::ui::blend(under, accent, alpha).into(),
                Kind::Menu => accent.scale_alpha(alpha).into(),
            };
            let mut thumb_quad = quad(thumb_rect);
            if let Some(color) = thumb_outline(theme, self.kind, t, state.grabbed.is_some()) {
                // iced draws a quad's border inside its bounds, so the
                // outline stays within the thumb's rounded shape.
                thumb_quad.border = iced::Border {
                    color,
                    width: OUTLINE,
                    radius: radius.into(),
                };
            }
            r.fill_quad(thumb_quad, thumb);
        });
    }
}

fn menu_fades(
    r: &mut iced::Renderer,
    theme: &Theme,
    layout: Layout<'_>,
    offset: f32,
    viewport: &Rectangle,
) {
    use crate::ui::{Icon, font, reading as bar};
    use iced::advanced::text::{self, Renderer as _};
    use iced::gradient::Linear;

    let bounds = layout.bounds();
    let Some(clip) = bounds.intersection(viewport) else {
        return;
    };
    let fill = bar::menu_fill(theme);
    let fade = |y, height, top, bottom| {
        (
            renderer::Quad {
                bounds: Rectangle {
                    y,
                    height,
                    ..bounds
                },
                ..Default::default()
            },
            Linear::new(iced::Radians::PI)
                .add_stop(0., top)
                .add_stop(1., bottom),
        )
    };
    r.with_layer(clip, |r| {
        if offset > 1. {
            let (quad, gradient) = fade(bounds.y, 16., fill, fill.scale_alpha(0.));
            r.fill_quad(quad, gradient);
        }
        if layout
            .children()
            .next()
            .is_some_and(|content| offset + bounds.height < content.bounds().height - 1.)
        {
            let bottom = bounds.y + bounds.height;
            let (quad, gradient) = fade(bottom - 28., 28., fill.scale_alpha(0.), fill);
            r.fill_quad(quad, gradient);
            r.fill_text(
                text::Text {
                    content: Icon::KeyboardArrowDown.codepoint().to_string(),
                    bounds: Size::new(24., 14.),
                    size: iced::Pixels(14.),
                    line_height: text::LineHeight::Absolute(iced::Pixels(14.)),
                    font: font::ICONS,
                    align_x: text::Alignment::Center,
                    align_y: iced::alignment::Vertical::Top,
                    shaping: text::Shaping::Advanced,
                    wrapping: text::Wrapping::None,
                },
                Point::new(bounds.center_x(), bottom - 17.),
                bar::paper_hint(theme),
                clip,
            );
        }
    });
}
