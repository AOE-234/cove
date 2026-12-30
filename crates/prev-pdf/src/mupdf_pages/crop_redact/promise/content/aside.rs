//! Words that can show in more than one place, and so are judged by all of
//! them: those in the cells of a pattern or in a soft mask, and those inside a
//! letter that is a drawing. If any place beside the redactions shows a word
//! whole, it may stay: nobody was told that it is gone.

use super::*;
use std::borrow::Cow;

/// Cells looked at for one letter or picture.
const MOST_CELLS: f32 = 10_000.;

#[derive(Clone, Copy, Default)]
pub(super) struct Places {
    pub under: bool,
    pub beside: bool,
}

impl Places {
    pub fn add(&mut self, other: Self) {
        self.under |= other.under;
        self.beside |= other.beside;
    }

    pub fn only_under(self) -> bool {
        self.under && !self.beside
    }
}

pub(super) struct Cell {
    /// What is filled with cells and what one shows, in the pattern's own space.
    pub area: mupdf::Rect,
    pub view: mupdf::Rect,
    pub steps: [f32; 2],
    pub ctm: Matrix,
    pub pattern: i32,
    /// What is to be seen of them on the page.
    pub shown: mupdf::Rect,
}

fn within(area: &mupdf::Rect, around: &mupdf::Rect) -> bool {
    area.x0 >= around.x0 - DRIFT
        && area.y0 >= around.y0 - DRIFT
        && area.x1 <= around.x1 + DRIFT
        && area.y1 <= around.y1 + DRIFT
}

fn larger(area: &mupdf::Rect, more: f32) -> mupdf::Rect {
    mupdf::Rect::new(
        area.x0 - more,
        area.y0 - more,
        area.x1 + more,
        area.y1 + more,
    )
}

pub(super) fn touched(area: &mupdf::Rect, marks: &[mupdf::Rect]) -> Places {
    let touched = |more| marks.iter().any(|mark| overlap(&larger(area, more), mark));
    Places {
        under: touched(-DRIFT),
        beside: !touched(DRIFT),
    }
}

pub(super) fn moved(area: &mupdf::Rect, x: f32, y: f32) -> mupdf::Rect {
    mupdf::Rect::new(area.x0 + x, area.y0 + y, area.x1 + x, area.y1 + y)
}

impl Cell {
    /// How far the cells that show what has `area` in the first are from that,
    /// and whether these are all. Of very many it takes some all over the shape.
    pub fn moves(&self, area: &mupdf::Rect) -> (Vec<[f32; 2]>, bool) {
        let numbers = |filled: [f32; 2], view: [f32; 2], step: f32| {
            let from = ((filled[0] - view[1]) / step).floor();
            (from, ((filled[1] - view[0]) / step).ceil() - from + 1.)
        };
        let (area_x, view_x) = ([self.area.x0, self.area.x1], [self.view.x0, self.view.x1]);
        let (area_y, view_y) = ([self.area.y0, self.area.y1], [self.view.y0, self.view.y1]);
        let [step_x, step_y] = self.steps.map(f32::abs);
        let (left, columns) = numbers(area_x, view_x, step_x);
        let (low, rows) = numbers(area_y, view_y, step_y);
        let all = columns * rows <= MOST_CELLS;
        let (stride, most) = if all {
            (1., MOST_CELLS)
        } else {
            ((columns.max(rows) / 100.).ceil(), 101.)
        };
        let Matrix { a, b, c, d, .. } = self.ctm;
        let mut moves = Vec::new();
        for row in 0..(rows / stride).min(most) as usize {
            for column in 0..(columns / stride).min(most) as usize {
                let x = (left + column as f32 * stride) * step_x;
                let y = (low + row as f32 * stride) * step_y;
                let (x, y) = (a * x + c * y, b * x + d * y);
                if overlap(&moved(area, x, y), &self.shown) {
                    moves.push([x, y]);
                }
            }
        }
        (moves, all)
    }

    /// Where the cells show what has `area` in the first of them.
    pub fn places(&self, area: &mupdf::Rect, marks: &[mupdf::Rect]) -> Places {
        let mut places = Places::default();
        let (moves, all) = self.moves(area);
        for [x, y] in moves {
            let area = moved(area, x, y);
            let here = touched(&area, marks);
            places.under |= here.under;
            places.beside |= here.beside && within(&area, &self.shown);
        }
        places.under |= !all && touched(&self.shown, marks).under;
        places
    }
}

/// Tells one letter in a cell from another: its shape and where it stands.
pub(super) type Key = (i32, i32, [i32; 4]);

/// What a pattern or a soft mask shows, the same each time it is used, with
/// where each letter is.
#[derive(Default)]
pub(super) struct Aside {
    /// The patterns, and soft masks (`None`), that this is inside of.
    pub inside: Vec<Option<Cell>>,
    letters: Vec<Key>,
    places: Vec<Places>,
    patterns: HashSet<i32>,
    /// With the patterns that show it.
    seen: HashMap<Vec<Key>, (Vec<Places>, HashSet<i32>)>,
}

impl Aside {
    pub fn leave(&mut self) {
        self.inside.pop();
        if self.inside.is_empty() && !self.letters.is_empty() {
            let places = std::mem::take(&mut self.places);
            let all = self.seen.entry(std::mem::take(&mut self.letters));
            let empty = || (vec![Places::default(); places.len()], HashSet::new());
            let (all, patterns) = all.or_insert_with(empty);
            for (all, one) in std::iter::zip(all, places) {
                all.add(one);
            }
            patterns.extend(self.patterns.drain());
        }
    }

    /// Notes a letter that has `area` at `place`, and says where it shows.
    pub fn letter(
        &mut self,
        [glyph, code]: [i32; 2],
        place: &Matrix,
        area: &mupdf::Rect,
        marks: &[mupdf::Rect],
        seen: &mupdf::Rect,
    ) -> Places {
        let mut cells = self.inside.iter().flatten();
        let (cell, more) = (cells.next(), cells.next());
        let shows = overlap(area, seen)
            && cell.is_none_or(|cell| {
                more.is_some() || overlap(area, &cell.view.transform(&cell.ctm))
            });
        let places = match cell {
            _ if !shows => Places::default(),
            // Cells within cells: not looked at one by one.
            Some(cell) if more.is_some() => Places {
                under: touched(&cell.shown, marks).under,
                beside: false,
            },
            Some(cell) => cell.places(area, marks),
            None => touched(area, marks),
        };
        let own = more.or(cell).and_then(|cell| cell.ctm.invert());
        let at = own.map_or_else(|| place.clone(), |own| place.clone() * own);
        let at = [at.e, at.f, at.a, at.d].map(|part| (part * 10.).round() as i32);
        let patterns = self.inside.iter().flatten().map(|cell| cell.pattern);
        self.patterns.extend(patterns);
        self.letters.push((glyph, code, at));
        self.places.push(places);
        places
    }

    /// Whether a letter shows only under the redactions.
    pub fn hides_words(&self) -> bool {
        self.hiding().next().is_some()
    }

    fn hiding(&self) -> impl Iterator<Item = &HashSet<i32>> {
        let all = self.seen.values();
        all.filter(|(places, _)| places.iter().any(|places| places.only_under()))
            .map(|(_, patterns)| patterns)
    }

    /// The patterns that have a letter which shows only under the redactions.
    pub fn hiding_patterns(&self) -> impl Iterator<Item = i32> + '_ {
        self.hiding().flatten().copied()
    }
}

/// Whether `content` shows more than one letter. A single one is a shape like
/// that in any other font. A word in a string can look like a command.
pub(in super::super) fn shows_words(content: &[u8]) -> bool {
    let content = &without_pictures(content);
    has_command(content, &[b"Tj", b"TJ", b"'", b"\""]) && codes(content) > 1
}

/// Whether what a letter's drawing shows could be words.
pub(super) fn may_show_words(content: &[u8]) -> bool {
    shows_words(content) || has_command(&without_pictures(content), &[b"Do"])
}

/// `content` without the dots of pictures written in it, which can look like
/// anything.
fn without_pictures(content: &[u8]) -> Cow<'_, [u8]> {
    let space = |byte: Option<&u8>| byte.is_none_or(|byte| b"\0\t\n\x0c\r ".contains(byte));
    let alone = |word: &[u8], at: usize| {
        content[at..].starts_with(word)
            && space(at.checked_sub(1).and_then(|at| content.get(at)))
            && space(content.get(at + 2))
    };
    let (mut kept, mut from, mut at) = (Vec::new(), 0, 0);
    while at < content.len() {
        if !alone(b"ID", at) {
            at = past(content, at);
            continue;
        }
        kept.extend(&content[from..at]);
        let Some(end) = (at + 2..content.len()).find(|&end| alone(b"EI", end)) else {
            return kept.into();
        };
        (from, at) = (end, end + 2);
    }
    if from == 0 {
        return content.into();
    }
    kept.extend(&content[from..]);
    kept.into()
}

/// The place after the string or comment that begins `at`, or after that byte.
fn past(content: &[u8], at: usize) -> usize {
    let rest = &content[at..];
    let length = match rest {
        [b'%', ..] => rest.iter().position(|byte| b"\r\n".contains(byte)),
        [b'<', b'<', ..] => Some(2),
        [b'<', ..] => rest.iter().position(|byte| *byte == b'>'),
        [b'(', ..] => {
            let (mut depth, mut escaped) = (0, false);
            rest.iter().position(|byte| {
                match byte {
                    _ if escaped => escaped = false,
                    b'\\' => escaped = true,
                    b'(' => depth += 1,
                    b')' => depth -= 1,
                    _ => {}
                }
                depth == 0
            })
        }
        _ => Some(1),
    };
    at + length.unwrap_or(rest.len()).max(1)
}

fn has_command(content: &[u8], commands: &[&[u8]]) -> bool {
    let mut words = content.split(|byte| b"\0\t\n\x0c\r ()<>[]{}/%".contains(byte));
    words.any(|word| commands.contains(&word))
}

/// How many bytes the strings in `content` have.
fn codes(content: &[u8]) -> usize {
    let (mut count, mut depth, mut hex) = (0, 0_usize, None::<usize>);
    let mut bytes = content.iter().peekable();
    while let Some(byte) = bytes.next() {
        match (byte, depth, &mut hex) {
            (b'\\', 1.., _) => {
                let octal = |byte: &&u8| (b'0'..=b'7').contains(*byte);
                let digits = (0..3)
                    .take_while(|_| bytes.next_if(octal).is_some())
                    .count();
                if digits == 0 {
                    bytes.next();
                }
                count += 1;
            }
            (b'(', 0, None) => depth = 1,
            (b'(', _, None) => (depth, count) = (depth + 1, count + 1),
            (b')', 1.., _) => {
                depth -= 1;
                count += usize::from(depth > 0);
            }
            (_, 1.., _) => count += 1,
            (b'<', 0, None) => hex = bytes.next_if_eq(&&b'<').is_none().then_some(0),
            (b'>', 0, Some(digits)) => {
                count += digits.div_ceil(2);
                hex = None;
            }
            (byte, 0, Some(digits)) => *digits += usize::from(byte.is_ascii_hexdigit()),
            _ => {}
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_in_any_row_or_column_of_a_long_pattern_is_found() {
        let long = |x: f32, y: f32| mupdf::Rect::new(0., 0., x, y);
        for (filled, at) in [
            (long(20., 20_000.), [0., 19_000.]),
            (long(20_000., 20.), [19_000., 0.]),
        ] {
            let shown = moved(&long(20., 20.), at[0], at[1]);
            let cell = Cell {
                area: filled,
                view: long(20., 20.),
                steps: [20., 20.],
                ctm: Matrix::IDENTITY,
                pattern: 1,
                shown,
            };
            let word = mupdf::Rect::new(5., 5., 15., 15.);
            assert_eq!(cell.moves(&word), (vec![at], true));
            assert!(cell.places(&word, &[shown]).only_under());
        }
    }
}
