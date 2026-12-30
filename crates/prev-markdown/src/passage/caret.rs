//! Which letter of the source a letter of the page is. What the page draws of
//! a block and what its source holds are paired in their order, one paragraph,
//! list item, cell or line of code at a time, so that a click never writes
//! beside something else that reads the same.
use std::ops::Range;

use iced::{Point, Rectangle};
use pulldown_cmark::{Event, Tag, TagEnd};

use crate::format;

/// What a block shows, and what of it is under the pointer.
#[derive(Debug, Clone, Default)]
pub(super) struct Shown {
    pub(super) texts: Vec<String>,
    /// The text that is nearest and its letter there.
    pub(super) nearest: usize,
    pub(super) offset: usize,
    /// The cells of a table, and the one the nearest text is in.
    pub(super) cells: Vec<Rectangle>,
    pub(super) cell: Option<usize>,
    pub(super) point: Point,
    /// Its passage is more than this one block of the page.
    pub(super) part: bool,
}

struct Letter {
    at: Range<usize>,
    shown: char,
    /// Of an equation, which is drawn in letters of its own.
    math: bool,
}

/// One text of the page in the source.
struct Leaf {
    letters: Vec<Letter>,
    start: usize,
    /// The words for a picture, drawn only while that is missing.
    picture: bool,
}

#[derive(Default)]
struct Source {
    leaves: Vec<Leaf>,
    /// The cells of its tables, and nothing for one that is not written.
    cells: Vec<Option<Range<usize>>>,
    columns: usize,
    tables: usize,
}

impl Source {
    fn add(&mut self, letters: &mut Vec<Letter>, picture: bool) {
        let letters = std::mem::take(letters);
        if let Some(first) = letters.first() {
            self.leaves.push(Leaf {
                start: first.at.start,
                letters,
                picture,
            });
        }
    }

    /// Lines the page shows as they are written.
    fn add_lines(&mut self, text: &str, lines: Vec<Range<usize>>) {
        let mut start = lines.first().map_or(0, |line| line.start);
        let mut letters = Vec::new();
        for part in lines {
            for (at, shown) in text[part.clone()].char_indices() {
                let at = part.start + at..part.start + at + shown.len_utf8();
                match shown {
                    '\n' => {
                        let letters = std::mem::take(&mut letters);
                        let first = letters.first().map(|l: &Letter| l.at.start);
                        self.leaves.push(Leaf {
                            start: first.unwrap_or(start),
                            letters,
                            picture: false,
                        });
                        start = at.end;
                    }
                    '\r' => start = if letters.is_empty() { at.start } else { start },
                    shown => letters.push(Letter {
                        at,
                        shown,
                        math: false,
                    }),
                }
            }
            if letters.is_empty() {
                start = start.max(part.end);
            }
        }
        self.add(&mut letters, false);
    }

    fn read(text: &str, range: &Range<usize>) -> Self {
        let mut source = Self::default();
        let mut letters = Vec::new();
        let mut code: Option<Vec<Range<usize>>> = None;
        let mut picture = 0;
        let mut row = 0..0;
        let events = format::read(text)
            .skip_while(|(_, at)| at.start < range.start)
            .take_while(|(event, at)| {
                // A cell the last row stops short of is told of behind it.
                let cell = matches!(
                    event,
                    Event::Start(Tag::TableCell) | Event::End(TagEnd::TableCell)
                );
                at.start < range.end || cell
            });
        for (event, at) in events {
            match event {
                Event::Text(words) if code.is_some() => {
                    let lines = code.get_or_insert_default();
                    // The reader may tell of a line and its end apart.
                    let end = if words.ends_with('\n') {
                        at.start
                            + text[at.start..]
                                .find('\n')
                                .map_or(at.len(), |i| (i + 1).max(at.len()))
                    } else {
                        at.end
                    };
                    lines.push(at.start..end);
                }
                Event::Text(ref words) | Event::Code(ref words) | Event::InlineMath(ref words) => {
                    let math = matches!(event, Event::InlineMath(_));
                    // The marks around code are in its range too. A sign that
                    // is written by its name is one letter.
                    let written = &text[at.clone()];
                    let named = matches!(event, Event::Text(_)) && *written != **words;
                    let whole = written.find(&**words).filter(|_| !named);
                    let whole = whole.map(|first| at.start + first);
                    // The sign that makes a mark a letter goes with it.
                    let known = letters.last().map_or(0, |letter: &Letter| letter.at.end);
                    let escaped = matches!(event, Event::Text(_))
                        && at.start > known.max(range.start)
                        && text[..at.start].ends_with('\\');
                    let first = letters.len();
                    letters.extend(words.char_indices().map(|(i, shown)| {
                        Letter {
                            at: whole.map_or(at.clone(), |first| {
                                first + i..first + i + shown.len_utf8()
                            }),
                            shown,
                            math,
                        }
                    }));
                    // Beside an equation is outside its marks.
                    if math && let [first, ..] = &mut letters[first..] {
                        first.at.start = at.start;
                    }
                    if math && let [.., last] = &mut letters[first..] {
                        last.at.end = at.end;
                    }
                    if escaped && let Some(letter) = letters.get_mut(first) {
                        letter.at.start = at.start - 1;
                    }
                }
                Event::Start(Tag::CodeBlock(_)) => {
                    source.add(&mut letters, false);
                    code = Some(Vec::new());
                }
                Event::End(TagEnd::CodeBlock) => {
                    source.add_lines(text, code.take().unwrap_or_default());
                }
                Event::Start(Tag::Image { .. }) => {
                    source.add(&mut letters, picture > 0);
                    picture += 1;
                }
                Event::End(TagEnd::Image) => {
                    source.add(&mut letters, true);
                    picture -= 1;
                }
                Event::Start(
                    Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. },
                )
                | Event::End(
                    TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link,
                )
                | Event::SoftBreak
                | Event::HardBreak
                | Event::InlineHtml(_)
                | Event::TaskListMarker(_)
                | Event::FootnoteReference(_) => {}
                other => {
                    source.add(&mut letters, false);
                    match other {
                        Event::Start(Tag::Table(columns)) => {
                            source.tables += 1;
                            source.columns = columns.len();
                        }
                        Event::Start(Tag::TableHead | Tag::TableRow) => row = at,
                        // One the row stops short of is told of at its end.
                        Event::Start(Tag::TableCell) => {
                            source.cells.push((at.start < row.end).then_some(at));
                        }
                        _ => {}
                    }
                }
            }
        }
        source.add(&mut letters, false);
        source
    }

    /// The nearest text of the page in the source, when nothing else can be it:
    /// all texts of the block pair up, or its words are there once.
    fn leaf(&self, shown: &Shown) -> Option<&Leaf> {
        let texts: Vec<_> = shown.texts.iter().map(|words| plain(words)).collect();
        let pairs = |leaves: &[&Leaf]| {
            let mut both = leaves.iter().zip(&texts);
            leaves.len() == texts.len() && both.all(|(leaf, text)| leaf.reads(text))
        };
        let all: Vec<_> = self.leaves.iter().collect();
        let drawn: Vec<_> = self.leaves.iter().filter(|leaf| !leaf.picture).collect();
        for leaves in [&all, &drawn] {
            if !shown.part && pairs(leaves) {
                return leaves.get(shown.nearest).copied();
            }
        }
        let wanted = texts.get(shown.nearest)?;
        let once = texts.iter().filter(|text| *text == wanted).count() == 1;
        let mut same = self.leaves.iter().filter(|leaf| leaf.plain() == *wanted);
        let leaf = same.next().filter(|_| once)?;
        same.next().is_none().then_some(leaf)
    }
}

impl Leaf {
    fn plain(&self) -> Vec<char> {
        let letters = self.letters.iter().map(|letter| letter.shown);
        letters.filter(|c| !c.is_whitespace()).collect()
    }

    /// Whether the page draws it as `words`, with anything for its equations.
    fn reads(&self, words: &[char]) -> bool {
        let letters: Vec<_> = (self.letters.iter())
            .filter(|letter| !letter.shown.is_whitespace())
            .collect();
        let mut parts = letters.chunk_by(|a, b| a.math == b.math).peekable();
        let mut rest = words;
        let mut math = false;
        while let Some(part) = parts.next() {
            if part[0].math {
                math = true;
                continue;
            }
            let part: Vec<_> = part.iter().map(|letter| letter.shown).collect();
            let at = match (math, parts.peek()) {
                (false, _) => rest.starts_with(&part).then_some(0),
                (true, None) => rest.ends_with(&part).then(|| rest.len() - part.len()),
                (true, Some(_)) => rest.windows(part.len()).position(|at| at == part),
            };
            let Some(at) = at else { return false };
            rest = &rest[at + part.len()..];
            math = false;
        }
        math || rest.is_empty()
    }

    /// Where in the source the place `offset` of `words` is, if that is sure.
    fn caret(&self, words: &str, offset: usize) -> Option<usize> {
        let (before, after) = words.split_at(words.floor_char_boundary(offset.min(words.len())));
        let (left, right) = (plain(before), plain(after));
        let letters: Vec<_> = (self.letters.iter().enumerate())
            .filter(|(_, letter)| !letter.shown.is_whitespace())
            .collect();
        // How many letters of the source are before the place.
        let count = if self.plain() == [&left[..], &right].concat() {
            left.len()
        } else {
            // An equation is drawn in letters of its own. The few beside the
            // place still tell it, unless they come twice.
            let all = [&left[..], &right].concat();
            let once = |near: &[char]| {
                let drawn = all.windows(near.len()).filter(|at| *at == near);
                let mut found = (letters.windows(near.len()).enumerate())
                    .filter(|(_, at)| at.iter().zip(near).all(|(a, b)| a.1.shown == *b));
                let first = found.next()?.0;
                (drawn.count() == 1 && found.next().is_none()).then_some(first)
            };
            (1..=8).rev().find_map(|many| {
                let behind = left.len().checked_sub(many).map(|from| &left[from..]);
                let behind = behind.and_then(once).map(|at| at + many);
                behind.or_else(|| once(right.get(..many)?))
            })?
        };
        // At the start of a word, which may be the first of its line, it is
        // there and not behind the word before.
        let starts = !after.starts_with(char::is_whitespace)
            && (before.is_empty() || before.ends_with(char::is_whitespace));
        if starts && let Some((_, letter)) = letters.get(count) {
            return Some(letter.at.start);
        }
        let spaces = before.chars().rev().take_while(|c| c.is_whitespace());
        let (next, at) = match count.checked_sub(1) {
            Some(last) => {
                let (last, letter) = letters.get(last)?;
                (last + 1, letter.at.end)
            }
            None => (0, self.start),
        };
        // The spaces after that letter, as many as there are before the place.
        let passed = self.letters[next..].iter().take(spaces.count());
        let passed = passed.take_while(|letter| letter.shown.is_whitespace());
        Some(passed.last().map_or(at, |letter| letter.at.end))
    }
}

fn plain(words: &str) -> Vec<char> {
    words.chars().filter(|c| !c.is_whitespace()).collect()
}

/// The cell at the point of `shown`: the nearest row, and in it the nearest
/// column, as an empty cell has no size.
fn cell(shown: &Shown, columns: usize) -> Option<usize> {
    let away = |at: f32, spans: &mut dyn Iterator<Item = (f32, f32)>| {
        let (low, high) = spans.fold((f32::INFINITY, f32::NEG_INFINITY), |all, span| {
            (all.0.min(span.0), all.1.max(span.0 + span.1))
        });
        (low - at).max(at - high).max(0.)
    };
    let rows = shown.cells.chunks(columns.max(1));
    let (row, _) = rows
        .map(|row| away(shown.point.y, &mut row.iter().map(|c| (c.y, c.height))))
        .enumerate()
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    let (column, _) = (0..columns)
        .map(|column| {
            let cells = shown.cells.iter().skip(column).step_by(columns);
            away(shown.point.x, &mut cells.map(|c| (c.x, c.width)))
        })
        .enumerate()
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    Some(row * columns + column)
}

/// Where in `text` the letter under the pointer is, in the block that `range`
/// makes. Nothing when that is not sure: a grade beside the wrong name is
/// worse than one more click.
pub(super) fn caret(text: &str, range: &Range<usize>, shown: &Shown) -> Option<usize> {
    let source = Source::read(text, range);
    let words = shown.texts.get(shown.nearest);
    let rows = shown.cells.iter().map(|cell| (cell.y, cell.height));
    let beside = rows.clone().any(|(y, _)| y <= shown.point.y)
        && rows.clone().any(|(y, height)| shown.point.y <= y + height);
    let at = if shown.cell.is_some() || beside {
        if source.tables != 1 || source.cells.len() != shown.cells.len() {
            return None;
        }
        let under = cell(shown, source.columns)?;
        let at = source.cells.get(under)?.as_ref()?;
        let mut inside = (source.leaves.iter()).filter(|leaf| at.contains(&leaf.start));
        if shown.cell == Some(under)
            && let (Some(leaf), None) = (inside.next(), inside.next())
            && leaf.reads(&plain(words?))
        {
            leaf.caret(words?, shown.offset)?
        } else {
            // An empty one, or the room beside its words.
            let words = text[at.clone()].trim_end();
            match words {
                "" => at.start + usize::from(at.len() > 1 && text[at.clone()].starts_with(' ')),
                _ => at.start + words.len(),
            }
        }
    } else {
        source.leaf(shown)?.caret(words?, shown.offset)?
    };
    (range.start..=range.end).contains(&at).then_some(at)
}

/// The same in the information a note begins with, shown line by line.
pub(super) fn caret_in_front(text: &str, range: &Range<usize>, shown: &Shown) -> Option<usize> {
    let mut start = range.start;
    // The line of dashes is not shown.
    for _ in 0..=shown.nearest {
        let end = format::line_end(text, start);
        start = end + format::ending(text, end);
    }
    let line = start..format::line_end(text, start);
    let words = shown.texts.get(shown.nearest)?;
    let offset = words.floor_char_boundary(shown.offset.min(words.len()));
    let same = line.end <= range.end && text[line.clone()].ends_with(words.as_str());
    same.then(|| line.end - words.len() + offset)
}

#[cfg(test)]
mod tests;
