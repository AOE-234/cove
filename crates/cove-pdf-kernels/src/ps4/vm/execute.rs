//! Runs a stretch of instructions with no jump out of it, on some units of every register. One check is enough
//! for the whole run, as every register number is under the counts that the allocator gave.
//!
//! A multiplication and an addition round twice, not once: the results must be those of the separate operators.

use super::*;

#[inline(always)]
fn modulo(x: I8, v: &Vi) -> I8 {
    #[cfg(target_arch = "aarch64")]
    {
        use std::arch::aarch64::*;
        // SAFETY: plain Arm SIMD arithmetic (always present on aarch64) on the two halves of one local array.
        unsafe {
            let (p, m, s) = (
                vdupq_n_s32(v.k),
                vdupq_n_s32(v.k2),
                vdupq_n_s32(-i32::from(v.c)),
            );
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
pub(super) fn execute(
    code: &Code,
    part: std::ops::Range<usize>,
    f: &mut [F8],
    i: &mut [I8],
    trap: &mut [I8; UNITS],
    units: usize,
) {
    let units = units.min(UNITS);
    if f.len() < code.f_regs * UNITS || i.len() < code.i_regs * UNITS {
        return;
    }
    let (fp, ip) = (f.as_mut_ptr(), i.as_mut_ptr());
    let mut pc = part.start;
    while let Some(v) = code.ops[..part.end].get(pc) {
        pc += 1;
        let (d, a, b, c) = (
            usize::from(v.d) * UNITS,
            usize::from(v.a) * UNITS,
            usize::from(v.b) * UNITS,
            usize::from(v.c) * UNITS,
        );
        // SAFETY: for all of these macros, registers are in bounds by the check above, `u < units <= UNITS`, and each step reads its whole operands by value before it writes, so source and destination may coincide.
        macro_rules! on {
            ($dst:ident, |$x:ident: $xs:ident| $e:expr) => {
                for u in 0..units {
                    unsafe {
                        let $x = *$xs.add(a + u);
                        *$dst.add(d + u) = std::array::from_fn(|k| {
                            let $x = $x[k];
                            $e
                        });
                    }
                }
            };
            ($dst:ident, |$x:ident: $xs:ident, $y:ident: $ys:ident| $e:expr) => {
                for u in 0..units {
                    unsafe {
                        let ($x, $y) = (*$xs.add(a + u), *$ys.add(b + u));
                        *$dst.add(d + u) = std::array::from_fn(|k| {
                            let ($x, $y) = ($x[k], $y[k]);
                            $e
                        });
                    }
                }
            };
            ($dst:ident, |$x:ident: $xs:ident, $y:ident: $ys:ident, $z:ident: $zs:ident| $e:expr) => {
                for u in 0..units {
                    unsafe {
                        let ($x, $y, $z) = (*$xs.add(a + u), *$ys.add(b + u), *$zs.add(c + u));
                        *$dst.add(d + u) = std::array::from_fn(|k| {
                            let ($x, $y, $z) = ($x[k], $y[k], $z[k]);
                            $e
                        });
                    }
                }
            };
        }
        macro_rules! whole {
            (|$x:ident| $e:expr) => {
                for u in 0..units {
                    unsafe {
                        let $x = *ip.add(a + u);
                        *ip.add(d + u) = $e;
                    }
                }
            };
            (|$x:ident, $y:ident| $e:expr) => {
                for u in 0..units {
                    unsafe {
                        let ($x, $y) = (*ip.add(a + u), *ip.add(b + u));
                        *ip.add(d + u) = $e;
                    }
                }
            };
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
            V::SinF => {
                for u in 0..units {
                    unsafe {
                        *fp.add(d + u) = sin_lanes(&*fp.add(a + u));
                    }
                }
            }
            V::CosF => {
                for u in 0..units {
                    unsafe {
                        *fp.add(d + u) = cos_lanes(&*fp.add(a + u));
                    }
                }
            }
            V::AtanF => on!(fp, |x: fp, y: fp| atan_deg(x, y)),
            V::ExpF => on!(fp, |x: fp, y: fp| {
                let r = x.powf(y);
                if r.is_nan() { 1.0 } else { r }
            }),
            V::LnF => on!(fp, |x: fp| if x < 0.0 {
                1.0
            } else if x == 0.0 {
                -f64::MAX
            } else {
                x.ln()
            }),
            V::LogF => on!(fp, |x: fp| if x < 0.0 {
                1.0
            } else if x == 0.0 {
                -f64::MAX
            } else {
                x.log10()
            }),
            V::MulAddF => on!(fp, |x: fp, y: fp, z: fp| x * y + z),
            V::MulSubF => on!(fp, |x: fp, y: fp, z: fp| x * y - z),
            V::SubMulF => on!(fp, |x: fp, y: fp, z: fp| z - x * y),
            V::AddAddF => on!(fp, |x: fp, y: fp, z: fp| (x + y) + z),
            V::MovF => on!(fp, |x: fp| x),
            V::ConstF => {
                let x = code.reals[k as usize];
                for u in 0..units {
                    unsafe {
                        *fp.add(d + u) = [x; 8];
                    }
                }
            }
            V::SelF => on!(fp, |x: ip, y: fp, z: fp| if x != 0 { y } else { z }),
            V::ToReal => on!(fp, |x: ip| f64::from(x)),
            V::Cvi => on!(ip, |x: fp| x as i32),
            V::TrapF => {
                for u in 0..units {
                    unsafe {
                        let x = *fp.add(a + u);
                        trap[u] = std::array::from_fn(|k| trap[u][k] | mask(!x[k].is_finite()));
                    }
                }
            }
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
            V::MulKAddK => {
                let k2 = v.k2;
                on!(ip, |x: ip| x.wrapping_mul(k).wrapping_add(k2))
            }
            V::MulAddI => on!(ip, |x: ip, y: ip, z: ip| x.wrapping_mul(y).wrapping_add(z)),
            V::AddModK => {
                whole!(|x, y| modulo(std::array::from_fn(|k| x[k].wrapping_add(y[k])), v))
            }
            V::AddAndK => on!(ip, |x: ip, y: ip| x.wrapping_add(y) & k),
            V::XorAndK => on!(ip, |x: ip, y: ip| (x ^ y) & k),
            V::MovI => on!(ip, |x: ip| x),
            V::ConstI => {
                for u in 0..units {
                    unsafe {
                        *ip.add(d + u) = [k; 8];
                    }
                }
            }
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
