//! What a diagram or formula has to pass before its package draws it. The
//! packages read over what they do not know and still answer with a picture,
//! and a few lines can ask them for more than the Mac has. Such a source is
//! shown as it is written instead, which is always right.

use std::borrow::Cow;

type Checked<'a> = Result<Cow<'a, str>, &'static str>;

const TOO_LARGE: &str = "Diagram is too large to render automatically";
const NUMBERS: &str = "each value must be a simple positive number, such as 30";
const DATES: &str = "a date must begin with a four-digit year, and a task ID cannot start with digits followed by -, / or .";
const REPEATED: &str = "a diagram with repeated names like this cannot be drawn yet";
const BOUNDARIES: &str = "each boundary needs its own name, other than “global”";

/// The mermaid source to draw, or why it is shown as it is.
pub(super) fn diagram(source: &str) -> Checked<'_> {
    let lines = lines(source);
    let Some((_, header)) = lines.first() else {
        return Ok(source.into());
    };
    let kind = kind(header);
    if too_large(source, &lines, &kind) {
        return Err(TOO_LARGE);
    }
    if kind.starts_with("c4") {
        boundaries(&lines)?;
    }
    if kind == "mindmap" && numbered_twice(&lines) {
        return Err(REPEATED);
    }
    if source.contains("$$") {
        return Err("a formula ($$) inside a diagram cannot be drawn yet");
    }
    let body = || lines[1..].iter().map(|(_, line)| *line);
    match kind.as_str() {
        "mindmap" | "treemap" => return Ok(indented(&lines).into()),
        "sequencediagram" => {
            body().try_for_each(sequence_line)?;
            if let Some(text) = signs(&lines)? {
                return Ok(text.into());
            }
        }
        "gantt" => body().try_for_each(gantt_line)?,
        "timeline" => {
            if body().any(|line| starts(line, "section")) {
                return Err("timeline sections cannot be drawn yet");
            }
            if body().any(|line| line.starts_with(':')) {
                return Err("events on their own line cannot be drawn yet");
            }
        }
        "pie" => {
            let known = |line: &str| starts(line, "title") || starts(line, "acc");
            let value = |line: &str| line.split_once(':').map(|(_, value)| is_plain(value));
            if body().any(|line| !known(line) && value(line) == Some(false)) {
                return Err(NUMBERS);
            }
        }
        "sankey" => {
            for line in body() {
                match arguments(line)[..] {
                    [_, _, value] if is_plain(value) => {}
                    [_, _, _] => return Err(NUMBERS),
                    _ => {
                        return Err(
                            "each line must have two names and a number separated by commas, such as A,B,30",
                        );
                    }
                }
            }
        }
        "xychart" => chart(body())?,
        "radar" => {
            let axes = body().filter(|line| starts(line, "axis")).count();
            let named = |line: &str| {
                (starts(line, "axis") || starts(line, "curve"))
                    && (line.contains("[\"") || line.contains(':'))
            };
            if axes > 1 {
                return Err("only one axis line can be drawn yet");
            }
            if body().any(named) {
                return Err(
                    "only plain names and numbers, without labels or colons, can be drawn yet",
                );
            }
        }
        "statediagram"
            if body().any(|line| {
                starts(line, "note ") && line.contains(" of ") && !line.contains(':')
            }) =>
        {
            return Err("a note over several lines cannot be drawn yet");
        }
        _ => {}
    }
    Ok(source.into())
}

fn kind(header: &str) -> String {
    let word = header.chars().take_while(char::is_ascii_alphanumeric);
    word.map(|c| c.to_ascii_lowercase()).collect()
}

/// The title the package leaves out: one on a line it passes over, or else the
/// one in the information above the diagram.
pub(crate) fn title(source: &str) -> Option<&str> {
    let lines = lines(source);
    let kind = kind(lines.first()?.1);
    let own = lines[1..].iter().find_map(|(_, line)| own_title(line));
    match kind.as_str() {
        "flowchart" | "graph" | "sequencediagram" | "radar" | "packet" if own.is_some() => {
            return own;
        }
        _ if kind.starts_with("c4") && own.is_some() => return own,
        // These draw their own.
        "pie" if lines[0].1.contains("title") => return None,
        "pie" | "journey" | "timeline" | "gantt" | "quadrantchart" | "xychart" if own.is_some() => {
            return None;
        }
        _ => {}
    }
    let above = source.trim_start().strip_prefix("---")?.lines().skip(1);
    let mut above = above.take_while(|line| line.trim() != "---");
    let title = above.find_map(|line| line.strip_prefix("title:"))?.trim();
    let title = match title.chars().next()? {
        quote @ ('"' | '\'') => title[1..].split(quote).next()?,
        '|' | '>' => return None,
        _ => title.split(" #").next()?.trim(),
    };
    (!title.is_empty()).then_some(title)
}

/// `title Lunch` or `title: Lunch`, not a node or a name.
fn own_title(line: &str) -> Option<&str> {
    let space = |c: char| c == ':' || c.is_whitespace();
    let rest = line.strip_prefix("title")?;
    let title = rest.starts_with(space).then(|| rest.trim_matches(space))?;
    (!title.is_empty() && !title.starts_with(['-', '=', '<'])).then_some(title)
}

fn starts(line: &str, word: &str) -> bool {
    line.get(..word.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(word))
}

/// The lines the package reads, each with the width of its indentation.
fn lines(source: &str) -> Vec<(usize, &str)> {
    let mut information = false;
    let mut lines = Vec::new();
    for line in source.lines() {
        let words = line.trim();
        if words == "---" {
            information = !information;
        } else if !information && !words.is_empty() && !words.starts_with("%%") {
            let width = |c| if c == '\t' { 4 } else { 1 };
            let indent = line.chars().take_while(|c| c.is_whitespace());
            lines.push((indent.map(width).sum(), words));
        }
    }
    lines
}

/// The package takes every two spaces for a step, so each line is written with
/// as many steps as it has lines above it that hold it.
fn indented(lines: &[(usize, &str)]) -> String {
    let mut text = lines[0].1.to_owned();
    let mut open: Vec<usize> = Vec::new();
    for &(indent, line) in &lines[1..] {
        while open.last().is_some_and(|above| *above >= indent) {
            open.pop();
        }
        text.push('\n');
        text.extend(std::iter::repeat_n("  ", open.len()));
        text.push_str(line);
        open.push(indent);
    }
    text
}

/// How many levels brackets may go into one another.
const DEEPEST: usize = 64;
/// The lines of a diagram. 200 messages between two people take 0.05 seconds
/// and four times as long for twice as many.
const MOST_LINES: usize = 2_000;
/// The arrows, of which one `a & b --> c & d` makes four. 200 take 2 seconds,
/// and each more of them has to keep clear of all the others.
const MOST_ARROWS: usize = 300;
/// The arrows with words. 100 take up to 5 seconds and 200 up to 20.
const MOST_WORDED: usize = 100;

fn too_large(source: &str, lines: &[(usize, &str)], kind: &str) -> bool {
    let mut held = 0_usize;
    for line in source.lines() {
        let mut open = 0_usize;
        let mut last = ' ';
        for c in line.chars() {
            match c {
                // The end of a relation, as in `A ||--o{ B`, holds nothing.
                '{' if kind == "erdiagram" && matches!(last, '|' | 'o') => {}
                '{' => held += 1,
                '}' => held = held.saturating_sub(1),
                '(' | '[' => open += 1,
                ')' | ']' => open = open.saturating_sub(1),
                _ => {}
            }
            if held + open > DEEPEST {
                return true;
            }
            last = c;
        }
    }
    let (mut arrows, mut worded, mut groups) = (0_usize, 0_usize, 0_usize);
    for (_, line) in lines {
        let joined = line.matches('&').count() / 2 + 1;
        let tokens = ["--", "==", "-.", "->"].map(|token| line.matches(token).count());
        let most = tokens.into_iter().max().unwrap_or(0);
        arrows = arrows.saturating_add(joined.saturating_mul(joined).saturating_mul(most));
        if most > 0 {
            // `A -- words --> B`, and not `A --- B`.
            let written = |(mark, token): (char, &str)| {
                let at = line.match_indices(token);
                at.filter(|(at, _)| !line[..*at].ends_with(mark)).count()
            };
            let written = [('-', "-- "), ('=', "== "), ('-', "-. ")].map(written);
            worded += (line.matches('|').count() / 2)
                .max(usize::from(line.contains(':')))
                .max(written.into_iter().sum());
        }
        if starts(line, "subgraph") {
            groups += 1;
        } else if line.eq_ignore_ascii_case("end") {
            groups = groups.saturating_sub(1);
        }
        let columns = starts(line, "columns")
            && line
                .split_whitespace()
                .nth(1)
                .and_then(|count| count.parse::<usize>().ok())
                .is_some_and(|count| count > 200);
        if columns || groups > DEEPEST {
            return true;
        }
    }
    lines.len() > MOST_LINES
        || kind != "sequencediagram" && (arrows > MOST_ARROWS || worded > MOST_WORDED)
}

/// A boundary that holds itself: the package follows names, and has one called
/// `global` that holds all. Each one holds what comes after it.
fn boundaries(lines: &[(usize, &str)]) -> Result<(), &'static str> {
    let mut seen = std::collections::HashSet::from(["global".to_owned()]);
    let calls = lines.iter().flat_map(|(_, line)| line.splitn(2, '{'));
    for call in calls {
        let Some((name, rest)) = call.split_once('(') else {
            continue;
        };
        let name = name.trim().to_ascii_lowercase();
        if name.contains("boundary")
            || name.starts_with("deployment_node")
            || matches!(name.as_str(), "node" | "node_l" | "node_r")
        {
            let arguments = arguments(rest.rsplit_once(')').map_or(rest, |(inside, _)| inside));
            let id = arguments.iter().find(|part| !part.contains('='));
            let id = id.map_or("", |id| id.trim_matches(['"', '\'', ' ']));
            if !seen.insert(id.to_owned()) {
                return Err(BOUNDARIES);
            }
            if seen.len() > DEEPEST {
                return Err(TOO_LARGE);
            }
        }
    }
    Ok(())
}

/// The package calls a second `word` `word_5`, which may be there already.
fn numbered_twice(lines: &[(usize, &str)]) -> bool {
    let mut names = std::collections::HashMap::<String, usize>::new();
    for (_, line) in lines {
        let name = line
            .split(['(', '[', '{', ')'])
            .map(str::trim)
            .find(|part| !part.is_empty())
            .unwrap_or("");
        let name = name.replace(|c: char| !c.is_alphanumeric(), "_");
        *names.entry(name).or_default() += 1;
    }
    names.keys().any(|name| {
        name.rsplit_once('_').is_some_and(|(word, number)| {
            number.bytes().all(|b| b.is_ascii_digit())
                && names.get(word).is_some_and(|times| *times > 1)
        })
    })
}

/// The arrows the package knows, in the order it looks for them, anywhere in
/// the line.
const ARROWS: [&str; 16] = [
    "-->>+", "->>+", "-->+", "->+", "-->>-", "->>-", "-->-", "->-", "<--+", "<-+", "<--", "<-",
    "-->>", "->>", "-->", "->",
];

/// What a line that is not a message begins with.
const OTHER: [&str; 25] = [
    "participant ",
    "actor ",
    "boundary ",
    "control ",
    "entity ",
    "database ",
    "box",
    "note ",
    "alt ",
    "opt ",
    "loop ",
    "par ",
    "rect ",
    "critical ",
    "break ",
    "else ",
    "and ",
    "option ",
    "activate ",
    "deactivate ",
    "create ",
    "destroy ",
    "link",
    "title",
    "acc",
];

/// The arrow the package finds in a message, and where.
fn arrow(line: &str) -> Option<(usize, &'static str)> {
    if OTHER.iter().any(|word| starts(line, word)) {
        return None;
    }
    ARROWS.iter().find_map(|arrow| {
        let at = line.find(arrow)?;
        let both = !line[..at].trim().is_empty() && !line[at + arrow.len()..].trim().is_empty();
        both.then_some((at, *arrow))
    })
}

/// `->>+` begins a bar beside its receiver, `-->>-` ends its sender's. The
/// package ends the receiver's, but does both right on a line of their own
/// before the message. Its check of names given with a small `participant`
/// misreads such a sign, and the arrow in `alt pH -> low`; it is made here.
fn signs(lines: &[(usize, &str)]) -> Result<Option<String>, &'static str> {
    fn given(line: &str) -> Option<&str> {
        let name = line.strip_prefix("participant ");
        name.or_else(|| line.strip_prefix("actor "))
    }
    let names = lines.iter().filter_map(|(_, line)| given(line));
    let names = names.flat_map(|name| name.splitn(2, " as ")).map(str::trim);
    let names: Vec<&str> = names.collect();
    let mut text = Vec::new();
    for &(_, line) in lines {
        if let Some(name) = given(line) {
            text.push(format!("Participant {name}"));
            continue;
        }
        if own_title(line).is_some() {
            continue;
        }
        let Some((at, arrow)) = arrow(line) else {
            let read = !["title", "acc", "link"]
                .iter()
                .any(|word| starts(line, word));
            if !read && line.contains("->") {
                return Ok(None);
            }
            text.push(line.to_owned());
            continue;
        };
        let (sender, rest) = (line[..at].trim(), line[at + arrow.len()..].trim());
        let receiver = rest.split(':').next().unwrap_or(rest).trim();
        if !names.is_empty() && !(names.contains(&sender) && names.contains(&receiver)) {
            return Ok(None);
        }
        let (word, name) = match arrow.as_bytes() {
            [b'<', ..] => ("", ""),
            [.., b'-'] => ("deactivate", sender),
            // Without names given before, it would put the receiver first.
            [.., b'+'] if !names.is_empty() => ("activate", receiver),
            _ => ("", ""),
        };
        if word.is_empty() {
            text.push(line.to_owned());
            continue;
        }
        let message = format!("{sender}{}{rest}", arrow.trim_end_matches(['+', '-']));
        sequence_line(&message)?;
        if name.starts_with(['"', '\'']) {
            return Err("this kind of arrow cannot be drawn yet");
        }
        text.extend([format!("{word} {name}"), message]);
    }
    Ok(Some(text.join("\n")))
}

fn sequence_line(line: &str) -> Result<(), &'static str> {
    if starts(line, "box") && line[3..].starts_with(|c: char| !c.is_whitespace()) {
        return Err("a name starting with “box” cannot be drawn yet");
    }
    if OTHER.iter().any(|word| starts(line, word)) {
        return Ok(());
    }
    let words = line.find(':').unwrap_or(line.len());
    let sender = &line[..words];
    match arrow(line).map(|(at, _)| at) {
        _ if sender.contains("<<-") => Err("this kind of arrow cannot be drawn yet"),
        Some(at) if at < words => Ok(()),
        _ if sender.contains("-x") || sender.contains("-)") => {
            Err("this kind of arrow cannot be drawn yet")
        }
        Some(_) => Err("an arrow inside a message cannot be drawn yet"),
        None => Ok(()),
    }
}

fn gantt_line(line: &str) -> Result<(), &'static str> {
    let settings = [
        "title",
        "dateformat",
        "axisformat",
        "tickinterval",
        "todaymarker",
        "excludes",
        "includes",
        "section",
        "acc",
    ];
    let Some((_, task)) = line.split_once(':') else {
        return Ok(());
    };
    if settings.iter().any(|word| starts(line, word)) {
        return Ok(());
    }
    let mut dates = 0;
    for part in task.split(',').map(str::trim) {
        if starts(part, "after ")
            && part[6..]
                .trim()
                .contains(|c: char| c.is_uppercase() || c.is_whitespace())
        {
            return Err("“after” with capital letters or multiple tasks cannot be drawn yet");
        }
        let digits = part.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && part[digits..].starts_with(['-', '/', '.']) && !is_length(part) {
            if digits != 4 {
                return Err(DATES);
            }
            dates += 1;
        }
    }
    if dates > 1 {
        return Err("a task with an end date cannot be drawn yet; write how long it takes");
    }
    Ok(())
}

/// `1.5d`: how long a task takes.
fn is_length(part: &str) -> bool {
    part.strip_suffix(['d', 'h', 'w', 'm', 'y', 'D', 'H', 'W', 'M', 'Y'])
        .is_some_and(|number| number.parse::<f32>().is_ok())
}

/// The numbers beside a chart are drawn without decimals.
fn chart<'a>(body: impl Iterator<Item = &'a str>) -> Result<(), &'static str> {
    let (mut least, mut most, mut highest) = (0_f32, None, 0_f32);
    for line in body {
        if starts(line, "y-axis") {
            if let Some((from, to)) = line.split_once("-->") {
                let from = from.split_whitespace().next_back().unwrap_or("");
                if !is_plain(from) || !is_plain(to) {
                    return Err(NUMBERS);
                }
                least = from.parse().unwrap_or(0.);
                most = to.trim().parse().ok();
            }
        } else if starts(line, "bar") || starts(line, "line") {
            let values = line.split_once('[').map_or(line, |(_, values)| values);
            for value in values.trim_end_matches(']').split(',') {
                if !is_plain(value) {
                    return Err(NUMBERS);
                }
                highest = highest.max(value.trim().parse().unwrap_or(0.));
            }
        }
    }
    if most.unwrap_or(highest) - least < 5. {
        return Err("the number scale of a chart must rise by at least 5 to be drawn");
    }
    Ok(())
}

/// A number the package keeps as it is written.
fn is_plain(value: &str) -> bool {
    let value = value.trim();
    value.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        && match (value.parse::<f32>(), value.parse::<f64>()) {
            (Ok(kept), Ok(written)) => kept.to_string() == written.to_string(),
            _ => false,
        }
}

/// What stands between the commas, except those in quotes.
fn arguments(line: &str) -> Vec<&str> {
    let mut quote = None;
    line.split(|c| {
        match quote {
            Some(open) if open == c => quote = None,
            None if matches!(c, '"' | '\'') => quote = Some(c),
            _ => {}
        }
        c == ',' && quote.is_none()
    })
    .map(str::trim)
    .filter(|part| !part.is_empty())
    .collect()
}

const TEXT_STYLES: [&str; 5] = ["textbf", "textit", "textrm", "textsf", "texttt"];

/// The formula to draw, or why its source is shown.
pub(super) fn formula(source: &str) -> Checked<'_> {
    if source.matches('&').count() * source.matches(r"\\").count() > 20_000 {
        return Err("Equation is too large to render");
    }
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    // Labels above an arrow or a sign are laid out twice, and what is in
    // `aligned` three times, each time with all that they hold in turn.
    let mut open: Vec<char> = Vec::new();
    let (mut aligned, mut labels) = (0_usize, 0_usize);
    while let Some(c) = rest.chars().next() {
        if c != '\\' {
            match c {
                '{' => open.push('}'),
                '[' if labels > 0 => open.push(']'),
                '}' | ']' if open.last() == Some(&c) => {
                    open.pop();
                }
                _ => {}
            }
            if !c.is_whitespace() {
                labels = 0;
            }
            out.push(c);
            rest = &rest[c.len_utf8()..];
            continue;
        }
        let letters = rest[1..]
            .bytes()
            .take_while(u8::is_ascii_alphabetic)
            .count();
        if letters == 0 {
            let end = 1 + rest[1..].chars().next().map_or(0, char::len_utf8);
            out.push_str(&rest[..end]);
            let line_ends = &rest[..end] == r"\\";
            rest = &rest[end..];
            if line_ends {
                rest = without_space(rest);
            }
            labels = 0;
            continue;
        }
        let name = &rest[1..=letters];
        let after = &rest[1 + letters..];
        if matches!(name, "overset" | "underset" | "stackrel")
            || name.starts_with('x') && name.contains("arrow")
        {
            labels += 1;
            if labels.max(open.len()) > 6 {
                return Err("Equation is too large to render");
            }
        } else {
            labels = 0;
        }
        if matches!(name, "begin" | "end") {
            let environment = group(after).map_or("", |(words, _)| words);
            if environment.starts_with("align") || environment.starts_with("split") {
                aligned = if name == "begin" {
                    aligned + 1
                } else {
                    aligned.saturating_sub(1)
                };
                if aligned > 3 {
                    return Err("Equation is too large to render");
                }
            }
        }
        match (name, group(after)) {
            ("rule", _) => return Err("a drawn line cannot be shown yet"),
            ("text" | "mbox" | "intertext", Some((_, end))) => {
                out.push_str(&rest[..1 + letters + end]);
                rest = &after[end..];
                continue;
            }
            ("tag", _) => {
                let star = usize::from(after.starts_with('*'));
                let Some((words, end)) = group(&after[star..]) else {
                    return Err("this equation number cannot be shown yet");
                };
                // The package sets it close to the formula: `5(1)`.
                out.push_str(r"\qquad ");
                out.push_str(&rest[..1 + letters + star]);
                out.push_str(&tag(words)?);
                let end = star + end;
                rest = &after[end..];
                continue;
            }
            (_, Some((words, end)))
                if TEXT_STYLES.contains(&name)
                    && words.contains(|c: char| c == '-' || c.is_whitespace()) =>
            {
                out.push_str(&styled(name, words));
                rest = &after[end..];
                continue;
            }
            _ => {}
        }
        out.push_str(&rest[..1 + letters]);
        rest = after;
    }
    Ok(if out == source {
        source.into()
    } else {
        out.into()
    })
}

/// The words in the braces that come next, and where they end.
fn group(rest: &str) -> Option<(&str, usize)> {
    let start = rest.len() - rest.trim_start().len();
    let words = rest[start..].strip_prefix('{')?;
    let (mut depth, mut escaped) = (1_usize, false);
    for (at, c) in words.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return Some((&words[..at], start + 1 + at + 1));
        }
    }
    None
}

/// Whether the words mean the same in text as in a formula.
fn is_words(words: &str) -> bool {
    !words.contains(['\\', '{', '}', '$', '^', '_', '#', '&', '%', '~'])
}

/// `\textbf{Total energy}` is read as mathematics, which has no spaces. Inside
/// `\text` it is read as text.
fn styled(name: &str, words: &str) -> String {
    if is_words(words) {
        format!(r"\text{{\{name}{{{words}}}}}")
    } else {
        format!(r"\{name}{{{}}}", words.replace(' ', r"\ "))
    }
}

/// The number of an equation, whose signs and spaces are only kept as text.
fn tag(words: &str) -> Result<String, &'static str> {
    if words.chars().all(|c| c.is_alphanumeric() || c == '.') {
        return Ok(format!("{{{words}}}"));
    }
    let inside = words
        .trim()
        .strip_prefix(r"\text{")
        .and_then(|words| words.strip_suffix('}'))
        .unwrap_or(words);
    if is_words(inside) {
        Ok(format!(r"{{\text{{{inside}}}}}"))
    } else {
        Err("this equation number cannot be shown yet")
    }
}

/// What follows `\\`, without the `[6pt]` that sets how far apart the lines are.
fn without_space(rest: &str) -> &str {
    let Some((length, after)) = rest
        .trim_start_matches(' ')
        .strip_prefix('[')
        .and_then(|rest| rest.split_once(']'))
    else {
        return rest;
    };
    let length = length.trim();
    let is_length = ["em", "ex", "pt", "mm", "cm", "in", "mu"]
        .iter()
        .any(|unit| {
            length
                .strip_suffix(unit)
                .is_some_and(|number| number.trim().parse::<f32>().is_ok())
        });
    if is_length { after } else { rest }
}

#[cfg(test)]
mod tests;
