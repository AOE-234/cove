use super::*;

/// A picture of the tab being dragged out, under the pointer, drawn above
/// everything in the window. It takes no events, so the strip below goes
/// on following the pointer.
pub(super) struct Ghost<'a> {
    pub(super) strip: &'a Strip,
    pub(super) label: String,
}

impl overlay::Overlay<StripMessage, Theme, iced::Renderer> for Ghost<'_> {
    fn layout(&mut self, _: &iced::Renderer, bounds: Size) -> layout::Node {
        layout::Node::new(bounds)
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
    ) {
        let Some(drag) = self.strip.drag.get().filter(|drag| drag.pulled) else {
            return;
        };
        // A picture of the tab's whole window follows the pointer instead.
        if self.strip.previewed.get() {
            return;
        }
        let pill = Rectangle::new(drag.at - drag.grab, drag.size);
        let opacity = if drag.out { 1.0 } else { GHOST_OVER_WINDOW };
        renderer.with_layer(layout.bounds(), |renderer| {
            floating_pill(renderer, theme, pill, self.label.clone(), opacity);
        });
    }
}

/// A tab carried along a tab row, raised above it on a soft shadow.
pub(super) struct Raised {
    pub(super) pill: Rectangle,
    pub(super) label: String,
    pub(super) opacity: f32,
}

impl overlay::Overlay<StripMessage, Theme, iced::Renderer> for Raised {
    fn layout(&mut self, _: &iced::Renderer, bounds: Size) -> layout::Node {
        layout::Node::new(bounds)
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
    ) {
        renderer.with_layer(layout.bounds(), |renderer| {
            floating_pill(renderer, theme, self.pill, self.label.clone(), self.opacity);
        });
    }
}

/// A tab held by the pointer: raised on a soft shadow, its name in the
/// selected tab's ink.
fn floating_pill(
    renderer: &mut iced::Renderer,
    theme: &Theme,
    pill: Rectangle,
    label: String,
    opacity: f32,
) {
    renderer.fill_quad(
        renderer::Quad {
            bounds: pill,
            border: Border {
                color: bar::tab_outline(theme).scale_alpha(opacity),
                width: 1.0,
                radius: 7.0.into(),
            },
            shadow: Shadow {
                color: Color::BLACK.scale_alpha(0.22 * opacity),
                offset: Vector::new(0.0, 4.0),
                blur_radius: 12.0,
            },
            ..renderer::Quad::default()
        },
        bar::tab_active(theme).scale_alpha(opacity),
    );
    renderer.fill_text(
        text::Text {
            content: label,
            bounds: Size::new((pill.width - 48.0).max(0.0), PILL_HEIGHT),
            size: Pixels(12.0),
            line_height: text::LineHeight::default(),
            font: bar::name_font(),
            align_x: text::Alignment::Center,
            align_y: iced::alignment::Vertical::Center,
            shaping: text::Shaping::Advanced,
            wrapping: text::Wrapping::None,
        },
        pill.center(),
        bar::title(theme).scale_alpha(opacity),
        pill,
    );
}
