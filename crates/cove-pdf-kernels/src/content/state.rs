//! The graphics state that simple content can have, and the operators that lead from one state to another.
//! Numbers are written with as many places as single precision can hold, and never with an exponent.

use super::*;
use std::fmt::Write as _;

/// The part of the graphics state that simple marks use. Everything else must have its first value.
///
/// - `ctm`: To pixels.
/// - `fill`: `None` for anything but gray and RGB.
/// - `fill_space`: The components of their colour spaces.
/// - `clips`: Clips made since the content began to be drawn here.
/// - `frame`: The only clip so far, if it is a rectangle: its left, top, right and bottom edge, in pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub ctm: Matrix,
    pub fill: Option<[f32; 3]>,
    pub line: Option<[f32; 3]>,
    pub fill_space: usize,
    pub line_space: usize,
    pub stroke: Stroke,
    pub dash: Option<Dash>,
    pub text: Text,
    pub clips: usize,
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
            stroke: Stroke {
                width: 1.0,
                cap: Cap::Butt,
                join: Join::Miter,
                miter: 10.0,
            },
            dash: None,
            text: Text {
                font: Some(0),
                size: 1.0,
                spacing: 0.0,
                word: 0.0,
                scale: 1.0,
                leading: 0.0,
                rise: 0.0,
            },
            clips: 0,
            frame: None,
        }
    }

    /// Takes the parts named by `which` from another state.
    pub(super) fn take(&mut self, from: &Self, which: u32) {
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
    pub(super) fn agrees(&self, other: &Self, which: u32) -> bool {
        let mut same = self.clone();
        same.take(other, which);
        same == *self
    }
}

/// Whether the last operators before some place made a clip, or went back to a state from before one.
pub(super) fn clipped(before: &[u8]) -> Option<bool> {
    let near = &before[before.len().saturating_sub(1 << 12)..];
    near.rsplit(|c| lex::is_space(*c))
        .find_map(|word| match word {
            b"W" | b"W*" => Some(true),
            b"Q" => Some(false),
            _ => None,
        })
}

/// Operators that lead from one state to another, through those below it.
pub(super) fn back(first: &State, outer: &[State], state: &State, names: &[Vec<u8>]) -> String {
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
    let mut write = |numbers: &[f64], operator: &str| {
        for v in numbers {
            let places = if *v == 0.0 {
                0
            } else {
                (9 - v.abs().log10().floor() as i32).clamp(0, 40) as usize
            };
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
        for ((x, y), operator) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
            .into_iter()
            .zip(["m", "l", "l", "l h W n"])
        {
            let (x, y) = inverse.apply(x, y);
            write(&[x, y], operator);
        }
    }
    let mut paint =
        |old: (Option<[f32; 3]>, usize), new: (Option<[f32; 3]>, usize), gray: &str, rgb: &str| {
            if old != new
                && let Some(c) = new.0
            {
                let c = c.map(f64::from);
                if new.1 == 1 {
                    write(&c[..1], gray)
                } else {
                    write(&c, rgb)
                }
            }
        };
    paint(
        (from.fill, from.fill_space),
        (to.fill, to.fill_space),
        "g",
        "rg",
    );
    paint(
        (from.line, from.line_space),
        (to.line, to.line_space),
        "G",
        "RG",
    );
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
