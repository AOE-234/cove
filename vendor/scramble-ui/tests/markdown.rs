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
