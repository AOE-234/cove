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

const PALETTE_VERSION: u8 = 3;

const LEGACY_V1_TO_V2_INK: [([u8; 3], [u8; 3]); 9] = [
    ([0xb8, 0x57, 0x3b], [0xe8, 0x59, 0x0c]),
    ([0xa0, 0x66, 0x0f], [0xb9, 0x80, 0x00]),
    ([0x18, 0x79, 0x4e], [0x2f, 0x9e, 0x44]),
    ([0x1f, 0x5f, 0xd1], [0x1c, 0x6d, 0xd0]),
    ([0x6e, 0x3f, 0xb0], [0x70, 0x48, 0xe8]),
    ([0xc2, 0x18, 0x5b], [0xd6, 0x33, 0x6c]),
    ([0x57, 0x53, 0x4e], [0x0b, 0x8a, 0x8f]),
    ([0x00, 0x00, 0x00], [0x1c, 0x1e, 0x21]),
    ([0xd9, 0x2d, 0x20], [0xd9, 0x2d, 0x20]),
];

const LEGACY_V2_TO_V3_INK: [([u8; 3], [u8; 3]); 5] = [
    ([0xd9, 0x2d, 0x20], [0xff, 0x3b, 0x30]),
    ([0x1c, 0x6d, 0xd0], [0x00, 0x7a, 0xff]),
    ([0x2f, 0x9e, 0x44], [0x34, 0xc7, 0x59]),
    ([0xb9, 0x80, 0x00], [0xff, 0xcc, 0x00]),
    ([0x1c, 0x1e, 0x21], [0x00, 0x00, 0x00]),
];

const LEGACY_V1_TO_V2_HIGHLIGHT: [([u8; 3], [u8; 3]); 6] = [
    ([0xff, 0xd8, 0x4d], [0xff, 0xe4, 0x7e]),
    ([0xa8, 0xe6, 0xa1], [0xa6, 0xf0, 0xc0]),
    ([0xa8, 0xd4, 0xff], [0xa8, 0xdc, 0xff]),
    ([0xff, 0xb3, 0xd1], [0xff, 0xb8, 0xda]),
    ([0xd4, 0xc2, 0xff], [0xd6, 0xc4, 0xff]),
    ([0xff, 0xc4, 0xa8], [0xff, 0xc9, 0xa3]),
];

const LEGACY_V2_TO_V3_HIGHLIGHT: [([u8; 3], [u8; 3]); 5] = [
    ([0xff, 0xe4, 0x7e], [0xff, 0xe3, 0x73]),
    ([0xa6, 0xf0, 0xc0], [0xa4, 0xe6, 0xb4]),
    ([0xa8, 0xdc, 0xff], [0xa6, 0xd0, 0xff]),
    ([0xff, 0xb8, 0xda], [0xff, 0xc0, 0xbd]),
    ([0xff, 0xc9, 0xa3], [0xff, 0xd5, 0x99]),
];

const LEGACY_V1_TO_V2_NOTE: [([u8; 3], [u8; 3]); 6] = [
    ([0xb8, 0x57, 0x3b], [0xee, 0x6a, 0x4d]),
    ([0xa0, 0x66, 0x0f], [0xf7, 0xb5, 0x00]),
    ([0x2f, 0x7d, 0x5b], [0x2f, 0xb3, 0x6a]),
    ([0x2f, 0x5f, 0xbf], [0x3b, 0x8f, 0xf0]),
    ([0x7a, 0x4f, 0xa3], [0x9e, 0x78, 0xf2]),
    ([0x4f, 0x4a, 0x45], [0xef, 0x5f, 0xa0]),
];

fn migrate_color(rgb: [u8; 3], table: &[([u8; 3], [u8; 3])]) -> [u8; 3] {
    table
        .iter()
        .find(|(old, _)| *old == rgb)
        .map_or(rgb, |(_, new)| *new)
}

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
    let version = table
        .get("palette-version")
        .and_then(toml::Value::as_integer)
        .unwrap_or(1) as u8;
    let mut pen_color = read_color("pen-color", defaults.pen_color);
    let mut highlight_color = read_color("highlight-color", defaults.highlight_color);
    let mut line_color = read_color("line-color", defaults.line_color);
    let mut text_color = read_color("text-color", defaults.text_color);
    let mut note_color = read_color("note-color", defaults.note_color);
    if version < 2 {
        pen_color = migrate_color(pen_color, &LEGACY_V1_TO_V2_INK);
        highlight_color = migrate_color(highlight_color, &LEGACY_V1_TO_V2_HIGHLIGHT);
        line_color = migrate_color(line_color, &LEGACY_V1_TO_V2_INK);
        text_color = migrate_color(text_color, &LEGACY_V1_TO_V2_INK);
        note_color = migrate_color(note_color, &LEGACY_V1_TO_V2_NOTE);
    }
    if version < 3 {
        pen_color = migrate_color(pen_color, &LEGACY_V2_TO_V3_INK);
        highlight_color = migrate_color(highlight_color, &LEGACY_V2_TO_V3_HIGHLIGHT);
        line_color = migrate_color(line_color, &LEGACY_V2_TO_V3_INK);
        text_color = migrate_color(text_color, &LEGACY_V2_TO_V3_INK);
    }
    Ok(Some(MarkupTools {
        pen_color,
        pen_width: read_size("pen-width", defaults.pen_width, 0.25, 20.0),
        highlight_style: choice(&table, "highlight-style"),
        highlight_color,
        line_color,
        text_color,
        text_size: read_size("text-size", defaults.text_size, 6.0, 72.0),
        text_font: choice(&table, "text-font"),
        note_color,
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
    fn legacy_v1_markup_palette_migrates_once_without_touching_custom_colors() {
        let settings: Settings = toml::from_str(
            r##"
[markup-tools]
highlight-color = "#FFD84D"
note-color = "#B8573B"
pen-color = "#123456"
"##,
        )
        .unwrap();
        let tools = settings.markup_tools.unwrap();
        assert!(!tools.erase_highlights);
        assert!(!tools.erase_text_boxes);
        assert_eq!(tools.palette_version, 3);
        assert_eq!(tools.highlight_color, SUN_YELLOW);
        assert_eq!(tools.note_color, CREAM_CORAL);
        assert_eq!(tools.pen_color, [0x12, 0x34, 0x56]);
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
