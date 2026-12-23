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
