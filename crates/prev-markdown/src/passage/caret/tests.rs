use super::*;

/// `§` in `source` where a click before the first `|` of `texts` writes.
fn click(source: &str, texts: &[&str]) {
    let nearest = texts.iter().position(|t| t.contains('|')).unwrap();
    let shown = Shown {
        texts: texts.iter().map(|t| t.replace('|', "")).collect(),
        nearest,
        offset: texts[nearest].find('|').unwrap(),
        ..Shown::default()
    };
    for source in [source.to_owned(), source.replace('\n', "\r\n")] {
        let text = source.replace('§', "");
        let found = caret(&text, &(0..text.len()), &shown).unwrap();
        assert_eq!(format!("{}§{}", &text[..found], &text[found..]), source);
    }
}

#[test]
fn a_letter_on_the_page_is_found_in_its_source() {
    click("## §Low *tide*", &["|Low tide"]);
    click("## Low *ti§de*", &["Low ti|de"]);
    click("Low, §and out", &["Low, |and out"]);
    click("See [the map](maps/low.md) no§w", &["See the map no|w"]);
    click("a ![p](x.png) §b", &["a ", "|b"]);
    click("```\nif a:\n  §  b\n```", &["if a:", "  |  b"]);
    click("Salt &amp;§ sand", &["Salt &| sand"]);
    click("One\ntwo §lines", &["One two |lines"]);
    click("D §\\* E", &["D |* E"]);
    click("§\\* E", &["|* E"]);
    click("`a\\§`*b*", &["a\\|b"]);
    click("Ada $x^2$ §85", &["Ada x² |85"]);
    click("§Ada $x^2$ 85", &["|Ada x² 85"]);
    // Beside an equation, never inside its marks.
    click("Ada $x^2$§ 85", &["Ada x²| 85"]);
    click("Ada §$x^2$ 85", &["Ada |x² 85"]);
    click("Ada $x$§", &["Ada x|"]);
}

/// The room of an empty cell may be of any kind of space.
#[test]
fn an_empty_cell_takes_a_click_at_a_whole_letter() {
    for (room, before) in [
        ("\u{a0}", ""),
        ("\u{3000}", ""),
        (" \u{a0} ", " "),
        ("\u{a0} ", ""),
        ("  ", " "),
        (" ", ""),
    ] {
        let text = format!("| Name | Grade |\n|---|---|\n| Ada |{room}|");
        let place = |i: usize| Point::new((i % 2) as f32 * 300., (i / 2) as f32 * 40.);
        let shown = Shown {
            texts: ["Name", "Grade", "Ada"].map(str::to_owned).to_vec(),
            nearest: 1,
            cells: (0..4)
                .map(|i| Rectangle::new(place(i), iced::Size::new(40., 24.)))
                .collect(),
            cell: Some(1),
            point: Point::new(310., 52.),
            ..Shown::default()
        };
        let found = caret(&text, &(0..text.len()), &shown).unwrap();
        assert!(text.is_char_boundary(found), "{room:?}: {found}");
        let wanted = format!("| Ada |{before}");
        assert!(text[..found].ends_with(&wanted), "{room:?}: {found}");
    }
}

#[test]
fn one_of_several_that_read_the_same_is_told_by_its_order() {
    click("- —\n- §—\n- 85", &["—", "|—", "85"]);
    click("- 85\n- 85\n  - 8§5\n- 85", &["85", "85", "8|5", "85"]);
    click("- $x^2$ 85\n- $x^2$ §85", &["x² 85", "x² |85"]);
    click("> …\n>\n> …§", &["…", "…|"]);
    click("a ![p](x.png) b§", &["a", "b|"]);
    click("a ![p](x.png) b§", &["a", "p", "b|"]);
}

#[test]
fn lines_of_code_are_counted_even_when_they_are_blank_or_only_marks() {
    let code = "```rs\nfn a() {\n§}\n\n}\n```";
    click(code, &["fn a() {", "|}", "", "}"]);
    click(
        "```rs\nfn a() {\n}\n§\n}\n```",
        &["fn a() {", "}", "|", "}"],
    );
    click(
        "```rs\nfn a() {\n}\n\n}§\n```",
        &["fn a() {", "}", "", "}|"],
    );
    click("    a\n\n    §b", &["a", "", "|b"]);
}

#[test]
fn a_click_in_a_table_stays_in_its_cell() {
    let written = "| Name | Grade |\n|---|---|\n| Ada | |\n| Ben |  |\n| Cam | — |\n| Dee | 85 |";
    for eol in ["\n", "\r\n"] {
        let text = written.replace('\n', eol);
        let texts = ["Name", "Grade", "Ada", "Ben", "Cam", "—", "Dee", "85"];
        let size = |cell: usize| [32., 40., 25., 0., 25., 0., 25., 14., 25., 16.][cell];
        let cells: Vec<_> = (0..10)
            .map(|i| {
                let (x, y) = ((i % 2) as f32 * 300., (i / 2) as f32 * 40.);
                let height = if size(i) > 0. { 24. } else { 0. };
                Rectangle::new(Point::new(x, y), iced::Size::new(size(i), height))
            })
            .collect();
        for (row, before) in [
            (1, "| Ada |"),
            (2, "| Ben | "),
            (3, "| Cam | —"),
            (4, "| Dee | 85"),
        ] {
            // Under the heading of the grades, beside what is written there.
            let shown = Shown {
                texts: texts.map(str::to_owned).to_vec(),
                nearest: 1,
                cells: cells.clone(),
                cell: Some(1),
                point: Point::new(330., row as f32 * 40. + 12.),
                ..Shown::default()
            };
            let found = caret(&text, &(0..text.len()), &shown).unwrap();
            assert!(text[..found].ends_with(before), "{:?}", &text[..found]);
        }
    }
}

#[test]
fn a_click_in_the_information_stays_in_its_line() {
    let text = "---\ntitle: a\nclass: a\n---\nBody";
    let shown = |nearest, offset| Shown {
        texts: vec!["title: a".into(), "class: a".into()],
        nearest,
        offset,
        ..Shown::default()
    };
    let front = 0..text.find("\nBody").unwrap();
    assert!(text[caret_in_front(text, &front, &shown(1, 0)).unwrap()..].starts_with("class"));
    assert!(text[..caret_in_front(text, &front, &shown(0, 8)).unwrap()].ends_with("title: a"));
}

#[test]
fn a_line_that_was_broken_begins_with_its_own_first_letter() {
    click("Ada  \n§Ben  \nCam", &["Ada\n|Ben\nCam"]);
    click("Ada§  \nBen", &["Ada|\nBen"]);
    click("Ada<br>§Ben", &["Ada\n|Ben"]);
    click(
        "Ada\n§**Ben**".replace("§**", "**§").as_str(),
        &["Ada |Ben"],
    );
}

#[test]
fn what_is_not_sure_has_no_place() {
    let place = |text: &str, texts: &[&str], nearest| {
        let shown = Shown {
            texts: texts.iter().map(|t| (*t).to_owned()).collect(),
            nearest,
            ..Shown::default()
        };
        caret(text, &(0..text.len()), &shown)
    };
    // As many texts, but not the same ones.
    assert_eq!(place("- Ada\n- Ben", &["Ben", "Ada"], 1), Some(2));
    assert_eq!(place("- 85\n- 85", &["85", "x"], 0), None);
    assert_eq!(place("Grade ![a][p] Grade", &["Grade Grade"], 0), None);
    assert_eq!(place("![a](b.png)", &[], 0), None);
    // An equation is drawn in other letters, the words beside it are not.
    assert_eq!(place("Ben $x^2$ 85", &["Ada x² 85"], 0), None);
    assert_eq!(place("Ada $x^2$ 85", &["Ada x² 58"], 0), None);
    assert_eq!(place("$x^2$ 85 $y$", &["x² 58 y"], 0), None);
    assert_eq!(place("$x^2$ 85 $y$", &["x² 85 y"], 0), Some(0));
}
