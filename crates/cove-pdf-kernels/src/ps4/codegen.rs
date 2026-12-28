//! Turns SSA code into instructions for the lane machine: register allocation and fused operations.
//!
//! What to fuse is chosen first, and uses are counted at the merged instructions: same results, one load and one
//! store fewer. A destination may reuse the register of an operand, as every operation reads a unit before
//! writing it. Parameters that move to one another go through a spare register, as the moves happen all at once.
//!
//! `x mod p` for `0 <= x < 2^31` takes one doubling high multiply: `q = (2 x m >> 32) >> s` is the quotient or
//! one less, since `m = floor(2^(31+s) / p)` errs by under one. Powers of two have become masks before this.

use super::ir::{Ins, K};

/// Lane-machine operations. `F` ones work on doubles, `I` ones on 32-bit integers and on masks (0 or -1).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum V {
    AddF,
    SubF,
    MulF,
    DivF,
    NegF,
    AbsF,
    CeilF,
    FloorF,
    RoundF,
    TruncF,
    SqrtF,
    SinF,
    CosF,
    AtanF,
    ExpF,
    LnF,
    LogF,
    MulAddF,
    MulSubF,
    SubMulF,
    AddAddF,
    MovF,
    ConstF,
    SelF,
    ToReal,
    Cvi,
    TrapF,
    AddI,
    SubI,
    MulI,
    NegI,
    AbsI,
    IDivI,
    ModI,
    AndI,
    OrI,
    XorI,
    NotI,
    ShiftI,
    AddK,
    MulK,
    AndK,
    OrK,
    XorK,
    ModK,
    MulAddK,
    MulKAddK,
    AddModK,
    AddAndK,
    XorAndK,
    MulAddI,
    MovI,
    ConstI,
    SelI,
    LtF,
    LeF,
    EqF,
    NeF,
    LtI,
    LeI,
    EqI,
    NeI,
    SkipNone,
    SkipAll,
}

/// One instruction: destination, operands, and two immediates (constants, a jump target, or the reciprocal used
/// by `ModK`, whose shift is in `c`).
#[derive(Clone, Copy, Debug)]
pub struct Vi {
    pub op: V,
    pub d: u16,
    pub a: u16,
    pub b: u16,
    pub c: u16,
    pub k: i32,
    pub k2: i32,
}

/// An operand of code about to be generated.
///
/// - `P`: Parameter number, held in its own register for as long as the code runs.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum G {
    P(u32),
    V(u32),
    N(f64),
    B(bool),
}

#[derive(Clone, Copy, Debug)]
pub struct GIns {
    pub ins: Ins,
    pub args: [G; 3],
}

/// - `pinned`: Constants kept in registers: set once, never overwritten.
#[derive(Debug, Default)]
pub struct Code {
    pub ops: Vec<Vi>,
    pub reals: Vec<f64>,
    pub pinned: Vec<(u16, f64)>,
    pub params: Vec<u16>,
    pub outs: Vec<u16>,
    pub f_regs: usize,
    pub i_regs: usize,
}

const MAX_PINNED: usize = 24;

#[derive(Default)]
struct Regs {
    free: Vec<u16>,
    used: u32,
}

impl Regs {
    fn take(&mut self) -> Option<u16> {
        self.free.pop().or_else(|| {
            self.used += 1;
            u16::try_from(self.used - 1).ok()
        })
    }
}

struct Gen<'a> {
    code: &'a [GIns],
    out: Code,
    f: Regs,
    i: Regs,
    reg: Vec<u16>,
    last: Vec<u32>,
    param_int: &'a [bool],
    temps: Vec<(bool, u16)>,
    trapped: Vec<bool>,
}

fn is_i(ins: &Ins) -> bool {
    ins.int || ins.mask
}

fn reciprocal(p: i32) -> (i32, u16) {
    let s = 31 - p.leading_zeros();
    (((1u64 << (31 + s)) / p as u64) as i32, s as u16)
}

impl Gen<'_> {
    fn constant(&mut self, x: f64) -> Option<u16> {
        if let Some(&(r, _)) = self
            .out
            .pinned
            .iter()
            .find(|(_, v)| v.to_bits() == x.to_bits())
        {
            return Some(r);
        }
        let d = self.f.take()?;
        self.temps.push((false, d));
        self.out.reals.push(x);
        self.op(V::ConstF, d, 0, 0, 0, self.out.reals.len() as i32 - 1);
        Some(d)
    }

    fn op(&mut self, op: V, d: u16, a: u16, b: u16, c: u16, k: i32) {
        self.out.ops.push(Vi {
            op,
            d,
            a,
            b,
            c,
            k,
            k2: 0,
        });
    }

    fn real(&mut self, g: G) -> Option<u16> {
        match g {
            G::P(p) => Some(self.out.params[p as usize]),
            G::V(v) => Some(self.reg[v as usize]),
            G::N(x) => self.constant(x),
            G::B(_) => None,
        }
    }

    fn int(&mut self, g: G) -> Option<u16> {
        let k = match g {
            G::P(p) => return Some(self.out.params[p as usize]),
            G::V(v) => return Some(self.reg[v as usize]),
            G::N(x) => x as i32,
            G::B(b) => -i32::from(b),
        };
        let d = self.i.take()?;
        self.temps.push((true, d));
        self.op(V::ConstI, d, 0, 0, 0, k);
        Some(d)
    }

    fn release(&mut self, g: G, at: usize) {
        if let G::V(v) = g
            && self.last[v as usize] as usize == at
        {
            let pool = if is_i(&self.code[v as usize].ins) {
                &mut self.i
            } else {
                &mut self.f
            };
            pool.free.push(self.reg[v as usize]);
            self.last[v as usize] = u32::MAX;
        }
    }

    fn single(&self, g: G, uses: &[u32], ops: &[K]) -> Option<u32> {
        match g {
            G::V(v) if uses[v as usize] == 1 && ops.contains(&self.code[v as usize].ins.op) => {
                Some(v)
            }
            _ => None,
        }
    }

    fn simple(&mut self, x: &GIns, d: u16) -> Option<()> {
        let [a, b, c] = x.args;
        let ins = &x.ins;
        if is_i(ins) && !matches!(ins.op, K::Cvi | K::Lt | K::Le | K::Eq | K::Ne) {
            if let G::N(k) = b {
                let k = k as i32;
                let op = match ins.op {
                    K::Add => Some(V::AddK),
                    K::Mul => Some(V::MulK),
                    K::IAnd => Some(V::AndK),
                    K::IOr => Some(V::OrK),
                    K::IXor => Some(V::XorK),
                    K::Mod if ins.nonneg && k > 1 => Some(V::ModK),
                    _ => None,
                };
                if let Some(op) = op {
                    let a = self.int(a)?;
                    self.op(op, d, a, 0, 0, k);
                    self.reciprocal();
                    return Some(());
                }
            }
            if ins.op == K::Sel {
                let (a, b, c) = (self.int(a)?, self.int(b)?, self.int(c)?);
                self.op(V::SelI, d, a, b, c, 0);
                return Some(());
            }
            let op = match ins.op {
                K::Add => V::AddI,
                K::Sub => V::SubI,
                K::Mul => V::MulI,
                K::Neg => V::NegI,
                K::Abs => V::AbsI,
                K::IDiv => V::IDivI,
                K::Mod => V::ModI,
                K::IAnd | K::BAnd => V::AndI,
                K::IOr | K::BOr => V::OrI,
                K::IXor | K::BXor => V::XorI,
                K::INot | K::BNot => V::NotI,
                K::Shift => V::ShiftI,
                _ => return None,
            };
            let unary = matches!(op, V::NegI | V::AbsI | V::NotI);
            let (a, b) = (self.int(a)?, if unary { 0 } else { self.int(b)? });
            self.op(op, d, a, b, 0, 0);
            return Some(());
        }
        if matches!(ins.op, K::Lt | K::Le | K::Eq | K::Ne) && ins.int {
            let (a, b) = (self.int(a)?, self.int(b)?);
            let op = match ins.op {
                K::Lt => V::LtI,
                K::Le => V::LeI,
                K::Eq => V::EqI,
                _ => V::NeI,
            };
            self.op(op, d, a, b, 0, 0);
            return Some(());
        }
        match ins.op {
            K::ToReal => {
                let a = self.int(a)?;
                self.op(V::ToReal, d, a, 0, 0, 0);
            }
            K::Sel => {
                let (a, b, c) = (self.int(a)?, self.real(b)?, self.real(c)?);
                self.op(V::SelF, d, a, b, c, 0);
            }
            _ => {
                let (op, unary) = match ins.op {
                    K::Add => (V::AddF, false),
                    K::Sub => (V::SubF, false),
                    K::Mul => (V::MulF, false),
                    K::Div => (V::DivF, false),
                    K::Atan => (V::AtanF, false),
                    K::Exp => (V::ExpF, false),
                    K::Lt => (V::LtF, false),
                    K::Le => (V::LeF, false),
                    K::Eq => (V::EqF, false),
                    K::Ne => (V::NeF, false),
                    K::Neg => (V::NegF, true),
                    K::Abs => (V::AbsF, true),
                    K::Ceil => (V::CeilF, true),
                    K::Floor => (V::FloorF, true),
                    K::Round => (V::RoundF, true),
                    K::Trunc => (V::TruncF, true),
                    K::Sqrt => (V::SqrtF, true),
                    K::Sin => (V::SinF, true),
                    K::Cos => (V::CosF, true),
                    K::Ln => (V::LnF, true),
                    K::Log => (V::LogF, true),
                    K::Cvi => (V::Cvi, true),
                    _ => return None,
                };
                let (a, b) = (self.real(a)?, if unary { 0 } else { self.real(b)? });
                self.op(op, d, a, b, 0, 0);
            }
        }
        Some(())
    }

    fn reciprocal(&mut self) {
        if let Some(v) = self.out.ops.last_mut()
            && matches!(v.op, V::ModK | V::AddModK)
        {
            (v.k2, v.c) = reciprocal(v.k);
        }
    }
}

struct Fused {
    op: V,
    args: [G; 3],
    k: i32,
    k2: i32,
}

fn fuse(outer: &GIns, inner: &GIns, first: bool) -> Option<Fused> {
    let [a, b, _] = inner.args;
    let other = if first { outer.args[1] } else { outer.args[0] };
    let none = G::B(false);
    let make = |op, args, k, k2| Some(Fused { op, args, k, k2 });
    if !outer.ins.int {
        return match (outer.ins.op, inner.ins.op, first) {
            (K::Add, K::Mul, _) => make(V::MulAddF, [a, b, other], 0, 0),
            (K::Sub, K::Mul, true) => make(V::MulSubF, [a, b, other], 0, 0),
            (K::Sub, K::Mul, false) => make(V::SubMulF, [a, b, other], 0, 0),
            (K::Add, K::Add, true) => make(V::AddAddF, [a, b, other], 0, 0),
            _ => None,
        };
    }
    match (outer.ins.op, inner.ins.op, b, other) {
        (K::Add, K::Mul, G::N(m), G::N(k)) => {
            make(V::MulKAddK, [a, none, none], m as i32, k as i32)
        }
        (K::Add, K::Mul, _, G::N(k)) => make(V::MulAddK, [a, b, none], k as i32, 0),
        (K::Add, K::Mul, G::V(_) | G::P(_), _) => make(V::MulAddI, [a, b, other], 0, 0),
        (K::Mod, K::Add, G::V(_) | G::P(_), G::N(k)) if first && outer.ins.nonneg && k > 1.0 => {
            make(V::AddModK, [a, b, none], k as i32, 0)
        }
        (K::IAnd, K::Add, G::V(_) | G::P(_), G::N(k)) => {
            make(V::AddAndK, [a, b, none], k as i32, 0)
        }
        (K::IAnd, K::IXor, G::V(_) | G::P(_), G::N(k)) => {
            make(V::XorAndK, [a, b, none], k as i32, 0)
        }
        _ => None,
    }
}

/// Generates code for `code` with parameters of the given kinds (`true` for integers and masks). `outs` are left
/// in registers listed in `Code::outs`; with `into_params`, moved into the registers of the first parameters.
pub fn generate(
    code: &[GIns],
    param_int: &[bool],
    outs: &[G],
    into_params: bool,
    regions: bool,
) -> Option<Code> {
    let n = code.len();
    let mut uses = vec![0u32; n];
    for g in code.iter().flat_map(|x| x.args).chain(outs.iter().copied()) {
        if let G::V(v) = g {
            uses[v as usize] += 1;
        }
    }
    let mut g = Gen {
        code,
        out: Code::default(),
        f: Regs::default(),
        i: Regs::default(),
        reg: vec![0; n],
        last: vec![u32::MAX; n],
        param_int,
        temps: Vec::new(),
        trapped: vec![false; n + param_int.len()],
    };
    let mut fused: Vec<Option<Fused>> = (0..n).map(|_| None).collect();
    let mut gone = vec![false; n];
    for i in 0..n {
        let x = &code[i];
        let ops: &[K] = match (x.ins.op, x.ins.int) {
            (K::Add | K::Sub, false) => &[K::Mul, K::Add],
            (K::Add, true) => &[K::Mul],
            (K::Mod | K::IAnd, true) => &[K::Add, K::IXor],
            _ => continue,
        };
        for first in [true, false] {
            let Some(v) = g.single(x.args[usize::from(!first)], &uses, ops) else {
                continue;
            };
            if gone[v as usize]
                || fused[v as usize].is_some()
                || code[v as usize].ins.int != x.ins.int
            {
                continue;
            }
            if let Some(f) = fuse(x, &code[v as usize], first) {
                fused[i] = Some(f);
                gone[v as usize] = true;
                break;
            }
        }
    }
    for i in (0..n).filter(|&i| !gone[i]) {
        let args = fused[i].as_ref().map_or(code[i].args, |f| f.args);
        for a in args {
            if let G::V(v) = a {
                g.last[v as usize] = i as u32;
            }
        }
    }
    for o in outs {
        if let G::V(v) = *o {
            g.last[v as usize] = n as u32;
        }
    }
    for &int in g.param_int {
        let r = if int { g.i.take()? } else { g.f.take()? };
        g.out.params.push(r);
    }
    let mut constants: Vec<f64> = Vec::new();
    for x in code.iter().filter(|x| {
        !is_i(&x.ins) || matches!(x.ins.op, K::Lt | K::Le | K::Eq | K::Ne) && !x.ins.int
    }) {
        for a in x.args {
            if let G::N(v) = a
                && constants.len() <= MAX_PINNED
                && !constants.iter().any(|c| c.to_bits() == v.to_bits())
            {
                constants.push(v);
            }
        }
    }
    if constants.len() <= MAX_PINNED {
        for v in constants {
            let r = g.f.take()?;
            g.out.pinned.push((r, v));
        }
    }
    let mut open: Vec<usize> = Vec::new();
    let mut depth = 0;
    for i in 0..n {
        if gone[i] {
            continue;
        }
        let x = code[i];
        match x.ins.op {
            K::SkipNone | K::SkipAll => {
                depth += 1;
                if regions {
                    let a = g.int(x.args[0])?;
                    open.push(g.out.ops.len());
                    g.op(
                        if x.ins.op == K::SkipNone {
                            V::SkipNone
                        } else {
                            V::SkipAll
                        },
                        0,
                        a,
                        0,
                        0,
                        0,
                    );
                }
            }
            K::End => {
                depth -= 1;
                if regions {
                    let at = open.pop()?;
                    g.out.ops[at].k = g.out.ops.len() as i32;
                }
            }
            _ => {
                for k in 0..2 {
                    if x.ins.check[k] {
                        let slot = match x.args[k] {
                            G::V(v) => v as usize,
                            G::P(p) => n + p as usize,
                            _ => continue,
                        };
                        if !g.trapped[slot] {
                            g.trapped[slot] = depth == 0;
                            let a = g.real(x.args[k])?;
                            g.op(V::TrapF, 0, a, 0, 0, 0);
                        }
                    }
                }
                let args = fused[i].as_ref().map_or(x.args, |f| f.args);
                let int = is_i(&x.ins);
                let mark = g.out.ops.len();
                match &fused[i] {
                    Some(f) => {
                        let mut r = [0u16; 3];
                        for (r, a) in r.iter_mut().zip(f.args) {
                            if a != G::B(false) {
                                *r = if int { g.int(a)? } else { g.real(a)? };
                            }
                        }
                        g.out.ops.push(Vi {
                            op: f.op,
                            d: 0,
                            a: r[0],
                            b: r[1],
                            c: r[2],
                            k: f.k,
                            k2: f.k2,
                        });
                        g.reciprocal();
                    }
                    None => g.simple(&x, 0)?,
                }
                for a in args {
                    g.release(a, i);
                }
                while let Some((int, r)) = g.temps.pop() {
                    if int {
                        g.i.free.push(r)
                    } else {
                        g.f.free.push(r)
                    }
                }
                let d = if int { g.i.take()? } else { g.f.take()? };
                g.reg[i] = d;
                debug_assert!(g.out.ops.len() > mark);
                if let Some(v) = g.out.ops.last_mut() {
                    v.d = d;
                }
                if g.last[i] == u32::MAX {
                    if int {
                        g.i.free.push(d)
                    } else {
                        g.f.free.push(d)
                    }
                }
            }
        }
    }
    finish(&mut g, outs, into_params)?;
    g.out.f_regs = g.f.used as usize;
    g.out.i_regs = g.i.used as usize;
    Some(g.out)
}

fn finish(g: &mut Gen, outs: &[G], into_params: bool) -> Option<()> {
    let kinds: Vec<bool> = outs
        .iter()
        .enumerate()
        .map(|(k, o)| match *o {
            G::V(v) => is_i(&g.code[v as usize].ins),
            G::P(p) => g.param_int[p as usize],
            _ => g.param_int.get(k).copied().unwrap_or(false),
        })
        .collect();
    let mut from = Vec::new();
    for (o, &int) in outs.iter().zip(&kinds) {
        let r = if int { g.int(*o)? } else { g.real(*o)? };
        from.push(if into_params && matches!(o, G::P(_)) {
            let t = if int { g.i.take()? } else { g.f.take()? };
            g.op(if int { V::MovI } else { V::MovF }, t, r, 0, 0, 0);
            t
        } else {
            r
        });
    }
    if !into_params {
        g.out.outs = from;
        return Some(());
    }
    for (k, (r, int)) in from.into_iter().zip(kinds).enumerate() {
        if g.param_int[k] != int {
            return None;
        }
        g.op(
            if int { V::MovI } else { V::MovF },
            g.out.params[k],
            r,
            0,
            0,
            0,
        );
    }
    Some(())
}
