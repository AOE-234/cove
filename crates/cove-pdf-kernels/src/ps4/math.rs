//! Sine and cosine of an angle in degrees. Reducing in degrees is exact, so large angles lose nothing, and the
//! same code runs for one value and for a whole lane, which keeps every evaluator bit-identical.
//!
//! Below `EXACT`, `x - 180 n` is exact in a double. Sine is its odd Taylor polynomial up to x^21, whose next term
//! is under 2e-18 on [-pi/2, pi/2].

const DEG: f64 = std::f64::consts::PI / 180.0;
const EXACT: f64 = (1u64 << 45) as f64;

#[inline(always)]
fn sin_poly(x: f64) -> f64 {
    const C: [f64; 10] = [
        1.0 / 51090942171709440000.0,
        -1.0 / 121645100408832000.0,
        1.0 / 355687428096000.0,
        -1.0 / 1307674368000.0,
        1.0 / 6227020800.0,
        -1.0 / 39916800.0,
        1.0 / 362880.0,
        -1.0 / 5040.0,
        1.0 / 120.0,
        -1.0 / 6.0,
    ];
    let z = x * x;
    let mut p = C[0];
    let mut i = 1;
    while i < 10 {
        p = p.mul_add(z, C[i]);
        i += 1;
    }
    (p * z).mul_add(x, x)
}

#[inline(always)]
fn folded(r: f64, n: f64) -> f64 {
    let half = n * 0.5;
    let s = sin_poly(r * DEG);
    if half == half.floor() { s } else { -s }
}

#[inline(always)]
fn sin_near(x: f64) -> f64 {
    let n = (x * (1.0 / 180.0)).round_ties_even();
    folded(n.mul_add(-180.0, x), n)
}

#[inline(always)]
fn cos_near(x: f64) -> f64 {
    let n = x.mul_add(1.0 / 180.0, 0.5).round_ties_even();
    folded(n.mul_add(-180.0, x) + 90.0, n)
}

pub fn sin_deg(x: f64) -> f64 {
    sin_near(if x.abs() < EXACT { x } else { x % 360.0 })
}

pub fn cos_deg(x: f64) -> f64 {
    cos_near(if x.abs() < EXACT { x } else { x % 360.0 })
}

pub fn sin_lanes(x: &[f64; 8]) -> [f64; 8] {
    if x.iter().all(|v| v.abs() < EXACT) {
        x.map(sin_near)
    } else {
        x.map(sin_deg)
    }
}

pub fn cos_lanes(x: &[f64; 8]) -> [f64; 8] {
    if x.iter().all(|v| v.abs() < EXACT) {
        x.map(cos_near)
    } else {
        x.map(cos_deg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_library_and_the_exact_angles() {
        for i in -4000..4000 {
            let x = f64::from(i) * 0.37;
            assert!((sin_deg(x) - x.to_radians().sin()).abs() < 4e-15, "sin {x}");
            assert!((cos_deg(x) - x.to_radians().cos()).abs() < 4e-15, "cos {x}");
        }
        assert_eq!(
            [
                sin_deg(180.0),
                sin_deg(90.0),
                cos_deg(90.0),
                cos_deg(180.0),
                sin_deg(-270.0)
            ],
            [0.0, 1.0, 0.0, -1.0, 1.0]
        );
        assert_eq!(sin_deg(360.0 * 1e12 + 90.0), 1.0);
        assert!(sin_deg(f64::INFINITY).is_nan());
    }
}
