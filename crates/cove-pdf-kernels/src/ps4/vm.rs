//! The lane machine: runs a plan for a block of pixels, eight lanes to a unit.
//!
//! Loops are where the time goes, and two facts about them save most of it. Pixels need different numbers of
//! iterations, so a lane that finishes takes the next pixel at once. And the state is a finite set of bits: if it
//! ever equals an earlier one, exactly, the iterations between the two repeat for ever, so whole cycles can be
//! skipped and the counters advanced by what one cycle adds.
//!
//! A batch has `UNITS` units, which makes registers of 1 KiB, so that a few dozen stay in the first-level cache.
//! Interval analysis covered every iteration that skipped cycles stand for, so the counters stay in range.

mod execute;

use super::codegen::{Code, V, Vi};
use super::interp::{atan_deg, divide, int_divide, int_modulo, round_up, shift};
use super::math::{cos_lanes, sin_lanes};
use super::plan::{Plan, Repeat, Slot, Stage, Straight};
use execute::execute;

pub type F8 = [f64; 8];

pub type I8 = [i32; 8];

const UNITS: usize = 16;

const LANES: usize = UNITS * 8;

/// Pixels handled together, so that a loop has others to start when some finish.
pub const BLOCK: usize = 2048;

const BLOCK_UNITS: usize = BLOCK / 8;

/// Storage for one thread.
///
/// - `f_slots`: Slot values: slot `s` of pixel `p` at `[s * BLOCK_UNITS + p / 8][p % 8]`.
/// - `bad`: Pixels the lanes could not finish: a value overflowed the doubles where it matters.
pub struct Scratch {
    pub f_slots: Vec<F8>,
    pub i_slots: Vec<I8>,
    f: Vec<F8>,
    i: Vec<I8>,
    pub bad: Vec<bool>,
    lanes: Lanes,
}

struct Lanes {
    trap: [I8; UNITS],
    pixel: [u32; LANES],
    done: [u32; LANES],
    limit: [u32; LANES],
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
            execute(
                &s.code,
                0..s.code.ops.len(),
                &mut self.f,
                &mut self.i,
                &mut self.lanes.trap,
                units,
            );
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
        for (bad, trap) in self.bad[batch * 8..]
            .iter_mut()
            .zip(self.lanes.trap.as_flattened())
        {
            *bad |= *trap != 0;
        }
    }

    fn load(&mut self, slot: Slot, reg: u16, lane: usize, pixel: usize) {
        let (to, from) = (
            usize::from(reg) * UNITS + lane / 8,
            slot.at * BLOCK_UNITS + pixel / 8,
        );
        if slot.int {
            self.i[to][lane % 8] = self.i_slots[from][pixel % 8];
        } else {
            self.f[to][lane % 8] = self.f_slots[from][pixel % 8];
        }
    }

    fn start(&mut self, r: &Repeat, lane: usize, pixel: usize) {
        for (slot, &reg) in r
            .states
            .iter()
            .map(|s| s.init)
            .chain(r.fixed.iter().copied())
            .zip(&r.code.params)
        {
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

    fn skip_cycles(&mut self, r: &Repeat, lane: usize) {
        let (u, k) = (lane / 8, lane % 8);
        let l = &mut self.lanes;
        let (period, left) = (l.done[lane] - l.seen_at[lane], l.limit[lane] - l.done[lane]);
        for (s, _) in r.states.iter().enumerate().filter(|(_, s)| s.counter) {
            let now = &mut self.i[usize::from(r.code.params[s]) * UNITS + u][k];
            let gain = i64::from(*now) - i64::from(l.seen_i[s * UNITS + u][k]);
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

    fn relocate(&mut self, r: &Repeat, from: usize, to: usize) {
        let ints = r
            .states
            .iter()
            .map(|s| s.int)
            .chain(r.fixed.iter().map(|s| s.int));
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
        for v in [
            &mut l.pixel,
            &mut l.done,
            &mut l.limit,
            &mut l.seen_at,
            &mut l.renew,
        ] {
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
            execute(
                &r.code,
                0..r.code.ops.len(),
                &mut self.f,
                &mut self.i,
                &mut self.lanes.trap,
                active.div_ceil(8),
            );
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
