//! ISO 32000 §7.10.5 calculator functions: a reference interpreter and a parallel compiled evaluator that agree
//! bit for bit.
//!
//! Lanes past the end of a block repeat a real pixel, so that they take no branch of their own. What the lanes
//! could not do is done by the interpreter.

mod codegen;
pub mod interp;
mod ir;
mod loops;
pub mod math;
pub mod parse;
mod plan;
mod vm;

use parse::Program;
use plan::{Out, Plan};
use vm::{BLOCK, Scratch};

/// A Type 4 function with its /Domain and /Range.
pub struct Calculator {
    program: Program,
    domain: Vec<(f64, f64)>,
    range: Vec<(f64, f64)>,
    plan: Option<Plan>,
}

/// How a function was compiled, for reports and tests.
///
/// - `loops`: For each loop found: iterations, machine operations per iteration, and how many states are counters.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Shape {
    pub straight_ops: usize,
    pub loops: Vec<(u32, usize, usize)>,
}

impl Calculator {
    /// Parses and compiles `source`. `None` for a malformed function or an unusable /Domain or /Range. A well-formed
    /// function that cannot be compiled still works, on the interpreter.
    pub fn new(source: &[u8], domain: &[(f64, f64)], range: &[(f64, f64)]) -> Option<Self> {
        let ordered = |v: &[(f64, f64)]| {
            !v.is_empty()
                && v.iter()
                    .all(|(a, b)| a.is_finite() && b.is_finite() && a <= b)
        };
        if !ordered(domain) || !ordered(range) {
            return None;
        }
        let program = parse::parse(source)?;
        let plan = ir::lower(&program, domain, range.len())
            .and_then(|flat| plan::build(&flat, domain.len()));
        Some(Self {
            program,
            domain: domain.to_vec(),
            range: range.to_vec(),
            plan,
        })
    }

    pub fn inputs(&self) -> usize {
        self.domain.len()
    }

    pub fn outputs(&self) -> usize {
        self.range.len()
    }

    /// `None` when the function runs on the interpreter.
    pub fn shape(&self) -> Option<Shape> {
        let mut s = Shape::default();
        for stage in &self.plan.as_ref()?.stages {
            match stage {
                plan::Stage::Straight(x) => s.straight_ops += x.code.ops.len(),
                plan::Stage::Repeat(r) => {
                    let counters = r.states.iter().filter(|s| s.counter).count();
                    s.loops
                        .push((r.count, r.code.ops.len() / loops::BURST, counters));
                }
            }
        }
        Some(s)
    }

    /// One point on the reference interpreter. `None` if the function breaks its stack.
    pub fn eval(&self, input: &[f64]) -> Option<Vec<f64>> {
        let input: Vec<f64> = input
            .iter()
            .zip(&self.domain)
            .map(|(&v, d)| clamp(v, d))
            .collect();
        if input.len() != self.domain.len() {
            return None;
        }
        let mut out = interp::run(&self.program, &input, self.range.len())?;
        for (v, r) in out.iter_mut().zip(&self.range) {
            *v = clamp(*v, r);
        }
        Some(out)
    }

    /// An evaluator for one thread.
    pub fn evaluator(&self) -> Evaluator<'_> {
        Evaluator {
            calculator: self,
            scratch: self.plan.as_ref().map(Scratch::new),
        }
    }

    /// Evaluates many points on all cores. `inputs` and the result are one slice per argument or output.
    pub fn eval_all(&self, inputs: &[Vec<f64>]) -> Option<Vec<Vec<f64>>> {
        let n = inputs.first()?.len();
        if inputs.len() != self.inputs() || inputs.iter().any(|v| v.len() != n) {
            return None;
        }
        let parts = std::sync::Mutex::new(Vec::new());
        crate::par::each(
            n.div_ceil(BLOCK),
            || self.evaluator(),
            |e, b| {
                let range = b * BLOCK..n.min((b + 1) * BLOCK);
                let mut out = vec![vec![0.0; range.len()]; self.outputs()];
                let input: Vec<&[f64]> = inputs.iter().map(|v| &v[range.clone()]).collect();
                let ok = e.run(&input, &mut out);
                if let Ok(mut parts) = parts.lock() {
                    parts.push((b, ok.map(|()| out)));
                }
            },
        );
        let mut parts = parts.into_inner().ok()?;
        parts.sort_unstable_by_key(|(b, _)| *b);
        self.join(n, parts.into_iter().map(|(_, part)| part))
    }

    fn join(
        &self,
        n: usize,
        parts: impl Iterator<Item = Option<Vec<Vec<f64>>>>,
    ) -> Option<Vec<Vec<f64>>> {
        let mut all = vec![Vec::with_capacity(n); self.outputs()];
        for part in parts {
            for (all, part) in all.iter_mut().zip(part?) {
                all.extend(part);
            }
        }
        Some(all)
    }

    fn load(&self, scratch: &mut Scratch, inputs: &[&[f64]]) {
        for (k, (input, domain)) in inputs.iter().zip(&self.domain).enumerate() {
            let slot = scratch.f_slots[k * (BLOCK / 8)..].as_flattened_mut();
            for (to, &v) in slot.iter_mut().zip(*input) {
                *to = clamp(v, domain);
            }
            let len = input.len();
            let last = slot[len - 1];
            slot[len..len.next_multiple_of(8)].fill(last);
        }
    }

    fn unload(
        &self,
        plan: &Plan,
        scratch: &mut Scratch,
        inputs: &[&[f64]],
        out: &mut [&mut [f64]],
    ) -> Option<()> {
        for ((out, source), range) in out.iter_mut().zip(&plan.outs).zip(&self.range) {
            match source {
                Out::Num(x) => out.fill(clamp(*x, range)),
                Out::Slot(s) => {
                    let slot = scratch.f_slots[s.at * (BLOCK / 8)..].as_flattened();
                    for ((to, &v), bad) in out.iter_mut().zip(slot).zip(&mut scratch.bad) {
                        *bad |= !v.is_finite();
                        *to = clamp(v, range);
                    }
                }
            }
        }
        let n = inputs.first()?.len();
        (0..n)
            .filter(|p| scratch.bad[*p])
            .try_for_each(|p| self.point(inputs, p, out))
    }

    fn point(&self, inputs: &[&[f64]], p: usize, out: &mut [&mut [f64]]) -> Option<()> {
        let input: Vec<f64> = inputs.iter().map(|v| v[p]).collect();
        out.iter_mut()
            .zip(self.eval(&input)?)
            .for_each(|(out, v)| out[p] = v);
        Some(())
    }
}

fn clamp(v: f64, &(lo, hi): &(f64, f64)) -> f64 {
    if v >= hi {
        hi
    } else if v >= lo {
        v
    } else {
        lo
    }
}

pub struct Evaluator<'a> {
    calculator: &'a Calculator,
    scratch: Option<Scratch>,
}

impl Evaluator<'_> {
    /// Evaluates `inputs[0].len()` points into `out`. `None` if the function breaks its stack at some point.
    pub fn run(&mut self, inputs: &[&[f64]], out: &mut [Vec<f64>]) -> Option<()> {
        let c = self.calculator;
        let n = inputs.first()?.len();
        if inputs.len() != c.inputs()
            || out.len() != c.outputs()
            || inputs.iter().any(|v| v.len() != n)
            || out.iter().any(|v| v.len() != n)
        {
            return None;
        }
        for from in (0..n).step_by(BLOCK) {
            let range = from..n.min(from + BLOCK);
            let input: Vec<&[f64]> = inputs.iter().map(|v| &v[range.clone()]).collect();
            let mut out: Vec<&mut [f64]> = out.iter_mut().map(|v| &mut v[range.clone()]).collect();
            if let (Some(plan), Some(scratch)) = (&c.plan, &mut self.scratch) {
                c.load(scratch, &input);
                scratch.run(plan, range.len());
                c.unload(plan, scratch, &input, &mut out)?;
            } else {
                (0..range.len()).try_for_each(|p| c.point(&input, p, &mut out))?;
            }
        }
        Some(())
    }
}

#[cfg(test)]
mod tests;
