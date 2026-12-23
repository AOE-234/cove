use serde::{Deserialize, Serialize, Serializer};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum HighlightStyle {
    #[default]
    Highlight,
    Underline,
    Strikethrough,
    Squiggly,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum EraserMode {
    #[default]
    Object,
    Circle,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum CircleSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl CircleSize {
    pub fn diameter(self) -> f32 {
        match self {
            Self::Small => 12.0,
            Self::Medium => 24.0,
            Self::Large => 44.0,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RedactFill {
    #[default]
    Black,
    Charcoal,
    White,
}

pub const GRADING_RED: [u8; 3] = [0xff, 0x3b, 0x30];
pub const SUN_YELLOW: [u8; 3] = [0xff, 0xe3, 0x73];
pub const CREAM_CORAL: [u8; 3] = [0xee, 0x6a, 0x4d];

/// Which set of colors the file was written with, for a later set to know.
const PALETTE_VERSION: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub struct MarkupTools {
    #[serde(serialize_with = "serialize_color")]
    pub pen_color: [u8; 3],
    pub pen_width: f32,
    pub highlight_style: HighlightStyle,
    #[serde(serialize_with = "serialize_color")]
    pub highlight_color: [u8; 3],
    #[serde(serialize_with = "serialize_color")]
    pub line_color: [u8; 3],
    #[serde(serialize_with = "serialize_color")]
    pub text_color: [u8; 3],
    pub text_size: f32,
    pub text_font: super::FavoriteFont,
    #[serde(serialize_with = "serialize_color")]
    pub note_color: [u8; 3],
    pub eraser_mode: EraserMode,
    pub erase_highlights: bool,
    pub erase_text_boxes: bool,
    pub eraser_size: CircleSize,
    pub redact_fill: RedactFill,
    pub palette_version: u8,
}

impl Default for MarkupTools {
    fn default() -> Self {
        Self {
            pen_color: GRADING_RED,
            pen_width: 2.0,
            highlight_style: HighlightStyle::default(),
            highlight_color: SUN_YELLOW,
            line_color: GRADING_RED,
            text_color: [0x00, 0x00, 0x00],
            text_size: 14.0,
            text_font: super::FavoriteFont::default(),
            note_color: CREAM_CORAL,
            eraser_mode: EraserMode::default(),
            erase_highlights: false,
            erase_text_boxes: false,
            eraser_size: CircleSize::default(),
            redact_fill: RedactFill::default(),
            palette_version: PALETTE_VERSION,
        }
    }
}

fn serialize_color<S: Serializer>(
    &[red, green, blue]: &[u8; 3],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&format!("#{red:02X}{green:02X}{blue:02X}"))
}

fn color(value: Option<&toml::Value>) -> Option<[u8; 3]> {
    let value = value?.as_str()?.strip_prefix('#')?;
    if value.len() != 6 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let packed = u32::from_str_radix(value, 16).ok()?;
    let [_, red, green, blue] = packed.to_be_bytes();
    Some([red, green, blue])
}

fn choice<T: serde::de::DeserializeOwned + Default>(table: &toml::Table, key: &str) -> T {
    table
        .get(key)
        .and_then(|value| value.clone().try_into().ok())
        .unwrap_or_default()
}

pub(super) fn lenient_markup_tools<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<MarkupTools>, D::Error> {
    let value = Option::<toml::Value>::deserialize(deserializer)?;
    let Some(toml::Value::Table(table)) = value else {
        return Ok(None);
    };
    let defaults = MarkupTools::default();
    let read_color = |key, default| color(table.get(key)).unwrap_or(default);
    let read_size = |key, default, min, max| {
        table
            .get(key)
            .and_then(|value| {
                value
                    .as_float()
                    .or_else(|| value.as_integer().map(|value| value as f64))
            })
            .filter(|value| !value.is_nan())
            .map_or(default, |value| (value as f32).clamp(min, max))
    };
    Ok(Some(MarkupTools {
        pen_color: read_color("pen-color", defaults.pen_color),
        pen_width: read_size("pen-width", defaults.pen_width, 0.25, 20.0),
        highlight_style: choice(&table, "highlight-style"),
        highlight_color: read_color("highlight-color", defaults.highlight_color),
        line_color: read_color("line-color", defaults.line_color),
        text_color: read_color("text-color", defaults.text_color),
        text_size: read_size("text-size", defaults.text_size, 6.0, 72.0),
        text_font: choice(&table, "text-font"),
        note_color: read_color("note-color", defaults.note_color),
        eraser_mode: choice(&table, "eraser-mode"),
        erase_highlights: choice(&table, "erase-highlights"),
        erase_text_boxes: choice(&table, "erase-text-boxes"),
        eraser_size: choice(&table, "eraser-size"),
        redact_fill: choice(&table, "redact-fill"),
        palette_version: PALETTE_VERSION,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    #[test]
    fn markup_tool_fields_load_and_round_trip_independently() {
        let settings: Settings = toml::from_str(
            r##"
language = "fr"
open-in-tabs = false
[markup-tools]
palette-version = 3
pen-color = "banana"
pen-width = -8
highlight-style = "strikethrough"
highlight-color = "#127aBC"
line-color = "#é0000"
text-color = 7
text-size = 100
note-color = "#2f5FbF"
erase-highlights = true
erase-text-boxes = true
eraser-mode = 7
eraser-size = "large"
future-option = ["ignored"]
"##,
        )
        .unwrap();
        let tools = settings.markup_tools.unwrap();
        assert_eq!(tools.pen_color, GRADING_RED);
        assert_eq!(tools.pen_width, 0.25);
        assert_eq!(tools.highlight_style, HighlightStyle::Strikethrough);
        assert_eq!(tools.highlight_color, [0x12, 0x7a, 0xbc]);
        assert_eq!(tools.line_color, GRADING_RED);
        assert_eq!(tools.text_color, [0x00, 0x00, 0x00]);
        assert_eq!(tools.text_size, 72.0);
        assert_eq!(tools.note_color, [0x2f, 0x5f, 0xbf]);
        assert_eq!(tools.eraser_mode, EraserMode::Object);
        assert!(tools.erase_highlights);
        assert!(tools.erase_text_boxes);
        assert_eq!(tools.eraser_size, CircleSize::Large);
        assert_eq!(settings.language, "fr");
        assert!(!settings.open_in_tabs);
        let saved = toml::to_string(&settings).unwrap();
        assert!(saved.contains(r##"note-color = "#2F5FBF""##));
        assert_eq!(toml::from_str::<Settings>(&saved).unwrap(), settings);
    }

    #[test]
    fn what_a_file_does_not_say_stays_at_its_default() {
        let settings: Settings = toml::from_str("[markup-tools]\npen-color = \"#D92D20\"").unwrap();
        let expected = MarkupTools {
            pen_color: [0xd9, 0x2d, 0x20],
            ..MarkupTools::default()
        };
        assert_eq!(settings.markup_tools, Some(expected));
        assert!(!expected.erase_highlights && !expected.erase_text_boxes);
    }

    #[test]
    fn absent_or_damaged_markup_tools_are_omitted() {
        for source in ["", "markup-tools = 7"] {
            let settings: Settings = toml::from_str(source).unwrap();
            assert_eq!(settings.markup_tools, None);
            assert!(!toml::to_string(&settings).unwrap().contains("markup-tools"));
        }
    }
}
