//! Keep tessellated geometry only for settled parts of a live pen stroke.
//! The renderer clips at the same device-pixel boundary as the page tiles.
use super::*;
use iced::advanced::graphics::geometry::Renderer as _;
use iced::widget::canvas::{Cache, Frame};
use prev_pdf::annotation::Style;
use prev_pdf::geometry::Point;

const SEGMENTS: usize = 256;

/// Owned by one immutable pending mark. The canvas cache checks viewport
/// size itself. A move, zoom, display change or paper change also repaints.
#[derive(Default)]
pub(in crate::pdf) struct PendingGeometry {
    appearance: std::cell::Cell<Option<(iced::Point, f32, f32, crate::pdf::PaperMode)>>,
    cache: Cache,
}

impl PendingGeometry {
    pub(super) fn for_view(&self, mapping: &Mapping, viewer: &PdfViewer) -> &Cache {
        let next = Some((
            mapping.origin,
            mapping.scale,
            viewer.device_scale,
            viewer.paper_mode(),
        ));
        if self.appearance.replace(next) != next {
            self.cache.clear();
        }
        &self.cache
    }
}

#[derive(Default)]
pub(super) struct InkCache {
    id: String,
    appearance: Option<(iced::Point, f32, Style, crate::pdf::PaperMode)>,
    chunks: Vec<Cache>,
}

impl InkCache {
    pub(super) fn draw(
        &mut self,
        renderer: &mut iced::Renderer,
        size: Size,
        ink: &markup::LiveStroke,
        mapping: &Mapping,
        style: Style,
        paper: crate::pdf::PaperMode,
    ) {
        let appearance = Some((mapping.origin, mapping.scale, style, paper));
        if self.id != ink.id || self.appearance != appearance {
            self.id.clone_from(&ink.id);
            self.appearance = appearance;
            self.chunks.clear();
        }
        // Round joins share exactly one point. Restarting a dash or
        // overlapping translucent caps would change their appearance.
        let count = if style.dashed || style.opacity < 1. {
            0
        } else {
            ink.stable_segments() / SEGMENTS
        };
        self.chunks.resize_with(count, Cache::new);
        let stroke = |frame: &mut Frame, points: &[Point]| {
            overlay::ink(frame, points, mapping, style, paper)
        };
        for (i, cache) in self.chunks.iter().enumerate() {
            let start = i * SEGMENTS;
            let geometry = cache.draw(renderer, size, |frame| {
                stroke(frame, &ink.curve[start..=start + SEGMENTS])
            });
            renderer.draw_geometry(geometry);
        }
        let mut tip = Frame::new(renderer, size);
        stroke(&mut tip, &ink.curve[count * SEGMENTS..]);
        renderer.draw_geometry(tip.into_geometry());
    }
}
