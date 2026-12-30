//! Keeps the place when the page and its source take turns: a line that shows
//! in one is found in the other by its words, and put at the same height.
use super::*;
use std::ops::Range;

use iced::widget::markdown::{HeadingLevel, Item};
use iced::widget::text_editor::Position;
use pulldown_cmark::{Event, Tag};

use crate::position::{Geometry, Text};

/// The space the editor keeps above its text.
pub(super) const LEAD: f32 = 24.;
pub(super) const EDITOR_LINE: f32 = 1.55;

/// The editor's text size beside a page of `font_size`.
pub(super) fn editor_size(font_size: u8) -> f32 {
    (f32::from(font_size) * 0.875).clamp(11., 28.)
}

/// A line of the source, and how far below the top of the page or the editor
/// its middle shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mark {
    pub(super) offset: usize,
    pub(super) middle: f32,
}

impl Mark {
    /// The same in `text`, which may have become shorter since.
    fn within(self, text: &str) -> Self {
        Self {
            offset: text.floor_char_boundary(self.offset),
            ..self
        }
    }
}

/// A line on its way to its place, and which of the two still have to show it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Placing {
    mark: Mark,
    page: bool,
    editor: bool,
}

impl Placing {
    pub(super) fn new(mark: Mark, page: bool, editor: bool) -> Self {
        Self { mark, page, editor }
    }
}

/// Where the editor and the page stood when they last showed the same lines.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Pair {
    editor: (usize, f32),
    page: f32,
}

impl MarkdownWindow {
    /// Whether the page and the source show.
    fn shown(&self) -> (bool, bool) {
        let pane = self.edit_pane(self.edit.pane_width.get()).0;
        (
            !self.edit.active || pane != edit::EditPane::Source,
            self.edit.active && pane != edit::EditPane::Preview,
        )
    }

    fn row(&self) -> f32 {
        editor_size(self.font_size) * EDITOR_LINE
    }

    /// Makes `change` to what shows, keeping the lines that show where they
    /// are on the screen.
    pub(super) fn switch_pane(&mut self, change: impl FnOnce(&mut Self)) -> Task<Message> {
        let (page, source) = self.shown();
        let written = self.passage_mark();
        let closed = self.close_passage();
        let from_page = written.unwrap_or_else(|| self.page_mark());
        let from_source = source.then(|| self.source_mark());
        let known = self.edit.pair;
        let page_moved =
            written.is_some() || known.is_none_or(|pair| (pair.page - self.geometry.y).abs() > 1.);
        let source_moved = known.map(|pair| pair.editor) != self.edit.top();
        change(self);
        let (page_after, source_after) = self.shown();
        if !page_after {
            self.chrome.selection = None;
        }
        let placing = self.edit.placing.take().map(|placing| placing.mark);
        let mark = match from_source {
            _ if placing.is_some() => placing.unwrap_or(from_page),
            Some(mark) if source_after || !page => mark,
            _ => from_page,
        };
        let mut tasks = vec![closed];
        if page_after {
            let searching = !self.query.trim().is_empty();
            let moved = source && (page || source_moved || placing.is_some());
            if !searching && (moved || written.is_some()) {
                self.edit.placing = Some(Placing::new(mark, true, false));
                tasks.push(self.sync_preview_from_buffer());
                let measured = self.measure_geometry();
                tasks.push(measured.map(move |geometry| Message::PagePlaced(geometry, mark)));
            } else {
                tasks.push(self.keep_passage());
                tasks.push(self.refresh_find(!source_after));
            }
        }
        if source_after && (source || page_moved || placing.is_some()) {
            let page = self.edit.placing.is_some();
            self.edit.placing = Some(Placing::new(mark, page, true));
            self.show_source(mark);
            // The editor knows its rows once it has been laid out.
            let laid_out = self.measure_geometry();
            tasks.push(laid_out.map(move |_| Message::EditorPlaced(mark)));
        } else if source_after {
            tasks.push(self.refresh_find(true));
        }
        Task::batch(tasks)
    }

    pub(super) fn editor_placed(&mut self, mark: Mark) -> Task<Message> {
        // Scrolled or typed in meanwhile, it stays as it is.
        let placing = self.edit.placing;
        if !self.search_source() || !placing.is_some_and(|p| p.editor && p.mark == mark) {
            return Task::none();
        }
        self.show_source(mark);
        self.edit.placing = placing
            .filter(|p| p.page)
            .map(|p| Placing { editor: false, ..p });
        self.pair_up();
        if self.query.trim().is_empty() {
            return Task::none();
        }
        let _ = self.refresh_find(false);
        self.step_match(0)
    }

    pub(super) fn page_placed(&mut self, geometry: Geometry, mark: Mark) -> Task<Message> {
        // Another place is wanted by now, or none.
        let wanted = (self.edit.placing).is_some_and(|p| p.page && p.mark == mark);
        if geometry.hidden() || !wanted {
            return Task::none();
        }
        let y = self.page_y(&geometry, mark.within(&self.source));
        self.geometry = geometry;
        self.geometry.y = y;
        self.pair_up();
        self.to_y(y).chain(Task::done(Message::PageStands(mark)))
    }

    /// The page has scrolled. Until then it may still tell of its old place.
    pub(super) fn page_stands(&mut self, mark: Mark) {
        if let Some(placing) = self.edit.placing.filter(|p| p.page && p.mark == mark) {
            let left = placing.editor.then_some(Placing {
                page: false,
                ..placing
            });
            self.edit.placing = left;
        }
    }

    fn show_source(&mut self, mark: Mark) {
        let offset = mark.within(self.edit.text()).offset;
        let (line, column) = format::position(self.edit.text(), offset);
        let below = mark.middle - LEAD - self.row() / 2.;
        self.edit.show_row(Position { line, column }, below);
    }

    fn pair_up(&mut self) {
        let page = self.geometry.y;
        self.edit.pair = self.edit.top().map(|editor| Pair { editor, page });
    }

    /// The first line that starts on the page as it shows.
    pub(super) fn page_mark(&self) -> Mark {
        let mut y = self.geometry.y;
        if self.split_active
            && self.results.reference
            && let Some((other, travel)) = self.split_positions[1]
        {
            y = other / travel.max(1.) * self.geometry.extent;
        }
        let row = self.row();
        let top = Mark {
            offset: 0,
            middle: LEAD + row / 2.,
        };
        if y < 1. {
            return top;
        }
        let texts = &self.geometry.texts;
        let starts = texts.iter().filter(|text| {
            text.top >= y + LEAD - 1. && text.top + row <= y + self.geometry.viewport
        });
        let mut read = Sources::new(self, texts);
        for text in starts.take(60) {
            if let Some(offset) = read.place(text) {
                let middle = text.top - y + self.first_line(text) / 2.;
                return Mark { offset, middle };
            }
        }
        // A text taller than the page: as far down it as the page is.
        let y = y + LEAD;
        let across = (texts.iter()).find(|text| text.top <= y && text.top + text.height > y);
        let found = across.and_then(|text| {
            let range = read.range(text)?;
            let fraction = (y - text.top) / text.height.max(1.);
            Some(range.start + line_down(&self.source[range], fraction, self.columns()))
        });
        let found = found.or_else(|| {
            let block = self.geometry.anchor().block?.0;
            Some(read.block(block)?.start)
        });
        Mark {
            offset: found.unwrap_or_default(),
            ..top
        }
    }

    /// The line with the cursor if it shows, or else the first that does.
    fn source_mark(&self) -> Mark {
        let row = self.row();
        let mark = |at, top| Mark {
            offset: format::offset(self.edit.text(), at),
            middle: LEAD + top + row / 2.,
        };
        let Some(editor) = self.edit.content.as_ref().map(|buffer| &buffer.editor) else {
            return self.page_mark();
        };
        let start = |line| Position { line, column: 0 };
        let line = editor.cursor().position.line;
        if let Some(top) = editor.line_top(line) {
            return mark(start(line), top);
        }
        let first = editor.first_row();
        let written = |line| {
            let words = editor.line(line)?;
            let top = editor.line_top(line)?;
            (!words.text.trim().is_empty()).then_some((line, top))
        };
        match (first.line..first.line + 40).find_map(written) {
            Some((line, top)) => mark(start(line), top),
            None => mark(first, 0.),
        }
    }

    /// Where the page scrolls to for the line of `mark` to show at its height.
    fn page_y(&self, geometry: &Geometry, mark: Mark) -> f32 {
        let texts = &geometry.texts;
        let mut read = Sources::new(self, texts);
        let text = &**self.source;
        let line = format::line_end(text, mark.offset);
        let block = read.block_at(mark.offset);
        let last = (texts.iter())
            .filter(|t| t.block == block)
            .filter_map(|t| Some((t, read.range(t)?)))
            .take_while(|(_, range)| range.start <= line)
            // Cells beside each other share a line.
            .fold(
                None,
                |last: Option<(&Text, Range<usize>)>, next| match last {
                    Some(last) if next.0.top <= last.0.top + 1. => Some(last),
                    _ => Some(next),
                },
            );
        let at = match last {
            Some((shown, range)) => {
                let below = if mark.offset > format::line_end(text, range.start) {
                    (mark.offset - range.start) as f32 / range.len().max(1) as f32
                } else if mark.offset > range.start {
                    let line = format::line_end(text, range.start) - range.start;
                    let part = (mark.offset - range.start) as f32 / line.max(1) as f32;
                    part * line as f32 / range.len().max(line) as f32
                } else {
                    0.
                };
                shown.top + below.min(1.) * shown.height + self.first_line(shown) / 2.
            }
            None => match geometry.blocks.get(block).copied().flatten() {
                Some((top, _)) => top,
                None => return geometry.y,
            },
        };
        if mark.offset == 0 {
            return 0.;
        }
        (at - mark.middle).clamp(0., geometry.extent)
    }

    /// The height of the first line of `text`.
    fn first_line(&self, text: &Text) -> f32 {
        let size = f32::from(self.font_size);
        let item = text.block.checked_sub(self.front.blocks());
        let size = match item.and_then(|item| self.items.get(item)) {
            Some(Item::Heading(HeadingLevel::H1, _)) => 30. * self.zoom(),
            Some(Item::Heading(HeadingLevel::H2, _)) => 22. * self.zoom(),
            Some(Item::Heading(HeadingLevel::H3, _)) => 17. * self.zoom(),
            Some(Item::CodeBlock { .. }) => 13.5 * self.zoom(),
            Some(Item::Table { .. }) => 15. * self.zoom(),
            _ => size,
        };
        (size * 1.6).min(text.height)
    }

    /// About how many letters fit in a line of the page.
    fn columns(&self) -> usize {
        let column = match self.measured {
            Some(layout) if self.full_width => layout.page.width,
            _ => MAX_WIDTH * self.zoom(),
        };
        (column / (f32::from(self.font_size) * 0.5)).max(1.) as usize
    }
}

/// Where the texts of the page stand in the source.
struct Sources<'a> {
    text: &'a str,
    front: usize,
    texts: &'a [Text],
    blocks: Vec<(Range<usize>, Range<usize>)>,
    /// The block last read, and where each of its texts begins.
    read: Option<(usize, Vec<Option<usize>>)>,
}

impl<'a> Sources<'a> {
    fn new(window: &'a MarkdownWindow, texts: &'a [Text]) -> Self {
        Self {
            text: &window.source,
            front: window.front.blocks(),
            texts,
            blocks: sources(&window.source).collect(),
            read: None,
        }
    }

    fn block(&self, block: usize) -> Option<Range<usize>> {
        let Some(block) = block.checked_sub(self.front) else {
            return Some(0..markdown::front_matter(self.text));
        };
        let at = self.blocks.partition_point(|(made, _)| made.end <= block);
        Some(self.blocks.get(at)?.1.clone())
    }

    /// The block of the page that the source at `offset` makes.
    fn block_at(&self, offset: usize) -> usize {
        if self.front > 0 && offset < markdown::front_matter(self.text) {
            return 0;
        }
        let after = (self.blocks).partition_point(|(_, source)| source.start <= offset);
        let (made, _) = match after.checked_sub(1) {
            Some(at) => &self.blocks[at],
            None => return self.front,
        };
        self.front + made.start
    }

    fn place(&mut self, text: &Text) -> Option<usize> {
        let first = self.texts.partition_point(|t| t.block < text.block);
        let index = (self.texts[first..].iter()).position(|t| std::ptr::eq(t, text))?;
        if self
            .read
            .as_ref()
            .is_none_or(|(read, _)| *read != text.block)
        {
            let range = self.block(text.block)?;
            let texts = self.texts[first..].iter();
            let words = (texts.take_while(|t| t.block == text.block)).map(|t| t.words.as_str());
            self.read = Some((text.block, places(self.text, range, words)));
        }
        self.read.as_ref()?.1.get(index).copied().flatten()
    }

    /// From the start of `text` to the start of the next in its block.
    fn range(&mut self, text: &Text) -> Option<Range<usize>> {
        let start = self.place(text)?;
        let end = self.block(text.block)?.end;
        let (_, starts) = self.read.as_ref()?;
        let next = starts.iter().flatten().copied().find(|&at| at > start);
        Some(start..next.unwrap_or(end).max(start))
    }
}

/// Where each of `words`, the texts of one block in their order, begins in its
/// source. Only letters and numbers count, so the marks between do not matter.
fn places<'a>(
    text: &str,
    range: Range<usize>,
    words: impl Iterator<Item = &'a str>,
) -> Vec<Option<usize>> {
    let plain = |text: &str| -> Vec<(usize, char)> {
        let letters = text.char_indices();
        letters.filter(|(_, c)| c.is_alphanumeric()).collect()
    };
    let source = plain(&text[range.clone()]);
    let mut from = 0;
    words
        .map(|words| {
            let words = plain(words);
            // A link or a picture part way through has its address in between.
            [40, 16, 6].into_iter().find_map(|most| {
                let words = &words[..words.len().min(most)];
                if words.len() < 2 {
                    return None;
                }
                let same = |at: &[(usize, char)]| at.iter().zip(words).all(|(a, b)| a.1 == b.1);
                let at = source[from..].windows(words.len()).position(same)? + from;
                from = at + words.len();
                Some(range.start + source[at].0)
            })
        })
        .collect()
}

#[cfg(test)]
fn block_source(text: &str, index: usize) -> Option<Range<usize>> {
    let (_, source) = sources(text).find(|(made, _)| index < made.end)?;
    Some(source)
}

/// What stands on its own in the source, in order, with the numbers of the
/// blocks the page makes of it, if any.
pub(super) fn sources(text: &str) -> impl Iterator<Item = (Range<usize>, Range<usize>)> {
    let (mut depth, mut before) = (0_usize, 0);
    let named = format::definitions(text);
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
            let words = &text[range.clone()];
            let named = named.used_in(words);
            markdown::parse(&format!("\n{words}\n\n{named}")).count()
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
