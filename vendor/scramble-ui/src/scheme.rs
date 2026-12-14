//! Color roles derived with exact WCAG 2.1 linearized luminance and Oklab
//! perceptual math, and the iced theme built from them.
//!
//! Two calm neutral families keep every window surface free of saturated washes
//! (Oklab chroma <= 0.020): warm stone for Cove, and neutral graphite for
//! System Accent and Custom colors. Every accent role (`primary`, `filled`,
//! `secondary`, `secondary_container`, `selection`) is derived from the seed so
//! text and controls meet WCAG 2.1 AA (>= 4.5:1) across Light and Dark modes.

use std::cell::{Cell, RefCell};

use iced::theme::palette::{self, Extended, Pair};
use iced::{Color, Theme};
use material_colors::color::Argb;
use material_colors::dynamic_color::{DynamicScheme, Variant};

/// A neutral blue, for apps without a seed of their own.
pub const DEFAULT_SEED: Color = Color::from_rgb8(0x2f, 0x6f, 0xde);

/// Cove's terracotta accent seed.
pub const COVE_SEED: Color = rgb(0xB8, 0x57, 0x3B);

const fn rgb(red: u8, green: u8, blue: u8) -> Color {
    Color::from_rgb8(red, green, blue)
}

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
    /// The window's own chrome: its toolbars, side panels, and Start bars.
    pub chrome: Color,
    /// Filled CTA buttons' background and text, plus hover/pressed darkened steps.
    pub filled: Color,
    pub on_filled: Color,
    pub filled_hover: Color,
    pub filled_pressed: Color,
    /// Popovers, menus, and modal sheets.
    pub menu: Color,
    /// Selected toolbar tools and chosen segment wells.
    pub tool_sel: Color,
    /// Neutral control hover fill.
    pub hover: Color,
    /// Neutral control pressed fill.
    pub pressed: Color,
    /// Tab strip and Grid/List segmented control well.
    pub tab_well: Color,
    /// Placeholders, subtitles, and shortcut hints (>= 4.5:1 on all surfaces).
    pub hint: Color,
    /// Disabled controls.
    pub disabled: Color,
    /// Text selection highlight fill (>= 7:1 with `on_surface`).
    pub selection: Color,
}

#[derive(Clone, Copy)]
struct Neutrals {
    surface: Color,
    low: Color,
    bars: Color,
    high: Color,
    menu: Color,
    field: Color,
    tool_sel: Color,
    hover: Color,
    pressed: Color,
    hairline: Color,
    outline: Color,
    tab_well: Color,
    title: Color,
    ink: Color,
    hint: Color,
    disabled: Color,
}

impl Neutrals {
    fn backgrounds(&self) -> [Color; 9] {
        [
            self.surface,
            self.low,
            self.bars,
            self.high,
            self.field,
            self.tool_sel,
            self.hover,
            self.pressed,
            self.menu,
        ]
    }
}

/// Light-mode neutral paper tone for the Cove theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CoveTone {
    /// Signature warm editorial cream (`#F6F2EC` bars / `#F2EDE6` surface).
    #[default]
    WarmCream,
    /// Lighter crisp stone (`#F9F7F4` bars / `#F4F1ED` surface).
    SoftStone,
}

const COVE_LIGHT: Neutrals = Neutrals {
    surface: rgb(0xF2, 0xED, 0xE6),
    low: rgb(0xFA, 0xF6, 0xF0),
    bars: rgb(0xF6, 0xF2, 0xEC),
    high: rgb(0xFF, 0xFF, 0xFF),
    menu: rgb(0xFF, 0xFF, 0xFF),
    field: rgb(0xEC, 0xE6, 0xDD),
    tool_sel: rgb(0xE6, 0xDF, 0xD5),
    hover: rgb(0xED, 0xE7, 0xDF),
    pressed: rgb(0xE2, 0xDB, 0xD0),
    hairline: rgb(0xE0, 0xD9, 0xCE),
    outline: rgb(0xB8, 0xAF, 0xA2),
    tab_well: rgb(0xEA, 0xE4, 0xDB),
    title: rgb(0x1F, 0x1C, 0x19),
    ink: rgb(0x58, 0x50, 0x48),
    hint: rgb(0x66, 0x5E, 0x55),
    disabled: rgb(0xA2, 0x99, 0x8E),
};

const COVE_SOFT_STONE: Neutrals = Neutrals {
    surface: rgb(0xF4, 0xF1, 0xED),
    low: rgb(0xFB, 0xF9, 0xF6),
    bars: rgb(0xF9, 0xF7, 0xF4),
    high: rgb(0xFF, 0xFF, 0xFF),
    menu: rgb(0xFF, 0xFF, 0xFF),
    field: rgb(0xED, 0xE9, 0xE3),
    tool_sel: rgb(0xE8, 0xE3, 0xDC),
    hover: rgb(0xEE, 0xEA, 0xE4),
    pressed: rgb(0xE4, 0xDE, 0xD6),
    hairline: rgb(0xE2, 0xDD, 0xD5),
    outline: rgb(0xB7, 0xB1, 0xA8),
    tab_well: rgb(0xEC, 0xE8, 0xE2),
    title: rgb(0x1F, 0x1C, 0x19),
    ink: rgb(0x57, 0x50, 0x49),
    hint: rgb(0x64, 0x5D, 0x56),
    disabled: rgb(0xA3, 0x9B, 0x92),
};

const COVE_DARK: Neutrals = Neutrals {
    surface: rgb(0x1C, 0x1A, 0x18),
    low: rgb(0x20, 0x1E, 0x1C),
    bars: rgb(0x25, 0x22, 0x20),
    high: rgb(0x2E, 0x2B, 0x28),
    menu: rgb(0x2E, 0x2B, 0x28),
    field: rgb(0x35, 0x31, 0x2E),
    tool_sel: rgb(0x3C, 0x38, 0x34),
    hover: rgb(0x35, 0x31, 0x2D),
    pressed: rgb(0x40, 0x3B, 0x37),
    hairline: rgb(0x3D, 0x39, 0x35),
    outline: rgb(0x5E, 0x57, 0x51),
    tab_well: rgb(0x17, 0x15, 0x13),
    title: rgb(0xF4, 0xF1, 0xED),
    ink: rgb(0xBA, 0xB2, 0xAA),
    hint: rgb(0xAD, 0xA5, 0x9D),
    disabled: rgb(0x65, 0x5E, 0x57),
};

const NEUTRAL_LIGHT: Neutrals = Neutrals {
    surface: rgb(0xF2, 0xF3, 0xF5),
    low: rgb(0xFB, 0xFB, 0xFC),
    bars: rgb(0xF7, 0xF8, 0xF9),
    high: rgb(0xF0, 0xF1, 0xF3),
    menu: rgb(0xFF, 0xFF, 0xFF),
    field: rgb(0xEC, 0xEE, 0xF0),
    tool_sel: rgb(0xE5, 0xE7, 0xEB),
    hover: rgb(0xE9, 0xEB, 0xEE),
    pressed: rgb(0xDC, 0xDF, 0xE4),
    hairline: rgb(0xDF, 0xE1, 0xE5),
    outline: rgb(0xB8, 0xBD, 0xC5),
    tab_well: rgb(0xE8, 0xEA, 0xED),
    title: rgb(0x1C, 0x1E, 0x21),
    ink: rgb(0x50, 0x56, 0x5F),
    hint: rgb(0x5C, 0x62, 0x6B),
    disabled: rgb(0xA3, 0xA8, 0xB0),
};

const NEUTRAL_DARK: Neutrals = Neutrals {
    surface: rgb(0x1A, 0x1B, 0x1D),
    low: rgb(0x1E, 0x1F, 0x22),
    bars: rgb(0x22, 0x23, 0x26),
    high: rgb(0x2B, 0x2D, 0x31),
    menu: rgb(0x2B, 0x2D, 0x31),
    field: rgb(0x31, 0x33, 0x38),
    tool_sel: rgb(0x36, 0x39, 0x3F),
    hover: rgb(0x33, 0x35, 0x3A),
    pressed: rgb(0x3F, 0x42, 0x48),
    hairline: rgb(0x3B, 0x3E, 0x45),
    outline: rgb(0x5B, 0x5F, 0x68),
    tab_well: rgb(0x16, 0x17, 0x19),
    title: rgb(0xF2, 0xF3, 0xF5),
    ink: rgb(0xB4, 0xB9, 0xC3),
    hint: rgb(0xA9, 0xAE, 0xB9),
    disabled: rgb(0x5E, 0x62, 0x6B),
};

fn srgb_to_linear(c: f64) -> f64 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f64) -> f64 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.0031308 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

fn wcag_luminance(c: Color) -> f64 {
    0.2126 * srgb_to_linear(f64::from(c.r))
        + 0.7152 * srgb_to_linear(f64::from(c.g))
        + 0.0722 * srgb_to_linear(f64::from(c.b))
}

pub fn contrast_ratio(a: Color, b: Color) -> f64 {
    let la = wcag_luminance(a);
    let lb = wcag_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Converts an sRGB color to Björn Ottosson's Oklab `(L, C, hue_deg)`.
pub fn oklab_lch(c: Color) -> (f64, f64, f64) {
    let r = srgb_to_linear(f64::from(c.r));
    let g = srgb_to_linear(f64::from(c.g));
    let b = srgb_to_linear(f64::from(c.b));
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    let ok_l = 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s;
    let ok_a = 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s;
    let ok_b = 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s;
    (
        ok_l,
        ok_a.hypot(ok_b),
        ok_b.atan2(ok_a).to_degrees().rem_euclid(360.0),
    )
}

/// Euclidean Oklab ΔE between two colors (used to decide whether to show the
/// readability fine-tuning hint in Settings).
pub fn oklab_delta_e(a: Color, b: Color) -> f64 {
    let (l1, c1, h1) = oklab_lch(a);
    let (l2, c2, h2) = oklab_lch(b);
    let (a1, b1) = (c1 * h1.to_radians().cos(), c1 * h1.to_radians().sin());
    let (a2, b2) = (c2 * h2.to_radians().cos(), c2 * h2.to_radians().sin());
    ((l1 - l2).powi(2) + (a1 - a2).powi(2) + (b1 - b2).powi(2)).sqrt()
}

fn linear_from_lch(ok_l: f64, chroma: f64, hue_deg: f64) -> (f64, f64, f64) {
    let rad = hue_deg.to_radians();
    let ok_a = chroma * rad.cos();
    let ok_b = chroma * rad.sin();
    let l = (ok_l + 0.3963377774 * ok_a + 0.2158037573 * ok_b).powi(3);
    let m = (ok_l - 0.1055613458 * ok_a - 0.0638541728 * ok_b).powi(3);
    let s = (ok_l - 0.0894841775 * ok_a - 1.2914855480 * ok_b).powi(3);
    let r = 4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s;
    let g = -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s;
    let b = -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s;
    (r, g, b)
}

fn in_gamut((r, g, b): (f64, f64, f64)) -> bool {
    const EPS: f64 = 1e-6;
    (-EPS..=1.0 + EPS).contains(&r)
        && (-EPS..=1.0 + EPS).contains(&g)
        && (-EPS..=1.0 + EPS).contains(&b)
}

/// Converts Oklab `(L, C, hue_deg)` to an in-gamut sRGB `Color` quantized to
/// 8-bit channels by lowering chroma in `0.001` steps until it fits in sRGB.
pub fn lch_color(ok_l: f64, mut chroma: f64, hue_deg: f64) -> Color {
    let ok_l = ok_l.clamp(0.0, 1.0);
    while chroma > 0.0 {
        let lin = linear_from_lch(ok_l, chroma, hue_deg);
        if in_gamut(lin) {
            break;
        }
        chroma -= 0.001;
    }
    let (r, g, b) = linear_from_lch(ok_l, chroma.max(0.0), hue_deg);
    let to_u8 = |x: f64| (linear_to_srgb(x) * 255.0).round().clamp(0.0, 255.0) as u8;
    Color::from_rgb8(to_u8(r), to_u8(g), to_u8(b))
}

struct AccentRoles {
    primary: Color,
    on_primary: Color,
    filled: Color,
    on_filled: Color,
    filled_hover: Color,
    filled_pressed: Color,
    secondary: Color,
    on_secondary: Color,
    secondary_container: Color,
    on_secondary_container: Color,
    selection: Color,
}

fn derive_accent(seed: Color, dark: bool, cove: bool, neutrals: &Neutrals) -> AccentRoles {
    let (l0, c0, hue) = oklab_lch(seed);
    let grey = c0 < 0.015;
    let chroma = if grey { 0.0 } else { c0.min(0.20) };
    let bgs = neutrals.backgrounds();
    let min_bg_contrast = |color: Color| {
        bgs.iter()
            .map(|&bg| contrast_ratio(color, bg))
            .fold(f64::INFINITY, f64::min)
    };

    let primary = if !dark {
        let mut l = l0.min(0.62);
        while l > 0.0 && min_bg_contrast(lch_color(l, chroma, hue)) < 4.6 {
            l = (l - 0.0025).max(0.0);
        }
        lch_color(l, chroma, hue)
    } else {
        let mut l = l0.max(0.66);
        while l < 1.0 && min_bg_contrast(lch_color(l, chroma, hue)) < 4.6 {
            l = (l + 0.0025).min(1.0);
        }
        lch_color(l, chroma, hue)
    };
    let on_primary = if dark { neutrals.surface } else { Color::WHITE };

    let light_title = if cove {
        COVE_LIGHT.title
    } else {
        NEUTRAL_LIGHT.title
    };
    let mut lw = l0;
    while lw > 0.0 && contrast_ratio(Color::WHITE, lch_color(lw, chroma, hue)) < 4.6 {
        lw = (lw - 0.0025).max(0.0);
    }
    let (filled, on_filled, filled_hover, filled_pressed) = if l0 - lw <= 0.10 {
        let fill = lch_color(lw, chroma, hue);
        let hov = lch_color((lw - 0.035).max(0.0), chroma, hue);
        let prs = lch_color((lw - 0.070).max(0.0), chroma, hue);
        (fill, Color::WHITE, hov, prs)
    } else {
        let mut ld = l0;
        while ld < 1.0 && contrast_ratio(light_title, lch_color(ld, chroma, hue)) < 5.2 {
            ld = (ld + 0.0025).min(1.0);
        }
        // Ensure even the darkened pressed state clears >= 4.5:1 against dark ink.
        while ld < 1.0
            && contrast_ratio(light_title, lch_color((ld - 0.040).max(0.0), chroma, hue)) < 4.6
        {
            ld = (ld + 0.0025).min(1.0);
        }
        let fill = lch_color(ld, chroma, hue);
        let hov = lch_color((ld - 0.020).max(0.0), chroma, hue);
        let prs = lch_color((ld - 0.040).max(0.0), chroma, hue);
        (fill, light_title, hov, prs)
    };

    let (secondary, on_secondary) = if dark {
        (primary, neutrals.surface)
    } else {
        (filled, on_filled)
    };

    let (secondary_container, selection) = if !dark {
        (
            lch_color(0.935, chroma.min(0.045), hue),
            lch_color(0.885, chroma.min(0.070), hue),
        )
    } else {
        (
            lch_color(0.345, chroma.min(0.050), hue),
            lch_color(0.400, chroma.min(0.075), hue),
        )
    };

    AccentRoles {
        primary,
        on_primary,
        filled,
        on_filled,
        filled_hover,
        filled_pressed,
        secondary,
        on_secondary,
        secondary_container,
        on_secondary_container: primary,
        selection,
    }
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
        Self::new_with_tone(seed, dark, cove, CoveTone::WarmCream)
    }

    pub fn new_with_tone(seed: Color, dark: bool, cove: bool, tone: CoveTone) -> Self {
        let seed = if cove { COVE_SEED } else { seed };
        let neutrals = match (cove, dark, tone) {
            (true, false, CoveTone::WarmCream) => &COVE_LIGHT,
            (true, false, CoveTone::SoftStone) => &COVE_SOFT_STONE,
            (true, true, _) => &COVE_DARK,
            (false, false, _) => &NEUTRAL_LIGHT,
            (false, true, _) => &NEUTRAL_DARK,
        };
        let roles = derive_accent(seed, dark, cove, neutrals);

        let [red, green, blue, _] = seed.into_rgba8();
        let grey = red.max(green).max(blue) - red.min(green).min(blue) <= 8;
        let variant = if grey {
            Variant::Monochrome
        } else {
            Variant::Fidelity
        };
        let m3 = DynamicScheme::by_variant(argb(seed), &variant, dark, None);
        let error = if dark {
            rgb(0xFF, 0x8A, 0x7A)
        } else {
            rgb(0xC4, 0x28, 0x1C)
        };
        let on_error = if dark { neutrals.surface } else { Color::WHITE };

        Self {
            dark,
            primary: roles.primary,
            on_primary: roles.on_primary,
            primary_container: roles.secondary_container,
            on_primary_container: roles.primary,
            inverse_primary: color(m3.inverse_primary()),
            secondary: roles.secondary,
            on_secondary: roles.on_secondary,
            secondary_container: roles.secondary_container,
            on_secondary_container: roles.on_secondary_container,
            tertiary: color(m3.tertiary()),
            on_tertiary: color(m3.on_tertiary()),
            tertiary_container: color(m3.tertiary_container()),
            on_tertiary_container: color(m3.on_tertiary_container()),
            error,
            on_error,
            error_container: color(m3.error_container()),
            on_error_container: color(m3.on_error_container()),
            surface: neutrals.surface,
            surface_dim: neutrals.tab_well,
            surface_bright: neutrals.surface,
            surface_container_lowest: if dark {
                neutrals.tab_well
            } else {
                Color::WHITE
            },
            surface_container_low: neutrals.low,
            surface_container: neutrals.bars,
            surface_container_high: neutrals.high,
            surface_container_highest: neutrals.field,
            on_surface: neutrals.title,
            on_surface_variant: neutrals.ink,
            outline: neutrals.outline,
            outline_variant: neutrals.hairline,
            inverse_surface: if dark {
                rgb(0x31, 0x33, 0x38)
            } else {
                rgb(0x1C, 0x1E, 0x21)
            },
            inverse_on_surface: rgb(0xF7, 0xF8, 0xF9),
            scrim: color(m3.scrim()),
            shadow: color(m3.shadow()),
            chrome: neutrals.bars,
            filled: roles.filled,
            on_filled: roles.on_filled,
            filled_hover: roles.filled_hover,
            filled_pressed: roles.filled_pressed,
            menu: neutrals.menu,
            tool_sel: neutrals.tool_sel,
            hover: neutrals.hover,
            pressed: neutrals.pressed,
            tab_well: neutrals.tab_well,
            hint: neutrals.hint,
            disabled: neutrals.disabled,
            selection: roles.selection,
        }
    }

    /// The scheme a theme was built from. Themes not made by [`theme`]
    /// get a scheme seeded from their primary color.
    pub fn of(theme: &Theme) -> Self {
        let palette = theme.palette();
        let key = key(&palette);
        if let Some((last_key, last_scheme)) = LAST_SCHEME.get()
            && last_key == key
        {
            return last_scheme;
        }
        let scheme = SCHEMES.with_borrow_mut(|schemes| {
            if let Some((_, scheme)) = schemes.iter().find(|(known, _)| *known == key) {
                return *scheme;
            }
            let scheme = Self::new(palette.primary, theme.extended_palette().is_dark, false);
            remember(schemes, key, scheme);
            scheme
        });
        LAST_SCHEME.set(Some((key, scheme)));
        scheme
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
    static LAST_SCHEME: Cell<Option<(Key, Scheme)>> = const { Cell::new(None) };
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

/// An iced theme whose colors come from the Cove/Oklab scheme for `seed`.
pub fn theme(name: String, seed: Color, dark: bool, cove: bool) -> Theme {
    theme_with_tone(name, seed, dark, cove, CoveTone::WarmCream)
}

/// Like [`theme`], with an explicit [`CoveTone`] for Cove's light mode.
pub fn theme_with_tone(name: String, seed: Color, dark: bool, cove: bool, tone: CoveTone) -> Theme {
    // Retain the exact seed as well so two sub-byte colors never alias.
    type Seed = ([u8; 4], Color, bool, bool, CoveTone);
    thread_local! {
        static BY_SEED: RefCell<Vec<(Seed, Scheme)>> = const { RefCell::new(Vec::new()) };
    }
    let id = (seed.into_rgba8(), seed, dark, cove, tone);
    let scheme = BY_SEED.with_borrow_mut(|entries| {
        if let Some((_, scheme)) = entries.iter().find(|(k, _)| *k == id) {
            return *scheme;
        }
        let scheme = Scheme::new_with_tone(seed, dark, cove, tone);
        if entries.len() == REMEMBERED {
            entries.remove(0);
        }
        entries.push((id, scheme));
        scheme
    });
    let palette = scheme.palette();
    let k = key(&palette);
    SCHEMES.with_borrow_mut(|schemes| {
        if let Some(slot) = schemes.iter_mut().find(|(known, _)| *known == k) {
            slot.1 = scheme;
        } else {
            remember(schemes, k, scheme);
        }
    });
    LAST_SCHEME.set(Some((k, scheme)));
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
        assert!(wcag_luminance(dark.surface) < 0.05);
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
        assert_eq!(dark.surface, rgb(0x1C, 0x1A, 0x18));
        assert_eq!(dark.surface_container, rgb(0x25, 0x22, 0x20));
        assert_eq!(dark.primary, rgb(0xF2, 0x8C, 0x6E));
        assert_eq!(dark.secondary, rgb(0xF2, 0x8C, 0x6E));
        assert_eq!(dark.on_secondary, rgb(0x1C, 0x1A, 0x18));
        assert_eq!(dark.secondary_container, rgb(0x50, 0x30, 0x26));
        assert_eq!(dark.outline_variant, rgb(0x3D, 0x39, 0x35));
        assert_ne!(Scheme::new(DEFAULT_SEED, true, false).primary, dark.primary);

        let light = Scheme::new(DEFAULT_SEED, false, true);
        assert_eq!(light.surface, rgb(0xF2, 0xED, 0xE6));
        assert_eq!(light.surface_container, rgb(0xF6, 0xF2, 0xEC));
        assert_eq!(light.primary, rgb(0xA0, 0x41, 0x25));
        assert_eq!(light.filled, rgb(0xB8, 0x57, 0x3B));
        assert_eq!(light.secondary, rgb(0xB8, 0x57, 0x3B));
        assert_eq!(light.on_secondary, Color::WHITE);
        assert_eq!(light.secondary_container, rgb(0xFF, 0xE2, 0xDA));
        assert_eq!(light.outline_variant, rgb(0xE0, 0xD9, 0xCE));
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
