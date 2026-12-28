//! Places on a page counted from its own corner.

use super::*;

pub(super) fn offset_rect(rect: mupdf::Rect, origin: mupdf::Rect) -> Rect {
    Rect::new(
        rect.x0 - origin.x0,
        rect.y0 - origin.y0,
        rect.x1 - origin.x0,
        rect.y1 - origin.y0,
    )
}

pub(super) fn offset_quad(quad: mupdf::Quad, origin: &mupdf::Rect) -> Quad {
    let point = |point: mupdf::Point| Point::new(point.x - origin.x0, point.y - origin.y0);
    Quad {
        ul: point(quad.ul),
        ur: point(quad.ur),
        ll: point(quad.ll),
        lr: point(quad.lr),
    }
}
