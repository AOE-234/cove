//! Package B widget workflows and Retina renders from the actual app view.

use super::*;
use pdf_window::{Bar, ContextTarget, Message as Pdf, Sidebar};
use prev::pdf::viewer::editing::EditMessage;
use prev_pdf::engine::Engine;

fn send(app: &mut App, message: Pdf) {
    app.deliver(vec![Message::Pdf(app.doc(), message)]);
    app.settle(vec![]);
}

fn click(app: &mut App, label: &str) {
    for message in click_label(app, label) {
        send(app, message);
    }
}

#[test]
fn cove_05_pkg_b_page_tools_hovers_across_the_gap_and_pins_until_escape() {
    let mut app = fixture(1024.);
    send(&mut app, Pdf::Overflow(Some(Bar::Main)));
    let anchor = label_bounds(&mut app, "Page tools").unwrap();
    move_pointer(&mut app, anchor.center());
    let insert = label_bounds(&mut app, "Insert Blank Page").unwrap();
    move_pointer(
        &mut app,
        iced::Point::new((anchor.x + insert.x + insert.width) / 2., anchor.center_y()),
    );
    assert!(label_bounds(&mut app, "Insert Blank Page").is_some());
    move_pointer(&mut app, insert.center());
    assert!(label_bounds(&mut app, "Insert Blank Page").is_some());

    move_pointer(&mut app, iced::Point::new(80., 640.));
    assert!(label_bounds(&mut app, "Insert Blank Page").is_none());
    let page_tools = label_bounds(&mut app, "Page tools").unwrap().center();
    move_pointer(&mut app, page_tools);
    assert!(label_bounds(&mut app, "Insert Blank Page").is_some());
    let undo = label_bounds(&mut app, "Undo").unwrap().center();
    move_pointer(&mut app, undo);
    assert!(label_bounds(&mut app, "Insert Blank Page").is_none());

    click(&mut app, "Page tools");
    assert!(label_bounds(&mut app, "Insert Blank Page").is_some());
    move_pointer(&mut app, iced::Point::new(80., 640.));
    assert!(label_bounds(&mut app, "Insert Blank Page").is_some());
    for expected in [13, 14] {
        click(&mut app, "Insert Blank Page");
        finish(&mut app);
        assert_eq!(app.pdf().viewer().unwrap().page_count(), expected);
        assert!(label_bounds(&mut app, "Insert Blank Page").is_some());
    }
    app.shortcut(Action::Escape);
    assert!(label_bounds(&mut app, "Page tools").is_none());
}

#[test]
fn cove_05_pkg_b_pinned_page_tools_uses_the_hand_picked_selection() {
    let mut app = fixture(1024.);
    send(&mut app, Pdf::ShowSidebar(Some(Sidebar::Thumbnails)));
    send(&mut app, Pdf::ThumbnailPressed(2));
    send(&mut app, Pdf::ThumbnailsReleased);
    app.deliver(vec![Message::Modifiers(app.id, Modifiers::SHIFT)]);
    send(&mut app, Pdf::ThumbnailPressed(3));
    send(&mut app, Pdf::ThumbnailsReleased);
    app.deliver(vec![Message::Modifiers(app.id, Modifiers::empty())]);
    finish(&mut app);
    assert_eq!(app.pdf().viewer().unwrap().target_pages(), [2, 3]);
    send(&mut app, Pdf::Overflow(Some(Bar::Main)));
    send(&mut app, Pdf::PinPageTools);
    assert!(label_bounds(&mut app, "Delete 2 Pages").is_some());
    click(&mut app, "Delete 2 Pages");
    finish(&mut app);
    assert_eq!(app.pdf().viewer().unwrap().page_count(), 10);
    assert!(label_bounds(&mut app, "Page tools").is_some());
    send(&mut app, Pdf::PinPageTools);
    assert!(label_bounds(&mut app, "Insert Blank Page").is_none());
}

#[test]
fn cove_05_pkg_b_page_rotation_commits_the_open_note_before_remapping() {
    let mut app = cove_05_pkg_a::notes();
    send(&mut app, Pdf::EditSidebarNote(0, "note-a".into()));
    finish(&mut app);
    send(
        &mut app,
        Pdf::Edit(EditMessage::NoteTitle("Keep this grade".into())),
    );
    send(
        &mut app,
        Pdf::PageAction(pdf_window::PageAction::RotateRight),
    );
    finish(&mut app);
    let viewer = app.pdf().viewer().unwrap();
    assert!(viewer.edit.text.is_none());
    let size = viewer.info.page_sizes[0];
    assert_eq!((size.width, size.height), (792., 612.));
    let annotations = iced::futures::executor::block_on(viewer.handle.all_annotations())
        .unwrap()
        .unwrap();
    let note = annotations
        .iter()
        .flat_map(|(_, notes)| notes)
        .find(|note| note.id == "note-a")
        .unwrap();
    assert_eq!(note.subject.as_deref(), Some("Keep this grade"));
}

#[test]
fn cove_05_pkg_b_thumbnail_secondary_press_is_routed_to_the_row() {
    let mut app = fixture(940.);
    send(&mut app, Pdf::ShowSidebar(Some(Sidebar::Thumbnails)));
    finish(&mut app);
    let second = label_bounds(&mut app, "2").unwrap();
    for button in [mouse::Button::Right, mouse::Button::Left] {
        if button == mouse::Button::Left {
            app.deliver(vec![Message::Modifiers(app.id, Modifiers::CTRL)]);
        }
        app.pointer = mouse::Cursor::Available(second.center());
        let out = app.pass(&[Event::Mouse(mouse::Event::ButtonPressed(button))]);
        assert!(
            matches!(
                out.as_slice(),
                [Message::Pdf(
                    _,
                    Pdf::SidebarContext(ContextTarget::Thumbnail(1))
                )]
            ),
            "{out:?}"
        );
    }
}

fn title_note(app: &mut App) {
    send(app, Pdf::EditSidebarNote(0, "note-a".to_owned()));
    finish(app);
    send(
        app,
        Pdf::Edit(EditMessage::NoteTitle(
            "Tidal chart question: check part (b)".into(),
        )),
    );
    send(app, Pdf::Edit(EditMessage::CommitText));
    finish(app);
}

#[test]
fn cove_05_pkg_b_titled_note_can_be_deleted_in_place_and_undone() {
    let mut app = cove_05_pkg_a::notes();
    title_note(&mut app);
    assert!(label_bounds(&mut app, "Tidal chart question: check part (b)").is_some());
    assert!(label_bounds(&mut app, "Clear All…").is_some());
    let view = app.pdf().viewer().unwrap().view;
    send(&mut app, Pdf::DeleteNote(0, "note-a".into()));
    finish(&mut app);
    assert_eq!(app.pdf().viewer().unwrap().view, view);
    assert!(label_bounds(&mut app, "Tidal chart question: check part (b)").is_none());
    app.shortcut(Action::Undo);
    finish(&mut app);
    assert!(label_bounds(&mut app, "Tidal chart question: check part (b)").is_some());
    assert_eq!(app.pdf().viewer().unwrap().view, view);
}

fn add_folder(app: &mut App, name: &str) {
    send(app, Pdf::NewNoteFolder);
    send(app, Pdf::NoteFolderName(name.to_owned()));
    send(app, Pdf::SaveNoteFolderName);
}

#[test]
fn cove_05_pkg_b_note_folder_can_receive_a_real_widget_drag_without_editing_pdf() {
    let mut app = cove_05_pkg_a::notes();
    let path = app.pdf().path().to_owned();
    let before = std::fs::read(&path).unwrap();
    add_folder(&mut app, "Needs a second look");
    let folder = label_bounds(&mut app, "Needs a second look")
        .unwrap()
        .center();
    let link = label_bounds(&mut app, "Page 1").unwrap();
    let note = iced::Point::new(link.center_x(), link.y - 14.);
    move_pointer(&mut app, note);
    let out = app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    assert!(
        out.iter().any(
            |m| matches!(m, Message::Pdf(_, Pdf::NoteCardPressed(0, id, _)) if id == "note-a")
        ),
        "{out:?}"
    );
    move_pointer(&mut app, folder);
    app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    app.deliver(vec![Message::MouseReleased(app.id)]);
    app.settle(vec![]);
    let store = prev_store::note_folders::NoteFolderStore::load_from(
        &prev_store::note_folders::default_path().unwrap(),
    )
    .unwrap();
    let folders = store.get(&path);
    assert_eq!(folders[0].notes, ["note-a"]);
    send(&mut app, Pdf::ToggleNoteFolder(folders[0].id));
    assert!(label_bounds(&mut app, "Page 1").is_none());
    assert!(label_bounds(&mut app, "Page 3").is_some());
    send(&mut app, Pdf::DeleteNoteFolder(folders[0].id));
    assert!(label_bounds(&mut app, "Page 1").is_some());
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert_eq!(
        prev_pdf::mupdf_engine::MupdfEngine
            .open(&path)
            .unwrap()
            .annotations(0)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn cove_05_pkg_b_share_apps_settings_reject_duplicates_and_preserve_preferences() {
    let mut app = fixture(1024.);
    let settings_file = app._dir.path().join("settings.toml");
    app.prev.settings_path = Some(settings_file.clone());
    let browser = PathBuf::from("/System/Applications/Preview.app");
    app.deliver(vec![Message::ShareAppsChosen(vec![
        browser.clone(),
        browser.clone(),
        app.pdf().path().to_owned(),
    ])]);
    let chosen = browser.canonicalize().unwrap();
    assert_eq!(
        app.prev.settings.share_apps.as_slice(),
        std::slice::from_ref(&chosen)
    );
    assert_eq!(
        prev_store::settings::Settings::load_from(&settings_file)
            .unwrap()
            .share_apps
            .as_slice(),
        std::slice::from_ref(&chosen)
    );
    app.deliver(vec![Message::RemoveShareApp(chosen)]);
    assert!(
        prev_store::settings::Settings::load_from(&settings_file)
            .unwrap()
            .share_apps
            .is_empty()
    );
}

#[test]
fn cove_05_pkg_b_page_input_draws_crisp_pill_without_shifting_text() {
    let mut app = fixture(900.);
    app.pointer = mouse::Cursor::Unavailable;
    app.mouse(mouse::Event::CursorLeft);
    let page = label_bounds(&mut app, "Page").unwrap();
    let suffix = label_bounds(&mut app, "of 12").unwrap();
    let name = label_bounds(&mut app, "Coastal survey.pdf").unwrap();
    let rest_light = reading_image(&mut app, false);
    let rest_dark = reading_image(&mut app, true);

    send(&mut app, Pdf::PageInputFocused);
    finish(&mut app);

    // Zero horizontal or vertical shift on surrounding labels.
    assert_eq!(label_bounds(&mut app, "Page"), Some(page));
    assert_eq!(label_bounds(&mut app, "of 12"), Some(suffix));
    assert_eq!(label_bounds(&mut app, "Coastal survey.pdf"), Some(name));

    // Distinct pill pixels around the page number while keeping the outer title box calm.
    let pill_x = ((page.x + page.width + suffix.x) / 2. * 2.).round() as u32;
    let pill_y = ((page.y + page.height / 2.) * 2.).round() as u32;
    let outer_x = (name.x * 2.).round() as u32 - 4;
    let outer_y = (name.center_y() * 2.).round() as u32;

    for (dark, rest) in [(false, rest_light), (true, rest_dark)] {
        let focused = reading_image(&mut app, dark);
        let mut changed_in_pill = false;
        for dx in -4..=4 {
            for dy in -4..=4 {
                let x = (pill_x as i32 + dx).max(0) as u32;
                let y = (pill_y as i32 + dy).max(0) as u32;
                if focused.get_pixel(x, y) != rest.get_pixel(x, y) {
                    changed_in_pill = true;
                }
            }
        }
        assert!(
            changed_in_pill,
            "expected focused pill pixels (dark={dark})"
        );
        assert_eq!(
            focused.get_pixel(outer_x, outer_y),
            rest.get_pixel(outer_x, outer_y),
            "outer unified box should stay calm while page pill is focused (dark={dark})"
        );
    }
}

#[test]
fn cove_05_pkg_b_note_title_editor_strips_newlines_and_caps_at_120_chars() {
    use iced::widget::text_editor::{Action, Edit};
    let mut app = cove_05_pkg_a::notes();
    send(&mut app, Pdf::EditSidebarNote(0, "note-a".into()));
    finish(&mut app);

    let pasted = format!("Line one\nLine two\r{}", "x".repeat(150));
    send(
        &mut app,
        Pdf::Edit(EditMessage::NoteTitleAction(Action::Edit(Edit::Paste(
            std::sync::Arc::new(pasted),
        )))),
    );
    let title = app
        .pdf()
        .viewer()
        .unwrap()
        .edit
        .text
        .as_ref()
        .unwrap()
        .title
        .clone();
    assert!(!title.contains('\n') && !title.contains('\r'));
    assert_eq!(title.chars().count(), 120);
    assert!(title.starts_with("Line oneLine two"));
}

#[test]
#[ignore = "writes the Package B Retina previews to COVE_05_PACKAGE_B_PREVIEWS"]
fn cove_05_pkg_b_retina_previews() {
    let output = PathBuf::from(std::env::var_os("COVE_05_PACKAGE_B_PREVIEWS").unwrap());
    std::fs::create_dir_all(&output).unwrap();
    load_toolbar_picture_fonts();
    ui::motion::set_reduced(true);
    let save = |app: &mut App, name: &str| {
        for dark in [false, true] {
            let theme = if dark { "dark" } else { "light" };
            reading_image(app, dark)
                .save(output.join(format!("{name}-{theme}.png")))
                .unwrap();
        }
    };

    let mut pages = fixture(1024.);
    send(&mut pages, Pdf::Overflow(Some(Bar::Main)));
    send(&mut pages, Pdf::PinPageTools);
    assert!(label_bounds(&mut pages, "Insert Blank Page").is_some());
    save(&mut pages, "page-tools-pinned");

    let mut notes = cove_05_pkg_a::notes();
    title_note(&mut notes);
    send(&mut notes, Pdf::EditSidebarNote(0, "note-a".into()));
    finish(&mut notes);
    assert_eq!(
        notes
            .pdf()
            .viewer()
            .unwrap()
            .edit
            .text
            .as_ref()
            .unwrap()
            .title,
        "Tidal chart question: check part (b)"
    );
    notes.pointer = mouse::Cursor::Unavailable;
    notes.mouse(mouse::Event::CursorLeft);
    send(&mut notes, Pdf::FocusNoteTitle);
    save(&mut notes, "note-title-and-delete");

    // Also capture Page X of Y focused with its crisp pill and selected digit.
    let mut page_focus = fixture(900.);
    page_focus.pointer = mouse::Cursor::Unavailable;
    page_focus.mouse(mouse::Event::CursorLeft);
    send(&mut page_focus, Pdf::PageInputFocused);
    finish(&mut page_focus);
    save(&mut page_focus, "page-input-focused");

    send(&mut notes, Pdf::Edit(EditMessage::CommitText));
    add_folder(&mut notes, "Reviewed");
    add_folder(&mut notes, "Check next lecture");
    let store = prev_store::note_folders::NoteFolderStore::load_from(
        &prev_store::note_folders::default_path().unwrap(),
    )
    .unwrap();
    let folders = store.get(notes.pdf().path());
    send(&mut notes, Pdf::ToggleNoteFolder(folders[0].id));
    send(
        &mut notes,
        Pdf::MoveNote(0, "note-a".into(), Some(folders[1].id)),
    );
    assert!(label_bounds(&mut notes, "Reviewed").is_some());
    assert!(label_bounds(&mut notes, "Page 3").is_some());
    save(&mut notes, "note-folders");

    let mut settings = fixture(1024.);
    let gmail = settings._dir.path().join("Gmail.app");
    std::fs::create_dir_all(gmail.join("Contents")).unwrap();
    std::fs::write(gmail.join("Contents/Info.plist"), r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict><key>CFBundleIdentifier</key><string>com.google.Chrome.app.gmail-test</string><key>CFBundlePackageType</key><string>APPL</string><key>CFBundleName</key><string>Gmail</string></dict></plist>"#).unwrap();
    settings.prev.settings.share_apps = vec![
        gmail,
        PathBuf::from("/Applications/ChatGPT.app"),
        PathBuf::from("/Applications/Google Chrome.app"),
        settings._dir.path().join("Removed.app"),
    ];
    settings.prev.focused = Some(settings.id);
    settings.deliver(vec![Message::External(crate::External::Share(
        prev::share_macos::Event::Customize,
    ))]);
    finish(&mut settings);
    assert!(label_bounds(&mut settings, "Share menu").is_some());
    assert!(label_bounds(&mut settings, "Add App…").is_some());
    save(&mut settings, "custom-share-settings");
}
