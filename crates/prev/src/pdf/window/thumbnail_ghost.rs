//! The page preview follows the pointer above all of the window's content.

use std::time::Instant;

use iced::advanced::image::{Handle, Image, Renderer as _};
use iced::advanced::text::{self, Renderer as _};
use iced::advanced::{
    Clipboard, Layout, Renderer as _, Shell, Widget, layout, renderer, widget::Tree,
};
use iced::{Element, Event, Fill, Length, Point, Rectangle, Renderer, Size, Theme, mouse, window};

use crate::ui::{self, reading as bar};

use super::Message;

const FADE_IN: std::time::Duration = std::time::Duration::from_millis(120);

pub(super) struct ThumbnailGhost {
    pub started: Instant,
    pub count: usize,
    pub ratio: f32,
    pub preview: Option<Handle>,
    pub label: String,
}

#[cfg(target_os = "macos")]
#[derive(PartialEq)]
struct BitmapKey {
    started: Instant,
    preview: Option<iced::advanced::image::Id>,
    count: usize,
    pixels: (u32, u32),
    colors: bar::GhostColors,
}

#[cfg(target_os = "macos")]
type BitmapCache = std::cell::RefCell<Option<(BitmapKey, Option<crate::dnd_macos::GhostBitmap>)>>;

impl ThumbnailGhost {
    pub fn layer<'a>(self) -> Element<'a, Message> {
        Element::new(self)
    }

    fn progress(&self, now: Instant) -> f32 {
        if ui::motion::reduced() {
            1.
        } else {
            let t = (now.saturating_duration_since(self.started).as_secs_f32()
                / FADE_IN.as_secs_f32())
            .min(1.);
            1. - (1. - t).powi(3)
        }
    }
}

impl Widget<Message, Theme, Renderer> for ThumbnailGhost {
    #[cfg(target_os = "macos")]
    fn tag(&self) -> iced::advanced::widget::tree::Tag {
        iced::advanced::widget::tree::Tag::of::<BitmapCache>()
    }

    #[cfg(target_os = "macos")]
    fn state(&self) -> iced::advanced::widget::tree::State {
        iced::advanced::widget::tree::State::new(BitmapCache::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Fill, Fill)
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn update(
        &mut self,
        _: &mut Tree,
        event: &Event,
        _: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _: &Rectangle,
    ) {
        if matches!(
            event,
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft)
        ) || matches!(event, Event::Window(window::Event::RedrawRequested(now))
                if cursor.position().is_some() && self.progress(*now) < 1.)
        {
            shell.request_redraw();
        }
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let Some(pointer) = cursor.position_over(bounds) else {
            return;
        };
        let palette = bar::drag_ghost_colors(theme);
        let progress = self.progress(Instant::now());
        let scale = 0.96 + 0.04 * progress;
        let alpha = 0.92 * progress;
        let ratio = self.ratio.max(0.001);
        let front_width = (72_f32).min(96. * ratio);
        let front_height = front_width / ratio;
        let width = front_width * scale;
        let height = front_height * scale;
        let backs = self.count.saturating_sub(1).min(2);
        let count = (backs > 0).then(|| self.count.to_string());
        let pill_width = count.as_ref().map_or(0., |count| {
            ui::font::measure(count, ui::Type::LabelSmall).max(8.) + 12.
        }) * scale;
        let pad_top = if backs > 0 { 12. * scale } else { 0. };
        let pad_right =
            (5. * backs as f32 * scale).max(pill_width / 2. + if backs > 0 { 2. } else { 0. });
        let right = (bounds.x + bounds.width - width - pad_right).max(bounds.x);
        let bottom =
            (bounds.y + bounds.height - height - 4. * backs as f32 * scale).max(bounds.y + pad_top);
        let front = Rectangle::new(
            Point::new(
                (pointer.x - width / 2.).clamp(bounds.x, right),
                (pointer.y - height * 0.4).clamp(bounds.y + pad_top, bottom),
            ),
            Size::new(width, height),
        );
        #[cfg(target_os = "macos")]
        {
            let cache = _tree.state.downcast_ref::<BitmapCache>();
            let mut cache = cache.borrow_mut();
            let key = BitmapKey {
                started: self.started,
                preview: self.preview.as_ref().map(Handle::id),
                count: self.count,
                pixels: (
                    (front_width * 2.).round() as u32,
                    (front_height * 2.).round() as u32,
                ),
                colors: palette,
            };
            if cache.as_ref().is_none_or(|(previous, _)| previous != &key) {
                let icon = crate::drag::page_card_icon(
                    self.preview.as_ref(),
                    self.count,
                    self.label.clone(),
                    key.pixels.0.max(1),
                    key.pixels.1.max(1),
                    theme,
                );
                *cache = Some((key, crate::dnd_macos::ghost_bitmap(&icon)));
            }
            if let Some((_, Some(bitmap))) = &*cache {
                let origin = Point::new(front.x, front.y) - bitmap.front_origin * scale;
                let rect = Rectangle::new(
                    origin,
                    Size::new(bitmap.size.width * scale, bitmap.size.height * scale),
                );
                renderer.draw_image(
                    Image::new(bitmap.handle.clone()).opacity(alpha),
                    rect,
                    *viewport,
                );
                return;
            }
        }
        for card in (0..=backs).rev() {
            let rect = Rectangle {
                x: front.x + 5. * scale * card as f32,
                y: front.y + 4. * scale * card as f32,
                ..front
            };
            let shadow = if card == backs {
                iced::Shadow {
                    color: palette.shadow.scale_alpha(alpha),
                    offset: iced::Vector::new(0., 6.),
                    blur_radius: palette.blur,
                }
            } else {
                iced::Shadow::default()
            };
            let border = iced::border::rounded(6. * scale)
                .width(1.)
                .color(palette.border.scale_alpha(alpha));
            renderer.fill_quad(
                renderer::Quad {
                    bounds: rect,
                    shadow,
                    border,
                    ..Default::default()
                },
                if card == 0 && self.preview.is_some() {
                    iced::Color::WHITE
                } else {
                    palette.back
                }
                .scale_alpha(alpha),
            );
        }
        if let Some(preview) = &self.preview {
            let mut preview = Image::new(preview.clone()).opacity(alpha);
            preview.border_radius = (5. * scale).into();
            let inside = front.shrink(1.);
            if let Some(clip) = inside.intersection(viewport) {
                renderer.draw_image(preview, inside, clip);
            }
        } else {
            ghost_text(
                renderer,
                &self.label,
                front,
                11. * scale,
                false,
                bar::paper_hint(theme).scale_alpha(alpha),
                *viewport,
            );
        }
        if let Some(count) = count {
            let pill = Rectangle::new(
                Point::new(
                    front.x + width + 2. * scale - pill_width / 2.,
                    front.y - 12. * scale,
                ),
                Size::new(pill_width, 20. * scale),
            );
            renderer.fill_quad(
                renderer::Quad {
                    bounds: pill,
                    border: iced::border::rounded(10. * scale)
                        .width(1.5)
                        .color(palette.ring.scale_alpha(alpha)),
                    ..Default::default()
                },
                palette.accent.scale_alpha(alpha),
            );
            ghost_text(
                renderer,
                &count,
                pill,
                11.5 * scale,
                true,
                palette.count.scale_alpha(alpha),
                *viewport,
            );
        }
    }
}

fn ghost_text(
    renderer: &mut Renderer,
    label: &str,
    bounds: Rectangle,
    size: f32,
    semibold: bool,
    color: iced::Color,
    viewport: Rectangle,
) {
    renderer.fill_text(
        text::Text {
            content: label.to_owned(),
            bounds: bounds.size(),
            size: iced::Pixels(size),
            line_height: text::LineHeight::Absolute(iced::Pixels(size)),
            font: iced::Font {
                weight: if semibold {
                    iced::font::Weight::Semibold
                } else {
                    iced::font::Weight::Normal
                },
                ..ui::font::TEXT
            },
            align_x: text::Alignment::Center,
            align_y: iced::alignment::Vertical::Center,
            shaping: text::Shaping::Advanced,
            wrapping: text::Wrapping::None,
        },
        bounds.center(),
        color,
        viewport,
    );
}
