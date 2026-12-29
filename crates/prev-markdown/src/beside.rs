//! Find while the page stands beside the editor: the current match is one in
//! the source, and the page shows the same one.
use super::*;
use iced::advanced::widget::operation::{Operation, Outcome, Scrollable};
use iced::{Rectangle, Vector};
use pulldown_cmark::{Event, Tag, TagEnd};
use std::ops::Range;

/// The blocks of the page made from the lines the match is in, and which of
/// their matches it is. `None` when the page does not show the found words,
/// such as those of a link's address.
#[derive(Clone, Debug, PartialEq)]
pub struct Beside {
    pub blocks: Range<usize>,
    pub nth: Option<usize>,
}

impl MarkdownWindow {
    /// Scrolls the page beside the editor to the current match.
    pub(super) fn follow_beside(&mut self) -> Task<Message> {
        if self.edit_pane(self.edit.pane_width.get()).0 != edit::EditPane::Split {
            return Task::none();
        }
        let drawn = self.sync_preview_from_buffer();
        self.results.beside = self.beside();
        let Some(beside) = &self.results.beside else {
            return drawn;
        };
        let generation = self.results.generation;
        let follow = iced::advanced::widget::operate(Follow {
            pane: self.scroll_id.clone(),
            blocks: self.blocks[beside.blocks.clone()].to_vec(),
            next: self.blocks.get(beside.blocks.end).cloned(),
            nth: beside.nth,
            scroll: None,
            inside: false,
            first: None,
            block: None,
            hit: None,
        });
        Task::batch([
            drawn,
            follow.map(move |y| Message::RevealBeside(generation, y)),
        ])
    }

    fn beside(&self) -> Option<Beside> {
        let text = self.edit.text();
        let current = self.current?;
        let lines = self.results.lines.borrow();
        let at = lines.get(current)?.cursor().selection?;
        let offset = format::offset(text, at);
        let (blocks, nth) = if offset < markdown::front_matter(text) {
            // Its first line, a divider, is not shown.
            let shown = lines[..current].iter().filter(|hit| hit.line() > 0);
            (0..1, self.front.open.then(|| shown.count()))
        } else {
            let (made, source) = landing::sources(text).find(|(_, source)| offset < source.end)?;
            let front = self.front.blocks();
            let made = made.start + front..made.end.max(made.start + 1) + front;
            (made, shown_match(text, source, offset, &self.query))
        };
        (blocks.end <= self.items.len()).then_some(Beside { blocks, nth })
    }
}

/// Which match of `query` in the words shown of `source` stands at `offset`.
fn shown_match(text: &str, source: Range<usize>, offset: usize, query: &str) -> Option<usize> {
    let pattern = bar::search::Pattern::new(query)?;
    // Never read as the start of the document.
    let alone = format!("\n{}", &text[source.clone()]);
    let (mut words, mut places) = (String::new(), Vec::new());
    let mut pictures = 0_usize;
    for (event, range) in format::read(&alone) {
        match event {
            Event::Start(Tag::Image { .. }) => pictures += 1,
            Event::End(TagEnd::Image) => pictures -= 1,
            _ if pictures > 0 => {}
            Event::Text(shown) => {
                places.push((words.len(), source.start + range.start - 1));
                words.push_str(&shown);
            }
            Event::Code(shown) => {
                let marks = range.len().saturating_sub(shown.len()) / 2;
                places.push((words.len(), source.start + range.start + marks - 1));
                words.push_str(&shown);
            }
            Event::SoftBreak => words.push(' '),
            Event::Start(Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. })
            | Event::End(
                TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link,
            ) => {}
            _ => words.push('\n'),
        }
    }
    let place = |at: usize| {
        let (from, stands) = places[..places.partition_point(|(from, _)| *from <= at)].last()?;
        Some(stands + at - from)
    };
    let mut before = 0;
    for line in words.split_inclusive('\n') {
        let start = line.as_ptr() as usize - words.as_ptr() as usize;
        for hit in pattern.ranges(line.trim_end_matches('\n')) {
            let at = place(start + hit.start)?..place(start + hit.end - 1)? + 1;
            if at.contains(&offset) {
                return Some(before);
            }
            before += 1;
        }
    }
    None
}

/// Finds how far to scroll the page to the match, or to its block.
struct Follow {
    pane: Id,
    blocks: Vec<Id>,
    next: Option<Id>,
    nth: Option<usize>,
    scroll: Option<(Rectangle, Rectangle, Vector)>,
    inside: bool,
    first: Option<usize>,
    block: Option<Rectangle>,
    hit: Option<Rectangle>,
}

impl Operation<Option<f32>> for Follow {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Option<f32>>)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        content_bounds: Rectangle,
        translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        if id == Some(&self.pane) {
            self.scroll = Some((bounds, content_bounds, translation));
        }
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        let Some(id) = id else { return };
        if self.blocks.contains(id) {
            self.inside = true;
            self.block.get_or_insert(bounds);
        } else if self.next.as_ref() == Some(id) {
            self.inside = false;
        }
    }

    fn custom(&mut self, id: Option<&Id>, bounds: Rectangle, state: &mut dyn std::any::Any) {
        if !self.inside || id != Some(&self.pane) {
            return;
        }
        let hits = state
            .downcast_ref::<find::CurrentMatch>()
            .map(|hits| &hits.0);
        if let (Some(hits), Some(nth)) = (hits.filter(|hits| !hits.is_empty()), self.nth) {
            let first = *self.first.get_or_insert(hits.start);
            if hits.contains(&(first + nth)) {
                self.hit = Some(bounds);
            }
        }
    }

    fn finish(&self) -> Outcome<Option<f32>> {
        let to = self.hit.or(self.block).zip(self.scroll);
        Outcome::Some(to.and_then(|(target, scroll)| find::brought_into_view(scroll, target)))
    }
}

#[cfg(test)]
mod tests;
