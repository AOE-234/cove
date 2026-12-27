//! What the reader can choose. The defaults look at the picture and decide.

/// What kind of picture this is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Mode {
    /// Tell print from photographs, part by part.
    #[default]
    Auto,
    /// Treat everything as print: clean paper, crisp ink.
    Document,
    /// Keep every texture and shade.
    Photo,
    /// Look harder for the trace of a shaken camera.
    Motion,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Strength {
    Subtle,
    #[default]
    Standard,
    Strong,
    Max,
}

impl Strength {
    /// How much wider than measured the blur is taken to be, what an edge
    /// costs, and how far pale thin strokes are brought to the depth of ink.
    pub(crate) fn push(self) -> [f32; 3] {
        match self {
            Self::Subtle => [0.8, 1.6, 0.],
            Self::Standard => [1., 1., 0.],
            Self::Strong => [1.06, 0.7, 0.6],
            Self::Max => [1.12, 0.45, 1.2],
        }
    }
}

/// How many pixels each original pixel becomes, along each side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Upscale {
    #[default]
    Auto,
    One,
    Two,
    Four,
}

/// Something Cove decides by itself unless told to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Choice {
    #[default]
    Auto,
    On,
    Off,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Settings {
    pub mode: Mode,
    pub strength: Strength,
    pub upscale: Upscale,
    /// Take out compression marks, print screens and grain.
    pub clean: Choice,
    /// Redraw faint pencil on evenly lit paper.
    pub rescue: Choice,
}

/// The largest picture made without being asked for a certain size.
const USUAL: usize = 9_000_000;
/// The largest one made at all: 144 MB of color.
const MOST: usize = 48_000_000;

impl Settings {
    /// 1, 2 or 4 times as fine: what was asked for, or `auto` rounded up,
    /// less if the result would be too large.
    pub fn scale(self, w: usize, h: usize, auto: usize) -> usize {
        let (mut scale, most) = match self.upscale {
            Upscale::Auto => (auto.clamp(1, 4).next_power_of_two(), USUAL),
            Upscale::One => (1, MOST),
            Upscale::Two => (2, MOST),
            Upscale::Four => (4, MOST),
        };
        while scale > 1 && (w * h * scale * scale > most || w.max(h) * scale > 16_384) {
            scale /= 2;
        }
        scale
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_follows_the_request_within_memory() {
        let auto = Settings::default();
        assert_eq!(auto.scale(300, 200, 3), 4);
        assert_eq!(
            auto.scale(935, 1210, 3),
            2,
            "a page stays under the usual size"
        );
        assert_eq!(auto.scale(2550, 3300, 2), 1);
        let four = Settings {
            upscale: Upscale::Four,
            ..auto
        };
        assert_eq!(four.scale(935, 1210, 1), 4);
        assert_eq!(
            four.scale(2550, 3300, 1),
            2,
            "never more than memory allows"
        );
        assert_eq!(four.scale(9000, 10, 1), 1);
    }
}
