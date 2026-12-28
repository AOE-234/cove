//! Finds unrolled loops in straight-line code.
//!
//! Type 4 has no loop operator, so generators write the body out again and again. After lowering, equal bodies
//! are equal code whatever stack operators spelled them, and a run of them is a loop: a set of state values and
//! one update applied `count` times. The match is structural and complete (every operator, constant and
//! operand), so replacing the run by the loop cannot change a result.
//!
//! The first iteration needs every state from before the loop, computed by an equal instruction. A value from two
//! iterations back passes through the state of one iteration back. A loop sits at the outermost level of the skip
//! marks. Comparing runs that turn out not to be loops has a budget, so that long programs do not take quadratic
//! time.

use super::ir::{Arg, Ins, K};
use std::collections::HashMap;

/// A value computed in an earlier iteration: the instruction's place in the body, and how many iterations back.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct Carried {
    pub at: u32,
    pub back: u32,
}

/// `count` iterations of a body of `len` instructions, the first one at `start`.
///
/// - `base`: Where the run of equal bodies begins; the iterations before `start` only warm the state up.
#[derive(Clone, Debug)]
pub struct Loop {
    pub base: usize,
    pub start: usize,
    pub len: usize,
    pub count: usize,
    pub states: Vec<Carried>,
}

impl Loop {
    pub fn end(&self) -> usize {
        self.start + self.len * self.count
    }

    /// Where the value numbered `v` lives relative to iteration `j` of this loop.
    pub fn carried(&self, v: u32, j: usize) -> Option<Carried> {
        let origin = self.start as i64 - (MAX_BACK * self.len) as i64;
        let from = i64::from(v) - origin;
        if from < 0 || (v as usize) < self.base || v as usize >= self.end() {
            return None;
        }
        let back = (j + MAX_BACK) as i64 - from / self.len as i64;
        (1..=MAX_BACK as i64).contains(&back).then(|| Carried {
            at: (from % self.len as i64) as u32,
            back: back as u32,
        })
    }
}

/// The evaluator advances this many iterations at a time.
pub const BURST: usize = 8;
const MAX_BACK: usize = 4;
const MAX_BODY: usize = 4096;
const MIN_COUNT: usize = 2 * BURST;
const WINDOW: usize = 4;

fn mix(h: u64, v: u64) -> u64 {
    (h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29)
}

fn shape(ins: &Ins) -> u64 {
    let mut h = mix(
        ins.op as u64,
        u64::from(ins.int) | u64::from(ins.mask) << 1 | u64::from(ins.nonneg) << 2,
    );
    for a in ins.args {
        let (kind, bits) = a.key();
        h = mix(mix(h, u64::from(kind)), if kind == 0 { 0 } else { bits });
    }
    h
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Ref {
    Here(u32),
    Before(Carried),
    Outside(u32),
}

struct Finder<'a> {
    code: &'a [Ins],
    outs: &'a [Arg],
}

impl Finder<'_> {
    fn reference(&self, base: usize, len: usize, j: usize, v: u32) -> Ref {
        let here = base + j * len;
        let v = v as usize;
        if v >= here {
            return Ref::Here((v - here) as u32);
        }
        if v >= base {
            let (q, at) = ((v - base) / len, (v - base) % len);
            if j - q <= MAX_BACK {
                return Ref::Before(Carried {
                    at: at as u32,
                    back: (j - q) as u32,
                });
            }
        }
        Ref::Outside(v as u32)
    }

    fn verify(&self, base: usize, len: usize, reps: usize) -> Option<Loop> {
        let last = reps - 1;
        let refs = |j: usize| {
            let body = &self.code[base + j * len..][..len];
            body.iter().flat_map(|i| i.args).filter_map(move |a| {
                if let Arg::V(v) = a {
                    Some(self.reference(base, len, j, v))
                } else {
                    None
                }
            })
        };
        let pattern: Vec<Ref> = refs(last).collect();
        let mut first = last;
        while first > 0 && refs(first - 1).eq(pattern.iter().copied()) {
            first -= 1;
        }
        let deepest = pattern
            .iter()
            .filter_map(|r| {
                if let Ref::Before(c) = r {
                    Some(c.back as usize)
                } else {
                    None
                }
            })
            .max()
            .unwrap_or(0);
        first = first.max(deepest);
        let count = (reps.checked_sub(first)? / BURST) * BURST;
        if count < MIN_COUNT {
            return None;
        }
        let start = base + first * len;
        let mut states: Vec<Carried> = Vec::new();
        for r in &pattern {
            match *r {
                Ref::Before(c) => states.push(c),
                Ref::Outside(v) if v as usize >= start => return None,
                _ => {}
            }
        }
        let mut found = Loop {
            base,
            start,
            len,
            count,
            states: Vec::new(),
        };
        let later = self.code[found.end()..]
            .iter()
            .flat_map(|i| i.args)
            .chain(self.outs.iter().copied());
        for a in later {
            if let Arg::V(v) = a
                && (v as usize) < found.end()
                && v as usize >= start
            {
                states.push(found.carried(v, count)?);
            }
        }
        for i in 0..states.len() {
            let c = states[i];
            states.extend((1..c.back).map(|back| Carried { back, ..c }));
        }
        states.sort_unstable();
        states.dedup();
        for s in &states {
            let init = start.checked_sub(s.back as usize * len)? + s.at as usize;
            let (a, b) = (&self.code[init], &self.code[start + s.at as usize]);
            if init < base || (a.int, a.mask) != (b.int, b.mask) {
                return None;
            }
        }
        found.states = states;
        let mut depth = 0i32;
        for i in &self.code[start..start + len] {
            depth += match i.op {
                K::SkipNone | K::SkipAll => 1,
                K::End => -1,
                _ => 0,
            };
            if depth < 0 {
                return None;
            }
        }
        (depth == 0).then_some(found)
    }
}

/// All loops of `code`, in order, never overlapping.
pub fn find(code: &[Ins], outs: &[Arg]) -> Vec<Loop> {
    let shapes: Vec<u64> = code.iter().map(shape).collect();
    let finder = Finder { code, outs };
    let mut recent: HashMap<u64, [usize; 6]> = HashMap::new();
    let mut loops = Vec::new();
    let mut depth = 0;
    let mut i = 0;
    let mut floor = 0;
    let mut budget = 64 * code.len();
    'scan: while i + WINDOW <= code.len() {
        if depth == 0 {
            let h = shapes[i..i + WINDOW].iter().fold(0, |h, &s| mix(h, s));
            let seen = recent.entry(h).or_insert([usize::MAX; 6]);
            for &p in seen.iter() {
                if p == usize::MAX || p < floor || i - p > MAX_BODY || budget == 0 {
                    continue;
                }
                let len = i - p;
                let same = shapes[p..]
                    .iter()
                    .zip(&shapes[i..])
                    .take_while(|(a, b)| a == b)
                    .count();
                budget = budget.saturating_sub(2 * same);
                let reps = same / len + 1;
                if reps < MIN_COUNT {
                    continue;
                }
                if let Some(l) = finder.verify(p, len, reps) {
                    i = l.end();
                    floor = i;
                    loops.push(l);
                    recent.clear();
                    continue 'scan;
                }
            }
            seen.rotate_right(1);
            seen[0] = i;
        }
        depth += match code[i].op {
            K::SkipNone | K::SkipAll => 1,
            K::End => -1,
            _ => 0,
        };
        i += 1;
    }
    loops
}
