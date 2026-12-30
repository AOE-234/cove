//! Writing on the page: a click on a passage in Preview opens its Markdown in
//! its place, and a click elsewhere turns it back.
use super::*;
use std::ops::Range;

use clicks::{Clicks, Locate};
use iced::widget::markdown::{HeadingLevel, Item};
use iced::widget::text_editor::{Action as Typed, Binding};

mod caret;
mod clicks;

/// Every cell of a table, also an empty one, for a click to be told by.
pub(super) const CELL: Id = Id::new("markdown-cell");

/// How far its frame reaches past the words, which stay where they were.
const FRAME: f32 = 10.;
const FRAME_ABOVE: f32 = 5.;
/// The room kept above and below the line being typed.
const ROOM: f32 = 24.;

/// A click on the page, so far below its top.
#[derive(Debug, Clone)]
pub struct Click {
    below: f32,
    under: Option<Under>,
}

/// The block that was clicked.
#[derive(Debug, Clone, Default)]
struct Under {
    block: usize,
    shown: caret::Shown,
}

/// Where the open passage is on the page, and what of the page shows.
#[derive(Debug, Clone, Default)]
pub struct Shown {
    origin: f32,
    top: Option<f32>,
    y: f32,
    viewport: f32,
    extent: f32,
}

impl MarkdownWindow {
    /// Whether a click on the page writes there.
    fn writes_on_page(&self) -> bool {
        self.edit.active
            && self.edit.pane == edit::EditPane::Preview
            && self.edit_sheet_id().is_none()
    }

    pub(super) fn page_clicked(&mut self, click: Click) -> Task<Message> {
        if !self.writes_on_page() {
            return Task::none();
        }
        let found = match &click.under {
            Some(under) => self.clicked_in_source(under),
            None if self.items.is_empty() && self.edit.passage.is_none() => {
                let text = self.edit.text();
                let end = text.len();
                // Never at the end of a line that is there already.
                (end == 0 || text.ends_with(['\r', '\n'])).then_some((end..end, Some(end)))
            }
            None => None,
        };
        let Some((mut range, mut caret)) = found else {
            return self.end_passage();
        };
        // It was found on the page as that shows. What is written above it
        // since then moves it along.
        if let Some(passage) = &self.edit.passage
            && range.start >= passage.was.end
        {
            let moved = |at| passage.now(self.edit.text(), at);
            (range, caret) = (moved(range.start)..moved(range.end), caret.map(moved));
        }
        let closed = self.close_passage();
        self.chrome.selection = None;
        let Some(blocks) = self.blocks_of(&range) else {
            return closed;
        };
        self.edit.placing = None;
        self.edit.open_passage(range, blocks, caret);
        let shown = self.show_passage(Some(click.below));
        Task::batch([closed, self.focus_passage(), shown])
    }

    fn focus_passage(&self) -> Task<Message> {
        // Without a place for the cursor nothing is typed until there is one.
        let passage = self.edit.passage.as_ref().filter(|passage| passage.placed);
        passage.map_or_else(Task::none, |p| operation::focus(p.id.clone()))
    }

    /// What was clicked, and the letter if that is sure, in the source of the
    /// page.
    fn clicked_in_source(&self, under: &Under) -> Option<(Range<usize>, Option<usize>)> {
        let text = &**self.source;
        let front = self.front.blocks();
        let ends = |range: Range<usize>| {
            let start = format::line_start(text, range.start);
            start..start + text[start..range.end].trim_end_matches(['\r', '\n']).len()
        };
        let Some(block) = under.block.checked_sub(front) else {
            let range = ends(0..markdown::front_matter(text));
            let caret = caret::caret_in_front(text, &range, &under.shown);
            return Some((range, caret));
        };
        let sources = self.page_sources()?.into_iter();
        let (made, range) = { sources }.find(|(made, _)| made.contains(&block))?;
        let range = ends(range);
        let shown = caret::Shown {
            part: made.len() > 1,
            ..under.shown.clone()
        };
        let caret = caret::caret(text, &range, &shown);
        Some((range, caret))
    }

    /// What of the source makes which blocks, unless the two do not add up:
    /// then no one can tell what a block is made of.
    fn page_sources(&self) -> Option<Vec<(Range<usize>, Range<usize>)>> {
        let sources: Vec<_> = landing::sources(&self.source).collect();
        let made = sources.last().map_or(0, |(made, _)| made.end);
        (made + self.front.blocks() == self.items.len()).then_some(sources)
    }

    /// The blocks of the page that `range` of its source makes, if they are
    /// not made of anything else.
    fn blocks_of(&self, range: &Range<usize>) -> Option<Range<usize>> {
        let front = self.front.blocks();
        let text = &**self.source;
        if front > 0 && range.start < markdown::front_matter(text) {
            return (range.end <= markdown::front_matter(text)).then_some(0..front);
        }
        let mut blocks = front..front;
        for (made, source) in self.page_sources()? {
            let made = front + made.start..front + made.end;
            let end = source.start + text[source.clone()].trim_end().len();
            if source.start >= range.end {
                break;
            } else if end <= range.start {
                blocks = made.end..made.end;
            } else if source.start < range.start || end > range.end {
                return None;
            } else {
                blocks.end = made.end;
            }
        }
        Some(blocks)
    }

    /// Finds the open passage on a page that was drawn anew, or closes it.
    pub(super) fn seat_passage(&mut self) -> Task<Message> {
        let Some(mut passage) = self.edit.passage.take() else {
            return Task::none();
        };
        if self.source == *self.edit.text()
            && let Some(blocks) = self.blocks_of(&passage.range)
        {
            // Beside a block or in place of one, the editor is laid out anew.
            let moved = passage.blocks.is_empty() || blocks.is_empty();
            passage.blocks = blocks;
            passage.was = passage.range.clone();
            self.edit.passage = Some(passage);
            if moved {
                return self.focus_passage();
            }
        }
        Task::none()
    }

    /// `page`, the text the page shows, with what is written in the passage.
    pub(super) fn with_passage(&self, page: String) -> Option<String> {
        let Some(passage) = &self.edit.passage else {
            return Some(page);
        };
        if page.len() != self.source.len() {
            return None;
        }
        let words = &self.edit.text()[passage.range.clone()];
        Some([&page[..passage.was.start], words, &page[passage.was.end..]].concat())
    }

    pub(super) fn passage_action(&mut self, action: Typed) -> Task<Message> {
        if self.edit.passage.is_none() || self.edit_sheet_id().is_some() {
            return Task::none();
        }
        if action.is_edit() && !self.take_edit_access() {
            return Task::none();
        }
        self.edit.placing = None;
        let pointed = !action.is_edit() && !matches!(action, Typed::Move(_) | Typed::Select(_));
        if self.edit.perform_in_passage(action) {
            self.rewritten()
        } else if pointed {
            Task::none()
        } else {
            self.show_passage(None)
        }
    }

    /// Brings the line being typed into view once it is laid out, or puts it
    /// at the height of the click that opened the passage.
    pub(super) fn show_passage(&self, click: Option<f32>) -> Task<Message> {
        let Some(passage) = &self.edit.passage else {
            return Task::none();
        };
        iced::advanced::widget::operate(Locate {
            scroll: self.scroll_id.clone(),
            frame: passage.frame.clone(),
            shown: Shown::default(),
        })
        .map(move |shown| Message::PassageShown(shown, click))
    }

    pub(super) fn passage_shown(&mut self, shown: Shown, click: Option<f32>) -> Task<Message> {
        let (Some(passage), Some(top)) = (&mut self.edit.passage, shown.top) else {
            return Task::none();
        };
        passage.top = top;
        self.geometry.y = shown.y;
        self.geometry.viewport = shown.viewport;
        self.geometry.extent = shown.extent;
        let Some((caret, row)) = self.passage_caret().filter(|_| self.edit.places()) else {
            return Task::none();
        };
        let bottom = shown.viewport - self.folder.clearance();
        let y = match click {
            Some(below) => caret + row / 2. - below,
            None if caret - shown.y < 0. => caret - ROOM,
            None if caret + row - shown.y > bottom => caret + row + ROOM - bottom,
            None => return Task::none(),
        };
        let y = y.clamp(0., shown.extent);
        // Less than a line is the click itself, not a page that moved.
        if (y - shown.y).abs() < row * 0.75 {
            return Task::none();
        }
        self.to_y(y)
    }

    /// How far down the page the row of the cursor begins, and its height.
    fn passage_caret(&self) -> Option<(f32, f32)> {
        let passage = self.edit.passage.as_ref()?;
        let row = self.passage_size(passage).0 * PASSAGE_LINE;
        Some((passage.top + FRAME_ABOVE + passage.editor().caret().y, row))
    }

    /// The line that is written, and where it shows, for the page or the
    /// source to put it there again.
    pub(super) fn passage_mark(&self) -> Option<landing::Mark> {
        let passage = self.edit.passage.as_ref()?;
        let (caret, row) = self.passage_caret()?;
        let first = passage.top + FRAME_ABOVE - self.geometry.y;
        let cursor = self.edit.selected().end;
        let shows = |top: f32| top >= 0. && top + row <= self.geometry.viewport;
        let mark = |offset, top| landing::Mark {
            offset,
            middle: top + row / 2.,
        };
        if shows(first) {
            return Some(mark(passage.range.start, first));
        }
        if shows(caret - self.geometry.y) {
            let line = format::line_start(self.edit.text(), cursor);
            return Some(mark(line, caret - self.geometry.y));
        }
        let mut page = self.page_mark();
        page.offset = passage.now(self.edit.text(), page.offset);
        Some(page)
    }

    /// Draws the page with what was written.
    pub(super) fn close_passage(&mut self) -> Task<Message> {
        if self.edit.passage.take().is_none() {
            return Task::none();
        }
        self.edit.typing = None;
        self.sync_preview_from_buffer()
    }

    /// The same, with the passage where it was.
    pub(super) fn end_passage(&mut self) -> Task<Message> {
        let Some(mark) = self.passage_mark() else {
            return Task::none();
        };
        let closed = self.close_passage();
        self.edit.placing = Some(landing::Placing::new(mark, true, false));
        let measured = self.measure_geometry();
        let placed = measured.map(move |geometry| Message::PagePlaced(geometry, mark));
        Task::batch([closed, placed])
    }

    /// The size of its letters, the space above them, and whether they are
    /// all as wide, as on the page.
    fn passage_size(&self, passage: &edit::Passage) -> (f32, f32, bool) {
        let zoom = self.zoom();
        let above = |space: f32| match passage.blocks.start {
            0 => 0.,
            _ => (space * zoom - 12. * zoom).max(0.),
        };
        if passage.blocks.start < self.front.blocks() {
            return (13.5 * zoom, 0., true);
        }
        let item = self.items.get(passage.blocks.start);
        match item.filter(|_| !passage.blocks.is_empty()) {
            Some(Item::Heading(HeadingLevel::H1, _)) => (30. * zoom, 0., false),
            Some(Item::Heading(HeadingLevel::H2, _)) => (22. * zoom, above(22.), false),
            Some(Item::Heading(HeadingLevel::H3, _)) => (17. * zoom, above(18.), false),
            Some(Item::Heading(..)) => (16. * zoom, above(18.), false),
            Some(Item::CodeBlock { .. } | Item::Table { .. }) => (13.5 * zoom, 0., true),
            _ => (16. * zoom, 0., false),
        }
    }

    fn passage_view<'a>(
        &'a self,
        theme: &Theme,
        passage: &'a edit::Passage,
    ) -> Element<'a, Message> {
        let (size, above, code) = self.passage_size(passage);
        let heading = matches!(
            self.items.get(passage.blocks.start),
            Some(Item::Heading(..)) if !passage.blocks.is_empty() && !code
        );
        let (font, format): (_, fn(&_, &_) -> _) = if code {
            (iced::Font::MONOSPACE, edit::format_token)
        } else {
            let weight = match heading {
                true => iced::font::Weight::Semibold,
                false => ui::font::TEXT.weight,
            };
            (
                iced::Font {
                    weight,
                    ..ui::font::TEXT
                },
                edit::format_passage,
            )
        };
        let editor = iced::widget::text_editor(passage.editor())
            .id(passage.id.clone())
            .font(font)
            .size(size)
            .line_height(iced::widget::text::LineHeight::Relative(PASSAGE_LINE))
            .padding([FRAME_ABOVE, FRAME])
            .on_action(Message::PassageAction)
            .key_binding(|press| {
                if press.key == iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape) {
                    let end = Message::EscapeDismiss(Box::new(Message::EndPassage));
                    return Some(Binding::Custom(end));
                }
                chrome::typed(press)
            })
            .highlight_with::<edit::MarkdownHighlighter>(ui::Scheme::of(theme), format)
            .style(|theme, _| {
                let scheme = ui::Scheme::of(theme);
                iced::widget::text_editor::Style {
                    background: scheme.surface_container_low.into(),
                    border: iced::border::rounded(8)
                        .width(1)
                        .color(bar::accent(theme).scale_alpha(0.55)),
                    placeholder: scheme.hint,
                    value: reading_text(theme),
                    selection: scheme.selection,
                }
            });
        // The frame reaches into the margins, so the words keep their place.
        container(container(editor).id(passage.frame.clone()).width(Fill))
            .padding(Padding {
                top: above - FRAME_ABOVE,
                right: -FRAME,
                bottom: -FRAME_ABOVE,
                left: -FRAME,
            })
            .width(Fill)
            .into()
    }

    /// The block at `index`, or the passage that is open in its place.
    pub(super) fn in_passage<'a>(
        &'a self,
        theme: &Theme,
        settings: &markdown::Settings,
        index: usize,
        block: Element<'a, Message>,
    ) -> Element<'a, Message> {
        let Some(passage) = self.edit.passage.as_ref() else {
            return block;
        };
        if passage.blocks.contains(&index) {
            if index == passage.blocks.start {
                self.passage_view(theme, passage)
            } else {
                iced::widget::space().into()
            }
        } else if passage.blocks == (index..index) {
            let passage = self.passage_view(theme, passage);
            iced::widget::column![passage, block]
                .spacing(settings.spacing.0)
                .into()
        } else {
            block
        }
    }

    /// The page, with a passage that is written below all of it.
    pub(super) fn after_blocks<'a>(
        &'a self,
        theme: &Theme,
        settings: &markdown::Settings,
        blocks: Element<'a, Message>,
    ) -> Element<'a, Message> {
        let count = self.items.len();
        match &self.edit.passage {
            Some(passage) if passage.blocks == (count..count) => {
                let passage = self.passage_view(theme, passage);
                iced::widget::column![blocks, passage]
                    .spacing(settings.spacing.0)
                    .into()
            }
            _ => blocks,
        }
    }

    /// `page`, whose passages open at a click while its Preview is edited.
    pub(super) fn clicks<'a>(&'a self, page: Element<'a, Message>) -> Element<'a, Message> {
        Element::new(Clicks {
            content: page,
            blocks: &self.blocks,
            open: self.edit.passage.as_ref().map(|passage| &passage.frame),
            on: self.writes_on_page(),
        })
    }
}

const PASSAGE_LINE: f32 = 1.6;
