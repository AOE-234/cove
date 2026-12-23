use super::*;

impl TextLayout {
    /// Whether `point` is over a character, for the text cursor.
    pub fn is_over_text(&self, point: Point) -> bool {
        self.lines
            .iter()
            .filter(|line| line.bounds.contains(point))
            .any(|line| {
                line.chars
                    .iter()
                    .any(|char| quad_contains_point(char.quad, point))
            })
    }

    pub(super) fn line_direction(chars: &[TextChar]) -> (f32, f32) {
        let first = chars[0].quad.bounds().center();
        let last = chars[chars.len() - 1].quad.bounds().center();
        let (vx, vy) = (last.x - first.x, last.y - first.y);
        let len = vx.hypot(vy);
        if len > 0.5 {
            (vx / len, vy / len)
        } else {
            let q = chars[0].quad;
            let (qx, qy) = (q.ur.x - q.ul.x, q.ur.y - q.ul.y);
            let qlen = qx.hypot(qy);
            if qlen > 0.5 {
                (qx / qlen, qy / qlen)
            } else {
                (1.0, 0.0)
            }
        }
    }

    pub(super) fn line_down(chars: &[TextChar], u: (f32, f32)) -> (f32, f32) {
        let (mut sx, mut sy) = (0.0f32, 0.0f32);
        for ch in chars {
            sx += ch.quad.ll.x - ch.quad.ul.x;
            sy += ch.quad.ll.y - ch.quad.ul.y;
        }
        let dot = sx * u.0 + sy * u.1;
        let (ox, oy) = (sx - dot * u.0, sy - dot * u.1);
        let len = ox.hypot(oy);
        if len > 0.5 {
            (ox / len, oy / len)
        } else {
            (-u.1, u.0)
        }
    }

    pub(super) fn oriented_lines(&self) -> Vec<Option<OrientedLine>> {
        self.lines.iter().map(OrientedLine::from_line).collect()
    }

    /// Groups closely stacked, same-orientation lines belonging to the same
    /// paragraph, column, or diagram callout box into 1-to-1 vertical chains.
    /// Keeps side-by-side diagram labels, spanning titles/footers, and rotated
    /// axis labels as separate blocks so selection and reading order never
    /// interleave unrelated diagram boxes.
    pub(super) fn build_visual_blocks(
        &self,
        oriented: &[Option<OrientedLine>],
        max_gap_ratio: f32,
        max_center_ratio: f32,
    ) -> Vec<VisualBlock> {
        self.group_lines(oriented, max_gap_ratio, max_center_ratio, true)
    }

    pub(super) fn group_lines(
        &self,
        oriented: &[Option<OrientedLine>],
        max_gap_ratio: f32,
        max_center_ratio: f32,
        indexed: bool,
    ) -> Vec<VisualBlock> {
        let vertical = indexed.then(|| VerticalIndex::new(oriented)).flatten();
        let n = self.lines.len();
        let mut next: Vec<Option<(usize, f32, f32)>> = vec![None; n];
        let mut prev: Vec<Option<(usize, f32, f32)>> = vec![None; n];

        let same_orientation = |a: &OrientedLine, b: &OrientedLine| {
            a.u.0 * b.u.0 + a.u.1 * b.u.1 > 0.95 && a.d.0 * b.d.0 + a.d.1 * b.d.1 > 0.95
        };

        let spans_two_columns = |wide_idx: usize,
                                 wide: &OrientedLine,
                                 narrow_idx: usize,
                                 n_u_min: f32,
                                 n_u_max: f32,
                                 n_d_min: f32,
                                 n_d_max: f32,
                                 n_d_mid: f32,
                                 max_h: f32| {
            let row = vertical.as_ref().map(|v| v.nearby(n_d_mid, v.radius * 2.));
            for pos in 0..row.map_or(n, |r| r.len()) {
                let c_idx = row.map_or(pos, |r| r[pos].1);
                let oc = &oriented[c_idx];
                if c_idx == wide_idx || c_idx == narrow_idx {
                    continue;
                }
                let Some(oc) = oc else {
                    continue;
                };
                if !same_orientation(wide, oc) {
                    continue;
                }
                let (cu_min, cu_max, cd_min, cd_max) =
                    wide.project_line_extents(&self.lines[c_idx], oc);
                let cd_mid = 0.5 * (cd_min + cd_max);
                let same_row = (cd_min < n_d_max && cd_max > n_d_min)
                    || (cd_mid - n_d_mid).abs() <= 0.5 * max_h;
                if !same_row {
                    continue;
                }
                let disjoint_from_narrow = cu_max <= n_u_min || cu_min >= n_u_max;
                let overlaps_wide = wide.u_max.min(cu_max) - wide.u_min.max(cu_min) > 0.0;
                if disjoint_from_narrow && overlaps_wide {
                    return true;
                }
            }
            false
        };

        let mut candidates = Vec::new();
        for a_idx in 0..n {
            let Some(oa) = oriented[a_idx] else {
                continue;
            };
            let a_w = (oa.u_max - oa.u_min).max(1.0);
            let a_u_mid = 0.5 * (oa.u_min + oa.u_max);
            candidates.clear();
            if let Some(v) = &vertical {
                candidates.extend(
                    v.nearby(oa.d_mid, max_center_ratio * v.radius)
                        .iter()
                        .map(|&(_, i)| i),
                );
                candidates.sort_unstable();
            } else {
                candidates.extend(0..n);
            }
            for &b_idx in &candidates {
                if a_idx == b_idx {
                    continue;
                }
                let Some(ob) = oriented[b_idx] else {
                    continue;
                };
                if !same_orientation(&oa, &ob) {
                    continue;
                }
                let min_h = oa.thickness.min(ob.thickness);
                let max_h = oa.thickness.max(ob.thickness);
                if max_h > 1.8 * min_h {
                    continue;
                }
                let (bu_min, bu_max, bd_min, bd_max) =
                    oa.project_line_extents(&self.lines[b_idx], &ob);
                let bd_mid = 0.5 * (bd_min + bd_max);
                let center_dy = bd_mid - oa.d_mid;
                if center_dy <= 0.35 * min_h || bd_min < oa.d_min - 0.15 * min_h {
                    continue;
                }
                let gap = (bd_min - oa.d_max).max(0.0);
                if gap > max_gap_ratio * max_h || center_dy > max_center_ratio * max_h {
                    continue;
                }
                let b_w = (bu_max - bu_min).max(1.0);
                let b_u_mid = 0.5 * (bu_min + bu_max);
                let overlap = oa.u_max.min(bu_max) - oa.u_min.max(bu_min);
                if overlap <= 0.0 {
                    continue;
                }
                let aligned = (oa.u_min - bu_min).abs() <= 2.0 * max_h
                    || (oa.u_max - bu_max).abs() <= 2.0 * max_h
                    || (a_u_mid - b_u_mid).abs() <= 1.5 * max_h
                    || overlap >= 0.5 * a_w.max(b_w);
                if !aligned {
                    continue;
                }
                let (au_min, au_max, ad_min, ad_max) =
                    ob.project_line_extents(&self.lines[a_idx], &oa);
                let ad_mid = 0.5 * (ad_min + ad_max);
                if spans_two_columns(
                    a_idx, &oa, b_idx, bu_min, bu_max, bd_min, bd_max, bd_mid, max_h,
                ) || spans_two_columns(
                    b_idx, &ob, a_idx, au_min, au_max, ad_min, ad_max, ad_mid, max_h,
                ) {
                    continue;
                }
                let better = |cur: Option<(usize, f32, f32)>| match cur {
                    None => true,
                    Some((_, cur_dy, cur_ov)) => {
                        center_dy + 0.5 < cur_dy
                            || ((center_dy - cur_dy).abs() <= 0.5 && overlap > cur_ov)
                    }
                };
                if better(next[a_idx]) {
                    next[a_idx] = Some((b_idx, center_dy, overlap));
                }
                if better(prev[b_idx]) {
                    prev[b_idx] = Some((a_idx, center_dy, overlap));
                }
            }
        }

        // Keep only mutual 1-to-1 links so chains never branch or merge columns.
        let mut link_next: Vec<Option<usize>> = vec![None; n];
        let mut has_prev = vec![false; n];
        for a_idx in 0..n {
            if let Some((b_idx, _, _)) = next[a_idx]
                && prev[b_idx].is_some_and(|(p, _, _)| p == a_idx)
            {
                link_next[a_idx] = Some(b_idx);
                has_prev[b_idx] = true;
            }
        }

        let mut visited = vec![false; n];
        let mut blocks = Vec::new();
        for start in 0..n {
            if visited[start] || has_prev[start] {
                continue;
            }
            let mut chain = Vec::new();
            let mut cur = Some(start);
            while let Some(idx) = cur {
                if visited[idx] {
                    break;
                }
                visited[idx] = true;
                chain.push(idx);
                cur = link_next[idx];
            }
            blocks.push(self.make_visual_block(chain, oriented));
        }
        // Defensively collect any remaining lines (cannot happen for strict `d_mid`).
        for (idx, seen) in visited.iter().enumerate() {
            if !seen {
                blocks.push(self.make_visual_block(vec![idx], oriented));
            }
        }
        blocks
    }

    fn make_visual_block(
        &self,
        lines: Vec<usize>,
        oriented: &[Option<OrientedLine>],
    ) -> VisualBlock {
        let first_index = lines.iter().copied().min().unwrap_or(0);
        let first_o = lines.iter().find_map(|&idx| oriented[idx]);
        let (u, d) = first_o.map_or(((1.0, 0.0), (0.0, 1.0)), |o| (o.u, o.d));
        let (mut u_min, mut u_max) = (f32::INFINITY, f32::NEG_INFINITY);
        let (mut d_min, mut d_max) = (f32::INFINITY, f32::NEG_INFINITY);
        let mut thickness_sum = 0.0f32;
        let mut thickness_count = 0usize;
        let mut bounds: Option<Rect> = None;
        let mut horizontal_count = 0usize;
        let mut non_empty_count = 0usize;
        for &idx in &lines {
            let line = &self.lines[idx];
            if line.chars.is_empty() {
                continue;
            }
            non_empty_count += 1;
            if Self::is_horizontal(line) {
                horizontal_count += 1;
            }
            bounds = Some(match bounds {
                Some(acc) => acc.union(&line.bounds),
                None => line.bounds,
            });
            if let Some(o) = oriented[idx] {
                thickness_sum += o.thickness;
                thickness_count += 1;
            }
            let (left, right, top, bottom) = match (&first_o, &oriented[idx]) {
                (Some(axes), Some(own)) => axes.project_line_extents(line, own),
                _ => OrientedLine::extents(&line.chars, u, d),
            };
            u_min = u_min.min(left);
            u_max = u_max.max(right);
            d_min = d_min.min(top);
            d_max = d_max.max(bottom);
        }
        if !u_min.is_finite() {
            u_min = 0.0;
            u_max = 0.0;
            d_min = 0.0;
            d_max = 0.0;
        }
        VisualBlock {
            lines,
            u,
            d,
            u_min,
            u_max,
            d_min,
            d_max,
            mean_thickness: if thickness_count > 0 {
                (thickness_sum / thickness_count as f32).max(1.0)
            } else {
                1.0
            },
            bounds: bounds.unwrap_or_default(),
            first_index,
            is_horizontal: non_empty_count > 0 && horizontal_count * 2 >= non_empty_count,
        }
    }

    pub(super) fn caret_on_line(&self, line: usize, point: Point) -> Caret {
        let chars = &self.lines[line].chars;
        if chars.is_empty() {
            return Caret { line, offset: 0 };
        }
        let first = chars[0].quad.bounds().center();
        let (ux, uy) = Self::line_direction(chars);
        let proj = |p: Point| (p.x - first.x) * ux + (p.y - first.y) * uy;
        let target = proj(point);
        let offset = chars
            .iter()
            .position(|char| proj(char.quad.bounds().center()) > target)
            .unwrap_or(chars.len());
        Caret { line, offset }
    }

    /// Resolves `point` to the best line index and whether `point` directly hit
    /// a character quad or tight oriented line strip (as opposed to snapping
    /// from surrounding whitespace).
    pub(super) fn hit_line(
        &self,
        point: Point,
        oriented: &[Option<OrientedLine>],
    ) -> Option<(usize, bool)> {
        // Tier 0: direct hit inside an oriented character quad. When multiple
        // tight or overlapping lines contain `point`, prefer the one whose
        // baseline center (then hit character center) is closest.
        let mut best_char: Option<(usize, f32, f32)> = None;
        for (idx, line) in self.lines.iter().enumerate() {
            if line.chars.is_empty() || !line.bounds.contains(point) {
                continue;
            }
            let Some(o) = oriented[idx] else {
                continue;
            };
            let mut min_char_d2: Option<f32> = None;
            for ch in &line.chars {
                if quad_contains_point(ch.quad, point) {
                    let c = ch.quad.bounds().center();
                    let d2 = (point.x - c.x).powi(2) + (point.y - c.y).powi(2);
                    min_char_d2 = Some(min_char_d2.map_or(d2, |prev| prev.min(d2)));
                }
            }
            if let Some(char_d2) = min_char_d2 {
                let (_, _, center_cross) = o.distance_to(point);
                let replace = best_char.is_none_or(|(_, best_cc, best_d2)| {
                    center_cross + 0.25 < best_cc
                        || ((center_cross - best_cc).abs() <= 0.25 && char_d2 < best_d2)
                });
                if replace {
                    best_char = Some((idx, center_cross, char_d2));
                }
            }
        }
        if let Some((idx, _, _)) = best_char {
            return Some((idx, true));
        }

        // Tier 1: inside a line's tight oriented strip (spaces or tiny kerning
        // gaps inside a line, without letting slanted AABB corners hijack hits).
        let mut best_strip: Option<(usize, f32, f32)> = None;
        for (idx, o) in oriented.iter().enumerate() {
            let Some(o) = o else {
                continue;
            };
            let (along, cross, center_cross) = o.distance_to(point);
            if along == 0.0 && cross == 0.0 {
                let char_d2 = self.lines[idx]
                    .chars
                    .iter()
                    .map(|ch| {
                        let c = ch.quad.bounds().center();
                        (point.x - c.x).powi(2) + (point.y - c.y).powi(2)
                    })
                    .fold(f32::INFINITY, f32::min);
                let replace = best_strip.is_none_or(|(_, best_cc, best_d2)| {
                    center_cross + 0.25 < best_cc
                        || ((center_cross - best_cc).abs() <= 0.25 && char_d2 < best_d2)
                });
                if replace {
                    best_strip = Some((idx, center_cross, char_d2));
                }
            }
        }
        if let Some((idx, _, _)) = best_strip {
            return Some((idx, true));
        }

        None
    }

    pub(super) fn nearest_line_in_block(
        &self,
        block: &VisualBlock,
        oriented: &[Option<OrientedLine>],
        point: Point,
    ) -> Option<usize> {
        block
            .lines
            .iter()
            .copied()
            .filter_map(|idx| {
                let o = oriented[idx]?;
                let (along, cross, center_cross) = o.distance_to(point);
                Some((idx, (cross, along, center_cross)))
            })
            .min_by(|(_, a), (_, b)| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(idx, _)| idx)
    }

    pub(super) fn nearest_block_for_point(
        &self,
        blocks: &[VisualBlock],
        oriented: &[Option<OrientedLine>],
        point: Point,
    ) -> Option<usize> {
        blocks
            .iter()
            .enumerate()
            .filter(|(_, block)| block.lines.iter().any(|&idx| oriented[idx].is_some()))
            .min_by(|(_, a), (_, b)| {
                let key = |block: &VisualBlock| {
                    let (block_d2, _, _) = block.distance_to(point);
                    let line_d2 = block
                        .lines
                        .iter()
                        .filter_map(|&idx| oriented[idx])
                        .map(|o| {
                            let (along, cross, _) = o.distance_to(point);
                            along * along + cross * cross
                        })
                        .fold(f32::INFINITY, f32::min);
                    (block_d2, line_d2)
                };
                key(a)
                    .partial_cmp(&key(b))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(bi, _)| bi)
    }

    /// The caret nearest to `point`: on the closest line, before the first
    /// character whose center lies ahead of `point` along that line's reading
    /// direction (supporting upright 0°, upside-down 180°, slanted diagram
    /// labels, and rotated 90°/270° vertical lines equally).
    pub fn caret_at(&self, point: Point) -> Option<Caret> {
        let oriented = self.oriented_lines();
        if let Some((line, _)) = self.hit_line(point, &oriented) {
            return Some(self.caret_on_line(line, point));
        }
        let line = self.nearest_line_with(point, &oriented)?;
        Some(self.caret_on_line(line, point))
    }

    fn nearest_line_with(&self, point: Point, oriented: &[Option<OrientedLine>]) -> Option<usize> {
        let blocks = self.build_visual_blocks(oriented, 1.15, 2.2);
        let bi = self.nearest_block_for_point(&blocks, oriented, point)?;
        self.nearest_line_in_block(&blocks[bi], oriented, point)
    }
}
