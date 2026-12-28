//! Blend modes and compositing (ISO 32000 §11.3) on premultiplied colours.
//!
//! ClipColor works from the colour as it comes in, for both of its cases.

/// Red, green, blue and alpha, the colours multiplied by the alpha.
pub type Rgba = [f32; 4];

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Blend {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

impl Blend {
    pub fn named(name: &[u8]) -> Option<Self> {
        Some(match name {
            b"Normal" | b"Compatible" => Self::Normal,
            b"Multiply" => Self::Multiply,
            b"Screen" => Self::Screen,
            b"Overlay" => Self::Overlay,
            b"Darken" => Self::Darken,
            b"Lighten" => Self::Lighten,
            b"ColorDodge" => Self::ColorDodge,
            b"ColorBurn" => Self::ColorBurn,
            b"HardLight" => Self::HardLight,
            b"SoftLight" => Self::SoftLight,
            b"Difference" => Self::Difference,
            b"Exclusion" => Self::Exclusion,
            b"Hue" => Self::Hue,
            b"Saturation" => Self::Saturation,
            b"Color" => Self::Color,
            b"Luminosity" => Self::Luminosity,
            _ => return None,
        })
    }

    /// The blend function `B(backdrop, source)` on plain (not premultiplied) colours.
    #[inline]
    pub fn mix(self, b: [f32; 3], s: [f32; 3]) -> [f32; 3] {
        let each = |f: fn(f32, f32) -> f32| [f(b[0], s[0]), f(b[1], s[1]), f(b[2], s[2])];
        let hard = |b: f32, s: f32| {
            if s <= 0.5 {
                2.0 * b * s
            } else {
                screen(b, 2.0 * s - 1.0)
            }
        };
        match self {
            Self::Normal => s,
            Self::Multiply => each(|b, s| b * s),
            Self::Screen => each(screen),
            Self::Overlay => [hard(s[0], b[0]), hard(s[1], b[1]), hard(s[2], b[2])],
            Self::Darken => each(f32::min),
            Self::Lighten => each(f32::max),
            Self::ColorDodge => each(|b, s| {
                if b == 0.0 {
                    0.0
                } else if b >= 1.0 - s {
                    1.0
                } else {
                    b / (1.0 - s)
                }
            }),
            Self::ColorBurn => each(|b, s| {
                if b >= 1.0 {
                    1.0
                } else if 1.0 - b >= s {
                    0.0
                } else {
                    1.0 - (1.0 - b) / s
                }
            }),
            Self::HardLight => [hard(b[0], s[0]), hard(b[1], s[1]), hard(b[2], s[2])],
            Self::SoftLight => each(|b, s| {
                if s <= 0.5 {
                    b - (1.0 - 2.0 * s) * b * (1.0 - b)
                } else {
                    let d = if b <= 0.25 {
                        ((16.0 * b - 12.0) * b + 4.0) * b
                    } else {
                        b.sqrt()
                    };
                    b + (2.0 * s - 1.0) * (d - b)
                }
            }),
            Self::Difference => each(|b, s| (b - s).abs()),
            Self::Exclusion => each(|b, s| b + s - 2.0 * b * s),
            Self::Hue => set_lum(set_sat(s, sat(b)), lum(b)),
            Self::Saturation => set_lum(set_sat(b, sat(s)), lum(b)),
            Self::Color => set_lum(s, lum(b)),
            Self::Luminosity => set_lum(b, lum(s)),
        }
    }

    /// Puts `s` over `b`: `(1 - as) ab Cb + (1 - ab) as Cs + ab as B(Cb, Cs)`.
    #[inline]
    pub fn over(self, b: Rgba, s: Rgba) -> Rgba {
        let (ab, sa) = (b[3], s[3]);
        if self == Self::Normal || ab == 0.0 || sa == 0.0 {
            let k = 1.0 - sa;
            return [
                s[0] + b[0] * k,
                s[1] + b[1] * k,
                s[2] + b[2] * k,
                sa + ab * k,
            ];
        }
        let m = self.mix(
            [b[0] / ab, b[1] / ab, b[2] / ab],
            [s[0] / sa, s[1] / sa, s[2] / sa],
        );
        let (kb, ks, km) = (1.0 - sa, 1.0 - ab, ab * sa);
        [
            b[0] * kb + s[0] * ks + m[0] * km,
            b[1] * kb + s[1] * ks + m[1] * km,
            b[2] * kb + s[2] * ks + m[2] * km,
            sa + ab * kb,
        ]
    }
}

fn screen(b: f32, s: f32) -> f32 {
    b + s - b * s
}

pub fn lum(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

fn sat(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

fn set_lum(c: [f32; 3], l: f32) -> [f32; 3] {
    let d = l - lum(c);
    let c = c.map(|v| v + d);
    let (l, n, x) = (lum(c), c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    let c = if n < 0.0 {
        c.map(|v| l + (v - l) * l / (l - n))
    } else {
        c
    };
    if x > 1.0 {
        c.map(|v| l + (v - l) * (1.0 - l) / (x - l))
    } else {
        c
    }
}

fn set_sat(c: [f32; 3], s: f32) -> [f32; 3] {
    let (n, x) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    if x > n {
        c.map(|v| (v - n) * s / (x - n))
    } else {
        [0.0; 3]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_rng::Rng;

    const ALL: [Blend; 16] = [
        Blend::Normal,
        Blend::Multiply,
        Blend::Screen,
        Blend::Overlay,
        Blend::Darken,
        Blend::Lighten,
        Blend::ColorDodge,
        Blend::ColorBurn,
        Blend::HardLight,
        Blend::SoftLight,
        Blend::Difference,
        Blend::Exclusion,
        Blend::Hue,
        Blend::Saturation,
        Blend::Color,
        Blend::Luminosity,
    ];

    #[test]
    fn compositing_follows_the_specification() {
        let mut rng = Rng::new(2);
        for i in 0..4000 {
            let mode = ALL[i % 16];
            let mut c = || [rng.unit() as f32, rng.unit() as f32, rng.unit() as f32];
            let (cb, cs) = (c(), c());
            let (ab, sa) = (rng.unit() as f32, rng.unit() as f32);
            let pre = |c: [f32; 3], a: f32| [c[0] * a, c[1] * a, c[2] * a, a];
            let got = mode.over(pre(cb, ab), pre(cs, sa));
            let ar = ab + sa - ab * sa;
            let m = mode.mix(cb, cs);
            assert!((got[3] - ar).abs() < 1e-5);
            for k in 0..3 {
                let cr = (1.0 - sa / ar) * cb[k] + sa / ar * ((1.0 - ab) * cs[k] + ab * m[k]);
                assert!((got[k] - cr * ar).abs() < 1e-4, "{mode:?}");
                assert!(
                    (-1e-4..=1.0001).contains(&m[k]),
                    "{mode:?} leaves the range: {m:?}"
                );
            }
        }
    }

    #[test]
    fn known_blends() {
        let (b, s) = ([0.25, 0.5, 1.0], [0.5, 0.5, 0.0]);
        assert_eq!(Blend::Multiply.mix(b, s), [0.125, 0.25, 0.0]);
        assert_eq!(Blend::Difference.mix(b, s), [0.25, 0.0, 1.0]);
        assert_eq!(Blend::ColorDodge.mix(b, s), [0.5, 1.0, 1.0]);
        assert_eq!(Blend::ColorBurn.mix(b, s), [0.0, 0.0, 1.0]);
        assert!((lum(Blend::Luminosity.mix(b, s)) - lum(s)).abs() < 1e-6);
        assert_eq!(Blend::named(b"Hue"), Some(Blend::Hue));
        assert_eq!(Blend::named(b"Nope"), None);
    }
}
