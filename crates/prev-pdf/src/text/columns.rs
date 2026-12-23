use super::*;

impl TextLayout {
    /// Reconciles raw PDF content-stream order with visual reading order:
    /// 1. Folds floating inline fragments (such as superscripts, badges, or
    ///    overlay symbols emitted in a later layer) into their visual line.
    /// 2. Orders lines top-to-bottom within any horizontally overlapping lane
    ///    while preserving multi-column reading order.
    /// 3. Keeps one copy of letters printed over themselves.
    pub fn normalize_reading_order(&mut self) {
        if self.lines.len() > 1 {
            self.merge_inline_fragments();
            self.sort_columns_top_to_bottom();
        }
        self.drop_overprinted_letters();
    }

    /// Keeps one copy of a letter printed over itself: some PDFs make
    /// bold by drawing the same words twice a hair apart, which would
    /// otherwise read (and be found and copied) as "bboolldd".
    fn drop_overprinted_letters(&mut self) {
        for line in &mut self.lines {
            let mut kept: Vec<TextChar> = Vec::with_capacity(line.chars.len());
            for ch in line.chars.drain(..) {
                let bounds = ch.quad.bounds();
                let overprinted = kept.iter().rev().take(4).any(|earlier| {
                    if earlier.character != ch.character {
                        return false;
                    }
                    let other = earlier.quad.bounds();
                    let across = (bounds.x1.min(other.x1) - bounds.x0.max(other.x0)).max(0.0);
                    let down = (bounds.y1.min(other.y1) - bounds.y0.max(other.y0)).max(0.0);
                    let narrower = bounds.width().min(other.width());
                    let shorter = bounds.height().min(other.height());
                    narrower > 0.0
                        && shorter > 0.0
                        && across >= 0.8 * narrower
                        && down >= 0.5 * shorter
                });
                if !overprinted {
                    kept.push(ch);
                }
            }
            line.chars = kept;
        }
    }

    pub(super) fn is_horizontal(line: &TextLine) -> bool {
        let mut horiz = 0usize;
        let mut vert = 0usize;
        for ch in &line.chars {
            let dx = (ch.quad.ur.x - ch.quad.ul.x).abs();
            let dy = (ch.quad.ur.y - ch.quad.ul.y).abs();
            if dx >= dy {
                horiz += 1;
            } else {
                vert += 1;
            }
        }
        horiz > vert
    }

    /// Set level, give or take a slight skew: lines at a slant (labels
    /// drawn at 45° along a diagram) have tall square outlines that would
    /// otherwise look like one row and be shuffled together.
    fn is_level(line: &TextLine) -> bool {
        let (mut across, mut down) = (0.0f32, 0.0f32);
        for ch in &line.chars {
            across += (ch.quad.ur.x - ch.quad.ul.x).abs();
            down += (ch.quad.ur.y - ch.quad.ul.y).abs();
        }
        down <= 0.25 * across
    }

    fn merge_inline_fragments(&mut self) {
        let is_rtl = |line: &TextLine| {
            line.chars.len() >= 2
                && line.chars.first().unwrap().quad.bounds().center().x
                    > line.chars.last().unwrap().quad.bounds().center().x
        };
        let horiz_gap = |a: Rect, b: Rect| {
            if b.x0 > a.x1 {
                b.x0 - a.x1
            } else if a.x0 > b.x1 {
                a.x0 - b.x1
            } else {
                0.0
            }
        };
        let same_row = |host: Rect, cand: Rect| {
            let h_host = (host.y1 - host.y0).max(1.0);
            let h_cand = (cand.y1 - cand.y0).max(1.0);
            let overlap = (host.y1.min(cand.y1) - host.y0.max(cand.y0)).max(0.0);
            if overlap >= 0.4 * h_host.min(h_cand) {
                return true;
            }
            let mid = (cand.y0 + cand.y1) * 0.5;
            h_cand <= h_host * 1.1
                && mid >= host.y0 - 0.35 * h_host
                && mid <= host.y1 + 0.15 * h_host
        };
        // At most a letter's worth of the two lines' widths overlaps.
        let beside = |host: Rect, cand: Rect| {
            let across = (host.x1.min(cand.x1) - host.x0.max(cand.x0)).max(0.0);
            let tall = (host.y1 - host.y0).min(cand.y1 - cand.y0).max(1.0);
            across <= 0.6 * tall
        };
        // Some letter of one line stands over a letter of the other, side
        // by side or one above the other, so sorting them left to right
        // would interleave them. (A raised or lowered mark sits after its
        // letter, not over it.)
        let letters_collide = |host: &TextLine, cand: &TextLine| {
            let boxes = |line: &TextLine| {
                let mut boxes: Vec<Rect> = line
                    .chars
                    .iter()
                    .filter(|ch| !ch.character.is_whitespace())
                    .map(|ch| ch.quad.bounds())
                    .collect();
                boxes.sort_by(|a, b| a.x0.total_cmp(&b.x0));
                boxes
            };
            let (host, cand) = (boxes(host), boxes(cand));
            let widest = host.iter().map(|b| b.width()).fold(0.0f32, f32::max);
            cand.iter().any(|letter| {
                let from = host.partition_point(|b| b.x0 < letter.x0 - widest);
                host[from..]
                    .iter()
                    .take_while(|b| b.x0 < letter.x1)
                    .any(|b| {
                        let across = b.x1.min(letter.x1) - b.x0.max(letter.x0);
                        across > 0.3 * b.width().min(letter.width())
                    })
            })
        };
        // Lines of very different heights: the shorter must be a mark.
        let small_beside_tall = |host: &TextLine, cand: &TextLine| {
            let (h_host, h_cand) = (host.bounds.height(), cand.bounds.height());
            let shorter = if h_host < h_cand { host } else { cand };
            h_host.max(h_cand) <= 1.8 * h_host.min(h_cand).max(1.0)
                || shorter
                    .chars
                    .iter()
                    .filter(|ch| !ch.character.is_whitespace())
                    .count()
                    <= 3
        };
        // Most of the shorter line's height is shared.
        let level = |host: Rect, cand: Rect| {
            let down = (host.y1.min(cand.y1) - host.y0.max(cand.y0)).max(0.0);
            let tall = (host.y1 - host.y0).min(cand.y1 - cand.y0).max(1.0);
            down >= 0.7 * tall
        };

        loop {
            let mut merged_any = false;
            let mut kept: Vec<TextLine> = Vec::with_capacity(self.lines.len());
            for cand in std::mem::take(&mut self.lines) {
                if cand.chars.is_empty() || !Self::is_level(&cand) {
                    kept.push(cand);
                    continue;
                }
                let cand_rtl = is_rtl(&cand);
                let cand_mid_y = (cand.bounds.y0 + cand.bounds.y1) * 0.5;
                let target = kept
                    .iter()
                    .enumerate()
                    .filter(|(_, host)| {
                        // First, as it settles nearly every pair.
                        if !same_row(host.bounds, cand.bounds) {
                            return false;
                        }
                        if host.chars.is_empty() || !Self::is_level(host) {
                            return false;
                        }
                        if cand.chars.len() > 1 && host.chars.len() > 1 && cand_rtl != is_rtl(host)
                        {
                            return false;
                        }
                        // Lines spanning the same stretch of the page are
                        // separate lines unless they share a baseline: slides
                        // set tightly enough that one line's box reaches into
                        // the next would otherwise read as their letters
                        // shuffled together.
                        if !beside(host.bounds, cand.bounds) && !level(host.bounds, cand.bounds) {
                            return false;
                        }
                        // Beside a much taller letter, such as a drop-cap
                        // section number spanning two lines, only a short
                        // mark (a footnote number, a "+") joins: whole lines
                        // of text beside it stay lines of their own.
                        if !small_beside_tall(host, &cand) {
                            return false;
                        }
                        // Joining lines whose letters stand over one another
                        // would shuffle them together ("aciRd)CHO").
                        if letters_collide(host, &cand) {
                            return false;
                        }
                        let h_host = (host.bounds.y1 - host.bounds.y0).max(1.0);
                        // Stay well below table-cell and column gutters so separate
                        // cells/columns are never merged, while still catching inline
                        // superscripts and single-space-separated deferred spans.
                        let max_gap = (h_host * 0.65).clamp(4.0, 9.0);
                        horiz_gap(host.bounds, cand.bounds) <= max_gap
                    })
                    .min_by(|(_, a), (_, b)| {
                        let key = |h: &TextLine| {
                            let gap = horiz_gap(h.bounds, cand.bounds);
                            let dy = ((h.bounds.y0 + h.bounds.y1) * 0.5 - cand_mid_y).abs();
                            (gap, dy)
                        };
                        key(a)
                            .partial_cmp(&key(b))
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .map(|(index, _)| index);

                if let Some(index) = target {
                    let host = &mut kept[index];
                    let h_host = (host.bounds.y1 - host.bounds.y0).max(1.0);
                    let rtl = if host.chars.len() >= 2 {
                        is_rtl(host)
                    } else {
                        cand_rtl
                    };
                    let mut tagged: Vec<(TextChar, bool)> = host
                        .chars
                        .drain(..)
                        .map(|ch| (ch, false))
                        .chain(cand.chars.into_iter().map(|ch| (ch, true)))
                        .collect();
                    tagged.sort_by(|(a, _), (b, _)| {
                        let ax = a.quad.bounds().center().x;
                        let bx = b.quad.bounds().center().x;
                        if rtl {
                            bx.total_cmp(&ax)
                        } else {
                            ax.total_cmp(&bx)
                        }
                    });
                    // Preserve word boundaries when two visually spaced runs merge.
                    let space_threshold = (h_host * 0.18).max(1.5);
                    let mut merged = Vec::with_capacity(tagged.len() + 2);
                    for (idx, (ch, from_cand)) in tagged.iter().copied().enumerate() {
                        if idx > 0 {
                            let (prev, prev_from_cand) = tagged[idx - 1];
                            if prev_from_cand != from_cand
                                && !prev.character.is_whitespace()
                                && !ch.character.is_whitespace()
                            {
                                let pb = prev.quad.bounds();
                                let cb = ch.quad.bounds();
                                let (gap, sx0, sx1) = if rtl {
                                    (pb.x0 - cb.x1, cb.x1, pb.x0)
                                } else {
                                    (cb.x0 - pb.x1, pb.x1, cb.x0)
                                };
                                let both_word_side = prev.character.is_alphanumeric()
                                    && ch.character.is_alphanumeric();
                                let punct_then_word = !prev.character.is_alphanumeric()
                                    && ch.character.is_alphanumeric();
                                if gap >= space_threshold && (both_word_side || punct_then_word) {
                                    merged.push(TextChar {
                                        character: ' ',
                                        quad: Rect::new(
                                            sx0,
                                            pb.y0.min(cb.y0),
                                            sx1,
                                            pb.y1.max(cb.y1),
                                        )
                                        .into(),
                                    });
                                }
                            }
                        }
                        merged.push(ch);
                    }
                    host.chars = merged;
                    host.bounds = host.bounds.union(&cand.bounds);
                    merged_any = true;
                } else {
                    kept.push(cand);
                }
            }
            self.lines = kept;
            if !merged_any {
                break;
            }
        }
    }

    fn sort_columns_top_to_bottom(&mut self) {
        use std::cmp::Reverse;
        use std::collections::BinaryHeap;

        let n = self.lines.len();
        if n <= 1 {
            return;
        }
        let oriented = self.oriented_lines();
        let blocks = self.build_visual_blocks(&oriented, 1.05, 2.1);
        let m = blocks.len();
        if m <= 1 {
            if let Some(only) = blocks.into_iter().next() {
                let mut slots: Vec<Option<TextLine>> = self.lines.drain(..).map(Some).collect();
                self.lines = only
                    .lines
                    .into_iter()
                    .filter_map(|index| slots[index].take())
                    .collect();
            }
            return;
        }
        let mut adj = vec![Vec::new(); m];
        let mut in_degree = vec![0usize; m];
        for i in 0..m {
            if !blocks[i].is_horizontal {
                continue;
            }
            let a = blocks[i].bounds;
            let ya = (a.y0 + a.y1) * 0.5;
            let wa = (a.x1 - a.x0).max(0.0);
            for j in (i + 1)..m {
                if !blocks[j].is_horizontal {
                    continue;
                }
                let b = blocks[j].bounds;
                let wb = (b.x1 - b.x0).max(0.0);
                let x_overlap = a.x1.min(b.x1) - a.x0.max(b.x0);
                let min_overlap = (wa.min(wb) * 0.1).min(1.0);
                if x_overlap <= min_overlap {
                    continue;
                }
                let yb = (b.y0 + b.y1) * 0.5;
                let tol = 0.25 * blocks[i].mean_thickness.min(blocks[j].mean_thickness);
                if ya + tol < yb {
                    adj[i].push(j);
                    in_degree[j] += 1;
                } else if yb + tol < ya {
                    adj[j].push(i);
                    in_degree[i] += 1;
                }
            }
        }

        let mut ready: BinaryHeap<Reverse<(usize, usize)>> = in_degree
            .iter()
            .enumerate()
            .filter_map(|(index, &deg)| {
                (deg == 0).then_some(Reverse((blocks[index].first_index, index)))
            })
            .collect();
        let mut block_order = Vec::with_capacity(m);
        while let Some(Reverse((_, u))) = ready.pop() {
            block_order.push(u);
            for &v in &adj[u] {
                in_degree[v] -= 1;
                if in_degree[v] == 0 {
                    ready.push(Reverse((blocks[v].first_index, v)));
                }
            }
        }
        if block_order.len() != m {
            for (index, &deg) in in_degree.iter().enumerate() {
                if deg > 0 {
                    block_order.push(index);
                }
            }
        }
        let mut slots: Vec<Option<TextLine>> = self.lines.drain(..).map(Some).collect();
        self.lines = block_order
            .into_iter()
            .flat_map(|bi| blocks[bi].lines.iter().copied())
            .filter_map(|index| slots[index].take())
            .collect();
    }
}
