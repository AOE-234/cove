//! Lowers a parsed function to straight-line SSA code.
//!
//! Type 4 functions have no loops and no memory, so running the program once on symbols turns every stack
//! shuffle into plain data flow. Conditionals become selects, with skip marks around long branches. Interval
//! analysis then proves which values are 32-bit integers and which can never leave the finite doubles.
//!
//! The keys of `seen` are kept in the order they came: leaving a branch forgets what was computed inside it.
//! Branches shorter than `MIN_REGION` are cheaper to run than to test, so their skip marks go. Programs beyond
//! `MAX_CODE` stay with the interpreter.

mod emit;
mod run;

use super::interp::{STACK, atan_deg, divide, finite, int_divide, int_modulo, round_up, shift};
use super::math::{cos_deg, sin_deg};
use super::parse::{Item, Op, Program};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

/// - `In`: Function argument number `args[0]`.
/// - `Cvi`: Real to integer, truncating and saturating; and back.
/// - `Sel`: `args[0] ? args[1] : args[2]`.
/// - `SkipNone`: Everything up to the matching `End` only matters where the condition holds (or, for `SkipAll`, fails).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum K {
    In,
    Add,
    Sub,
    Mul,
    Div,
    Neg,
    Abs,
    Ceil,
    Floor,
    Round,
    Trunc,
    Sqrt,
    Sin,
    Cos,
    Atan,
    Exp,
    Ln,
    Log,
    Cvi,
    ToReal,
    IDiv,
    Mod,
    IAnd,
    IOr,
    IXor,
    INot,
    Shift,
    Lt,
    Le,
    Eq,
    Ne,
    BAnd,
    BOr,
    BXor,
    BNot,
    Sel,
    SkipNone,
    SkipAll,
    End,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Arg {
    V(u32),
    N(f64),
    B(bool),
}

impl Arg {
    pub fn key(self) -> (u8, u64) {
        match self {
            Arg::V(v) => (0, u64::from(v)),
            Arg::N(x) => (1, x.to_bits()),
            Arg::B(b) => (2, u64::from(b)),
        }
    }
}

const NONE: Arg = Arg::N(0.0);

#[derive(Clone, Copy, Debug)]
struct Info {
    boolean: bool,
    int: bool,
    lo: f64,
    hi: f64,
    wild: bool,
}

const I32: (f64, f64) = (i32::MIN as f64, i32::MAX as f64);

impl Info {
    fn real(lo: f64, hi: f64) -> Self {
        let wild = !(lo.is_finite() && hi.is_finite());
        Self {
            boolean: false,
            int: false,
            lo: if lo.is_nan() { f64::NEG_INFINITY } else { lo },
            hi: if hi.is_nan() { f64::INFINITY } else { hi },
            wild,
        }
    }

    fn int(lo: f64, hi: f64) -> Self {
        Self {
            int: true,
            ..Self::real(lo, hi)
        }
    }

    fn mask() -> Self {
        Self {
            boolean: true,
            int: false,
            lo: 0.0,
            hi: 1.0,
            wild: false,
        }
    }

    fn fits_i32(&self) -> bool {
        self.int && !self.wild && self.lo >= I32.0 && self.hi <= I32.1
    }
}

/// One instruction; its number is the number of its result.
///
/// - `int`: Works on 32-bit integers (for a comparison, compares them).
/// - `mask`: The result is a truth mask.
/// - `check`: Operands whose lane must be recomputed by the reference interpreter if they are not finite: this instruction could hide the overflow.
/// - `nonneg`: For `Mod`: the dividend is never negative.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Ins {
    pub op: K,
    pub args: [Arg; 3],
    pub int: bool,
    pub mask: bool,
    pub check: [bool; 2],
    pub nonneg: bool,
}

pub struct Flat {
    pub code: Vec<Ins>,
    pub outs: Vec<Arg>,
}

const MAX_CODE: usize = 1 << 23;

const MIN_REGION: usize = 8;

type Key = (K, (u8, u64), (u8, u64), (u8, u64));

#[derive(Default)]
struct Mix(u64);

impl Hasher for Mix {
    fn write(&mut self, bytes: &[u8]) {
        bytes.iter().for_each(|b| self.write_u64(u64::from(*b)));
    }
    fn write_u8(&mut self, v: u8) {
        self.write_u64(u64::from(v));
    }
    fn write_u64(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(23) ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
    fn write_isize(&mut self, v: isize) {
        self.write_u64(v as u64);
    }
    fn finish(&self) -> u64 {
        self.0 ^ self.0 >> 32
    }
}

struct Lower<'a> {
    program: &'a Program,
    code: Vec<(K, [Arg; 3])>,
    info: Vec<Info>,
    seen: HashMap<Key, u32, BuildHasherDefault<Mix>>,
    scope: Vec<Key>,
    stack: Vec<Arg>,
}

impl Lower<'_> {
    fn live(&self, outs: &[Arg]) -> Vec<bool> {
        let mut live = vec![false; self.code.len()];
        let mark = |live: &mut Vec<bool>, a: &Arg| {
            if let Arg::V(v) = a {
                live[*v as usize] = true;
            }
        };
        outs.iter().for_each(|a| mark(&mut live, a));
        let (mut count, mut open) = (0, Vec::new());
        for i in (0..self.code.len()).rev() {
            let (op, args) = &self.code[i];
            match op {
                K::End => open.push((i, count)),
                K::SkipNone | K::SkipAll => {
                    if let Some((end, outside)) = open.pop()
                        && count - outside >= MIN_REGION
                    {
                        (live[i], live[end]) = (true, true);
                        mark(&mut live, &args[0]);
                    }
                }
                _ if live[i] => {
                    count += 1;
                    args.iter().for_each(|a| mark(&mut live, a));
                }
                _ => {}
            }
        }
        live
    }

    fn legalize(self, outs: Vec<Arg>) -> Flat {
        let live = self.live(&outs);
        let n = self.code.len();
        let mut int = vec![false; n];
        let is_int = |int: &[bool], a: Arg| match a {
            Arg::V(v) => int[v as usize],
            Arg::N(x) => x.fract() == 0.0 && (I32.0..=I32.1).contains(&x),
            Arg::B(_) => false,
        };
        let takes = |op: K, int: bool| match op {
            K::In | K::End => (0, 0, false),
            K::Sel => (1, 3, int),
            K::Cvi => (0, 1, false),
            K::IDiv | K::Mod | K::IAnd | K::IOr | K::IXor | K::INot | K::Shift => (0, 2, true),
            K::BAnd | K::BOr | K::BXor | K::BNot | K::SkipNone | K::SkipAll => (0, 0, false),
            _ => (0, 2, int),
        };
        let (mut to_real, mut to_int) = (vec![false; n], vec![false; n]);
        for i in (0..n).filter(|&i| live[i]) {
            let (op, args) = self.code[i];
            let info = self.info[i];
            int[i] = match op {
                K::Add | K::Sub | K::Mul | K::Neg | K::Abs => {
                    info.fits_i32() && is_int(&int, args[0]) && is_int(&int, args[1])
                }
                K::Sel => {
                    !info.boolean
                        && info.fits_i32()
                        && is_int(&int, args[1])
                        && is_int(&int, args[2])
                }
                K::Lt | K::Le | K::Eq | K::Ne => is_int(&int, args[0]) && is_int(&int, args[1]),
                K::Cvi | K::IDiv | K::Mod | K::IAnd | K::IOr | K::IXor | K::INot | K::Shift => true,
                _ => false,
            };
            let (from, to, as_int) = takes(op, int[i]);
            if op == K::Sel && info.boolean {
                continue;
            }
            for a in &args[from..to] {
                if let Arg::V(v) = *a {
                    let v = v as usize;
                    let holds_int =
                        int[v] && !matches!(self.code[v].0, K::Lt | K::Le | K::Eq | K::Ne);
                    to_real[v] |= holds_int && !as_int;
                    to_int[v] |= !holds_int && as_int;
                }
            }
        }
        for a in &outs {
            if let Arg::V(v) = *a {
                to_real[v as usize] |= int[v as usize];
            }
        }
        let mut code: Vec<Ins> = Vec::new();
        let (mut own, mut other) = (vec![0u32; n], vec![0u32; n]);
        let plain = |op, a| Ins {
            op,
            args: [a, NONE, NONE],
            int: op == K::Cvi,
            mask: false,
            check: [false; 2],
            nonneg: false,
        };
        for i in (0..n).filter(|&i| live[i]) {
            let (op, mut args) = self.code[i];
            let boolean = self.info[i].boolean;
            let (from, to, as_int) = takes(op, int[i]);
            let sink = matches!(
                op,
                K::Lt | K::Le | K::Eq | K::Ne | K::Div | K::Atan | K::Exp | K::Cvi
            );
            let check = [0, 1].map(|k| sink && self.info(args[k]).wild);
            let nonneg = op == K::Mod && self.info(args[0]).lo >= 0.0;
            for (k, a) in args.iter_mut().enumerate() {
                if let Arg::V(v) = *a {
                    let v = v as usize;
                    let numeric = (from..to).contains(&k) && !(op == K::Sel && boolean);
                    *a = Arg::V(if numeric && int[v] != as_int {
                        other[v]
                    } else {
                        own[v]
                    });
                }
            }
            own[i] = code.len() as u32;
            code.push(Ins {
                op,
                args,
                int: int[i],
                mask: boolean,
                check,
                nonneg,
            });
            if to_real[i] || to_int[i] {
                other[i] = code.len() as u32;
                let mut ins = plain(if to_real[i] { K::ToReal } else { K::Cvi }, Arg::V(own[i]));
                ins.check[0] = to_int[i] && self.info[i].wild;
                code.push(ins);
            }
        }
        let outs = outs.iter().map(|&a| match a {
            Arg::V(v) => Arg::V(if to_real[v as usize] && int[v as usize] {
                other[v as usize]
            } else {
                own[v as usize]
            }),
            a => a,
        });
        let outs = outs.collect();
        Flat { code, outs }
    }
}

/// Lowers `program` for arguments inside `domain`. `None` when its stack effect depends on the data, it misuses
/// booleans, or it breaks the stack limit.
pub fn lower(program: &Program, domain: &[(f64, f64)], outputs: usize) -> Option<Flat> {
    let mut l = Lower {
        program,
        code: Vec::new(),
        info: Vec::new(),
        seen: HashMap::default(),
        scope: Vec::new(),
        stack: Vec::new(),
    };
    for (k, &(lo, hi)) in domain.iter().enumerate() {
        let v = l.push(K::In, [Arg::N(k as f64), NONE, NONE], Info::real(lo, hi));
        l.put(Arg::V(v))?;
    }
    l.run(0)?;
    let from = l.stack.len().checked_sub(outputs)?;
    let outs = l.stack.split_off(from);
    if outs.iter().any(|&a| l.info(a).boolean) {
        return None;
    }
    Some(l.legalize(outs))
}
