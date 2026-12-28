//! The reference stack machine: one point at a time, straight from the operator definitions of the PostScript
//! Language Reference. It defines what the compiled evaluator must return.
//!
//! PostScript raises an error where a renderer has to paint something, so the undefined cases get fixed values,
//! the same ones MuPDF uses: a result that is not a number becomes 1, an infinite one the largest finite double,
//! and a division by zero takes the sign of its operands.

use super::math::{cos_deg, sin_deg};
use super::parse::{Item, Op, Program};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    Int(i32),
    Real(f64),
    Bool(bool),
}

/// ISO 32000 Annex C: a calculator function may use 100 stack entries.
pub const STACK: usize = 100;

pub fn finite(v: f64) -> f64 {
    if v.is_nan() {
        1.0
    } else {
        v.clamp(-f64::MAX, f64::MAX)
    }
}

impl Value {
    pub fn num(self) -> f64 {
        match self {
            Value::Int(i) => f64::from(i),
            Value::Real(r) => r,
            Value::Bool(b) => f64::from(u8::from(b)),
        }
    }

    fn int(self) -> i32 {
        match self {
            Value::Int(i) => i,
            v => v.num() as i32,
        }
    }
}

struct Machine<'a> {
    program: &'a Program,
    stack: Vec<Value>,
}

impl Machine<'_> {
    fn pop(&mut self) -> Option<Value> {
        self.stack.pop()
    }

    fn push(&mut self, v: Value) -> Option<()> {
        (self.stack.len() < STACK).then(|| self.stack.push(v))
    }

    fn real(&mut self, v: f64) -> Option<()> {
        self.push(Value::Real(finite(v)))
    }

    fn arithmetic(
        &mut self,
        int: fn(i32, i32) -> Option<i32>,
        real: fn(f64, f64) -> f64,
    ) -> Option<()> {
        let (b, a) = (self.pop()?, self.pop()?);
        if let (Value::Int(x), Value::Int(y)) = (a, b)
            && let Some(r) = int(x, y)
        {
            return self.push(Value::Int(r));
        }
        self.real(real(a.num(), b.num()))
    }

    fn rounding(&mut self, f: fn(f64) -> f64) -> Option<()> {
        match self.pop()? {
            v @ Value::Int(_) => self.push(v),
            v => self.real(f(v.num())),
        }
    }

    fn unary(&mut self, f: fn(f64) -> f64) -> Option<()> {
        let a = self.pop()?.num();
        self.real(f(a))
    }

    fn compare(&mut self, f: fn(f64, f64) -> bool) -> Option<()> {
        let (b, a) = (self.pop()?.num(), self.pop()?.num());
        self.push(Value::Bool(f(a, b)))
    }

    fn bits(&mut self, int: fn(i32, i32) -> i32, bool: fn(bool, bool) -> bool) -> Option<()> {
        let (b, a) = (self.pop()?, self.pop()?);
        self.push(match (a, b) {
            (Value::Bool(x), Value::Bool(y)) => Value::Bool(bool(x, y)),
            _ => Value::Int(int(a.int(), b.int())),
        })
    }

    fn run(&mut self, block: usize) -> Option<()> {
        for item in &self.program.blocks[block] {
            match *item {
                Item::Int(i) => self.push(Value::Int(i))?,
                Item::Real(r) => self.push(Value::Real(r))?,
                Item::If(then) => {
                    if self.pop()? == Value::Bool(true) {
                        self.run(then)?;
                    }
                }
                Item::IfElse(then, other) => {
                    let taken = if self.pop()? == Value::Bool(true) {
                        then
                    } else {
                        other
                    };
                    self.run(taken)?;
                }
                Item::Op(op) => self.operator(op)?,
            }
        }
        Some(())
    }

    fn operator(&mut self, op: Op) -> Option<()> {
        match op {
            Op::Abs => match self.pop()? {
                Value::Int(i) => self.push(
                    i.checked_abs()
                        .map_or(Value::Real(2147483648.0), Value::Int),
                ),
                v => self.real(v.num().abs()),
            },
            Op::Neg => match self.pop()? {
                Value::Int(i) => self.push(
                    i.checked_neg()
                        .map_or(Value::Real(2147483648.0), Value::Int),
                ),
                v => self.real(-v.num()),
            },
            Op::Add => self.arithmetic(i32::checked_add, |a, b| a + b),
            Op::Sub => self.arithmetic(i32::checked_sub, |a, b| a - b),
            Op::Mul => self.arithmetic(i32::checked_mul, |a, b| a * b),
            Op::Div => {
                let (b, a) = (self.pop()?.num(), self.pop()?.num());
                self.real(divide(a, b))
            }
            Op::Idiv | Op::Mod => {
                let (b, a) = (self.pop()?.int(), self.pop()?.int());
                self.push(Value::Int(if op == Op::Idiv {
                    int_divide(a, b)
                } else {
                    int_modulo(a, b)
                }))
            }
            Op::Atan => {
                let (den, num) = (self.pop()?.num(), self.pop()?.num());
                self.real(atan_deg(num, den))
            }
            Op::Exp => {
                let (e, b) = (self.pop()?.num(), self.pop()?.num());
                self.real(b.powf(e))
            }
            Op::Ceiling => self.rounding(f64::ceil),
            Op::Floor => self.rounding(f64::floor),
            Op::Round => self.rounding(round_up),
            Op::Truncate => self.rounding(f64::trunc),
            Op::Cos => self.unary(cos_deg),
            Op::Sin => self.unary(sin_deg),
            Op::Ln => self.unary(f64::ln),
            Op::Log => self.unary(f64::log10),
            Op::Sqrt => self.unary(f64::sqrt),
            Op::Cvr => self.unary(|v| v),
            Op::Cvi => {
                let v = self.pop()?.int();
                self.push(Value::Int(v))
            }
            Op::And => self.bits(|a, b| a & b, |a, b| a && b),
            Op::Or => self.bits(|a, b| a | b, |a, b| a || b),
            Op::Xor => self.bits(|a, b| a ^ b, |a, b| a ^ b),
            Op::Not => match self.pop()? {
                Value::Bool(b) => self.push(Value::Bool(!b)),
                v => self.push(Value::Int(!v.int())),
            },
            Op::Bitshift => {
                let (s, v) = (self.pop()?.int(), self.pop()?.int());
                self.push(Value::Int(shift(v, s)))
            }
            Op::Eq => self.compare(|a, b| a == b),
            Op::Ne => self.compare(|a, b| a != b),
            Op::Lt => self.compare(|a, b| a < b),
            Op::Le => self.compare(|a, b| a <= b),
            Op::Gt => self.compare(|a, b| a > b),
            Op::Ge => self.compare(|a, b| a >= b),
            Op::True => self.push(Value::Bool(true)),
            Op::False => self.push(Value::Bool(false)),
            Op::Pop => self.pop().map(drop),
            Op::Dup => {
                let v = *self.stack.last()?;
                self.push(v)
            }
            Op::Exch => {
                let n = self.stack.len();
                (n >= 2).then(|| self.stack.swap(n - 1, n - 2))
            }
            Op::Copy => {
                let n = usize::try_from(self.pop()?.int()).ok()?;
                let from = self.stack.len().checked_sub(n)?;
                (self.stack.len() + n <= STACK).then(|| self.stack.extend_from_within(from..))
            }
            Op::Index => {
                let n = usize::try_from(self.pop()?.int()).ok()?;
                let v = *self.stack.get(self.stack.len().checked_sub(n + 1)?)?;
                self.push(v)
            }
            Op::Roll => {
                let (j, n) = (self.pop()?.int(), usize::try_from(self.pop()?.int()).ok()?);
                let from = self.stack.len().checked_sub(n)?;
                if n > 0 {
                    self.stack[from..].rotate_right(j.rem_euclid(n as i32) as usize);
                }
                Some(())
            }
        }
    }
}

pub fn divide(a: f64, b: f64) -> f64 {
    if b != 0.0 {
        a / b
    } else if a < 0.0 {
        -f64::MAX
    } else {
        f64::MAX
    }
}

pub fn int_divide(a: i32, b: i32) -> i32 {
    if b == 0 {
        if a < 0 { i32::MIN } else { i32::MAX }
    } else {
        a.saturating_div(b)
    }
}

pub fn int_modulo(a: i32, b: i32) -> i32 {
    if b == 0 {
        if a < 0 { i32::MIN } else { i32::MAX }
    } else {
        a.wrapping_rem(b)
    }
}

pub fn shift(v: i32, s: i32) -> i32 {
    match s {
        1..=31 => v << s,
        -31..=-1 => (v as u32 >> -s) as i32,
        _ => v,
    }
}

/// PostScript's `round`: a half goes up, also for negative numbers.
pub fn round_up(v: f64) -> f64 {
    let f = v.floor();
    if v - f >= 0.5 { f + 1.0 } else { f }
}

/// The angle in degrees, from 0 up to 360.
pub fn atan_deg(num: f64, den: f64) -> f64 {
    let a = num.atan2(den).to_degrees();
    if a < 0.0 { a + 360.0 } else { a }
}

/// Runs `program` on `inputs` and returns the top `outputs` values, bottom first. `None` when the function
/// underflows or overflows its stack.
pub fn run(program: &Program, inputs: &[f64], outputs: usize) -> Option<Vec<f64>> {
    let mut m = Machine {
        program,
        stack: Vec::with_capacity(STACK),
    };
    for &v in inputs {
        m.real(v)?;
    }
    m.run(0)?;
    let from = m.stack.len().checked_sub(outputs)?;
    Some(m.stack[from..].iter().map(|v| v.num()).collect())
}
