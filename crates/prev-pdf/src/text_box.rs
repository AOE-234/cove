//! FreeText and form fields use the PDF base fonts, whose advances are in ems.
use std::cell::RefCell;
use std::collections::HashMap;

use crate::annotation::{Align, Annotation, Font};
use crate::geometry::{Rect, Size};

pub(super) struct Advances {
    face: (Font, bool, bool),
    /// Loaded for the first character not yet known.
    font: Option<Option<mupdf::Font>>,
}

thread_local! {
    /// Every width found so far, since a box being resized needs the same ones
    /// many times a frame and loading a font is slow.
    static KNOWN: RefCell<HashMap<(Font, bool, bool, char), f32>> = RefCell::default();
}

/// Query the same fonts that generate the portable drawing, not the Mac
/// text editor, which may draw colour emoji that are missing from the PDF.
pub fn missing_symbol(value: &str) -> bool {
    thread_local! {
        static FONT: Option<mupdf::Font> = mupdf::Font::new("Helvetica").ok();
    }
    FONT.with(|font| {
        font.as_ref().is_some_and(|font| {
            value.chars().any(|c| {
                !c.is_ascii()
                    && !c.is_whitespace()
                    && !matches!(c, '\u{200c}' | '\u{200d}' | '\u{fe0e}' | '\u{fe0f}')
                    && matches!(font.has_drawing(c), Ok(false))
            })
        })
    })
}

impl Advances {
    pub(super) fn new(font: Font, bold: bool, italic: bool) -> Self {
        Self {
            face: (font, bold, italic),
            font: None,
        }
    }

    /// A character the font lacks comes from a fallback font. Allow a full em.
    pub(super) fn em(&mut self, c: char) -> f32 {
        let (font, bold, italic) = self.face;
        let key = (font, bold, italic, c);
        if let Some(known) = KNOWN.with_borrow(|known| known.get(&key).copied()) {
            return known;
        }
        let font = self.font.get_or_insert_with(|| {
            let faces = match font {
                Font::Helvetica => [
                    "Helvetica",
                    "Helvetica-Bold",
                    "Helvetica-Oblique",
                    "Helvetica-BoldOblique",
                ],
                Font::Times => [
                    "Times-Roman",
                    "Times-Bold",
                    "Times-Italic",
                    "Times-BoldItalic",
                ],
                Font::Courier => [
                    "Courier",
                    "Courier-Bold",
                    "Courier-Oblique",
                    "Courier-BoldOblique",
                ],
            };
            mupdf::Font::new(faces[bold as usize + 2 * italic as usize]).ok()
        });
        let Some(font) = font else { return 1. };
        let wide = font
            .encode_character(c as i32)
            .ok()
            .filter(|g| *g != 0)
            .and_then(|glyph| font.advance_glyph(glyph).ok())
            .unwrap_or(1.);
        KNOWN.with_borrow_mut(|known| known.insert(key, wide));
        wide
    }
}

/// The width a text box starts with. Its words wrap there.
pub const NEW_TEXT_WIDTH: f32 = 200.;

/// The sizes resizing a box may give its words.
const SIZES: std::ops::RangeInclusive<f32> = 6. ..=288.;

/// A character of a text box where its line puts it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacedLetter {
    /// Its first byte in the text.
    pub at: usize,
    pub letter: char,
    pub row: usize,
    /// From the left of the box, in points.
    pub x: f32,
    pub width: f32,
}

impl Annotation {
    /// Preserve the drawn width. A pasted box without a width starts at
    /// its natural size. Move inward when its words reach a page edge.
    pub fn fitted_text(&self, page: Size) -> Rect {
        self.text_layout(page).rect
    }

    /// The box only as wide as its longest line, while it still has the
    /// width a new one starts with. One whose width was chosen, or shows as
    /// a border or in how its lines are aligned, stays as it is.
    pub fn snug_text(&self) -> Rect {
        let mut rect = self.rect;
        if self.follows_words() {
            let longest = self.text_layout(self.own_page()).widest;
            rect.x1 = rect.x0 + self.snug_width(longest).min(rect.width());
        }
        rect
    }

    fn follows_words(&self) -> bool {
        let style = self.style;
        let wrap = style.wrap_width.unwrap_or(self.rect.width());
        style.color.is_none() && style.align == Align::Left && (wrap - NEW_TEXT_WIDTH).abs() < 0.01
    }

    fn snug_width(&self, longest: f32) -> f32 {
        (longest + 2.).max(self.style.font_size * 2.)
    }

    /// Keeps the width the box was given, even when it is the one a new box
    /// starts with, which would still follow the words.
    pub fn keep_text_width(&mut self) {
        if (self.rect.width() - NEW_TEXT_WIDTH).abs() < 0.05 {
            self.rect.x1 = self.rect.x0 + NEW_TEXT_WIDTH + 0.05;
        }
    }

    /// Whether the box was made taller than its words need.
    pub fn has_spare_height(&self) -> bool {
        self.text_layout(self.own_page()).height + 0.5 < self.rect.height()
    }

    /// The largest size at which the words fit `room`, which may depend on
    /// the size. It changes evenly with the room: only where the lines end
    /// can jump. Words are left whole unless they are broken already.
    pub fn filling_size(&self, room: impl Fn(f32) -> Rect) -> f32 {
        let style = self.style;
        let words = self.words();
        let inset = self.text_inset();
        let limit = |width: f32| match style.wrap_width {
            Some(_) => f32::INFINITY,
            None => width,
        };
        let now = limit(self.rect.width() - inset);
        let rows = words.lay(style.font_size, now, |_| {});
        let broken = rows.broken;
        // The room a box keeps after its longest line, so that no reader of
        // the file ends it sooner, or the little it has now.
        let spare = (now - rows.widest).clamp(0., 2.);
        let fits = |size: f32| {
            let room = room(size);
            let width = room.width() - inset - spare;
            let rows = words.lay(size, limit(width), |_| {});
            rows.widest <= width
                && (broken || !rows.broken)
                && rows.height(size) + inset <= room.height() + 0.05
        };
        let mut low = SIZES.start().min(style.font_size);
        let mut high = SIZES.end().max(style.font_size);
        for _ in 0..16 {
            let middle = (low + high) / 2.;
            if fits(middle) {
                low = middle;
            } else {
                high = middle;
            }
        }
        low
    }

    /// Every character where its line puts it.
    pub fn placed_text(&self) -> Vec<PlacedLetter> {
        let mut letters = Vec::with_capacity(self.contents.len());
        let width = self.rect.width() - self.text_inset();
        self.words()
            .lay(self.style.font_size, width, |letter| letters.push(letter));
        for row in letters.chunk_by_mut(|a, b| a.row == b.row) {
            let last = row.iter().rev().find(|l| !l.letter.is_whitespace());
            let spare = width - last.map_or(0., |l| l.x + l.width);
            let left = match self.style.align {
                Align::Left => 0.,
                Align::Center => spare / 2.,
                Align::Right => spare,
            } + self.text_inset() / 2.;
            row.iter_mut().for_each(|l| l.x += left);
        }
        letters
    }

    /// The text as the saved page draws it, where that differs from the
    /// text itself: MuPDF breaks only at spaces, so the other places the
    /// editor breaks, as after a hyphen or inside an overlong word, get a
    /// line break. The editable value and its styled runs stay intact.
    pub(super) fn split_words(&self) -> Option<(&'static str, String)> {
        let breaks = self.text_layout(self.own_page()).breaks;
        if breaks.is_empty() {
            return None;
        }
        // Splits `text`, which starts at `offset`, at the breaks inside it.
        let broken = |text: &str, offset: usize| {
            let mut out = String::with_capacity(text.len() + breaks.len());
            for (at, c) in text.char_indices() {
                if breaks.binary_search(&(offset + at)).is_ok() {
                    out.push('\n');
                    if c == ' ' {
                        continue;
                    }
                }
                out.push(c);
            }
            out
        };
        if !crate::rich::is_styled(&self.runs) {
            return Some(("Contents", broken(&self.contents, 0)));
        }
        let mut runs = self.runs.clone();
        let mut offset = 0;
        for run in &mut runs {
            let text = broken(&run.text, offset);
            offset += run.text.len();
            run.text = text;
        }
        Some(("RC", crate::rich::to_xhtml(&runs)))
    }

    /// Its own size as the page, where the page's edges do not matter.
    fn own_page(&self) -> Size {
        Size::new(self.rect.width(), self.rect.height())
    }

    /// What the border takes of the box, both sides together.
    fn text_inset(&self) -> f32 {
        if self.style.color.is_some() {
            4. * self.style.line_width
        } else {
            0.
        }
    }

    fn words(&self) -> Words {
        let font = self.style.font;
        let mut text = String::new();
        let mut letters = Vec::new();
        let mut faces = HashMap::new();
        let mut measure = |part: &str, bold, italic| {
            let face = faces
                .entry((bold, italic))
                .or_insert_with(|| Advances::new(font, bold, italic));
            for c in part.chars() {
                let wide = if matches!(c, '\n' | '\r') {
                    0.
                } else {
                    face.em(c)
                };
                letters.push((text.len(), c, wide));
                text.push(c);
            }
        };
        if !crate::rich::is_styled(&self.runs) {
            measure(&self.contents, false, false);
        } else {
            for run in &self.runs {
                measure(&run.text, run.bold, run.italic);
            }
        }
        let ends = unicode_linebreak::linebreaks(&text)
            .map(|(end, _)| end)
            .collect();
        Words {
            text,
            letters,
            ends,
        }
    }

    fn text_layout(&self, page: Size) -> TextLayout {
        let size = self.style.font_size;
        let inset = self.text_inset();
        let mut width = self.rect.width().min(page.width);
        let grow = width <= 0. || self.style.wrap_width.is_some();
        let limit = if grow { page.width } else { width } - inset;
        let words = self.words();
        let rows = words.lay(size, limit, |_| {});
        let minimum = if grow {
            let mut line = 0.;
            words.letters.iter().fold(0_f32, |longest, &(_, c, em)| {
                line = if matches!(c, '\n' | '\r') {
                    0.
                } else {
                    line + em * size
                };
                longest.max(line)
            }) + 2.
        } else {
            words
                .letters
                .iter()
                .fold(0_f32, |most, l| most.max(l.2 * size))
        };
        width = width.max(minimum + inset).min(page.width);
        let needed = rows.height(size) + inset;
        let height = self.rect.height().max(needed).min(page.height);
        // The empty part of a new box may hang over the edge.
        let shown = if self.follows_words() {
            self.snug_width(rows.widest).min(width)
        } else {
            width
        };
        let x = self.rect.x0.clamp(0., page.width - shown);
        let y = self.rect.y0.clamp(0., page.height - height);
        TextLayout {
            rect: Rect::new(x, y, x + width, y + height),
            height: needed,
            widest: rows.widest,
            breaks: rows.breaks,
        }
    }
}

struct TextLayout {
    /// The box the text needs.
    rect: Rect,
    /// The height its rows need.
    height: f32,
    /// Its widest row.
    widest: f32,
    /// See [`Rows::breaks`].
    breaks: Vec<usize>,
}

/// A box's text, ready to be laid out at any size.
struct Words {
    text: String,
    /// Every character's place in the text and its width in sizes.
    letters: Vec<(usize, char, f32)>,
    /// Where a line may end.
    ends: Vec<usize>,
}

struct Rows {
    count: usize,
    widest: f32,
    /// Where a row starts that MuPDF would not start by itself, in order.
    /// A space there gives way to the break.
    breaks: Vec<usize>,
    /// Whether a word wider than the box was broken inside.
    broken: bool,
}

impl Rows {
    fn height(&self, size: f32) -> f32 {
        self.count as f32 * size * 1.2 + (size * 0.2).max(4.)
    }
}

impl Words {
    /// Lays the text out in rows as the editor does: word by word, by the
    /// same rules for where one may end, and letter by letter inside a word
    /// wider than `limit`.
    fn lay(&self, size: f32, limit: f32, mut place: impl FnMut(PlacedLetter)) -> Rows {
        let mut breaks = Vec::new();
        let mut rows = 1;
        let mut x = 0_f32;
        let mut widest = 0_f32;
        let mut broken = false;
        let mut rest = self.letters.as_slice();
        let mut put = |&(at, letter, em): &(usize, char, f32), rows: usize, x| {
            place(PlacedLetter {
                at,
                letter,
                row: rows - 1,
                x,
                width: em * size,
            });
        };
        for &end in &self.ends {
            // A word, and the blanks and line end after it.
            let (part, later) = rest.split_at(rest.partition_point(|l| l.0 < end));
            rest = later;
            let blanks = part
                .iter()
                .rev()
                .take_while(|l| l.1.is_whitespace())
                .count();
            let (word, blanks) = part.split_at(part.len() - blanks);
            let wide: f32 = word.iter().map(|l| l.2 * size).sum();
            if !word.is_empty() && x > 0. && x + wide > limit {
                rows += 1;
                x = 0.;
                // MuPDF breaks at the space before the word by itself, unless
                // a space inside it, as in "10 /", would tempt it to later.
                let start = word[0].0;
                if !self.text[..start].ends_with(' ') {
                    breaks.push(start);
                } else if word.iter().any(|l| l.1 == ' ') {
                    breaks.push(start - 1);
                }
            }
            let overlong = wide > limit;
            for letter in word {
                let wide = letter.2 * size;
                if overlong && x > 0. && x + wide > limit {
                    rows += 1;
                    x = 0.;
                    breaks.push(letter.0);
                    broken = true;
                }
                put(letter, rows, x);
                x += wide;
                widest = widest.max(x);
            }
            for (i, letter) in blanks.iter().enumerate() {
                let (c, wide) = (letter.1, letter.2 * size);
                put(letter, rows, x);
                if matches!(c, '\n' | '\r') {
                    // "\r\n" ends one line.
                    if c == '\n' || blanks.get(i + 1).is_none_or(|next| next.1 != '\n') {
                        rows += 1;
                        x = 0.;
                    }
                } else if x > 0. && x + wide > limit {
                    rows += 1;
                    x = 0.;
                    if c != ' '
                        && let Some(next) = blanks.get(i + 1).or(rest.first())
                    {
                        breaks.push(next.0);
                    }
                } else {
                    x += wide;
                }
            }
        }
        Rows {
            count: rows,
            // The caret may stand after blanks at the end.
            widest: widest.max(x),
            breaks,
            broken,
        }
    }
}
