//! One piece of a content stream, drawn on its own.
//!
//! What came before it is not known yet, only guessed: every piece notes which parts of its first state it used, and
//! what it leaves behind.
//!
//! A piece starts behind an operator that ends something, or, inside of a long path, where the next part of it
//! may begin. These places are only guesses: whoever draws what is before one finds out. The first operator may
//! have lost some of its operands, and behind it there may still be the rest of a string.
//!
//! The first and last shapes may belong with those of the pieces beside it. If only a clip is in the way, drawing
//! can go on once the reader has set it.

mod operator;
mod paths;
mod shapes;
mod strokes;

use super::lex::{Lexer, Odd, Token, unescape};
use super::marks::{Area, Layer, Pen, Union};
use super::{Font, State, bits};
use crate::geom::Matrix;
use crate::vector::clip::{self, covers};
use crate::vector::coverage::{self, Window};
use crate::vector::dash::Dash;
use crate::vector::path::{
    Cap, Join, Line, Point, Rule, Segment, Stroke, flatten, flatten_into, stroke,
};
use operator::{Operands, operator};
use paths::LONG;
use shapes::{corners, extent, four_sides, upright};
use std::ops::Range;
use std::sync::Arc;
pub use strokes::hairlines;
use strokes::{THIN, is_near};

/// What a piece paints, in order.
///
/// - `Shapes`: Shapes in a colour, which may go on before or after the piece.
/// - `Clip`: A clip that nothing but the end of a chain takes back.
/// - `Flood`: Paints all that the clips leave.
pub enum Event {
    Shapes(Union, [f32; 3]),
    Layer(Layer),
    Clip(clip::Shape),
    Flood([f32; 3]),
    EndOfChain,
}

/// The part of a long path in one piece. It begins a subpath.
///
/// - `Open`: It goes on in the next piece too.
/// - `Painted`: It ends, and is painted like this.
/// - `Other`: It ends in a way that is not drawn here.
pub enum Head {
    Open(Vec<Segment>),
    Painted(Vec<Segment>, How),
    Other,
}

/// What a long path becomes.
#[derive(Clone, Copy)]
pub struct How {
    pub ctm: Matrix,
    pub colour: [f32; 3],
    pub kind: Kind,
}

/// - `Stroke`: A thin line.
#[derive(Clone, Copy)]
pub enum Kind {
    Fill(Rule),
    Stroke(Stroke),
}

/// Where a chain of clips or a path begins, and the state there.
#[derive(Clone)]
pub struct Mark {
    pub at: usize,
    pub state: State,
    pub outer: Vec<State>,
}

/// - `There`: At the place asked for, or for a dry piece the first one behind it.
/// - `Past`: Past it: no operator ends there. The last place before it where nothing was begun.
/// - `Unfit`: Something that is not drawn here: the last place before it where nothing was begun, and the place behind it.
/// - `Out`: A `Q` for a state saved before all of this, in the same way. Everything in front of it is drawn.
pub enum End {
    There(usize),
    Past(usize),
    Unfit(usize, usize),
    Out(usize, usize),
}

/// - `used`: The parts of its first state it used, and of the last state that it set itself.
/// - `popped`: The states below the first one that it took from the stack, and those it put on it, with what they set.
/// - `head`: The rest of a path that began before it.
/// - `tail`: The beginning of one that goes on behind it.
/// - `chain`: The start of a chain that is still open at the end.
pub struct Piece {
    pub end: End,
    pub events: Vec<Event>,
    pub used: u32,
    pub set: u32,
    pub state: State,
    pub popped: usize,
    pub pushed: Vec<(State, u32)>,
    pub head: Option<Head>,
    pub tail: Option<(Vec<Segment>, Mark)>,
    pub chain: Option<Mark>,
}

const TRIAL: usize = 1 << 25;

/// - `bare`: The chain of clips that began last has painted nothing yet.
struct Drawing<'a> {
    w: usize,
    h: usize,
    fonts: &'a [Arc<Font>],
    outer: &'a [State],
    state: State,
    set: u32,
    used: u32,
    stack: Vec<(State, u32)>,
    popped: usize,
    events: Vec<Event>,
    shapes: Union,
    colour: Option<[f32; 3]>,
    layer: Layer,
    pen: Option<(Pen, f64, Matrix)>,
    path: Vec<Segment>,
    rule: Option<Rule>,
    open: Option<Vec<Segment>>,
    open_at: Option<Mark>,
    head: Option<Head>,
    in_head: bool,
    chain: Option<Mark>,
    bare: bool,
    work: usize,
    certain: bool,
    text: Option<(Matrix, Matrix)>,
    bytes: Vec<u8>,
    lines: Vec<Line>,
}

type Done = Result<(), Odd>;

/// Everything needed to draw a piece.
///
/// - `inside`: It begins in the middle of a path.
/// - `certain`: Both of these are right, not guesses.
/// - `dry`: Reads, but draws nothing: only the end matters.
pub struct Task<'a> {
    pub data: &'a [u8],
    pub part: Range<usize>,
    pub inside: bool,
    pub state: &'a State,
    pub outer: &'a [State],
    pub certain: bool,
    pub fonts: &'a [Arc<Font>],
    pub names: &'a [Vec<u8>],
    pub w: usize,
    pub h: usize,
    pub dry: bool,
}

/// Draws a piece of content. A font without a table is [`End::Unfit`] too, and its name comes along.
pub fn draw(task: &Task, missing: &mut Option<Vec<u8>>) -> Piece {
    let size = if task.dry { 0 } else { 1 };
    let (w, h) = (task.w * size, task.h * size);
    let mut d = Drawing {
        w,
        h,
        fonts: task.fonts,
        outer: task.outer,
        state: task.state.clone(),
        set: 0,
        used: 0,
        stack: Vec::new(),
        popped: 0,
        events: Vec::new(),
        shapes: Union::new(w, h),
        colour: None,
        layer: Layer::new(w, h),
        pen: None,
        path: Vec::with_capacity(64),
        rule: None,
        open: task.inside.then(Vec::new),
        open_at: None,
        head: None,
        in_head: task.inside,
        chain: None,
        bare: false,
        work: 0,
        certain: task.certain,
        text: None,
        bytes: Vec::new(),
        lines: Vec::new(),
    };
    let mut lexer = Lexer {
        data: task.data,
        at: task.part.start,
    };
    let mut args = Operands {
        numbers: [0.0; 8],
        count: 0,
        other: None,
        more: false,
        optional: false,
    };
    let mut clean = task.part.start;
    let mut path_at = task.part.start;
    let mut inner = false;
    let end = loop {
        lexer.skip();
        if args.count == 0 && args.other.is_none() {
            let begun = !d.path.is_empty() || d.open.is_some();
            if !begun && d.text.is_none() && d.rule.is_none() {
                clean = lexer.at;
            }
            if lexer.at >= task.part.end {
                if task.dry {
                    break End::There(lexer.at);
                }
                if lexer.at > task.part.end {
                    break End::Past(clean);
                }
                let fine = d.text.is_none() && d.rule.is_none() && (!begun || d.spill().is_ok());
                break if fine {
                    End::There(lexer.at)
                } else {
                    End::Unfit(clean, lexer.at)
                };
            }
            if !begun {
                path_at = lexer.at;
            }
        }
        let step = match lexer.here() {
            Ok(Token::Number(v)) => {
                if args.count == args.numbers.len() {
                    Err(Odd)
                } else {
                    args.numbers[args.count] = v;
                    args.count += 1;
                    continue;
                }
            }
            Ok(Token::Word(word)) => {
                if d.chain.is_none()
                    && d.rule.is_none()
                    && matches!(word, b"W" | b"W*")
                    && d.state.clips == 0
                {
                    d.chain = Some(d.mark(path_at));
                    d.bare = true;
                }
                if word == b"Q" && clean == lexer.at - 1 && d.is_outside() {
                    break End::Out(clean, lexer.at);
                }
                let done = operator(&mut d, word, &args, task, missing);
                args.clear();
                inner = matches!(
                    word,
                    b"l" | b"c"
                        | b"v"
                        | b"y"
                        | b"h"
                        | b"Td"
                        | b"TD"
                        | b"Tm"
                        | b"T*"
                        | b"Tj"
                        | b"TJ"
                        | b"'"
                        | b"\""
                );
                done
            }
            Ok(Token::End) | Err(Odd) => break End::Unfit(clean, clean),
            Ok(other) => {
                args.optional |= matches!(other, Token::Name(b"OC") | Token::Strange);
                args.more |= args.other.is_some();
                args.other = Some(other);
                continue;
            }
        };
        if step.is_err() {
            break End::Unfit(
                clean,
                if task.dry {
                    behind(&mut lexer, inner || d.text.is_some() || !d.path.is_empty())
                        .unwrap_or(clean)
                } else {
                    lexer.at
                },
            );
        }
        if d.path.len() >= LONG {
            if d.open.is_none() {
                d.open_at = Some(d.mark(path_at));
            }
            if task.dry {
                d.path.truncate(2);
            } else if d.spill().is_err() {
                let clipped = d.state.clips > 0 || d.state.frame.is_some();
                break End::Unfit(clean, if clipped { path_at } else { lexer.at });
            }
        }
    };
    finish(d, end, path_at)
}

fn behind(lexer: &mut Lexer, inside: bool) -> Option<usize> {
    if !inside {
        return Some(lexer.at);
    }
    loop {
        match lexer.next() {
            Ok(Token::Word(word)) if ends(word) || word == b"BI" => return Some(lexer.at),
            Ok(Token::End) | Err(Odd) => return None,
            _ => {}
        }
    }
}

fn ends(word: &[u8]) -> bool {
    matches!(
        word,
        b"S" | b"s" | b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"n" | b"Q" | b"ET"
    )
}

fn finish(mut d: Drawing, end: End, path_at: usize) -> Piece {
    let tail = match d.open.take() {
        Some(lines) if d.in_head => {
            d.head = Some(Head::Open(lines));
            None
        }
        Some(lines) => {
            let mark = d.open_at.take().unwrap_or_else(|| d.mark(path_at));
            Some((lines, mark))
        }
        None => None,
    };
    if let Some(colour) = d.colour
        && !d.shapes.is_empty()
    {
        if !d.layer.is_empty() {
            let layer = std::mem::replace(&mut d.layer, Layer::new(d.w, d.h));
            d.events.push(Event::Layer(layer));
        }
        d.events.push(Event::Shapes(d.shapes, colour));
    } else if !d.layer.is_empty() {
        d.events.push(Event::Layer(d.layer));
    }
    Piece {
        end,
        events: d.events,
        used: d.used,
        set: d.set,
        state: d.state,
        popped: d.popped,
        pushed: d.stack,
        head: d.head,
        tail,
        chain: d.chain,
    }
}

fn starts(data: &[u8], from: usize) -> impl Iterator<Item = (usize, bool)> {
    let at = data[from..]
        .iter()
        .position(|c| super::lex::is_space(*c))
        .map_or(data.len(), |n| from + n);
    let mut lexer = Lexer { data, at };
    let mut operands = None;
    std::iter::from_fn(move || {
        loop {
            let Token::Word(word) = lexer.next().ok().filter(|t| *t != Token::End)? else {
                continue;
            };
            lexer.skip();
            let part = operands.replace(lexer.at);
            if ends(word) {
                return Some((lexer.at, false));
            }
            if let Some(part) = part.filter(|_| matches!(word, b"m" | b"re")) {
                return Some((part, true));
            }
        }
    })
}

/// The next one, inside of a path only if that goes on for a long time.
pub fn next_start(data: &[u8], from: usize) -> Option<(usize, bool)> {
    let mut near = starts(&data[..data.len().min(from + (1 << 16))], from);
    let first = near.next()?;
    if first.1 {
        near.find(|s| !s.1).or(Some(first))
    } else {
        Some(first)
    }
}

/// The last one, inside of a path only if there is no other.
pub fn last_start(data: &[u8], from: usize) -> Option<(usize, bool)> {
    let (mut whole, mut inside) = (None, None);
    for start in starts(data, from) {
        *(if start.1 { &mut inside } else { &mut whole }) = Some(start);
    }
    whole.or(inside)
}
