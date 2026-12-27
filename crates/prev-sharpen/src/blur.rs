use std::f32::consts::PI;

/// How each point was spread: a round blur, and a straight shake if any.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Blur {
    pub sigma: f32,
    /// Length in pixels and direction in degrees, anticlockwise.
    pub shake: Option<(f32, f32)>,
}

impl Blur {
    /// How far, in pixels, one point still matters.
    pub fn reach(self) -> f32 {
        3. * self.sigma + self.shake.map_or(0., |(length, _)| length / 2.)
    }

    /// The share of a wave of `fx`, `fy` turns per pixel that remains.
    pub fn response(self, fx: f32, fy: f32) -> f32 {
        let round = (-2. * PI * PI * self.sigma * self.sigma * (fx * fx + fy * fy)).exp();
        let Some((length, angle)) = self.shake else {
            return round;
        };
        let (s, c) = angle.to_radians().sin_cos();
        let t = PI * length * (fx * c - fy * s);
        round * if t.abs() < 1e-4 { 1. } else { t.sin() / t }
    }
}
