//! Material 3 color roles, generated from a seed color with
//! material-color-utilities, and the iced theme built from them.

use std::cell::RefCell;

use iced::theme::palette::{self, Extended, Pair};
use iced::{Color, Theme};
use material_colors::color::Argb;
use material_colors::dynamic_color::{DynamicScheme, Variant};
use material_colors::palette::TonalPalette;

/// How far the surfaces' hue turns from the seed's, toward yellow.
const CREAM_TURN: f64 = 30.0;
/// How much color the surfaces carry.
const CREAM_CHROMA: f64 = 10.0;

/// A neutral blue, for apps without a seed of their own.
pub const DEFAULT_SEED: Color = Color::from_rgb8(0x2f, 0x6f, 0xde);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scheme {
    pub dark: bool,
    pub primary: Color,
    pub on_primary: Color,
    pub primary_container: Color,
    pub on_primary_container: Color,
    pub inverse_primary: Color,
    pub secondary: Color,
    pub on_secondary: Color,
    pub secondary_container: Color,
    pub on_secondary_container: Color,
    pub tertiary: Color,
    pub on_tertiary: Color,
    pub tertiary_container: Color,
    pub on_tertiary_container: Color,
    pub error: Color,
    pub on_error: Color,
    pub error_container: Color,
    pub on_error_container: Color,
    pub surface: Color,
    pub surface_dim: Color,
    pub surface_bright: Color,
    pub surface_container_lowest: Color,
    pub surface_container_low: Color,
    pub surface_container: Color,
    pub surface_container_high: Color,
    pub surface_container_highest: Color,
    pub on_surface: Color,
    pub on_surface_variant: Color,
    pub outline: Color,
    pub outline_variant: Color,
    pub inverse_surface: Color,
    pub inverse_on_surface: Color,
    pub scrim: Color,
    pub shadow: Color,
    /// The window's own chrome: its toolbars, side panels, menus and
    /// dialogs. On Windows and macOS, the system's title bar color, so
    /// the app's bars run on from it; elsewhere the container tone.
    pub chrome: Color,
    /// Filled buttons' background and text; the accent's own colors
    /// unless a warm theme gives them a paler fill.
    pub filled: Color,
    pub on_filled: Color,
}

/// A light warm theme: page, bars, button fill and accent (text, links,
/// outlines), picked by hand to sit lighter and calmer than the logo.
struct Warm {
    page: Color,
    bars: Color,
    fill: Color,
    accent: Color,
    /// Text and icons on fills and selected tools.
    on_fill: Color,
    /// Search and other fields: a shade lighter than the bars, so they
    /// recede rather than stand out.
    field: Color,
}

const fn rgb(red: u8, green: u8, blue: u8) -> Color {
    Color::from_rgb8(red, green, blue)
}

pub const COVE_SEED: Color = rgb(0xB8, 0x57, 0x3B);

const APRICOT: Warm = Warm {
    page: rgb(0xFF, 0xFA, 0xF4),
    bars: rgb(0xFC, 0xEF, 0xE2),
    fill: rgb(0xFF, 0xE3, 0xCC),
    accent: rgb(0x9C, 0x53, 0x26),
    on_fill: rgb(0x9C, 0x53, 0x26),
    field: rgb(0xFF, 0xE3, 0xCC),
};

/// Clean Apple/Codex-grade neutral stone chrome with restrained terracotta
/// accents: cool-neutral desk, crisp light bar, zero salmon or cream wash.
const SAND: Warm = Warm {
    page: rgb(0xF2, 0xF3, 0xF5),
    bars: rgb(0xF7, 0xF8, 0xF9),
    fill: rgb(0xE5, 0xE7, 0xEB),
    accent: rgb(0xA6, 0x46, 0x2B),
    on_fill: rgb(0x9E, 0x42, 0x29),
    field: rgb(0xEC, 0xEE, 0xF0),
};

/// Clean macOS graphite dark mode with restrained warm terracotta punctuation.
const DUSK: Warm = Warm {
    page: rgb(0x1A, 0x1B, 0x1D),
    bars: rgb(0x22, 0x23, 0x26),
    fill: rgb(0x36, 0x39, 0x3F),
    accent: rgb(0xE8, 0x8B, 0x6D),
    on_fill: rgb(0xE8, 0x8B, 0x6D),
    field: rgb(0x31, 0x33, 0x38),
};

/// The warm theme for light mode: sand and terracotta, or apricot cream
/// with `PREV_THEME=apricot`.
fn warm() -> &'static Warm {
    match std::env::var("PREV_THEME").as_deref() {
        Ok("apricot") => &APRICOT,
        _ => &SAND,
    }
}

/// The system's title bar color, in light or dark: Windows 11's, and the
/// window background macOS draws its title bar from. `None` where the
/// theme has the say.
fn system_chrome(dark: bool) -> Option<Color> {
    if cfg!(windows) {
        Some(if dark {
            Color::from_rgb8(0x20, 0x20, 0x20)
        } else {
            Color::from_rgb8(0xf3, 0xf3, 0xf3)
        })
    } else if cfg!(target_os = "macos") {
        Some(if dark {
            Color::from_rgb8(0x1e, 0x1e, 0x1e)
        } else {
            Color::from_rgb8(0xec, 0xec, 0xec)
        })
    } else {
        None
    }
}

/// How much white a light scheme's accent takes on, and how much of its
/// color it keeps, so it sits lighter and calmer than the seed.
const SOFTEN_WHITE: f32 = 0.55;
const SOFTEN_GREY: f32 = 0.03;

fn soften(seed: Color) -> Color {
    let grey = 0.299 * seed.r + 0.587 * seed.g + 0.114 * seed.b;
    let mix = |c: f32| {
        let muted = c + (grey - c) * SOFTEN_GREY;
        muted + (1.0 - muted) * SOFTEN_WHITE
    };
    Color::from_rgb(mix(seed.r), mix(seed.g), mix(seed.b))
}

fn color(argb: Argb) -> Color {
    Color::from_rgba8(
        argb.red,
        argb.green,
        argb.blue,
        f32::from(argb.alpha) / 255.0,
    )
}

fn argb(color: Color) -> Argb {
    let [red, green, blue, _] = color.into_rgba8();
    Argb::new(255, red, green, blue)
}

impl Scheme {
    pub fn new(seed: Color, dark: bool, cove: bool) -> Self {
        let seed = if cove { COVE_SEED } else { seed };
        // A grey seed has no hue to build a tonal scheme from; it gets a
        // monochrome one rather than an arbitrary tint.
        let [red, green, blue, _] = seed.into_rgba8();
        let grey = red.max(green).max(blue) - red.min(green).min(blue) <= 8;
        let variant = if grey {
            Variant::Monochrome
        } else {
            // The seed's own color, as vivid as chosen, with surfaces
            // tinted toward it (cream for a coral seed), not near grey.
            Variant::Fidelity
        };
        let mut scheme = DynamicScheme::by_variant(argb(seed), &variant, dark, None);
        if !grey {
            // Surfaces in a warm cream: the seed's hue turned toward peach,
            // with enough color to read as cream, not grey or pink.
            let hue = (scheme.source_color_hct.get_hue() + CREAM_TURN).rem_euclid(360.0);
            scheme.neutral_palette = TonalPalette::from_hue_and_chroma(hue, CREAM_CHROMA);
            scheme.neutral_variant_palette =
                TonalPalette::from_hue_and_chroma(hue, CREAM_CHROMA + 4.0);
        }
        let mut this = Self {
            dark,
            // In light mode a softer, lighter take on the seed, so the
            // app's color stays quieter than the logo it comes from, with
            // dark text that stays readable on it.
            primary: if grey || dark {
                color(scheme.primary())
            } else {
                soften(seed)
            },
            on_primary: if grey || dark {
                color(scheme.on_primary())
            } else {
                color(scheme.on_primary_container())
            },
            primary_container: color(scheme.primary_container()),
            on_primary_container: color(scheme.on_primary_container()),
            inverse_primary: color(scheme.inverse_primary()),
            secondary: color(scheme.secondary()),
            on_secondary: color(scheme.on_secondary()),
            secondary_container: color(scheme.secondary_container()),
            on_secondary_container: color(scheme.on_secondary_container()),
            tertiary: color(scheme.tertiary()),
            on_tertiary: color(scheme.on_tertiary()),
            tertiary_container: color(scheme.tertiary_container()),
            on_tertiary_container: color(scheme.on_tertiary_container()),
            error: color(scheme.error()),
            on_error: color(scheme.on_error()),
            error_container: color(scheme.error_container()),
            on_error_container: color(scheme.on_error_container()),
            surface: color(scheme.surface()),
            surface_dim: color(scheme.surface_dim()),
            surface_bright: color(scheme.surface_bright()),
            surface_container_lowest: color(scheme.surface_container_lowest()),
            surface_container_low: color(scheme.surface_container_low()),
            surface_container: color(scheme.surface_container()),
            surface_container_high: color(scheme.surface_container_high()),
            surface_container_highest: color(scheme.surface_container_highest()),
            on_surface: color(scheme.on_surface()),
            on_surface_variant: color(scheme.on_surface_variant()),
            outline: color(scheme.outline()),
            outline_variant: color(scheme.outline_variant()),
            inverse_surface: color(scheme.inverse_surface()),
            inverse_on_surface: color(scheme.inverse_on_surface()),
            scrim: color(scheme.scrim()),
            shadow: color(scheme.shadow()),
            // The bars in the scheme's own tint, under the transparent
            // title bar, so the whole window carries the seed's warmth.
            chrome: if grey {
                system_chrome(dark).unwrap_or_else(|| color(scheme.surface_container()))
            } else {
                color(scheme.surface_container())
            },
            filled: color(scheme.primary()),
            on_filled: color(scheme.on_primary()),
        };
        if cove {
            let warm = if dark { &DUSK } else { warm() };
            this.primary = warm.accent;
            this.on_primary = if dark {
                rgb(0x1A, 0x1B, 0x1D)
            } else {
                Color::WHITE
            };
            this.filled = warm.fill;
            this.on_filled = warm.on_fill;
            this.primary_container = warm.fill;
            this.on_primary_container = warm.on_fill;
            this.secondary_container = warm.fill;
            this.on_secondary_container = warm.on_fill;
            this.surface_container_highest = warm.field;
            this.surface = warm.page;
            this.surface_bright = warm.page;
            this.surface_container_lowest = warm.page;
            this.chrome = warm.bars;
            this.surface_container = warm.bars;
            if dark {
                this.surface_container_low = rgb(0x1E, 0x1F, 0x22);
                this.surface_container_high = rgb(0x2B, 0x2D, 0x31);
                this.on_surface = rgb(0xF2, 0xF3, 0xF5);
                this.on_surface_variant = rgb(0xA4, 0xA9, 0xB4);
                this.outline = rgb(0x5B, 0x5F, 0x68);
                this.outline_variant = rgb(0x3B, 0x3E, 0x45);
            } else {
                this.surface_container_low = rgb(0xFB, 0xFA, 0xF8);
                this.surface_container_high = Color::WHITE;
                this.on_surface = rgb(0x1C, 0x1E, 0x21);
                this.on_surface_variant = rgb(0x5A, 0x60, 0x69);
                this.outline = rgb(0xB8, 0xBD, 0xC5);
                this.outline_variant = rgb(0xDF, 0xE1, 0xE5);
            }
        }
        this
    }

    /// The scheme a theme was built from. Themes not made by [`theme`]
    /// get a scheme seeded from their primary color.
    pub fn of(theme: &Theme) -> Self {
        let palette = theme.palette();
        let key = key(&palette);
        SCHEMES.with_borrow_mut(|schemes| {
            if let Some((_, scheme)) = schemes.iter().find(|(known, _)| *known == key) {
                return *scheme;
            }
            let scheme = Self::new(palette.primary, theme.extended_palette().is_dark, false);
            remember(schemes, key, scheme);
            scheme
        })
    }

    fn palette(&self) -> iced::theme::Palette {
        iced::theme::Palette {
            background: self.surface,
            text: self.on_surface,
            primary: self.primary,
            success: if self.dark {
                Color::from_rgb8(0x8c, 0xd5, 0x8f)
            } else {
                Color::from_rgb8(0x2e, 0x6b, 0x30)
            },
            warning: if self.dark {
                Color::from_rgb8(0xef, 0xc2, 0x6a)
            } else {
                Color::from_rgb8(0x7a, 0x59, 0x00)
            },
            danger: self.error,
        }
    }

    /// iced's own widgets read the extended palette; map it onto M3 roles.
    fn extended(&self) -> Extended {
        let pair = Pair::new;
        let base = self.palette();
        let generated = Extended::generate(base);
        Extended {
            background: palette::Background {
                base: pair(self.surface, self.on_surface),
                weakest: pair(self.surface_container_lowest, self.on_surface),
                weaker: pair(self.surface_container_low, self.on_surface),
                weak: pair(self.surface_container, self.on_surface),
                neutral: pair(self.surface_container_high, self.on_surface),
                strong: pair(self.surface_container_highest, self.on_surface),
                stronger: pair(self.outline_variant, self.on_surface),
                strongest: pair(self.outline, self.surface),
            },
            primary: palette::Primary {
                base: pair(self.primary, self.on_primary),
                weak: pair(self.primary_container, self.on_primary_container),
                strong: pair(self.on_primary_container, self.primary_container),
            },
            secondary: palette::Secondary {
                base: pair(self.secondary_container, self.on_secondary_container),
                weak: pair(self.surface_container_high, self.on_surface),
                strong: pair(self.secondary, self.on_secondary),
            },
            danger: palette::Danger {
                base: pair(self.error, self.on_error),
                weak: pair(self.error_container, self.on_error_container),
                strong: pair(self.on_error_container, self.error_container),
            },
            is_dark: self.dark,
            ..generated
        }
    }
}

type Key = [u32; 6];

fn key(palette: &iced::theme::Palette) -> Key {
    let bits = |color: Color| u32::from_be_bytes(color.into_rgba8());
    [
        bits(palette.background),
        bits(palette.text),
        bits(palette.primary),
        bits(palette.success),
        bits(palette.warning),
        bits(palette.danger),
    ]
}

thread_local! {
    static SCHEMES: RefCell<Vec<(Key, Scheme)>> = const { RefCell::new(Vec::new()) };
}

/// Theme changes are rare, so a handful of entries is plenty.
const REMEMBERED: usize = 8;

fn remember(schemes: &mut Vec<(Key, Scheme)>, key: Key, scheme: Scheme) {
    if schemes.len() >= REMEMBERED {
        schemes.remove(0);
    }
    schemes.push((key, scheme));
}

/// An iced theme whose colors come from the M3 scheme for `seed`.
pub fn theme(name: String, seed: Color, dark: bool, cove: bool) -> Theme {
    let scheme = Scheme::new(seed, dark, cove);
    let palette = scheme.palette();
    SCHEMES.with_borrow_mut(|schemes| {
        let key = key(&palette);
        if !schemes.iter().any(|(known, _)| *known == key) {
            remember(schemes, key, scheme);
        }
    });
    Theme::custom_with_fn(name, palette, move |_| scheme.extended())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(color: Color) -> f32 {
        0.2126 * color.r + 0.7152 * color.g + 0.0722 * color.b
    }

    #[test]
    fn light_and_dark_surfaces() {
        let light = Scheme::new(DEFAULT_SEED, false, false);
        let dark = Scheme::new(DEFAULT_SEED, true, false);
        assert!(luminance(light.surface) > 0.8);
        assert!(luminance(dark.surface) < 0.1);
        assert!(luminance(light.on_surface) < 0.2);
        assert!(luminance(dark.on_surface) > 0.7);
        // Containers step away from the surface in order.
        let steps = [
            light.surface_container_lowest,
            light.surface_container_low,
            light.surface_container,
            light.surface_container_high,
            light.surface_container_highest,
        ];
        assert!(
            steps
                .windows(2)
                .all(|pair| luminance(pair[0]) >= luminance(pair[1]))
        );
    }

    #[test]
    fn cove_palette_uses_neutral_surfaces_with_terracotta_accent_and_ignores_seed() {
        let dark = Scheme::new(DEFAULT_SEED, true, true);
        assert_eq!(dark, Scheme::new(Color::BLACK, true, true));
        assert_eq!(dark.surface, rgb(0x1A, 0x1B, 0x1D));
        assert_eq!(dark.surface_container, rgb(0x22, 0x23, 0x26));
        assert_eq!(dark.primary, rgb(0xE8, 0x8B, 0x6D));
        assert_eq!(dark.primary_container, rgb(0x36, 0x39, 0x3F));
        assert_eq!(dark.outline_variant, rgb(0x3B, 0x3E, 0x45));
        assert_ne!(Scheme::new(DEFAULT_SEED, true, false).primary, dark.primary);

        let light = Scheme::new(DEFAULT_SEED, false, true);
        assert_eq!(light.surface, rgb(0xF2, 0xF3, 0xF5));
        assert_eq!(light.surface_container, rgb(0xF7, 0xF8, 0xF9));
        assert_eq!(light.primary, rgb(0xA6, 0x46, 0x2B));
        assert_eq!(light.primary_container, rgb(0xE5, 0xE7, 0xEB));
        assert_eq!(light.outline_variant, rgb(0xDF, 0xE1, 0xE5));
        assert_ne!(
            Scheme::new(DEFAULT_SEED, false, false).primary,
            light.primary
        );
    }

    #[test]
    fn themes_find_their_scheme() {
        let theme = theme(
            "test".into(),
            Color::from_rgb8(0xd0, 0x40, 0x40),
            true,
            false,
        );
        let scheme = Scheme::of(&theme);
        assert_eq!(
            scheme,
            Scheme::new(Color::from_rgb8(0xd0, 0x40, 0x40), true, false)
        );
        assert_eq!(theme.palette().background, scheme.surface);
        assert!(theme.extended_palette().is_dark);
    }

    #[test]
    fn other_themes_get_a_scheme() {
        let scheme = Scheme::of(&Theme::Light);
        assert!(!scheme.dark);
    }
}
