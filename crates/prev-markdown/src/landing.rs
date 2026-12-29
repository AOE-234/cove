//! Opens the editor at the passage being read: finds its place in the source,
//! then has the editor show that line at the top. The editor scrolls only as
//! far as its cursor needs, so a line comes to the top when the cursor returns
//! to it from a page further down, once the editor has been laid out there.
//! A sliver left at the top of the page is not what is being read.
use super::*;
use std::ops::Range;

use iced::widget::text_editor::{Cursor, Position};
use pulldown_cmark::{Event, Tag};

const LEAD: f32 = 24.;
const SAME: usize = 240;

impl MarkdownWindow {
    fn passage(&self) -> Option<usize> {
        let mut geometry = self.geometry.clone();
        if self.split_active
            && self.results.reference
            && let Some((y, travel)) = self.split_positions[1]
        {
            geometry.y = y / travel.max(1.) * geometry.extent;
        }
        if geometry.y < 1. {
            return Some(0);
        }
        geometry.y += LEAD;
        let (block, fraction) = geometry.anchor().block?;
        let text = self.edit.text();
        let range = match block.checked_sub(self.front.blocks()) {
            Some(block) => block_source(text, block)?,
            None => 0..markdown::front_matter(text),
        };
        let column = match self.measured {
            Some(layout) if self.full_width => layout.page.width,
            _ => MAX_WIDTH * self.zoom(),
        };
        let columns = (column / (f32::from(self.font_size) * 0.5)).max(1.) as usize;
        Some(range.start + line_down(&text[range], fraction.max(0.), columns))
    }

    /// Shows the passage being read at the top of the editor. The same passage
    /// as last time keeps the cursor and view the editor was left with.
    pub(super) fn land(&mut self) -> Option<Task<Message>> {
        if !self.search_source() {
            return None;
        }
        let offset = self.passage()?;
        let (line, column) = format::position(self.edit.text(), offset);
        let last = self.edit.landed.replace((line, column)).unwrap_or_default();
        if last.0 == line && last.1.abs_diff(column) < SAME {
            return None;
        }
        let row = f32::from(self.font_size) * 0.875 * 1.55;
        let page = (self.geometry.viewport / row).ceil() as usize + 1;
        let last = self.edit.editor_mut().line_count().saturating_sub(1);
        let past = Position {
            line: (line + page).min(last),
            column: 0,
        };
        self.edit.point(past);
        let at = Position { line, column };
        let laid_out = self.measure_geometry();
        Some(laid_out.map(move |_| Message::EditorPlaced { past, at }))
    }

    pub(super) fn placed(&mut self, past: Position, at: Position) -> Task<Message> {
        let waiting = Cursor {
            position: past,
            selection: None,
        };
        if !self.search_source() || self.edit.editor_mut().cursor() != waiting {
            return Task::none();
        }
        self.edit.point(at);
        if self.query.trim().is_empty() {
            return Task::none();
        }
        let _ = self.refresh_find(false);
        self.step_match(0)
    }
}

fn block_source(text: &str, index: usize) -> Option<Range<usize>> {
    let (_, source) = sources(text).find(|(made, _)| index < made.end)?;
    Some(source)
}

/// What stands on its own in the source, in order, with the numbers of the
/// blocks the page makes of it, if any.
pub(super) fn sources(text: &str) -> impl Iterator<Item = (Range<usize>, Range<usize>)> {
    let (mut depth, mut before) = (0_usize, 0);
    format::read(text).filter_map(move |(event, range)| {
        let top = depth == 0;
        let one = matches!(
            event,
            Event::Start(Tag::CodeBlock(_) | Tag::List(_) | Tag::Table(_))
        );
        match event {
            Event::Start(_) => depth += 1,
            Event::End(_) => {
                depth -= 1;
                return None;
            }
            _ => {}
        }
        if !top {
            return None;
        }
        let first = before;
        before += if one {
            1
        } else {
            // Never read as the start of the document.
            markdown::parse(&format!("\n{}", &text[range.clone()])).count()
        };
        Some((first..before, range))
    })
}

fn line_down(block: &str, fraction: f32, columns: usize) -> usize {
    let trimmed = block.trim_start();
    let kept = ["```", "~~~", "|"]
        .iter()
        .any(|mark| trimmed.starts_with(mark));
    let mut rows = Vec::new();
    let mut start = 0;
    loop {
        let end = format::line_end(block, start);
        let line = block[start..end].trim();
        let height = match line.chars().count() {
            _ if line.starts_with("```") || line.starts_with("~~~") => 0,
            _ if kept => 1,
            letters => letters.div_ceil(columns),
        };
        rows.push((start..end, height));
        start = end + format::ending(block, end);
        if start == end {
            break;
        }
    }
    let total: usize = rows.iter().map(|(_, height)| height).sum();
    let mut down = fraction * total as f32;
    for (line, height) in rows {
        let height = height as f32;
        if down < height {
            let part = (line.len() as f32 * (down / height)) as usize;
            let words = &block[line.start..block.floor_char_boundary(line.start + part)];
            let row = if height > 1. {
                words.rfind(' ').map_or(0, |at| at + 1)
            } else {
                0
            };
            return line.start + row;
        }
        down -= height;
    }
    0
}

#[cfg(test)]
mod tests;
