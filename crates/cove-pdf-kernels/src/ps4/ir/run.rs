//! Runs the program once on symbols. `copy`, `index` and `roll` move other values around, so their operand must
//! be known while compiling. Two branches are joined value by value, and must agree on the depth of the stack and
//! on what is a boolean.

use super::*;

impl Lower<'_> {
    fn pop_num(&mut self) -> Option<Arg> {
        self.stack.pop().filter(|&a| !self.info(a).boolean)
    }

    fn pop_int(&mut self) -> Option<Arg> {
        let a = self.pop_num()?;
        Some(if self.info(a).fits_i32() {
            a
        } else {
            self.emit(K::Cvi, a, NONE, NONE)
        })
    }

    fn pop_static(&mut self) -> Option<i32> {
        match self.stack.pop()? {
            Arg::N(x) => Some(x as i32),
            _ => None,
        }
    }

    pub(super) fn put(&mut self, a: Arg) -> Option<()> {
        (self.stack.len() < STACK && self.code.len() < MAX_CODE).then(|| self.stack.push(a))
    }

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

    pub(super) fn run(&mut self, block: usize) -> Option<()> {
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
                self.emit(
                    match op {
                        Op::Idiv => K::IDiv,
                        Op::Mod => K::Mod,
                        _ => K::Shift,
                    },
                    a,
                    b,
                    NONE,
                )
            }
            Op::Abs
            | Op::Neg
            | Op::Ceiling
            | Op::Floor
            | Op::Round
            | Op::Truncate
            | Op::Sqrt
            | Op::Sin
            | Op::Cos
            | Op::Ln
            | Op::Log => {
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
                return (self.stack.len() + n <= STACK)
                    .then(|| self.stack.extend_from_within(from..));
            }
            Op::Index => {
                let n = usize::try_from(self.pop_static()?).ok()?;
                *self.stack.get(self.stack.len().checked_sub(n + 1)?)?
            }
            Op::Roll => {
                let (j, n) = (
                    self.pop_static()?,
                    usize::try_from(self.pop_static()?).ok()?,
                );
                let from = self.stack.len().checked_sub(n)?;
                if n > 0 {
                    self.stack[from..].rotate_right(j.rem_euclid(n as i32) as usize);
                }
                return Some(());
            }
        };
        self.put(v)
    }
}
