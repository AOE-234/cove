use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum MarkupItem {
    Pen,
    Eraser,
    Highlight,
    Text,
    Shape,
    Note,
    Sign,
    Redact,
    PenColor,
    PenThickness,
    EraserMode,
    HighlightColor,
    HighlightStyle,
    TextColor,
    TextSize,
    NoteColor,
    RedactFill,
}

impl MarkupItem {
    pub const TOOLS: [Self; 8] = [
        Self::Pen,
        Self::Eraser,
        Self::Highlight,
        Self::Text,
        Self::Shape,
        Self::Note,
        Self::Sign,
        Self::Redact,
    ];
    /// Default markup toolbar items: all eight tools in canonical order so Add Note
    /// is always one click away under the Annotate pen icon (Wish #127).
    pub const DEFAULT_TOOLS: [Self; 8] = Self::TOOLS;
    pub const SETTINGS: [Self; 9] = [
        Self::PenColor,
        Self::PenThickness,
        Self::EraserMode,
        Self::HighlightColor,
        Self::HighlightStyle,
        Self::TextColor,
        Self::TextSize,
        Self::NoteColor,
        Self::RedactFill,
    ];

    pub fn parent(self) -> Option<Self> {
        match self {
            Self::PenColor | Self::PenThickness => Some(Self::Pen),
            Self::EraserMode => Some(Self::Eraser),
            Self::HighlightColor | Self::HighlightStyle => Some(Self::Highlight),
            Self::TextColor | Self::TextSize => Some(Self::Text),
            Self::NoteColor => Some(Self::Note),
            Self::RedactFill => Some(Self::Redact),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MarkupBar {
    pub items: Vec<MarkupItem>,
}

impl Default for MarkupBar {
    fn default() -> Self {
        Self {
            items: MarkupItem::DEFAULT_TOOLS.into_iter().collect(),
        }
    }
}

pub(super) fn lenient_markup_bar<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<MarkupBar>, D::Error> {
    let value = Option::<toml::Value>::deserialize(deserializer)?;
    let Some(toml::Value::Table(table)) = value else {
        return Ok(None);
    };
    let Some(items) = table.get("items").and_then(toml::Value::as_array) else {
        return Ok(None);
    };
    let mut kept = Vec::new();
    for value in items {
        if let Ok(item) = value.clone().try_into()
            && !kept.contains(&item)
        {
            kept.push(item);
        }
    }
    Ok(Some(MarkupBar { items: kept }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    #[test]
    fn malformed_items_are_skipped_without_reinstating_hidden_tools() {
        let settings: Settings = toml::from_str(
            r#"
language = "fr"
[markup-tools]
pen-color = "banana"
eraser-mode = 7
[markup-bar]
items = ["pen", "zzz", "pen", 17]
"#,
        )
        .unwrap();
        assert_eq!(settings.markup_tools.unwrap(), Default::default());
        assert_eq!(
            settings.markup_bar.as_ref().unwrap().items,
            [MarkupItem::Pen]
        );
        assert_eq!(settings.language, "fr");
        assert_eq!(
            settings,
            toml::from_str(&toml::to_string(&settings).unwrap()).unwrap()
        );
        assert_eq!(
            toml::from_str::<Settings>("[markup-bar]\nitems = 7")
                .unwrap()
                .markup_bar,
            None
        );
        assert!(
            toml::from_str::<Settings>("[markup-bar]\nitems = []")
                .unwrap()
                .markup_bar
                .unwrap()
                .items
                .is_empty()
        );
    }
}
