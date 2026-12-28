//! ⌘V with files copied in Finder: a menu names them, one row lit, and the
//! keyboard, the pointer and everything that closes a right-click menu work.

use super::context_menus::right_click;
use super::*;
use keyboard::key::Named;
use prev::paste::copy_test_files;

const PDF_ROWS: [&str; 4] = [
    "Open in New Tab",
    "Open in New Window",
    "Open in Split View",
    "Add to This PDF",
];

/// `names` in a folder of their own, copied as Finder does.
fn copy(app: &App, names: &[&str]) -> Vec<PathBuf> {
    let folder = app._dir.path().join("Blue");
    std::fs::create_dir_all(&folder).unwrap();
    let paths: Vec<_> = names.iter().map(|name| folder.join(name)).collect();
    for path in &paths {
        match path.extension().and_then(|e| e.to_str()) {
            Some("pdf") => numbered_packet(path, &[(612, 792)]),
            Some("png") => ::image::RgbaImage::new(40, 20).save(path).unwrap(),
            Some("md") => std::fs::write(path, SAMPLE_MD).unwrap(),
            _ => std::fs::write(path, b"PK").unwrap(),
        }
    }
    copy_test_files(&paths.iter().map(PathBuf::as_path).collect::<Vec<_>>());
    paths
}

/// ⌘V in a window that has been drawn, up to its menu.
fn paste(app: &mut App) {
    if app.held.is_none() {
        app.held = Some(Held::new());
    }
    let theme = app.prev.theme.clone();
    app.probe(|probe| probe.draw(&theme, theme.palette().text));
    app.shortcut(Action::Paste);
    let started = Instant::now();
    while app.window().menu.is_none() {
        assert!(started.elapsed() < Duration::from_secs(30), "no menu");
        pump(app);
        std::thread::sleep(Duration::from_millis(2));
    }
    app.settle(vec![]);
}

fn rows(app: &mut App) -> Vec<String> {
    let known = [
        "Paste",
        "Open",
        "Paste on This Page",
        "Open in Tabs",
        "Open in Separate Windows",
        "Combine Files",
    ];
    let mut shown: Vec<_> = laid_out_labels(app)
        .into_iter()
        .filter(|(text, _)| known.contains(&text.as_str()) || PDF_ROWS.contains(&text.as_str()))
        .collect();
    shown.sort_by(|a, b| a.1.y.total_cmp(&b.1.y));
    shown.into_iter().map(|(text, _)| text).collect()
}

fn key(app: &mut App, key: Named) -> Vec<Message> {
    let mut messages = Vec::new();
    let (_, statuses) = app.probe(|probe| probe.update(&[named_key(key)], &mut messages));
    assert_eq!(statuses, [iced::event::Status::Captured], "{key:?}");
    messages
}

/// What Return would choose now, with the menu left open.
fn lit(app: &mut App) -> WindowPick {
    let messages = key(app, Named::Enter);
    match messages.as_slice() {
        [Message::WindowMenu(id, Some(pick))] if *id == app.id => *pick,
        other => panic!("{other:?}"),
    }
}

#[test]
fn ui_invariant_pasted_files_offer_what_fits_and_change_nothing() {
    use crate::app::WindowPick as Pick;
    use settings::OpenSeveral::{SeparateWindows, Tabs};
    let pdf_app = || fixture(1080.);
    type Case = (
        fn() -> App,
        &'static [&'static str],
        &'static str,
        &'static [&'static str],
        Pick,
    );
    let cases: [Case; 9] = [
        (
            pdf_app,
            &["Essay.pdf"],
            "Essay.pdf — Blue",
            &PDF_ROWS,
            Pick::OpenSeveral(Tabs),
        ),
        (
            pdf_app,
            &["Leaf.png"],
            "Leaf.png — Blue",
            &[
                "Paste on This Page",
                "Open in New Tab",
                "Open in New Window",
                "Open in Split View",
                "Add to This PDF",
            ],
            Pick::Paste,
        ),
        (
            pdf_app,
            &["A.pdf", "B.png", "C.pdf"],
            "3 files",
            &[
                "Open in Tabs",
                "Open in Separate Windows",
                "Add to This PDF",
                "Combine Files",
            ],
            Pick::OpenSeveral(Tabs),
        ),
        (
            pdf_app,
            &["Notes.md"],
            "Notes.md — Blue",
            &PDF_ROWS[..3],
            Pick::OpenSeveral(Tabs),
        ),
        (
            || markdown_app(1080.),
            &["Leaf.png"],
            "Leaf.png — Blue",
            &PDF_ROWS[..3],
            Pick::OpenSeveral(Tabs),
        ),
        (
            || photo_app(1080.),
            &["Leaf.png"],
            "Leaf.png — Blue",
            &[
                "Paste",
                "Open in New Tab",
                "Open in New Window",
                "Open in Split View",
            ],
            Pick::Paste,
        ),
        (
            || start_app(960., false),
            &["Essay.pdf"],
            "Essay.pdf — Blue",
            &["Open", "Open in New Window"],
            Pick::Open,
        ),
        (
            || start_app(960., false),
            &["A.pdf", "B.md"],
            "2 files",
            &[
                "Open in Tabs",
                "Open in Separate Windows",
                "Open in Split View",
            ],
            Pick::OpenSeveral(Tabs),
        ),
        (
            || {
                let mut app = start_app(960., false);
                app.prev.settings.open_several = SeparateWindows;
                app
            },
            &["A.pdf", "B.pdf"],
            "2 files",
            &[
                "Open in Tabs",
                "Open in Separate Windows",
                "Open in Split View",
                "Combine Files",
            ],
            Pick::OpenSeveral(SeparateWindows),
        ),
    ];
    for (make, names, heading, expected, first) in cases {
        let mut app = make();
        // The pointer happens to rest where the last rows come up.
        let middle = app.window().card_bounds().center();
        app.pointer = mouse::Cursor::Available(middle);
        copy(&app, names);
        let tabs = app.window().tabs.len();
        paste(&mut app);
        assert_eq!(rows(&mut app), expected, "{names:?}");
        assert!(label_bounds(&mut app, heading).is_some(), "{heading}");
        assert_eq!(lit(&mut app), first, "{names:?}");
        assert!((app.window().tabs.len(), app.prev.windows.len()) == (tabs, 1));
        dispatch_real_escape(&mut app);
        assert!(app.window().menu.is_none());
        assert!((app.window().tabs.len(), app.prev.windows.len()) == (tabs, 1));
    }
}

#[test]
fn ui_invariant_the_paste_menu_works_by_keyboard_and_pointer() {
    use crate::app::WindowPick as Pick;
    let mut app = fixture(1080.);
    copy(&app, &["Leaf.png"]);
    paste(&mut app);
    for (step, pick) in [
        (Named::ArrowUp, Pick::AddPages),
        (Named::ArrowDown, Pick::Paste),
        (
            Named::ArrowDown,
            Pick::OpenSeveral(settings::OpenSeveral::Tabs),
        ),
        (Named::ArrowDown, Pick::NewWindow),
    ] {
        key(&mut app, step);
        assert_eq!(lit(&mut app), pick, "{step:?}");
    }
    // An arrow and Return that arrive together press the row below.
    let both = [Named::ArrowDown, Named::Enter].map(named_key);
    let mut messages = Vec::new();
    app.probe(|probe| probe.update(&both, &mut messages));
    let beside = Pick::OpenSeveral(settings::OpenSeveral::SplitView);
    assert!(matches!(messages[..], [_, Message::WindowMenu(_, Some(pick))] if pick == beside));
    // The pointer takes the light along, and the arrows go on from there.
    let add = label_bounds(&mut app, "Add to This PDF").unwrap().center();
    move_pointer(&mut app, add);
    assert_eq!(lit(&mut app), Pick::AddPages);
    key(&mut app, Named::ArrowUp);
    assert_eq!(
        lit(&mut app),
        Pick::OpenSeveral(settings::OpenSeveral::SplitView)
    );
    assert!(app.window().menu.is_some());

    // A click beside it closes it; so do a menu bar command and another tab.
    let outside = app.mouse_click(iced::Point::new(60., 600.));
    app.deliver(outside);
    app.settle(vec![]);
    assert!(app.window().menu.is_none());
    paste(&mut app);
    app.shortcut(Action::ZoomIn);
    assert!(app.window().menu.is_none());
    let second = app._dir.path().join("Second.pdf");
    numbered_packet(&second, &[(612, 792)]);
    open_second_tab(&mut app, second);
    paste(&mut app);
    let (id, other) = (app.id, app.window().tabs[0].id);
    let select = app.prev.select(id, other);
    app.absorb(select);
    app.send(Message::Nothing);
    assert!(app.window().menu.is_none());
}

#[test]
fn ui_invariant_a_pasted_file_opens_beside_the_one_in_front() {
    for mut app in [fixture(1080.), photo_app(1080.), markdown_app(1080.)] {
        let front = app.window().active_tab().id;
        copy(&app, &["Essay.pdf"]);
        paste(&mut app);
        let beside = WindowPick::OpenSeveral(settings::OpenSeveral::SplitView);
        app.send(Message::WindowMenu(app.id, Some(beside)));
        wait_for(&mut app, |app| app.window().pair().is_some());
        assert_eq!(app.window().tabs.len(), 2);
        assert!(app.window().pair().unwrap().other(front).is_some());
    }
}

#[test]
fn ui_invariant_a_text_field_keeps_paste_for_itself() {
    let mut paste_key = named_key(Named::Enter);
    let Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) = &mut paste_key else {
        unreachable!()
    };
    *key = keyboard::Key::Character("v".into());
    *modifiers = Modifiers::COMMAND;
    let mut app = fixture(1080.);
    copy(&app, &["Essay.pdf"]);
    for (field, status) in [
        (false, iced::event::Status::Ignored),
        (true, iced::event::Status::Captured),
    ] {
        if field {
            app.shortcut(Action::Find);
            app.settle(vec![]);
        }
        let event = [paste_key.clone()];
        let (_, statuses) = app.probe(|probe| probe.update(&event, &mut Vec::new()));
        assert_eq!(statuses, [status], "field: {field}");
    }
    assert!(app.window().menu.is_none());
}

#[test]
fn ui_invariant_right_click_paste_opens_the_menu_at_the_click() {
    let mut app = context_menus::handout_app(1080., 700.);
    let paths = copy(&app, &["Leaf.png"]);
    let at = context_menus::blank(&mut app);
    right_click(&mut app, at);
    let row = label_bounds(&mut app, "Paste").unwrap().center();
    let sent = app.mouse_click(row);
    app.deliver(sent);
    wait_for(&mut app, |app| app.window().menu.is_some());
    app.settle(vec![]);
    let heading = label_bounds(&mut app, "Leaf.png — Blue").unwrap();
    assert!((heading.x - at.x).abs() < 20. && (heading.y - at.y).abs() < 20.);

    // Files that went, or that Cove cannot open, are named by a message.
    app.send(Message::WindowMenu(app.id, None));
    for (names, why) in [
        (&["Leaf.png"], prev::fl!("rename-missing")),
        (&["Essay.docx"], prev::fl!("app-cannot-open")),
    ] {
        copy(&app, names);
        if names == &["Leaf.png"] {
            std::fs::remove_file(&paths[0]).unwrap();
        }
        app.shortcut(Action::Paste);
        wait_for(&mut app, |app| {
            app.window().active_tab().notice.as_ref() == Some(&why)
        });
        assert!(app.window().menu.is_none());
    }
}

/// The pictures for the user: `PASTE_MENU_OUT=folder`, ignored in the suite.
#[test]
#[ignore = "writes pictures of the menu for a person to look at"]
fn paste_menu_pictures() {
    let out = PathBuf::from(std::env::var_os("PASTE_MENU_OUT").expect("PASTE_MENU_OUT"));
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let shoot = |mut app: App, names: &[&str], name: &str| {
        copy(&app, names);
        paste(&mut app);
        app.pointer = mouse::Cursor::Unavailable;
        for dark in [false, true] {
            let mode = if dark { "dark" } else { "light" };
            render_with_theme(
                &mut app,
                cove_theme(dark),
                &out,
                &format!("{name}, {mode}.png"),
            );
        }
    };
    let pdf = || context_menus::handout_app(1280., 820.);
    shoot(pdf(), &["Renal essay.pdf"], "1 One PDF over a PDF");
    shoot(pdf(), &["Kidney diagram.png"], "2 One picture over a PDF");
    let several = ["Essay 1.pdf", "Essay 2.pdf", "Kidney diagram.png"];
    shoot(pdf(), &several, "3 Several files over a PDF");
    shoot(
        start_app(1280., true),
        &["Renal essay.pdf"],
        "4 One file on Start",
    );
    shoot(
        start_app(1280., true),
        &several[..2],
        "5 Two files on Start",
    );
}
