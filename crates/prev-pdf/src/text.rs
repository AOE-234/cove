//! Page text in reading order, and text selection between two points.

use crate::geometry::{Point, Quad, Rect};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct TextLayout {
    pub lines: Vec<TextLine>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextLine {
    pub bounds: Rect,
    pub chars: Vec<TextChar>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextChar {
    pub character: char,
    pub quad: Quad,
}

/// A position between characters: before `chars[offset]` of `lines[line]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Caret {
    pub line: usize,
    pub offset: usize,
}

/// Selected text as a half-open range of carets in reading order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    pub start: Caret,
    pub end: Caret,
}

impl Selection {
    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }
}

impl TextLayout {
    pub fn is_empty(&self) -> bool {
        self.lines.iter().all(|line| line.chars.is_empty())
    }

    /// Reconciles raw PDF content-stream order with visual reading order:
    /// 1. Folds floating inline fragments (such as superscripts, badges, or
    ///    overlay symbols emitted in a later layer) into their visual line.
    /// 2. Orders lines top-to-bottom within any horizontally overlapping lane
    ///    while preserving multi-column reading order.
    pub fn normalize_reading_order(&mut self) {
        if self.lines.len() <= 1 {
            return;
        }
        self.merge_inline_fragments();
        self.sort_columns_top_to_bottom();
    }

    fn is_horizontal(line: &TextLine) -> bool {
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

        loop {
            let mut merged_any = false;
            let mut kept: Vec<TextLine> = Vec::with_capacity(self.lines.len());
            for cand in std::mem::take(&mut self.lines) {
                if cand.chars.is_empty() || !Self::is_horizontal(&cand) {
                    kept.push(cand);
                    continue;
                }
                let cand_rtl = is_rtl(&cand);
                let cand_mid_y = (cand.bounds.y0 + cand.bounds.y1) * 0.5;
                let target = kept
                    .iter()
                    .enumerate()
                    .filter(|(_, host)| {
                        if host.chars.is_empty() || !Self::is_horizontal(host) {
                            return false;
                        }
                        if cand.chars.len() > 1 && host.chars.len() > 1 && cand_rtl != is_rtl(host)
                        {
                            return false;
                        }
                        if !same_row(host.bounds, cand.bounds) {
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
        let horizontal: Vec<bool> = self.lines.iter().map(Self::is_horizontal).collect();
        let mut adj = vec![Vec::new(); n];
        let mut in_degree = vec![0usize; n];
        for i in 0..n {
            if self.lines[i].chars.is_empty() || !horizontal[i] {
                continue;
            }
            let a = self.lines[i].bounds;
            let ha = (a.y1 - a.y0).max(1.0);
            let ya = (a.y0 + a.y1) * 0.5;
            let wa = (a.x1 - a.x0).max(0.0);
            for j in (i + 1)..n {
                if self.lines[j].chars.is_empty() || !horizontal[j] {
                    continue;
                }
                let b = self.lines[j].bounds;
                let wb = (b.x1 - b.x0).max(0.0);
                let x_overlap = a.x1.min(b.x1) - a.x0.max(b.x0);
                let min_overlap = (wa.min(wb) * 0.1).min(1.0);
                if x_overlap <= min_overlap {
                    continue;
                }
                let hb = (b.y1 - b.y0).max(1.0);
                let yb = (b.y0 + b.y1) * 0.5;
                let tol = 0.25 * ha.min(hb);
                if ya + tol < yb {
                    adj[i].push(j);
                    in_degree[j] += 1;
                } else if yb + tol < ya {
                    adj[j].push(i);
                    in_degree[i] += 1;
                }
            }
        }

        let mut ready: BinaryHeap<Reverse<usize>> = in_degree
            .iter()
            .enumerate()
            .filter_map(|(index, &deg)| (deg == 0).then_some(Reverse(index)))
            .collect();
        let mut order = Vec::with_capacity(n);
        while let Some(Reverse(u)) = ready.pop() {
            order.push(u);
            for &v in &adj[u] {
                in_degree[v] -= 1;
                if in_degree[v] == 0 {
                    ready.push(Reverse(v));
                }
            }
        }
        if order.len() != n {
            // Unreachable for strict center-y ordering, but preserve all lines defensively.
            for (index, &deg) in in_degree.iter().enumerate() {
                if deg > 0 {
                    order.push(index);
                }
            }
        }
        let mut slots: Vec<Option<TextLine>> = self.lines.drain(..).map(Some).collect();
        self.lines = order
            .into_iter()
            .filter_map(|index| slots[index].take())
            .collect();
    }

    /// Whether `point` is over a character, for the text cursor.
    pub fn is_over_text(&self, point: Point) -> bool {
        self.lines
            .iter()
            .filter(|line| line.bounds.contains(point))
            .any(|line| {
                line.chars
                    .iter()
                    .any(|char| char.quad.bounds().contains(point))
            })
    }

    /// The caret nearest to `point`: on the closest line, before the first
    /// character whose center is right of the point.
    pub fn caret_at(&self, point: Point) -> Option<Caret> {
        let line = self.nearest_line(point)?;
        let chars = &self.lines[line].chars;
        let offset = chars
            .iter()
            .position(|char| char.quad.bounds().center().x > point.x)
            .unwrap_or(chars.len());
        Some(Caret { line, offset })
    }

    fn nearest_line(&self, point: Point) -> Option<usize> {
        let distance = |bounds: &Rect| {
            let vertical = if point.y < bounds.y0 {
                bounds.y0 - point.y
            } else if point.y > bounds.y1 {
                point.y - bounds.y1
            } else {
                0.0
            };
            let horizontal = if point.x < bounds.x0 {
                bounds.x0 - point.x
            } else if point.x > bounds.x1 {
                point.x - bounds.x1
            } else {
                0.0
            };
            (vertical, horizontal)
        };
        self.lines
            .iter()
            .enumerate()
            .filter(|(_, line)| !line.chars.is_empty())
            .min_by(|(_, a), (_, b)| {
                distance(&a.bounds)
                    .partial_cmp(&distance(&b.bounds))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(index, _)| index)
    }

    /// Text between the carets nearest to `from` and `to`, in either order.
    pub fn select(&self, from: Point, to: Point) -> Option<Selection> {
        let (a, b) = (self.caret_at(from)?, self.caret_at(to)?);
        Some(Selection {
            start: a.min(b),
            end: a.max(b),
        })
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
        Some(Selection {
            start: Caret {
                line: caret.line,
                offset: start,
            },
            end: Caret {
                line: caret.line,
                offset: end,
            },
        })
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

    /// The whole line under `point`, for triple-click.
    pub fn select_line(&self, point: Point) -> Option<Selection> {
        let line = self.nearest_line(point)?;
        Some(Selection {
            start: Caret { line, offset: 0 },
            end: Caret {
                line,
                offset: self.lines[line].chars.len(),
            },
        })
    }

    pub fn select_all(&self) -> Option<Selection> {
        let last = self.lines.len().checked_sub(1)?;
        let selection = Selection {
            start: Caret { line: 0, offset: 0 },
            end: Caret {
                line: last,
                offset: self.lines[last].chars.len(),
            },
        };
        (!selection.is_empty()).then_some(selection)
    }

    fn line_ranges(
        &self,
        selection: Selection,
    ) -> impl Iterator<Item = (usize, usize, usize)> + '_ {
        (selection.start.line..=selection.end.line.min(self.lines.len().saturating_sub(1))).map(
            move |line| {
                let len = self.lines[line].chars.len();
                let start = if line == selection.start.line {
                    selection.start.offset.min(len)
                } else {
                    0
                };
                let end = if line == selection.end.line {
                    selection.end.offset.min(len)
                } else {
                    len
                };
                (line, start, end)
            },
        )
    }

    /// One highlight rectangle per selected line.
    pub fn highlight(&self, selection: Selection) -> Vec<Rect> {
        self.line_ranges(selection)
            .filter(|(_, start, end)| start < end)
            .filter_map(|(line, start, end)| {
                self.lines[line].chars[start..end]
                    .iter()
                    .map(|char| char.quad.bounds())
                    .reduce(|a, b| a.union(&b))
            })
            .collect()
    }

    /// The selected text, with a newline between lines.
    pub fn text(&self, selection: Selection) -> String {
        let mut text = String::new();
        for (line, start, end) in self.line_ranges(selection) {
            if line != selection.start.line {
                text.push('\n');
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines of monospaced text, 10 points per character and 20 per line.
    fn layout(lines: &[&str]) -> TextLayout {
        TextLayout {
            lines: lines
                .iter()
                .enumerate()
                .map(|(row, content)| {
                    let y = row as f32 * 20.0;
                    let chars: Vec<TextChar> = content
                        .chars()
                        .enumerate()
                        .map(|(column, character)| TextChar {
                            character,
                            quad: Rect::new(
                                column as f32 * 10.0,
                                y,
                                column as f32 * 10.0 + 10.0,
                                y + 12.0,
                            )
                            .into(),
                        })
                        .collect();
                    let width = content.chars().count() as f32 * 10.0;
                    TextLine {
                        bounds: Rect::new(0.0, y, width, y + 12.0),
                        chars,
                    }
                })
                .collect(),
        }
    }

    #[test]
    fn selects_within_a_line_in_either_direction() {
        let text = layout(&["hello world"]);
        let forward = text
            .select(Point::new(1.0, 5.0), Point::new(52.0, 5.0))
            .unwrap();
        assert_eq!(text.text(forward), "hello");
        let backward = text
            .select(Point::new(52.0, 5.0), Point::new(1.0, 5.0))
            .unwrap();
        assert_eq!(forward, backward);
        assert_eq!(
            text.highlight(forward),
            vec![Rect::new(0.0, 0.0, 50.0, 12.0)]
        );
    }

    #[test]
    fn selects_across_lines() {
        let text = layout(&["first line", "second line", "third"]);
        let selection = text
            .select(Point::new(62.0, 5.0), Point::new(22.0, 45.0))
            .unwrap();
        assert_eq!(text.text(selection), "line\nsecond line\nth");
        assert_eq!(text.highlight(selection).len(), 3);
    }

    #[test]
    fn points_outside_text_snap_to_the_nearest_line() {
        let text = layout(&["abc", "def"]);
        let caret = text.caret_at(Point::new(500.0, 25.0)).unwrap();
        assert_eq!(caret, Caret { line: 1, offset: 3 });
        let above = text.caret_at(Point::new(-5.0, -50.0)).unwrap();
        assert_eq!(above, Caret { line: 0, offset: 0 });
        assert!(text.is_over_text(Point::new(5.0, 5.0)));
        assert!(!text.is_over_text(Point::new(5.0, 15.0)));
    }

    #[test]
    fn word_and_line_selection() {
        let text = layout(&["one two, three"]);
        let word = text.select_word(Point::new(55.0, 5.0)).unwrap();
        assert_eq!(text.text(word), "two");
        assert_eq!(
            text.select_word(Point::new(75.0, 5.0))
                .map(|word| text.text(word)),
            None
        );
        let line = text.select_line(Point::new(5.0, 5.0)).unwrap();
        assert_eq!(text.text(line), "one two, three");
    }

    #[test]
    fn select_all_and_empty_layouts() {
        let text = layout(&["a", "", "b"]);
        assert_eq!(text.text(text.select_all().unwrap()), "a\n\nb");
        let empty = TextLayout::default();
        assert!(empty.is_empty());
        assert_eq!(
            empty.select(Point::new(0.0, 0.0), Point::new(1.0, 1.0)),
            None
        );
        assert_eq!(empty.select_all(), None);
    }

    fn line_at(content: &str, x0: f32, y0: f32, char_w: f32, h: f32) -> TextLine {
        let chars: Vec<TextChar> = content
            .chars()
            .enumerate()
            .map(|(i, character)| {
                let cx0 = x0 + i as f32 * char_w;
                TextChar {
                    character,
                    quad: Rect::new(cx0, y0, cx0 + char_w, y0 + h).into(),
                }
            })
            .collect();
        let x1 = x0 + content.chars().count() as f32 * char_w;
        TextLine {
            bounds: Rect::new(x0, y0, x1, y0 + h),
            chars,
        }
    }

    #[test]
    fn late_overlay_markers_fold_into_their_visual_line_instead_of_selecting_the_page() {
        // Simulates a study guide whose superscript `+` markers sit in a later
        // PDF layer emitted after the body items and bottom diagram.
        let mut text = TextLayout {
            lines: vec![
                line_at(
                    "1. Lowering plasma volume and pressure.",
                    100.0,
                    200.0,
                    6.0,
                    12.0,
                ),
                line_at(
                    "2. The juxtaglomerular apparatus releases renin.",
                    100.0,
                    230.0,
                    6.0,
                    12.0,
                ),
                line_at(
                    "Diagram: liver -> angiotensinogen -> renin",
                    100.0,
                    500.0,
                    6.0,
                    12.0,
                ),
                // Superscript `+` drawn right after "pressure." (`x1 = 334`), emitted last.
                line_at("+", 336.0, 198.0, 5.0, 8.0),
            ],
        };
        // Before normalization, nudging onto `+` sweeps across item 2 and the diagram.
        let raw = text
            .select(Point::new(102.0, 206.0), Point::new(340.0, 202.0))
            .unwrap();
        assert!(text.text(raw).contains("Diagram"));

        text.normalize_reading_order();
        assert_eq!(text.lines.len(), 3);
        let fixed = text
            .select(Point::new(102.0, 206.0), Point::new(380.0, 206.0))
            .unwrap();
        let selected = text.text(fixed);
        assert_eq!(selected, "1. Lowering plasma volume and pressure.+");
        assert!(!selected.contains("juxtaglomerular"));
        assert!(!selected.contains("Diagram"));
    }

    #[test]
    fn out_of_order_blocks_sort_top_to_bottom_without_interleaving_two_columns() {
        let mut text = TextLayout {
            lines: vec![
                line_at("Footer across both columns", 40.0, 740.0, 16.0, 12.0),
                line_at("Left column line 2", 40.0, 140.0, 7.0, 12.0),
                line_at("Left column line 1", 40.0, 120.0, 7.0, 12.0),
                line_at("Right column line 1", 320.0, 120.0, 7.0, 12.0),
                line_at("Right column line 2", 320.0, 140.0, 7.0, 12.0),
                line_at(
                    "Full-width title across both columns",
                    40.0,
                    40.0,
                    12.0,
                    14.0,
                ),
            ],
        };
        text.normalize_reading_order();
        let ordered: Vec<String> = text
            .lines
            .iter()
            .map(|l| l.chars.iter().map(|c| c.character).collect())
            .collect();
        assert_eq!(
            ordered,
            vec![
                "Full-width title across both columns",
                "Left column line 1",
                "Left column line 2",
                "Right column line 1",
                "Right column line 2",
                "Footer across both columns",
            ]
        );
    }

    #[test]
    fn rtl_inline_fragment_merge_preserves_right_to_left_order() {
        let rtl_chars = vec![
            TextChar {
                character: 'א',
                quad: Rect::new(220.0, 100.0, 230.0, 112.0).into(),
            },
            TextChar {
                character: 'ב',
                quad: Rect::new(210.0, 100.0, 220.0, 112.0).into(),
            },
        ];
        let extra = TextLine {
            bounds: Rect::new(200.0, 100.0, 208.0, 112.0),
            chars: vec![TextChar {
                character: 'ג',
                quad: Rect::new(200.0, 100.0, 208.0, 112.0).into(),
            }],
        };
        let mut text = TextLayout {
            lines: vec![
                TextLine {
                    bounds: Rect::new(210.0, 100.0, 230.0, 112.0),
                    chars: rtl_chars,
                },
                extra,
            ],
        };
        text.normalize_reading_order();
        assert_eq!(text.lines.len(), 1);
        let word: String = text.lines[0].chars.iter().map(|c| c.character).collect();
        assert_eq!(word, "אבג");
    }

    #[test]
    fn table_cells_and_rotated_labels_stay_distinct_while_spaced_spans_keep_word_spaces() {
        // 1. Ruled table cells `15` and `30` separated by 13.6 pt must stay distinct.
        let mut table = TextLayout {
            lines: vec![
                line_at("15", 100.0, 200.0, 6.0, 12.0),
                line_at("30", 125.6, 200.0, 6.0, 12.0),
            ],
        };
        table.normalize_reading_order();
        assert_eq!(table.lines.len(), 2);
        let word = table.select_word(Point::new(105.0, 206.0)).unwrap();
        assert_eq!(table.text(word), "15");
        let line = table.select_line(Point::new(105.0, 206.0)).unwrap();
        assert_eq!(table.text(line), "15");

        // 2. Deferred bold word `renal` emitted after `Grade` and `work` with visible word spaces.
        let mut spans = TextLayout {
            lines: vec![
                line_at("Grade", 100.0, 200.0, 6.0, 12.0),
                line_at("work", 168.0, 200.0, 6.0, 12.0),
                line_at("Next paragraph", 100.0, 240.0, 6.0, 12.0),
                line_at("renal", 134.0, 200.0, 6.0, 12.0),
            ],
        };
        spans.normalize_reading_order();
        let word = spans.select_word(Point::new(145.0, 206.0)).unwrap();
        assert_eq!(spans.text(word), "renal");
        let line = spans.select_line(Point::new(145.0, 206.0)).unwrap();
        assert_eq!(spans.text(line), "Grade renal work");

        // 3. Rotated 90-degree vertical `AXIS` label beside horizontal `Score`.
        let vert_chars: Vec<TextChar> = "AXIS"
            .chars()
            .enumerate()
            .map(|(i, character)| {
                let y = 216.0 - i as f32 * 8.0;
                TextChar {
                    character,
                    quad: Quad {
                        ul: Point::new(80.0, y),
                        ur: Point::new(80.0, y - 8.0),
                        ll: Point::new(92.0, y),
                        lr: Point::new(92.0, y - 8.0),
                    },
                }
            })
            .collect();
        let mut rotated = TextLayout {
            lines: vec![
                TextLine {
                    bounds: Rect::new(80.0, 184.0, 92.0, 216.0),
                    chars: vert_chars,
                },
                line_at("Score", 96.0, 198.0, 6.0, 12.0),
            ],
        };
        rotated.normalize_reading_order();
        assert_eq!(rotated.lines.len(), 2);
        let word = rotated.select_word(Point::new(105.0, 204.0)).unwrap();
        assert_eq!(rotated.text(word), "Score");
        let line = rotated.select_line(Point::new(105.0, 204.0)).unwrap();
        assert_eq!(rotated.text(line), "Score");
    }
}
