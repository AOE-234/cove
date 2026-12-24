use super::*;

impl PdfViewer {
    pub(in crate::pdf) fn turned_tiles(
        &self,
        page: usize,
    ) -> impl Iterator<Item = (TileKey, &Handle, i32)> {
        let source = match self.last_page_move() {
            super::PageMove::Turned { tiles }
                if self.geometry_generations.get(&page) == Some(&self.generation(page)) =>
            {
                tiles.get(&page).copied()
            }
            _ => None,
        };
        source.into_iter().flat_map(move |(generation, turns)| {
            self.tiles
                .range(super::page_tiles(page))
                .filter_map(move |(key, (handle, _, _))| {
                    (key.generation == generation).then_some((*key, handle, turns))
                })
        })
    }
}

pub(super) fn rotate_preview_handle(handle: &Handle, quarter_turns: i32) -> Option<Handle> {
    let Handle::Rgba {
        width,
        height,
        pixels,
        ..
    } = handle
    else {
        return None;
    };
    let (w, h) = (*width as usize, *height as usize);
    if w == 0 || h == 0 || pixels.len() < w * h * 4 {
        return None;
    }
    let turns = quarter_turns.rem_euclid(4);
    if turns == 0 {
        return Some(handle.clone());
    }
    let (out_w, out_h) = if turns % 2 == 1 { (h, w) } else { (w, h) };
    let src = pixels.as_ref();
    let mut dst = vec![0u8; out_w * out_h * 4];
    for y in 0..h {
        for x in 0..w {
            let (nx, ny) = match turns {
                1 => (h - 1 - y, x),
                2 => (w - 1 - x, h - 1 - y),
                3 => (y, w - 1 - x),
                _ => unreachable!(),
            };
            let s = (y * w + x) * 4;
            let d = (ny * out_w + nx) * 4;
            dst[d..d + 4].copy_from_slice(&src[s..s + 4]);
        }
    }
    Some(Handle::from_rgba(out_w as u32, out_h as u32, dst))
}

/// Where `rect` on a page of `size` lies after turning the page clockwise
/// by `quarter_turns`, as the page previews turn.
pub(super) fn turned(rect: Rect, size: Size, quarter_turns: i32) -> Rect {
    let (w, h) = (size.width, size.height);
    match quarter_turns.rem_euclid(4) {
        1 => Rect::new(h - rect.y1, rect.x0, h - rect.y0, rect.x1),
        2 => Rect::new(w - rect.x1, h - rect.y1, w - rect.x0, h - rect.y0),
        3 => Rect::new(rect.y0, w - rect.x1, rect.y1, w - rect.x0),
        _ => rect,
    }
}
