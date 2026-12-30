//! What the formatting bar and a ticked box do to a document's Markdown.
//! Everything here works on plain text and offsets into it, with no window or
//! editor, and finds bold, code, links and boxes with the Markdown reader the
//! page is drawn with, so the two never disagree.
use std::ops::Range;

use iced::widget::{markdown, text_editor::Position};
use prev_chrome::shortcuts::Format;
use pulldown_cmark::{Event, Options, Parser, Tag};

/// What the page itself is read with.
fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_MATH
}

/// Reads `text` as the page does, past the information it may begin with.
pub(super) fn read(text: &str) -> impl Iterator<Item = (Event<'_>, Range<usize>)> {
    let start = markdown::front_matter(text);
    Parser::new_ext(&text[start..], options())
        .into_offset_iter()
        .map(move |(event, range)| (event, start + range.start..start + range.end))
}

/// The addresses links and pictures are given elsewhere in a text, by name.
pub(super) struct Definitions<'a>(Vec<(String, &'a str)>);

fn name(words: &str) -> String {
    let words: Vec<_> = words.split_whitespace().collect();
    words.join(" ").to_lowercase()
}

pub(super) fn definitions(text: &str) -> Definitions<'_> {
    let text = &text[markdown::front_matter(text)..];
    let reader = Parser::new_ext(text, options());
    let named = reader.reference_definitions().iter();
    Definitions(
        named
            .map(|(n, at)| (name(n), &text[at.span.clone()]))
            .collect(),
    )
}

impl Definitions<'_> {
    /// Those that `words` may name, one on each line.
    pub(super) fn used_in(&self, words: &str) -> String {
        if self.0.is_empty() || !words.contains('[') {
            return String::new();
        }
        let words = name(words);
        let used = self
            .0
            .iter()
            .filter(|(name, _)| words.contains(name.as_str()));
        used.map(|(_, line)| format!("{}\n", line.trim_end()))
            .collect()
    }
}

type Edits = Vec<(Range<usize>, String)>;

/// `text` with `format` put on or taken off `selection`, and what is selected
/// afterwards. `None` when there is nothing to change.
pub(super) fn apply(
    text: &str,
    selection: Range<usize>,
    format: Format,
) -> Option<(String, Range<usize>)> {
    let edits = match format {
        Format::Code if text[selection.clone()].contains(['\r', '\n']) => fence(text, &selection),
        Format::Bold | Format::Italic | Format::Code => inline(text, &selection, format),
        Format::Heading | Format::List | Format::Checklist | Format::Quote => {
            lines_as(text, &selection, format)
        }
        Format::Link => return Some(link(text, &selection)),
        Format::Divider => return Some(divider(text, &selection)),
    };
    let first = edits.first()?.0.clone();
    let mut changed = String::with_capacity(text.len() + 64);
    let mut at = 0;
    for (range, new) in &edits {
        changed.push_str(&text[at..range.start]);
        changed.push_str(new);
        at = range.end;
    }
    changed.push_str(&text[at..]);
    let selection = if selection.is_empty() {
        let caret = if edits.len() == 1 && first == selection && !block(format) {
            selection.start + edits[0].1.len() / 2
        } else {
            moved(&edits, selection.start, block(format) || first == selection)
        };
        caret..caret
    } else {
        let start = moved(&edits, selection.start, true);
        start..moved(&edits, selection.end, false).max(start)
    };
    Some((changed, selection))
}

/// Whether `format` is on for the whole of `selection`, so choosing it again
/// takes it off.
pub(super) fn active(text: &str, selection: &Range<usize>, format: Format) -> bool {
    let kinds = || targets(text, selection).into_iter().map(|line| line.kind);
    match format {
        Format::Bold | Format::Italic | Format::Code => {
            let spans = spans(text, selection, format);
            let parts = parts(text, selection);
            let on = |part: &Range<usize>| {
                holding(&spans, part).is_some()
                    || part.is_empty() && between(text, part.start, format).is_some()
            };
            !parts.is_empty() && parts.iter().all(on)
        }
        Format::Link => holding(&spans(text, selection, format), selection).is_some(),
        Format::Heading => matches!(kinds().next(), Some(Kind::Heading(_))),
        Format::List => kinds().all(|kind| kind == Kind::Bullet),
        Format::Checklist => kinds().all(|kind| kind == Kind::Task),
        Format::Quote => lines(text, selection)
            .into_iter()
            .all(|line| text[line].trim_start().starts_with('>')),
        Format::Divider => false,
    }
}

/// Flips the `index`th box the page draws, when it still shows `done`.
/// Those in numbered lists are only drawn, so theirs are not counted.
pub(super) fn tick(text: &str, index: usize, done: bool) -> Option<String> {
    let mut numbered = Vec::new();
    let mut seen = 0;
    for (event, range) in read(text) {
        match event {
            Event::Start(Tag::List(start)) => numbered.push(start.is_some()),
            Event::End(pulldown_cmark::TagEnd::List(_)) => {
                numbered.pop();
            }
            Event::TaskListMarker(ticked) if numbered.last() == Some(&false) => {
                if seen == index {
                    let mark = range.start + text[range].find('[')? + 1;
                    let end = mark + text[mark..].chars().next()?.len_utf8();
                    let new = if ticked { " " } else { "x" };
                    return (ticked == done)
                        .then(|| format!("{}{new}{}", &text[..mark], &text[end..]));
                }
                seen += 1;
            }
            _ => {}
        }
    }
    None
}

pub(super) fn ending(text: &str, at: usize) -> usize {
    match text.as_bytes()[at..] {
        [b'\r', b'\n', ..] | [b'\n', b'\r', ..] => 2,
        [b'\r' | b'\n', ..] => 1,
        _ => 0,
    }
}

pub(super) fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind(['\r', '\n']).map_or(0, |i| i + 1)
}

pub(super) fn line_end(text: &str, at: usize) -> usize {
    text[at..].find(['\r', '\n']).map_or(text.len(), |i| at + i)
}

/// The line and column of `offset`, as the editor counts them.
pub(super) fn position(text: &str, offset: usize) -> (usize, usize) {
    let (mut line, mut start) = (0, 0);
    loop {
        let end = line_end(text, start);
        if offset <= end || end == text.len() {
            return (line, offset.min(end).saturating_sub(start));
        }
        start = end + ending(text, end);
        line += 1;
    }
}

/// Where in `text` a line and column of the editor are.
pub(super) fn offset(text: &str, at: Position) -> usize {
    let mut start = 0;
    for _ in 0..at.line {
        let end = line_end(text, start);
        start = end + ending(text, end);
    }
    text.floor_char_boundary(start.saturating_add(at.column).min(line_end(text, start)))
}

/// Where `words`, whose lines end in a line feed as copied ones do, stop when
/// `text` reads them from `start`.
pub(super) fn reading(text: &str, start: usize, words: &str) -> Option<usize> {
    let mut at = start;
    for (i, line) in words.split('\n').enumerate() {
        if i > 0 {
            at += Some(ending(text, at)).filter(|&length| length > 0)?;
        }
        at += text[at..].starts_with(line).then_some(line.len())?;
    }
    Some(at)
}

fn new_line(text: &str) -> &str {
    let end = line_end(text, 0);
    match ending(text, end) {
        0 => "\n",
        length => &text[end..end + length],
    }
}

fn lines(text: &str, selection: &Range<usize>) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut start = line_start(text, selection.start);
    loop {
        let end = line_end(text, start);
        found.push(start..end);
        start = end + ending(text, end);
        if end == text.len() || start >= selection.end {
            return found;
        }
    }
}

fn above(text: &str, start: usize) -> Option<Range<usize>> {
    let before = &text[..start];
    let pair = before.ends_with("\r\n") || before.ends_with("\n\r");
    let end = start.checked_sub(if pair { 2 } else { 1 })?;
    Some(line_start(text, end)..end)
}

fn below(text: &str, end: usize) -> Option<Range<usize>> {
    let start = end + ending(text, end);
    (start > end).then(|| start..line_end(text, start))
}

/// `selection` with the lines around it, up to the blank line on either side.
pub(super) fn paragraph(text: &str, selection: &Range<usize>) -> Range<usize> {
    let written = |line: &Range<usize>| !text[line.clone()].trim().is_empty();
    let mut start = line_start(text, selection.start);
    while let Some(line) = above(text, start).filter(written) {
        start = line.start;
    }
    let mut end = line_end(text, selection.end);
    while let Some(line) = below(text, end).filter(written) {
        end = line.end;
    }
    start..end
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Plain,
    Heading(usize),
    Bullet,
    Number,
    Task,
}

struct Line {
    kind: Kind,
    marker: Range<usize>,
}

fn classify(text: &str, line: Range<usize>) -> Line {
    let mut start = line.start;
    loop {
        let rest = text[start..line.end].trim_start_matches([' ', '\t']);
        start = line.end - rest.len();
        let Some(inner) = rest.strip_prefix('>') else {
            break;
        };
        start = line.end - inner.len();
    }
    let rest = &text[start..line.end];
    let hashes = rest.bytes().take_while(|&b| b == b'#').count();
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let after = &rest[digits..];
    let (kind, length) = if (1..=6).contains(&hashes)
        && (rest.len() == hashes || rest[hashes..].starts_with([' ', '\t']))
    {
        (Kind::Heading(hashes), (hashes + 1).min(rest.len()))
    } else if ["- ", "* ", "+ "].iter().any(|mark| rest.starts_with(mark)) {
        let task = ["[ ] ", "[x] ", "[X] "]
            .iter()
            .any(|mark| rest[2..].starts_with(mark));
        if task {
            (Kind::Task, 6)
        } else {
            (Kind::Bullet, 2)
        }
    } else if (1..=9).contains(&digits) && (after.starts_with(". ") || after.starts_with(") ")) {
        (Kind::Number, digits + 2)
    } else {
        (Kind::Plain, 0)
    };
    Line {
        kind,
        marker: start..start + length,
    }
}

fn targets(text: &str, selection: &Range<usize>) -> Vec<Line> {
    let lines = lines(text, selection);
    let alone = lines.len() == 1;
    lines
        .into_iter()
        .filter(|line| alone || !text[line.clone()].trim().is_empty())
        .map(|line| classify(text, line))
        .collect()
}

fn block(format: Format) -> bool {
    matches!(
        format,
        Format::Heading | Format::List | Format::Checklist | Format::Quote
    )
}

fn lines_as(text: &str, selection: &Range<usize>, format: Format) -> Edits {
    let on = active(text, selection, format);
    if format == Format::Quote {
        return lines(text, selection)
            .into_iter()
            .map(|line| {
                let body = &text[line.clone()];
                if !on {
                    let mark = if body.trim().is_empty() && !selection.is_empty() {
                        ">"
                    } else {
                        "> "
                    };
                    return (line.start..line.start, mark.to_owned());
                }
                let start = line.end - body.trim_start().len();
                let spaced = text[start..line.end].starts_with("> ");
                (start..start + 1 + usize::from(spaced), String::new())
            })
            .collect();
    }
    let targets = targets(text, selection);
    let mark = match (format, targets.first().map(|line| line.kind)) {
        (Format::Heading, Some(Kind::Heading(level @ 1..3))) => {
            format!("{} ", "#".repeat(level + 1))
        }
        (Format::Heading, Some(Kind::Heading(_))) => String::new(),
        (Format::Heading, _) => "# ".to_owned(),
        _ if on => String::new(),
        (Format::Checklist, _) => "- [ ] ".to_owned(),
        _ => "- ".to_owned(),
    };
    targets
        .into_iter()
        .filter(|line| on || format != Format::Checklist || line.kind != Kind::Task)
        .map(|line| (line.marker, mark.clone()))
        .collect()
}

fn parts(text: &str, selection: &Range<usize>) -> Vec<Range<usize>> {
    if selection.is_empty() {
        return vec![selection.clone()];
    }
    lines(text, selection)
        .into_iter()
        .filter_map(|line| {
            let start = classify(text, line.clone()).marker.end.max(selection.start);
            let end = line.end.min(selection.end);
            let words = text.get(start..end)?;
            let start = end - words.trim_start().len();
            let words = words.trim();
            (!words.is_empty()).then_some(start..start + words.len())
        })
        .collect()
}

fn spans(text: &str, selection: &Range<usize>, format: Format) -> Vec<Range<usize>> {
    let mut around = paragraph(text, selection);
    if around.start == 0 {
        around.start = markdown::front_matter(&text[..around.end]);
    }
    Parser::new_ext(&text[around.clone()], options())
        .into_offset_iter()
        .filter(|(event, _)| {
            matches!(
                (event, format),
                (Event::Start(Tag::Strong), Format::Bold)
                    | (Event::Start(Tag::Emphasis), Format::Italic)
                    | (Event::Code(_), Format::Code)
                    | (Event::Start(Tag::Link { .. }), Format::Link)
            )
        })
        .map(|(_, range)| around.start + range.start..around.start + range.end)
        .collect()
}

fn holding(spans: &[Range<usize>], part: &Range<usize>) -> Option<Range<usize>> {
    spans
        .iter()
        .find(|span| {
            if part.is_empty() {
                span.start < part.start && part.end < span.end
            } else {
                span.start <= part.start && part.end <= span.end
            }
        })
        .cloned()
}

fn word(text: &str, at: usize) -> Option<Range<usize>> {
    let start = line_start(text, at);
    let word = crate::chrome::word_range_at(&text[start..line_end(text, at)], at - start)?;
    Some(start + word.start..start + word.end)
}

fn backticks(text: &str) -> usize {
    text.split(|c| c != '`').map(str::len).max().unwrap_or(0)
}

fn mark(words: &str, format: Format) -> String {
    match format {
        Format::Bold => "**".to_owned(),
        Format::Italic => "*".to_owned(),
        _ => "`".repeat(backticks(words) + 1),
    }
}

fn between(text: &str, at: usize, format: Format) -> Option<usize> {
    let c = if format == Format::Code { '`' } else { '*' };
    let left = at - text[..at].trim_end_matches(c).len();
    let right = text.len() - at - text[at..].trim_start_matches(c).len();
    if left != right {
        return None;
    }
    match format {
        Format::Code if left > 0 => Some(left),
        Format::Italic if left % 2 == 1 => Some(1),
        Format::Bold if left >= 2 => Some(2),
        _ => None,
    }
}

fn inline(text: &str, selection: &Range<usize>, format: Format) -> Edits {
    let found = spans(text, selection, format);
    let mut parts = parts(text, selection);
    let mut edits = Edits::new();
    let without = |edits: &mut Edits, span: &Range<usize>| {
        let mark = match format {
            Format::Bold => 2,
            Format::Italic => 1,
            _ => text[span.clone()]
                .bytes()
                .take_while(|&b| b == b'`')
                .count(),
        };
        edits.push((span.start..span.start + mark, String::new()));
        edits.push((span.end - mark..span.end, String::new()));
    };
    let caret = selection.start;
    if selection.is_empty()
        && let Some(mark) = between(text, caret, format)
    {
        return vec![(caret - mark..caret + mark, String::new())];
    }
    if active(text, selection, format) {
        let mut spans: Vec<_> = parts
            .iter()
            .filter_map(|part| holding(&found, part))
            .collect();
        spans.dedup();
        for span in &spans {
            without(&mut edits, span);
        }
        return edits;
    }
    if selection.is_empty() {
        let Some(word) = word(text, caret) else {
            return vec![(caret..caret, mark("", format).repeat(2))];
        };
        parts = vec![word];
    }
    // One line's words can be marked together with the next line's.
    let mut wholes: Vec<Range<usize>> = Vec::new();
    for part in parts {
        if holding(&found, &part).is_some() {
            continue;
        }
        let mut whole = part.clone();
        for span in found.iter().filter(|span| overlap(span, &part)) {
            whole = whole.start.min(span.start)..whole.end.max(span.end);
        }
        match wholes.last_mut() {
            Some(last) if overlap(last, &whole) => last.end = last.end.max(whole.end),
            _ => wholes.push(whole),
        }
    }
    for whole in wholes {
        let mark = mark(&text[whole.clone()], format);
        edits.push((whole.start..whole.start, mark.clone()));
        for span in found.iter().filter(|span| overlap(span, &whole)) {
            without(&mut edits, span);
        }
        edits.push((whole.end..whole.end, mark));
    }
    // Marks inside marks come outer pair first; the text is rebuilt in order.
    edits.sort_by_key(|(range, _)| (range.start, range.end));
    edits
}

fn overlap(one: &Range<usize>, other: &Range<usize>) -> bool {
    one.start < other.end && other.start < one.end
}

fn fence(text: &str, selection: &Range<usize>) -> Edits {
    let mut lines = lines(text, selection);
    let fenced = |line: &Range<usize>| text[line.clone()].trim_start().starts_with("```");
    let ends = |lines: &[Range<usize>]| (lines[0].clone(), lines[lines.len() - 1].clone());
    let (first, last) = ends(&lines);
    if let Some(above) = above(text, first.start).filter(fenced)
        && let Some(below) = below(text, last.end).filter(fenced)
    {
        lines.insert(0, above);
        lines.push(below);
    }
    let (first, last) = ends(&lines);
    if lines.len() > 1 && fenced(&first) && fenced(&last) {
        let inner = lines[1].start;
        let close = lines[lines.len() - 2].end.max(inner);
        return vec![
            (first.start..inner, String::new()),
            (close..last.end, String::new()),
        ];
    }
    let eol = new_line(text);
    let mark = "`".repeat((backticks(&text[first.start..last.end]) + 1).max(3));
    vec![
        (first.start..first.start, format!("{mark}{eol}")),
        (last.end..last.end, format!("{eol}{mark}")),
    ]
}

fn link(text: &str, selection: &Range<usize>) -> (String, Range<usize>) {
    if let Some(link) = holding(&spans(text, selection, Format::Link), selection)
        && let Some(address) = text[link.clone()].rfind("](")
    {
        return (text.to_owned(), link.start + address + 2..link.end - 1);
    }
    let whole = parts(text, selection).into_iter().next();
    let whole = whole
        .filter(|part| !part.is_empty())
        .or_else(|| word(text, selection.start))
        .unwrap_or(selection.start..selection.start);
    let words = &text[whole.clone()];
    let address = words.starts_with("http://") || words.starts_with("https://");
    let link = if address
        && !words.contains(['<', '>', '\r', '\n'])
        && (words.contains(['(', ')']) || words.contains(char::is_whitespace))
    {
        format!("[](<{words}>)")
    } else if address {
        format!("[]({words})")
    } else {
        format!("[{words}]()")
    };
    let caret = whole.start
        + if address || words.is_empty() {
            1
        } else {
            link.len() - 1
        };
    let changed = format!("{}{link}{}", &text[..whole.start], &text[whole.end..]);
    (changed, caret..caret)
}

fn divider(text: &str, selection: &Range<usize>) -> (String, Range<usize>) {
    let eol = new_line(text);
    let end = line_end(text, selection.end);
    let start = line_start(text, end);
    let tight = |line: Range<usize>| !text[line].trim().is_empty();
    let before = if tight(start..end) {
        eol.repeat(2)
    } else if above(text, start).is_none_or(tight) {
        eol.to_owned()
    } else {
        String::new()
    };
    let rest = &text[end..];
    let blank = below(text, end).is_some_and(|line| !tight(line));
    let after = if blank { "" } else { eol };
    let added = format!("{before}---{after}");
    let caret = end + added.len() + if blank { ending(text, end) } else { 0 };
    (format!("{}{added}{rest}", &text[..end]), caret..caret)
}

fn moved(edits: &Edits, at: usize, past: bool) -> usize {
    let mut to = at;
    for (range, new) in edits {
        if range.end < at || range.end == at && (past || !range.is_empty()) {
            to = to + new.len() - range.len();
        } else if range.start < at {
            return to - (at - range.start) + new.len();
        }
    }
    to
}

#[cfg(test)]
mod tests;
