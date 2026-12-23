//! Executable colorimetry and WCAG 2.1 contrast oracle for Cove's theme system.
//!
//! Uses exact WCAG 2.1 linearized relative luminance and Björn Ottosson's Oklab
//! perceptual color space (chroma and hue) across Light/Dark × Cove / System
//! Accents / all 11 Custom swatches. No subjective judgment, no visual crops.

use iced::Color;
use scramble_ui::scheme::{COVE_SEED, CoveTone, DEFAULT_SEED, Scheme};

const CUSTOM_SWATCHES: [(&str, Color); 11] = [
    ("Blue", DEFAULT_SEED),
    ("Teal", Color::from_rgb8(0x00, 0x89, 0x7b)),
    ("Green", Color::from_rgb8(0x43, 0xa0, 0x47)),
    ("Yellow", Color::from_rgb8(0xf9, 0xa8, 0x25)),
    ("Orange", Color::from_rgb8(0xf5, 0x7c, 0x00)),
    ("Red", Color::from_rgb8(0xe5, 0x39, 0x35)),
    ("Pink", Color::from_rgb8(0xd8, 0x1b, 0x60)),
    ("Purple", Color::from_rgb8(0x8e, 0x24, 0xaa)),
    ("Indigo", Color::from_rgb8(0x39, 0x49, 0xab)),
    ("Brown", Color::from_rgb8(0x6d, 0x4c, 0x41)),
    ("Graphite", Color::from_rgb8(0x75, 0x75, 0x75)),
];

/// Accents Windows offers in Settings, Personalization, Colors, from its
/// darkest to its palest and grayest.
const SYSTEM_ACCENTS: [(&str, Color); 8] = [
    ("Default blue", Color::from_rgb8(0x00, 0x78, 0xd4)),
    ("Navy blue", Color::from_rgb8(0x00, 0x63, 0xb1)),
    ("Yellow gold", Color::from_rgb8(0xff, 0xb9, 0x00)),
    ("Orange bright", Color::from_rgb8(0xf7, 0x63, 0x0c)),
    ("Red", Color::from_rgb8(0xe8, 0x11, 0x23)),
    ("Orchid light", Color::from_rgb8(0xc2, 0x39, 0xb3)),
    ("Green", Color::from_rgb8(0x10, 0x7c, 0x10)),
    ("Overcast", Color::from_rgb8(0x76, 0x76, 0x76)),
];

fn srgb_to_linear(c: f32) -> f64 {
    let c = f64::from(c.clamp(0.0, 1.0));
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Exact WCAG 2.1 relative luminance (0.0 black .. 1.0 white).
fn wcag_luminance(c: Color) -> f64 {
    0.2126 * srgb_to_linear(c.r) + 0.7152 * srgb_to_linear(c.g) + 0.0722 * srgb_to_linear(c.b)
}

/// Exact WCAG 2.1 contrast ratio (1.0 .. 21.0).
fn contrast_ratio(a: Color, b: Color) -> f64 {
    let la = wcag_luminance(a);
    let lb = wcag_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Björn Ottosson's exact Oklab conversion returning (L, C, hue_deg).
fn oklab_lch(c: Color) -> (f64, f64, f64) {
    let r = srgb_to_linear(c.r);
    let g = srgb_to_linear(c.g);
    let b = srgb_to_linear(c.b);

    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();

    let ok_l = 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s;
    let ok_a = 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s;
    let ok_b = 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s;

    let chroma = (ok_a * ok_a + ok_b * ok_b).sqrt();
    let hue = ok_b.atan2(ok_a).to_degrees().rem_euclid(360.0);
    (ok_l, chroma, hue)
}

fn hue_distance_deg(a: f64, b: f64) -> f64 {
    let d = (a - b).abs() % 360.0;
    d.min(360.0 - d)
}

fn hex(c: Color) -> String {
    let [r, g, b, _] = c.into_rgba8();
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn all_schemes() -> Vec<(String, bool, bool, Scheme)> {
    let mut out = Vec::new();
    for dark in [false, true] {
        let mode = if dark { "Dark" } else { "Light" };
        out.push((
            format!("Cove Warm Cream ({mode})"),
            dark,
            true,
            Scheme::new_with_tone(COVE_SEED, dark, true, CoveTone::WarmCream),
        ));
        if !dark {
            out.push((
                "Cove Soft Stone (Light)".to_owned(),
                false,
                true,
                Scheme::new_with_tone(COVE_SEED, false, true, CoveTone::SoftStone),
            ));
        }
        for (name, seed) in SYSTEM_ACCENTS {
            out.push((
                format!("System:{name} ({mode})"),
                dark,
                false,
                Scheme::new(seed, dark, false),
            ));
        }
        for (name, seed) in CUSTOM_SWATCHES {
            out.push((
                format!("Custom:{name} ({mode})"),
                dark,
                false,
                Scheme::new(seed, dark, false),
            ));
        }
    }
    out
}

#[test]
fn surfaces_stay_neutral_and_never_wash_windows_in_saturated_tint() {
    // Clean neutral or gentle warm-stone surfaces stay below Oklab chroma 0.020.
    // Saturated tints like yellow (#f6f0d6 -> C ≈ 0.044) or lavender (#eeecf8 -> C ≈ 0.026)
    // violate this bound immediately.
    const MAX_SURFACE_CHROMA: f64 = 0.020;
    let mut failures = Vec::new();
    for (label, _, _, s) in all_schemes() {
        for (role, color) in [
            ("surface", s.surface),
            ("surface_container_low", s.surface_container_low),
            ("surface_container", s.surface_container),
            ("surface_container_high", s.surface_container_high),
            ("surface_container_highest", s.surface_container_highest),
            ("chrome", s.chrome),
            ("menu", s.menu),
            ("tool_sel", s.tool_sel),
            ("hover", s.hover),
            ("pressed", s.pressed),
            ("tab_well", s.tab_well),
        ] {
            let (_, chroma, hue) = oklab_lch(color);
            if chroma > MAX_SURFACE_CHROMA {
                failures.push(format!(
                    "{label} {role} {} has Oklab chroma {chroma:.4} (> {MAX_SURFACE_CHROMA:.3}, hue {hue:.0}°)",
                    hex(color)
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "Saturated surface wash detected ({} violations):\n  {}",
        failures.len(),
        failures.join("\n  ")
    );
}

#[test]
fn all_color_choices_meet_wcag_aa_contrast_for_headings_labels_and_buttons() {
    let mut failures = Vec::new();
    for (label, _, _, s) in all_schemes() {
        let checks = [
            ("on_surface / surface", s.on_surface, s.surface, 7.0),
            (
                "on_surface / surface_container_high",
                s.on_surface,
                s.surface_container_high,
                7.0,
            ),
            (
                "on_surface_variant / surface",
                s.on_surface_variant,
                s.surface,
                4.5,
            ),
            (
                "on_surface_variant / surface_container_high",
                s.on_surface_variant,
                s.surface_container_high,
                4.5,
            ),
            // Settings section headings ("Appearance", "Colors", "Windows") & active tab labels
            // render in `primary` on `surface_container_high` and `surface`.
            ("primary / surface", s.primary, s.surface, 4.5),
            (
                "primary / surface_container_high",
                s.primary,
                s.surface_container_high,
                4.5,
            ),
            ("on_primary / primary", s.on_primary, s.primary, 4.5),
            // Selected Tonal pills ("System", "Cove", "Custom") use `on_secondary` on `secondary`.
            ("on_secondary / secondary", s.on_secondary, s.secondary, 4.5),
            (
                "on_secondary_container / secondary_container",
                s.on_secondary_container,
                s.secondary_container,
                4.5,
            ),
            ("on_filled / filled", s.on_filled, s.filled, 4.5),
            ("on_filled / filled_hover", s.on_filled, s.filled_hover, 4.5),
            (
                "on_filled / filled_pressed",
                s.on_filled,
                s.filled_pressed,
                4.5,
            ),
            ("primary / tool_sel", s.primary, s.tool_sel, 4.5),
            ("primary / pressed", s.primary, s.pressed, 4.5),
            ("primary / menu", s.primary, s.menu, 4.5),
            ("hint / surface", s.hint, s.surface, 4.5),
            ("hint / pressed", s.hint, s.pressed, 4.5),
            ("hint / menu", s.hint, s.menu, 4.5),
            ("on_surface / selection", s.on_surface, s.selection, 7.0),
        ];
        for (pair, fg, bg, min_cr) in checks {
            let cr = contrast_ratio(fg, bg);
            if cr < min_cr {
                failures.push(format!(
                    "{label} {pair} ({} on {}): WCAG contrast {cr:.2}:1 < {min_cr:.1}:1",
                    hex(fg),
                    hex(bg)
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "WCAG contrast failures ({} violations):\n  {}",
        failures.len(),
        failures.join("\n  ")
    );
}

#[test]
fn cove_selected_pills_stay_in_cove_coral_family_never_muddy_brown() {
    for dark in [false, true] {
        let mode = if dark { "Dark" } else { "Light" };
        let s = Scheme::new(COVE_SEED, dark, true);
        let (pl, pc, ph) = oklab_lch(s.primary);
        let (sl, sc, sh) = oklab_lch(s.secondary);
        let hue_delta = hue_distance_deg(ph, sh);
        let chroma_ratio = sc / pc.max(1e-6);
        let l_delta = (sl - pl).abs();
        assert!(
            hue_delta <= 15.0 && chroma_ratio >= 0.70 && l_delta <= 0.12,
            "Cove ({mode}) selected pill color secondary={} drifted from primary={} \
             (Oklab L={sl:.3} vs {pl:.3}, C={sc:.4} vs {pc:.4} [ratio {chroma_ratio:.2}], hue delta={hue_delta:.1}°)",
            hex(s.secondary),
            hex(s.primary),
        );
    }
}

#[test]
fn two_thousand_random_picker_seeds_pass_all_contrast_and_chroma_gates() {
    // Fixed deterministic xorshift64 RNG so failures are 100% reproducible.
    let mut rng: u64 = 0xC07E_2026_1206_5EED;
    let mut next_u8 = || -> u8 {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        (rng & 0xFF) as u8
    };
    let mut failures = Vec::new();
    for i in 0..2000 {
        let seed = Color::from_rgb8(next_u8(), next_u8(), next_u8());
        for dark in [false, true] {
            let s = Scheme::new(seed, dark, false);
            let bgs = [
                ("surface", s.surface),
                ("low", s.surface_container_low),
                ("bars", s.chrome),
                ("high", s.surface_container_high),
                ("field", s.surface_container_highest),
                ("tool_sel", s.tool_sel),
                ("hover", s.hover),
                ("pressed", s.pressed),
                ("menu", s.menu),
            ];
            for (name, bg) in bgs {
                let cr = contrast_ratio(s.primary, bg);
                if cr < 4.5 {
                    failures.push(format!(
                        "seed#{i} {} dark={dark} primary/{name}: {cr:.2}",
                        hex(seed)
                    ));
                }
            }
            for (pair, fg, bg, min_cr) in [
                ("on_primary/primary", s.on_primary, s.primary, 4.5),
                ("on_secondary/secondary", s.on_secondary, s.secondary, 4.5),
                (
                    "on_sc/sc",
                    s.on_secondary_container,
                    s.secondary_container,
                    4.5,
                ),
                ("on_filled/filled", s.on_filled, s.filled, 4.5),
                ("on_filled/filled_hover", s.on_filled, s.filled_hover, 4.5),
                (
                    "on_filled/filled_pressed",
                    s.on_filled,
                    s.filled_pressed,
                    4.5,
                ),
                ("on_surface/selection", s.on_surface, s.selection, 7.0),
            ] {
                let cr = contrast_ratio(fg, bg);
                if cr < min_cr {
                    failures.push(format!(
                        "seed#{i} {} dark={dark} {pair}: {cr:.2}",
                        hex(seed)
                    ));
                }
            }
            if failures.len() >= 20 {
                break;
            }
        }
        if failures.len() >= 20 {
            break;
        }
    }
    assert!(
        failures.is_empty(),
        "Random color picker seed contrast failures:\n  {}",
        failures.join("\n  ")
    );
}

#[test]
fn off_switch_outline_and_handle_meet_wcag_non_text_contrast() {
    use iced::widget::toggler;
    use scramble_ui::scheme::theme;

    let mut failures = Vec::new();
    let mut seeds = vec![("Cove".to_owned(), COVE_SEED, true)];
    for (name, seed) in SYSTEM_ACCENTS {
        seeds.push((format!("System:{name}"), seed, false));
    }
    for (name, seed) in CUSTOM_SWATCHES {
        seeds.push((format!("Custom:{name}"), seed, false));
    }
    for (label, seed, warm) in seeds {
        for dark in [false, true] {
            let s = Scheme::new(seed, dark, warm);
            let th = theme(label.clone(), seed, dark, warm);
            let style =
                scramble_ui::style::switch(&th, toggler::Status::Active { is_toggled: false });
            let track = match style.background {
                iced::Background::Color(c) => c,
                _ => panic!("expected solid switch track color"),
            };
            let handle = match style.foreground {
                iced::Background::Color(c) => c,
                _ => panic!("expected solid switch handle color"),
            };
            let outline = style.background_border_color;
            for (pair, fg, bg) in [
                (
                    "off-switch outline / panel",
                    outline,
                    s.surface_container_high,
                ),
                ("off-switch outline / surface", outline, s.surface),
                ("off-switch handle / track", handle, track),
            ] {
                let cr = contrast_ratio(fg, bg);
                if cr < 3.0 {
                    failures.push(format!(
                        "{label} (dark={dark}, warm={warm}) {pair}: {} on {} = {cr:.2}:1 < 3.0:1",
                        hex(fg),
                        hex(bg),
                    ));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "Off-state switch WCAG 1.4.11 non-text contrast failures:\n  {}",
        failures.join("\n  ")
    );
}

/// A grey or cool surface can have excellent contrast and low chroma.
/// Check the approved default, including the intentionally white menu.
#[test]
fn cove_defaults_keep_the_approved_warm_cream_surfaces() {
    assert_eq!(CoveTone::default(), CoveTone::WarmCream);
    for dark in [false, true] {
        let s = Scheme::new(COVE_SEED, dark, true);
        for (role, color, light, night) in [
            ("surface", s.surface, 0xf2ede6, 0x1c1a18),
            ("low", s.surface_container_low, 0xfaf6f0, 0x201e1c),
            ("bars", s.surface_container, 0xf6f2ec, 0x252220),
            ("chrome", s.chrome, 0xf6f2ec, 0x252220),
            ("high", s.surface_container_high, 0xffffff, 0x2e2b28),
            ("menu", s.menu, 0xffffff, 0x2e2b28),
            ("field", s.surface_container_highest, 0xece6dd, 0x35312e),
            ("selected tool", s.tool_sel, 0xe6dfd5, 0x3c3834),
            ("hover", s.hover, 0xede7df, 0x35312d),
            ("pressed", s.pressed, 0xe2dbd0, 0x403b37),
            ("tab well", s.tab_well, 0xeae4db, 0x171513),
        ] {
            let rgb: u32 = if dark { night } else { light };
            assert_eq!(
                color.into_rgba8(),
                [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255],
                "Cove {role}, dark={dark}"
            );
        }
    }
}
