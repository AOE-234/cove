use super::*;
use iced::advanced::widget::operation::Focusable;
use prev::markdown::edit::EditPane;

#[path = "markdown_editing/pictures.rs"]
mod pictures;
pub(super) use pictures::{audit, split};
#[path = "markdown_editing/front.rs"]
mod front;
#[path = "markdown_editing/missing.rs"]
mod missing;
#[path = "markdown_editing/shown.rs"]
mod shown;

const SIZES: [(f32, f32, bool); 3] = [
    (420., 680., false),
    (1040., 700., false),
    (1728., 1080., true),
];

fn open(text: &str, (width, height, full): (f32, f32, bool)) -> App {
    load_ui_fonts();
    let write = |path: &Path| std::fs::write(path, text).unwrap();
    let mut app = App::open_with("Field Notes.md", write, held);
    let bar = if full { 0. } else { TITLE_BAR };
    app.frame(bar, Size::new(width, height), full);
    finish(&mut app);
    app
}

fn long_notes() -> String {
    let mut text = "# Field Notes\n\n".to_owned();
    for n in 1..=90 {
        text.push_str(&match n % 6 {
            0 => format!("## Station {n}\n\n"),
            1 => format!("- Reading {n} north\n- Reading {n} south\n\n"),
            2 => format!("```\nlog {n}\n\nend {n}\n```\n\n"),
            _ => format!("Station {n} {}\n\n", "was calm at low tide. ".repeat(12)),
        });
    }
    text
}

fn editor(app: &mut App) -> Rectangle {
    struct Fields(Vec<Rectangle>);
    impl Operation for Fields {
        fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
            visit(self);
        }
        fn focusable(
            &mut self,
            _: Option<&iced::widget::Id>,
            bounds: Rectangle,
            _: &mut dyn Focusable,
        ) {
            self.0.push(bounds);
        }
    }
    let mut fields = Fields(Vec::new());
    app.operate(&mut fields);
    let area = |r: &Rectangle| r.width * r.height;
    let largest = fields
        .0
        .into_iter()
        .max_by(|a, b| area(a).total_cmp(&area(b)));
    largest
        .filter(|r| r.height > 100.)
        .expect("the source editor")
}

fn saved(app: &mut App) -> String {
    let id = app.doc();
    app.shortcut(Action::Save);
    for _ in 0..400 {
        finish(app);
        let md = app.prev.markdown_mut(id).unwrap();
        if !md.is_saving() && !md.has_unsaved_edits() {
            return std::fs::read_to_string(md.path()).unwrap();
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("never saved");
}

fn first_line_showing(app: &mut App) -> (usize, String) {
    let editor = editor(app);
    toolbar_click(app, iced::Point::new(editor.x + 34., editor.y + 24. + 8.));
    type_text_in_app(app, "§");
    finish(app);
    let text = saved(app);
    app.shortcut(Action::Undo);
    finish(app);
    let at = text.find('§').expect("a mark where the editor was clicked");
    let line = text[..at].matches('\n').count();
    (at, text.lines().nth(line).unwrap().replace('§', ""))
}

fn read_station(app: &mut App, station: usize) {
    app.send_markdown(M::JumpTo(station));
    finish(app);
    assert!(app.offset().y > 0.);
}

fn edit(app: &mut App, pane: EditPane) {
    app.shortcut(Action::EditMarkdown);
    app.send_markdown(M::SetEditPane(pane));
    finish(app);
}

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
            assert!((back - read).abs() < 2., "{size:?}: {read} then {back}");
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
    assert!(saved(&mut app).contains("AA"));
}

fn tool(app: &mut App, index: usize) -> iced::Point {
    let done = label_bounds(app, "Done").expect("the editing row").center();
    let below = if app.size.width < 500. { 35. } else { 0. };
    iced::Point::new(22. + 30. * index as f32, done.y + below)
}

fn press_tool(app: &mut App, index: usize) {
    let at = tool(app, index);
    toolbar_click(app, at);
    finish(app);
}

fn select(app: &mut App, line: usize, from: usize, to: usize) {
    use iced::widget::text_editor::{Action as Input, Motion};
    let mut keys = vec![Input::Move(Motion::DocumentStart)];
    keys.extend(vec![Input::Move(Motion::Down); line]);
    keys.push(Input::Move(Motion::Home));
    keys.extend(vec![Input::Move(Motion::Right); from]);
    keys.extend(vec![Input::Select(Motion::Right); to - from]);
    for key in keys {
        app.send_markdown(M::EditAction(key));
    }
    finish(app);
}

fn press_command(app: &mut App, key: &'static str) {
    let mut messages = Vec::new();
    let mods = Modifiers::COMMAND;
    let event = Event::Keyboard(keyboard::Event::KeyPressed {
        key: Key::Character(key.into()),
        modified_key: Key::Character(key.into()),
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers: mods,
        text: Some(key.into()),
        repeat: false,
    });
    let (_, statuses) = app.probe(|probe| probe.update(&[event], &mut messages));
    if statuses == [iced::event::Status::Ignored] {
        messages.push(Message::Key(app.id, Key::Character(key.into()), mods));
    }
    app.deliver(messages);
    finish(app);
}

const LINES: &str = "The tide was low.\n\nSecond line\n";

#[test]
fn the_formatting_bar_fits_and_works_in_every_window_and_view() {
    for size in SIZES {
        for pane in [EditPane::Source, EditPane::Split] {
            let mut app = open(LINES, size);
            edit(&mut app, pane);
            let labels = laid_out_labels(&mut app);
            let row = labels.iter().find(|(name, _)| name == "Done").unwrap().1;
            for (name, at) in &labels {
                let beside = (at.center_y() - tool(&mut app, 4).y).abs() < 12.;
                assert!(at.x >= 0. && at.x + at.width <= size.0, "{size:?} {name}");
                assert!(
                    !beside || at.x > 160.,
                    "{size:?}: {name} is under the tools"
                );
            }
            assert!(row.x + row.width < size.0);
            for (index, on) in [
                "The **tide** was low.",
                "The *tide* was low.",
                "# The tide was low.",
                "- The tide was low.",
            ]
            .into_iter()
            .enumerate()
            {
                select(&mut app, 0, 4, 8);
                press_tool(&mut app, index);
                assert_eq!(saved(&mut app), LINES.replace("The tide was low.", on));
                app.shortcut(Action::Undo);
                assert_eq!(saved(&mut app), LINES, "{size:?} undo {on}");
                app.shortcut(Action::Redo);
                assert!(saved(&mut app).starts_with(on), "{size:?} redo {on}");
                app.shortcut(Action::Undo);
                finish(&mut app);
            }
            select(&mut app, 0, 4, 8);
            press_tool(&mut app, 0);
            type_text_in_app(&mut app, "sea");
            press_tool(&mut app, 0);
            assert_eq!(saved(&mut app), LINES.replace("tide", "sea"));
        }
    }
}

#[test]
fn more_formatting_waits_in_a_menu_that_escape_or_a_click_outside_closes() {
    let more = ["Code", "Quote", "Link", "Checklist", "Divider"];
    for size in SIZES {
        let mut app = open(LINES, size);
        assert!(label_bounds(&mut app, "Editing").is_none());
        app.shortcut(Action::EditMarkdown);
        finish(&mut app);
        let shown = |app: &mut App| more.map(|name| label_bounds(app, name).is_some());
        assert_eq!(shown(&mut app), [false; 5]);
        select(&mut app, 0, 4, 8);
        press_tool(&mut app, 4);
        assert_eq!(shown(&mut app), [true; 5], "{size:?}");
        for name in more {
            let at = label_bounds(&mut app, name).unwrap();
            assert!(at.x > 0. && at.x + at.width < size.0 && at.y + at.height < size.1);
        }
        for (name, line) in [
            ("Code", "The `tide` was low."),
            ("Quote", "> The `tide` was low."),
            ("Checklist", "> - [ ] The `tide` was low."),
        ] {
            toolbar_click_label(&mut app, name);
            finish(&mut app);
            assert_eq!(shown(&mut app), [true; 5], "{name} keeps the menu open");
            assert!(saved(&mut app).starts_with(line), "{size:?} {name}");
        }
        dispatch_real_escape(&mut app);
        finish(&mut app);
        assert_eq!(shown(&mut app), [false; 5], "{size:?}: Escape");
        press_tool(&mut app, 4);
        toolbar_click(&mut app, iced::Point::new(size.0 - 60., size.1 - 60.));
        finish(&mut app);
        assert_eq!(shown(&mut app), [false; 5], "{size:?}: a click outside");

        for _ in 0..3 {
            app.shortcut(Action::Undo);
        }
        assert_eq!(saved(&mut app), LINES);
        select(&mut app, 0, 4, 8);
        press_tool(&mut app, 4);
        toolbar_click_label(&mut app, "Link");
        finish(&mut app);
        type_text_in_app(&mut app, "tide.md");
        assert!(saved(&mut app).starts_with("The [tide](tide.md) was low."));
        select(&mut app, 0, 0, 0);
        press_tool(&mut app, 4);
        toolbar_click_label(&mut app, "Divider");
        finish(&mut app);
        assert!(saved(&mut app).contains("low.\n\n---\n\nSecond line"));
    }
}

#[test]
fn formatting_keys_work_only_while_the_source_shows() {
    let mut app = open(LINES, SIZES[1]);
    let inspector = |app: &mut App| {
        let id = app.doc();
        app.prev.markdown_mut(id).unwrap().inspector_shown()
    };
    press_command(&mut app, "b");
    press_command(&mut app, "k");
    press_command(&mut app, "i");
    assert!(inspector(&mut app), "⌘I shows the Inspector while reading");
    press_command(&mut app, "i");
    assert_eq!(saved(&mut app), LINES);

    edit(&mut app, EditPane::Source);
    for (key, line) in [
        ("b", "The **tide** was low."),
        ("i", "The ***tide*** was low."),
        ("b", "The *tide* was low."),
        ("i", "The tide was low."),
        ("k", "The [tide]() was low."),
    ] {
        let at = saved(&mut app).find("tide").unwrap();
        select(&mut app, 0, at, at + 4);
        press_command(&mut app, key);
        let text = saved(&mut app);
        assert!(text.starts_with(line), "⌘{}: {text}", key.to_uppercase());
        assert!(!inspector(&mut app));
    }
    press_command(&mut app, "z");
    assert_eq!(saved(&mut app), LINES);
    app.send_markdown(M::SetEditPane(EditPane::Preview));
    finish(&mut app);
    press_command(&mut app, "b");
    assert_eq!(saved(&mut app), LINES);
    press_command(&mut app, "i");
    assert!(inspector(&mut app));
}

#[test]
fn a_double_click_formats_its_word_and_a_triple_click_its_line() {
    for (clicks, on) in [(2, "The **tide** was low."), (3, "**The tide was low.**")] {
        let mut app = open(LINES, SIZES[1]);
        edit(&mut app, EditPane::Split);
        let editor = editor(&mut app);
        for _ in 0..clicks {
            toolbar_click(&mut app, iced::Point::new(editor.x + 82., editor.y + 34.));
        }
        press_tool(&mut app, 0);
        assert_eq!(saved(&mut app), LINES.replace("The tide was low.", on));
        press_tool(&mut app, 0);
        assert_eq!(saved(&mut app), LINES, "{clicks} clicks, taken off again");
    }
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

const BOXES: &str = "- [x] Read\n- [ ] Rinse\n  - [ ] Twice\n\n1. [ ] Numbered\n\n> - [ ] Quoted\n";

fn ticked_box(app: &mut App) -> iced::Point {
    let accent = ui::Scheme::of(&cove_theme(false)).primary.into_rgba8();
    let image = reading_image(app, false);
    let filled = |x: u32, y: u32| {
        [(0, 0), (20, 0), (0, 20), (20, 20)].iter().all(|(dx, dy)| {
            let p = image.get_pixel(x + dx, y + dy).0;
            rgb_near([p[0], p[1], p[2]], [accent[0], accent[1], accent[2]], 4)
        })
    };
    let found = (200..image.height() - 30)
        .flat_map(|y| (8..image.width() - 30).map(move |x| (x, y)))
        .find(|&(x, y)| filled(x, y));
    let (x, y) = found.expect("the ticked box");
    iced::Point::new(x as f32 / 2. + 5., y as f32 / 2. + 5.)
}

fn pressable(app: &mut App, first: iced::Point) -> Vec<iced::Point> {
    let mut found: Vec<iced::Point> = Vec::new();
    for down in 0..60 {
        for indent in [0., 19., 26.] {
            let at = first + iced::Vector::new(indent, down as f32 * 4.);
            move_pointer(app, at);
            if reading_cursor(app) == mouse::Interaction::Pointer
                && found.iter().all(|other| at.y - other.y > 12.)
            {
                found.push(at);
            }
        }
    }
    found
}

#[test]
fn boxes_tick_only_while_editing() {
    for (size, pane) in [
        (SIZES[0], EditPane::Preview),
        (SIZES[1], EditPane::Preview),
        (SIZES[1], EditPane::Split),
        (SIZES[2], EditPane::Split),
    ] {
        let mut app = open(BOXES, size);
        let reading = ticked_box(&mut app);
        assert_eq!(pressable(&mut app, reading), [], "{size:?}: only drawn");
        for indent in [0., 19., 26.] {
            for down in 0..40 {
                let by = iced::Vector::new(indent, down as f32 * 6.);
                toolbar_click(&mut app, reading + by);
            }
        }
        finish(&mut app);
        assert_eq!(saved(&mut app), BOXES);

        edit(&mut app, pane);
        let first = ticked_box(&mut app);
        let boxes = pressable(&mut app, first);
        assert_eq!(boxes.len(), 4, "{size:?} {pane:?}: {boxes:?}");
        let mut expected = BOXES.to_owned();
        for (at, (from, to)) in boxes.into_iter().zip([
            ("[x] Read", "[ ] Read"),
            ("[ ] Rinse", "[x] Rinse"),
            ("[ ] Twice", "[x] Twice"),
            ("[ ] Quoted", "[x] Quoted"),
        ]) {
            toolbar_click(&mut app, at);
            finish(&mut app);
            let id = app.doc();
            assert!(app.prev.markdown_mut(id).unwrap().has_unsaved_edits());
            expected = expected.replacen(from, to, 1);
            assert_eq!(saved(&mut app), expected, "{size:?} {pane:?}");
        }
        app.shortcut(Action::Undo);
        assert_eq!(
            saved(&mut app),
            expected.replace("[x] Quoted", "[ ] Quoted")
        );
        app.shortcut(Action::Redo);
        assert_eq!(saved(&mut app), expected);
        app.shortcut(Action::EditMarkdown);
        finish(&mut app);
        for down in 0..40 {
            toolbar_click(&mut app, reading + iced::Vector::new(0., down as f32 * 6.));
        }
        finish(&mut app);
        assert_eq!(saved(&mut app), expected);
    }
}

fn soft_stone() -> Theme {
    let tone = ui::scheme::CoveTone::SoftStone;
    ui::scheme::theme_with_tone("Cove".into(), ui::scheme::COVE_SEED, false, true, tone)
}

#[test]
fn the_tools_stay_readable_in_every_theme() {
    for theme in [cove_theme(false), soft_stone(), cove_theme(true)] {
        for size in SIZES {
            let mut app = open(LINES, size);
            edit(&mut app, EditPane::Source);
            select(&mut app, 0, 4, 8);
            press_tool(&mut app, 0);
            app.pointer = mouse::Cursor::Unavailable;
            let image = image_of(&mut app, &theme);
            for index in 0..5 {
                let at = tool(&mut app, index);
                let under = px_rgb(&image, at.x - 10., at.y);
                let strongest = (-16..16)
                    .flat_map(|y| (-16..16).map(move |x| (x as f32 / 2., y as f32 / 2.)))
                    .map(|(x, y)| wcag_contrast(px_rgb(&image, at.x + x, at.y + y), under))
                    .fold(1., f64::max);
                assert!(strongest >= 4.5, "{size:?} tool {index}: {strongest:.2}");
            }
        }
    }
}
