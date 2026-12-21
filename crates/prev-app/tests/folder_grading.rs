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
        reading::folder::{Action, Edge, Folder, Mode},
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
    if !folder(&d, w).prefs.checkmarks {
        choose(&mut d, w, Action::Checkmarks);
    }
    click_field(&mut d, w, "name");
    let release = d.block_pdf_worker(w, LIMIT);
    d.send_edit(d.prev.doc(w), EditMessage::FieldInput("Grade 94".into()));
    choose(&mut d, w, Action::Go(next.clone()));
    assert_eq!(d.pdf(w).unwrap().path(), path);
    assert_eq!(field_on_disk(&path, "name").value, "");
    release();
    wait_at(&mut d, w, &next);
    assert_eq!(field_on_disk(&path, "name").value, "Grade 94");
    assert!(!folder(&d, w).prefs.checked.contains(&path));
    choose(&mut d, w, Action::Checkmarks);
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
    if !folder(&d, w).prefs.checkmarks {
        choose(&mut d, w, Action::Checkmarks);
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
    assert!(folder(&again, w).prefs.checked.contains(&paths[1]));
    assert_eq!(fs::read_dir(root).unwrap().count(), 9);
    choose(&mut again, w, Action::Checkmarks);
}

#[test]
fn folder_controls_open_from_the_filename_and_bar() {
    let _guard = OPTIONS.lock().unwrap();
    reading::load_toolbar_picture_fonts();
    let mut app = reading::pdf_fixture_with(900., "First.pdf", |p| {
        fs::write(p, form_pdf()).unwrap();
        fs::write(p.with_file_name("Second.md"), "# Next").unwrap();
    });
    use prev_app::shortcuts::Action::{FolderCheckmarks, FolderSidebar, FolderSkip};
    use reading::{label_bounds as label, toolbar_click_label as click};
    // The shared settings may hold an earlier test's switches: start all off.
    let menu = |app: &mut prev_test_kit::place::App, action| {
        app.send(Message::External(prev_app::External::Menu(action)))
    };
    let on = |app: &prev_test_kit::place::App| {
        let p = &app_folder(app).prefs;
        [p.skip, p.checkmarks, p.sidebar]
    };
    for (i, action) in [FolderSkip, FolderCheckmarks, FolderSidebar]
        .into_iter()
        .enumerate()
    {
        if on(&app)[i] {
            menu(&mut app, action);
        }
    }
    assert_eq!(on(&app), [false; 3]);
    let count = label(&mut app, "File 1 of 2").unwrap();
    assert!((count.center_x() - 450.).abs() < 1.);
    assert!((count.center_y() - 675.).abs() < 2.);
    app.send_pdf(Pdf::ToggleNamePopover);
    for hidden in [
        "Second.md",
        "Folder Bar",
        "Position",
        "Folder Options",
        "Show Checkmarks",
        "Skip Checked Files",
        "0 of 2 checked",
    ] {
        assert!(label(&mut app, hidden).is_none(), "{hidden}");
    }
    click(&mut app, "1 of 2");
    // Every folder setting starts tucked under Folder Options.
    let file = label(&mut app, "Second.md").unwrap();
    assert!(label(&mut app, "Folder Options").is_some());
    for hidden in [
        "Folder Bar",
        "Position",
        "Show Folder Sidebar",
        "Show Checkmarks",
        "Skip Checked Files",
    ] {
        assert!(label(&mut app, hidden).is_none(), "{hidden}");
    }
    click(&mut app, "Folder Options");
    assert_eq!(
        label(&mut app, "Second.md"),
        Some(file),
        "opening Folder Options moved or shrank the file list"
    );
    for shown in [
        "Folder Bar",
        "Position",
        "Show Folder Sidebar",
        "Show Checkmarks",
    ] {
        assert!(label(&mut app, shown).is_some(), "{shown}");
    }
    assert!(label(&mut app, "Bottom Bar").is_none() && label(&mut app, "Always").is_none());
    // Two pop-up buttons of one width on one right edge, level with their rows.
    let (bar_row, position_row) = (
        label(&mut app, "Folder Bar").unwrap(),
        label(&mut app, "Position").unwrap(),
    );
    let (mode, edge) = (
        label(&mut app, "Auto-Hide").unwrap(),
        label(&mut app, "Bottom").unwrap(),
    );
    assert!((mode.x - edge.x).abs() < 0.5, "{mode:?} {edge:?}");
    assert!(mode.x > bar_row.x + 150., "{bar_row:?} {mode:?}");
    for (row, value) in [(bar_row, mode), (position_row, edge)] {
        assert!((row.center_y() - value.center_y()).abs() < 1.5);
    }
    assert!(position_row.y - bar_row.y < 32.);
    click(&mut app, "Bottom");
    click(&mut app, "Right");
    assert_eq!(app_folder(&app).prefs.edge, Edge::Right);
    assert!(
        label(&mut app, "Left").is_none(),
        "choosing closes the pop-up"
    );
    click(&mut app, "Right");
    click(&mut app, "Bottom");
    assert_eq!(app_folder(&app).prefs.edge, Edge::Bottom);
    assert!(label(&mut app, "Skip Checked Files").is_none());
    click(&mut app, "Show Checkmarks");
    assert!(label(&mut app, "Skip Checked Files").is_some());
    assert!(label(&mut app, "0 of 2 checked").is_some());
    assert_eq!(
        label(&mut app, "Second.md").map(|r| (r.x, r.y)),
        Some((file.x, file.y))
    );
    click(&mut app, "Auto-Hide");
    click(&mut app, "Always");
    assert_eq!(app_folder(&app).prefs.mode, Mode::Always);
    assert!(
        label(&mut app, "Folder Options").is_some(),
        "the menu stays open"
    );
    app.send_pdf(Pdf::CloseNamePopover);
    let count = label(&mut app, "File 1 of 2").unwrap();
    let tick = iced::Point::new(count.x + count.width + 41., count.center_y());
    for progress in ["1 of 2 checked", "0 of 2 checked"] {
        reading::toolbar_click(&mut app, tick);
        assert_eq!(label(&mut app, "File 1 of 2"), Some(count));
        app.send_pdf(Pdf::ToggleNamePopover);
        assert!(label(&mut app, progress).is_some(), "{progress}");
        assert!(label(&mut app, "Skip Checked Files").is_some());
        app.send_pdf(Pdf::CloseNamePopover);
    }
    app.send_pdf(Pdf::Side(Outside::new(Action::Sidebar)));
    app.frame(54., iced::Size::new(420., 500.), false);
    let narrow = label(&mut app, "File 1 of 2").unwrap();
    let forward = iced::Point::new(370., narrow.center_y());
    assert!(pill_active(&mut app, forward));
    assert!(narrow.x > 196. && narrow.x + narrow.width < forward.x);
    app.frame(54., iced::Size::new(900., 700.), false);
    app.send_pdf(Pdf::Side(Outside::new(Action::Sidebar)));
    app.send_pdf(Pdf::ToggleNamePopover);
    click(&mut app, "Show Checkmarks");
    click(&mut app, "Folder Options");
    click(&mut app, "1 of 2");
    assert!(label(&mut app, "Folder Bar").is_none());
    app.send_pdf(Pdf::CloseNamePopover);
    reading::move_pointer(&mut app, count.center());
    for event in [
        iced::mouse::Event::ButtonPressed(iced::mouse::Button::Right),
        iced::mouse::Event::ButtonReleased(iced::mouse::Button::Right),
    ] {
        app.mouse(event);
    }
    click(&mut app, "Off");
    assert!(label(&mut app, "File 1 of 2").is_none());
    assert_eq!(app.prev.menu_state().folder_bar, Some(Mode::Off));
    app.send(Message::External(prev_app::External::Menu(
        prev_app::shortcuts::Action::FolderBar(Mode::AutoHide),
    )));
    click(&mut app, "File 1 of 2");
    assert!(label(&mut app, "Previews").is_some());
    click(&mut app, "List");
    assert!(label(&mut app, "Second.md").is_some());
    click(&mut app, "Previews");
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
    reading::toolbar_click_label(&mut app, "1 of 13");
    let item = reading::label_bounds(&mut app, "Lab 2.md").unwrap();
    drag(&mut app, item.center());
    reading::toolbar_click_label(&mut app, "Folder Options");
    reading::toolbar_click_label(&mut app, "Show Folder Sidebar");
    reading::toolbar_click_label(&mut app, "Folder Options");
    reading::toolbar_click_label(&mut app, "1 of 13");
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
    app.send_markdown(Md::Side(Outside::new(Action::List(false))));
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

#[test]
fn reopening_remembers_folder_disclosure_view_and_modes() {
    let _guard = OPTIONS.lock().unwrap();
    let (dir, path) = form_in_folder();
    let other = dir.path().join("other.md");
    fs::write(&other, "# Another").unwrap();
    let open = || {
        let (mut d, w) = Driver::new().with_file(&path);
        wait_at(&mut d, w, &path);
        (d, w)
    };
    let (mut d, w) = open();
    for action in [
        Action::Expand,
        Action::Options,
        Action::Checkmarks,
        Action::Sidebar,
        Action::List(true),
        Action::Tick(other.clone()),
        Action::Bar(Mode::Always),
    ] {
        choose(&mut d, w, action);
    }
    if !folder(&d, w).prefs.skip {
        choose(&mut d, w, Action::Skip);
    }
    let (mut d, w) = open();
    let p = &folder(&d, w).prefs;
    assert!(p.expanded && p.options && p.list && p.sidebar && p.checkmarks && p.skip);
    assert_eq!(p.mode, Mode::Always);
    assert!(p.checked.contains(&other));
    for action in [
        Action::Expand,
        Action::Options,
        Action::Checkmarks,
        Action::Sidebar,
        Action::List(false),
        Action::Bar(Mode::Off),
    ] {
        choose(&mut d, w, action);
    }
    let (mut d, w) = open();
    let f = folder(&d, w);
    assert_eq!(f.prefs.mode, Mode::Off);
    assert!(
        !f.prefs.expanded
            && !f.prefs.options
            && !f.prefs.checkmarks
            && !f.prefs.list
            && !f.prefs.sidebar
    );
    assert!(f.prefs.skip);
    assert!(f.neighbor(true).or_else(|| f.neighbor(false)) == Some(&other));
    choose(&mut d, w, Action::Bar(Mode::AutoHide));
    let (mut d, mut w) = open();
    assert_eq!(folder(&d, w).prefs.mode, Mode::AutoHide);
    assert_eq!(folder(&d, w).prefs.edge, Edge::Bottom);
    for edge in [Edge::Top, Edge::Left, Edge::Right, Edge::Bottom] {
        choose(&mut d, w, Action::Edge(edge));
        (d, w) = open();
        assert_eq!(folder(&d, w).prefs.edge, edge);
    }
}

fn app_folder(app: &prev_test_kit::place::App) -> &Folder {
    let Content::Document(document) = &app.window().active_tab().content else {
        panic!()
    };
    document.folder().unwrap()
}

fn pill_active(app: &mut prev_test_kit::place::App, point: iced::Point) -> bool {
    app.probe(|probe| probe.cursor(iced::mouse::Cursor::Available(point)))
        == iced::mouse::Interaction::Pointer
}

fn after_peek(app: &mut prev_test_kit::place::App) {
    app.pass(&[iced::Event::Window(window::Event::RedrawRequested(
        std::time::Instant::now() + Duration::from_secs(3),
    ))]);
}

#[test]
fn wheel_over_the_pill_scrolls_the_pdf_and_rearms_after_motion() {
    use iced::mouse;
    let _guard = OPTIONS.lock().unwrap();
    let mut app = reading::pdf_fixture_with(900., "First.pdf", |p| {
        fs::write(p, form_pdf()).unwrap();
        fs::write(p.with_file_name("Second.md"), "# Next").unwrap();
    });
    let point = reading::label_bounds(&mut app, "File 1 of 2")
        .unwrap()
        .center();
    let wheel = mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x: 0., y: -70. },
    };
    reading::move_pointer(&mut app, point);
    assert!(pill_active(&mut app, point));
    let before = app.offset().y;
    app.mouse(wheel);
    assert!(app.offset().y > before);
    assert!(!pill_active(&mut app, point));
    reading::move_pointer(&mut app, point + iced::Vector::new(2., 0.));
    after_peek(&mut app);
    assert!(!pill_active(&mut app, point));
    reading::move_pointer(&mut app, point + iced::Vector::new(6., 0.));
    after_peek(&mut app);
    assert!(pill_active(&mut app, point));
    reading::toolbar_click(&mut app, point);
    after_peek(&mut app);
    assert!(pill_active(&mut app, point));
    assert!(reading::label_bounds(&mut app, "Previews").is_some());
    reading::toolbar_click(&mut app, iced::Point::new(300., 280.));
    assert!(reading::label_bounds(&mut app, "Previews").is_none());
    let messages = app.pass(&[reading::named_key(Named::Space)]);
    assert!(
        !messages
            .iter()
            .any(|m| matches!(m, Message::Pdf(_, Pdf::Side(_))))
    );
    app.send_pdf(Pdf::Side(Outside::new(Action::Bar(Mode::Always))));
    reading::move_pointer(&mut app, point);
    let before = app.offset().y;
    app.mouse(wheel);
    assert!(app.offset().y > before && pill_active(&mut app, point));
    app.mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x: 0., y: -5000. },
    });
    let page_bottom = app.viewer().layout.page_area(0).unwrap().bottom();
    let (viewport, _, offset) = app.scroller();
    assert!(viewport.y + page_bottom - offset.y <= point.y - 19.);
    app.send_pdf(Pdf::Side(Outside::new(Action::Bar(Mode::AutoHide))));
}

#[test]
fn tab_reveals_and_pins_the_pill_until_escape_and_option_arrows_peek() {
    let _guard = OPTIONS.lock().unwrap();
    let mut app = reading::pdf_fixture_with(900., "First.pdf", |p| {
        prev_test_kit::place::numbered_packet(p, &[(612, 792); 2]);
        fs::write(p.with_file_name("Second.pdf"), form_pdf()).unwrap();
    });
    let point = reading::label_bounds(&mut app, "File 1 of 2")
        .unwrap()
        .center();
    after_peek(&mut app);
    assert!(!pill_active(&mut app, point));
    for _ in 0..45 {
        app.send(Message::Key(
            app.id,
            Key::Named(Named::Tab),
            Modifiers::empty(),
        ));
        if pill_active(&mut app, point) {
            break;
        }
    }
    after_peek(&mut app);
    assert!(pill_active(&mut app, point));
    app.settle(vec![reading::named_key(Named::Space)]);
    assert!(reading::label_bounds(&mut app, "Previews").is_some());
    app.settle(vec![reading::named_key(Named::Escape)]);
    app.send(Message::Key(
        app.id,
        Key::Named(Named::Escape),
        Modifiers::empty(),
    ));
    after_peek(&mut app);
    assert!(!pill_active(&mut app, point));
    app.send(Message::Key(
        app.id,
        Key::Named(Named::ArrowRight),
        Modifiers::ALT,
    ));
    reading::finish(&mut app);
    assert!(reading::label_bounds(&mut app, "File 2 of 2").is_some());
    assert!(pill_active(&mut app, point));
    after_peek(&mut app);
    assert!(!pill_active(&mut app, point));
}

#[test]
fn clicking_a_file_in_the_top_popover_switches_to_it_including_open_images() {
    let _guard = OPTIONS.lock().unwrap();
    reading::load_toolbar_picture_fonts();
    let mut app = reading::pdf_fixture_with(900., "01 First.pdf", |p| {
        fs::write(p, form_pdf()).unwrap();
        prev_test_kit::ImageFixture::rgb(
            p.with_file_name("02 Picture.png"),
            200,
            150,
            [80, 120, 200],
        );
        prev_test_kit::ImageFixture::rgb(
            p.with_file_name("03 Other.png"),
            200,
            150,
            [200, 120, 80],
        );
    });
    // Case 1: click an image in the top filename popover from a PDF.
    app.send_pdf(Pdf::ToggleNamePopover);
    reading::toolbar_click_label(&mut app, "1 of 3");
    assert!(reading::label_bounds(&mut app, "02 Picture.png").is_some());
    reading::toolbar_click_label(&mut app, "02 Picture.png");
    reading::finish(&mut app);
    assert!(
        reading::label_bounds(&mut app, "File 2 of 3").is_some(),
        "Case 1: clicking 02 Picture.png in top PDF popover should switch to it"
    );
    // Case 2: from an open image, click another image in the top filename popover.
    app.send_image(prev_app::image::window::Message::Named(true));
    assert!(reading::label_bounds(&mut app, "03 Other.png").is_some());
    reading::toolbar_click_label(&mut app, "03 Other.png");
    reading::finish(&mut app);
    assert!(
        reading::label_bounds(&mut app, "File 3 of 3").is_some(),
        "Case 2: clicking 03 Other.png in top Image popover should switch to it"
    );
    // An already open image should be selected, keeping both tabs.
    let other = app.doc();
    let picture = app
        .prev
        .shown_path(other)
        .unwrap()
        .with_file_name("02 Picture.png");
    let open = app.prev.open_from(
        vec![picture],
        prev_app::app::tab_open::OpenFrom::NewTab(app.id),
    );
    app.absorb(open);
    reading::finish(&mut app);
    let second = app.doc();
    assert_ne!(second, other);
    app.send_image(prev_app::image::window::Message::Named(true));
    reading::toolbar_click_label(&mut app, "03 Other.png");
    reading::finish(&mut app);
    assert_eq!(app.doc(), other);
    assert_eq!(app.window().tabs.len(), 2);
    assert!(reading::label_bounds(&mut app, "Folder Options").is_none());
    // Choosing the current file still dismisses the list.
    app.send_image(prev_app::image::window::Message::Named(true));
    reading::toolbar_click_label(&mut app, "03 Other.png");
    assert!(reading::label_bounds(&mut app, "Folder Options").is_none());
    // Reset expanded preference for subsequent tests sharing state_dir.
    app.send_image(prev_app::image::window::Message::Side(Outside::new(
        Action::Expand,
    )));
}

#[test]
fn clicking_the_document_closes_the_bottom_folder_panel() {
    let _guard = OPTIONS.lock().unwrap();
    reading::load_toolbar_picture_fonts();
    let mut app = reading::pdf_fixture_with(900., "First.pdf", |p| {
        fs::write(p, form_pdf()).unwrap();
        fs::write(p.with_file_name("Second.md"), "# Next").unwrap();
    });
    reading::toolbar_click_label(&mut app, "File 1 of 2");
    assert!(reading::label_bounds(&mut app, "Previews").is_some());
    // Clicking inside the panel (switching to List) keeps it open.
    reading::toolbar_click_label(&mut app, "List");
    assert!(reading::label_bounds(&mut app, "Previews").is_some());
    // Clicking the document area above the panel closes it.
    reading::toolbar_click(&mut app, iced::Point::new(450., 220.));
    assert!(
        reading::label_bounds(&mut app, "Previews").is_none(),
        "Clicking the document outside the bottom panel should close it"
    );
    // Re-open via the bottom pill, then click the bottom strip left and right of the pill.
    for side_x in [120., 780.] {
        reading::toolbar_click_label(&mut app, "File 1 of 2");
        assert!(reading::label_bounds(&mut app, "Previews").is_some());
        reading::toolbar_click(&mut app, iced::Point::new(side_x, 667.));
        assert!(
            reading::label_bounds(&mut app, "Previews").is_none(),
            "Clicking the document beside the pill at x={side_x} should close the panel"
        );
    }
    // Re-open via the bottom pill, switch back to Previews, then close via the bottom pill (no double-toggle).
    reading::toolbar_click_label(&mut app, "File 1 of 2");
    assert!(reading::label_bounds(&mut app, "Previews").is_some());
    reading::toolbar_click_label(&mut app, "Previews");
    // After the initial Auto-Hide peek expires, repeated pill clicks under a still pointer
    // must keep the pill visible and toggle the panel cleanly every round.
    let pill = reading::label_bounds(&mut app, "File 1 of 2")
        .unwrap()
        .center();
    reading::move_pointer(&mut app, pill);
    after_peek(&mut app);
    reading::toolbar_click(&mut app, pill);
    assert!(reading::label_bounds(&mut app, "Previews").is_none());
    // Each round waits out a fresh peek, so the pill must stay because the
    // pointer rests on it, not because a peek is still running.
    for round in 0..3 {
        after_peek(&mut app);
        assert!(
            pill_active(&mut app, pill),
            "pill vanished under still pointer before round {round}"
        );
        reading::toolbar_click(&mut app, pill);
        assert!(
            reading::label_bounds(&mut app, "Previews").is_some(),
            "pill click did not open panel on round {round}"
        );
        after_peek(&mut app);
        assert!(
            pill_active(&mut app, pill),
            "pill hid with the panel open, round {round}"
        );
        reading::toolbar_click(&mut app, pill);
        assert!(
            reading::label_bounds(&mut app, "Previews").is_none(),
            "pill click did not close panel on round {round}"
        );
        assert!(
            pill_active(&mut app, pill),
            "pill hid as the panel closed, round {round}"
        );
    }
}

#[test]
fn scrolled_filename_list_selects_the_photo_in_another_windows_filmstrip() {
    use iced::mouse;
    let _guard = OPTIONS.lock().unwrap();
    let mut app = reading::pdf_fixture_with(900., "First.pdf", |p| {
        fs::write(p, form_pdf()).unwrap();
        for i in 1..=10 {
            prev_test_kit::ImageFixture::rgb(
                p.with_file_name(format!("Lab {i}.jpg")),
                60,
                80,
                [i; 3],
            );
        }
    });
    let pdf = app.doc();
    let files = [1, 7].map(|i| {
        let path = app.pdf().path().with_file_name(format!("Lab {i}.jpg"));
        let source = prev_app::image::window::image_source_by_extension(&path).unwrap();
        (path, source)
    });
    let (photos, open) = app.prev.open_images_in(files.into(), None);
    app.absorb(open);
    reading::finish(&mut app);
    app.send_pdf(Pdf::ToggleNamePopover);
    reading::toolbar_click_label(&mut app, "1 of 11");
    let at = reading::label_bounds(&mut app, "Lab 2.jpg")
        .unwrap()
        .center();
    reading::move_pointer(&mut app, at);
    app.mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x: 0., y: -130. },
    });
    reading::toolbar_click(&mut app, at);
    reading::finish(&mut app);
    assert!(app.prev.shown_path(photos).unwrap().ends_with("Lab 7.jpg"));
    assert_eq!(app.doc(), pdf);
    assert!(reading::label_bounds(&mut app, "Folder Options").is_none());
    app.send_pdf(Pdf::Side(Outside::new(Action::Expand)));
}

#[test]
fn folder_steps_keep_hand_and_pen_across_readers() {
    use prev_app::shortcuts::{Action as KeyAction, ToolKey};
    use prev_test_kit::ImageFixture;
    let _guard = OPTIONS.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let paths = ["1.pdf", "2.pdf", "3.png", "4.png", "5.svg", "6.md"].map(|n| root.join(n));
    for p in &paths[..2] {
        fs::write(p, form_pdf()).unwrap();
    }
    for p in &paths[2..4] {
        ImageFixture::rgba(p, 120, 80, [189, 90, 53, 255]);
    }
    fs::write(&paths[4], ImageFixture::svg(false)).unwrap();
    fs::write(&paths[5], "# Note").unwrap();
    let (mut d, w) = Driver::new().with_file(&paths[0]);
    wait_at(&mut d, w, &paths[0]);
    for tool in [
        None,
        Some(ToolKey::Pen),
        Some(ToolKey::Text),
        Some(ToolKey::Eraser),
    ] {
        let hand = tool.is_none();
        let action = tool.map_or(KeyAction::Pointer(true), KeyAction::Tool);
        let task = d.prev.shortcut(d.prev.doc(w), action);
        d.add(task);
        for (arrow, i) in [
            (Named::ArrowRight, 1),
            (Named::ArrowRight, 2),
            (Named::ArrowRight, 3),
            (Named::ArrowLeft, 2),
            (Named::ArrowLeft, 1),
            (Named::ArrowLeft, 0),
        ] {
            d.send(Message::Key(w, Key::Named(arrow), Modifiers::ALT));
            wait_at(&mut d, w, &paths[i]);
            assert!(
                d.run_until(LIMIT, |d| d.pdf(w).is_some_and(|p| p.viewer().is_some())
                    || d.images(w).is_some_and(
                        |m| m.is_current_ready() && (hand || m.markup_ready_shown())
                    )),
                "file {i}, {action:?}"
            );
            let menu = d.prev.menu_state();
            assert_eq!(menu.hand, hand);
            assert_eq!(menu.active_tool, tool);
            if let Some(pdf) = d.pdf(w) {
                assert_eq!(pdf.markup_bar_shown(), !hand);
            }
        }
        choose(&mut d, w, Action::Go(paths[4].clone()));
        wait_at(&mut d, w, &paths[4]);
        assert!(d.run_until(LIMIT, |d| d.images(w).is_some_and(
            |image| image.is_current_ready() && (hand || image.markup_ready_shown())
        )));
        assert_eq!(d.prev.menu_state().active_tool, tool);
        for i in [5, 4, 0] {
            choose(&mut d, w, Action::Go(paths[i].clone()));
            wait_at(&mut d, w, &paths[i]);
            if i == 0 {
                assert!(d.run_until(LIMIT, |d| d.pdf(w).unwrap().viewer().is_some()));
            } else if i == 4 {
                assert!(d.run_until(LIMIT, |d| d.images(w).is_some_and(|image| {
                    image.is_current_ready() && (hand || image.markup_ready_shown())
                })));
            }
            // Markdown has no markup; the tool comes back on SVG and PDF.
            let menu = d.prev.menu_state();
            assert_eq!(menu.hand, hand);
            assert_eq!(
                menu.active_tool,
                if i == 5 { None } else { tool },
                "file {i}"
            );
            assert_eq!(
                d.images(w).is_some_and(|image| image.is_marking_up()),
                i == 4 && !hand
            );
        }
    }
}

#[test]
fn folder_bar_drags_to_each_edge_and_its_drawer_opens_away_from_it() {
    use iced::mouse::{Button, Event as Mouse};
    use iced::{Point, Vector};
    use reading::{label_bounds as label, move_pointer, toolbar_click as click};
    let _guard = OPTIONS.lock().unwrap();
    reading::load_toolbar_picture_fonts();
    let mut app = reading::pdf_fixture_with(900., "First.pdf", |p| {
        fs::write(p, form_pdf()).unwrap();
        fs::write(p.with_file_name("Second.md"), "# Next").unwrap();
    });
    // A side bar stacks the count: 1 over 2.
    let pill = |app: &mut prev_test_kit::place::App| {
        label(app, "File 1 of 2")
            .or_else(|| label(app, "1"))
            .unwrap()
    };
    // A press that wobbles under the drag threshold still opens the drawer.
    let start = pill(&mut app).center();
    move_pointer(&mut app, start);
    app.mouse(Mouse::ButtonPressed(Button::Left));
    move_pointer(&mut app, start + Vector::new(2., 1.));
    app.mouse(Mouse::ButtonReleased(Button::Left));
    assert!(label(&mut app, "Previews").is_some());
    click(&mut app, start);
    assert!(label(&mut app, "Previews").is_none());
    let (right, bottom) = (app.size.width, app.size.height);
    let middle = Point::new(right / 2., bottom / 2.);
    for (edge, target) in [
        (Edge::Top, Point::new(middle.x, 100.)),
        (Edge::Left, Point::new(20., middle.y)),
        (Edge::Right, Point::new(right - 20., middle.y)),
        (Edge::Bottom, Point::new(middle.x, bottom - 20.)),
    ] {
        let from = pill(&mut app).center();
        move_pointer(&mut app, from);
        app.mouse(Mouse::ButtonPressed(Button::Left));
        move_pointer(&mut app, from + Vector::new(6., -6.));
        move_pointer(&mut app, target);
        app.mouse(Mouse::ButtonReleased(Button::Left));
        reading::finish(&mut app);
        let f = app_folder(&app);
        assert_eq!(f.prefs.edge, edge);
        assert!(!f.panel, "{edge:?}: dropping the bar must not click it");
        let bar = pill(&mut app);
        // The bar hugs its edge: below the toolbar, or 10 pt in from the window side.
        let docked = match edge {
            Edge::Top => bar.y < 100.,
            Edge::Bottom => bar.y + bar.height > bottom - 40.,
            Edge::Left => bar.x < 40.,
            Edge::Right => bar.x + bar.width > right - 40.,
        };
        assert!(docked, "{edge:?}: bar at {bar:?}");
        if edge == Edge::Left {
            // Auto-Hide wakes beside the docked edge, not at the bottom.
            move_pointer(&mut app, middle);
            after_peek(&mut app);
            assert!(!pill_active(&mut app, bar.center()));
            move_pointer(&mut app, Point::new(middle.x, bottom - 20.));
            after_peek(&mut app);
            assert!(!pill_active(&mut app, bar.center()));
            move_pointer(&mut app, Point::new(30., middle.y + 10.));
            after_peek(&mut app);
            assert!(pill_active(&mut app, bar.center()));
        }
        click(&mut app, bar.center());
        let drawer = label(&mut app, "Previews").expect("drawer opens");
        match edge {
            Edge::Top => assert!(drawer.y > bar.y + bar.height),
            Edge::Bottom => assert!(drawer.y + drawer.height < bar.y),
            Edge::Left => assert!(drawer.x > bar.x + bar.width),
            Edge::Right => assert!(drawer.x + drawer.width < bar.x),
        }
        click(&mut app, middle);
        assert!(
            label(&mut app, "Previews").is_none(),
            "{edge:?}: clicking the page outside the drawer closes it"
        );
    }
}

#[test]
fn side_bar_is_a_slim_capsule_and_auto_hide_rests_as_a_handle_on_every_edge() {
    use iced::{Point, Vector};
    let _guard = OPTIONS.lock().unwrap();
    let mut app = reading::pdf_fixture_with(900., "First.pdf", |p| {
        fs::write(p, form_pdf()).unwrap();
        fs::write(p.with_file_name("Second.md"), "# Next").unwrap();
    });
    let theme = reading::cove_theme(false);
    let edge = |app: &mut prev_test_kit::place::App, edge| {
        app.send_pdf(Pdf::Side(Outside::new(Action::Edge(edge))));
        reading::finish(app);
        let middle = iced::Point::new(app.size.width / 2., app.size.height / 2.);
        reading::move_pointer(app, middle);
        after_peek(app);
        // Drawing records the reading area's place.
        reading::render_app_rgba(app, reading::cove_theme(false));
        let r = app_folder(app).bounds.get();
        let c = r.center();
        // Where the bar's middle sits: 10 pt in, half its 30 pt thickness.
        let at = match edge {
            Edge::Bottom => Point::new(c.x, r.y + r.height - 25.),
            Edge::Top => Point::new(c.x, r.y + 25.),
            Edge::Left => Point::new(r.x + 25., c.y),
            Edge::Right => Point::new(r.x + r.width - 25., c.y),
        };
        (at, middle)
    };
    for side in [Edge::Bottom, Edge::Top, Edge::Left, Edge::Right] {
        let (at, middle) = edge(&mut app, side);
        assert!(!pill_active(&mut app, at), "{side:?}: hidden at rest");
        // At rest a coral mark on a thin line shows the place in the folder.
        let (width, _, rgba) = reading::render_app_rgba(&mut app, theme.clone());
        let band = |p: Point| {
            let (x, y) = ((p.x * 2.) as u32, (p.y * 2.) as u32);
            let i = ((y * width + x) * 4) as usize;
            let [r, g, b] = [rgba[i], rgba[i + 1], rgba[i + 2]];
            r > 200 && (85..130).contains(&g) && (55..100).contains(&b)
        };
        // The line runs 6–10 pt in from the edge (14–18 on the right, clear of
        // the scroll bar); file 1's mark is at its start.
        let toward = match side {
            Edge::Bottom => Vector::new(0., 17.),
            Edge::Top => Vector::new(0., -17.),
            Edge::Left => Vector::new(-17., 0.),
            Edge::Right => Vector::new(9., 0.),
        };
        let start = if side.side() {
            Vector::new(0., -22.)
        } else {
            Vector::new(-22., 0.)
        };
        assert!(band(at + toward + start), "{side:?}: no coral handle mark");
        // Resting on the handle opens the bar there.
        reading::move_pointer(&mut app, at + toward * 0.8);
        after_peek(&mut app);
        assert!(
            pill_active(&mut app, at),
            "{side:?}: hover did not open the bar"
        );
        reading::move_pointer(&mut app, middle);
    }
    app.send_pdf(Pdf::Side(Outside::new(Action::Bar(Mode::Always))));
    let (at, _) = edge(&mut app, Edge::Left);
    assert!(pill_active(&mut app, at));
    assert!(
        !pill_active(&mut app, at + Vector::new(17., 0.)),
        "the side capsule is about 30 pt wide"
    );
    let (at, _) = edge(&mut app, Edge::Bottom);
    assert!(pill_active(&mut app, at + Vector::new(0., 10.)));
    assert!(
        !pill_active(&mut app, at + Vector::new(0., 13.)),
        "the bottom pill is about 30 pt tall"
    );
    app.send_pdf(Pdf::Side(Outside::new(Action::Bar(Mode::AutoHide))));
}

/// Where the Folder Bar's Next File arrow sits on `edge`, from its count.
fn next_arrow(app: &mut prev_test_kit::place::App, edge: Edge, total: usize) -> iced::Point {
    let labels = reading::laid_out_labels(app);
    let width = app.size.width;
    if edge.side() {
        // The slim capsule: previous, the count (n over total), next.
        let (_, total) = labels
            .iter()
            .rev()
            .find(|(t, r)| *t == total.to_string() && (r.x < 60. || r.x > width - 60.))
            .unwrap();
        iced::Point::new(total.center_x(), total.y + total.height + 19.)
    } else {
        let (_, count) = labels
            .iter()
            .rev()
            .find(|(t, _)| t.starts_with("File ") && t.ends_with(&format!(" of {total}")))
            .unwrap();
        iced::Point::new(count.x + count.width + 36., count.center_y())
    }
}

#[test]
fn clicking_next_file_on_every_edge_never_flashes_an_opening_reader() {
    let _guard = OPTIONS.lock().unwrap();
    reading::load_toolbar_picture_fonts();
    let mut app = reading::pdf_fixture_with(900., "01 First.pdf", |p| {
        prev_test_kit::place::numbered_packet(p, &[(612, 792); 2]);
        prev_test_kit::ImageFixture::rgb(p.with_file_name("02 Tall.png"), 200, 600, [80, 120, 200]);
        fs::write(
            p.with_file_name("03 Vector.svg"),
            prev_test_kit::ImageFixture::svg(false),
        )
        .unwrap();
        fs::write(p.with_file_name("04 Note.md"), "# Note\n\nText").unwrap();
        prev_test_kit::place::numbered_packet(&p.with_file_name("05 Last.pdf"), &[(612, 792); 2]);
    });
    let names = [
        "01 First.pdf",
        "02 Tall.png",
        "03 Vector.svg",
        "04 Note.md",
        "05 Last.pdf",
    ];
    let first = app.pdf().path().to_owned();
    for edge in [Edge::Bottom, Edge::Top, Edge::Left, Edge::Right] {
        app.send_pdf(Pdf::Side(Outside::new(Action::Edge(edge))));
        reading::finish(&mut app);
        for (i, name) in names.iter().enumerate().skip(1) {
            let arrow = next_arrow(&mut app, edge, names.len());
            reading::move_pointer(&mut app, arrow);
            reading::toolbar_click(&mut app, arrow);
            // Every frame until the next file is showing: the window shows
            // one of the two files, never a reader still opening.
            for _ in 0..2000 {
                if reading::pump(&mut app) {
                    let labels: Vec<_> = reading::laid_out_labels(&mut app)
                        .into_iter()
                        .map(|(t, _)| t)
                        .collect();
                    assert!(
                        !labels.iter().any(|t| t == "Opening…" || t == "0 words"),
                        "{edge:?}: stepping to {name} flashed an opening reader: {labels:?}"
                    );
                    assert!(
                        labels.iter().any(|t| t == names[i - 1] || t == *name),
                        "{edge:?}: stepping to {name} showed neither file"
                    );
                }
                if app_folder(&app).current == i
                    && app.prev.open_batches.is_empty()
                    && reading::label_bounds(&mut app, name).is_some()
                {
                    break;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            reading::finish(&mut app);
            assert_eq!(
                app_folder(&app).current,
                i,
                "{edge:?}: never reached {name}"
            );
            assert_eq!(app.window().tabs.len(), 1);
            if *name == "02 Tall.png" {
                // Only a bottom bar takes room from the photo; elsewhere it floats.
                let Content::Document(d) = &app.window().active_tab().content else {
                    panic!()
                };
                let image = d.images.as_ref().unwrap().placement().unwrap().image;
                let (bounds, _, offset) = app.scroller();
                let bottom = bounds.y + image.y + image.height - offset.y;
                let floor = bounds.y + bounds.height;
                if edge == Edge::Bottom {
                    assert!(bottom <= floor - 48., "{bottom} under the bar ({floor})");
                } else {
                    assert!(
                        bottom > floor - 30.,
                        "{edge:?}: {bottom} left room ({floor})"
                    );
                }
            }
        }
        app.send_pdf(Pdf::Side(Outside::new(Action::Go(first.clone()))));
        reading::finish(&mut app);
        assert_eq!(app_folder(&app).current, 0);
    }
    app.send_pdf(Pdf::Side(Outside::new(Action::Edge(Edge::Bottom))));
}

#[test]
fn a_pdf_only_tool_shows_cursor_on_a_photo() {
    use prev_app::shortcuts::{Action as KeyAction, ToolKey};
    use prev_test_kit::ImageFixture;
    let _guard = OPTIONS.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let paths = ["1.pdf", "2.png"].map(|n| root.join(n));
    fs::write(&paths[0], form_pdf()).unwrap();
    ImageFixture::rgba(&paths[1], 120, 80, [189, 90, 53, 255]);
    let (mut d, w) = Driver::new().with_file(&paths[0]);
    wait_at(&mut d, w, &paths[0]);
    assert!(d.run_until(LIMIT, |d| d.pdf(w).is_some_and(|p| p.viewer().is_some())));
    let task = d
        .prev
        .shortcut(d.prev.doc(w), KeyAction::Tool(ToolKey::Highlight));
    d.add(task);
    assert_eq!(d.prev.menu_state().active_tool, Some(ToolKey::Highlight));
    choose(&mut d, w, Action::Go(paths[1].clone()));
    wait_at(&mut d, w, &paths[1]);
    assert!(d.run_until(LIMIT, |d| {
        d.images(w)
            .is_some_and(|m| m.is_current_ready() && m.markup_ready_shown())
    }));
    let menu = d.prev.menu_state();
    assert!(!menu.hand);
    assert_eq!(menu.active_tool, None, "Cursor, not a tool the photo lacks");
    assert!(
        d.images(w).unwrap().markup_shown(),
        "the bar shows Cursor chosen"
    );
}

#[test]
fn folder_bar_right_click_menu_stays_open_with_shared_checks_until_off() {
    use iced::mouse::{Button, Event as Mouse};
    use reading::{label_bounds as label, toolbar_click_label as click};
    let _guard = OPTIONS.lock().unwrap();
    reading::load_toolbar_picture_fonts();
    let mut app = reading::pdf_fixture_with(900., "First.pdf", |p| {
        fs::write(p, form_pdf()).unwrap();
        fs::write(p.with_file_name("Second.md"), "# Next").unwrap();
    });
    let check = prev_app::ui::Icon::Check.codepoint().to_string();
    let checks = |app: &mut prev_test_kit::place::App| {
        reading::laid_out_labels(app)
            .into_iter()
            .filter(|(t, _)| *t == check)
            .map(|(_, r)| r.center_y())
            .collect::<Vec<_>>()
    };
    let count = label(&mut app, "File 1 of 2").unwrap();
    reading::move_pointer(&mut app, count.center());
    app.mouse(Mouse::ButtonPressed(Button::Right));
    app.mouse(Mouse::ButtonReleased(Button::Right));
    assert!(label(&mut app, "Always").is_some());
    assert!(
        !reading::laid_out_labels(&mut app)
            .iter()
            .any(|(t, _)| t == "✓"),
        "the menu draws the shared check icon, not text"
    );
    for (choice, mode, edge) in [
        ("Always", Mode::Always, Edge::Bottom),
        ("Top", Mode::Always, Edge::Top),
        ("Auto-Hide", Mode::AutoHide, Edge::Top),
        ("Bottom", Mode::AutoHide, Edge::Bottom),
    ] {
        click(&mut app, choice);
        let f = app_folder(&app);
        assert_eq!((f.prefs.mode, f.prefs.edge), (mode, edge), "{choice}");
        assert!(f.context, "choosing {choice} closed the menu");
        // One check beside the mode and one beside the position.
        let marks = checks(&mut app);
        let rows = [mode.label(), edge.label()].map(|name| label(&mut app, name).unwrap());
        assert_eq!(marks.len(), 2, "{choice}: {marks:?}");
        for row in rows {
            assert!(
                marks.iter().any(|y| (y - row.center_y()).abs() < 2.),
                "{choice}"
            );
        }
    }
    click(&mut app, "Off");
    assert!(!app_folder(&app).context);
    assert!(label(&mut app, "File 1 of 2").is_none());
    app.send_pdf(Pdf::Side(Outside::new(Action::Bar(Mode::AutoHide))));
}

#[test]
fn folder_drawer_closes_on_a_click_anywhere_else_and_popups_do_not_reopen() {
    use reading::{label_bounds as label, toolbar_click_label as click};
    let _guard = OPTIONS.lock().unwrap();
    reading::load_toolbar_picture_fonts();
    let mut app = reading::pdf_fixture_with(900., "First.pdf", |p| {
        fs::write(p, form_pdf()).unwrap();
        fs::write(p.with_file_name("Second.md"), "# Next").unwrap();
    });
    // With the Folder Sidebar showing, a click on its header, beside the
    // reading area, still closes the drawer.
    app.send_pdf(Pdf::Side(Outside::new(Action::Sidebar)));
    click(&mut app, "File 1 of 2");
    assert!(label(&mut app, "Previews").is_some());
    let header = reading::laid_out_labels(&mut app)
        .into_iter()
        .find(|(t, r)| t == "2 files" && r.x < 196.)
        .unwrap()
        .1;
    reading::toolbar_click(&mut app, header.center());
    assert!(
        label(&mut app, "Previews").is_none(),
        "a click in the sidebar"
    );
    app.send_pdf(Pdf::Side(Outside::new(Action::Sidebar)));
    // A Folder Options pop-up left open does not come back with the menu.
    app.send_pdf(Pdf::ToggleNamePopover);
    let expand = label(&mut app, "Folder Options").is_none();
    if expand {
        click(&mut app, "1 of 2");
    }
    let options = label(&mut app, "Folder Bar").is_none();
    if options {
        click(&mut app, "Folder Options");
    }
    click(&mut app, "Auto-Hide");
    assert!(label(&mut app, "Always").is_some());
    app.send_pdf(Pdf::ToggleNamePopover);
    app.send_pdf(Pdf::ToggleNamePopover);
    assert!(label(&mut app, "Folder Bar").is_some());
    assert!(label(&mut app, "Always").is_none(), "the pop-up reopened");
    if options {
        app.send_pdf(Pdf::Side(Outside::new(Action::Options)));
    }
    if expand {
        app.send_pdf(Pdf::Side(Outside::new(Action::Expand)));
    }
    app.send_pdf(Pdf::CloseNamePopover);
}

/// The Folder Bar's right-click menu and View ▸ Folder Bar offer
/// the switches Folder Options has, by the same names, and choosing one
/// leaves the right-click menu open.
#[test]
fn folder_switches_are_in_the_bars_right_click_menu_and_view_folder_bar() {
    use prev_app::shortcuts::Action::{FolderCheckmarks, FolderSidebar, FolderSkip};
    use reading::{label_bounds as label, toolbar_click_label as click};
    let _guard = OPTIONS.lock().unwrap();
    reading::load_toolbar_picture_fonts();
    let mut app = reading::pdf_fixture_with(900., "First.pdf", |p| {
        fs::write(p, form_pdf()).unwrap();
        fs::write(p.with_file_name("Second.md"), "# Next").unwrap();
    });
    // The shared settings may hold an earlier test's switches: start all off.
    let menu = |app: &mut prev_test_kit::place::App, action| {
        app.send(Message::External(prev_app::External::Menu(action)))
    };
    let on = |app: &prev_test_kit::place::App| {
        let p = &app_folder(app).prefs;
        [p.skip, p.checkmarks, p.sidebar]
    };
    for (i, action) in [FolderSkip, FolderCheckmarks, FolderSidebar]
        .into_iter()
        .enumerate()
    {
        if on(&app)[i] {
            menu(&mut app, action);
        }
    }
    assert_eq!(on(&app), [false; 3]);
    let count = label(&mut app, "File 1 of 2").unwrap();
    reading::move_pointer(&mut app, count.center());
    for event in [
        iced::mouse::Event::ButtonPressed(iced::mouse::Button::Right),
        iced::mouse::Event::ButtonReleased(iced::mouse::Button::Right),
    ] {
        app.mouse(event);
    }
    assert!(label(&mut app, "Skip Checked Files").is_none());
    for name in ["Show Folder Sidebar", "Show Checkmarks"] {
        click(&mut app, name);
        assert!(
            label(&mut app, "Auto-Hide").is_some(),
            "{name} closed the menu"
        );
    }
    click(&mut app, "Skip Checked Files");
    assert_eq!(on(&app), [true; 3]);
    let switches = app.prev.menu_state().folder_switches.unwrap();
    assert!(switches.sidebar && switches.checkmarks && switches.skip);
    for action in [FolderSkip, FolderCheckmarks, FolderSidebar] {
        menu(&mut app, action);
    }
    assert_eq!(on(&app), [false; 3]);
}
