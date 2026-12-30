//! Writing in Preview: a click opens the Markdown of what was clicked.
use super::*;

const NOTE: &str = "---\ntitle: Tides\n---\n# Low tide\n\nThe water was *calm* all day.\n\n\
See [the map](maps/low.md) of it now.\n\n- first reading\n- second reading\n\n\
> A quoted remark.\n\n```\nlog one\nlog two\n```\n\n| Hour | Depth |\n|------|-------|\n| nine | three |\n\n\
The water was *calm* all day.\n\nThe last words.\n";

/// The text that begins with `words`, as it shows. The last of several.
fn shown(app: &mut App, words: &str) -> Rectangle {
    let offset = app.offset().y;
    let texts = page_texts(app).into_iter().rev();
    let mut found = texts.filter(|(text, _)| text.starts_with(words));
    let (_, at) = found
        .next()
        .unwrap_or_else(|| panic!("no {words} on the page"));
    Rectangle {
        y: at.y - offset,
        ..at
    }
}

fn click_start(app: &mut App, words: &str) -> iced::Point {
    let at = shown(app, words);
    let point = iced::Point::new(at.x + 1., at.y + 12.);
    toolbar_click(app, point);
    finish(app);
    point
}

pub(super) fn click_end(app: &mut App, words: &str) {
    let at = shown(app, words);
    toolbar_click(
        app,
        iced::Point::new(at.x + at.width - 2., at.y + at.height - 8.),
    );
    finish(app);
}

/// The passage that is open. Fields of the bars are as low as a line.
fn passage(app: &mut App) -> Option<Rectangle> {
    struct Fields(Vec<Rectangle>);
    impl Operation for Fields {
        fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
            visit(self);
        }
        fn focusable(
            &mut self,
            _: Option<&iced::widget::Id>,
            bounds: Rectangle,
            field: &mut dyn Focusable,
        ) {
            if field.is_focused() {
                self.0.push(bounds);
            }
        }
    }
    let mut fields = Fields(Vec::new());
    app.operate(&mut fields);
    let offset = app.offset().y;
    fields.0.pop().map(|at| Rectangle {
        y: at.y - offset,
        ..at
    })
}

fn blank(app: &mut App) {
    let (view, ..) = app.scroller();
    toolbar_click(app, iced::Point::new(view.x + 4., view.y + 6.));
    finish(app);
}

#[test]
fn a_click_in_preview_writes_exactly_there_and_nowhere_else() {
    for crlf in [false, true] {
        let note = if crlf {
            NOTE.replace('\n', "\r\n")
        } else {
            NOTE.to_owned()
        };
        for size in SIZES {
            for (words, before, after) in [
                ("Low tide", "Low tide", "Low tide"),
                ("See the", "See [the map]", "it now."),
                ("second reading", "second reading", "second reading"),
                ("A quoted", "A quoted remark.", "A quoted remark."),
                ("log two", "log two", "log two"),
                ("three", "three", "three"),
                ("The last", "The last words.", "The last words."),
            ] {
                for end in [false, true] {
                    let mut app = open(&note, size);
                    edit(&mut app, EditPane::Preview);
                    let at = if end {
                        click_end(&mut app, words);
                        note.rfind(after).unwrap() + after.len()
                    } else {
                        click_start(&mut app, words);
                        note.rfind(before).unwrap()
                    };
                    assert!(passage(&mut app).is_some(), "{size:?} {words}");
                    assert_eq!(saved(&mut app), note, "a click alone changes nothing");
                    type_text_in_app(&mut app, "§");
                    let expected = format!("{}§{}", &note[..at], &note[at..]);
                    assert_eq!(saved(&mut app), expected, "{size:?} {words} end: {end}");
                    type_text_in_app(&mut app, "x");
                    let expected = format!("{}§x{}", &note[..at], &note[at..]);
                    assert_eq!(saved(&mut app), expected, "Save leaves it open");
                    blank(&mut app);
                    assert_eq!(passage(&mut app), None, "{size:?} {words}");
                    let texts = page_texts(&mut app);
                    assert!(texts.iter().any(|(text, _)| text.contains("§x")));
                    // Save came between the two letters.
                    app.shortcut(Action::Undo);
                    app.shortcut(Action::Undo);
                    finish(&mut app);
                    assert_eq!(saved(&mut app), note, "{size:?} {words}: undone");
                }
            }
        }
    }
}

#[test]
fn a_line_added_ends_as_the_file_does_and_can_become_a_passage() {
    for eol in ["\n", "\r\n"] {
        let note = NOTE.replace('\n', eol);
        let mut app = open(&note, SIZES[1]);
        edit(&mut app, EditPane::Preview);
        click_end(&mut app, "The water was");
        for _ in 0..2 {
            press_enter(&mut app);
        }
        type_text_in_app(&mut app, "New here.");
        let at = note.rfind("all day.").unwrap() + 8;
        let expected = format!("{}{eol}{eol}New here.{}", &note[..at], &note[at..]);
        assert_eq!(saved(&mut app), expected);
        assert!(passage(&mut app).is_some());
        // The next is opened by where it shows, below what has grown.
        click_start(&mut app, "The last");
        type_text_in_app(&mut app, "§");
        assert_eq!(saved(&mut app), expected.replace("The last", "§The last"));
        shown(&mut app, "New here.");
        for _ in 0..12 {
            app.shortcut(Action::Undo);
        }
        finish(&mut app);
        assert_eq!(saved(&mut app), note);
    }
}

#[test]
fn only_a_click_on_words_while_editing_opens_a_passage() {
    let note = NOTE.replace("maps/low.md", "#low-tide");
    let mut app = open(&note, SIZES[1]);
    click_start(&mut app, "The last");
    assert_eq!(passage(&mut app), None, "reading never edits");
    edit(&mut app, EditPane::Preview);
    // A drag selects.
    let at = shown(&mut app, "The last");
    let (from, to) = (
        iced::Point::new(at.x + 2., at.y + 12.),
        iced::Point::new(at.x + 70., at.y + 12.),
    );
    move_pointer(&mut app, from);
    app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    move_pointer(&mut app, to);
    app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    finish(&mut app);
    assert_eq!(passage(&mut app), None, "a drag selects");
    let id = app.doc();
    assert!(app.prev.markdown_mut(id).unwrap().has_selection());
    // A link is followed.
    let at = shown(&mut app, "See the");
    toolbar_click(&mut app, iced::Point::new(at.x + 55., at.y + 12.));
    finish(&mut app);
    assert_eq!(passage(&mut app), None, "a link");
    app.send_markdown(M::SetPanMode(true));
    finish(&mut app);
    click_start(&mut app, "The last");
    assert_eq!(passage(&mut app), None, "the Hand");
    app.send_markdown(M::SetPanMode(false));
    finish(&mut app);
    click_start(&mut app, "The last");
    assert!(passage(&mut app).is_some());
    dispatch_real_escape(&mut app);
    finish(&mut app);
    assert_eq!(passage(&mut app), None, "Escape");
    assert_eq!(saved(&mut app), note);
}

#[test]
fn a_passage_opens_and_closes_at_the_height_it_was_read() {
    let text = uneven_notes();
    for size in SIZES {
        for by in [430., 1301., 2222.] {
            let mut app = open(&text, size);
            edit(&mut app, EditPane::Preview);
            wheel_at(&mut app, iced::Point::new(size.0 / 2., 400.), -by);
            finish(&mut app);
            let (view, _, offset) = app.scroller();
            let texts = page_texts(&mut app).into_iter();
            let (words, at) = texts
                .filter(|(words, _)| words.len() > 12)
                .find(|(_, at)| at.x > view.x && at.y - offset.y > view.y + 200.)
                .unwrap();
            let point = iced::Point::new(at.x + 1., at.y - offset.y + 11.);
            toolbar_click(&mut app, point);
            finish(&mut app);
            let open = passage(&mut app).unwrap();
            assert!(
                open.y <= point.y && point.y <= open.y + open.height,
                "{size:?} {words}"
            );
            type_text_in_app(&mut app, "§");
            app.send_markdown(M::SetEditPane(EditPane::Source));
            finish(&mut app);
            type_text_in_app(&mut app, "x");
            app.send_markdown(M::SetEditPane(EditPane::Preview));
            finish(&mut app);
            let start: String = words.chars().take(6).collect();
            let now = shown(&mut app, &format!("§x{start}"));
            assert!(
                (now.y + 11. - point.y).abs() < 30.,
                "{size:?} {words}: {now:?} {point:?}"
            );
        }
    }
}

#[test]
fn a_long_passage_stays_in_view_while_it_is_written_and_scrolls_with_the_page() {
    let mut app = open(&long_notes(), SIZES[0]);
    edit(&mut app, EditPane::Preview);
    click_end(&mut app, "Station 3 ");
    for _ in 0..40 {
        press_enter(&mut app);
        type_text_in_app(&mut app, "more");
    }
    finish(&mut app);
    let (view, ..) = app.scroller();
    let open = passage(&mut app).unwrap();
    let last = open.y + open.height;
    assert!(
        open.height > 800. && last > view.y + 40. && last < view.y + view.height + 8.,
        "{open:?} {view:?}"
    );
    let before = app.offset().y;
    wheel_at(&mut app, view.center(), 200.);
    finish(&mut app);
    assert!(app.offset().y < before - 100., "the wheel moves the page");
}

#[test]
fn formats_boxes_and_undo_work_beside_an_open_passage() {
    let note = format!("{BOXES}\nThe tide was low.\n");
    let mut app = open(&note, SIZES[1]);
    edit(&mut app, EditPane::Preview);
    let first = ticked_box(&mut app);
    let at = click_start(&mut app, "The tide");
    for _ in 0..2 {
        toolbar_click(&mut app, iced::Point::new(at.x + 42., at.y));
    }
    press_command(&mut app, "b");
    let bold = note.replace("tide", "**tide**");
    assert_eq!(saved(&mut app), bold);
    assert!(passage(&mut app).is_some());
    press_command(&mut app, "z");
    finish(&mut app);
    assert_eq!(saved(&mut app), note);
    assert!(
        passage(&mut app).is_some(),
        "Undo in the passage leaves it open"
    );
    press_command(&mut app, "b");
    toolbar_click(&mut app, first);
    finish(&mut app);
    assert_eq!(saved(&mut app), bold.replace("[x] Read", "[ ] Read"));
    assert_eq!(passage(&mut app), None);
    app.shortcut(Action::Undo);
    app.shortcut(Action::Undo);
    finish(&mut app);
    assert_eq!(saved(&mut app), note);
}

#[test]
fn an_empty_note_can_be_begun_in_preview_and_a_passage_can_be_emptied() {
    let empty = "---\ntitle: New\n---\n";
    let mut app = open(empty, SIZES[1]);
    edit(&mut app, EditPane::Preview);
    blank(&mut app);
    type_text_in_app(&mut app, "First");
    assert_eq!(saved(&mut app), format!("{empty}First"));
    assert!(passage(&mut app).is_some());

    let mut app = open("One\n\nTwo\n\nThree\n", SIZES[1]);
    edit(&mut app, EditPane::Preview);
    click_start(&mut app, "Two");
    press_command(&mut app, "a");
    type_text_in_app(&mut app, " ");
    assert_eq!(saved(&mut app), "One\n\n \n\nThree\n");
    type_text_in_app(&mut app, "x");
    assert_eq!(saved(&mut app), "One\n\n x\n\nThree\n");
}

fn press_enter(app: &mut App) {
    app.settle(vec![named_key(keyboard::key::Named::Enter)]);
}

#[test]
fn a_grade_goes_to_the_row_that_was_clicked() {
    let note = "| Name | Grade |\n|---|---|\n| Ada | — |\n| Ben | 85 |\n| Cam |  |\n| Dee | 85 |\n\nEnd.\n";
    for size in SIZES {
        for (row, written) in [
            ("Ada", "| Ada | 90"),
            ("Cam", "| Cam | 90"),
            ("Dee", "| Dee | 90"),
        ] {
            let mut app = open(note, size);
            edit(&mut app, EditPane::Preview);
            let (name, grades) = (shown(&mut app, row), shown(&mut app, "Grade"));
            toolbar_click(&mut app, iced::Point::new(grades.x + 1., name.center_y()));
            finish(&mut app);
            type_text_in_app(&mut app, "90");
            let text = saved(&mut app);
            let line = text.lines().find(|line| line.contains(row)).unwrap();
            assert!(line.starts_with(written), "{size:?} {row}: {text}");
            assert_eq!(text.replacen("90", "", 1), note, "{size:?} {row}");
        }
    }
}

#[test]
fn a_table_is_told_by_its_cells_whatever_they_hold() {
    let table =
        "| Name | Grade |\n|---|---|\n| $x^2$ | 85 |\n| ![p](gone.png) | 85 |\n| Dee | 85 |\n";
    let quoted = "> | Name | Grade |\n> |---|---|\n> | Ada | 85 |\n> | Ben |  |\n>\n> 85\n";
    for note in [table, quoted] {
        let mut app = open(note, SIZES[1]);
        edit(&mut app, EditPane::Preview);
        click_start(&mut app, "85");
        type_text_in_app(&mut app, "§");
        let at = note.rfind("85").unwrap();
        let expected = format!("{}§{}", &note[..at], &note[at..]);
        assert_eq!(saved(&mut app), expected);
    }
}

#[test]
fn what_is_named_elsewhere_or_only_a_mark_does_not_move_a_click() {
    let front = "---\ntitle: Test\nclass: Biochem\n---\n\n";
    for (before, words) in [
        ("See ![plot][fig] above.\n\n", "Ada"),
        ("See ![plot][FIG] and [a][fig] [fig].\n\n", "Ben"),
        ("~~~rs\nfn a() {\n    return;\n}\nfn b() {}\n~~~\n\n", "}"),
        ("<!-- a -->\n\n<div>\n\nIn\n\n</div>\n\n", "Ada"),
        (front, "class: Biochem"),
        (front, "Ada"),
    ] {
        let note = format!("{before}Ada\n\nBen\n\nCam\n\n[fig]: plot.png \"Ada\"\n");
        let mut app = open(&note, SIZES[1]);
        if before == front {
            app.send_markdown(M::ToggleFront);
        }
        edit(&mut app, EditPane::Preview);
        click_start(&mut app, words);
        type_text_in_app(&mut app, "§");
        let expected = note.replacen(words, &format!("§{words}"), 1);
        assert_eq!(saved(&mut app), expected, "{words} after {before}");
    }
}

#[test]
fn the_source_takes_over_the_cursor_of_the_passage() {
    let mut app = open("Ada\n\nBen\n\nCam\n", SIZES[1]);
    edit(&mut app, EditPane::Source);
    press_command(&mut app, "a");
    app.send_markdown(M::SetEditPane(EditPane::Preview));
    finish(&mut app);
    click_start(&mut app, "Ben");
    app.send_markdown(M::SetEditPane(EditPane::Source));
    finish(&mut app);
    type_text_in_app(&mut app, "§");
    assert_eq!(saved(&mut app), "Ada\n\n§Ben\n\nCam\n", "a click alone");
    app.send_markdown(M::SetEditPane(EditPane::Preview));
    finish(&mut app);
    click_start(&mut app, "Cam");
    press_command(&mut app, "a");
    app.settle(vec![named_key(keyboard::key::Named::ArrowRight)]);
    app.send_markdown(M::SetEditPane(EditPane::Source));
    finish(&mut app);
    type_text_in_app(&mut app, "x");
    assert_eq!(
        saved(&mut app),
        "Ada\n\n§Ben\n\nCamx\n",
        "a selection given up"
    );
}

#[test]
fn a_grade_goes_to_the_line_that_was_clicked_between_line_breaks() {
    for note in [
        "Ada  \nBen  \nCam\n",
        "Ada  \r\nBen  \r\nCam\r\n",
        "Ada<br>Ben<br>Cam\n",
    ] {
        let mut app = open(note, SIZES[1]);
        edit(&mut app, EditPane::Preview);
        let at = shown(&mut app, "Ada");
        toolbar_click(&mut app, iced::Point::new(at.x + 1., at.center_y()));
        finish(&mut app);
        type_text_in_app(&mut app, "90 ");
        assert_eq!(saved(&mut app), note.replace("Ben", "90 Ben"));
    }
}

#[test]
fn words_beside_missing_pictures_are_not_taken_for_theirs() {
    let note = "![85](a.png) 85 ![85](b.png)\n\nEnd.\n";
    let mut app = open(note, SIZES[1]);
    edit(&mut app, EditPane::Preview);
    let texts = page_texts(&mut app);
    assert_eq!(texts.iter().filter(|(text, _)| text == "85").count(), 3);
    click_start(&mut app, "85");
    type_text_in_app(&mut app, "§");
    assert_eq!(saved(&mut app), note, "no one can tell which it was");
}

#[test]
fn a_grade_goes_to_the_column_that_was_clicked_in_a_wide_table_moved_sideways() {
    let heads: String = (10..30).map(|i| format!(" Quiz {i} |")).collect();
    let row = |from: usize| -> String { (from..from + 20).map(|i| format!(" {i} |")).collect() };
    let rule = "---|".repeat(21);
    let note = format!(
        "| Name |{heads}\n|{rule}\n| Ada |{}\n| Ben |{}\n\nEnd.\n",
        row(100),
        row(200)
    );
    for size in SIZES {
        for by in [0., 94., 230.] {
            let mut app = open(&note, size);
            edit(&mut app, EditPane::Preview);
            let wide = |app: &mut App| {
                let boxes = app.scrollers().into_iter();
                let mut wide = boxes.filter(|(view, content, _)| content.width > view.width + 50.);
                wide.next().unwrap()
            };
            let (view, ..) = wide(&mut app);
            move_pointer(&mut app, view.center());
            let delta = mouse::ScrollDelta::Pixels { x: -by, y: 0. };
            app.settle(vec![iced::Event::Mouse(mouse::Event::WheelScrolled {
                delta,
            })]);
            finish(&mut app);
            let (view, _, moved) = wide(&mut app);
            assert!(by == 0. || moved.x > 50., "{size:?} {moved:?}");
            let at = shown(&mut app, "203");
            let point = iced::Point::new(at.x + 1. - moved.x, at.center_y());
            assert!(view.contains(point), "{size:?} {by}");
            toolbar_click(&mut app, point);
            finish(&mut app);
            type_text_in_app(&mut app, "§");
            assert_eq!(
                saved(&mut app),
                note.replace("203", "§203"),
                "{size:?} {by}"
            );
        }
    }
}

/// Where no one can tell the place, nothing is typed until it is clicked in
/// the Markdown.
#[test]
fn a_grade_is_never_written_where_it_is_not_sure() {
    let short = "| Name | Grade |\n|---|---|\n| Ada |\n| Ben | 85 |\n\nEnd.\n";
    let quoted = "> | Name | Grade |\n> |---|---|\n> | Ada |  |\n> | Ben | 85 |\n\nEnd.\n";
    let indented = "  | Name | Grade |\n  |---|---|\n  | Ada |  |\n  | Ben | 85 |\n\nEnd.\n";
    for (note, expected) in [
        (short, short.to_owned()),
        (quoted, quoted.replace("Ada |  |", "Ada | 90 |")),
        (indented, indented.replace("Ada |  |", "Ada | 90 |")),
    ] {
        let mut app = open(note, SIZES[1]);
        edit(&mut app, EditPane::Preview);
        let (name, grades) = (shown(&mut app, "Ada"), shown(&mut app, "Grade"));
        let point = iced::Point::new(grades.x + 1., name.center_y());
        toolbar_click(&mut app, point);
        finish(&mut app);
        type_text_in_app(&mut app, "90");
        assert_eq!(saved(&mut app), expected);
        if note == short {
            assert_eq!(passage(&mut app), None, "it has no cursor yet");
            press_command(&mut app, "b");
            assert_eq!(saved(&mut app), short);
            toolbar_click(&mut app, point);
            finish(&mut app);
            assert!(passage(&mut app).is_some(), "a click in it gives it one");
            type_text_in_app(&mut app, "§");
            assert_eq!(saved(&mut app).matches('§').count(), 1);
        }
    }
}
