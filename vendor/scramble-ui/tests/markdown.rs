use iced::widget::markdown::{Bullet, Content, Item, Style, parse};

#[test]
fn a_streamed_reply_keeps_the_last_paragraph_and_resolves_earlier_links() {
    let mut reply = Content::parse("See [chapter][ref].\n\nCaf");
    reply.push_str("é **table**\n\n[ref]: https://example.org/book\n");
    let [Item::Paragraph(first), Item::Paragraph(last)] = reply.items() else {
        panic!("expected the two paragraphs")
    };
    assert_eq!(first.plain_text(), "See chapter.");
    assert_eq!(last.plain_text(), "Café table");
    let spans = first.spans(Style::from(iced::Theme::Light));
    assert!(
        spans
            .iter()
            .any(|s| s.link.as_deref() == Some("https://example.org/book"))
    );
}

#[test]
fn only_a_block_at_the_very_start_is_information_about_the_document() {
    for mark in ["---", "+++"] {
        let below = format!("a\n\n{mark}\nb\n\n{mark}\nc\n\n{mark}\nd\n{mark}\ne");
        let above = format!("\n{mark}\nb\n{mark}\n");
        let is = if mark == "---" { ":" } else { " =" };
        let first = format!("{mark}\ntitle{is} x\n{mark}\n{below}");
        for (text, words) in [(&below, "abcde"), (&above, "b"), (&first, "abcde")] {
            for items in [parse(text).collect(), Content::parse(text).items().to_vec()] {
                let shown = shown(&items).replace("[rule]", "");
                let letters: String = shown.chars().filter(char::is_ascii_alphabetic).collect();
                assert_eq!(letters, words, "{text:?}: {shown}");
            }
        }
    }
}

#[test]
fn a_persons_own_words_at_the_very_start_are_shown() {
    use iced::widget::markdown::front_matter;
    for (mark, lines) in [
        ("---", "title: a"),
        (
            "---",
            "my first title: a\ntags:\n  - b\n- c\n\n# d\ne:\n  f g h i j",
        ),
        ("+++", "a = 1\n[b]\nc = \"d: e\""),
    ] {
        let text = format!("{mark}\n{lines}\n{mark}\nafter");
        assert_eq!(text[front_matter(&text)..].trim(), "after", "{text:?}");
    }
    for lines in [
        "I was ill this week",
        "title: a\nI was ill this week",
        "What I did in the lab: weighed it",
        "- weighed it",
        "  weighed it",
        "at 10:30 it was warm",
        "2+2=4",
    ] {
        let text = format!("---\n{lines}\n---\nafter");
        assert_eq!(front_matter(&text), 0, "{text:?}");
        let items: Vec<_> = parse(&text).collect();
        let words = shown(&items);
        let last = lines.lines().last().unwrap().trim_start_matches(['-', ' ']);
        assert!(words.contains(last), "{text:?}: {words}");
    }
}

#[test]
fn a_picture_and_math_keep_their_place_in_a_document() {
    let items: Vec<_> = parse("![Chart](plot.png)\n\nBefore $$x+y$$ after").collect();
    let [
        Item::Image { url, alt, .. },
        Item::Paragraph(before),
        Item::DisplayMath(math),
        Item::Paragraph(after),
    ] = items.as_slice()
    else {
        panic!("unexpected items: {items:?}")
    };
    assert_eq!(
        (url.as_str(), alt.plain_text().as_str()),
        ("plot.png", "Chart")
    );
    assert_eq!(
        (
            before.plain_text().trim(),
            math.as_str(),
            after.plain_text().trim()
        ),
        ("Before", "x+y", "after")
    );
}

/// What a reader sees, with each picture, code block, cell and list item in
/// brackets.
fn shown(items: &[Item]) -> String {
    items
        .iter()
        .map(|item| match item {
            Item::Paragraph(text) => text.plain_text(),
            Item::Heading(_, text) => format!("# {}", text.plain_text()),
            Item::CodeBlock { code, .. } => format!("[code {}]", code.trim_end()),
            Item::Image { alt, .. } => format!("[picture {}]", alt.plain_text()),
            Item::List { bullets, .. } => bullets
                .iter()
                .map(|bullet| {
                    let (Bullet::Point { items } | Bullet::Task { items, .. }) = bullet;
                    format!("[{}]", shown(items))
                })
                .collect(),
            Item::Quote(items) => format!("[{}]", shown(items)),
            Item::Rule => "[rule]".to_owned(),
            Item::DisplayMath(latex) => format!("[math {latex}]"),
            Item::Table { columns, rows } => columns
                .iter()
                .map(|column| column.header.as_slice())
                .chain(rows.iter().flat_map(|row| row.cells()).map(Vec::as_slice))
                .map(|cell| format!("[{}]", shown(cell)))
                .collect(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn every_word_is_shown() {
    for (markdown, expected) in [
        // Indented by four spaces or a tab, alone, last and inside a list.
        ("One\n\n    two\n\nthree", "One [code two] three"),
        ("One\n\n\ttwo\n\tthree", "One [code two\nthree]"),
        ("- a\n\n      b\n- c", "[a [code b]][c]"),
        // Words around a picture.
        ("Look ![graph](g.png) here", "Look [picture graph] here"),
        (
            "Look\n![graph](g.png)<br>\nhere",
            "Look [picture graph] here",
        ),
        ("![a](a.png) ![b](b.png)", "[picture a] [picture b]"),
        (
            "# Title ![logo](l.png)\n\nText",
            "# Title [picture logo] Text",
        ),
        ("| a |\n|---|\n| 1 ![b](c) |", "[a][1 [picture b]]"),
        // Text inside HTML.
        ("<div>\nMy <b>ans</b>wer\n</div>\n\nNext", "My answer Next"),
        ("<p>One</p><p>two &amp; 3 < 4</p>", "One\ntwo & 3 < 4"),
        (
            "<table><tr><td>Ann</td><td>90</td></tr><tr><td>Bo</td></tr></table>",
            "Ann 90\nBo",
        ),
        ("- a\n  <div>b</div>", "[a b]"),
        ("<!-- a note -->\n\n<style>p {}</style>\n\nText", "Text"),
        // Line breaks.
        ("| a |\n|---|\n| 1<br>2<BR/>3 |", "[a][1\n2\n3]"),
        ("One<br>\ntwo", "One\ntwo"),
        // One block straight after another in a list.
        ("- a\n  # b\n- c\n  ***", "[a # b][c [rule]]"),
    ] {
        let items: Vec<_> = parse(markdown).collect();
        assert_eq!(shown(&items), expected, "{markdown:?}");
    }
}

#[test]
fn a_reply_that_arrives_in_parts_reads_as_the_whole_does() {
    let markdown = "# A\n\n1. one ![p](q) two\n\n2. **three**\nfour\n\n\
        See [this] and ![x](y) [this].\n\n| a | b |\n|---|---|\n| 1<br>2 | 3 |\n\n\
        <div>\nfive\n</div>\n\n- b\n* c\n\ntext\n\n    code\n\n    more\n\n\
        [this]: http://a.example/b\n";
    let whole = shown(&parse(markdown).collect::<Vec<_>>());
    for size in 1..12 {
        let mut reply = Content::new();
        for part in markdown.as_bytes().chunks(size) {
            reply.push_str(std::str::from_utf8(part).unwrap());
        }
        assert_eq!(shown(reply.items()), whole, "{size} at a time");
    }
}

#[test]
fn a_negative_power_or_index_is_raised_or_lowered() {
    for (source, wanted) in [
        ("$x^{-1}$", "x⁻¹"),
        ("$10^{-6}$", "10⁻⁶"),
        ("$x^{n-1}$", "xⁿ⁻¹"),
        ("$a_{1-0}$", "a₁₋₀"),
        ("$x-1$", "x−1"),
    ] {
        let items: Vec<_> = parse(source).collect();
        assert_eq!(shown(&items), wanted, "{source}");
    }
}

#[test]
fn a_raised_or_lowered_letter_never_reads_as_the_next_one() {
    for (html, wanted) in [
        ("10<sup>6</sup>", "10⁶"),
        ("10<sup>-3</sup>", "10⁻³"),
        ("H<sub>2</sub>O", "H₂O"),
        ("x<sup>q</sup>", "x^(q)"),
        ("1<SUP>st</SUP>", "1ˢᵗ"),
        ("a<sup>1,2</sup>", "a¹,²"),
        ("Ann<sup>*</sup>", "Ann*"),
        ("e<sup>x<sup>q</sup></sup>", "e^(x^(q))"),
        ("a<sup>3</sub>", "a<sup>3"),
        ("a</sup>2", "a2"),
    ] {
        for (markdown, expected) in [
            (format!("So {html} is"), format!("So {wanted} is")),
            (
                format!("| a |\n|---|\n| {html} |"),
                format!("[a][{wanted}]"),
            ),
            (
                format!("<table><tr><td>{html}</td></tr></table>"),
                wanted.to_owned(),
            ),
        ] {
            let items: Vec<_> = parse(&markdown).collect();
            assert_eq!(shown(&items), expected, "{markdown:?}");
        }
    }
    for markdown in ["a<sup>", "<p>a<sup></p>"] {
        assert_eq!(shown(&parse(markdown).collect::<Vec<_>>()), "a");
    }
    // A lowered letter that has no form of its own is only smaller, as in a
    // formula.
    for (markdown, wanted) in [
        ("pK<sub>b</sub>", "pKb"),
        ("$K_b$", "Kb"),
        ("<p>pK<sub>b</sub></p>", "pKb"),
    ] {
        let items: Vec<_> = parse(markdown).collect();
        assert_eq!(shown(&items), wanted, "{markdown:?}");
        let [Item::Paragraph(text)] = &items[..] else {
            panic!("one paragraph")
        };
        let spans = text.spans(Style::from(iced::Theme::Light));
        assert!(
            spans.iter().any(|s| s.text == "b" && s.size.is_some()),
            "{markdown:?}"
        );
    }
    for small in [
        "<sub>Version 2 for Mac</sub>",
        "<sup>Version 2 for Mac</sup>",
    ] {
        for markdown in [format!("a {small}"), format!("<p>a<br>{small}</p>")] {
            let shown = shown(&parse(&markdown).collect::<Vec<_>>());
            assert_eq!(shown.replace('\n', " "), "a Version 2 for Mac");
        }
    }
    assert_eq!(
        shown(&parse("x<sup>Q + 1</sup>").collect::<Vec<_>>()),
        "x^(Q + 1)"
    );
    let bold: Vec<_> = parse("10<sup>**6** or $x$</sup>").collect();
    assert_eq!(shown(&bold), "10⁶ ᵒʳ ˣ");
    let picture: Vec<_> = parse("![a *b*<sup>c](x)d</sup>").collect();
    assert_eq!(shown(&picture), "[picture a b<sup>c] d");
    let deep = format!("{}a{}", "<sup>".repeat(20), "</sup>".repeat(20));
    let deep = shown(&parse(&format!("x{deep}")).collect::<Vec<_>>());
    assert!(deep.contains("<sup>") && deep.contains('a'), "{deep}");
}

#[test]
fn words_a_tag_strikes_out_are_struck_out() {
    // What is struck out stands in `~`.
    let struck = |markdown: &str| -> String {
        parse(markdown)
            .map(|item| match item {
                Item::Paragraph(text) => {
                    let spans = text.spans(Style::from(iced::Theme::Light));
                    let mut words = String::new();
                    for span in spans.iter().filter(|span| !span.text.is_empty()) {
                        let mark = if span.strikethrough { "~" } else { "" };
                        words += &format!("{mark}{}{mark}", span.text);
                    }
                    words.replace("~~", "")
                }
                item => shown(&[item]),
            })
            .collect::<Vec<_>>()
            .join(" / ")
    };
    for (html, wanted) in [
        ("So <del>four</del> five", "So ~four~ five"),
        ("So <s>four</s> five", "So ~four~ five"),
        ("So <STRIKE>four</STRIKE> five", "So ~four~ five"),
        ("<del cite=\"x\">10<sup>6</sup> b</del> c", "~10⁶ b~ c"),
        ("a <s>b <del>c</del> d</s> e", "a ~b c d~ e"),
        // Not a pair: the tag is shown and nothing is struck out.
        ("a <del>b", "a <del>b"),
        ("a</s> b", "a</s> b"),
        ("a <s>b</del> c", "a <s>b</del> c"),
    ] {
        assert_eq!(struck(html), wanted, "{html:?}");
        assert_eq!(struck(&format!("<p>{html}</p>")), wanted, "{html:?}");
        assert_eq!(struck(&format!("<div>\n{html}\n</div>")), wanted);
    }
    for (markdown, wanted) in [
        ("~~a</s>b~~ c", "~a</s>b~ c"),
        ("<s>a **b** `c` $x$</s>", "~a b c x~"),
        ("<del>\nfour\nfive\n</del>\n\nsix", "~four\nfive~ / six"),
        ("<del>\n\nfour\n\n</del>", "<del> / four / </del>"),
        ("<p>a <s>b</s>\n  c </p>", "a ~b~\nc"),
    ] {
        assert_eq!(struck(markdown), wanted, "{markdown:?}");
    }
}

#[test]
fn a_picture_and_a_box_in_html_are_shown() {
    for (html, wanted) in [
        (
            "a <img src=\"b.png\" alt='c &amp; d'> e",
            "a [picture c & d] e",
        ),
        ("a <IMG width=3 src=b.png /> e", "a [picture ] e"),
        (
            "a <img data-src=b title=\"src=c\" src = d></img>",
            "a [picture ]",
        ),
        (
            "a <img alt=\"b > c < d\" title='e > f' src=g.png> h",
            "a [picture b > c < d] h",
        ),
        ("the <img> tag", "the <img> tag"),
        ("<input type=\"checkbox\" checked>Sent", "☑\u{2009}Sent"),
        ("a <input disabled type=CHECKBOX />Sent", "a ☐\u{2009}Sent"),
        ("a<input type=text>b", "ab"),
    ] {
        for (markdown, wanted) in [
            (format!("<div>{html}</div>"), wanted.to_owned()),
            (
                format!("| x |\n|---|\n| {html} |"),
                format!("[x][{wanted}]"),
            ),
        ] {
            let items: Vec<_> = parse(&markdown).collect();
            assert_eq!(shown(&items), wanted, "{markdown:?}");
        }
    }
    let items: Vec<_> = parse("<img alt=\"c\" src=\"my%20b.png?x=1&amp;y\">").collect();
    let [Item::Image { url, .. }] = &items[..] else {
        panic!("one picture: {items:?}")
    };
    assert_eq!(url, "my%20b.png?x=1&y");
}

#[test]
fn an_item_of_a_list_in_html_has_its_dot_or_number() {
    for (html, wanted) in [
        ("<ul><li>a</li><li>b</li></ul>", "• a\n• b"),
        ("<ol><li>a</li><li>b</li></ol>", "1. a\n2. b"),
        ("<ol start=\"3\"><li>a<li>b</ol>", "3. a\n4. b"),
        ("<ol type=a><li>a</li></ol>", "• a"),
        ("x<li>a</li>", "x\n• a"),
        (
            "<ol><li>a<ul><li>b</li></ul></li><li>c</li></ol>",
            "1. a\n  • b\n2. c",
        ),
    ] {
        for (markdown, wanted) in [
            (format!("<div>{html}</div>"), wanted.to_owned()),
            (
                format!("| x |\n|---|\n| {html} |"),
                format!("[x][{wanted}]"),
            ),
        ] {
            let items: Vec<_> = parse(&markdown).collect();
            assert_eq!(shown(&items), wanted, "{markdown:?}");
        }
    }
    for (markdown, wanted) in [
        (
            "<ol>\n  <li><p>a</p></li>\n\n  <li>\n    b\n  </li>\n</ol>",
            "1. a 2. b",
        ),
        ("<ul><li></li></ul>\n\na", "a"),
        ("<li><input type=checkbox checked> a</li>", "• ☑\u{2009} a"),
    ] {
        let items: Vec<_> = parse(markdown).collect();
        assert_eq!(shown(&items), wanted, "{markdown:?}");
    }
}

#[test]
fn words_between_angle_brackets_are_shown_unless_they_are_html() {
    for text in [
        "if x<y and y>z then",
        "if a<b and b>c then",
        "Dear <name>, see <path>",
    ] {
        for markdown in [text.to_owned(), format!("<div>{text}</div>")] {
            let items: Vec<_> = parse(&markdown).collect();
            assert_eq!(shown(&items), text, "{markdown:?}");
        }
    }
    for (html, wanted) in [
        (
            "a <b>b</b> <u>c</u> <span class=\"x y\">d</span>",
            "a b c d",
        ),
        ("<a href='a b' title = t>e</a> <!-- no -->f", "e f"),
        ("<i >g</i > <svg><path d=\"M0 0\"/></svg>h", "g h"),
        ("<script src=\"x.js\"/>j <style/>k", "j k"),
    ] {
        for markdown in [format!("I {html}"), format!("<p>I {html}</p>")] {
            let items: Vec<_> = parse(&markdown).collect();
            assert_eq!(shown(&items), format!("I {wanted}"), "{markdown:?}");
        }
    }
    let word: Vec<_> = parse("<p>a<o:p></o:p></p>").collect();
    assert_eq!(shown(&word), "a");
}

#[test]
fn a_fraction_or_root_never_runs_into_what_stands_beside_it() {
    for (latex, wanted) in [
        (r"3\frac{1}{4}", "3\u{2009}1⁄4"),
        (r"\frac{1}{2x}", "(1)/(2x)"),
        (r"\frac{a}{b}c", "a⁄b\u{2009}c"),
        (r"\frac{1}{2}\frac{3}{4}", "1⁄2\u{2009}3⁄4"),
        (r"\frac{1}{2}^2", "(1⁄2)²"),
        (r"\frac{1}{2}\text{²}", "(1⁄2)²"),
        (r"\frac{ab}{c}^2", "((ab)/(c))²"),
        (r"\frac{3}{16}", "3⁄16"),
        (r"\frac{-1}{2}", "−1⁄2"),
        (r"5\frac{-1}{2}", "5(−1)/(2)"),
        (r"\sqrt{x}y", "√x\u{2009}y"),
        (r"\sqrt{x}^2", "(√x)²"),
        (r"\sqrt[3]{8}", "³√8"),
        (r"2\sqrt[3]{8}", "2\u{2009}³√8"),
        (r"\sqrt[Q]{8}", r"\sqrt[Q]{8}"),
        (r"\frac{1}{2}", "1⁄2"),
        (r"\frac{1}{2}+\sqrt{x}=y", "1⁄2+√x=y"),
        (r"3\sqrt{x}", "3√x"),
    ] {
        let items: Vec<_> = parse(&format!("${latex}$")).collect();
        assert_eq!(shown(&items), wanted, "{latex}");
    }
}

/// The backgrounds behind code words are kept between frames. They have to
/// follow the words when the text is laid out again.
#[test]
fn code_backgrounds_follow_their_words_to_a_new_width_and_a_new_text() {
    use iced::advanced::renderer::Headless;
    use iced::widget::{rich_text, span};
    use iced::{Color, Element, Font, Pixels, Renderer, Size, Theme, mouse::Cursor};
    use iced_runtime::user_interface::{Cache, UserInterface};

    let mut renderer: Renderer = iced::futures::executor::block_on(Renderer::new(
        Font::DEFAULT,
        Pixels(16.),
        Some("tiny-skia"),
    ))
    .unwrap();
    let mut shown = |cache: Cache, words: [&'static str; 4], width: f32| {
        let [a, code, b, struck] = words;
        let text: Element<'_, (), Theme, Renderer> = rich_text([
            span::<(), _>(a),
            span(code).background(Color::BLACK),
            span(b),
            span(struck).strikethrough(true).underline(true),
        ])
        .width(width)
        .into();
        let mut ui = UserInterface::build(text, Size::new(300., 200.), cache, &mut renderer);
        ui.draw(
            &mut renderer,
            &Theme::Light,
            &Default::default(),
            Cursor::Unavailable,
        );
        let picture = renderer.screenshot(Size::new(300, 200), 1.0, Color::WHITE);
        (ui.into_cache(), picture)
    };
    let first = ["Read ", "the code here", " and then ", "forget it"];
    let second = ["Then read all of ", "this", " but ", "never that"];
    let mut kept = Cache::default();
    let mut pictures = Vec::new();
    for (words, width) in [(first, 280.), (first, 90.), (second, 90.), (second, 280.)] {
        let (cache, picture) = shown(kept, words, width);
        kept = cache;
        assert!(picture == shown(Cache::default(), words, width).1);
        assert!(!pictures.contains(&picture));
        pictures.push(picture);
    }
}

#[test]
fn streaming_keeps_literal_bars() {
    for text in ["a ||", "x |\n", "```sh\necho hello |"] {
        assert_eq!(
            shown(Content::parse(text).items()),
            shown(&parse(text).collect::<Vec<_>>())
        );
    }
}

/// Every level is one more call, so the depth is limited. This goes only a
/// little past the limit: far enough to show it, and safe without one.
#[test]
fn math_nested_past_any_real_formula_is_shown_as_written() {
    let nested = |depth: usize| format!("{}x{}", r"\sqrt{".repeat(depth), "}".repeat(depth));
    for (depth, converted) in [(1, true), (4, true), (40, false)] {
        let source = nested(depth);
        let items: Vec<_> = parse(&format!("Size ${source}$ here")).collect();
        let text = shown(&items);
        assert_eq!(text.contains('√'), converted, "{depth}: {text}");
        assert_eq!(text.contains(&source), !converted, "{depth}: {text}");
    }
}

/// Each level takes a share of the window thread's stack, and a file can
/// hold a line of a thousand `>`.
#[test]
fn quotes_and_lists_without_end_stay_shallow_and_keep_their_words() {
    fn depth(items: &[Item]) -> usize {
        let inside = |item: &Item| match item {
            Item::Quote(items) => 1 + depth(items),
            Item::List { bullets, .. } => {
                let bullets = bullets.iter().map(|bullet| {
                    let (Bullet::Point { items } | Bullet::Task { items, .. }) = bullet;
                    depth(items)
                });
                1 + bullets.max().unwrap_or(0)
            }
            _ => 0,
        };
        items.iter().map(inside).max().unwrap_or(0)
    }

    let quotes = ">".repeat(200);
    let table = format!("{quotes} | a | b |\n{quotes} |---|---|\n{quotes} | c | d |");
    let page = format!("{quotes} deep\n{quotes}\n{table}\n{quotes}\n{quotes} below\n\nafter");
    let items: Vec<_> = parse(&page).collect();
    assert!(depth(&items) <= 24, "{} deep", depth(&items));
    let [Item::Quote(_), Item::Paragraph(after)] = &items[..] else {
        panic!("the quote and what follows it: {}", items.len())
    };
    assert_eq!(after.plain_text(), "after");
    let words = shown(&items[..1]);
    for word in ["deep", "a", "d", "below"] {
        assert!(words.contains(word), "{word} in {words}");
    }

    let list: String = (0..100).map(|i| "  ".repeat(i) + "- row\n").collect();
    let items: Vec<_> = parse(&list).collect();
    assert!(depth(&items) <= 24, "{} deep", depth(&items));
    assert_eq!(shown(&items).matches("row").count(), 100);
}
