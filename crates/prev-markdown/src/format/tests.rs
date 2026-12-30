use super::*;
use Format::{Bold, Checklist, Code, Divider, Heading, Italic, Link, List, Quote};

fn marked(text: &str) -> (String, Range<usize>) {
    let start = text.find('‹').expect("a caret or a selection");
    let text = text.replacen('‹', "", 1);
    match text.find('›') {
        Some(end) => (text.replacen('›', "", 1), start..end),
        None => (text, start..start),
    }
}

fn shown((text, at): (String, Range<usize>)) -> String {
    let mut shown = text;
    if !at.is_empty() {
        shown.insert(at.end, '›');
    }
    shown.insert(at.start, '‹');
    shown
}

#[track_caller]
fn check(format: Format, from: &str, to: &str) {
    let (text, selection) = marked(from);
    let changed = apply(&text, selection, format).map_or_else(|| from.to_owned(), shown);
    assert_eq!(changed, to, "{format:?} on {from:?}");
}

#[track_caller]
fn both_ways(format: Format, plain: &str, formatted: &str) {
    check(format, plain, formatted);
    check(format, formatted, plain);
    let (text, selection) = marked(formatted);
    assert!(active(&text, &selection, format), "{formatted:?}");
    let (text, selection) = marked(plain);
    assert!(!active(&text, &selection, format), "{plain:?}");
}

#[test]
fn words_are_wrapped_and_unwrapped_and_stay_selected() {
    for (format, mark) in [(Bold, "**"), (Italic, "*"), (Code, "`")] {
        both_ways(
            format,
            "The ‹Krebs cycle› 🧪 runs.",
            &format!("The {mark}‹Krebs cycle›{mark} 🧪 runs."),
        );
        both_ways(
            format,
            "The cy‹cle runs.",
            &format!("The {mark}cy‹cle{mark} runs."),
        );
        both_ways(format, "Grade: ‹", &format!("Grade: {mark}‹{mark}"));
    }
    both_ways(Italic, "**‹key›**", "***‹key›***");
    check(Bold, "***‹key›***", "*‹key›*");
    check(Bold, "**several wo‹rds here**", "several wo‹rds here");
    check(Bold, "‹**one** and two›", "**‹one and two›**");
    check(Bold, "a ‹  ›b", "a ‹  ›b");
    check(Code, "‹a`b›", "``‹a`b›``");
}

#[test]
fn several_lines_are_wrapped_one_by_one_around_their_marks() {
    both_ways(
        Bold,
        "- ‹first\r\n\r\n1. second›\r\nthird",
        "- **‹first**\r\n\r\n1. **second›**\r\nthird",
    );
    check(
        Bold,
        "- **‹first**\n- second›",
        "- **‹first**\n- **second›**",
    );
}

#[test]
fn a_heading_steps_through_three_sizes_and_back() {
    let steps = [
        "We‹ek 1",
        "# We‹ek 1",
        "## We‹ek 1",
        "### We‹ek 1",
        "We‹ek 1",
    ];
    for step in steps.windows(2) {
        check(Heading, step[0], step[1]);
    }
    check(Heading, "- ‹item", "# ‹item");
    check(Heading, "> quo‹ted", "> # quo‹ted");
}

#[test]
fn lists_quotes_and_checklists_turn_on_and_off() {
    both_ways(List, "‹one\n\ntwo›\nthree", "- ‹one\n\n- two›\nthree");
    both_ways(Checklist, "‹one\ntwo›", "- [ ] ‹one\n- [ ] two›");
    both_ways(Quote, "‹one\r\n\r\ntwo›", "> ‹one\r\n>\r\n> two›");
    check(List, "1. st‹ep", "- st‹ep");
    check(List, "- [x] st‹ep", "- st‹ep");
    check(Checklist, "- a‹\n", "- [ ] a‹\n");
    check(Checklist, "‹- [x] done\nopen›", "‹- [x] done\n- [ ] open›");
    check(List, "  - nes‹ted", "  nes‹ted");
    check(List, "‹", "- ‹");
}

#[test]
fn a_code_block_goes_around_whole_lines_and_comes_off_again() {
    both_ways_code(
        "‹let a;\r\nlet b;›\r\nend",
        "```\r\n‹let a;\r\nlet b;›\r\n```\r\nend",
    );
    check(Code, "‹```\na\n```›\nend", "‹a›\nend");
    check(Code, "‹a\n```\nb›", "````\n‹a\n```\nb›\n````");
}

#[track_caller]
fn both_ways_code(plain: &str, fenced: &str) {
    check(Code, plain, fenced);
    check(Code, fenced, plain);
}

#[test]
fn a_link_waits_for_its_address() {
    check(Link, "see ‹the notes›", "see [the notes](‹)");
    check(Link, "see no‹tes", "see [notes](‹)");
    check(Link, "see ‹", "see [‹]()");
    check(Link, "‹https://a.edu›", "[‹](https://a.edu)");
    check(Link, "[no‹tes](week.md)", "[notes](‹week.md›)");
}

#[test]
fn a_divider_never_makes_the_line_above_a_heading() {
    for (from, to) in [
        ("wor‹ds\nmore", "words\n\n---\n‹\nmore"),
        ("words\r\n‹\r\nmore", "words\r\n\r\n---\r\n‹\r\nmore"),
        ("words‹", "words\n\n---\n‹"),
        ("words\n\n‹\nmore", "words\n\n---\n‹\nmore"),
        ("‹", "\n---\n‹"),
    ] {
        check(Divider, from, to);
        let (text, _) = marked(to);
        let rules = Parser::new_ext(&text, options())
            .filter(|event| matches!(event, Event::Rule))
            .count();
        assert_eq!(rules, 1, "{text:?}");
    }
}

const BOXES: &str = "- [ ] one\r\n  - [x] nested 中文\r\n\r\n1. [ ] numbered\r\n   - [ ] inside\r\n\r\n> * [X] quoted\r\n\r\n```\r\n- [ ] code\r\n```\r\n\\- [ ] words\r\n";

#[test]
fn a_box_is_ticked_in_the_order_the_page_draws_them() {
    for (index, done, from, to) in [
        (0, false, "- [ ] one", "- [x] one"),
        (1, true, "- [x] nested", "- [ ] nested"),
        (2, false, "- [ ] inside", "- [x] inside"),
        (3, true, "* [X] quoted", "* [ ] quoted"),
    ] {
        let ticked = tick(BOXES, index, done).unwrap();
        assert_eq!(ticked, BOXES.replacen(from, to, 1));
        assert_eq!(tick(BOXES, index, !done), None);
    }
    assert_eq!(tick(BOXES, 4, false), None);
}

#[test]
fn offsets_and_places_in_the_editor_agree() {
    let text = "one\r\n中文\n\rthree\r\rend\n";
    let editor = iced::widget::text_editor::Content::<iced::Renderer>::with_text(text);
    for (at, _) in text
        .char_indices()
        .filter(|(_, c)| !matches!(c, '\r' | '\n'))
    {
        let (line, column) = position(text, at);
        let words = editor.line(line).unwrap().text;
        assert_eq!(words[column..].chars().next(), text[at..].chars().next());
        assert_eq!(offset(text, Position { line, column }), at);
    }
    assert_eq!(position(text, text.len()), (editor.line_count() - 1, 0));
    assert_eq!(
        position(text, 4),
        (1, 0),
        "between the marks of one line ending"
    );
}

#[test]
fn editor_offsets_stay_on_the_line_and_on_a_character_boundary() {
    let at = |column| offset("aé\nb", Position { line: 0, column });
    assert_eq!(at(99), 3);
    assert_eq!(at(2), 1);
}

#[test]
fn empty_code_removes_the_whole_pair_of_delimiters() {
    check(Code, "``‹``", "‹");
    check(Code, "```‹```", "‹");
}

#[test]
fn links_keep_parentheses_and_spaces_in_the_destination() {
    check(Link, "‹https://a.edu/x(1)›", "[‹](<https://a.edu/x(1)>)");
    check(Link, "‹https://a.edu/a b›", "[‹](<https://a.edu/a b>)");
}

/// Marks inside marks. Whatever is selected, no format loses a word or stops
/// Cove, which would take unsaved writing with it.
#[test]
fn nested_marks_keep_every_word_whatever_is_selected() {
    let words = |text: &str| -> String { text.chars().filter(|c| c.is_alphanumeric()).collect() };
    for text in [
        "a __b__ c",
        "*a __b__ c*",
        "**a *b* c**",
        "***a* b**",
        "_a **b** c_ d",
        "**a** *b __c__ d* `e`",
        "__é *ü* ß__",
        "x __a **b** c__ y",
        "x _a *b* c_ y",
        "one\n__two **three** four__\nfive",
    ] {
        let at: Vec<usize> = (0..=text.len())
            .filter(|at| text.is_char_boundary(*at))
            .collect();
        for (from, start) in at.iter().enumerate() {
            for end in &at[from..] {
                for format in [Bold, Italic, Code] {
                    let Some((changed, selected)) = apply(text, *start..*end, format) else {
                        continue;
                    };
                    let told = format!("{format:?} on {start}..{end} of {text:?}");
                    assert_eq!(words(&changed), words(text), "{told}");
                    assert!(changed.get(selected).is_some(), "{told}");
                }
            }
        }
    }
    check(Bold, "‹a __b__ c›", "**‹a b c›**");
}

#[test]
fn lines_between_dividers_are_formatted_and_ticked_like_any_other() {
    for mark in ["---", "+++"] {
        let text = format!("a\n\n{mark}\n- [ ] one\n\n{mark}\n- [ ] two\n");
        let ticked = tick(&text, 0, false).unwrap();
        assert_eq!(ticked, text.replacen("[ ] one", "[x] one", 1));

        let below = format!("a\n\n{mark}\nbig **bold**\n{mark}\n");
        let at = below.find("bold").unwrap();
        assert!(active(&below, &(at..at + 4), Bold), "{below:?}");

        let is = if mark == "---" { ":" } else { " =" };
        let first = format!("{mark}\nbig{is} **bold**\n{mark}\n- [ ] one\n");
        let at = first.find("bold").unwrap();
        assert!(!active(&first, &(at..at + 4), Bold));
        let ticked = tick(&first, 0, false).unwrap();
        assert_eq!(ticked, first.replacen("[ ]", "[x]", 1));
    }
}
