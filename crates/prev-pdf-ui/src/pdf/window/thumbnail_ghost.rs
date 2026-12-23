//! The page preview follows the pointer above all of the window's content.

use std::time::Instant;

use iced::advanced::image::{Handle, Image, Renderer as _};
use iced::advanced::{Clipboard, Layout, Shell, Widget, renderer, widget::Tree};
use iced::{Element, Event, Point, Rectangle, Renderer, Theme, mouse, window};

use crate::ui::{self, reading as bar};

use super::Message;

pub(super) struct ThumbnailGhost {
    pub started: Instant,
    pub count: usize,
    pub ratio: f32,
    pub preview: Option<Handle>,
    pub label: String,
}

#[derive(PartialEq)]
struct BitmapKey {
    started: Instant,
    preview: Option<iced::advanced::image::Id>,
    count: usize,
    pixels: (u32, u32),
    colors: bar::GhostColors,
}

type BitmapCache = std::cell::RefCell<Option<(BitmapKey, Option<crate::dnd_system::GhostBitmap>)>>;

impl ThumbnailGhost {
    pub fn layer<'a>(self) -> Element<'a, Message> {
        Element::new(self)
    }

    fn progress(&self, now: Instant) -> f32 {
        if ui::motion::reduced() {
            1.
        } else {
            ui::motion::eased(self.started, now, ui::motion::Glide::SHADE)
        }
    }
}

impl Widget<Message, Theme, Renderer> for ThumbnailGhost {
    crate::delegate_widget!(fill);

    fn tag(&self) -> iced::advanced::widget::tree::Tag {
        iced::advanced::widget::tree::Tag::of::<BitmapCache>()
    }

    fn state(&self) -> iced::advanced::widget::tree::State {
        iced::advanced::widget::tree::State::new(BitmapCache::default())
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
        tree: &Tree,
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
        let progress = self.progress(Instant::now());
        let scale = 0.96 + 0.04 * progress;
        let alpha = 0.92 * progress;
        let ratio = self.ratio.max(0.001);
        let front_width = (72_f32).min(96. * ratio);
        let front_height = front_width / ratio;
        let width = front_width * scale;
        let height = front_height * scale;
        let backs = self.count.saturating_sub(1).min(2);
        // Room for the back cards and the count on the corner.
        let (pad_top, pad_right) = if backs > 0 {
            let count = ui::font::measure(&self.count.to_string(), ui::Type::LabelSmall);
            let pill = (count.max(8.) + 12.) * scale;
            (12. * scale, (5. * backs as f32 * scale).max(pill / 2. + 2.))
        } else {
            (0., 0.)
        };
        let right = (bounds.x + bounds.width - width - pad_right).max(bounds.x);
        let bottom =
            (bounds.y + bounds.height - height - 4. * backs as f32 * scale).max(bounds.y + pad_top);
        let front = Point::new(
            (pointer.x - width / 2.).clamp(bounds.x, right),
            (pointer.y - height * 0.4).clamp(bounds.y + pad_top, bottom),
        );
        let mut cache = tree.state.downcast_ref::<BitmapCache>().borrow_mut();
        let key = BitmapKey {
            started: self.started,
            preview: self.preview.as_ref().map(Handle::id),
            count: self.count,
            pixels: (
                (front_width * 2.).round() as u32,
                (front_height * 2.).round() as u32,
            ),
            colors: bar::drag_ghost_colors(theme),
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
            *cache = Some((key, crate::dnd_system::ghost_bitmap(&icon)));
        }
        if let Some((_, Some(bitmap))) = &*cache {
            renderer.draw_image(
                Image::new(bitmap.handle.clone()).opacity(alpha),
                Rectangle::new(front - bitmap.front_origin * scale, bitmap.size * scale),
                *viewport,
            );
        }
    }
}
