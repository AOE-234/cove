use super::*;
use prev_test_kit::place::{App, TITLE_BAR, typed};
use prev_test_kit::reading::{finish, held, press_at, text_inputs};

type Reach = (&'static str, fn(&mut App));

const ASSISTANT: Reach = ("assistant", |app| {
    let doc = app.doc();
    app.prev.tab_mut(doc).unwrap().assistant = Some(assistant::Panel::new(None));
    app.settle(vec![]);
    let fields = text_inputs(app);
    let question = fields.into_iter().max_by(|a, b| a.x.total_cmp(&b.x));
    press(app, question.unwrap());
});
const FIND: Reach = ("find", |app| app.shortcut(Action::Find));
const RENAME: Reach = ("rename", |app| app.shortcut(Action::Rename));

fn press(app: &mut App, field: iced::Rectangle) {
    press_at(app, field.center_x(), field.center_y());
}

fn nth_from_last(app: &mut App, back: usize) {
    let fields = text_inputs(app);
    press(app, fields[fields.len() - back]);
}

fn save(app: &mut App) {
    app.shortcut(Action::Save);
    finish(app);
}

fn no_field_undoes_the_document(
    app: &mut App,
    page: fn(&mut App),
    fields: &[Reach],
    edited: impl Fn(&Path) -> bool,
) {
    let tab = app.window().active_tab();
    let Content::Document(document) = &tab.content else {
        panic!("a document");
    };
    let path = document.shown_path().to_owned();
    save(app);
    assert!(edited(&path));
    let mut wrong = Vec::new();
    for (name, reach) in fields {
        page(app);
        reach(app);
        app.settle(vec![typed("9")]);
        let menu = app.prev.menu_state();
        for action in [Action::Undo, Action::Redo, Action::Undo] {
            app.shortcut(action);
        }
        for action in [Action::Undo, Action::Redo, Action::Undo] {
            app.send(Message::External(External::Menu(action)));
        }
        page(app);
        save(app);
        if !edited(&path) {
            wrong.push(format!("{name}: reached the document"));
            app.shortcut(Action::Redo);
            save(app);
        }
        if menu.enabled_for("undo") {
            wrong.push(format!("{name}: Edit > Undo is on"));
        }
        if !app.prev.menu_state().enabled_for("undo") {
            wrong.push(format!("{name}: Undo stays off"));
        }
        app.prev.tab_mut(app.doc()).unwrap().assistant = None;
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    app.shortcut(Action::Undo);
    save(app);
    assert!(!edited(&path), "Undo works again on the page");
    app.shortcut(Action::Redo);
    save(app);
    assert!(edited(&path));
}

#[test]
fn undo_typed_in_a_field_leaves_the_grade_in_the_pdf() {
    let write = |path: &Path| std::fs::write(path, form_pdf()).unwrap();
    let mut app = App::open_with("report.pdf", write, held);
    finish(&mut app);
    let grade = EditMessage::Agent(Box::new(note("Grade 90")));
    app.send_pdf(pdf_window::Message::Edit(grade));
    finish(&mut app);
    let number: Reach = ("page number", |app| app.shortcut(Action::GoToPage));
    no_field_undoes_the_document(
        &mut app,
        |app| press_at(app, 450., 640.),
        &[FIND, number, RENAME, ASSISTANT],
        |path| notes_on_disk(path) == ["Grade 90"],
    );
}

#[test]
fn undo_typed_in_a_field_leaves_the_photo_as_it_was() {
    use image_window::{Message as I, Panel};
    let write = |path: &Path| ::image::RgbImage::new(400, 200).save(path).unwrap();
    let mut app = App::open_with("report.png", write, held);
    finish(&mut app);
    app.send_image(I::Edit(Edit::RotateRight));
    finish(&mut app);
    fn panel(app: &mut App, panel: Panel, back: usize) {
        let shown = match &app.window().active_tab().content {
            Content::Document(document) => document.images.as_ref().unwrap().panel(),
            _ => None,
        };
        if shown != Some(panel) {
            app.send_image(I::TogglePanel(panel));
            finish(app);
        }
        nth_from_last(app, back);
    }
    no_field_undoes_the_document(
        &mut app,
        |app| press_at(app, 300., 640.),
        &[
            ("keywords", |app| panel(app, Panel::Inspector, 2)),
            ("description", |app| panel(app, Panel::Inspector, 1)),
            ("width", |app| panel(app, Panel::AdjustSize, 2)),
            ("height", |app| panel(app, Panel::AdjustSize, 1)),
            FIND,
            RENAME,
            ASSISTANT,
        ],
        |path| image_size(path) == (200, 400),
    );
}

#[test]
fn undo_typed_in_a_field_leaves_the_note_text() {
    let write = |path: &Path| std::fs::write(path, "feedback").unwrap();
    let mut app = App::open_with("report.md", write, held);
    finish(&mut app);
    app.frame(TITLE_BAR, iced::Size::new(1500., 800.), false);
    app.send_markdown(Md::ToggleEdit);
    app.send_markdown(Md::EditAction(Input::Edit(Text::Insert('B'))));
    let size: Reach = ("text size", |app| app.send_markdown(Md::TextSizeBegin));
    no_field_undoes_the_document(
        &mut app,
        |app| press_at(app, 200., 400.),
        &[FIND, size, RENAME, ASSISTANT],
        |path| std::fs::read_to_string(path).unwrap() == "Bfeedback",
    );
}

#[test]
fn find_in_one_window_leaves_undo_in_the_other() {
    let dir = test_folder();
    let mut d = Driver::new();
    let [(a, first), (b, second)] = ["A", "B"].map(|folder| {
        let path = dir.path().join(folder).join("report.pdf");
        std::fs::create_dir(path.parent().unwrap()).unwrap();
        std::fs::write(&path, form_pdf()).unwrap();
        let w = d.open(&path);
        d.edit(w, note(folder));
        assert!(d.run_until(LIMIT, |d| !d.viewer(w).has_edits_in_flight()));
        (w, path)
    });
    let find = d.prev.shortcut(d.prev.doc(a), Action::Find);
    d.add(find);
    for w in [a, b] {
        d.send(Message::WindowFocused(w));
        d.send(Message::External(External::Menu(Action::Undo)));
    }
    d.close_and_wait(a, LIMIT);
    d.close_and_wait(b, LIMIT);
    assert_eq!(notes_on_disk(&first), ["A"]);
    assert!(notes_on_disk(&second).is_empty());
}

#[test]
fn find_leaves_the_mark_on_a_drawing() {
    let (_dir, path) = prev_test_kit::file_in_folder("report.svg", DRAWING);
    let (mut d, w) = Driver::new().with_file(&path);
    let doc = d.prev.doc(w);
    d.open_photo_markup(w, Some("Grade"), LIMIT);
    let marks = |d: &mut Driver| {
        assert!(d.run_until(LIMIT, |d| {
            let viewer = d.images(w).unwrap().agent_markup().unwrap().1;
            viewer.is_some_and(|v| !v.has_edits_in_flight())
        }));
        let viewer = d.images(w).unwrap().agent_markup().unwrap().1.unwrap();
        let page = iced::futures::executor::block_on(viewer.handle.markup(0));
        prev_pdf::worker::flatten(page).unwrap().annotations.len()
    };
    for (focused, left) in [(true, 1), (false, 0)] {
        d.send_image(doc, image_window::Message::SearchFocus(focused));
        command(&mut d, w, Action::Undo);
        assert_eq!(marks(&mut d), left);
    }
}

#[test]
fn typing_in_the_document_after_find_keeps_its_own_undo() {
    use prev::pdf::markup::Tool;
    let write = |path: &Path| std::fs::write(path, form_pdf()).unwrap();
    let mut app = App::open_with("report.pdf", write, held);
    let path = app._dir.path().join("report.pdf");
    finish(&mut app);
    let grade = EditMessage::Agent(Box::new(note("Grade 90")));
    app.send_pdf(pdf_window::Message::Edit(grade));
    finish(&mut app);
    for tool in [Tool::Select, Tool::Note, Tool::TextBox] {
        app.shortcut(Action::Find);
        app.send_pdf(pdf_window::Message::Edit(EditMessage::SetTool(tool)));
        let (x, y) = if tool == Tool::Select {
            (180., 712.)
        } else {
            (300., 400.)
        };
        let at = prev_test_kit::reading::page_point(&mut app, 0, x, 792. - y);
        press_at(&mut app, at.x, at.y);
        let typing = |app: &App| {
            let edit = &app.viewer().edit;
            let text = edit.text.as_ref().map(|t| t.content.text());
            text.unwrap_or_else(|| edit.field.as_ref().unwrap().value.clone())
                .trim_end()
                .to_owned()
        };
        assert_eq!(typing(&app), "", "{tool:?}");
        for letter in ["o", "k"] {
            app.settle(vec![typed(letter)]);
        }
        assert_eq!(typing(&app), "ok", "{tool:?}");
        app.shortcut(Action::Undo);
        let own_undo = tool != Tool::Select;
        assert_eq!(typing(&app) != "ok", own_undo, "{tool:?}");
        app.shortcut(Action::Redo);
        assert_eq!(typing(&app), "ok", "{tool:?}");
        app.shortcut(Action::Escape);
        app.send_pdf(pdf_window::Message::Edit(EditMessage::SetTool(
            Tool::Select,
        )));
        finish(&mut app);
    }
    save(&mut app);
    assert!(notes_on_disk(&path).contains(&"Grade 90".to_owned()));
    assert_eq!(
        format!("{:?}", field_on_disk(&path, "name").value),
        "\"ok\""
    );
}
