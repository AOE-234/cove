//! Splits lowered code into stages (straight code and loops) that hand values over in per-pixel slots.
//!
//! Skip marks are only useful between lanes that differ, so those that every lane of a loop would pass are left
//! out.

use super::codegen::{Code, G, GIns, generate};
use super::ir::{Arg, Flat, Ins, K};
use super::loops::{BURST, Carried, Loop, find};
use std::collections::HashMap;

/// A slot holds one value for every pixel of a block: of doubles, or (`int`) of 32-bit integers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Slot {
    pub int: bool,
    pub at: usize,
}

pub struct Straight {
    pub code: Code,
    pub loads: Vec<Slot>,
    pub stores: Vec<Slot>,
}

/// - `counter`: Only ever adds amounts that do not depend on itself, and nothing else reads it: when the other states repeat, its growth repeats with them.
pub struct State {
    pub int: bool,
    pub init: Slot,
    pub out: Vec<Slot>,
    pub counter: bool,
}

/// - `code`: `BURST` iterations; the states are its first parameters and are updated in place.
pub struct Repeat {
    pub code: Code,
    pub count: u32,
    pub states: Vec<State>,
    pub fixed: Vec<Slot>,
}

pub enum Stage {
    Straight(Straight),
    Repeat(Repeat),
}

pub enum Out {
    Slot(Slot),
    Num(f64),
}

pub struct Plan {
    pub stages: Vec<Stage>,
    pub f_slots: usize,
    pub i_slots: usize,
    pub outs: Vec<Out>,
}

struct Slots {
    of: HashMap<u32, Slot>,
    f: usize,
    i: usize,
}

impl Slots {
    fn need(&mut self, v: u32, ins: &Ins) -> Slot {
        if let (K::In, Arg::N(k)) = (ins.op, ins.args[0]) {
            return Slot {
                int: false,
                at: k as usize,
            };
        }
        let int = ins.int || ins.mask;
        let next = if int { &mut self.i } else { &mut self.f };
        *self.of.entry(v).or_insert_with(|| {
            *next += 1;
            Slot { int, at: *next - 1 }
        })
    }
}

fn values(args: [Arg; 3]) -> impl Iterator<Item = u32> {
    args.into_iter()
        .filter_map(|a| if let Arg::V(v) = a { Some(v) } else { None })
}

pub fn build(flat: &Flat, inputs: usize) -> Option<Plan> {
    let code = &flat.code;
    let loops = find(code, &flat.outs);
    let first = code.iter().take_while(|i| i.op == K::In).count();
    let mut slots = Slots {
        of: HashMap::new(),
        f: inputs,
        i: 0,
    };
    let mut stretches = Vec::new();
    let mut at = first;
    for l in &loops {
        stretches.push((at, l.start));
        at = l.end();
    }
    stretches.push((at, code.len()));
    let fixed: Vec<Vec<u32>> = loops.iter().map(outside(code)).collect();
    for &(from, to) in &stretches {
        for v in code[from..to]
            .iter()
            .flat_map(|i| values(i.args))
            .filter(|&v| (v as usize) < from)
        {
            slots.need(v, &code[v as usize]);
        }
    }
    for (l, fixed) in loops.iter().zip(&fixed) {
        for v in fixed
            .iter()
            .copied()
            .chain(l.states.iter().map(|s| init(l, s)))
        {
            slots.need(v, &code[v as usize]);
        }
    }
    let outs = flat.outs.iter().map(|&a| match a {
        Arg::V(v) => Some(Out::Slot(slots.need(v, &code[v as usize]))),
        Arg::N(x) => Some(Out::Num(x)),
        Arg::B(_) => None,
    });
    let outs = outs.collect::<Option<Vec<_>>>()?;
    let mut stages = Vec::new();
    for (i, &(from, to)) in stretches.iter().enumerate() {
        if from < to {
            stages.push(Stage::Straight(straight(code, from, to, &mut slots)?));
        }
        if let Some(l) = loops.get(i) {
            stages.push(Stage::Repeat(repeat(code, l, &fixed[i], &mut slots)?));
        }
    }
    Some(Plan {
        stages,
        f_slots: slots.f,
        i_slots: slots.i,
        outs,
    })
}

fn init(l: &Loop, s: &Carried) -> u32 {
    (l.start - s.back as usize * l.len) as u32 + s.at
}

fn is_state(l: &Loop, v: u32) -> Option<usize> {
    l.carried(v, 0)
        .and_then(|c| l.states.binary_search(&c).ok())
}

fn outside(code: &[Ins]) -> impl Fn(&Loop) -> Vec<u32> {
    move |l| {
        let mut all: Vec<u32> = code[l.start..l.start + l.len]
            .iter()
            .flat_map(|i| values(i.args))
            .filter(|&v| (v as usize) < l.start && is_state(l, v).is_none())
            .collect();
        all.sort_unstable();
        all.dedup();
        all
    }
}

fn straight(code: &[Ins], from: usize, to: usize, slots: &mut Slots) -> Option<Straight> {
    let mut params: HashMap<u32, u32> = HashMap::new();
    let mut loads = Vec::new();
    let mut body = Vec::with_capacity(to - from);
    for ins in &code[from..to] {
        let args = ins.args.map(|a| match a {
            Arg::V(v) if v as usize >= from => G::V(v - from as u32),
            Arg::V(v) => G::P(*params.entry(v).or_insert_with(|| {
                loads.push(slots.need(v, &code[v as usize]));
                loads.len() as u32 - 1
            })),
            Arg::N(x) => G::N(x),
            Arg::B(b) => G::B(b),
        });
        body.push(GIns { ins: *ins, args });
    }
    let mut kept: Vec<(u32, Slot)> = slots
        .of
        .iter()
        .filter(|(v, _)| (from..to).contains(&(**v as usize)))
        .map(|(&v, &s)| (v, s))
        .collect();
    kept.sort_unstable_by_key(|(v, _)| *v);
    let outs: Vec<G> = kept.iter().map(|(v, _)| G::V(v - from as u32)).collect();
    let ints: Vec<bool> = loads.iter().map(|s| s.int).collect();
    let code = generate(&body, &ints, &outs, false, true)?;
    Some(Straight {
        code,
        loads,
        stores: kept.into_iter().map(|(_, s)| s).collect(),
    })
}

fn repeat(code: &[Ins], l: &Loop, fixed: &[u32], slots: &mut Slots) -> Option<Repeat> {
    let states = l.states.len();
    let keep: Vec<usize> = (0..l.len)
        .filter(|&t| !matches!(code[l.start + t].op, K::SkipNone | K::SkipAll | K::End))
        .collect();
    let mut place = vec![0u32; l.len];
    for (i, &t) in keep.iter().enumerate() {
        place[t] = i as u32;
    }
    let at = |round: usize, t: usize| G::V((round * keep.len()) as u32 + place[t]);
    let mut body = Vec::with_capacity(BURST * keep.len());
    for round in 0..BURST {
        for &t in &keep {
            let mut ins = code[l.start + t];
            for j in 0..l.count {
                let same = code[l.start + j * l.len + t].check;
                ins.check = [ins.check[0] | same[0], ins.check[1] | same[1]];
            }
            let args = ins.args.map(|a| match a {
                Arg::V(v) if v as usize >= l.start => at(round, v as usize - l.start),
                Arg::V(v) => match l.carried(v, 0).filter(|_| is_state(l, v).is_some()) {
                    Some(c) if c.back as usize <= round => {
                        at(round - c.back as usize, c.at as usize)
                    }
                    Some(c) => G::P(
                        l.states
                            .binary_search(&Carried {
                                back: c.back - round as u32,
                                ..c
                            })
                            .unwrap_or(0) as u32,
                    ),
                    None => G::P((states + fixed.binary_search(&v).unwrap_or(0)) as u32),
                },
                Arg::N(x) => G::N(x),
                Arg::B(b) => G::B(b),
            });
            body.push(GIns { ins, args });
        }
    }
    let next: Vec<G> = l
        .states
        .iter()
        .map(|s| at(BURST - s.back as usize, s.at as usize))
        .collect();
    let ints: Vec<bool> = l
        .states
        .iter()
        .map(|s| &code[l.start + s.at as usize])
        .chain(fixed.iter().map(|&v| &code[v as usize]))
        .map(|i| i.int || i.mask)
        .collect();
    let burst = generate(&body, &ints, &next, true, false)?;
    let counters = counters(code, l);
    let described = l
        .states
        .iter()
        .zip(&ints)
        .enumerate()
        .map(|(k, (s, &int))| {
            let mut out: Vec<Slot> = Vec::new();
            for (&v, &slot) in &slots.of {
                if v as usize >= l.start && l.carried(v, l.count) == Some(*s) {
                    out.push(slot);
                }
            }
            let init = slots.of.get(&init(l, s)).copied()?;
            Some(State {
                int,
                init,
                out,
                counter: counters >> k & 1 == 1,
            })
        });
    let described = described.collect::<Option<Vec<_>>>()?;
    let fixed = fixed
        .iter()
        .map(|&v| slots.need(v, &code[v as usize]))
        .collect();
    Some(Repeat {
        code: burst,
        count: l.count as u32,
        states: described,
        fixed,
    })
}

fn counters(code: &[Ins], l: &Loop) -> u64 {
    let n = l.states.len();
    if n > 64 {
        return 0;
    }
    let body = &code[l.start..l.start + l.len];
    let mut deps = vec![0u64; l.len];
    let of = |deps: &[u64], a: Arg| match a {
        Arg::V(v) if v as usize >= l.start => deps[v as usize - l.start],
        Arg::V(v) => is_state(l, v).map_or(0, |k| 1 << k),
        _ => 0,
    };
    for (t, ins) in body.iter().enumerate() {
        deps[t] = ins.args.iter().fold(0, |d, &a| d | of(&deps, a));
    }
    fn growth(body: &[Ins], l: &Loop, deps: &[u64], a: Arg, k: usize, depth: usize) -> Option<u64> {
        let Arg::V(v) = a else { return None };
        if (v as usize) < l.start {
            return (is_state(l, v) == Some(k)).then_some(0);
        }
        let ins = &body[v as usize - l.start];
        let of = |a: Arg| match a {
            Arg::V(v) if v as usize >= l.start => deps[v as usize - l.start],
            Arg::V(v) => is_state(l, v).map_or(0, |k| 1 << k),
            _ => 0,
        };
        if depth == 0 || !ins.int {
            return None;
        }
        let [x, y, z] = ins.args;
        let go = |a| growth(body, l, deps, a, k, depth - 1);
        match ins.op {
            K::Add => go(x)
                .map(|d| d | of(y))
                .or_else(|| go(y).map(|d| d | of(x))),
            K::Sel => Some(go(y)? | go(z)? | of(x)),
            _ => None,
        }
    }
    let mut set = 0u64;
    let mut amounts = vec![0u64; n];
    let mut needs = vec![0u64; n];
    for (k, s) in l.states.iter().enumerate() {
        needs[k] = if s.back == 1 {
            deps[s.at as usize]
        } else {
            l.states
                .binary_search(&Carried {
                    back: s.back - 1,
                    ..*s
                })
                .map_or(0, |j| 1 << j)
        };
        if s.back == 1
            && let Some(d) = growth(body, l, &deps, Arg::V(l.start as u32 + s.at), k, 12)
        {
            set |= 1 << k;
            amounts[k] = d;
        }
    }
    loop {
        let bad = (0..n).filter(|&k| set >> k & 1 == 1).filter(|&k| {
            let read = (0..n).any(|j| {
                j != k
                    && (if set >> j & 1 == 1 {
                        amounts[j]
                    } else {
                        needs[j]
                    }) >> k
                        & 1
                        == 1
            });
            read || amounts[k] >> k & 1 == 1
        });
        let bad = bad.fold(0u64, |b, k| b | 1 << k);
        if bad == 0 {
            return set;
        }
        set &= !bad;
    }
}
