//! The place in the note is kept between reading, Preview, Split and Source.
use super::*;

#[test]
fn edit_opens_at_the_passage_being_read_in_every_window_and_goes_back_to_it() {
    let text = long_notes();
    for size in SIZES {
        let mut app = open(&text, size);
        for station in [48, 24, 72] {
            read_station(&mut app, station);
            let read = app.offset().y;
            app.shortcut(Action::EditMarkdown);
            finish(&mut app);
            let (_, line) = first_line_showing(&mut app);
            assert_eq!(line, format!("## Station {station}"), "{size:?}");
            app.shortcut(Action::EditMarkdown);
            finish(&mut app);
            let back = app.offset().y;
            // A click on a row cut off at the top brings it in whole.
            assert!((back - read).abs() < 22., "{size:?}: {read} then {back}");
        }
    }
}

#[test]
fn edit_opens_part_way_down_a_long_paragraph() {
    let words = "The tide came in over the flats and went out again. ".repeat(900);
    let text = format!("# Log\n\n{words}\n");
    for size in SIZES {
        let mut app = open(&text, size);
        for part in [0.3, 0.8] {
            let extent = app.scroller().1.height - app.scroller().0.height;
            let by = extent * part - app.offset().y;
            wheel_at(&mut app, iced::Point::new(size.0 / 2., 400.), -by);
            finish(&mut app);
            let read = app.offset().y / app.scroller().1.height;
            app.shortcut(Action::EditMarkdown);
            finish(&mut app);
            let (at, _) = first_line_showing(&mut app);
            let shown = at as f32 / text.len() as f32;
            assert!((shown - read).abs() < 0.02, "{size:?}: {read} then {shown}");
            app.shortcut(Action::EditMarkdown);
            finish(&mut app);
        }
    }
}

#[test]
fn the_same_line_stays_at_the_same_height_between_the_preview_and_the_source() {
    let text = uneven_notes();
    for size in SIZES {
        let mut app = open(&text, size);
        edit(&mut app, EditPane::Preview);
        for by in [430., 777., 1301., 2222.] {
            wheel_at(&mut app, iced::Point::new(size.0 / 2., 400.), -by);
            finish(&mut app);
            let (words, height) = first_text(&mut app);
            let read = app.offset().y;
            app.send_markdown(M::SetEditPane(EditPane::Source));
            finish(&mut app);
            let source = editor(&mut app);
            toolbar_click(&mut app, iced::Point::new(source.x + 34., height));
            type_text_in_app(&mut app, "§");
            finish(&mut app);
            let marked = saved(&mut app);
            let line = marked.lines().find(|line| line.contains('§')).unwrap();
            let plain = |words: &str| words.replace(|c: char| !c.is_alphanumeric(), "");
            let start: String = plain(&words).chars().take(8).collect();
            assert!(
                plain(line).contains(&start),
                "{size:?}: {words:.40} became {line:.60}"
            );
            app.shortcut(Action::Undo);
            finish(&mut app);
            app.send_markdown(M::SetEditPane(EditPane::Preview));
            finish(&mut app);
            let back = app.offset().y;
            assert!((back - read).abs() < 1., "{size:?}: {read} then {back}");
        }
        for by in [500., 910., 1433.] {
            app.send_markdown(M::SetEditPane(EditPane::Source));
            finish(&mut app);
            let source = editor(&mut app);
            wheel_at(&mut app, source.center(), -by);
            finish(&mut app);
            let height = source.y + 24. + 130.;
            toolbar_click(&mut app, iced::Point::new(source.x + 34., height));
            type_text_in_app(&mut app, "§");
            finish(&mut app);
            let marked = saved(&mut app);
            app.shortcut(Action::Undo);
            finish(&mut app);
            let line = marked.lines().find(|line| line.contains('§')).unwrap();
            let words: String = line.replace(['§', '*'], "");
            let start: String = (words.trim_start_matches(|c: char| !c.is_alphanumeric()))
                .chars()
                .take(8)
                .collect();
            if start.len() < 8 || line.starts_with("|--") || line.starts_with("```") {
                continue;
            }
            app.send_markdown(M::SetEditPane(EditPane::Preview));
            finish(&mut app);
            let scrolled = app.offset().y;
            let labels = page_texts(&mut app);
            let (_, at) = labels.iter().find(|(w, _)| w.starts_with(&start)).unwrap();
            let (top, bottom) = (at.y - scrolled, at.y + at.height - scrolled);
            assert!(
                (top - 25.0..=bottom + 25.).contains(&height),
                "{size:?}: {start} at {height} is now at {top} to {bottom}"
            );
        }
    }
}

#[test]
fn split_view_and_the_preview_keep_the_passage_too() {
    let text = long_notes();
    let mut app = open(&text, SIZES[1]);
    read_station(&mut app, 48);
    edit(&mut app, EditPane::Split);
    assert_eq!(first_line_showing(&mut app).1, "## Station 48");
    let preview = app.offset().y;
    app.send_markdown(M::JumpTo(48));
    finish(&mut app);
    assert!((app.offset().y - preview).abs() < 40., "{preview}");

    app.send_markdown(M::SetEditPane(EditPane::Preview));
    finish(&mut app);
    read_station(&mut app, 72);
    app.send_markdown(M::SetEditPane(EditPane::Source));
    finish(&mut app);
    assert_eq!(first_line_showing(&mut app).1, "## Station 72");

    let mut app = open(&text, SIZES[2]);
    show_again(&mut app);
    finish(&mut app);
    let panes = app.scrollers();
    let page = |app: &mut App| {
        let mut panes = app.scrollers();
        panes.retain(|(view, content, _)| view.height > 400. && content.height > 3000.);
        panes.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
        panes
    };
    assert_eq!(page(&mut app).len(), 2, "{panes:?}");
    let (view, content, _) = page(&mut app)[1];
    wheel_at(&mut app, view.center(), -0.5 * content.height);
    finish(&mut app);
    assert_eq!(page(&mut app)[0].2.y, 0.);
    app.shortcut(Action::EditMarkdown);
    finish(&mut app);
    let (at, line) = first_line_showing(&mut app);
    let part = at as f32 / text.len() as f32;
    assert!((0.4..0.6).contains(&part), "{part} {line}");
}

#[test]
fn an_edit_opened_again_at_the_same_passage_keeps_its_cursor() {
    let mut app = open(&long_notes(), SIZES[1]);
    read_station(&mut app, 48);
    app.shortcut(Action::EditMarkdown);
    finish(&mut app);
    let editor = editor(&mut app);
    wheel_at(&mut app, editor.center(), -900.);
    finish(&mut app);
    let (_, line) = first_line_showing(&mut app);
    assert_ne!(line, "## Station 48");
    app.shortcut(Action::EditMarkdown);
    app.shortcut(Action::EditMarkdown);
    finish(&mut app);
    assert_eq!(first_line_showing(&mut app).1, line);
    toolbar_click(&mut app, iced::Point::new(editor.x + 34., editor.y + 300.));
    for _ in 0..2 {
        type_text_in_app(&mut app, "A");
        app.shortcut(Action::EditMarkdown);
        app.shortcut(Action::EditMarkdown);
        finish(&mut app);
    }
    let text = saved(&mut app);
    let typed: Vec<_> = text.lines().filter(|line| line.contains('A')).collect();
    assert!(text.contains("AA"), "{typed:?}");
}

#[test]
fn a_format_far_down_a_long_note_does_not_move_the_page() {
    let mut app = open(&long_notes(), SIZES[1]);
    read_station(&mut app, 48);
    app.shortcut(Action::EditMarkdown);
    finish(&mut app);
    let editor = editor(&mut app);
    let (_, top) = first_line_showing(&mut app);
    for _ in 0..2 {
        toolbar_click(&mut app, iced::Point::new(editor.x + 60., editor.y + 220.));
    }
    press_tool(&mut app, 0);
    press_command(&mut app, "z");
    press_command(&mut app, "b");
    assert_eq!(first_line_showing(&mut app).1, top);
}
