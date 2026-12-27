//! The lane machine: runs a plan for a block of pixels, eight lanes to a unit.
//!
//! Loops are where the time goes, and two facts about them save most of it. Pixels need different numbers of
//! iterations, so a lane that finishes takes the next pixel at once. And the state is a finite set of bits: if it
//! ever equals an earlier one, exactly, the iterations between the two repeat for ever, so whole cycles can be
//! skipped and the counters advanced by what one cycle adds.

use super::codegen::{Code, V, Vi};
use super::interp::{atan_deg, divide, int_divide, int_modulo, round_up, shift};
use super::math::{cos_lanes, sin_lanes};
use super::plan::{Plan, Repeat, Slot, Stage, Straight};

pub type F8 = [f64; 8];
pub type I8 = [i32; 8];

/// Units in a batch: registers of 1 KiB, so a few dozen stay in the first-level cache.
const UNITS: usize = 16;
const LANES: usize = UNITS * 8;
/// Pixels handled together, so that a loop has others to start when some finish.
pub const BLOCK: usize = 2048;
const BLOCK_UNITS: usize = BLOCK / 8;

/// Storage for one thread.
pub struct Scratch {
    /// Slot values: slot `s` of pixel `p` at `[s * BLOCK_UNITS + p / 8][p % 8]`.
    pub f_slots: Vec<F8>,
    pub i_slots: Vec<I8>,
    f: Vec<F8>,
    i: Vec<I8>,
    /// Pixels the lanes could not finish: a value overflowed the doubles where it matters.
    pub bad: Vec<bool>,
    lanes: Lanes,
}

struct Lanes {
    trap: [I8; UNITS],
    pixel: [u32; LANES],
    done: [u32; LANES],
    limit: [u32; LANES],
    /// The remembered state and its iteration; `watch` is off once its cycle has been used.
    seen_f: Vec<F8>,
    seen_i: Vec<I8>,
    seen_at: [u32; LANES],
    renew: [u32; LANES],
    watch: [bool; LANES],
}

impl Scratch {
    pub fn new(plan: &Plan) -> Self {
        let (mut f, mut i, mut states) = (1, 1, 1);
        for s in &plan.stages {
            let code = match s {
                Stage::Straight(s) => &s.code,
                Stage::Repeat(r) => {
                    states = states.max(r.states.len());
                    &r.code
                }
            };
            f = f.max(code.f_regs);
            i = i.max(code.i_regs);
        }
        Self {
            f_slots: vec![[0.0; 8]; plan.f_slots * BLOCK_UNITS],
            i_slots: vec![[0; 8]; plan.i_slots * BLOCK_UNITS],
            f: vec![[0.0; 8]; f * UNITS],
            i: vec![[0; 8]; i * UNITS],
            bad: vec![false; BLOCK],
            lanes: Lanes {
                trap: [[0; 8]; UNITS],
                pixel: [0; LANES],
                done: [0; LANES],
                limit: [0; LANES],
                seen_f: vec![[0.0; 8]; states * UNITS],
                seen_i: vec![[0; 8]; states * UNITS],
                seen_at: [0; LANES],
                renew: [0; LANES],
                watch: [false; LANES],
            },
        }
    }

    /// Runs the plan for the first `n <= BLOCK` pixels, whose arguments are already in their slots.
    pub fn run(&mut self, plan: &Plan, n: usize) {
        self.bad.fill(false);
        for stage in &plan.stages {
            match stage {
                Stage::Straight(s) => self.straight(s, n),
                Stage::Repeat(r) => self.repeat(r, n),
            }
        }
    }

    fn pin(&mut self, code: &Code) {
        for &(r, v) in &code.pinned {
            self.f[usize::from(r) * UNITS..][..UNITS].fill([v; 8]);
        }
    }

    fn straight(&mut self, s: &Straight, n: usize) {
        self.pin(&s.code);
        for batch in (0..n.div_ceil(8)).step_by(UNITS) {
            let units = UNITS.min(n.div_ceil(8) - batch);
            self.begin(s, batch, units);
            execute(&s.code, 0..s.code.ops.len(), &mut self.f, &mut self.i, &mut self.lanes.trap, units);
            self.end(s, batch, units);
        }
    }

    fn begin(&mut self, s: &Straight, batch: usize, units: usize) {
        for (slot, &r) in s.loads.iter().zip(&s.code.params) {
            let (to, from) = (usize::from(r) * UNITS, slot.at * BLOCK_UNITS + batch);
            if slot.int {
                self.i[to..][..units].copy_from_slice(&self.i_slots[from..][..units]);
            } else {
                self.f[to..][..units].copy_from_slice(&self.f_slots[from..][..units]);
            }
        }
        self.lanes.trap = [[0; 8]; UNITS];
    }

    fn end(&mut self, s: &Straight, batch: usize, units: usize) {
        for (slot, &r) in s.stores.iter().zip(&s.code.outs) {
            let (from, to) = (usize::from(r) * UNITS, slot.at * BLOCK_UNITS + batch);
            if slot.int {
                self.i_slots[to..][..units].copy_from_slice(&self.i[from..][..units]);
            } else {
                self.f_slots[to..][..units].copy_from_slice(&self.f[from..][..units]);
            }
        }
        for (bad, trap) in self.bad[batch * 8..].iter_mut().zip(self.lanes.trap.as_flattened()) {
            *bad |= *trap != 0;
        }
    }

    fn load(&mut self, slot: Slot, reg: u16, lane: usize, pixel: usize) {
        let (to, from) = (usize::from(reg) * UNITS + lane / 8, slot.at * BLOCK_UNITS + pixel / 8);
        if slot.int {
            self.i[to][lane % 8] = self.i_slots[from][pixel % 8];
        } else {
            self.f[to][lane % 8] = self.f_slots[from][pixel % 8];
        }
    }

    fn start(&mut self, r: &Repeat, lane: usize, pixel: usize) {
        for (slot, &reg) in r.states.iter().map(|s| s.init).chain(r.fixed.iter().copied()).zip(&r.code.params) {
            self.load(slot, reg, lane, pixel);
        }
        let l = &mut self.lanes;
        l.trap[lane / 8][lane % 8] = 0;
        l.pixel[lane] = pixel as u32;
        l.done[lane] = 0;
        l.limit[lane] = r.count;
        l.watch[lane] = true;
        self.remember(r, lane);
    }

    fn remember(&mut self, r: &Repeat, lane: usize) {
        let (u, k) = (lane / 8, lane % 8);
        for (s, &reg) in r.code.params[..r.states.len()].iter().enumerate() {
            let from = usize::from(reg) * UNITS + u;
            if r.states[s].int {
                self.lanes.seen_i[s * UNITS + u][k] = self.i[from][k];
            } else {
                self.lanes.seen_f[s * UNITS + u][k] = self.f[from][k];
            }
        }
        let l = &mut self.lanes;
        l.seen_at[lane] = l.done[lane];
        l.renew[lane] = (2 * l.done[lane]).max(super::loops::BURST as u32);
    }

    /// Lanes of unit `u` whose state, counters aside, equals the remembered one bit for bit.
    fn repeats(&self, r: &Repeat, u: usize) -> [bool; 8] {
        let mut same = [true; 8];
        for (s, state) in r.states.iter().enumerate().filter(|(_, s)| !s.counter) {
            let at = usize::from(r.code.params[s]) * UNITS + u;
            if state.int {
                let (a, b) = (&self.i[at], &self.lanes.seen_i[s * UNITS + u]);
                (0..8).for_each(|k| same[k] &= a[k] == b[k]);
            } else {
                let (a, b) = (&self.f[at], &self.lanes.seen_f[s * UNITS + u]);
                (0..8).for_each(|k| same[k] &= a[k].to_bits() == b[k].to_bits());
            }
        }
        same
    }

    /// Skips the whole cycles left and leaves the lane with what remains after them.
    fn skip_cycles(&mut self, r: &Repeat, lane: usize) {
        let (u, k) = (lane / 8, lane % 8);
        let l = &mut self.lanes;
        let (period, left) = (l.done[lane] - l.seen_at[lane], l.limit[lane] - l.done[lane]);
        for (s, _) in r.states.iter().enumerate().filter(|(_, s)| s.counter) {
            let now = &mut self.i[usize::from(r.code.params[s]) * UNITS + u][k];
            let gain = i64::from(*now) - i64::from(l.seen_i[s * UNITS + u][k]);
            // In range: interval analysis covered every iteration this stands for.
            *now = (i64::from(*now) + gain * i64::from(left / period)) as i32;
        }
        l.limit[lane] = l.done[lane] + left % period;
        l.watch[lane] = false;
    }

    fn finish(&mut self, r: &Repeat, lane: usize) {
        let (u, k) = (lane / 8, lane % 8);
        let p = self.lanes.pixel[lane] as usize;
        for (state, &reg) in r.states.iter().zip(&r.code.params) {
            let from = usize::from(reg) * UNITS + u;
            for slot in &state.out {
                let to = slot.at * BLOCK_UNITS + p / 8;
                if state.int {
                    self.i_slots[to][p % 8] = self.i[from][k];
                } else {
                    self.f_slots[to][p % 8] = self.f[from][k];
                }
            }
        }
        self.bad[p] |= self.lanes.trap[u][k] != 0;
    }

    /// Moves lane `from` into the finished lane `to`.
    fn relocate(&mut self, r: &Repeat, from: usize, to: usize) {
        let ints = r.states.iter().map(|s| s.int).chain(r.fixed.iter().map(|s| s.int));
        for (&reg, int) in r.code.params.iter().zip(ints) {
            let base = usize::from(reg) * UNITS;
            if int {
                self.i[base + to / 8][to % 8] = self.i[base + from / 8][from % 8];
            } else {
                self.f[base + to / 8][to % 8] = self.f[base + from / 8][from % 8];
            }
        }
        let l = &mut self.lanes;
        for s in 0..r.states.len() {
            let base = s * UNITS;
            l.seen_i[base + to / 8][to % 8] = l.seen_i[base + from / 8][from % 8];
            l.seen_f[base + to / 8][to % 8] = l.seen_f[base + from / 8][from % 8];
        }
        l.trap[to / 8][to % 8] = l.trap[from / 8][from % 8];
        for v in [&mut l.pixel, &mut l.done, &mut l.limit, &mut l.seen_at, &mut l.renew] {
            v[to] = v[from];
        }
        l.watch[to] = l.watch[from];
    }

    fn repeat(&mut self, r: &Repeat, n: usize) {
        self.pin(&r.code);
        let mut next = LANES.min(n);
        let mut active = next;
        for lane in 0..active {
            self.start(r, lane, lane);
        }
        while active > 0 {
            execute(&r.code, 0..r.code.ops.len(), &mut self.f, &mut self.i, &mut self.lanes.trap, active.div_ceil(8));
            for d in &mut self.lanes.done[..active] {
                *d += super::loops::BURST as u32;
            }
            let mut u = 0;
            while u * 8 < active {
                let same = self.repeats(r, u);
                let l = &self.lanes;
                let busy = (0..8).fold(false, |b, k| {
                    let i = u * 8 + k;
                    b | (same[k] & l.watch[i]) | (l.done[i] >= l.renew[i].min(l.limit[i]))
                });
                if busy {
                    let mut lane = u * 8;
                    while lane < active.min(u * 8 + 8) {
                        if self.lanes.watch[lane] && self.repeats(r, u)[lane % 8] {
                            self.skip_cycles(r, lane);
                        }
                        if self.lanes.done[lane] >= self.lanes.limit[lane] {
                            self.finish(r, lane);
                            if next < n {
                                self.start(r, lane, next);
                                next += 1;
                            } else {
                                active -= 1;
                                if lane < active {
                                    // The last lane comes here and is looked at next, before moving on.
                                    self.relocate(r, active, lane);
                                    continue;
                                }
                            }
                        } else if self.lanes.done[lane] >= self.lanes.renew[lane] {
                            self.remember(r, lane);
                        }
                        lane += 1;
                    }
                }
                u += 1;
            }
        }
    }
}

/// `x mod p` for non-negative `x`; see `codegen::reciprocal`.
#[inline(always)]
fn modulo(x: I8, v: &Vi) -> I8 {
    #[cfg(target_arch = "aarch64")]
    {
        use std::arch::aarch64::*;
        // SAFETY: plain Arm SIMD arithmetic (always present on aarch64) on the two halves of one local array.
        unsafe {
            let (p, m, s) = (vdupq_n_s32(v.k), vdupq_n_s32(v.k2), vdupq_n_s32(-i32::from(v.c)));
            let half = |x: int32x4_t| {
                let r = vmlsq_s32(x, vshlq_s32(vqdmulhq_s32(x, m), s), p);
                let r = vreinterpretq_u32_s32(r);
                vreinterpretq_s32_u32(vminq_u32(r, vsubq_u32(r, vreinterpretq_u32_s32(p))))
            };
            let mut out = [0i32; 8];
            vst1q_s32(out.as_mut_ptr(), half(vld1q_s32(x.as_ptr())));
            vst1q_s32(out.as_mut_ptr().add(4), half(vld1q_s32(x.as_ptr().add(4))));
            out
        }
    }
    #[cfg(not(target_arch = "aarch64"))]
    x.map(|x| {
        let r = x - ((((i64::from(x) * i64::from(v.k2)) >> 31) >> v.c) as i32) * v.k;
        if r >= v.k { r - v.k } else { r }
    })
}

fn any(mask: &[I8]) -> bool {
    mask.iter().any(|m| m.iter().fold(0, |a, b| a | b) != 0)
}

fn all(mask: &[I8]) -> bool {
    mask.iter().all(|m| m.iter().fold(-1, |a, b| a & b) != 0)
}

/// Runs instructions `part` of `code`, with no jump out of it, on the first `units` units of every register.
fn execute(code: &Code, part: std::ops::Range<usize>, f: &mut [F8], i: &mut [I8], trap: &mut [I8; UNITS], units: usize) {
    let units = units.min(UNITS);
    // One check for the whole run: every register number below is under these counts (they come from the allocator).
    if f.len() < code.f_regs * UNITS || i.len() < code.i_regs * UNITS {
        return;
    }
    let (fp, ip) = (f.as_mut_ptr(), i.as_mut_ptr());
    let mut pc = part.start;
    while let Some(v) = code.ops[..part.end].get(pc) {
        pc += 1;
        let (d, a, b, c) = (usize::from(v.d) * UNITS, usize::from(v.a) * UNITS, usize::from(v.b) * UNITS, usize::from(v.c) * UNITS);
        // SAFETY (all of these macros): registers are in bounds by the check above, `u < units <= UNITS`, and each
        // step reads its whole operands by value before it writes, so source and destination may coincide.
        macro_rules! on {
            ($dst:ident, |$x:ident: $xs:ident| $e:expr) => {
                for u in 0..units { unsafe { let $x = *$xs.add(a + u); *$dst.add(d + u) = std::array::from_fn(|k| { let $x = $x[k]; $e }); } }
            };
            ($dst:ident, |$x:ident: $xs:ident, $y:ident: $ys:ident| $e:expr) => {
                for u in 0..units { unsafe { let ($x, $y) = (*$xs.add(a + u), *$ys.add(b + u)); *$dst.add(d + u) = std::array::from_fn(|k| { let ($x, $y) = ($x[k], $y[k]); $e }); } }
            };
            ($dst:ident, |$x:ident: $xs:ident, $y:ident: $ys:ident, $z:ident: $zs:ident| $e:expr) => {
                for u in 0..units { unsafe { let ($x, $y, $z) = (*$xs.add(a + u), *$ys.add(b + u), *$zs.add(c + u)); *$dst.add(d + u) = std::array::from_fn(|k| { let ($x, $y, $z) = ($x[k], $y[k], $z[k]); $e }); } }
            };
        }
        macro_rules! whole {
            (|$x:ident| $e:expr) => { for u in 0..units { unsafe { let $x = *ip.add(a + u); *ip.add(d + u) = $e; } } };
            (|$x:ident, $y:ident| $e:expr) => { for u in 0..units { unsafe { let ($x, $y) = (*ip.add(a + u), *ip.add(b + u)); *ip.add(d + u) = $e; } } };
        }
        let mask = |b: bool| -i32::from(b);
        let k = v.k;
        match v.op {
            V::AddF => on!(fp, |x: fp, y: fp| x + y),
            V::SubF => on!(fp, |x: fp, y: fp| x - y),
            V::MulF => on!(fp, |x: fp, y: fp| x * y),
            V::DivF => on!(fp, |x: fp, y: fp| divide(x, y)),
            V::NegF => on!(fp, |x: fp| -x),
            V::AbsF => on!(fp, |x: fp| x.abs()),
            V::CeilF => on!(fp, |x: fp| x.ceil()),
            V::FloorF => on!(fp, |x: fp| x.floor()),
            V::RoundF => on!(fp, |x: fp| round_up(x)),
            V::TruncF => on!(fp, |x: fp| x.trunc()),
            V::SqrtF => on!(fp, |x: fp| if x < 0.0 { 1.0 } else { x.sqrt() }),
            V::SinF => for u in 0..units { unsafe { *fp.add(d + u) = sin_lanes(&*fp.add(a + u)); } },
            V::CosF => for u in 0..units { unsafe { *fp.add(d + u) = cos_lanes(&*fp.add(a + u)); } },
            V::AtanF => on!(fp, |x: fp, y: fp| atan_deg(x, y)),
            V::ExpF => on!(fp, |x: fp, y: fp| { let r = x.powf(y); if r.is_nan() { 1.0 } else { r } }),
            V::LnF => on!(fp, |x: fp| if x < 0.0 { 1.0 } else if x == 0.0 { -f64::MAX } else { x.ln() }),
            V::LogF => on!(fp, |x: fp| if x < 0.0 { 1.0 } else if x == 0.0 { -f64::MAX } else { x.log10() }),
            // Two roundings, not a fused one: the results must be those of the separate operators.
            V::MulAddF => on!(fp, |x: fp, y: fp, z: fp| x * y + z),
            V::MulSubF => on!(fp, |x: fp, y: fp, z: fp| x * y - z),
            V::SubMulF => on!(fp, |x: fp, y: fp, z: fp| z - x * y),
            V::AddAddF => on!(fp, |x: fp, y: fp, z: fp| (x + y) + z),
            V::MovF => on!(fp, |x: fp| x),
            V::ConstF => {
                let x = code.reals[k as usize];
                for u in 0..units { unsafe { *fp.add(d + u) = [x; 8]; } }
            }
            V::SelF => on!(fp, |x: ip, y: fp, z: fp| if x != 0 { y } else { z }),
            V::ToReal => on!(fp, |x: ip| f64::from(x)),
            V::Cvi => on!(ip, |x: fp| x as i32),
            V::TrapF => for u in 0..units { unsafe { let x = *fp.add(a + u); trap[u] = std::array::from_fn(|k| trap[u][k] | mask(!x[k].is_finite())); } },
            V::AddI => on!(ip, |x: ip, y: ip| x.wrapping_add(y)),
            V::SubI => on!(ip, |x: ip, y: ip| x.wrapping_sub(y)),
            V::MulI => on!(ip, |x: ip, y: ip| x.wrapping_mul(y)),
            V::NegI => on!(ip, |x: ip| x.wrapping_neg()),
            V::AbsI => on!(ip, |x: ip| x.wrapping_abs()),
            V::IDivI => on!(ip, |x: ip, y: ip| int_divide(x, y)),
            V::ModI => on!(ip, |x: ip, y: ip| int_modulo(x, y)),
            V::AndI => on!(ip, |x: ip, y: ip| x & y),
            V::OrI => on!(ip, |x: ip, y: ip| x | y),
            V::XorI => on!(ip, |x: ip, y: ip| x ^ y),
            V::NotI => on!(ip, |x: ip| !x),
            V::ShiftI => on!(ip, |x: ip, y: ip| shift(x, y)),
            V::AddK => on!(ip, |x: ip| x.wrapping_add(k)),
            V::MulK => on!(ip, |x: ip| x.wrapping_mul(k)),
            V::AndK => on!(ip, |x: ip| x & k),
            V::OrK => on!(ip, |x: ip| x | k),
            V::XorK => on!(ip, |x: ip| x ^ k),
            V::ModK => whole!(|x| modulo(x, v)),
            V::MulAddK => on!(ip, |x: ip, y: ip| x.wrapping_mul(y).wrapping_add(k)),
            V::MulKAddK => { let k2 = v.k2; on!(ip, |x: ip| x.wrapping_mul(k).wrapping_add(k2)) }
            V::MulAddI => on!(ip, |x: ip, y: ip, z: ip| x.wrapping_mul(y).wrapping_add(z)),
            V::AddModK => whole!(|x, y| modulo(std::array::from_fn(|k| x[k].wrapping_add(y[k])), v)),
            V::AddAndK => on!(ip, |x: ip, y: ip| x.wrapping_add(y) & k),
            V::XorAndK => on!(ip, |x: ip, y: ip| (x ^ y) & k),
            V::MovI => on!(ip, |x: ip| x),
            V::ConstI => for u in 0..units { unsafe { *ip.add(d + u) = [k; 8]; } },
            V::SelI => on!(ip, |x: ip, y: ip, z: ip| if x != 0 { y } else { z }),
            V::LtF => on!(ip, |x: fp, y: fp| mask(x < y)),
            V::LeF => on!(ip, |x: fp, y: fp| mask(x <= y)),
            V::EqF => on!(ip, |x: fp, y: fp| mask(x == y)),
            V::NeF => on!(ip, |x: fp, y: fp| mask(x != y)),
            V::LtI => on!(ip, |x: ip, y: ip| mask(x < y)),
            V::LeI => on!(ip, |x: ip, y: ip| mask(x <= y)),
            V::EqI => on!(ip, |x: ip, y: ip| mask(x == y)),
            V::NeI => on!(ip, |x: ip, y: ip| mask(x != y)),
            V::SkipNone | V::SkipAll => {
                // SAFETY: as above; nothing writes while this borrow lives.
                let m = unsafe { std::slice::from_raw_parts(ip.add(a), units) };
                if if v.op == V::SkipNone { !any(m) } else { all(m) } {
                    pc = k as usize;
                }
            }
        }
    }
}
