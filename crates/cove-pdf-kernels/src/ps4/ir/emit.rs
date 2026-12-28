//! Adds an instruction, or finds a cheaper equal. Every rewrite here gives the same double for all finite
//! operands (`x - c` is `x + -c`, `-(a - b)` is `b - a`, a negated comparison is its opposite...), so that
//! different spellings of one formula end up as the same code.

use super::*;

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
    pub(super) fn info(&self, a: Arg) -> Info {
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
            (
                v.iter().copied().fold(f64::INFINITY, f64::min),
                v.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            )
        };
        let full = Info::int(I32.0, I32.1);
        let arithmetic = |(lo, hi): (f64, f64)| Info {
            int: a.int && b.int,
            wild: a.wild || b.wild || !lo.is_finite() || !hi.is_finite(),
            ..Info::real(lo, hi)
        };
        match op {
            K::Add => arithmetic((a.lo + b.lo, a.hi + b.hi)),
            K::Sub => arithmetic((a.lo - b.hi, a.hi - b.lo)),
            K::Mul => arithmetic(corners(|x, y| x * y)),
            K::Div if b.lo > 0.0 || b.hi < 0.0 => Info {
                int: false,
                ..arithmetic(corners(|x, y| x / y))
            },
            K::Div | K::Exp => Info::real(f64::NEG_INFINITY, f64::INFINITY),
            K::Neg => Info {
                lo: -a.hi,
                hi: -a.lo,
                ..a
            },
            K::Abs => Info {
                lo: if a.lo > 0.0 {
                    a.lo
                } else if a.hi < 0.0 {
                    -a.hi
                } else {
                    0.0
                },
                hi: a.hi.max(-a.lo),
                ..a
            },
            K::Ceil | K::Floor | K::Round | K::Trunc => Info {
                int: true,
                lo: a.lo.floor(),
                hi: a.hi.ceil(),
                ..a
            },
            K::Sqrt => Info {
                int: false,
                lo: 0.0,
                hi: a.hi.max(1.0).sqrt(),
                ..a
            },
            K::Sin | K::Cos => Info {
                int: false,
                lo: -1.0 - 1e-9,
                hi: 1.0 + 1e-9,
                ..a
            },
            K::Atan => Info::real(0.0, 361.0),
            K::Ln | K::Log => Info {
                int: false,
                lo: -f64::MAX,
                hi: 710.0,
                ..a
            },
            K::Cvi => Info::int(
                a.lo.trunc().clamp(I32.0, I32.1),
                a.hi.trunc().clamp(I32.0, I32.1),
            ),
            K::Mod if b.lo == b.hi && b.lo != 0.0 => {
                let m = b.lo.abs() - 1.0;
                Info::int(
                    if a.lo >= 0.0 { 0.0 } else { a.lo.max(-m) },
                    if a.hi <= 0.0 { 0.0 } else { a.hi.min(m) },
                )
            }
            K::IAnd if a.lo >= 0.0 && b.lo >= 0.0 => Info::int(0.0, a.hi.min(b.hi)),
            K::IAnd if a.lo >= 0.0 || b.lo >= 0.0 => {
                Info::int(0.0, if a.lo >= 0.0 { a.hi } else { b.hi })
            }
            K::IOr | K::IXor if a.lo >= 0.0 && b.lo >= 0.0 => {
                let top = (a.hi.max(b.hi) as u32)
                    .checked_add(1)
                    .map_or(u32::MAX, u32::next_power_of_two);
                Info::int(0.0, f64::from(top - 1).min(I32.1))
            }
            K::INot => Info::int(-1.0 - a.hi, -1.0 - a.lo),
            K::IDiv | K::Mod | K::IAnd | K::IOr | K::IXor | K::Shift => full,
            K::ToReal => a,
            K::Sel if b.boolean => Info::mask(),
            K::Sel => Info {
                boolean: false,
                int: b.int && c.int,
                lo: b.lo.min(c.lo),
                hi: b.hi.max(c.hi),
                wild: b.wild || c.wild,
            },
            _ => Info::mask(),
        }
    }

    /// Adds an instruction, or finds a cheaper equal: every rewrite here gives the same double for all finite
    /// operands (`x - c` is `x + -c`, `-(a - b)` is `b - a`, a negated comparison is its opposite...), so that
    /// different spellings of one formula end up as the same code.
    pub(super) fn emit(&mut self, op: K, a: Arg, b: Arg, c: Arg) -> Arg {
        use Arg::{B, N, V};
        let def = |v: Arg| {
            if let V(i) = v {
                Some(self.code[i as usize])
            } else {
                None
            }
        };
        match (op, a, b) {
            (_, N(x), N(y)) if op != K::Sel => {
                if let Some(v) = fold(op, x, y) {
                    return v;
                }
            }
            (K::Sub, x, N(y)) => return self.emit(K::Add, x, N(-y), NONE),
            (K::Add | K::Mul | K::Eq | K::Ne | K::IAnd | K::IOr | K::IXor, N(_), y) => {
                return self.emit(op, y, a, NONE);
            }
            (
                K::Add
                | K::Mul
                | K::Eq
                | K::Ne
                | K::IAnd
                | K::IOr
                | K::IXor
                | K::BAnd
                | K::BOr
                | K::BXor,
                V(x),
                V(y),
            ) if x > y => {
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
            (K::Mod, x, N(m))
                if self.info(x).lo >= 0.0 && m >= 1.0 && (m as u32).is_power_of_two() =>
            {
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
            (K::BAnd | K::BOr | K::BXor, B(_), y) if !matches!(y, B(_)) => {
                return self.emit(op, y, a, NONE);
            }
            (K::BAnd, x, B(y)) => return if y { x } else { B(false) },
            (K::BOr, x, B(y)) => return if y { B(true) } else { x },
            (K::BXor, x, B(y)) => {
                return if y {
                    self.emit(K::BNot, x, NONE, NONE)
                } else {
                    x
                };
            }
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

    pub(super) fn push(&mut self, op: K, args: [Arg; 3], info: Info) -> u32 {
        self.code.push((op, args));
        self.info.push(info);
        self.code.len() as u32 - 1
    }
}
