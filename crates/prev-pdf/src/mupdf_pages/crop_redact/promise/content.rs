//! What a page shows, as far as a redaction must take it away or leave it.

use super::*;
use mupdf::device::{DeviceFlags, Metatext};
use mupdf::{
    ColorParams, Colorspace, Function, Image, Matrix, NativeDevice, Path, StrokeState, Text,
};
use std::hash::{DefaultHasher, Hasher};
use std::ops::Range;

/// How far the numbers of a page written anew may move something, in points.
const DRIFT: f32 = 0.5;
/// Shorter words can stand in a tag by chance.
const WORD: usize = 4;
/// Dots read on one page, not counting pictures under a redaction.
const MOST_DOTS: usize = 400_000_000;

#[derive(Clone, Copy, PartialEq)]
enum Fate {
    Goes,
    /// Too close to the edge of a redaction to tell, or cropped away, so it goes
    /// with the shape that crops it.
    Either,
    Stays,
}

trait Shown {
    fn fate(&self) -> Fate;
    fn is(&self, other: &Self) -> bool;
}

struct Letter {
    /// Filled, outlined, a clip or unseen.
    way: u8,
    fate: Fate,
    glyph: i32,
    character: Option<char>,
    at: [f32; 2],
    size: f32,
    advance: f32,
}

struct Picture {
    fate: Fate,
    place: [f32; 6],
    size: (u32, u32),
    /// Whether the dots under redactions are all alike.
    blank: bool,
    /// Stands for all other dots, with the name of their color space.
    rest: Option<(String, u64)>,
}

pub(super) struct Content {
    pub(super) marks: Vec<mupdf::Rect>,
    letters: Vec<Letter>,
    pictures: Vec<Picture>,
    /// Words to read out instead of letters shown.
    spoken: Vec<String>,
    /// How many patterns and soft masks this is inside of.
    aside: usize,
    /// What each shape that crops leaves to be seen, the innermost last.
    seen: Vec<mupdf::Rect>,
    dots_left: usize,
}

/// What stands in the same place on a page `before` and `after` its redaction,
/// which keeps the order. `None` if something is missing, left over or new.
fn pairs<'a, T: Shown>(before: &'a [T], after: &'a [T]) -> Option<Vec<(&'a T, &'a T)>> {
    let mut pairs = Vec::new();
    let mut after = after.iter().peekable();
    // Two of the same almost in one place, for a bold look: only one may be
    // near enough to a redaction to go.
    let mut twin: Option<&T> = None;
    for old in before {
        let new = after.next_if(|new| new.is(old));
        match (old.fate(), new) {
            (Fate::Goes, Some(_)) => return None,
            (Fate::Stays, None) if twin.take_if(|twin| twin.is(old)).is_none() => return None,
            (Fate::Either, new) => twin = new.or(twin),
            _ => {}
        }
        pairs.extend(new.map(|new| (old, new)));
    }
    after.next().is_none().then_some(pairs)
}

fn overlap(a: &mupdf::Rect, b: &mupdf::Rect) -> bool {
    a.x0 <= b.x1 && b.x0 <= a.x1 && a.y0 <= b.y1 && b.y0 <= a.y1
}

impl Shown for Letter {
    fn fate(&self) -> Fate {
        self.fate
    }

    fn is(&self, other: &Self) -> bool {
        let drift = DRIFT.max(self.size / 50.);
        (self.way, self.glyph, self.character) == (other.way, other.glyph, other.character)
            && std::iter::zip(self.at, other.at).all(|(a, b)| (a - b).abs() <= drift)
    }
}

impl Shown for Picture {
    fn fate(&self) -> Fate {
        self.fate
    }

    fn is(&self, other: &Self) -> bool {
        self.size == other.size
            && std::iter::zip(self.place, other.place).all(|(a, b)| (a - b).abs() <= DRIFT)
    }
}

/// Whether the dots of `image` under `marks` are all alike, and what stands for
/// all others, unless a redaction writes those with other numbers.
fn dots(
    image: &Image,
    place: &Matrix,
    marks: &[mupdf::Rect],
) -> Option<(bool, Option<(String, u64)>)> {
    let dots = image.to_pixmap().ok()?;
    let back = place.invert()?;
    let (width, height) = (dots.width() as usize, dots.height() as usize);
    let each = dots.n() as usize;
    let stride = usize::try_from(dots.stride()).ok()?;
    let mut samples = dots.samples().to_vec();
    if each == 0 || stride < width * each || samples.len() < stride * height {
        return None;
    }
    // The rows and columns of a mark, made larger by `more` on each side.
    let range = |a: f32, b: f32, length: usize, more: f32| -> Range<usize> {
        let length = length as f32;
        let from = (a.min(b) * length - more).floor().clamp(0., length) as usize;
        let to = (a.max(b) * length + more).ceil().clamp(0., length) as usize;
        from..to.max(from)
    };
    let under = |more: f32| {
        let marks = marks.iter().map(|mark| mark.transform(&back));
        let rows = marks.flat_map(move |mark| {
            let columns = range(mark.x0, mark.x1, width, more);
            let rows = range(mark.y0, mark.y1, height, more);
            rows.map(move |y| y * stride + columns.start * each..y * stride + columns.end * each)
        });
        rows.collect::<Vec<_>>()
    };
    // MuPDF blanks each dot that a redaction touches, give or take a bit.
    let blanked = under(-0.01);
    let mut blanked = blanked
        .iter()
        .flat_map(|row| samples[row.clone()].chunks_exact(each));
    let first = blanked.next();
    let blank = blanked.all(|dot| Some(dot) == first);
    // At least one dot more. It rounds away from whole dots: a place written
    // anew is off by a hair, which must not move the edge.
    for row in under(1.37) {
        samples[row].fill(0);
    }
    let mut rest = DefaultHasher::new();
    rest.write(&samples);
    let rest = (dots.color_space_name(), rest.finish());
    Some((blank, (!dots.has_spot_or_lab_colors()).then_some(rest)))
}

impl Content {
    pub(super) fn of(page: &PdfPage, marks: Vec<mupdf::Rect>) -> Result<Self> {
        let empty = Self {
            marks,
            letters: Vec::new(),
            pictures: Vec::new(),
            spoken: Vec::new(),
            aside: 0,
            seen: Vec::new(),
            dots_left: MOST_DOTS,
        };
        let mut content = page.show_contents(empty)?;
        // Letters both filled and outlined come in groups, which a redaction divides.
        content.letters.sort_by_key(|letter| letter.way);
        Ok(content)
    }

    /// Fails unless `after` is this page redacted. Otherwise gives the words
    /// that no longer stand on it.
    pub(super) fn kept_in(&self, after: &Self) -> Result<HashSet<String>> {
        let letters = pairs(&self.letters, &after.letters).is_some();
        ensure(letters, "a letter is left over, or one beside it moved")?;
        let pictures = pairs(&self.pictures, &after.pictures);
        ensure(pictures.is_some(), "a picture is left over or missing")?;
        for (old, new) in pictures.into_iter().flatten() {
            // Some colors are written as others, whose numbers cannot be compared.
            let same = match (&old.rest, &new.rest) {
                (Some((a, old)), Some((b, new))) => a != b || old == new,
                (old, _) => old.is_none(),
            };
            ensure(new.blank, "part of a picture is left over")?;
            ensure(same, "a picture beside a redaction changed")?;
        }
        let left: String = after.letters.iter().filter_map(|l| l.character).collect();
        let mut words = self.redacted_words();
        words.retain(|word| !left.contains(word));
        let spoken = after.spoken.iter().any(|text| says(text, &words));
        ensure(!spoken, "words to read out")?;
        Ok(words)
    }

    fn redacted_words(&self) -> HashSet<String> {
        let mut words = HashSet::new();
        let mut word = String::new();
        let mut last: Option<&Letter> = None;
        for letter in &self.letters {
            let next = last.is_some_and(|last| {
                let [x, y] = [0, 1].map(|side| letter.at[side] - last.at[side]);
                x.hypot(y) <= last.advance + 0.15 * last.size
            });
            let gone = letter.fate == Fate::Goes;
            let character = letter.character.filter(|c| gone && c.is_alphanumeric());
            if !next || character.is_none() {
                words.insert(std::mem::take(&mut word));
            }
            word.extend(character);
            last = Some(letter);
        }
        words.insert(word);
        words.retain(|word| word.chars().count() >= WORD);
        words
    }

    /// MuPDF takes out a letter if a redaction touches its box, made a tenth
    /// smaller on each side.
    fn fate_of_letter(&self, area: &mupdf::Rect) -> Fate {
        // Not `width` and `height`: one is 0 if the other is.
        let (x, y) = ((area.x1 - area.x0) / 10., (area.y1 - area.y0) / 10.);
        let larger = |more: f32| {
            let (x, y) = (x - more, y - more);
            mupdf::Rect::new(area.x0 + x, area.y0 + y, area.x1 - x, area.y1 - y)
        };
        let touched = |more: f32| {
            let area = larger(more);
            self.marks.iter().any(|mark| overlap(&area, mark))
        };
        match (
            touched(-DRIFT),
            touched(DRIFT) || self.cropped(&larger(-DRIFT)),
        ) {
            (true, _) => Fate::Goes,
            (_, true) => Fate::Either,
            _ => Fate::Stays,
        }
    }

    fn crop(&mut self, shape: Option<mupdf::Rect>) {
        let around = self.seen.last().copied().unwrap_or(mupdf::Rect::INF);
        let seen = shape.map_or(around, |shape| around.intersect(&shape));
        self.seen.push(seen);
    }

    fn cropped(&self, area: &mupdf::Rect) -> bool {
        let seen = self.seen.last();
        seen.is_some_and(|seen| seen.is_empty() || !overlap(area, seen))
    }

    /// Gives the box around the letters.
    fn text(&mut self, way: u8, text: &Text, ctm: &Matrix) -> Option<mupdf::Rect> {
        if self.aside > 0 {
            return None;
        }
        let mut around: Option<mupdf::Rect> = None;
        for span in text.spans() {
            for letter in span.letters().filter(|letter| letter.glyph >= 0) {
                let mut place = span.trm();
                (place.e, place.f) = (letter.origin.x, letter.origin.y);
                let place = place * ctm.clone();
                let area = span.letter_box(letter.glyph).ok();
                let shown = area.map(|area| area.transform(&place));
                around = match (around, shown) {
                    (Some(a), Some(b)) => Some(mupdf::Rect::new(
                        a.x0.min(b.x0),
                        a.y0.min(b.y0),
                        a.x1.max(b.x1),
                        a.y1.max(b.y1),
                    )),
                    (a, b) => a.or(b),
                };
                self.letters.push(Letter {
                    way,
                    fate: shown.map_or(Fate::Either, |area| self.fate_of_letter(&area)),
                    glyph: letter.glyph,
                    character: u32::try_from(letter.character)
                        .ok()
                        .and_then(char::from_u32),
                    at: [place.e, place.f],
                    size: place.c.hypot(place.d),
                    advance: area.map_or(0., |area| area.x1 * place.a.hypot(place.b)),
                });
            }
        }
        around
    }

    fn picture(&mut self, image: &Image, place: &Matrix, stencil: bool) {
        if self.aside > 0 {
            return;
        }
        let area = mupdf::Rect::new(0., 0., 1., 1.).transform(place);
        let within = |area: &mupdf::Rect, more: f32| {
            self.marks.iter().any(|mark| {
                area.x0 >= mark.x0 - more
                    && area.y0 >= mark.y0 - more
                    && area.x1 <= mark.x1 + more
                    && area.y1 <= mark.y1 + more
            })
        };
        // A redaction over all that is to be seen of it can take it away whole.
        let seen = self.seen.last().map_or(area, |seen| area.intersect(seen));
        let fate = match (
            within(&area, -DRIFT),
            within(&seen, DRIFT) || self.cropped(&area),
        ) {
            (true, _) => Fate::Goes,
            (_, true) => Fate::Either,
            _ => Fate::Stays,
        };
        let touched = self.marks.iter().any(|mark| overlap(&area, mark));
        let size = (image.width(), image.height());
        let many = size.0 as usize * size.1 as usize;
        let own = (touched || many <= self.dots_left)
            .then(|| dots(image, place, &self.marks))
            .flatten();
        let mask = image.mask().filter(|_| touched);
        let mask = mask.and_then(|mask| dots(&mask, place, &self.marks));
        if !touched {
            self.dots_left = self.dots_left.saturating_sub(many);
        }
        let blank = [&own, &mask].into_iter().flatten().all(|(blank, _)| *blank);
        let Matrix { a, b, c, d, e, f } = *place;
        self.pictures.push(Picture {
            fate,
            place: [a, b, c, d, e, f],
            size,
            blank,
            // A stencil that was redacted is written the other way round.
            rest: own
                .and_then(|(_, rest)| rest)
                .filter(|_| !(stencil && touched)),
        });
    }
}

impl NativeDevice for Content {
    fn clip_path(&mut self, path: &Path, _: bool, ctm: Matrix, _: mupdf::Rect) {
        self.crop(path.bounds(None, &ctm).ok());
    }

    fn clip_stroke_path(&mut self, _: &Path, _: &StrokeState, _: Matrix, _: mupdf::Rect) {
        self.crop(None);
    }

    fn clip_image_mask(&mut self, _: &Image, _: Matrix, _: mupdf::Rect) {
        self.crop(None);
    }

    fn pop_clip(&mut self) {
        self.seen.pop();
    }

    fn fill_text(
        &mut self,
        text: &Text,
        ctm: Matrix,
        _: &Colorspace,
        _: &[f32],
        _: f32,
        _: ColorParams,
    ) {
        self.text(0, text, &ctm);
    }

    fn stroke_text(
        &mut self,
        text: &Text,
        _: &StrokeState,
        ctm: Matrix,
        _: &Colorspace,
        _: &[f32],
        _: f32,
        _: ColorParams,
    ) {
        self.text(1, text, &ctm);
    }

    fn clip_text(&mut self, text: &Text, ctm: Matrix, _: mupdf::Rect) {
        let around = self.text(2, text, &ctm);
        self.crop(around);
    }

    fn clip_stroke_text(&mut self, text: &Text, _: &StrokeState, ctm: Matrix, _: mupdf::Rect) {
        let around = self.text(3, text, &ctm);
        self.crop(around);
    }

    fn ignore_text(&mut self, text: &Text, ctm: Matrix) {
        self.text(4, text, &ctm);
    }

    fn fill_image(&mut self, image: &Image, ctm: Matrix, _: f32, _: ColorParams) {
        self.picture(image, &ctm, false);
    }

    fn fill_image_mask(
        &mut self,
        image: &Image,
        ctm: Matrix,
        _: &Colorspace,
        _: &[f32],
        _: f32,
        _: ColorParams,
    ) {
        self.picture(image, &ctm, true);
    }

    fn begin_metatext(&mut self, kind: Metatext, text: &str) {
        if self.aside == 0 && kind.replaces_letters() {
            self.spoken.push(text.to_owned());
        }
    }

    fn begin_mask(&mut self, _: mupdf::Rect, _: bool, _: &Colorspace, _: &[f32], _: ColorParams) {
        self.aside += 1;
    }

    fn end_mask(&mut self, _: &Function) {
        self.aside = self.aside.saturating_sub(1);
        // A mask ends like a shape that crops.
        self.crop(None);
    }

    fn begin_tile(&mut self, _: mupdf::Rect, _: mupdf::Rect, _: f32, _: f32, _: Matrix) {
        self.aside += 1;
    }

    fn end_tile(&mut self) {
        self.aside = self.aside.saturating_sub(1);
    }

    fn render_flags(&mut self, set: DeviceFlags, clear: DeviceFlags) {
        // A pattern that fits within one cell is drawn directly.
        self.aside += usize::from(set.pattern_content());
        self.aside = self
            .aside
            .saturating_sub(usize::from(clear.pattern_content()));
    }
}
