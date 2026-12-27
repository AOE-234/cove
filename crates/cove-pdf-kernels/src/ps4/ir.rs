//! Lowers a parsed function to straight-line SSA code.
//!
//! Type 4 functions have no loops and no memory, so running the program once on symbols turns every stack
//! shuffle into plain data flow. Conditionals become selects, with skip marks around long branches. Interval
//! analysis then proves which values are 32-bit integers and which can never leave the finite doubles.

use super::interp::{STACK, atan_deg, divide, finite, int_divide, int_modulo, round_up, shift};
use super::math::{cos_deg, sin_deg};
use super::parse::{Item, Op, Program};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum K {
    /// Function argument number `args[0]`.
    In,
    Add, Sub, Mul, Div, Neg, Abs, Ceil, Floor, Round, Trunc, Sqrt, Sin, Cos, Atan, Exp, Ln, Log,
    /// Real to integer, truncating and saturating; and back.
    Cvi, ToReal,
    IDiv, Mod, IAnd, IOr, IXor, INot, Shift,
    Lt, Le, Eq, Ne,
    BAnd, BOr, BXor, BNot,
    /// `args[0] ? args[1] : args[2]`.
    Sel,
    /// Everything up to the matching `End` only matters where the condition holds (or, for `SkipAll`, fails).
    SkipNone, SkipAll, End,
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

/// What is known about a value at compile time.
#[derive(Clone, Copy, Debug)]
struct Info {
    boolean: bool,
    /// Always an integer.
    int: bool,
    lo: f64,
    hi: f64,
    /// May overflow to infinity (or become NaN from one) at run time.
    wild: bool,
}

const I32: (f64, f64) = (i32::MIN as f64, i32::MAX as f64);

impl Info {
    fn real(lo: f64, hi: f64) -> Self {
        let wild = !(lo.is_finite() && hi.is_finite());
        Self { boolean: false, int: false, lo: if lo.is_nan() { f64::NEG_INFINITY } else { lo }, hi: if hi.is_nan() { f64::INFINITY } else { hi }, wild }
    }

    fn int(lo: f64, hi: f64) -> Self {
        Self { int: true, ..Self::real(lo, hi) }
    }

    fn mask() -> Self {
        Self { boolean: true, int: false, lo: 0.0, hi: 1.0, wild: false }
    }

    fn fits_i32(&self) -> bool {
        self.int && !self.wild && self.lo >= I32.0 && self.hi <= I32.1
    }
}

/// One instruction; its number is the number of its result.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Ins {
    pub op: K,
    pub args: [Arg; 3],
    /// Works on 32-bit integers (for a comparison, compares them).
    pub int: bool,
    /// The result is a truth mask.
    pub mask: bool,
    /// Operands whose lane must be recomputed by the reference interpreter if they are not finite: this
    /// instruction could hide the overflow.
    pub check: [bool; 2],
    /// For `Mod`: the dividend is never negative.
    pub nonneg: bool,
}

pub struct Flat {
    pub code: Vec<Ins>,
    pub outs: Vec<Arg>,
}

/// Programs beyond this stay with the interpreter.
const MAX_CODE: usize = 1 << 23;
/// Branches shorter than this are cheaper to run than to test.
const MIN_REGION: usize = 8;

type Key = (K, (u8, u64), (u8, u64), (u8, u64));

/// A hash for the short keys of code that is thrown away after one page: long functions look up a million of them.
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
    /// Keys of `seen` in insertion order: leaving a branch forgets what was computed inside it.
    scope: Vec<Key>,
    stack: Vec<Arg>,
}

fn fold(op: K, x: f64, y: f64) -> Option<Arg> {
    let n = |v: f64| Some(Arg::N(finite(v)));
    let i = |v: i32| Some(Arg::N(f64::from(v)));
    match op {
        K::Add => n(x + y),
        K::Sub => n(x - y),
        K::Mul => n(x * y),
        K::Div => n(divide(x, y)),
        K::Neg => n(-x),
        K::Abs => n(x.abs()),
        K::Ceil => n(x.ceil()),
        K::Floor => n(x.floor()),
        K::Round => n(round_up(x)),
        K::Trunc => n(x.trunc()),
        K::Sqrt => n(x.sqrt()),
        K::Sin => n(sin_deg(x)),
        K::Cos => n(cos_deg(x)),
        K::Atan => n(atan_deg(x, y)),
        K::Exp => n(x.powf(y)),
        K::Ln => n(x.ln()),
        K::Log => n(x.log10()),
        K::Cvi => i(x as i32),
        K::IDiv => i(int_divide(x as i32, y as i32)),
        K::Mod => i(int_modulo(x as i32, y as i32)),
        K::IAnd => i(x as i32 & y as i32),
        K::IOr => i(x as i32 | y as i32),
        K::IXor => i(x as i32 ^ y as i32),
        K::INot => i(!(x as i32)),
        K::Shift => i(shift(x as i32, y as i32)),
        K::Lt => Some(Arg::B(x < y)),
        K::Le => Some(Arg::B(x <= y)),
        K::Eq => Some(Arg::B(x == y)),
        K::Ne => Some(Arg::B(x != y)),
        _ => None,
    }
}

impl Lower<'_> {
    fn info(&self, a: Arg) -> Info {
        match a {
            Arg::V(v) => self.info[v as usize],
            Arg::N(x) if x.fract() == 0.0 => Info::int(x, x),
            Arg::N(x) => Info::real(x, x),
            Arg::B(_) => Info::mask(),
        }
    }

    fn result(&self, op: K, args: [Arg; 3]) -> Info {
        let [a, b, c] = args.map(|a| self.info(a));
        let corners = |f: fn(f64, f64) -> f64| {
            let v = [f(a.lo, b.lo), f(a.lo, b.hi), f(a.hi, b.lo), f(a.hi, b.hi)];
            if v.iter().any(|v| v.is_nan()) {
                return (f64::NEG_INFINITY, f64::INFINITY);
            }
            (v.iter().copied().fold(f64::INFINITY, f64::min), v.iter().copied().fold(f64::NEG_INFINITY, f64::max))
        };
        let full = Info::int(I32.0, I32.1);
        let arithmetic = |(lo, hi): (f64, f64)| Info { int: a.int && b.int, wild: a.wild || b.wild || !lo.is_finite() || !hi.is_finite(), ..Info::real(lo, hi) };
        match op {
            K::Add => arithmetic((a.lo + b.lo, a.hi + b.hi)),
            K::Sub => arithmetic((a.lo - b.hi, a.hi - b.lo)),
            K::Mul => arithmetic(corners(|x, y| x * y)),
            K::Div if b.lo > 0.0 || b.hi < 0.0 => Info { int: false, ..arithmetic(corners(|x, y| x / y)) },
            K::Div | K::Exp => Info::real(f64::NEG_INFINITY, f64::INFINITY),
            K::Neg => Info { lo: -a.hi, hi: -a.lo, ..a },
            K::Abs => Info { lo: if a.lo > 0.0 { a.lo } else if a.hi < 0.0 { -a.hi } else { 0.0 }, hi: a.hi.max(-a.lo), ..a },
            K::Ceil | K::Floor | K::Round | K::Trunc => Info { int: true, lo: a.lo.floor(), hi: a.hi.ceil(), ..a },
            K::Sqrt => Info { int: false, lo: 0.0, hi: a.hi.max(1.0).sqrt(), ..a },
            K::Sin | K::Cos => Info { int: false, lo: -1.0 - 1e-9, hi: 1.0 + 1e-9, ..a },
            K::Atan => Info::real(0.0, 361.0),
            K::Ln | K::Log => Info { int: false, lo: -f64::MAX, hi: 710.0, ..a },
            K::Cvi => Info::int(a.lo.trunc().clamp(I32.0, I32.1), a.hi.trunc().clamp(I32.0, I32.1)),
            K::Mod if b.lo == b.hi && b.lo != 0.0 => {
                let m = b.lo.abs() - 1.0;
                Info::int(if a.lo >= 0.0 { 0.0 } else { a.lo.max(-m) }, if a.hi <= 0.0 { 0.0 } else { a.hi.min(m) })
            }
            K::IAnd if a.lo >= 0.0 && b.lo >= 0.0 => Info::int(0.0, a.hi.min(b.hi)),
            K::IAnd if a.lo >= 0.0 || b.lo >= 0.0 => Info::int(0.0, if a.lo >= 0.0 { a.hi } else { b.hi }),
            K::IOr | K::IXor if a.lo >= 0.0 && b.lo >= 0.0 => {
                let top = (a.hi.max(b.hi) as u32).checked_add(1).map_or(u32::MAX, u32::next_power_of_two);
                Info::int(0.0, f64::from(top - 1).min(I32.1))
            }
            K::INot => Info::int(-1.0 - a.hi, -1.0 - a.lo),
            K::IDiv | K::Mod | K::IAnd | K::IOr | K::IXor | K::Shift => full,
            K::ToReal => a,
            K::Sel if b.boolean => Info::mask(),
            K::Sel => Info { boolean: false, int: b.int && c.int, lo: b.lo.min(c.lo), hi: b.hi.max(c.hi), wild: b.wild || c.wild },
            _ => Info::mask(),
        }
    }

    /// Adds an instruction, or finds a cheaper equal: every rewrite here gives the same double for all finite
    /// operands (`x - c` is `x + -c`, `-(a - b)` is `b - a`, a negated comparison is its opposite...), so that
    /// different spellings of one formula end up as the same code.
    fn emit(&mut self, op: K, a: Arg, b: Arg, c: Arg) -> Arg {
        use Arg::{B, N, V};
        let def = |v: Arg| if let V(i) = v { Some(self.code[i as usize]) } else { None };
        match (op, a, b) {
            (_, N(x), N(y)) if op != K::Sel => {
                if let Some(v) = fold(op, x, y) {
                    return v;
                }
            }
            (K::Sub, x, N(y)) => return self.emit(K::Add, x, N(-y), NONE),
            (K::Add | K::Mul | K::Eq | K::Ne | K::IAnd | K::IOr | K::IXor, N(_), y) => return self.emit(op, y, a, NONE),
            (K::Add | K::Mul | K::Eq | K::Ne | K::IAnd | K::IOr | K::IXor | K::BAnd | K::BOr | K::BXor, V(x), V(y)) if x > y => {
                return self.emit(op, b, a, NONE);
            }
            (K::Add, x, y) if x == y => return self.emit(K::Mul, x, N(2.0), NONE),
            (K::Add, x, y) => {
                if let Some((K::Neg, [n, ..])) = def(y) {
                    return self.emit(K::Sub, x, n, NONE);
                }
                if let Some((K::Neg, [n, ..])) = def(x) {
                    return self.emit(K::Sub, y, n, NONE);
                }
            }
            (K::Sub, x, y) => {
                if let Some((K::Neg, [n, ..])) = def(y) {
                    return self.emit(K::Add, x, n, NONE);
                }
            }
            (K::Mul, x, N(-1.0)) => return self.emit(K::Neg, x, NONE, NONE),
            (K::Neg, x, _) => match def(x) {
                Some((K::Sub, [p, q, _])) => return self.emit(K::Sub, q, p, NONE),
                Some((K::Neg, [p, ..])) => return p,
                _ => {}
            },
            (K::Mod, x, N(m)) if self.info(x).lo >= 0.0 && m >= 1.0 && (m as u32).is_power_of_two() => {
                return self.emit(K::IAnd, x, N(m - 1.0), NONE);
            }
            (K::Ceil | K::Floor | K::Round | K::Trunc, x, _) if self.info(x).int => return x,
            (K::BNot, B(x), _) => return B(!x),
            (K::BNot, x, _) => match def(x) {
                Some((K::BNot, [p, ..])) => return p,
                Some((K::Lt, [p, q, _])) => return self.emit(K::Le, q, p, NONE),
                Some((K::Le, [p, q, _])) => return self.emit(K::Lt, q, p, NONE),
                Some((K::Eq, [p, q, _])) => return self.emit(K::Ne, p, q, NONE),
                Some((K::Ne, [p, q, _])) => return self.emit(K::Eq, p, q, NONE),
                _ => {}
            },
            (K::BAnd | K::BOr | K::BXor, B(_), y) if !matches!(y, B(_)) => return self.emit(op, y, a, NONE),
            (K::BAnd, x, B(y)) => return if y { x } else { B(false) },
            (K::BOr, x, B(y)) => return if y { B(true) } else { x },
            (K::BXor, x, B(y)) => return if y { self.emit(K::BNot, x, NONE, NONE) } else { x },
            (K::Sel, cond, x) => {
                if x == c {
                    return x;
                }
                if (x, c) == (B(true), B(false)) {
                    return cond;
                }
                if let Some((K::BNot, [p, ..])) = def(cond) {
                    return self.emit(K::Sel, p, c, x);
                }
            }
            _ => {}
        }
        let args = [a, b, c];
        let key = (op, a.key(), b.key(), c.key());
        if let Some(&v) = self.seen.get(&key) {
            return V(v);
        }
        let info = self.result(op, args);
        let v = self.push(op, args, info);
        self.seen.insert(key, v);
        self.scope.push(key);
        V(v)
    }

    fn push(&mut self, op: K, args: [Arg; 3], info: Info) -> u32 {
        self.code.push((op, args));
        self.info.push(info);
        self.code.len() as u32 - 1
    }

    fn pop_num(&mut self) -> Option<Arg> {
        self.stack.pop().filter(|&a| !self.info(a).boolean)
    }

    fn pop_int(&mut self) -> Option<Arg> {
        let a = self.pop_num()?;
        Some(if self.info(a).fits_i32() { a } else { self.emit(K::Cvi, a, NONE, NONE) })
    }

    /// An operand that must be known while compiling: `copy`, `index` and `roll` move other values around.
    fn pop_static(&mut self) -> Option<i32> {
        match self.stack.pop()? {
            Arg::N(x) => Some(x as i32),
            _ => None,
        }
    }

    fn put(&mut self, a: Arg) -> Option<()> {
        (self.stack.len() < STACK && self.code.len() < MAX_CODE).then(|| self.stack.push(a))
    }

    /// Runs a branch between skip marks and returns the stack it leaves.
    fn branch(&mut self, skip: K, cond: Arg, block: usize) -> Option<Vec<Arg>> {
        let (before, mark) = (self.stack.clone(), self.scope.len());
        self.push(skip, [cond, NONE, NONE], Info::mask());
        self.run(block)?;
        self.push(K::End, [NONE; 3], Info::mask());
        for key in self.scope.drain(mark..) {
            self.seen.remove(&key);
        }
        Some(std::mem::replace(&mut self.stack, before))
    }

    /// Joins two branches value by value; `None` if they disagree on the depth of the stack or on what is a boolean.
    fn join(&mut self, cond: Arg, then: &[Arg], other: &[Arg]) -> Option<()> {
        if then.len() != other.len() {
            return None;
        }
        self.stack.clear();
        for (&t, &o) in then.iter().zip(other) {
            if self.info(t).boolean != self.info(o).boolean {
                return None;
            }
            let v = self.emit(K::Sel, cond, t, o);
            self.stack.push(v);
        }
        Some(())
    }

    fn run(&mut self, block: usize) -> Option<()> {
        let program = self.program;
        for item in &program.blocks[block] {
            match *item {
                Item::Int(i) => self.put(Arg::N(f64::from(i)))?,
                Item::Real(r) => self.put(Arg::N(r))?,
                Item::If(then) => match self.stack.pop()? {
                    Arg::B(true) => self.run(then)?,
                    Arg::B(false) => {}
                    cond if self.info(cond).boolean => {
                        let before = self.stack.clone();
                        let after = self.branch(K::SkipNone, cond, then)?;
                        self.join(cond, &after, &before)?;
                    }
                    _ => return None,
                },
                Item::IfElse(then, other) => match self.stack.pop()? {
                    Arg::B(b) => self.run(if b { then } else { other })?,
                    cond if self.info(cond).boolean => {
                        let a = self.branch(K::SkipNone, cond, then)?;
                        let b = self.branch(K::SkipAll, cond, other)?;
                        self.join(cond, &a, &b)?;
                    }
                    _ => return None,
                },
                Item::Op(op) => self.operator(op)?,
            }
        }
        Some(())
    }

    fn operator(&mut self, op: Op) -> Option<()> {
        let v = match op {
            Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Atan | Op::Exp => {
                let (b, a) = (self.pop_num()?, self.pop_num()?);
                let k = match op {
                    Op::Add => K::Add,
                    Op::Sub => K::Sub,
                    Op::Mul => K::Mul,
                    Op::Div => K::Div,
                    Op::Atan => K::Atan,
                    _ => K::Exp,
                };
                self.emit(k, a, b, NONE)
            }
            Op::Idiv | Op::Mod | Op::Bitshift => {
                let (b, a) = (self.pop_int()?, self.pop_int()?);
                self.emit(match op { Op::Idiv => K::IDiv, Op::Mod => K::Mod, _ => K::Shift }, a, b, NONE)
            }
            Op::Abs | Op::Neg | Op::Ceiling | Op::Floor | Op::Round | Op::Truncate | Op::Sqrt | Op::Sin | Op::Cos | Op::Ln | Op::Log => {
                let a = self.pop_num()?;
                let k = match op {
                    Op::Abs => K::Abs,
                    Op::Neg => K::Neg,
                    Op::Ceiling => K::Ceil,
                    Op::Floor => K::Floor,
                    Op::Round => K::Round,
                    Op::Truncate => K::Trunc,
                    Op::Sqrt => K::Sqrt,
                    Op::Sin => K::Sin,
                    Op::Cos => K::Cos,
                    Op::Ln => K::Ln,
                    _ => K::Log,
                };
                self.emit(k, a, NONE, NONE)
            }
            Op::Cvi => self.pop_int()?,
            Op::Cvr => self.pop_num()?,
            Op::And | Op::Or | Op::Xor => {
                let (b, a) = (self.stack.pop()?, self.stack.pop()?);
                let (i, m) = match op {
                    Op::And => (K::IAnd, K::BAnd),
                    Op::Or => (K::IOr, K::BOr),
                    _ => (K::IXor, K::BXor),
                };
                match (self.info(a).boolean, self.info(b).boolean) {
                    (true, true) => self.emit(m, a, b, NONE),
                    (false, false) => {
                        self.stack.extend([a, b]);
                        let (b, a) = (self.pop_int()?, self.pop_int()?);
                        self.emit(i, a, b, NONE)
                    }
                    _ => return None,
                }
            }
            Op::Not => {
                let a = *self.stack.last()?;
                if self.info(a).boolean {
                    self.stack.pop();
                    self.emit(K::BNot, a, NONE, NONE)
                } else {
                    let a = self.pop_int()?;
                    self.emit(K::INot, a, NONE, NONE)
                }
            }
            Op::Eq | Op::Ne | Op::Lt | Op::Le | Op::Gt | Op::Ge => {
                let (b, a) = (self.stack.pop()?, self.stack.pop()?);
                match (self.info(a).boolean, self.info(b).boolean, op) {
                    (false, false, Op::Eq) => self.emit(K::Eq, a, b, NONE),
                    (false, false, Op::Ne) => self.emit(K::Ne, a, b, NONE),
                    (false, false, Op::Lt) => self.emit(K::Lt, a, b, NONE),
                    (false, false, Op::Le) => self.emit(K::Le, a, b, NONE),
                    (false, false, Op::Gt) => self.emit(K::Lt, b, a, NONE),
                    (false, false, _) => self.emit(K::Le, b, a, NONE),
                    (true, true, Op::Ne) => self.emit(K::BXor, a, b, NONE),
                    (true, true, Op::Eq) => {
                        let x = self.emit(K::BXor, a, b, NONE);
                        self.emit(K::BNot, x, NONE, NONE)
                    }
                    _ => return None,
                }
            }
            Op::True => Arg::B(true),
            Op::False => Arg::B(false),
            Op::Pop => return self.stack.pop().map(drop),
            Op::Dup => *self.stack.last()?,
            Op::Exch => {
                let n = self.stack.len();
                return (n >= 2).then(|| self.stack.swap(n - 1, n - 2));
            }
            Op::Copy => {
                let n = usize::try_from(self.pop_static()?).ok()?;
                let from = self.stack.len().checked_sub(n)?;
                return (self.stack.len() + n <= STACK).then(|| self.stack.extend_from_within(from..));
            }
            Op::Index => {
                let n = usize::try_from(self.pop_static()?).ok()?;
                *self.stack.get(self.stack.len().checked_sub(n + 1)?)?
            }
            Op::Roll => {
                let (j, n) = (self.pop_static()?, usize::try_from(self.pop_static()?).ok()?);
                let from = self.stack.len().checked_sub(n)?;
                if n > 0 {
                    self.stack[from..].rotate_right(j.rem_euclid(n as i32) as usize);
                }
                return Some(());
            }
        };
        self.put(v)
    }

    /// Which instructions the outputs need. A pair of skip marks survives only around enough of them.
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

    /// Drops dead code, decides where 32-bit integers are safe, and adds the conversions between the two kinds.
    fn legalize(self, outs: Vec<Arg>) -> Flat {
        let live = self.live(&outs);
        let n = self.code.len();
        let mut int = vec![false; n];
        let is_int = |int: &[bool], a: Arg| match a {
            Arg::V(v) => int[v as usize],
            Arg::N(x) => x.fract() == 0.0 && (I32.0..=I32.1).contains(&x),
            Arg::B(_) => false,
        };
        // Operands an instruction takes, as (first, past the last), and whether it takes them as integers.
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
                K::Add | K::Sub | K::Mul | K::Neg | K::Abs => info.fits_i32() && is_int(&int, args[0]) && is_int(&int, args[1]),
                K::Sel => !info.boolean && info.fits_i32() && is_int(&int, args[1]) && is_int(&int, args[2]),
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
                    let holds_int = int[v] && !matches!(self.code[v].0, K::Lt | K::Le | K::Eq | K::Ne);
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
        // The new numbers of each value, as it is and converted.
        let (mut own, mut other) = (vec![0u32; n], vec![0u32; n]);
        let plain = |op, a| Ins { op, args: [a, NONE, NONE], int: op == K::Cvi, mask: false, check: [false; 2], nonneg: false };
        for i in (0..n).filter(|&i| live[i]) {
            let (op, mut args) = self.code[i];
            let boolean = self.info[i].boolean;
            let (from, to, as_int) = takes(op, int[i]);
            let sink = matches!(op, K::Lt | K::Le | K::Eq | K::Ne | K::Div | K::Atan | K::Exp | K::Cvi);
            let check = [0, 1].map(|k| sink && self.info(args[k]).wild);
            let nonneg = op == K::Mod && self.info(args[0]).lo >= 0.0;
            for (k, a) in args.iter_mut().enumerate() {
                if let Arg::V(v) = *a {
                    let v = v as usize;
                    let numeric = (from..to).contains(&k) && !(op == K::Sel && boolean);
                    *a = Arg::V(if numeric && int[v] != as_int { other[v] } else { own[v] });
                }
            }
            own[i] = code.len() as u32;
            code.push(Ins { op, args, int: int[i], mask: boolean, check, nonneg });
            if to_real[i] || to_int[i] {
                other[i] = code.len() as u32;
                let mut ins = plain(if to_real[i] { K::ToReal } else { K::Cvi }, Arg::V(own[i]));
                ins.check[0] = to_int[i] && self.info[i].wild;
                code.push(ins);
            }
        }
        let outs = outs.iter().map(|&a| match a {
            Arg::V(v) => Arg::V(if to_real[v as usize] && int[v as usize] { other[v as usize] } else { own[v as usize] }),
            a => a,
        });
        let outs = outs.collect();
        Flat { code, outs }
    }
}

/// Lowers `program` for arguments inside `domain`. `None` when its stack effect depends on the data, it misuses
/// booleans, or it breaks the stack limit.
pub fn lower(program: &Program, domain: &[(f64, f64)], outputs: usize) -> Option<Flat> {
    let mut l = Lower { program, code: Vec::new(), info: Vec::new(), seen: HashMap::default(), scope: Vec::new(), stack: Vec::new() };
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
