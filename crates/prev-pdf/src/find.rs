//! Matching what someone types into Find against document text, the way
//! Find works on the Mac: case and accents are ignored, curly and straight
//! quotes are the same, any run of spaces or line breaks matches a space,
//! and a word broken by a hyphen at the end of a line still matches whole.
//!
//! PDF pages and Markdown documents both match through here, so a word
//! found in one is found the same way in the other.

use std::ops::Range;

use unicode_normalization::char::{decompose_compatible, is_combining_mark};

/// Calls `out` with what `ch` matches as: lower case, without accents,
/// with typographic quotes, dashes and ligatures made plain, and every kind
/// of space as `' '`. Invisible characters (zero-width spaces, soft
/// hyphens) produce nothing.
pub fn fold(ch: char, out: &mut impl FnMut(char)) {
    // Nearly every letter, answered as the steps below would.
    if ch.is_ascii() {
        return out(match ch {
            '`' => '\'',
            ch if ch.is_whitespace() => ' ',
            ch => ch.to_ascii_lowercase(),
        });
    }
    fold_any(ch, out);
}

fn fold_any(ch: char, out: &mut impl FnMut(char)) {
    match ch {
        '\u{00ad}' | '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{2060}' | '\u{feff}' => return,
        _ => {}
    }
    if ch.is_whitespace() {
        out(' ');
        return;
    }
    for lower in ch.to_lowercase() {
        decompose_compatible(lower, |part| {
            if is_combining_mark(part) {
                return;
            }
            // Decomposition can bring back capitals (such as from Ⅸ).
            for part in part.to_lowercase() {
                out(match part {
                    '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}' | '\u{2032}' | '`' => '\'',
                    '\u{201c}' | '\u{201d}' | '\u{201e}' | '\u{201f}' | '\u{2033}' => '"',
                    '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2013}' | '\u{2014}' | '\u{2212}' => {
                        '-'
                    }
                    part if part.is_whitespace() => ' ',
                    part => part,
                });
            }
        });
    }
}

/// `text` folded, without the spaces and hyphens a match may pass over. Text
/// that does not hold a query's letters has no match of it.
pub fn letters(text: impl Iterator<Item = char>) -> String {
    let mut letters = String::new();
    for ch in text {
        fold(ch, &mut |folded| {
            if folded != ' ' && folded != '-' {
                letters.push(folded);
            }
        });
    }
    letters
}

/// What to look for, folded, with its spaces collapsed and trimmed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern {
    chars: Vec<char>,
}

impl Pattern {
    /// `None` when `query` has nothing to look for.
    pub fn new(query: &str) -> Option<Pattern> {
        let mut chars = Vec::with_capacity(query.len());
        for ch in query.chars() {
            fold(ch, &mut |folded| {
                if folded == ' ' && chars.last().is_none_or(|last| *last == ' ') {
                    return;
                }
                chars.push(folded);
            });
        }
        while chars.last() == Some(&' ') {
            chars.pop();
        }
        (!chars.is_empty()).then_some(Pattern { chars })
    }
}

/// One folded character of the text being searched.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Unit<S> {
    pub ch: char,
    /// Where it came from, such as a character's place on a page.
    pub source: S,
    /// Part of a line-end hyphen and the break after it, which a match may
    /// pass over: "glyco-" at the end of one line and "gen" at the start of
    /// the next match "glycogen".
    pub joiner: bool,
}

/// Every place `pattern` occurs in `units`, without overlaps, as ranges of
/// `units`. Each range starts and ends on a character the pattern names.
pub fn find<S>(units: &[Unit<S>], pattern: &Pattern) -> Vec<Range<usize>> {
    let first = pattern.chars[0];
    let mut found = Vec::new();
    let mut start = 0;
    while start < units.len() {
        if units[start].ch == first
            && let Some(end) = match_at(units, start, &pattern.chars)
        {
            found.push(start..end);
            start = end;
        } else {
            start += 1;
        }
    }
    found
}

/// The end of a match of `pattern` starting at `units[start]`, if one.
fn match_at<S>(units: &[Unit<S>], start: usize, pattern: &[char]) -> Option<usize> {
    let (mut at, mut next) = (start, 0);
    while next < pattern.len() {
        let unit = units.get(at)?;
        let wanted = pattern[next];
        if wanted == ' ' {
            if unit.ch != ' ' {
                return None;
            }
            while units.get(at).is_some_and(|unit| unit.ch == ' ') {
                at += 1;
            }
            next += 1;
        } else if unit.ch == wanted {
            at += 1;
            next += 1;
        } else if unit.joiner && next > 0 {
            // Pass over a line-end hyphen and the break after it.
            at += 1;
            while units
                .get(at)
                .is_some_and(|unit| unit.joiner && unit.ch == ' ')
            {
                at += 1;
            }
        } else {
            return None;
        }
    }
    // A match never ends on a hyphen or break it passed over.
    Some(at)
}

/// Where `query` occurs in `text`, as byte ranges of `text`.
pub fn find_in(text: &str, query: &str) -> Vec<Range<usize>> {
    let Some(pattern) = Pattern::new(query) else {
        return Vec::new();
    };
    pattern.ranges(text)
}

impl Pattern {
    pub fn ranges(&self, text: &str) -> Vec<Range<usize>> {
        let mut units = Vec::with_capacity(text.len());
        for (offset, ch) in text.char_indices() {
            let end = offset + ch.len_utf8();
            fold(ch, &mut |folded| {
                units.push(Unit {
                    ch: folded,
                    source: offset..end,
                    joiner: false,
                })
            });
        }
        find(&units, self)
            .into_iter()
            .map(|range| units[range.start].source.start..units[range.end - 1].source.end)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found<'a>(text: &'a str, query: &str) -> Vec<&'a str> {
        find_in(text, query)
            .into_iter()
            .map(|range| &text[range])
            .collect()
    }

    #[test]
    fn ignores_case_accents_and_quote_styles() {
        assert_eq!(
            found("Glycogen and GLYCOGEN", "glycogen"),
            ["Glycogen", "GLYCOGEN"]
        );
        assert_eq!(found("a café, a CAFÉ", "cafe"), ["café", "CAFÉ"]);
        assert_eq!(found("the cell’s wall", "cell's"), ["cell’s"]);
        assert_eq!(found("“quoted”", "\"quoted\""), ["“quoted”"]);
        assert_eq!(found("pre–exam", "pre-exam"), ["pre–exam"]);
        assert_eq!(found("the ﬁrst", "first"), ["ﬁrst"]);
    }

    #[test]
    fn plain_letters_fold_as_any_letter_does() {
        for ch in '\0'..='\u{7f}' {
            let (mut quick, mut full) = (Vec::new(), Vec::new());
            fold(ch, &mut |ch| quick.push(ch));
            fold_any(ch, &mut |ch| full.push(ch));
            assert_eq!(quick, full, "{ch:?}");
        }
    }

    /// Find passes over a page whose letters do not hold the query's.
    #[test]
    fn text_with_a_match_holds_the_letters_of_the_query() {
        for (text, query) in [
            ("a CAFÉ", "cafe"),
            ("the ﬁrst", "  First "),
            ("“quoted”", "\"quoted\""),
            ("pre–exam", "pre-exam"),
            ("glycogen\u{a0} \u{200b}synthase", "glycogen synthase"),
            ("en\u{ad} ergy", "energy"),
            ("glyco- gen", "glycogen"),
            ("glyco- gen", "glyco-gen"),
        ] {
            assert!(letters(text.chars()).contains(&letters(query.chars())));
        }
        assert!(!letters("glucose".chars()).contains("glycogen"));
    }

    #[test]
    fn any_run_of_spaces_matches_a_space() {
        assert_eq!(
            found("glycogen   synthase", "glycogen synthase"),
            ["glycogen   synthase"]
        );
        assert_eq!(
            found("glycogen\u{a0}synthase", "glycogen  synthase "),
            ["glycogen\u{a0}synthase"]
        );
        assert!(found("glycogensynthase", "glycogen synthase").is_empty());
    }

    #[test]
    fn matches_do_not_overlap_and_blank_queries_find_nothing() {
        assert_eq!(found("aaaa", "aa"), ["aa", "aa"]);
        assert!(found("text", "").is_empty());
        assert!(found("text", "   ").is_empty());
    }

    #[test]
    fn a_hyphen_at_a_line_end_joins_the_word() {
        let mut units = Vec::new();
        for (index, ch) in "glyco- gen".chars().enumerate() {
            units.push(Unit {
                ch,
                source: index,
                joiner: index == 5 || index == 6,
            });
        }
        let pattern = Pattern::new("glycogen").unwrap();
        assert_eq!(find(&units, &pattern), std::slice::from_ref(&(0..10)));
        let literal = Pattern::new("glyco-gen").unwrap();
        assert_eq!(find(&units, &literal), std::slice::from_ref(&(0..10)));
        // Not a match that only ends on the hyphen.
        assert!(find(&units, &Pattern::new("glyco gen").unwrap()).is_empty());
    }
}
