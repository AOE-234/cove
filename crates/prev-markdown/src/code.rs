//! Cached, theme-aware syntax colors for fenced Markdown code blocks.

use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use iced::Color;
use iced::widget::markdown::Uri;
use iced::widget::text::Span;

/// A highlighted piece of a line: its text and color.
#[derive(Debug, Clone)]
struct Piece {
    text: String,
    color: Option<Color>,
}

type Lines = Vec<Vec<Piece>>;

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
        let mut cache = self.blocks.borrow_mut();
        // Do not keep every intermediate version of a long editing session.
        if cache.len() >= 256 && !cache.contains_key(&key) {
            cache.clear();
        }
        let lines = cache
            .entry(key)
            .or_insert_with(|| highlight(language, code, dark));
        lines
            .iter()
            .map(|line| {
                line.iter()
                    .map(|piece| {
                        let mut span = Span::new(piece.text.clone());
                        span.color = piece.color;
                        span
                    })
                    .collect()
            })
            .collect()
    }
}

fn highlight(language: Option<&str>, code: &str, dark: bool) -> Vec<Vec<Piece>> {
    let mut lexer = Lexer::new(language.unwrap_or_default());
    code.lines().map(|line| lexer.line(line, dark)).collect()
}

#[derive(Clone, Copy, PartialEq)]
enum Language {
    Python,
    Rust,
    Script,
    Markup,
    Css,
    Sql,
    Shell,
    CFamily,
    Go,
    Json,
    Config,
    R,
    Tex,
    Markdown,
    Generic,
}

#[derive(Clone, Copy, PartialEq)]
enum Ink {
    Keyword,
    Type,
    String,
    Number,
    Comment,
    Attribute,
}

impl Ink {
    fn color(self, dark: bool) -> Color {
        // Paired inks for light and dark code paper, checked against every tone below.
        let (light, night) = match self {
            Self::Keyword => (0x873051, 0xffaac5),
            Self::Type => (0x58408a, 0xd4baff),
            Self::String => (0x175b47, 0x99dfbc),
            Self::Number => (0x854013, 0xffc48d),
            Self::Comment => (0x50595e, 0xb5c4c9),
            Self::Attribute => (0x135579, 0x92d5fa),
        };
        let rgb: u32 = if dark { night } else { light };
        Color::from_rgb8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
    }
}

struct Region {
    end: String,
    escapes: bool,
    ink: Ink,
}

struct Lexer {
    language: Language,
    region: Option<Region>,
    in_tag: bool,
}

impl Lexer {
    fn new(tag: &str) -> Self {
        use Language::*;
        let name = tag.split_whitespace().next().unwrap_or_default();
        let language = match name.to_ascii_lowercase().as_str() {
            "py" | "python" | "python3" => Python,
            "rust" | "rs" => Rust,
            "js" | "ts" | "jsx" | "tsx" | "javascript" | "typescript" => Script,
            "html" | "xml" | "svg" => Markup,
            "css" | "scss" => Css,
            "sql" => Sql,
            "sh" | "bash" | "zsh" | "shell" => Shell,
            "c" | "h" | "cpp" | "c++" | "cc" | "hpp" | "java" | "swift" => CFamily,
            "go" | "golang" => Go,
            "json" => Json,
            "yaml" | "yml" | "toml" => Config,
            "r" => R,
            "latex" | "tex" => Tex,
            "md" | "markdown" => Markdown,
            _ => Generic,
        };
        Self {
            language,
            region: None,
            in_tag: false,
        }
    }

    fn line(&mut self, mut text: &str, dark: bool) -> Vec<Piece> {
        let mut pieces: Vec<Piece> = Vec::new();
        while !text.is_empty() {
            let (len, ink) = self.token(text);
            let (part, rest) = text.split_at(len);
            text = rest;
            let color = ink.map(|i| i.color(dark));
            if let Some(last) = pieces.last_mut().filter(|p| p.color == color) {
                last.text.push_str(part);
            } else {
                pieces.push(Piece {
                    text: part.into(),
                    color,
                });
            }
        }
        pieces
    }

    // Consume a delimited run, carrying only unfinished multiline runs to the next line.
    fn region(
        &mut self,
        s: &str,
        start: usize,
        region: Region,
        multiline: bool,
    ) -> (usize, Option<Ink>) {
        let ink = Some(region.ink);
        let mut chars = s[start..].char_indices();
        while let Some((i, ch)) = chars.next() {
            if region.escapes && ch == '\\' {
                chars.next();
            } else if s[start + i..].starts_with(&region.end) {
                return (start + i + region.end.len(), ink);
            }
        }
        if multiline {
            self.region = Some(region);
        }
        (s.len(), ink)
    }

    fn token(&mut self, s: &str) -> (usize, Option<Ink>) {
        use Language::*;
        if let Some(open) = self.region.take() {
            return self.region(s, 0, open, true);
        }
        let lang = self.language;
        let ch = s.chars().next().unwrap();
        let plain = (ch.len_utf8(), None);
        let slash = matches!(lang, Rust | Script | CFamily | Go | Generic);
        let hash = matches!(lang, Python | R | Shell | Config | Generic);
        if (slash && s.starts_with("//"))
            || (hash && ch == '#')
            || (lang == Sql && s.starts_with("--"))
            || (lang == Tex && ch == '%')
        {
            return (s.len(), Some(Ink::Comment));
        }
        if (slash || matches!(lang, Css | Sql)) && s.starts_with("/*") {
            return self.region(
                s,
                2,
                Region {
                    end: "*/".into(),
                    escapes: false,
                    ink: Ink::Comment,
                },
                true,
            );
        }
        if matches!(lang, Markup | Markdown) && s.starts_with("<!--") {
            return self.region(
                s,
                4,
                Region {
                    end: "-->".into(),
                    escapes: false,
                    ink: Ink::Comment,
                },
                true,
            );
        }
        if lang == Markup {
            if ch == '<' {
                self.in_tag = true;
                return (
                    prefix(s, |c| c.is_alphanumeric() || "</:!?_-".contains(c)),
                    Some(Ink::Keyword),
                );
            }
            if ch == '>' {
                self.in_tag = false;
                return (1, Some(Ink::Keyword));
            }
            if !self.in_tag {
                return (prefix(s, |c| c != '<'), None);
            }
        }
        if lang == Tex {
            if ch == '\\' {
                let name = prefix(&s[1..], |c| c.is_ascii_alphabetic());
                return (
                    1 + if name == 0 {
                        s[1..].chars().next().map_or(0, char::len_utf8)
                    } else {
                        name
                    },
                    Some(Ink::Keyword),
                );
            }
            return plain;
        }
        if lang == Markdown && ch != '`' {
            return if ch == '#' {
                (s.len(), Some(Ink::Keyword))
            } else {
                plain
            };
        }
        if lang == Rust && (s.starts_with('r') || s.starts_with("br")) {
            let base = if ch == 'b' { 2 } else { 1 };
            let hashes = prefix(&s[base..], |c| c == '#');
            if s[base + hashes..].starts_with('"') {
                let end = format!("\"{}", &s[base..base + hashes]);
                return self.region(
                    s,
                    base + hashes + 1,
                    Region {
                        end,
                        escapes: false,
                        ink: Ink::String,
                    },
                    true,
                );
            }
        }
        if lang == Rust
            && ch == '\''
            && s[1..].starts_with(|c: char| c.is_alphabetic() || c == '_')
            && s.chars().nth(2) != Some('\'')
        {
            return plain; // lifetime, not a character literal
        }
        if ch == '"'
            || ch == '\''
            || (ch == '`' && matches!(lang, Script | Shell | Go | Markdown | Sql | Generic))
        {
            let triple = matches!(lang, Python | Config)
                && (s.starts_with("\"\"\"") || s.starts_with("'''"));
            let len = if triple { 3 } else { 1 };
            let escapes = !(lang == Go && ch == '`' || lang == Shell && ch == '\'');
            let multiline = triple || ch == '`' || matches!(lang, Shell | Sql | Rust | Markup);
            return self.region(
                s,
                len,
                Region {
                    end: s[..len].into(),
                    escapes,
                    ink: Ink::String,
                },
                multiline,
            );
        }
        if ch.is_ascii_digit() || (ch == '.' && s[1..].starts_with(|c: char| c.is_ascii_digit())) {
            return (number_len(s), Some(Ink::Number));
        }
        if ch.is_alphabetic() || ch == '_' || (lang == Css && ch == '-') {
            let len = prefix(s, |c| {
                c.is_alphanumeric()
                    || c == '_'
                    || (matches!(lang, Css | Markup | Config) && c == '-')
            });
            let word = &s[..len];
            let ink = match lang {
                Markup => Some(Ink::Attribute),
                Css | Config if s[len..].trim_start().starts_with([':', '=']) => {
                    Some(Ink::Attribute)
                }
                Sql => SQL
                    .split_ascii_whitespace()
                    .any(|w| word.eq_ignore_ascii_case(w))
                    .then_some(Ink::Keyword),
                Json => matches!(word, "true" | "false" | "null").then_some(Ink::Keyword),
                _ if KEYWORDS.split_ascii_whitespace().any(|w| word == w) => Some(Ink::Keyword),
                _ if ch.is_uppercase() || TYPES.split_ascii_whitespace().any(|w| word == w) => {
                    Some(Ink::Type)
                }
                _ => None,
            };
            return (len, ink);
        }
        plain
    }
}

fn prefix(s: &str, accept: impl Fn(char) -> bool) -> usize {
    s.find(|c| !accept(c)).unwrap_or(s.len())
}

fn number_len(s: &str) -> usize {
    if s.starts_with("0x") || s.starts_with("0X") {
        return 2 + prefix(&s[2..], |c| c.is_ascii_hexdigit() || c == '_');
    }
    let digits = |c: char| c.is_ascii_digit() || c == '_';
    let mut n = prefix(s, digits);
    if s[n..].starts_with('.') && !s[n..].starts_with("..") {
        n += 1 + prefix(&s[n + 1..], digits);
    }
    if s[n..].starts_with(['e', 'E']) {
        let exp = n + 1 + usize::from(s[n + 1..].starts_with(['+', '-']));
        if s[exp..].starts_with(digits) {
            n = exp + prefix(&s[exp..], digits);
        }
    }
    n
}

const KEYWORDS: &str = "as async await break case catch class const continue def default do else enum export
    extends false False fn for from func function if impl import in interface let match mod mut new null
    None not of pass pub return self static struct super switch this throw trait true True try type use var
    while with yield and or is lambda elif except finally raise assert del global nonlocal where loop move
    ref unsafe dyn crate extern abstract public private protected final package void namespace using typedef
    template sizeof virtual override throws implements defer guard protocol go range chan select map
    then fi done esac echo local source exit NULL TRUE FALSE library require repeat next";
const TYPES: &str =
    "int float double bool char long short unsigned signed string number boolean str
    i8 i16 i32 i64 i128 isize u8 u16 u32 u64 u128 usize f32 f64";
const SQL: &str = "select from where join inner outer left right full on and or not distinct as order by
    asc desc group having limit offset union all insert into values update set delete create table drop
    alter index primary key null is like in count sum avg min max case when then else end with exists";

/// Every code paper a document can be drawn on in light or dark mode.
#[cfg(test)]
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

#[cfg(test)]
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

    #[test]
    fn recognizes_fence_languages_and_keeps_unicode_and_spacing() {
        use Ink::*;
        for (tag, source, expected, ink) in [
            (" Py linenums", "def café(x): # 😀", "def", Keyword),
            ("python", "n = 9 // 2 # floor", "# floor", Comment),
            ("rs", "fn f<'a>(p: &'a Paper)", "Paper", Type),
            ("rust", "let n: u32 = 0xff;", "0xff", Number),
            ("JS", r#"const s = "a\"//b";"#, r#""a\"//b""#, String),
            ("TsX", "interface Foo {}", "interface", Keyword),
            ("json", r#"{"a":true,"n":-1.23e+4}"#, "1.23e+4", Number),
            ("sql", "sElEcT 'hi' -- note", "sElEcT", Keyword),
            ("sql", "SELECT '--' -- note", "-- note", Comment),
            ("bash", "echo '#!' # note", "# note", Comment),
            ("html", r#"<a href="x">can't</a>"#, "href", Attribute),
            ("svg", r#"<path d="1"/>"#, "<path", Keyword),
            ("css", ".a { font-size: 12px; }", "font-size", Attribute),
            ("LaTeX", r"\alpha \% % note", "% note", Comment),
            ("tex", r"\section{A}", r"\section", Keyword),
            ("cpp", "int value;", "int", Type),
            ("go", "func f() {}", "func", Keyword),
            ("yaml", "name: Ada", "name", Attribute),
            ("toml", "name = 'Ada'", "name", Attribute),
            ("R", "x <- TRUE # test", "TRUE", Keyword),
            ("markdown", "# Heading", "# Heading", Keyword),
            ("unlisted", "return\t42 // 😀", "return", Keyword),
            ("unlisted", "return\t42 // 😀", "// 😀", Comment),
            ("other", "x = '#tag' # tail", "'#tag'", String),
            ("other", "x = '#tag' # tail", "# tail", Comment),
        ] {
            let lines = highlight(Some(tag), source, false);
            let pieces = &lines[0];
            assert_eq!(
                pieces
                    .iter()
                    .map(|p| p.text.as_str())
                    .collect::<std::string::String>(),
                source
            );
            assert!(
                pieces
                    .iter()
                    .any(|p| p.text == expected && p.color == Some(ink.color(false))),
                "{tag}: {pieces:?}"
            );
        }
    }

    #[test]
    fn multiline_runs_end_at_the_correct_delimiter() {
        for (tag, opening, closing, ink) in [
            ("cpp", "/* open", "*/", Ink::Comment),
            ("html", "<!-- open", "-->", Ink::Comment),
            ("py", "x = '''open", "'''", Ink::String),
            ("python", "x = \"\"\"open", "\"\"\"", Ink::String),
            ("rust", "let x = r##\"open \"#", "\"##", Ink::String),
            ("ts", "const x = `open", "`", Ink::String),
        ] {
            let source = format!("{opening}\r\n\r\n// β # %\n{closing} tail");
            let lines = highlight(Some(tag), &source, true);
            assert!(lines[1].is_empty());
            assert_eq!(lines[2].len(), 1);
            assert_eq!(lines[2][0].color, Some(ink.color(true)));
            assert_eq!(lines[3][0].text, closing);
            assert_eq!(lines[3][0].color, Some(ink.color(true)));
            assert_eq!(lines[3][1].color, None);
        }
    }

    #[test]
    fn every_ink_meets_contrast_on_every_paper() {
        use Ink::*;
        for dark in [false, true] {
            for paper in code_papers(dark) {
                for ink in [Keyword, Type, String, Number, Comment, Attribute] {
                    let color = ink.color(dark);
                    let ratio = contrast(color, paper);
                    assert!(ratio >= 4.5, "{color:?} on {paper:?}: {ratio}");
                }
            }
        }
    }
}
