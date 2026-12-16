use super::*;

impl TextLayout {
    /// Text between `from` (drag anchor) and `to` (drag focus), smoothly
    /// handling 2D diagrams, multi-line callout boxes, rotated/slanted labels,
    /// and standard prose alike.
    pub fn select(&self, from: Point, to: Point) -> Option<Selection> {
        self.select_indexed(&self.selection_index(true), from, to)
    }

    pub(super) fn selection_index(&self, indexed: bool) -> SelectionIndex {
        let oriented = self.oriented_lines();
        let blocks = self.group_lines(&oriented, 1.15, 2.2, indexed);
        let mut line_to_block = vec![0usize; self.lines.len()];
        for (bi, block) in blocks.iter().enumerate() {
            for &li in &block.lines {
                line_to_block[li] = bi;
            }
        }

        SelectionIndex {
            oriented,
            blocks,
            line_to_block,
        }
    }

    pub(super) fn select_indexed(
        &self,
        index: &SelectionIndex,
        from: Point,
        to: Point,
    ) -> Option<Selection> {
        self.select_from(index, self.selection_anchor(index, from)?, to)
    }

    pub(super) fn selection_anchor(&self, index: &SelectionIndex, from: Point) -> Option<Anchor> {
        let SelectionIndex {
            oriented, blocks, ..
        } = index;
        if blocks.is_empty() {
            return None;
        }
        let (a_line, a_direct) = match self.hit_line(from, oriented) {
            Some(hit) => hit,
            None => {
                let bi = self.nearest_block_for_point(blocks, oriented, from)?;
                let line = self.nearest_line_in_block(&blocks[bi], oriented, from)?;
                (line, false)
            }
        };
        Some(Anchor {
            point: from,
            caret: self.caret_on_line(a_line, from),
            direct: a_direct,
        })
    }

    pub(super) fn select_from(
        &self,
        index: &SelectionIndex,
        anchor: Anchor,
        to: Point,
    ) -> Option<Selection> {
        let SelectionIndex {
            oriented,
            blocks,
            line_to_block,
        } = index;
        let Anchor {
            point: from,
            caret: a_caret,
            direct: a_direct,
        } = anchor;
        let a_line = a_caret.line;
        let a_block = line_to_block[a_line];

        let b_line = match self.hit_line(to, oriented) {
            Some((line, _)) => line,
            None => {
                let nearest_bi = self.nearest_block_for_point(blocks, oriented, to)?;
                let ab = &blocks[a_block];
                let (a_dist_sq, _, _) = ab.distance_to(from);
                let anchor_near_block = a_direct || a_dist_sq <= (1.5 * ab.mean_thickness).powi(2);
                let (_, _, focus_cross_a) = ab.distance_to(to);
                let mut chosen_bi = nearest_bi;
                if anchor_near_block
                    && nearest_bi != a_block
                    && focus_cross_a <= 0.75 * ab.mean_thickness
                {
                    let nb = &blocks[nearest_bi];
                    let (nb_dist_sq, _, nb_cross) = nb.distance_to(to);
                    if nb_dist_sq > 0.0 {
                        // Stay pinned to the anchor's label/box while dragging
                        // into empty whitespace along its row until the pointer
                        // either enters another block's row or reaches a
                        // same-row neighbor label's edge.
                        if nb_cross > 0.0 && focus_cross_a <= 0.25 * ab.mean_thickness {
                            chosen_bi = a_block;
                        } else {
                            let (mut nb_u_min, mut nb_u_max) = (f32::INFINITY, f32::NEG_INFINITY);
                            for &li in &nb.lines {
                                for ch in &self.lines[li].chars {
                                    let q = ch.quad;
                                    for p in [q.ul, q.ur, q.ll, q.lr] {
                                        let pu = p.x * ab.u.0 + p.y * ab.u.1;
                                        nb_u_min = nb_u_min.min(pu);
                                        nb_u_max = nb_u_max.max(pu);
                                    }
                                }
                            }
                            let anchor_u = from.x * ab.u.0 + from.y * ab.u.1;
                            let focus_u = to.x * ab.u.0 + to.y * ab.u.1;
                            let before_neighbor = if focus_u >= anchor_u {
                                focus_u < nb_u_min
                            } else {
                                focus_u > nb_u_max
                            };
                            if before_neighbor {
                                chosen_bi = a_block;
                            }
                        }
                    }
                }
                self.nearest_line_in_block(&blocks[chosen_bi], oriented, to)?
            }
        };
        let b_block = line_to_block[b_line];
        let b_caret = self.caret_on_line(b_line, to);

        let start = a_caret.min(b_caret);
        let end = a_caret.max(b_caret);
        if a_block == b_block {
            return Some(Selection::range(start, end));
        }

        // Cross-block selection on a 2D diagram/table:
        // 1. Same-row horizontal drag across standalone single-line labels:
        //    select only the labels along that horizontal row in visual order
        //    instead of sweeping through labels far above or below. Multi-line
        //    stacked blocks (ordinary two-column prose) keep continuous reading
        //    order across columns.
        if let (Some(oa), Some(ob)) = (oriented[a_line], oriented[b_line])
            && oa.u.0 * ob.u.0 + oa.u.1 * ob.u.1 > 0.95
            && oa.d.0 * ob.d.0 + oa.d.1 * ob.d.1 > 0.95
        {
            let (bu_min, bu_max, bd_min, bd_max) =
                oa.project_line_extents(&self.lines[b_line], &ob);
            let min_h = oa.thickness.min(ob.thickness);
            let max_h = oa.thickness.max(ob.thickness);
            let bd_mid = 0.5 * (bd_min + bd_max);
            let d_overlap = oa.d_max.min(bd_max) - oa.d_min.max(bd_min);
            let row_d_min = oa.d_min.min(bd_min);
            let row_d_max = oa.d_max.max(bd_max);
            let (_, from_d) = oa.project(from);
            let (_, to_d) = oa.project(to);
            let both_standalone_labels =
                blocks[a_block].lines.len() == 1 && blocks[b_block].lines.len() == 1;
            let same_row = both_standalone_labels
                && (d_overlap >= 0.25 * min_h || (oa.d_mid - bd_mid).abs() <= 0.6 * max_h)
                && from_d >= row_d_min - 0.5 * max_h
                && from_d <= row_d_max + 0.5 * max_h
                && to_d >= row_d_min - 0.5 * max_h
                && to_d <= row_d_max + 0.5 * max_h;
            let a_u_mid = 0.5 * (oa.u_min + oa.u_max);
            let b_u_mid = 0.5 * (bu_min + bu_max);
            if same_row && (a_u_mid - b_u_mid).abs() > 0.5 {
                let (left_caret, left_u_mid, right_caret, right_u_mid) = if a_u_mid <= b_u_mid {
                    (a_caret, a_u_mid, b_caret, b_u_mid)
                } else {
                    (b_caret, b_u_mid, a_caret, a_u_mid)
                };
                let mut row_lines: Vec<(f32, usize)> = Vec::new();
                for (idx, oc) in oriented.iter().enumerate() {
                    let Some(oc) = oc else {
                        continue;
                    };
                    if idx == left_caret.line {
                        row_lines.push((left_u_mid, idx));
                        continue;
                    }
                    if idx == right_caret.line {
                        row_lines.push((right_u_mid, idx));
                        continue;
                    }
                    if oa.u.0 * oc.u.0 + oa.u.1 * oc.u.1 <= 0.95
                        || oa.d.0 * oc.d.0 + oa.d.1 * oc.d.1 <= 0.95
                    {
                        continue;
                    }
                    let (cu_min, cu_max, cd_min, cd_max) =
                        oa.project_line_extents(&self.lines[idx], oc);
                    let cd_mid = 0.5 * (cd_min + cd_max);
                    let cu_mid = 0.5 * (cu_min + cu_max);
                    if cd_mid >= row_d_min - 0.25 * max_h
                        && cd_mid <= row_d_max + 0.25 * max_h
                        && cu_mid >= left_u_mid - 1.0
                        && cu_mid <= right_u_mid + 1.0
                    {
                        row_lines.push((cu_mid, idx));
                    }
                }
                row_lines.sort_by(|(au, ai), (bu, bi)| au.total_cmp(bu).then_with(|| ai.cmp(bi)));
                let mut segments = Vec::with_capacity(row_lines.len());
                for (_, idx) in row_lines {
                    let len = self.lines[idx].chars.len();
                    let s = if idx == left_caret.line {
                        left_caret.offset.min(len)
                    } else {
                        0
                    };
                    let e = if idx == right_caret.line {
                        right_caret.offset.min(len)
                    } else {
                        len
                    };
                    if s < e {
                        segments.push(LineRange {
                            line: idx,
                            start: s,
                            end: e,
                        });
                    }
                }
                if let Some(selection) = Selection::from_segments(segments, true) {
                    return Some(selection);
                }
                return Some(Selection::range(left_caret, left_caret));
            }

            // 2. Multi-row cross-block drag: exclude stray intermediate labels
            //    sitting in a completely unrelated off-lane diagram column.
            if start.line + 1 < end.line {
                let ab = &blocks[a_block];
                let bb = &blocks[b_block];
                let (from_u, from_d) = oa.project(from);
                let (to_u, to_d) = oa.project(to);
                let block_extents_in_a = |block: &VisualBlock| {
                    let (mut u0, mut u1) = (f32::INFINITY, f32::NEG_INFINITY);
                    let (mut d0, mut d1) = (f32::INFINITY, f32::NEG_INFINITY);
                    for &li in &block.lines {
                        let (lu0, lu1, ld0, ld1) = OrientedLine::extents(
                            &self.lines[li],
                            oa.u,
                            oa.d,
                            oriented[li].as_ref(),
                        );
                        u0 = u0.min(lu0);
                        u1 = u1.max(lu1);
                        d0 = d0.min(ld0);
                        d1 = d1.max(ld1);
                    }
                    (u0, u1, d0, d1)
                };
                let (au0, au1, _, _) = block_extents_in_a(ab);
                let (bu0, bu1, _, _) = block_extents_in_a(bb);
                let lane_u_min = au0.min(bu0).min(from_u).min(to_u);
                let lane_u_max = au1.max(bu1).max(from_u).max(to_u);
                let band_d_min = oa.d_min.min(bd_min).min(from_d).min(to_d);
                let band_d_max = oa.d_max.max(bd_max).max(from_d).max(to_d);
                let blocks_share_lane = au1.min(bu1) - au0.max(bu0) > 0.0;

                let mut excluded_any = false;
                let mut segments = Vec::with_capacity(end.line - start.line + 1);
                for li in start.line..=end.line {
                    let len = self.lines[li].chars.len();
                    let s = if li == start.line {
                        start.offset.min(len)
                    } else {
                        0
                    };
                    let e = if li == end.line {
                        end.offset.min(len)
                    } else {
                        len
                    };
                    if li != start.line
                        && li != end.line
                        && let Some(ol) = oriented[li]
                    {
                        let (lu0, lu1, ld0, ld1) = oa.project_line_extents(&self.lines[li], &ol);
                        let h = oa.thickness.max(ol.thickness);
                        let u_gap = if lu1 < lane_u_min {
                            lane_u_min - lu1
                        } else if lu0 > lane_u_max {
                            lu0 - lane_u_max
                        } else {
                            0.0
                        };
                        let d_outside = blocks_share_lane
                            && (ld1 < band_d_min - 1.5 * h || ld0 > band_d_max + 1.5 * h);
                        if u_gap > 1.5 * h || d_outside {
                            excluded_any = true;
                            continue;
                        }
                    }
                    segments.push(LineRange {
                        line: li,
                        start: s,
                        end: e,
                    });
                }
                if excluded_any {
                    return Selection::from_segments(segments, false);
                }
            }
        } else if start.line + 1 < end.line {
            // Mixed orientations (e.g. a rotated diagram axis label and a
            // nearby horizontal label): keep intermediate lines only if they
            // sit inside the drag corridor spanned by the two endpoints.
            let ab = &blocks[a_block];
            let bb = &blocks[b_block];
            let corridor = ab.bounds.union(&bb.bounds).union(&Rect::new(
                from.x.min(to.x),
                from.y.min(to.y),
                from.x.max(to.x),
                from.y.max(to.y),
            ));
            let mut excluded_any = false;
            let mut segments = Vec::with_capacity(end.line - start.line + 1);
            for (li, line) in self
                .lines
                .iter()
                .enumerate()
                .take(end.line + 1)
                .skip(start.line)
            {
                let len = line.chars.len();
                let s = if li == start.line {
                    start.offset.min(len)
                } else {
                    0
                };
                let e = if li == end.line {
                    end.offset.min(len)
                } else {
                    len
                };
                if li != start.line && li != end.line {
                    let b = line.bounds;
                    let overlaps = b.x1 >= corridor.x0
                        && b.x0 <= corridor.x1
                        && b.y1 >= corridor.y0
                        && b.y0 <= corridor.y1;
                    if !overlaps {
                        excluded_any = true;
                        continue;
                    }
                }
                segments.push(LineRange {
                    line: li,
                    start: s,
                    end: e,
                });
            }
            if excluded_any {
                return Selection::from_segments(segments, false);
            }
        }

        Some(Selection::range(start, end))
    }

    /// The word under `point`, for double-click.
    pub fn select_word(&self, point: Point) -> Option<Selection> {
        let caret = self.caret_at(point)?;
        let chars = &self.lines[caret.line].chars;
        let is_word = |index: usize| {
            chars
                .get(index)
                .is_some_and(|char| char.character.is_alphanumeric())
        };
        let anchor = if is_word(caret.offset) {
            caret.offset
        } else {
            caret.offset.checked_sub(1)?
        };
        if !is_word(anchor) {
            return None;
        }
        let start = (0..=anchor)
            .rev()
            .take_while(|index| is_word(*index))
            .last()?;
        let end = (anchor..chars.len())
            .take_while(|index| is_word(*index))
            .last()?
            + 1;
        Some(Selection::range(
            Caret {
                line: caret.line,
                offset: start,
            },
            Caret {
                line: caret.line,
                offset: end,
            },
        ))
    }

    /// The word right under `point`, with its first character's quad,
    /// for Look Up: nothing between words or off the text.
    pub fn word_at(&self, point: Point) -> Option<(String, Quad)> {
        if !self.is_over_text(point) {
            return None;
        }
        let selection = self.select_word(point)?;
        let chars = &self.lines[selection.start.line].chars;
        let word = chars[selection.start.offset..selection.end.offset]
            .iter()
            .map(|char| char.character)
            .collect();
        Some((word, chars[selection.start.offset].quad))
    }

    /// The word right under `point`, its full bounding box across all of its
    /// characters, and whether its line runs vertically (90°/270° rotated text).
    pub fn word_rect_at(&self, point: Point) -> Option<(String, Rect, bool)> {
        if !self.is_over_text(point) {
            return None;
        }
        let selection = self.select_word(point)?;
        let chars = &self.lines[selection.start.line].chars;
        let slice = &chars[selection.start.offset..selection.end.offset];
        let mut rect = slice.first()?.quad.bounds();
        for ch in &slice[1..] {
            let b = ch.quad.bounds();
            rect.x0 = rect.x0.min(b.x0);
            rect.y0 = rect.y0.min(b.y0);
            rect.x1 = rect.x1.max(b.x1);
            rect.y1 = rect.y1.max(b.y1);
        }
        let (ux, uy) = Self::line_direction(chars);
        let word = slice.iter().map(|char| char.character).collect();
        Some((word, rect, uy.abs() > ux.abs()))
    }

    /// The whole line under `point`, for triple-click.
    pub fn select_line(&self, point: Point) -> Option<Selection> {
        let caret = self.caret_at(point)?;
        let line = caret.line;
        Some(Selection::range(
            Caret { line, offset: 0 },
            Caret {
                line,
                offset: self.lines[line].chars.len(),
            },
        ))
    }

    pub fn select_all(&self) -> Option<Selection> {
        let last = self.lines.len().checked_sub(1)?;
        let selection = Selection::range(
            Caret { line: 0, offset: 0 },
            Caret {
                line: last,
                offset: self.lines[last].chars.len(),
            },
        );
        (!selection.is_empty()).then_some(selection)
    }

    fn line_ranges<'a>(
        &'a self,
        selection: &'a Selection,
    ) -> impl Iterator<Item = (usize, usize, usize)> + 'a {
        let first = selection.start.line;
        let limit = selection.end.line.saturating_add(1).min(self.lines.len());
        let count = selection
            .segments
            .as_ref()
            .map_or(limit.saturating_sub(first), Vec::len);
        (0..count).filter_map(move |index| {
            if let Some(segments) = &selection.segments {
                let seg = segments[index];
                let len = self.lines.get(seg.line)?.chars.len();
                return Some((seg.line, seg.start.min(len), seg.end.min(len)));
            }
            let line = first + index;
            let len = self.lines[line].chars.len();
            let start = if line == first {
                selection.start.offset.min(len)
            } else {
                0
            };
            let end = if line == selection.end.line {
                selection.end.offset.min(len)
            } else {
                len
            };
            Some((line, start, end))
        })
    }

    /// One highlight rectangle per selected line.
    pub fn highlight(&self, selection: impl Borrow<Selection>) -> Vec<Rect> {
        self.line_ranges(selection.borrow())
            .filter(|(_, start, end)| start < end)
            .filter_map(|(line, start, end)| {
                self.lines[line].chars[start..end]
                    .iter()
                    .map(|char| char.quad.bounds())
                    .reduce(|a, b| a.union(&b))
            })
            .collect()
    }

    /// One oriented highlight quad per selected line, preserving rotated and
    /// slanted text baselines (such as 90°/270° scanned pages and diagonal
    /// diagram labels) so highlights follow the text direction cleanly instead
    /// of flaring into an axis-aligned box.
    pub fn highlight_quads(&self, selection: impl Borrow<Selection>) -> Vec<Quad> {
        self.collect_quads(selection.borrow(), &mut [])
    }

    pub(super) fn collect_quads(
        &self,
        selection: &Selection,
        cached: &mut [Option<HighlightLine>],
    ) -> Vec<Quad> {
        let ranges = self.line_ranges(selection);
        let mut out = Vec::with_capacity(ranges.size_hint().1.unwrap_or_default());
        for (line, start, end) in ranges {
            if start >= end {
                continue;
            }
            if let Some(Some(old)) = cached.get(line)
                && (old.start, old.end) == (start, end)
            {
                out.push(old.quad);
                continue;
            }
            if let Some(quad) = Self::line_quad(&self.lines[line].chars[start..end]) {
                if let Some(slot) = cached.get_mut(line) {
                    *slot = Some(HighlightLine { start, end, quad });
                }
                out.push(quad);
            }
        }
        out
    }

    fn line_quad(slice: &[TextChar]) -> Option<Quad> {
        let first = slice.first()?.quad;
        let last = slice.last()?.quad;
        let dx = (first.ur.x - first.ul.x).abs() + (last.ur.x - last.ul.x).abs();
        let dy = (first.ur.y - first.ul.y).abs() + (last.ur.y - last.ul.y).abs();
        if dy > 0.25 * dx {
            let u = Self::line_direction(slice);
            let d = Self::line_down(slice, u);
            let (mut u_min, mut u_max) = (f32::INFINITY, f32::NEG_INFINITY);
            let (mut d_min, mut d_max) = (f32::INFINITY, f32::NEG_INFINITY);
            for ch in slice {
                let q = ch.quad;
                for p in [q.ul, q.ur, q.ll, q.lr] {
                    let pu = p.x * u.0 + p.y * u.1;
                    let pd = p.x * d.0 + p.y * d.1;
                    u_min = u_min.min(pu);
                    u_max = u_max.max(pu);
                    d_min = d_min.min(pd);
                    d_max = d_max.max(pd);
                }
            }
            let pt = |pu: f32, pd: f32| Point::new(u.0 * pu + d.0 * pd, u.1 * pu + d.1 * pd);
            Some(Quad {
                ul: pt(u_min, d_min),
                ur: pt(u_max, d_min),
                ll: pt(u_min, d_max),
                lr: pt(u_max, d_max),
            })
        } else {
            slice
                .iter()
                .map(|ch| ch.quad.bounds())
                .reduce(|a, b| a.union(&b))
                .map(Quad::from)
        }
    }

    /// The selected text, with a newline between stacked lines (and a space
    /// between separate same-row diagram/table labels selected horizontally).
    pub fn text(&self, selection: impl Borrow<Selection>) -> String {
        let selection = selection.borrow();
        let separator = if selection.same_row { ' ' } else { '\n' };
        let mut text = String::new();
        for (idx, (line, start, end)) in self.line_ranges(selection).enumerate() {
            if idx > 0 {
                text.push(separator);
            }
            text.extend(
                self.lines[line].chars[start..end]
                    .iter()
                    .map(|char| char.character),
            );
        }
        text
    }
}
