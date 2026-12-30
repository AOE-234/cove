use super::*;
use iced::advanced::widget::operation::Focusable;
use prev::markdown::edit::EditPane;

#[path = "markdown_editing/pictures.rs"]
mod pictures;
pub(super) use pictures::{audit, split};
#[path = "markdown_editing/front.rs"]
mod front;
#[path = "markdown_editing/height.rs"]
mod height;
#[path = "markdown_editing/missing.rs"]
mod missing;
#[path = "markdown_editing/passages.rs"]
mod passages;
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

/// The first line with words that shows in the editor.
fn first_line_showing(app: &mut App) -> (usize, String) {
    let editor = editor(app);
    for row in 0..4 {
        let y = editor.y + 24. + 11. + 21.7 * row as f32;
        toolbar_click(app, iced::Point::new(editor.x + 34., y));
        type_text_in_app(app, "§");
        finish(app);
        let text = saved(app);
        app.shortcut(Action::Undo);
        finish(app);
        let at = text.find('§').expect("a mark where the editor was clicked");
        let line = text[..at].matches('\n').count();
        let words = text.lines().nth(line).unwrap().replace('§', "");
        if !words.trim().is_empty() {
            return (at, words);
        }
    }
    panic!("no words at the top of the editor");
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

fn uneven_notes() -> String {
    let mut text = "# Field Notes\n\n".to_owned();
    for n in 1..=60 {
        let long = format!("part {n} was calm at low tide, ").repeat(1 + n % 7 * 3);
        text.push_str(&match n % 6 {
            0 => format!("## Heading {n}\n\n"),
            1 => format!("- First {n} **bold** {long}\n- Second {n} {long}\n- Third {n}\n\n"),
            2 => format!("```sh\nrun {n} {long}\nstop {n}\n```\n\n"),
            3 => format!("| Name {n} | Grade |\n|---|---|\n| Ada {n} | {long} |\n\n"),
            4 => format!("> Quoted {n} [a link](b.md) {long}\n\n"),
            _ => format!("Words {n} {long}\n\n"),
        });
    }
    text
}

/// The texts of the page and where they are.
fn page_texts(app: &mut App) -> Vec<(String, Rectangle)> {
    struct Texts(Vec<(String, Rectangle)>);
    impl Operation for Texts {
        fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
            visit(self);
        }
        fn custom(
            &mut self,
            _: Option<&iced::widget::Id>,
            bounds: Rectangle,
            state: &mut dyn std::any::Any,
        ) {
            if let Some(iced::widget::text::Words { text: words, .. }) = state.downcast_ref() {
                self.0.push((words.clone(), bounds));
            }
        }
    }
    let mut texts = Texts(Vec::new());
    app.operate(&mut texts);
    texts.0
}

/// The first text to start on the page as it shows, and where its first line
/// is on the screen.
fn first_text(app: &mut App) -> (String, f32) {
    let (view, _, offset) = app.scroller();
    let labels = page_texts(app).into_iter();
    let mut shown = labels.filter_map(|(words, at)| {
        let top = at.y - offset.y;
        let whole =
            top >= view.y + 23. && words.chars().filter(|c| c.is_alphanumeric()).count() > 4;
        (whole && at.x > view.x).then_some((words, top + 11.))
    });
    shown.next().unwrap()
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
fn the_pane_switcher_sits_in_the_middle_and_the_state_is_said_once() {
    let long = format!("```\n{}\n```", "a long command ".repeat(40));
    for size in SIZES {
        let mut app = open(&long, size);
        app.shortcut(Action::EditMarkdown);
        for pane in [EditPane::Source, EditPane::Split, EditPane::Preview] {
            app.send_markdown(M::SetEditPane(pane));
            finish(&mut app);
            let first = label_bounds(&mut app, "Source").unwrap();
            let last = label_bounds(&mut app, "Preview").unwrap();
            let middle = (first.center_x() + last.center_x()) / 2.;
            assert!(
                (middle - size.0 / 2.).abs() < 1.,
                "{size:?} {pane:?}: {middle}"
            );
        }
        app.send_markdown(M::SetEditPane(EditPane::Source));
        finish(&mut app);
        type_text_in_app(&mut app, "x");
        finish(&mut app);
        let labels = laid_out_labels(&mut app);
        let said = |word: &str| labels.iter().filter(|(label, _)| label == word).count();
        assert_eq!((said("Edited"), said("Editing")), (1, 0), "{size:?}");
    }
}

#[test]
fn long_lines_of_code_wrap_inside_their_box() {
    let line = "a long command ".repeat(40);
    for size in SIZES {
        for pane in [None, Some(EditPane::Preview)] {
            let mut app = open(&format!("```sh\n{line}\n```\n"), size);
            if let Some(pane) = pane {
                edit(&mut app, pane);
            }
            let texts = page_texts(&mut app);
            let found = texts.iter().find(|(words, _)| words.starts_with("a long"));
            let (_, code) = found.unwrap();
            assert!(
                code.width <= size.0 && code.height > 40.,
                "{size:?}: {code:?}"
            );
        }
    }
}

#[test]
fn more_formatting_waits_in_a_menu_that_escape_or_a_click_outside_closes() {
    let more = ["Code", "Quote", "Link", "Checklist", "Divider"];
    for size in SIZES {
        let mut app = open(LINES, size);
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
