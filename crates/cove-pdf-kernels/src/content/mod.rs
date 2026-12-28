//! Very long page contents made of nothing but simple marks: small paths, thin lines, tiny letters and chains of
//! clips.
//!
//! The content is read in many pieces at once. Where a piece begins and what state it begins in are guesses, checked
//! against what the piece before it turned out to leave; those guessed wrong are drawn again. Anything that is not
//! simple is left to the [`Host`], which reads the content in the usual way: it gets everything in front of a long
//! enough simple part, then the finished pixels of that part, then the state behind it.
//!
//! A path or a chain of clips that is still open is remembered from its mark on: the host gets all of it again if
//! it cannot be drawn. Only the host knows where the binary samples of an inline image end, so from there on the
//! rest is for the host.
//!
//! Only the calling thread can ask the host for fonts, so pieces that miss one wait for it. A font without glyphs
//! makes sure that text in it does not count as simple.
//!
//! A simple part shorter than `WORTH` is not worth a picture, and a page gets `MOST` of them at most. Fresh
//! memory is empty already, and the threads that fill it are the ones that get it from the system.

mod lex;
mod marks;
mod piece;
mod plan;
mod run;
mod state;

use crate::blend::Rgba;
use crate::geom::Matrix;
use crate::par;
use crate::vector::clip::{Chain, Step};
use crate::vector::dash::Dash;
use crate::vector::path::{Cap, Join, Line, Point, Rule, Segment, Stroke};
use marks::{Layer, Shape, Tile, Tracks, Union};
use piece::{
    End, Event, Head, How, Kind, Mark, Piece, Task, draw, hairlines, last_start, next_start,
};
use plan::{Drawn, Now, Plan, Release, Slot, Stage};
use run::{Begun, Run};
pub use state::State;
use state::{back, clipped};
use std::ops::Range;
use std::sync::{Arc, Condvar, Mutex, PoisonError};

/// What a character code of one byte shows, for a size of 1.
///
/// - `middle`: Its centre of mass.
#[derive(Clone, Debug)]
pub struct Glyph {
    pub advance: f64,
    pub area: f32,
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
            let middle = if area == 0.0 {
                (0.0, 0.0)
            } else {
                (x / area, y / area)
            };
            Glyph {
                advance,
                area: area.abs() as f32,
                middle,
                lines,
            }
        };
        Self {
            glyphs: shapes.map(|shape| shape.map(glyph)).collect(),
        }
    }
}

/// - `font`: Its number among the fonts asked for.
/// - `scale`: 1 is the normal width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Text {
    pub font: Option<usize>,
    pub size: f64,
    pub spacing: f64,
    pub word: f64,
    pub scale: f64,
    pub leading: f64,
    pub rise: f64,
}

/// The reader that draws everything else.
///
/// - `interpret`: Reads some content, which ends behind an operator. `None` when all must end.
/// - `state`: The state after what was read so far, or `None` if it has parts that a [`State`] has not.
/// - `font`: A font by its name, if it has outlines.
/// - `picture`: Paints finished pixels, premultiplied, as large as the page.
/// - `cover`: How much of each of `w` x `h` pixels a very long path covers. Every part begins a subpath.
pub trait Host {
    fn interpret(&mut self, content: &[u8]) -> Option<()>;
    fn state(&mut self) -> Option<State>;
    fn font(&mut self, name: &[u8]) -> Option<Font>;
    fn picture(&mut self, pixels: Vec<Rgba>) -> Option<()>;
    fn cover(
        &mut self,
        path: &[Vec<Segment>],
        m: &Matrix,
        rule: Rule,
        w: usize,
        h: usize,
    ) -> Option<Vec<f32>>;
}

const WORTH: usize = 1 << 16;

const PIECE: Range<usize> = 1 << 17..1 << 20;

const MOST: usize = 16;

/// - `buffer`: What is still needed of the content, up to `filled`. The rest is room.
/// - `at`: Everything before this has been read by the host, or drawn.
/// - `from`: Everything before this cannot be drawn here.
/// - `surrendered`: The rest is for the host, in one part.
pub struct Content<'h, H> {
    host: &'h mut H,
    w: usize,
    h: usize,
    buffer: Vec<u8>,
    filled: usize,
    at: usize,
    from: usize,
    run: Option<Run>,
    fonts: Vec<Arc<Font>>,
    names: Vec<Vec<u8>>,
    pictures: usize,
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

    fn keep(&self) -> usize {
        self.run
            .as_ref()
            .and_then(|r| r.mark.as_ref())
            .map_or(self.at, |b| b.mark.at.min(self.at))
    }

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
        if long
            && let Some(Begun { mark, before }) = self.run.as_mut().and_then(|r| r.mark.as_mut())
        {
            before.push((std::mem::take(&mut old), mark.at..keep));
            mark.at = keep;
        }
        self.moved(keep, to);
        self.filled = self.buffer.len();
        old
    }

    fn gather(&mut self, before: Vec<(Vec<u8>, Range<usize>)>, from: usize) -> usize {
        let mut all: Vec<u8> = Vec::new();
        before
            .into_iter()
            .for_each(|(bytes, part)| all.extend_from_slice(&bytes[part]));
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
            self.push(b"\n");
        }
        loop {
            if self.end() <= self.at {
                self.at = self.filled;
            }
            if self.surrendered {
                return if last {
                    self.host.interpret(&self.buffer[self.at..self.filled])
                } else {
                    Some(())
                };
            }
            let more = if self.run.is_some() {
                self.go_on(last)?
            } else {
                self.begin(last)?
            };
            if !more {
                return Some(());
            }
        }
    }

    fn end(&self) -> usize {
        self.buffer[..self.filled]
            .iter()
            .rposition(|c| !lex::is_space(*c))
            .map_or(0, |i| i + 1)
    }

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
                End::There(at) => {
                    self.from = at.min(self.filled);
                    break None;
                }
                End::Past(..) => break None,
                End::Unfit(clean, after) | End::Out(clean, after) => {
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
        let end = if last && start.is_none() {
            self.filled
        } else {
            self.from
        };
        self.host.interpret(&self.buffer[self.at..end])?;
        self.at = end;
        if start.is_none() {
            return Some(false);
        }
        let Some(state) = self.host.state() else {
            let (dry, _) = self.try_piece(self.from..self.from + 1, &plain);
            match dry {
                End::There(at) | End::Unfit(_, at) | End::Out(_, at) if at > self.from => {
                    self.from = at
                }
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
        let font = self.host.font(name).unwrap_or(Font { glyphs: Vec::new() });
        self.fonts.push(Arc::new(font));
        self.names.push(name.to_vec());
    }

    fn go_on(&mut self, last: bool) -> Option<bool> {
        let mut run = self.run.take()?;
        let Some(starts) = self.starts(&run, last) else {
            self.run = Some(run);
            return Some(false);
        };
        let Drawn {
            pieces,
            at,
            state,
            outer,
            unfit,
        } = self.draw_all(&run, &starts);
        run.gather(pieces, self.w, self.h, self.host)?;
        (run.state, run.outer, self.at) = (state, outer, at);
        let mut after = match unfit {
            Some(after) => after,
            None if last => {
                if run.open.is_empty() {
                    run.end_chain(self.w, self.h);
                }
                at
            }
            None => {
                self.run = Some(run);
                return Some(false);
            }
        };
        let Run {
            first,
            mut state,
            mut outer,
            mark,
            ..
        } = run;
        if let Some(Begun { mark, before }) = mark {
            (self.at, state, outer) = (mark.at, mark.state, mark.outer);
            if !before.is_empty() {
                after = after - mark.at + self.gather(before, mark.at);
                self.at = 0;
            }
        }
        self.pictures += 1;
        self.surrendered = self.pictures >= MOST
            || self.buffer[self.at..after]
                .trim_ascii_end()
                .ends_with(b"BI");
        self.from = if self.surrendered { self.at } else { after };
        run.canvas.paint(&mut run.shapes, run.colour);
        if !run.canvas.is_empty() {
            self.host.picture(run.canvas.pixels(self.w, self.h))?;
        }
        self.host
            .interpret(back(&first, &outer, &state, &self.names).as_bytes())?;
        Some(true)
    }

    fn starts(&self, run: &Run, last: bool) -> Option<Vec<(usize, bool)>> {
        let data = &self.buffer[..self.filled];
        let mut starts = vec![(self.at, !run.open.is_empty())];
        let at = self.at;
        let piece = ((self.filled - at) / (4 * par::threads())).clamp(PIECE.start, PIECE.end);
        let count = (self.filled - at).div_ceil(piece);
        let guesses = par::map(count.saturating_sub(1), |i| {
            next_start(data, at + (i + 1) * piece)
        });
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
            end = last_start(data, self.end().saturating_sub(back).max(from))
                .filter(|n| n.0 > from)
                .or(end);
            if end.is_some_and(|n| !n.1) {
                break;
            }
        }
        starts.extend(end);
        (starts.len() > 1).then_some(starts)
    }

    fn draw_all(&mut self, run: &Run, starts: &[(usize, bool)]) -> Drawn {
        let clipped = par::map(starts.len() - 1, |i| {
            clipped(&self.buffer[self.at..starts[i].0])
        });
        let slots = starts.windows(2).zip(clipped).map(|(s, clipped)| Slot {
            part: s[0].0..s[1].0,
            inside: s[0].1,
            clipped,
            stage: Stage::Waiting,
        });
        let mut plan = Plan {
            slots: slots.collect(),
            sure: 0,
            now: Now {
                state: run.state.clone(),
                outer: Arc::new(run.outer.clone()),
                open: !run.open.is_empty(),
            },
            unfit: None,
            missing: Vec::new(),
        };
        while !plan.is_done() {
            for name in std::mem::take(&mut plan.missing) {
                if !self.names.contains(&name) {
                    self.load(&name);
                }
            }
            let (data, fonts, names, w, h) = (
                &self.buffer[..self.filled],
                &self.fonts,
                &self.names,
                self.w,
                self.h,
            );
            let count = plan.slots.len();
            let shared = (Mutex::new(plan), Condvar::new());
            par::on_threads(count, || {
                let _release = Release(&shared);
                let Ok(mut plan) = shared.0.lock() else {
                    return;
                };
                while !plan.is_done() && plan.missing.is_empty() {
                    let Some((i, part, guess, certain)) = plan.next() else {
                        match shared.1.wait(plan) {
                            Ok(next) => plan = next,
                            Err(_) => return,
                        }
                        continue;
                    };
                    drop(plan);
                    let task = Task {
                        data,
                        part,
                        inside: guess.open,
                        state: &guess.state,
                        outer: &guess.outer,
                        certain,
                        fonts,
                        names,
                        w,
                        h,
                        dry: false,
                    };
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
            plan = shared
                .0
                .into_inner()
                .unwrap_or_else(PoisonError::into_inner);
        }
        let at = plan
            .slots
            .iter()
            .rfind(|s| !matches!(s.stage, Stage::Gone))
            .map_or(self.at, |s| s.part.end);
        let pieces = plan.slots.into_iter().filter_map(|s| {
            if let Stage::Drawn { piece, .. } = s.stage {
                Some(*piece)
            } else {
                None
            }
        });
        Drawn {
            pieces: pieces.collect(),
            at,
            state: plan.now.state,
            outer: Arc::unwrap_or_clone(plan.now.outer),
            unfit: plan.unfit,
        }
    }
}

#[cfg(test)]
mod tests;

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
