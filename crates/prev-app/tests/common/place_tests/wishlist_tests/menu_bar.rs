use super::*;
use iced::widget::text_editor;
use prev::markdown::Message as M;
use prev::pdf::viewer::editing::EditMessage;
use prev_test_kit::reading::{finish, label_bounds, pdf_fixture_with, type_text_in_app};

fn hides(app: &App) -> bool {
    app.prev.menu_state().enabled_for("hide-sidebar")
}

fn sized(app: &mut App, width: f32) {
    app.frame(TITLE_BAR, Size::new(width, 700.), false);
}

fn press(app: &mut App, action: Action) {
    app.deliver(vec![Message::External(External::Menu(action))]);
    app.settle(vec![]);
}

#[test]
fn hide_sidebar_waits_for_a_pdf_sidebar_and_a_slideshow_offers_none() {
    let mut app = App::open_pdf("Sidebar.pdf", five_pages);
    let tabs = ["thumbnails", "contents", "notes", "bookmarks"];
    assert!(!hides(&app));
    for action in [
        Action::Thumbnails,
        Action::Contents,
        Action::NotesSidebar,
        Action::BookmarksSidebar,
    ] {
        press(&mut app, action);
        assert!(app.pdf().sidebar().is_some() && hides(&app), "{action:?}");
        press(&mut app, Action::HideSidebar);
        assert!(app.pdf().sidebar().is_none() && !hides(&app), "{action:?}");
    }
    press(&mut app, Action::Thumbnails);
    app.shortcut(Action::Slideshow);
    let state = app.prev.menu_state();
    assert!(app.pdf().in_slideshow() && !state.hide_sidebar);
    assert!(tabs.iter().all(|id| !state.enabled_for(id)));
    app.shortcut(Action::Slideshow);
    let state = app.prev.menu_state();
    assert!(state.hide_sidebar && tabs.iter().all(|id| state.enabled_for(id)));
}

#[test]
fn hide_sidebar_follows_the_markdown_contents_and_results() {
    for width in [1100., 560.] {
        let mut app = App::open("Outline.md", |p| {
            std::fs::write(p, "# Heading\n\nBody text.\n").unwrap()
        });
        sized(&mut app, width);
        if hides(&app) {
            press(&mut app, Action::HideSidebar);
        }
        assert!(!hides(&app), "{width}");
        app.send_markdown(M::Outline);
        assert!(hides(&app), "{width}");
        app.send_markdown(M::ToggleEdit);
        app.settle(vec![]);
        let state = app.prev.menu_state();
        assert!(!state.hide_sidebar && !state.contents, "{width}");
        app.send_markdown(M::ToggleEdit);
        app.settle(vec![]);
        assert!(app.prev.menu_state().contents, "{width}");
        if !hides(&app) {
            app.send_markdown(M::Outline);
        }
        press(&mut app, Action::HideSidebar);
        assert!(!hides(&app), "{width}");
        press(&mut app, Action::ShowAllResults);
        assert!(hides(&app), "{width}");
        press(&mut app, Action::HideSidebar);
        assert!(!hides(&app), "{width}");
    }
}

fn filmstrip_hides(name: &str, write: impl Fn(&Path)) {
    for width in [1100., 560.] {
        let mut app = App::open(name, &write);
        let doc = app.doc();
        sized(&mut app, width);
        assert!(!hides(&app), "{name} {width}: one picture");
        let next = app._dir.path().join(format!("Next {name}"));
        write(&next);
        let more = app
            .prev
            .images_mut(doc)
            .unwrap()
            .add_images(vec![next])
            .map(move |message| Message::Image(doc, message));
        app.absorb(more);
        app.settle(vec![]);
        let shown = |app: &mut App| app.prev.images_mut(doc).unwrap().filmstrip_shown();
        if !shown(&mut app) {
            assert!(!hides(&app), "{name} {width}");
            app.send_image(image_window::Message::ToggleSidebar);
            app.settle(vec![]);
        }
        assert!(shown(&mut app) && hides(&app), "{name} {width}");
        press(&mut app, Action::HideSidebar);
        assert!(!shown(&mut app) && !hides(&app), "{name} {width}");
        assert!(app.prev.menu_state().thumbnails, "{name} {width}");
    }
}

#[test]
fn hide_sidebar_closes_the_filmstrip_wide_and_narrow() {
    filmstrip_hides("Photo.png", |path| {
        ImageFixture::rgba(path, 320, 240, [220, 140, 110, 255]);
    });
    filmstrip_hides("Drawing.svg", |path| {
        std::fs::write(
            path,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"/>"#,
        )
        .unwrap();
    });
}

fn page(ext: &str) -> App {
    App::open(&format!("Page.{ext}"), |path| match ext {
        "pdf" => five_pages(path),
        "png" => {
            ImageFixture::rgba(path, 32, 24, [220, 140, 110, 255]);
        }
        "svg" => std::fs::write(
            path,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"/>"#,
        )
        .unwrap(),
        _ => std::fs::write(path, "# Heading\n").unwrap(),
    })
}

fn full_screen_title(prev: &mut Prev, id: iced::window::Id) {
    let title = |prev: &Prev| prev.menu_state().full_screen_title();
    let both = |prev: &mut Prev| {
        for on in [true, false] {
            prev.windows.get_mut(&id).unwrap().show_fullscreen(on);
            let name = if on {
                "Exit Full Screen"
            } else {
                "Enter Full Screen"
            };
            assert_eq!(title(prev), name);
        }
    };
    both(prev);
    let _ = prev.update(Message::Perform(id, Action::Settings));
    assert!(prev.menu_state().settings_open);
    both(prev);
    prev.windows.get_mut(&id).unwrap().share_customizer_open = true;
    assert!(prev.menu_state().dialog_open);
    both(prev);
}

#[test]
fn full_screen_names_its_way_out_in_every_reader() {
    let mut start = crate::app::tests::bare(false);
    let _ = start.update(Message::External(External::Menu(Action::Settings)));
    let id = *start.windows.keys().next().unwrap();
    let _ = start.update(Message::CloseSettings(id));
    assert!(!start.menu_state().hide_sidebar);
    full_screen_title(&mut start, id);
    for ext in prev_test_kit::EVERY_READER {
        let mut app = page(ext);
        full_screen_title(&mut app.prev, app.id);
    }
}

fn tabs(prev: &Prev, id: iced::window::Id) -> Vec<DocId> {
    prev.windows[&id].tabs.iter().map(|tab| tab.id).collect()
}

fn closes(task: iced::Task<Message>) -> bool {
    use iced::futures::{FutureExt, StreamExt};
    let mut stream = iced_runtime::task::into_stream(task).unwrap();
    while let Some(Some(action)) = stream.next().now_or_never() {
        if let iced_runtime::Action::Window(iced_runtime::window::Action::Close(_)) = action {
            return true;
        }
    }
    false
}

fn settings_closes_first(prev: &mut Prev, id: iced::window::Id, name: &str) {
    let before = tabs(prev, id);
    for action in [Action::CloseWindow, Action::Settings] {
        let _ = prev.update(Message::External(External::Menu(Action::Settings)));
        assert!(prev.windows[&id].settings_open, "{name} {action:?}");
        let _ = prev.update(Message::External(External::Menu(action)));
        assert!(!prev.windows[&id].settings_open, "{name} {action:?}");
        assert_eq!(tabs(prev, id), before, "{name} {action:?}");
        assert!(prev.closing.is_empty(), "{name} {action:?}");
    }
    let front = prev.doc(id);
    let task = prev.update(Message::External(External::Menu(Action::CloseWindow)));
    let waiting = prev.closing.contains_key(&front);
    let gone = tabs(prev, id) != before;
    assert!(waiting || gone || closes(task), "{name}");
}

#[test]
fn close_and_settings_keys_put_settings_away_before_the_page() {
    let mut start = crate::app::tests::bare(false);
    let _ = start.update(Message::External(External::Menu(Action::Settings)));
    let id = *start.windows.keys().next().unwrap();
    let _ = start.update(Message::CloseSettings(id));
    settings_closes_first(&mut start, id, "Start");
    for ext in prev_test_kit::EVERY_READER {
        let mut app = page(ext);
        settings_closes_first(&mut app.prev, app.id, ext);
    }
    let mut app = prev_test_kit::reading::named_fixture(1120., "Key.pdf");
    app.shortcut(Action::ToggleSplitView);
    let ticket = app.window().choosing().unwrap().ticket;
    let path = app._dir.path().join("Response.pdf");
    five_pages(&path);
    let files = paired::Choice::Files(Ok(vec![path]));
    app.send(Message::Choose(ticket, files));
    prev_test_kit::reading::wait_for(&mut app, |app| app.window().pair().is_some());
    settings_closes_first(&mut app.prev, app.id, "Split View");
}

fn mark(app: &mut App, edit: EditMessage) {
    let doc = app.doc();
    let edit = pdf_window::Message::Edit(edit);
    let message = match app.prev.images_mut(doc) {
        Some(images) => {
            let at = images.agent_markup().unwrap().0;
            Message::Image(doc, image_window::Message::Markup(at, edit))
        }
        None => Message::Pdf(doc, edit),
    };
    app.send(message);
    finish(app);
}

fn marking(app: &mut App) -> Option<&prev::pdf::viewer::PdfViewer> {
    let doc = app.doc();
    if app.prev.pdf_mut(doc).is_some() {
        return Some(app.viewer());
    }
    app.prev.images_mut(doc)?.agent_markup()?.1
}

fn start_typing(app: &mut App, note: bool) {
    let point = Point::new(60., 60.);
    mark(
        app,
        EditMessage::CreateContextText {
            page: 0,
            point,
            note,
        },
    );
    assert!(marking(app).unwrap().edit.text.is_some());
}

fn command(key: &str) -> Event {
    let mut event = typed(key);
    if let Event::Keyboard(keyboard::Event::KeyPressed {
        modifiers, text, ..
    }) = &mut event
    {
        *modifiers = Modifiers::COMMAND;
        *text = None;
    }
    event
}

fn italic_in_a_text_box(app: &mut App, name: &str) {
    let formatting = |app: &App| app.prev.menu_state().formatting;
    assert!(!formatting(app), "{name}");
    start_typing(app, false);
    assert!(formatting(app), "{name}");
    type_text_in_app(app, "abc");
    mark(app, EditMessage::TextAction(text_editor::Action::SelectAll));
    app.settle(vec![command("b")]);
    app.settle(vec![command("i")]);
    let runs = &marking(app).unwrap().edit.text.as_ref().unwrap().runs;
    assert!(
        matches!(runs.as_slice(), [run] if run.text == "abc" && run.bold && run.italic),
        "{name}: {runs:?}"
    );
    assert!(label_bounds(app, "Folder").is_none(), "{name}");
    mark(app, EditMessage::CommitText);
    assert!(!formatting(app), "{name}");
    app.shortcut(Action::Inspector);
    finish(app);
    assert!(label_bounds(app, "Folder").is_some(), "{name}");
}

fn marked_picture(index: usize) -> App {
    let mut app = prev_test_kit::formats::photo_fixture(false);
    app.send_image(image_window::Message::Select(index));
    finish(&mut app);
    app.send_image(image_window::Message::ToggleMarkup);
    finish(&mut app);
    assert!(marking(&mut app).is_some());
    app
}

#[test]
fn command_i_belongs_to_a_text_box_while_it_is_typed_in() {
    let mut pdf = pdf_fixture_with(1120., "Form.pdf", |path| {
        std::fs::write(path, pdf_fixtures::form_fixture()).unwrap();
    });
    start_typing(&mut pdf, true);
    assert!(!pdf.prev.menu_state().formatting, "note");
    mark(&mut pdf, EditMessage::CommitText);
    press_key(&mut pdf, Named::Tab);
    finish(&mut pdf);
    assert!(pdf.viewer().edit.field.is_some());
    assert!(!pdf.prev.menu_state().formatting, "form field");
    mark(&mut pdf, EditMessage::CommitField);
    italic_in_a_text_box(&mut pdf, "PDF");
    italic_in_a_text_box(&mut marked_picture(1), "Photo");
    italic_in_a_text_box(&mut marked_picture(4), "SVG");
}
