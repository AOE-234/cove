pub type Palette = [[u8; 4]; 256];

const fn palette(page: [u8; 3], ink: [u8; 3]) -> Palette {
    let mut out = [[255; 4]; 256];
    let mut level = 0;
    while level < 256 {
        let mut channel = 0;
        while channel < 3 {
            out[level][channel] =
                ((ink[channel] as usize * (255 - level) + page[channel] as usize * level + 127)
                    / 255) as u8;
            channel += 1;
        }
        level += 1;
    }
    out
}

pub const NIGHT: Palette = palette([21, 27, 36], [231, 237, 243]);
const HEARTH: Palette = palette([43, 38, 34], [238, 222, 193]);

/// One choice per open document. Independent of the app's color scheme.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum PaperMode {
    #[default]
    Original,
    Night,
    Hearth,
}

impl PaperMode {
    pub fn tones(self) -> Option<&'static Palette> {
        match self {
            Self::Original => None,
            Self::Night => Some(&NIGHT),
            Self::Hearth => Some(&HEARTH),
        }
    }

    pub fn page(self) -> [u8; 4] {
        self.tones().map_or([255; 4], |tones| tones[255])
    }
}
