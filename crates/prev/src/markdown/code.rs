//! Code blocks highlighted in colors that suit the window's light or dark
//! theme. iced's Markdown parser colors code once, in a dark theme, so
//! prev colors the code itself and keeps the result for each block.

use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use iced::highlighter::{self, Stream};
use iced::widget::markdown::Uri;
use iced::widget::text::Span;
use iced::{Color, Font};

/// A highlighted piece of a line: its text, color and font.
#[derive(Debug, Clone)]
struct Piece {
    text: String,
    color: Option<Color>,
    font: Option<Font>,
}

type Lines = Rc<Vec<Vec<Piece>>>;

/// Highlighted code blocks, by theme, language and code.
#[derive(Default)]
pub struct Highlights {
    blocks: RefCell<HashMap<u64, Lines>>,
}

impl Highlights {
    pub fn clear(&self) {
        self.blocks.borrow_mut().clear();
    }

    /// The lines of `code` as spans, colored for a dark or light theme.
    pub fn lines(
        &self,
        language: Option<&str>,
        code: &str,
        dark: bool,
    ) -> Vec<Vec<Span<'static, Uri>>> {
        let mut hasher = DefaultHasher::new();
        (dark, language, code).hash(&mut hasher);
        let key = hasher.finish();
        let lines = self
            .blocks
            .borrow_mut()
            .entry(key)
            .or_insert_with(|| Rc::new(highlight(language, code, dark)))
            .clone();
        lines
            .iter()
            .map(|line| {
                line.iter()
                    .map(|piece| {
                        let mut span = Span::new(piece.text.clone());
                        span.color = piece.color;
                        span.font = piece.font;
                        span
                    })
                    .collect()
            })
            .collect()
    }
}

fn highlight(language: Option<&str>, code: &str, dark: bool) -> Vec<Vec<Piece>> {
    let mut stream = Stream::new(&highlighter::Settings {
        theme: if dark {
            highlighter::Theme::Base16Ocean
        } else {
            highlighter::Theme::InspiredGitHub
        },
        token: language.unwrap_or("txt").to_owned(),
    });
    code.lines()
        .map(|line| {
            let pieces = stream
                .highlight_line(line)
                .map(|(range, highlight)| Piece {
                    text: line[range].to_owned(),
                    color: highlight.color().map(|color| readable(color, dark)),
                    font: highlight.font(),
                })
                .collect();
            stream.commit();
            pieces
        })
        .collect()
}

/// Keep the language theme's colours when they have enough contrast against
/// Cove's code paper. Use the reading text colour for any faint token.
fn readable(color: Color, dark: bool) -> Color {
    let theme = if dark {
        &iced::Theme::Dark
    } else {
        &iced::Theme::Light
    };
    // The code paper follows the theme (Cove's warm field, or the neutral one
    // with a System or Custom accent), so a token keeps its colour only when
    // it is readable on every one of them.
    if code_papers(dark).all(|paper| contrast(color, paper) >= 4.5) {
        color
    } else {
        crate::ui::reading::field_hint(theme)
    }
}

/// Every code paper a document can be drawn on in light or dark mode.
fn code_papers(dark: bool) -> impl Iterator<Item = Color> {
    use crate::ui::scheme::{CoveTone, DEFAULT_SEED, Scheme};
    [
        (true, CoveTone::WarmCream),
        (true, CoveTone::SoftStone),
        (false, CoveTone::WarmCream),
    ]
    .into_iter()
    .map(move |(cove, tone)| {
        Scheme::new_with_tone(DEFAULT_SEED, dark, cove, tone).surface_container_highest
    })
}

fn contrast(a: Color, b: Color) -> f32 {
    let luminance = |color: Color| {
        let linear = |value: f32| {
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    };
    let a = luminance(a);
    let b = luminance(b);
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_every_character_of_each_line() {
        let highlights = Highlights::default();
        let code = "fn main() {\n    println!(\"hi\");\n}";
        for dark in [false, true] {
            let lines = highlights.lines(Some("rust"), code, dark);
            let text: Vec<String> = lines
                .iter()
                .map(|line| line.iter().map(|span| span.text.as_ref()).collect())
                .collect();
            assert_eq!(text, code.lines().collect::<Vec<_>>());
        }
    }

    #[test]
    fn token_colours_remain_legible_on_both_code_surfaces() {
        let sample = r#"fn score(n: f32) -> f32 {
    // Grading notes
    println!("score");
    n + 0.5
}"#;
        for dark in [false, true] {
            let theme = if dark {
                &iced::Theme::Dark
            } else {
                &iced::Theme::Light
            };
            let lines = Highlights::default().lines(Some("rust"), sample, dark);
            for background in code_papers(dark) {
                for span in lines.iter().flatten() {
                    let color = span.color.unwrap_or_else(|| super::super::code_text(theme));
                    assert!(
                        contrast(color, background) >= 4.5,
                        "dark={dark} on {background:?}: {:?}",
                        span.text
                    );
                }
            }
        }
    }

    #[test]
    fn colors_differ_between_themes() {
        let highlights = Highlights::default();
        let color = |dark| highlights.lines(Some("rust"), "fn main() {}", dark)[0][0].color;
        assert_ne!(color(false), color(true));
    }
}
