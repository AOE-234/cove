//! Very long page contents made of nothing but simple marks: small paths, thin lines, tiny letters and chains of
//! clips.
//!
//! The content is read in many pieces at once. Where a piece begins and what state it begins in are guesses, checked
//! against what the piece before it turned out to leave; those guessed wrong are drawn again. Anything that is not
//! simple is left to the [`Host`], which reads the content in the usual way: it gets everything in front of a long
//! enough simple part, then the finished pixels of that part, then the state behind it.

mod lex;
mod marks;
mod piece;
#[cfg(test)]
mod tests;

use std::fmt::Write as _;
use std::ops::Range;
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use crate::blend::Rgba;
use crate::geom::Matrix;
use crate::par;
use crate::vector::clip::{Chain, Step};
use crate::vector::dash::Dash;
use crate::vector::path::{Cap, Join, Line, Point, Rule, Segment, Stroke};
use marks::{Layer, Shape, Tile, Union};
use piece::{End, Event, Head, How, Kind, Mark, Piece, Task, draw, hairlines, last_start, next_start};

/// One bit for each part of a [`State`].
pub(crate) mod bits {
    pub const CTM: u32 = 1;
    pub const FILL: u32 = 1 << 1;
    pub const FILL_SPACE: u32 = 1 << 2;
    pub const LINE: u32 = 1 << 3;
    pub const LINE_SPACE: u32 = 1 << 4;
    pub const WIDTH: u32 = 1 << 5;
    pub const CAP: u32 = 1 << 6;
    pub const JOIN: u32 = 1 << 7;
    pub const MITER: u32 = 1 << 8;
    pub const DASH: u32 = 1 << 9;
    pub const FONT: u32 = 1 << 10;
    pub const SPACING: u32 = 1 << 11;
    pub const WORD: u32 = 1 << 12;
    pub const SCALE: u32 = 1 << 13;
    pub const LEADING: u32 = 1 << 14;
    pub const RISE: u32 = 1 << 15;
    pub const CLIPS: u32 = 1 << 16;
    pub const FRAME: u32 = 1 << 17;
    /// The states below the first one.
    pub const STACK: u32 = 1 << 18;
    pub const ALL: u32 = STACK - 1;
    pub const STROKE: u32 = WIDTH | CAP | JOIN | MITER | DASH;
    pub const TEXT: u32 = FONT | SPACING | WORD | SCALE | RISE;
}

/// What a character code of one byte shows, for a size of 1.
#[derive(Clone, Debug)]
pub struct Glyph {
    pub advance: f64,
    pub area: f32,
    /// Its centre of mass.
    pub middle: Point,
    pub lines: Vec<Line>,
}

/// By code. Bytes that are no code of their own have no glyph.
pub struct Font {
    pub glyphs: Vec<Option<Glyph>>,
}

impl Font {
    /// From the advance and the closed outline of each code.
    pub fn new(shapes: impl Iterator<Item = Option<(f64, Vec<Line>)>>) -> Self {
        let glyph = |(advance, lines): (f64, Vec<Line>)| {
            let (mut area, mut x, mut y) = (0.0, 0.0, 0.0);
            for l in &lines {
                for (a, b) in l.points.iter().zip(l.points.iter().cycle().skip(1)) {
                    let cross = a.0 * b.1 - a.1 * b.0;
                    area += cross / 2.0;
                    x += (a.0 + b.0) * cross / 6.0;
                    y += (a.1 + b.1) * cross / 6.0;
                }
            }
            let middle = if area == 0.0 { (0.0, 0.0) } else { (x / area, y / area) };
            Glyph { advance, area: area.abs() as f32, middle, lines }
        };
        Self { glyphs: shapes.map(|shape| shape.map(glyph)).collect() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Text {
    /// Its number among the fonts asked for.
    pub font: Option<usize>,
    pub size: f64,
    pub spacing: f64,
    pub word: f64,
    /// 1 is the normal width.
    pub scale: f64,
    pub leading: f64,
    pub rise: f64,
}

/// The part of the graphics state that simple marks use. Everything else must have its first value.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    /// To pixels.
    pub ctm: Matrix,
    /// `None` for anything but gray and RGB.
    pub fill: Option<[f32; 3]>,
    pub line: Option<[f32; 3]>,
    /// The components of their colour spaces.
    pub fill_space: usize,
    pub line_space: usize,
    pub stroke: Stroke,
    pub dash: Option<Dash>,
    pub text: Text,
    /// Clips made since the content began to be drawn here.
    pub clips: usize,
    /// The only clip so far, if it is a rectangle: its left, top, right and bottom edge, in pixels.
    pub frame: Option<[f64; 4]>,
}

impl State {
    /// One that nothing is wrong with.
    pub fn plain() -> Self {
        Self {
            ctm: Matrix::IDENTITY,
            fill: Some([0.0; 3]),
            line: Some([0.0; 3]),
            fill_space: 1,
            line_space: 1,
            stroke: Stroke { width: 1.0, cap: Cap::Butt, join: Join::Miter, miter: 10.0 },
            dash: None,
            text: Text { font: Some(0), size: 1.0, spacing: 0.0, word: 0.0, scale: 1.0, leading: 0.0, rise: 0.0 },
            clips: 0,
            frame: None,
        }
    }

    /// Takes the parts named by `which` from another state.
    fn take(&mut self, from: &Self, which: u32) {
        macro_rules! parts {
            ($($bit:ident $($field:ident).+),* $(,)?) => {
                $(if which & bits::$bit != 0 { self.$($field).+ = from.$($field).+.clone(); })*
            };
        }
        parts!(
            CTM ctm, FILL fill, FILL_SPACE fill_space, LINE line, LINE_SPACE line_space, WIDTH stroke.width, CAP stroke.cap,
            JOIN stroke.join, MITER stroke.miter, DASH dash, SPACING text.spacing, WORD text.word, SCALE text.scale,
            LEADING text.leading, RISE text.rise, CLIPS clips,
            FRAME frame,
        );
        if which & bits::FONT != 0 {
            (self.text.font, self.text.size) = (from.text.font, from.text.size);
        }
    }

    /// Whether another state has the same in the parts named by `which`.
    fn agrees(&self, other: &Self, which: u32) -> bool {
        let mut same = self.clone();
        same.take(other, which);
        same == *self
    }
}

/// The reader that draws everything else.
pub trait Host {
    /// Reads some content, which ends behind an operator. `None` when all must end.
    fn interpret(&mut self, content: &[u8]) -> Option<()>;
    /// The state after what was read so far, or `None` if it has parts that a [`State`] has not.
    fn state(&mut self) -> Option<State>;
    /// A font by its name, if it has outlines.
    fn font(&mut self, name: &[u8]) -> Option<Font>;
    /// Paints finished pixels, premultiplied, as large as the page.
    fn picture(&mut self, pixels: Vec<Rgba>) -> Option<()>;
    /// How much of each of `w` x `h` pixels a very long path covers. Every part begins a subpath.
    fn cover(&mut self, path: &[Vec<Segment>], m: &Matrix, rule: Rule, w: usize, h: usize) -> Option<Vec<f32>>;
}

/// A simple part must be this long, in bytes. Smaller ones are not worth a picture.
const WORTH: usize = 1 << 16;
/// Bytes in a piece, at most and at least.
const PIECE: Range<usize> = 1 << 17..1 << 20;
/// Pictures a page can get this way.
const MOST: usize = 16;

/// A part being drawn.
struct Run {
    /// The state it began in, which is also the host's.
    first: State,
    state: State,
    outer: Vec<State>,
    canvas: Layer,
    /// The last shapes of one colour, which may go on.
    shapes: Union,
    colour: [f32; 3],
    /// A long path that has not ended yet.
    open: Vec<Vec<Segment>>,
    chain: Chain,
    /// Where that path or chain of clips began.
    mark: Option<Begun>,
}

/// The host gets all of it again if it cannot be drawn.
struct Begun {
    mark: Mark,
    /// Its bytes so far, but for those that are still in the buffer from the mark on.
    before: Vec<(Vec<u8>, Range<usize>)>,
}

impl From<Mark> for Begun {
    fn from(mark: Mark) -> Self {
        Self { mark, before: Vec::new() }
    }
}

pub struct Content<'h, H> {
    host: &'h mut H,
    w: usize,
    h: usize,
    /// What is still needed of the content, up to `filled`. The rest is room.
    buffer: Vec<u8>,
    filled: usize,
    /// Everything before this has been read by the host, or drawn.
    at: usize,
    /// Everything before this cannot be drawn here.
    from: usize,
    run: Option<Run>,
    fonts: Vec<Arc<Font>>,
    names: Vec<Vec<u8>>,
    pictures: usize,
    /// The rest is for the host, in one part.
    surrendered: bool,
}

impl<'h, H: Host> Content<'h, H> {
    pub fn new(host: &'h mut H, w: usize, h: usize) -> Self {
        Self {
            host,
            w,
            h,
            buffer: Vec::new(),
            filled: 0,
            at: 0,
            from: 0,
            run: None,
            fonts: Vec::new(),
            names: Vec::new(),
            pictures: 0,
            surrendered: false,
        }
    }

    /// What is before this is no longer needed.
    fn keep(&self) -> usize {
        self.run.as_ref().and_then(|r| r.mark.as_ref()).map_or(self.at, |b| b.mark.at.min(self.at))
    }

    /// What is needed moves from `keep` to `to`.
    fn moved(&mut self, keep: usize, to: usize) {
        self.filled = self.filled - keep + to;
        self.at = self.at - keep + to;
        self.from = self.from.saturating_sub(keep) + to;
        if let Some(Begun { mark, .. }) = self.run.as_mut().and_then(|r| r.mark.as_mut()) {
            mark.at = mark.at - keep + to;
        }
    }

    /// Takes over the next bytes, which are behind some room, and gives back memory. What is still needed of those
    /// before goes into the room, if it is not too long.
    pub fn take(&mut self, mut bytes: Vec<u8>, room: usize) -> Vec<u8> {
        let mut keep = self.keep();
        let long = self.filled - keep > room;
        if long {
            keep = self.at;
        }
        let Some(to) = room.checked_sub(self.filled - keep) else {
            self.push(&bytes[room..]);
            return bytes;
        };
        bytes[to..room].copy_from_slice(&self.buffer[keep..self.filled]);
        let mut old = std::mem::replace(&mut self.buffer, bytes);
        if long && let Some(Begun { mark, before }) = self.run.as_mut().and_then(|r| r.mark.as_mut()) {
            before.push((std::mem::take(&mut old), mark.at..keep));
            mark.at = keep;
        }
        self.moved(keep, to);
        self.filled = self.buffer.len();
        old
    }

    /// Puts together again what the host is to read from a mark on, and says how far that moved it.
    fn gather(&mut self, before: Vec<(Vec<u8>, Range<usize>)>, from: usize) -> usize {
        let mut all: Vec<u8> = Vec::new();
        before.into_iter().for_each(|(bytes, part)| all.extend_from_slice(&bytes[part]));
        let moved = all.len();
        all.extend_from_slice(&self.buffer[from..self.filled]);
        self.filled = all.len();
        self.buffer = all;
        moved
    }

    /// Room for the next `len` bytes, to be filled before [`Content::read`].
    pub fn room(&mut self, len: usize) -> &mut [u8] {
        let keep = self.keep();
        if keep > 0 {
            self.buffer.copy_within(keep..self.filled, 0);
            self.moved(keep, 0);
        }
        let from = self.filled;
        self.filled += len;
        if self.buffer.len() < self.filled {
            // Fresh memory is empty already, and those who fill it get it from the system on their threads.
            let mut larger = vec![0; self.filled];
            larger[..from].copy_from_slice(&self.buffer[..from]);
            self.buffer = larger;
        }
        &mut self.buffer[from..self.filled]
    }

    /// Adds some content.
    pub fn push(&mut self, content: &[u8]) {
        self.room(content.len()).copy_from_slice(content);
    }

    /// Reads what has been added. With `last`, that is the end.
    pub fn read(&mut self, last: bool) -> Option<()> {
        if last {
            // The last word is whole too.
            self.push(b"\n");
        }
        loop {
            // There may be gigabytes of nothing.
            if self.end() <= self.at {
                self.at = self.filled;
            }
            if self.surrendered {
                return if last { self.host.interpret(&self.buffer[self.at..self.filled]) } else { Some(()) };
            }
            let more = if self.run.is_some() { self.go_on(last)? } else { self.begin(last)? };
            if !more {
                return Some(());
            }
        }
    }

    /// Behind the last byte that is not blank.
    fn end(&self) -> usize {
        self.buffer[..self.filled].iter().rposition(|c| !lex::is_space(*c)).map_or(0, |i| i + 1)
    }

    /// Looks for a simple part. `false` when there is nothing left to do for now.
    fn begin(&mut self, last: bool) -> Option<bool> {
        self.from = self.from.max(self.at);
        let plain = State::plain();
        let start = loop {
            let end = (self.from + WORTH).min(self.filled);
            let (dry, missing) = self.try_piece(self.from..end, &plain);
            if let Some(name) = missing {
                self.load(&name);
                continue;
            }
            match dry {
                End::There(_) if end - self.from == WORTH => break Some(self.from),
                // The end came first. What is before the last operator can be read.
                End::There(at) => {
                    self.from = at.min(self.filled);
                    break None;
                }
                End::Past(..) => break None,
                End::Unfit(clean, after) | End::Out(clean, after) => {
                    // The word is not all there, or cannot be read.
                    if after == clean {
                        break None;
                    }
                    let word = self.buffer[self.from..after].trim_ascii_end();
                    if word.ends_with(b"BI") {
                        self.surrendered = true;
                        return Some(true);
                    }
                    self.from = after;
                }
            }
        };
        let end = if last && start.is_none() { self.filled } else { self.from };
        self.host.interpret(&self.buffer[self.at..end])?;
        self.at = end;
        if start.is_none() {
            return Some(false);
        }
        let Some(state) = self.host.state() else {
            // Behind the next operator it may be another one.
            let (dry, _) = self.try_piece(self.from..self.from + 1, &plain);
            match dry {
                End::There(at) | End::Unfit(_, at) | End::Out(_, at) if at > self.from => self.from = at,
                _ => self.surrendered = true,
            }
            return Some(true);
        };
        self.run = Some(Run {
            first: state.clone(),
            state,
            outer: Vec::new(),
            canvas: Layer::new(self.w, self.h),
            shapes: Union::new(self.w, self.h),
            colour: [0.0; 3],
            open: Vec::new(),
            chain: Chain::new(self.w, self.h),
            mark: None,
        });
        Some(true)
    }

    fn try_piece(&self, part: Range<usize>, state: &State) -> (End, Option<Vec<u8>>) {
        let mut missing = None;
        let task = Task {
            data: &self.buffer[..self.filled],
            part,
            inside: false,
            state,
            outer: &[],
            certain: true,
            fonts: &self.fonts,
            names: &self.names,
            w: 0,
            h: 0,
            dry: true,
        };
        (draw(&task, &mut missing).end, missing)
    }

    fn load(&mut self, name: &[u8]) {
        // One without glyphs makes sure that text in it does not count as simple.
        let font = self.host.font(name).unwrap_or(Font { glyphs: Vec::new() });
        self.fonts.push(Arc::new(font));
        self.names.push(name.to_vec());
    }

    /// Draws all that is there. `false` when there is nothing left to do for now.
    fn go_on(&mut self, last: bool) -> Option<bool> {
        let mut run = self.run.take()?;
        let Some(starts) = self.starts(&run, last) else {
            self.run = Some(run);
            return Some(false);
        };
        let Drawn { pieces, at, state, outer, unfit } = self.draw_all(&run, &starts);
        run.gather(pieces, self.w, self.h, self.host)?;
        (run.state, run.outer, self.at) = (state, outer, at);
        let mut after = match unfit {
            Some(after) => after,
            None if last => {
                if run.open.is_empty() {
                    // The end of the content takes back the clips too.
                    run.end_chain(self.w, self.h);
                }
                at
            }
            None => {
                self.run = Some(run);
                return Some(false);
            }
        };
        let Run { first, mut state, mut outer, mark, .. } = run;
        if let Some(Begun { mark, before }) = mark {
            (self.at, state, outer) = (mark.at, mark.state, mark.outer);
            if !before.is_empty() {
                after = after - mark.at + self.gather(before, mark.at);
                self.at = 0;
            }
        }
        self.pictures += 1;
        // Only the host knows where an inline image's binary samples end.
        self.surrendered = self.pictures >= MOST || self.buffer[self.at..after].trim_ascii_end().ends_with(b"BI");
        self.from = if self.surrendered { self.at } else { after };
        run.canvas.paint(&mut run.shapes, run.colour);
        if !run.canvas.is_empty() {
            self.host.picture(run.canvas.pixels(self.w, self.h))?;
        }
        self.host.interpret(back(&first, &outer, &state, &self.names).as_bytes())?;
        Some(true)
    }

    /// Where the pieces begin, and whether that is inside of a path; then where the last one ends.
    fn starts(&self, run: &Run, last: bool) -> Option<Vec<(usize, bool)>> {
        let data = &self.buffer[..self.filled];
        let mut starts = vec![(self.at, !run.open.is_empty())];
        let at = self.at;
        let piece = ((self.filled - at) / (4 * par::threads())).clamp(PIECE.start, PIECE.end);
        let count = (self.filled - at).div_ceil(piece);
        let guesses = par::map(count.saturating_sub(1), |i| next_start(data, at + (i + 1) * piece));
        for start in guesses.into_iter().flatten() {
            if start.0 > starts[starts.len() - 1].0 && start.0 < self.filled {
                starts.push(start);
            }
        }
        if last {
            starts.push((self.filled, false));
            return Some(starts);
        }
        let from = starts[starts.len() - 1].0;
        let mut end = None;
        for back in [1 << 12, 1 << 16, 1 << 18] {
            end = last_start(data, self.end().saturating_sub(back).max(from)).filter(|n| n.0 > from).or(end);
            if end.is_some_and(|n| !n.1) {
                break;
            }
        }
        starts.extend(end);
        (starts.len() > 1).then_some(starts)
    }

    fn draw_all(&mut self, run: &Run, starts: &[(usize, bool)]) -> Drawn {
        let clipped = par::map(starts.len() - 1, |i| clipped(&self.buffer[self.at..starts[i].0]));
        let slots = starts.windows(2).zip(clipped).map(|(s, clipped)| Slot { part: s[0].0..s[1].0, inside: s[0].1, clipped, stage: Stage::Waiting });
        let mut plan = Plan {
            slots: slots.collect(),
            sure: 0,
            now: Now { state: run.state.clone(), outer: Arc::new(run.outer.clone()), open: !run.open.is_empty() },
            unfit: None,
            missing: Vec::new(),
        };
        while !plan.is_done() {
            // Only this thread can ask for fonts.
            for name in std::mem::take(&mut plan.missing) {
                if !self.names.contains(&name) {
                    self.load(&name);
                }
            }
            let (data, fonts, names, w, h) = (&self.buffer[..self.filled], &self.fonts, &self.names, self.w, self.h);
            let count = plan.slots.len();
            let shared = (Mutex::new(plan), Condvar::new());
            par::on_threads(count, || {
                let Ok(mut plan) = shared.0.lock() else { return };
                while !plan.is_done() && plan.missing.is_empty() {
                    let Some((i, part, guess, certain)) = plan.next() else {
                        // Whatever is being drawn now may still have to be drawn again.
                        match shared.1.wait(plan) {
                            Ok(next) => plan = next,
                            Err(_) => return,
                        }
                        continue;
                    };
                    drop(plan);
                    let task = Task { data, part, inside: guess.open, state: &guess.state, outer: &guess.outer, certain, fonts, names, w, h, dry: false };
                    let mut missing = None;
                    let piece = draw(&task, &mut missing);
                    match shared.0.lock() {
                        Ok(next) => plan = next,
                        Err(_) => return,
                    }
                    plan.take(i, piece, guess, certain, missing);
                    shared.1.notify_all();
                }
                shared.1.notify_all();
            });
            plan = shared.0.into_inner().unwrap_or_else(PoisonError::into_inner);
        }
        let at = plan.slots.iter().rfind(|s| !matches!(s.stage, Stage::Gone)).map_or(self.at, |s| s.part.end);
        let pieces = plan.slots.into_iter().filter_map(|s| if let Stage::Drawn { piece, .. } = s.stage { Some(*piece) } else { None });
        Drawn { pieces: pieces.collect(), at, state: plan.now.state, outer: Arc::unwrap_or_clone(plan.now.outer), unfit: plan.unfit }
    }
}

/// All that a piece inherits.
#[derive(Clone)]
struct Now {
    state: State,
    outer: Arc<Vec<State>>,
    /// Inside of a long path.
    open: bool,
}

enum Stage {
    Waiting,
    Drawing,
    Drawn { piece: Box<Piece>, guess: Now, certain: bool },
    /// Its content belongs to the piece before it.
    Gone,
}

struct Slot {
    part: Range<usize>,
    inside: bool,
    /// Whether there seems to be a clip, if that can be seen.
    clipped: Option<bool>,
    stage: Stage,
}

/// Who draws what. Pieces are drawn in order, each with the best guess at that moment.
struct Plan {
    slots: Vec<Slot>,
    /// All pieces before this one fit together, and leave `now`.
    sure: usize,
    now: Now,
    /// Behind what stopped them.
    unfit: Option<usize>,
    /// Fonts that must be there first.
    missing: Vec<Vec<u8>>,
}

impl Plan {
    fn is_done(&self) -> bool {
        self.sure >= self.slots.len()
    }

    /// The next piece to draw, how it begins, and whether that is certain.
    fn next(&mut self) -> Option<(usize, Range<usize>, Now, bool)> {
        let mut now = self.now.clone();
        let mut known = true;
        for (i, slot) in self.slots.iter_mut().enumerate().skip(self.sure) {
            match &slot.stage {
                Stage::Waiting => {
                    if i > self.sure {
                        now.open = slot.inside;
                    }
                    if let Some(clipped) = slot.clipped.filter(|c| !known && *c != (now.state.clips > 0)) {
                        now.state.clips = usize::from(clipped);
                    }
                    slot.stage = Stage::Drawing;
                    return Some((i, slot.part.clone(), now, i == self.sure));
                }
                Stage::Drawn { piece, guess, .. } => now = piece.after(&now, guess),
                Stage::Drawing => known = false,
                Stage::Gone => {}
            }
        }
        None
    }

    fn take(&mut self, i: usize, piece: Piece, guess: Now, certain: bool, missing: Option<Vec<u8>>) {
        let Some(slot) = self.slots.get_mut(i).filter(|s| matches!(s.stage, Stage::Drawing)) else { return };
        slot.stage = if missing.is_some() { Stage::Waiting } else { Stage::Drawn { piece: Box::new(piece), guess, certain } };
        self.missing.extend(missing);
        self.settle();
    }

    /// Goes through what is drawn, from the first piece that is not certain up to one that is not there yet.
    fn settle(&mut self) {
        let mut now = self.now.clone();
        let mut i = self.sure;
        while let Some(slot) = self.slots.get_mut(i) {
            let (piece, guess, certain) = match &mut slot.stage {
                Stage::Drawn { piece, guess, certain } => {
                    piece.recolour(&now, guess);
                    (&*piece, &*guess, *certain)
                }
                Stage::Gone => {
                    self.sure += usize::from(self.sure == i);
                    i += 1;
                    continue;
                }
                _ => return,
            };
            let first = self.sure == i;
            let right = piece.fits(&now, guess);
            let after = piece.after(&now, guess);
            let start = slot.part.start;
            // What must be drawn again, and how far.
            let mut again = (!right).then_some(slot.part.end);
            match piece.end {
                _ if !right => {}
                End::There(_) if first && now.open && matches!(piece.head, Some(Head::Other)) => {
                    // The path was not to be stroked, so the host gets it.
                    self.stop(i, start);
                    return;
                }
                End::There(_) => {}
                End::Past(clean) => {
                    let next = self.slots.iter_mut().skip(i + 1).find(|s| !matches!(s.stage, Stage::Gone));
                    again = Some(match next {
                        Some(next) => {
                            next.stage = Stage::Gone;
                            next.part.end
                        }
                        None => clean,
                    });
                }
                End::Unfit(..) if !certain => again = Some(slot.part.end),
                End::Unfit(clean, after) if first => {
                    // Once more, up to there.
                    self.stop(i + 1, after);
                    again = Some(clean);
                }
                End::Out(clean, after) if first => {
                    self.slots[i].part.end = clean;
                    self.stop(i + 1, after);
                }
                End::Unfit(..) | End::Out(..) => return,
            }
            if let Some(end) = again {
                if end <= start {
                    self.slots.truncate(i);
                    return;
                }
                self.slots[i].part.end = end;
                self.slots[i].stage = Stage::Waiting;
            } else if first {
                self.sure += 1;
                self.now = after.clone();
            }
            now = after;
            i += 1;
        }
    }

    fn stop(&mut self, count: usize, after: usize) {
        self.slots.truncate(count);
        self.unfit = Some(after);
    }
}

/// Pieces that all fit together.
struct Drawn {
    pieces: Vec<Piece>,
    at: usize,
    state: State,
    outer: Vec<State>,
    /// Behind what stopped them.
    unfit: Option<usize>,
}

impl Piece {
    /// Whether nothing it used turned out to be different from what was guessed.
    fn fits(&self, now: &Now, guess: &Now) -> bool {
        // Of the clips it only matters whether there are any, until it takes some back.
        let clips = self.used & bits::CLIPS == 0 || (guess.state.clips > 0) == (now.state.clips > 0);
        let outer = self.used & bits::STACK == 0 || guess.outer == now.outer && guess.state.clips == now.state.clips;
        clips && outer && guess.open == now.open && guess.state.agrees(&now.state, self.used & !bits::CLIPS)
    }

    /// Shapes in the first colour alone do not have to be drawn again if only that was guessed wrong.
    fn recolour(&mut self, now: &Now, guess: &mut Now) {
        if let [Event::Shapes(_, colour)] = &mut self.events[..]
            && self.used & bits::LINE == 0
            && self.set & bits::FILL == 0
            && guess.state.fill == Some(*colour)
            && let Some(right) = now.state.fill
        {
            *colour = right;
            guess.state.fill = now.state.fill;
        }
    }

    /// What it leaves behind if it begins like `now`, drawn with a guess that fits.
    fn after(&self, now: &Now, guess: &Now) -> Now {
        let own = |s: &State, set: u32| {
            let mut out = now.state.clone();
            out.take(s, set);
            if set & bits::CLIPS != 0 && self.popped == 0 {
                out.clips = (now.state.clips + s.clips).saturating_sub(guess.state.clips);
            }
            out
        };
        let outer = if self.popped == 0 && self.pushed.is_empty() {
            Arc::clone(&now.outer)
        } else {
            let kept = now.outer[..now.outer.len().saturating_sub(self.popped)].iter().cloned();
            Arc::new(kept.chain(self.pushed.iter().map(|(s, set)| own(s, *set))).collect())
        };
        let open = self.tail.is_some() || matches!(self.head, Some(Head::Open(_)));
        Now { state: own(&self.state, self.set), outer, open }
    }
}

enum Paint {
    Shapes(Vec<Shape>, [f32; 3]),
    /// With what covers the page below it.
    Layer(Tile, Rgba),
    Pixels(Arc<Vec<Rgba>>),
}

/// Sorts what is painted by tiles.
struct Sorter {
    /// What the pieces leave for each.
    columns: Vec<Vec<Paint>>,
    shapes: Vec<Union>,
    colour: [f32; 3],
}

impl Sorter {
    fn shapes(&mut self, union: Union, colour: [f32; 3]) {
        if colour != self.colour {
            self.close();
            self.colour = colour;
        }
        self.shapes.push(union);
    }

    /// A picture as large as the page.
    fn pixels(&mut self, pixels: Vec<Rgba>) {
        let pixels = Arc::new(pixels);
        self.columns.iter_mut().for_each(|column| column.push(Paint::Pixels(Arc::clone(&pixels))));
    }

    fn close(&mut self) {
        let mut of: Vec<Vec<Shape>> = self.columns.iter().map(|_| Vec::new()).collect();
        for union in self.shapes.drain(..) {
            of.iter_mut().zip(union.into_tiles()).filter(|(_, s)| !s.is_empty()).for_each(|(of, shape)| of.push(shape));
        }
        for (column, shapes) in self.columns.iter_mut().zip(of).filter(|(_, s)| !s.is_empty()) {
            column.push(Paint::Shapes(shapes, self.colour));
        }
    }
}

impl Run {
    fn end_chain(&mut self, w: usize, h: usize) {
        if let Some(pixels) = self.chain(w, h) {
            self.canvas.paint(&mut self.shapes, self.colour);
            for (i, tile) in self.canvas.tiles.iter_mut().enumerate() {
                tile.lay_page(&pixels, w, i, self.canvas.base);
            }
        }
    }

    /// The picture of the chain of clips, which ends here.
    fn chain(&mut self, w: usize, h: usize) -> Option<Vec<Rgba>> {
        self.mark = None;
        std::mem::replace(&mut self.chain, Chain::new(w, h)).finish()
    }

    /// Paints what is in the pieces.
    fn gather(&mut self, pieces: Vec<Piece>, w: usize, h: usize, host: &mut impl Host) -> Option<()> {
        let mut sorter = Sorter {
            columns: self.canvas.tiles.iter().map(|_| Vec::new()).collect(),
            shapes: vec![std::mem::replace(&mut self.shapes, Union::new(w, h))],
            colour: self.colour,
        };
        let mut base = self.canvas.base;
        for piece in pieces {
            match piece.head {
                Some(Head::Open(path)) => self.open.push(path),
                Some(Head::Painted(path, How { ctm, colour, kind })) => {
                    self.open.push(path);
                    let path = std::mem::take(&mut self.open);
                    self.mark = None;
                    match kind {
                        Kind::Stroke(stroke) => {
                            let lines = par::map(path.len(), |i| {
                                let mut lines = Union::new(w, h);
                                hairlines(&mut lines, &ctm, &stroke, &path[i]);
                                lines
                            });
                            lines.into_iter().for_each(|lines| sorter.shapes(lines, colour));
                        }
                        Kind::Fill(rule) => {
                            let shares = host.cover(&path, &ctm, rule, w, h)?;
                            sorter.close();
                            let pixels = shares.into_iter().map(|a| [colour[0] * a, colour[1] * a, colour[2] * a, a]).collect();
                            sorter.pixels(pixels);
                        }
                    }
                }
                _ => {}
            }
            for event in piece.events {
                match event {
                    Event::Shapes(union, colour) => sorter.shapes(union, colour),
                    Event::Layer(layer) => {
                        sorter.close();
                        let own = layer.base;
                        if own != [0.0; 4] {
                            base = own;
                        }
                        for (column, tile) in sorter.columns.iter_mut().zip(layer.tiles) {
                            if own != [0.0; 4] || !tile.is_empty() {
                                column.push(Paint::Layer(tile, own));
                            }
                        }
                    }
                    Event::Clip(shape) => self.chain.push(Step::Clip(shape)),
                    Event::Flood(colour) => self.chain.push(Step::Paint(colour)),
                    Event::EndOfChain => {
                        if let Some(pixels) = self.chain(w, h) {
                            sorter.close();
                            sorter.pixels(pixels);
                        }
                    }
                }
            }
            if let Some((path, mark)) = piece.tail {
                self.open.push(path);
                self.mark = Some(mark.into());
            }
            if let Some(mark) = piece.chain {
                self.mark = Some(mark.into());
            }
        }
        // The last shapes stay open for more.
        (self.shapes, self.colour) = (Union::of(sorter.shapes, w, h), sorter.colour);
        let before = std::mem::replace(&mut self.canvas.base, base);
        let mut all: Vec<_> = self.canvas.tiles.iter_mut().zip(sorter.columns).enumerate().collect();
        par::chunks_mut(&mut all, 4, || (), |(), _, some| {
            for (i, (tile, column)) in some {
                let mut base = before;
                for paint in column.drain(..) {
                    match paint {
                        Paint::Shapes(shapes, colour) => {
                            let mut one = Shape::default();
                            shapes.into_iter().for_each(|s| one.absorb(s));
                            tile.paint(&one, colour, base);
                        }
                        Paint::Layer(top, own) => {
                            if own != [0.0; 4] {
                                **tile = Tile::default();
                                base = own;
                            }
                            tile.lay(top, base);
                        }
                        Paint::Pixels(pixels) => tile.lay_page(&pixels, w, *i, base),
                    }
                }
            }
        });
        Some(())
    }
}

/// Whether the last operators before some place made a clip, or went back to a state from before one.
fn clipped(before: &[u8]) -> Option<bool> {
    let near = &before[before.len().saturating_sub(1 << 12)..];
    near.rsplit(|c| lex::is_space(*c)).find_map(|word| match word {
        b"W" | b"W*" => Some(true),
        b"Q" => Some(false),
        _ => None,
    })
}

/// Operators that lead from one state to another, through those below it.
fn back(first: &State, outer: &[State], state: &State, names: &[Vec<u8>]) -> String {
    let mut out = String::new();
    let mut from = first;
    for (i, to) in outer.iter().chain([state]).enumerate() {
        if i > 0 {
            out.push_str(" q");
        }
        change(from, to, names, &mut out);
        from = to;
    }
    out.push('\n');
    out
}

fn change(from: &State, to: &State, names: &[Vec<u8>], out: &mut String) {
    // As many places as single precision can hold, never an exponent.
    let mut write = |numbers: &[f64], operator: &str| {
        for v in numbers {
            let places = if *v == 0.0 { 0 } else { (9 - v.abs().log10().floor() as i32).clamp(0, 40) as usize };
            let _ = write!(out, " {v:.places$}");
        }
        let _ = write!(out, " {operator}");
    };
    if from.ctm != to.ctm
        && let Some(inverse) = from.ctm.invert()
    {
        let m = to.ctm.then(&inverse);
        write(&[m.a, m.b, m.c, m.d, m.e, m.f], "cm");
    }
    if from.frame != to.frame
        && let (Some([x0, y0, x1, y1]), Some(inverse)) = (to.frame, to.ctm.invert())
    {
        for ((x, y), operator) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].into_iter().zip(["m", "l", "l", "l h W n"]) {
            let (x, y) = inverse.apply(x, y);
            write(&[x, y], operator);
        }
    }
    let mut paint = |old: (Option<[f32; 3]>, usize), new: (Option<[f32; 3]>, usize), gray: &str, rgb: &str| {
        if old != new
            && let Some(c) = new.0
        {
            let c = c.map(f64::from);
            if new.1 == 1 { write(&c[..1], gray) } else { write(&c, rgb) }
        }
    };
    paint((from.fill, from.fill_space), (to.fill, to.fill_space), "g", "rg");
    paint((from.line, from.line_space), (to.line, to.line_space), "G", "RG");
    let (a, b) = (&from.stroke, &to.stroke);
    let (s, t) = (&from.text, &to.text);
    for (old, new, operator) in [
        (a.width, b.width, "w"),
        (f64::from(a.cap as u8), f64::from(b.cap as u8), "J"),
        (f64::from(a.join as u8), f64::from(b.join as u8), "j"),
        (a.miter, b.miter, "M"),
        (s.spacing, t.spacing, "Tc"),
        (s.word, t.word, "Tw"),
        (s.scale * 100.0, t.scale * 100.0, "Tz"),
        (s.leading, t.leading, "TL"),
        (s.rise, t.rise, "Ts"),
    ] {
        if old != new {
            write(&[new], operator);
        }
    }
    if from.dash != to.dash {
        let (lengths, phase) = to.dash.as_ref().map_or((&[][..], 0.0), Dash::written);
        write(&[], "[");
        write(lengths, "]");
        write(&[phase], "d");
    }
    if (s.font, s.size) != (t.font, t.size)
        && let Some(name) = t.font.and_then(|i| names.get(i))
    {
        write(&[], &format!("/{}", String::from_utf8_lossy(name)));
        write(&[t.size], "Tf");
    }
}
