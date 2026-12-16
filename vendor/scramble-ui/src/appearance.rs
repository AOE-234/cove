//! Light or dark, and the seed color, from the app's settings and the
//! system.

use iced::Color;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

/// What the theme is chosen from.
#[derive(Debug, Clone, Copy)]
pub struct Inputs {
    pub appearance: Appearance,
    /// Follow the system's accent color.
    pub system_accent: bool,
    pub system_accent_color: Option<Color>,
    pub system_dark: bool,
    /// The app's own color, or the one picked in its settings.
    pub chosen_accent: Color,
}

/// The seed color and whether the scheme is dark. With the system accent
/// on, the system's accent is the seed, else the chosen one.
pub fn choose(inputs: Inputs) -> (Color, bool) {
    let dark = match inputs.appearance {
        Appearance::System => inputs.system_dark,
        Appearance::Light => false,
        Appearance::Dark => true,
    };
    let seed = inputs
        .system_accent_color
        .filter(|_| inputs.system_accent)
        .unwrap_or(inputs.chosen_accent);
    (seed, dark)
}

/// "#RRGGBB" (or "RRGGBB") as a color.
pub fn hex_to_color(hex: &str) -> Option<Color> {
    let hex = hex.trim().trim_start_matches('#');
    if hex.len() != 6 {
        return None;
    }
    let value = u32::from_str_radix(hex, 16).ok()?;
    Some(Color::from_rgb8(
        (value >> 16) as u8,
        (value >> 8) as u8,
        value as u8,
    ))
}

pub fn color_to_hex(color: Color) -> String {
    let [red, green, blue, _] = color.into_rgba8();
    format!("#{red:02X}{green:02X}{blue:02X}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trips() {
        let color = hex_to_color("#2F6FDE").unwrap();
        assert_eq!(color_to_hex(color), "#2F6FDE");
        assert_eq!(hex_to_color("12345"), None);
    }

    #[test]
    fn fixed_appearance_ignores_the_system() {
        let inputs = Inputs {
            appearance: Appearance::Dark,
            system_accent: false,
            system_accent_color: Some(Color::WHITE),
            system_dark: false,
            chosen_accent: Color::BLACK,
        };
        assert_eq!(choose(inputs), (Color::BLACK, true));
    }
}
