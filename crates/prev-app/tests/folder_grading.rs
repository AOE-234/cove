#![allow(clippy::disallowed_methods, reason = "Disposable student work only")]
use iced::{
    keyboard::{Key, Modifiers, key::Named},
    widget::text_editor,
    window,
};
use prev_app::{
    app::{Content, Message},
    markdown::Message as Md,
    pdf::{viewer::editing::EditMessage, window::Message as Pdf},
    ui::{
        Outside,
        reading::folder::{Action, Folder},
    },
};
use prev_test_kit::{reading, save::*};
use std::{fs, path::Path, time::Duration};

// Cargo’s single-process harness shares one isolated Application Support folder.
static OPTIONS: std::sync::Mutex<()> = std::sync::Mutex::new(());

const LIMIT: Duration = Duration::from_secs(15);

fn folder(d: &Driver, w: window::Id) -> &Folder {
    let Content::Document(document) = &d.prev.windows[&w].active_tab().content else {
        panic!()
    };
    document.folder().unwrap()
}

fn wait_at(d: &mut Driver, w: window::Id, path: &Path) {
    assert!(
        d.run_until(LIMIT, |d| {
            let f = folder(d, w);
            f.files.get(f.current).is_some_and(|p| p == path)
        }),
        "never reached {}",
        path.display()
    );
    assert_eq!(d.prev.windows.len(), 1);
    assert_eq!(d.tabs(w).len(), 1);
}

fn choose(d: &mut Driver, w: window::Id, action: Action) {
    let doc = d.prev.doc(w);
    let pick = Outside::new(action);
    if d.pdf(w).is_some() {
        d.send_pdf(doc, Pdf::Side(pick))
    } else if d.images(w).is_some() {
        d.send_image(doc, prev_app::image::window::Message::Side(pick))
    } else {
        d.send_markdown(doc, Md::Side(pick))
    }
}

#[test]
fn folder_step_flushes_a_live_grade_then_markdown_without_touching_the_neighbor() {
    let _guard = OPTIONS.lock().unwrap();
    let (dir, path) = form_in_folder();
    let next = dir.path().join("work.md");
    fs::write(&next, "# Work").unwrap();
    let (mut d, w) = Driver::new().with_file(&path);
    wait_at(&mut d, w, &path);
    choose(&mut d, w, Action::Track);
    click_field(&mut d, w, "name");
    let release = d.block_pdf_worker(w, LIMIT);
    d.send_edit(d.prev.doc(w), EditMessage::FieldInput("Grade 94".into()));
    choose(&mut d, w, Action::Go(next.clone()));
    assert_eq!(d.pdf(w).unwrap().path(), path);
    assert_eq!(field_on_disk(&path, "name").value, "");
    release();
    wait_at(&mut d, w, &next);
    assert_eq!(field_on_disk(&path, "name").value, "Grade 94");
    assert!(folder(&d, w).prefs.graded.contains(&path));
    choose(&mut d, w, Action::Track);
    assert_eq!(fs::read(&next).unwrap(), b"# Work");
    let saved = fs::read(&path).unwrap();
    let doc = d.prev.doc(w);
    assert!(d.run_until(LIMIT, |d| {
        let Content::Document(file) = &d.prev.windows[&w].active_tab().content else {
            return false;
        };
        file.markdown.as_ref().is_some_and(|m| m.has_content())
    }));
    d.send_markdown(doc, Md::ToggleEdit);
    d.send_markdown(
        doc,
        Md::EditAction(text_editor::Action::Edit(text_editor::Edit::Insert('!'))),
    );
    choose(&mut d, w, Action::Go(path.clone()));
    wait_at(&mut d, w, &path);
    assert_eq!(fs::read_to_string(next).unwrap(), "!# Work");
    assert_eq!(fs::read(path).unwrap(), saved);
}

#[test]
fn folder_step_waits_for_photo_rotation_before_opening_svg() {
    let _guard = OPTIONS.lock().unwrap();
    let (dir, path) = png_in_folder(120, 80);
    let next = dir.path().join("vector.svg");
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="30"><rect width="20" height="10"/></svg>"#;
    fs::write(&next, svg).unwrap();
    let (mut d, w) = Driver::new().with_file(&path);
    wait_at(&mut d, w, &path);
    d.edit_image(d.prev.doc(w), prev_app::image::window::Edit::RotateRight);
    choose(&mut d, w, Action::Go(next.clone()));
    wait_at(&mut d, w, &next);
    assert_eq!(image_size(&path), (80, 120));
    assert_eq!(fs::read(next).unwrap(), svg);
}

#[test]
fn failed_grade_save_keeps_the_editor_and_both_disk_files() {
    let (dir, path) = form_in_folder();
    let next = dir.path().join("next.md");
    fs::write(&next, "Leave alone").unwrap();
    let (mut d, w) = Driver::new().with_file(&path);
    wait_at(&mut d, w, &path);
    let doc = d.prev.doc(w);
    click_field(&mut d, w, "name");
    d.send_edit(doc, EditMessage::FieldInput("Keep me".into()));
    let other = form_pdf();
    replace_on_disk(&path, &other);
    choose(&mut d, w, Action::Go(next.clone()));
    assert!(d.run_until(LIMIT, |d| d.prev.open_batches.is_empty()
        && d.pdf(w).is_some_and(|p| p.save_failed())));
    assert_eq!(d.prev.doc(w), doc);
    assert_eq!(fs::read(path).unwrap(), other);
    assert_eq!(fs::read(next).unwrap(), b"Leave alone");
}

#[test]
fn open_directory_in_finder_order_skip_marked_but_still_pick_them() {
    let _guard = OPTIONS.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let paths = [
        "Work 1.pdf",
        "Work 2.md",
        "Work 10.pdf",
        "Work 11.HEIC",
        "Work 12.jpg",
        "Work 13.png",
        "Work 14.svg",
    ]
    .map(|n| root.join(n));
    use prev_test_kit::ImageFixture;
    fs::write(&paths[1], "# Assignment").unwrap();
    fs::write(&paths[3], include_bytes!("common/corpus_tests/coral.heic")).unwrap();
    ImageFixture::rgb(&paths[4], 120, 80, [73, 110, 180]);
    ImageFixture::rgba(&paths[5], 120, 80, [189, 90, 53, 255]);
    fs::write(&paths[6], ImageFixture::svg(false)).unwrap();
    fs::write(&paths[0], form_pdf()).unwrap();
    fs::write(&paths[2], form_pdf()).unwrap();
    fs::write(root.join(".hidden.pdf"), form_pdf()).unwrap();
    fs::write(root.join("instructions.bin"), b"no").unwrap();
    let mut d = Driver::new();
    let task = d.prev.open_paths(vec![root.clone()]);
    d.add(task);
    assert!(d.run_until(LIMIT, |d| !d.prev.windows.is_empty()));
    let w = *d.prev.windows.keys().next().unwrap();
    wait_at(&mut d, w, &paths[0]);
    assert!(d.run_until(LIMIT, |d| d.pdf(w).is_some_and(|p| p.viewer().is_some())));
    assert_eq!(&*folder(&d, w).files, paths.as_slice());
    if !folder(&d, w).prefs.track {
        choose(&mut d, w, Action::Track);
    }
    choose(&mut d, w, Action::Tick(paths[1].clone()));
    if !folder(&d, w).prefs.skip {
        choose(&mut d, w, Action::Skip);
    }
    choose(&mut d, w, Action::Panel);
    d.send(Message::Key(
        w,
        Key::Named(Named::ArrowRight),
        Modifiers::empty(),
    ));
    wait_at(&mut d, w, &paths[2]);
    assert!(folder(&d, w).panel);
    assert_eq!(&*folder(&d, w).files, paths.as_slice());
    choose(&mut d, w, Action::Go(paths[1].clone()));
    wait_at(&mut d, w, &paths[1]);
    assert!(folder(&d, w).panel);
    d.send(Message::Key(
        w,
        Key::Named(Named::Escape),
        Modifiers::empty(),
    ));
    assert!(!folder(&d, w).panel);
    // Option arrows work without the panel, including across the existing
    // photo filmstrip and into the SVG reader.
    for path in &paths[2..] {
        d.send(Message::Key(
            w,
            Key::Named(Named::ArrowRight),
            Modifiers::ALT,
        ));
        wait_at(&mut d, w, path);
        assert!(d.run_until(LIMIT, |d| {
            d.pdf(w).is_some_and(|pdf| pdf.viewer().is_some())
                || d.images(w)
                    .is_some_and(|i| i.current_path() == path && i.is_current_ready())
        }));
    }
    let (mut again, w) = Driver::new().with_file(&paths[0]);
    wait_at(&mut again, w, &paths[0]);
    assert!(folder(&again, w).prefs.graded.contains(&paths[1]));
    assert_eq!(fs::read_dir(root).unwrap().count(), 9);
    choose(&mut again, w, Action::Track);
}

#[test]
fn folder_controls_open_from_the_filename_and_bar() {
    let _guard = OPTIONS.lock().unwrap();
    reading::load_toolbar_picture_fonts();
    let mut app = reading::pdf_fixture_with(900., "First.pdf", |p| {
        fs::write(p, form_pdf()).unwrap();
        fs::write(p.with_file_name("Second.md"), "# Next").unwrap();
    });
    reading::toolbar_click_label(&mut app, "File 1 of 2");
    assert!(reading::label_bounds(&mut app, "Previews").is_some());
    reading::toolbar_click_label(&mut app, "List");
    assert!(reading::label_bounds(&mut app, "Second.md").is_some());
    app.send_pdf(Pdf::ToggleNamePopover);
    assert!(reading::label_bounds(&mut app, "Track Graded").is_none());
    reading::toolbar_click_label(&mut app, "Folder options");
    for name in ["Track Graded", "Show Folder Sidebar", "Show Bottom Bar"] {
        assert!(reading::label_bounds(&mut app, name).is_some(), "{name}");
    }
    reading::toolbar_click_label(&mut app, "Track Graded");
    assert!(reading::label_bounds(&mut app, "Skip graded files").is_some());
    reading::toolbar_click_label(&mut app, "Track Graded");
    reading::toolbar_click_label(&mut app, "Show Bottom Bar");
    assert!(reading::label_bounds(&mut app, "File 1 of 2").is_none());
    reading::toolbar_click_label(&mut app, "Show Bottom Bar");
    app.send_pdf(Pdf::CloseNamePopover);
    reading::toolbar_click_label(&mut app, "File 1 of 2");
    reading::toolbar_click_label(&mut app, "Previews");
    reading::toolbar_click_label(&mut app, "Second");
    reading::finish(&mut app);
    assert!(reading::label_bounds(&mut app, "File 2 of 2").is_some());
    assert!(reading::label_bounds(&mut app, "List").is_some());
}

#[test]
fn folder_wheel_moves_previews_and_dragging_never_activates_the_file() {
    let _guard = OPTIONS.lock().unwrap();
    use iced::{Event, Point, mouse};
    let mut app = reading::pdf_fixture_with(720., "First.pdf", |p| {
        fs::write(p, form_pdf()).unwrap();
        for i in 1..=12 {
            fs::write(p.with_file_name(format!("Lab {i}.md")), "# Work").unwrap();
        }
    });
    let first = app.doc();
    reading::toolbar_click_label(&mut app, "File 1 of 13");
    let start = reading::label_bounds(&mut app, "Lab 2").unwrap();
    app.pointer = mouse::Cursor::Available(start.center());
    app.mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x: 0., y: -112. },
    });
    let moved = reading::label_bounds(&mut app, "Lab 2").unwrap();
    assert!((start.x - moved.x - 112.).abs() < 1.);
    let drag = |app: &mut prev_test_kit::place::App, at: Point| {
        reading::move_pointer(app, at);
        app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        let position = Point::new(at.x + 12., at.y);
        app.pointer = mouse::Cursor::Available(position);
        let messages = app.pass(&[Event::Mouse(mouse::Event::CursorMoved { position })]);
        assert!(
            messages.iter().any(|m| {
                let Message::Pdf(_, Pdf::Side(s)) = m else {
                    return false;
                };
                matches!(s.take::<Action>(), Some(Action::Drag(p)) if p.ends_with("Lab 2.md"))
            }),
            "{messages:?}"
        );
        app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        reading::finish(app);
        assert_eq!(app.doc(), first);
    };
    drag(&mut app, moved.center());
    reading::toolbar_click_label(&mut app, "List");
    let item = reading::label_bounds(&mut app, "Lab 2.md").unwrap();
    drag(&mut app, item.center());
    app.send_pdf(Pdf::ToggleNamePopover);
    let item = reading::label_bounds(&mut app, "Lab 2.md").unwrap();
    drag(&mut app, item.center());
    reading::toolbar_click_label(&mut app, "Folder options");
    reading::toolbar_click_label(&mut app, "Show Folder Sidebar");
    app.send_pdf(Pdf::CloseNamePopover);
    let left = reading::laid_out_labels(&mut app)
        .into_iter()
        .find(|(s, r)| s == "Lab 2.md" && r.x < 196.)
        .unwrap()
        .1;
    drag(&mut app, left.center());
    reading::toolbar_click(&mut app, left.center());
    reading::finish(&mut app);
    app.send_markdown(Md::Side(Outside::new(Action::Sidebar)));
    assert!(reading::label_bounds(&mut app, "File 3 of 13").is_some());
    assert!(reading::label_bounds(&mut app, "Previews").is_some());
}

#[test]
fn unexported_photo_markup_stays_in_the_reader() {
    let (dir, path) = png_in_folder(320, 240);
    let other = dir.path().join("second.md");
    fs::write(&other, "# Work").unwrap();
    let (mut d, w) = Driver::new().with_file(&path);
    wait_at(&mut d, w, &path);
    d.open_photo_markup(w, Some("Grade 91"), LIMIT);
    choose(&mut d, w, Action::Go(other));
    assert!(d.run_until(LIMIT, |d| d.prev.open_batches.is_empty()));
    assert!(d.images(w).unwrap().has_unexported_markup());
    assert!(d.prev.windows[&w].active_tab().notice.is_some());
}

#[test]
fn selecting_another_tab_during_a_grade_save_cancels_the_pending_step() {
    use prev_app::app::tab_open::OpenFrom;
    let _guard = OPTIONS.lock().unwrap();
    let (dir, path) = form_in_folder();
    let next = dir.path().join("next.md");
    fs::write(&next, "# Next").unwrap();
    let (_away, other) = form_in_folder();
    let (mut d, w) = Driver::new().with_file(&path);
    wait_at(&mut d, w, &path);
    let source = d.prev.doc(w);
    let open = d.prev.open_from(vec![other.clone()], OpenFrom::NewTab(w));
    d.add(open);
    assert!(d.run_until(LIMIT, |d| {
        d.pdf(w)
            .is_some_and(|p| p.path() == other && p.viewer().is_some())
    }));
    let away = d.prev.doc(w);
    let select = d.prev.select(w, source);
    d.add(select);
    click_field(&mut d, w, "name");
    let release = d.block_pdf_worker(w, LIMIT);
    d.send_edit(source, EditMessage::FieldInput("A-".into()));
    choose(&mut d, w, Action::Go(next.clone()));
    let select = d.prev.select(w, away);
    d.add(select);
    release();
    assert!(d.run_until(LIMIT, |d| d.prev.open_batches.is_empty()
        && d.prev.save_state(source) == prev_app::saving::SaveState::Saved));
    assert_eq!(d.tabs(w), [source, away]);
    assert_eq!(d.prev.doc(w), away);
    assert_eq!(field_on_disk(&path, "name").value, "A-");
    assert_eq!(field_on_disk(&other, "name").value, "");
    assert_eq!(fs::read(next).unwrap(), b"# Next");
}
