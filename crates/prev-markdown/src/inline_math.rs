//! Inline `$…$` math is drawn by the Markdown widget in the interface library,
//! which writes a superscript with the small raised characters fonts have
//! (`mc²`). When one character has no raised form, such as the minus sign it
//! makes of `-` or the `∘` of `\circ`, it gives up and prints `^(…)` as text:
//! `$\text{mol}^{-1}$` showed "mol^(−1)" and `$\Delta G^{\circ\prime}$` showed
//! "Δ G^(∘′)". The library is not ours to change, so before it reads the
//! document each inline superscript that can be written in raised characters
//! is handed to it already raised, as upright text in the same math font.
//!
//! Only the copy that is drawn changes; the document's own text, which is
//! edited and saved, never does. Code, display math and dollar amounts are
//! found with the same Markdown reader the widget uses, so they are left
//! exactly as they are.

use std::borrow::Cow;

/// `source` with every inline-math superscript the widget cannot raise
/// written out raised, or `source` itself when there is none.
pub(super) fn prepare(source: &str) -> Cow<'_, str> {
    if !source.contains('$') || !source.contains('^') {
        return Cow::Borrowed(source);
    }
    use pulldown_cmark::{Event, Options, Parser};
    let options = Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
        | Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS
        | Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_MATH;
    let mut edits = Vec::new();
    for (event, range) in Parser::new_ext(source, options).into_offset_iter() {
        let Event::InlineMath(_) = event else {
            continue;
        };
        let Some(inner) = source
            .get(range.clone())
            .and_then(|math| math.strip_prefix('$'))
            .and_then(|math| math.strip_suffix('$'))
        else {
            continue;
        };
        if let Some(raised) = raise_superscripts(inner) {
            edits.push((range.start + 1..range.end - 1, raised));
        }
    }
    if edits.is_empty() {
        return Cow::Borrowed(source);
    }
    let mut out = String::with_capacity(source.len() + 16 * edits.len());
    let mut at = 0;
    for (range, raised) in edits {
        out.push_str(&source[at..range.start]);
        out.push_str(&raised);
        at = range.end;
    }
    out.push_str(&source[at..]);
    Cow::Owned(out)
}

/// `latex` with each `^{…}` (or `^x`, `^\cmd`) whose every character has a
/// raised form replaced by `\text{…}` holding those raised characters. `None`
/// when nothing changes. A superscript with a character that cannot be
/// raised is left for the widget as before.
fn raise_superscripts(latex: &str) -> Option<String> {
    let chars: Vec<char> = latex.chars().collect();
    let mut out = String::with_capacity(latex.len());
    let mut changed = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' && i + 1 < chars.len() && !chars[i + 1].is_ascii_alphabetic() {
            // An escaped character, such as `\^` or `\{`, stays as it is.
            out.push(c);
            out.push(chars[i + 1]);
            i += 2;
            continue;
        }
        if c != '^' {
            out.push(c);
            i += 1;
            continue;
        }
        let Some((group, end)) = group_after(&chars, i + 1) else {
            out.push(c);
            i += 1;
            continue;
        };
        match raised(&group) {
            Some(text) => {
                out.push_str("\\text{");
                out.push_str(&text);
                out.push('}');
                changed = true;
            }
            None => out.extend(&chars[i..end]),
        }
        i = end;
    }
    changed.then_some(out)
}

/// The superscript's content starting at `start` (after `^`): a braced
/// group, a single command such as `\circ`, or one character, and where it
/// ends.
fn group_after(chars: &[char], start: usize) -> Option<(String, usize)> {
    let mut i = start;
    while i < chars.len() && chars[i] == ' ' {
        i += 1;
    }
    match chars.get(i)? {
        '{' => {
            let mut depth = 1usize;
            let mut j = i + 1;
            while j < chars.len() {
                match chars[j] {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some((chars[i + 1..j].iter().collect(), j + 1));
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            None
        }
        '\\' => {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_ascii_alphabetic() {
                j += 1;
            }
            (j > i + 1).then(|| (chars[i..j].iter().collect(), j))
        }
        '}' => None,
        &c => Some((c.to_string(), i + 1)),
    }
}

/// The group written in raised characters, if every part has one.
fn raised(group: &str) -> Option<String> {
    let chars: Vec<char> = group.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' {
            let start = i + 1;
            let mut j = start;
            while j < chars.len() && chars[j].is_ascii_alphabetic() {
                j += 1;
            }
            let command: String = chars[start..j].iter().collect();
            out.push(match command.as_str() {
                "circ" | "degree" => '°',
                "prime" => '′',
                "ast" => '*',
                "dagger" => '†',
                "ddagger" => '‡',
                _ => return None,
            });
            i = j;
            continue;
        }
        i += 1;
        if c.is_whitespace() || c == '{' || c == '}' {
            continue;
        }
        out.push(raise(c)?);
    }
    (!out.is_empty()).then_some(out)
}

/// One character's raised form: the same table the widget uses, plus the
/// minus sign and the marks a superscript is often made of.
fn raise(c: char) -> Option<char> {
    Some(match c {
        '0' => '⁰',
        '1' => '¹',
        '2' => '²',
        '3' => '³',
        '4' => '⁴',
        '5' => '⁵',
        '6' => '⁶',
        '7' => '⁷',
        '8' => '⁸',
        '9' => '⁹',
        '+' => '⁺',
        '-' | '−' => '⁻',
        '=' => '⁼',
        '(' => '⁽',
        ')' => '⁾',
        '\'' | '′' => '′',
        '∘' | '°' => '°',
        '*' => '*',
        'a' => 'ᵃ',
        'b' => 'ᵇ',
        'c' => 'ᶜ',
        'd' => 'ᵈ',
        'e' => 'ᵉ',
        'f' => 'ᶠ',
        'g' => 'ᵍ',
        'h' => 'ʰ',
        'i' => 'ⁱ',
        'j' => 'ʲ',
        'k' => 'ᵏ',
        'l' => 'ˡ',
        'm' => 'ᵐ',
        'n' => 'ⁿ',
        'o' => 'ᵒ',
        'p' => 'ᵖ',
        'r' => 'ʳ',
        's' => 'ˢ',
        't' => 'ᵗ',
        'u' => 'ᵘ',
        'v' => 'ᵛ',
        'w' => 'ʷ',
        'x' => 'ˣ',
        'y' => 'ʸ',
        'z' => 'ᶻ',
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::widget::markdown;

    /// What the reader sees of a document: every paragraph's and table
    /// cell's text, as the widget lays it out.
    fn shown(source: &str) -> String {
        let style = super::super::settings(&iced::Theme::Light, 16.).style;
        let mut text = Vec::new();
        fn walk(items: &[markdown::Item], style: markdown::Style, text: &mut Vec<String>) {
            for item in items {
                match item {
                    markdown::Item::Paragraph(t) | markdown::Item::Heading(_, t) => text.push(
                        t.spans(style)
                            .iter()
                            .map(|s| s.text.as_ref())
                            .collect(),
                    ),
                    markdown::Item::Table { columns, rows } => {
                        for column in columns {
                            walk(&column.header, style, text);
                        }
                        for row in rows {
                            for cell in row.cells() {
                                walk(cell, style, text);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        let items: Vec<_> = markdown::parse(&prepare(source)).collect();
        walk(&items, style, &mut text);
        text.join("\n")
    }

    #[test]
    fn inline_superscripts_render_raised_never_as_caret_text() {
        let cases = [
            (r"Energy is $\text{kJ}\cdot\text{mol}^{-1}$ here.", "mol⁻¹"),
            (r"Free energy $\Delta G^{\circ\prime}$ at pH 7.", "G°′"),
            (r"Area $x^2$ grows.", "x²"),
            (r"Water is $H_2O$.", "H₂O"),
            (r"Rate $k^{-1}$ and $10^{-3}$.", "10⁻³"),
        ];
        for (source, expected) in cases {
            let text = shown(source);
            assert!(!text.contains("^("), "{source:?} showed {text:?}");
            assert!(!text.contains('^'), "{source:?} showed {text:?}");
            assert!(text.contains(expected), "{source:?} showed {text:?}");
        }
    }

    #[test]
    fn table_cells_render_inline_math_raised() {
        let source = "| Quantity | Value |\n| --- | --- |\n\
            | $\\Delta G^{\\circ\\prime}$ | $-30.5\\ \\text{kJ}\\cdot\\text{mol}^{-1}$ |\n";
        let text = shown(source);
        assert!(!text.contains("^("), "{text:?}");
        assert!(text.contains("G°′"), "{text:?}");
        assert!(text.contains("mol⁻¹"), "{text:?}");
    }

    #[test]
    fn code_display_math_and_money_stay_exactly_as_written() {
        let source = "Cost $5 and $10.\n\n`$x^{-1}$` in code.\n\n\
            ```\nlet y = \"$a^{-1}$\";\n```\n\n$$\nE^{-1}\n$$\n";
        assert!(matches!(prepare(source), Cow::Borrowed(_)));
        let math = "See $x^{-1}$ and `$y^{-1}$`.";
        assert_eq!(prepare(math), r"See $x\text{⁻¹}$ and `$y^{-1}$`.");
    }

    #[test]
    fn superscripts_without_a_raised_form_are_left_alone() {
        assert_eq!(raise_superscripts(r"x^{q}"), None);
        assert_eq!(raise_superscripts(r"e^{\pi i}"), None);
        assert_eq!(raise_superscripts(r"a \^ b"), None);
        assert_eq!(
            raise_superscripts(r"\text{mol}^{-1}").as_deref(),
            Some(r"\text{mol}\text{⁻¹}")
        );
        assert_eq!(raise_superscripts(r"G^\circ").as_deref(), Some(r"G\text{°}"));
    }
}
