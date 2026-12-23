//! Locally named, independent snapshots. Store only what each tool uses.
//! Nothing from the open document or its current editor is captured.
use super::HighlightStyle;
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum FavoriteFont {
    #[default]
    Helvetica,
    Times,
    Courier,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(tag = "tool", rename_all = "kebab-case")]
pub enum FavoriteStyle {
    Pen {
        width: f32,
    },
    Highlight {
        style: HighlightStyle,
    },
    Text {
        font: FavoriteFont,
        size: f32,
        #[serde(default)]
        text: String,
    },
    Note {
        #[serde(default)]
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Favorite {
    pub id: u32,
    pub name: String,
    pub color: [u8; 3],
    #[serde(flatten)]
    pub style: FavoriteStyle,
}

impl Favorite {
    /// Use the same numeric ranges as the regular markup settings.
    pub fn valid(&self) -> bool {
        self.id != 0
            && !self.name.trim().is_empty()
            && !self.name.contains(char::is_control)
            && match &self.style {
                FavoriteStyle::Pen { width } => (0.25..=20.).contains(width),
                FavoriteStyle::Text { size, text, .. } => {
                    (6.0..=72.).contains(size) && !text.contains('\0')
                }
                FavoriteStyle::Note { text } => !text.contains('\0'),
                FavoriteStyle::Highlight { .. } => true,
            }
    }
}

pub(super) fn lenient_favorites<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<Favorite>, D::Error> {
    let mut kept = Vec::<Favorite>::new();
    if let toml::Value::Array(values) = toml::Value::deserialize(deserializer)? {
        let mut ids = std::collections::HashSet::new();
        for value in values {
            if let Ok(favorite) = value.try_into::<Favorite>()
                && favorite.valid()
                && ids.insert(favorite.id)
            {
                kept.push(favorite);
            }
        }
    }
    Ok(kept)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{MarkupItem, ReadingTool, Settings};

    #[test]
    fn toolbar_favorites_round_trip_beside_old_and_mixed_layouts() {
        let old = r#"
language = "fr"
[reading-bar]
left = ["notes", "share"]
right = []
[markup-bar]
items = ["eraser", "pen", "pen-color"]
"#;
        let mut settings: Settings = toml::from_str(old).unwrap();
        assert!(settings.toolbar_favorites.is_empty());
        assert!(
            !toml::to_string(&settings)
                .unwrap()
                .contains("toolbar-favorites")
        );
        settings.toolbar_favorites = vec![
            Favorite {
                id: 7,
                name: "Pen".into(),
                color: [255, 0, 0],
                style: FavoriteStyle::Pen { width: 2.5 },
            },
            Favorite {
                id: 9,
                name: "Underline".into(),
                color: [0, 0, 255],
                style: FavoriteStyle::Highlight {
                    style: HighlightStyle::Underline,
                },
            },
            Favorite {
                id: 12,
                name: "Check".into(),
                color: [0, 0, 0],
                style: FavoriteStyle::Text {
                    font: FavoriteFont::Times,
                    size: 16.,
                    text: "Show your work".into(),
                },
            },
            Favorite {
                id: 14,
                name: "Comment".into(),
                color: [240, 200, 0],
                style: FavoriteStyle::Note {
                    text: "Great work! ⭐".into(),
                },
            },
        ];
        settings.markup_bar.as_mut().unwrap().items.extend([
            MarkupItem::Reading(ReadingTool::RotateRight),
            MarkupItem::Favorite(12),
        ]);
        settings
            .reading_bar
            .as_mut()
            .unwrap()
            .right
            .extend(["favorite-9".into(), "markup-text".into()]);
        let encoded = toml::to_string(&settings).unwrap();
        let decoded: Settings = toml::from_str(&encoded).unwrap();
        assert_eq!(decoded, settings, "{encoded}");
        for item in MarkupItem::TOOLS
            .into_iter()
            .chain(MarkupItem::SETTINGS)
            .chain([MarkupItem::Favorite(7)])
        {
            assert_eq!(
                MarkupItem::from_toolbar_key(&item.toolbar_key().unwrap()),
                Some(item)
            );
        }
    }

    #[test]
    fn one_damaged_favorite_cannot_reset_other_settings() {
        let settings: Settings = toml::from_str(
            r#"
language = "es"
toolbar-favorites = [
  { id = 1, name = "Good", color = [7, 4, 8], tool = "pen", width = 1.5 },
  { id = 1, name = "Other", color = [1, 2, 3], tool = "note" },
  { id = 2, name = "Bad", color = [1, 2, 3], tool = "pen", width = nan },
  { id = 3, name = "Bad", color = [1, 2, 3], tool = "text", size = -1.0, font = "courier" },
  { id = 4, name = "???", tool = "future" },
  { id = 5, name = "Also good", color = [2, 4, 8], tool = "note", text = "Check units" },
]
[markup-bar]
items = []
"#,
        )
        .unwrap();
        assert_eq!(settings.language, "es");
        assert!(settings.markup_bar.unwrap().items.is_empty());
        assert_eq!(
            settings
                .toolbar_favorites
                .iter()
                .map(|f| f.id)
                .collect::<Vec<_>>(),
            [1, 5]
        );
        assert_eq!(settings.toolbar_favorites[0].name, "Good");
    }
}
