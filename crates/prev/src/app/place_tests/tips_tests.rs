use super::*;

fn tips_are_open(app: &mut App) -> bool {
    label_bounds(app, &prev::fl!("tips-subtitle")).is_some()
}

fn show_tips(app: &mut App) {
    app.deliver(vec![Message::Pdf(
        app.doc(),
        pdf_window::Message::Tips(true),
    )]);
    app.settle(vec![]);
    assert!(tips_are_open(app));
}

fn key(app: &mut App, named: keyboard::key::Named, modifiers: Modifiers) {
    let task = app
        .prev
        .document_key(app.doc(), Key::Named(named), modifiers);
    app.absorb(task);
    app.settle(vec![]);
}

#[test]
fn tips_open_from_more_and_close_with_each_dismissal() {
    let mut app = fixture(889.);
    toolbar_click(&mut app, iced::Point::new(868., 27.));
    toolbar_click_label(&mut app, "Cove Tips");
    assert!(tips_are_open(&mut app));
    assert!(label_bounds(&mut app, "Page layout").is_none());
    let subtitle = label_bounds(&mut app, &prev::fl!("tips-subtitle")).unwrap();
    toolbar_click(&mut app, subtitle.center());
    assert!(tips_are_open(&mut app));
    app.shortcut(Action::Escape);
    assert!(!tips_are_open(&mut app));

    show_tips(&mut app);
    app.shortcut(Action::Find);
    assert!(!app.pdf().search_focused());
    key(&mut app, keyboard::key::Named::Enter, Modifiers::empty());
    assert!(!tips_are_open(&mut app));

    show_tips(&mut app);
    toolbar_click_label(&mut app, "Done");
    assert!(!tips_are_open(&mut app));
    show_tips(&mut app);
    toolbar_click(&mut app, iced::Point::new(30., 85.));
    assert!(!tips_are_open(&mut app));
}

#[test]
fn tips_fit_and_scroll_to_the_last_row() {
    let mut app = fixture(889.);
    for (width, height) in [(889., 700.), (420., 320.)] {
        app.frame(TITLE_BAR, Size::new(width, height), false);
        show_tips(&mut app);
        let expected_w = (width - 48.).clamp(300., 560.);
        let list = |app: &mut App| {
            app.scrollers()
                .into_iter()
                .find(|(bounds, _, _)| (bounds.width - expected_w).abs() < 1.5)
                .expect("scrolling tips between the header and footer")
        };
        let (bounds, content, offset) = list(&mut app);
        let done = label_bounds(&mut app, "Done").unwrap();
        assert_eq!(offset.y, 0.);
        assert_eq!(bounds.width, expected_w);
        assert!(bounds.height >= 140.);
        assert!(bounds.x >= 24. && bounds.x + bounds.width <= width - 24.);
        // Wide windows show a single-column wider 560 pt card with breathing room top and bottom.
        if width >= 800. {
            assert!(
                bounds.width >= 540.,
                "wide tips card should use wider single-column width: {}",
                bounds.width
            );
            assert!(
                bounds.height <= 540.,
                "wide tips card should stay comfortably inside window height: {}",
                bounds.height
            );
        }
        assert!(done.y >= bounds.y + bounds.height);
        assert!(done.y + done.height <= height - 24.);
        let before = app.offset();
        if content.height > bounds.height + 1.0 {
            key(&mut app, keyboard::key::Named::PageDown, Modifiers::empty());
            assert!(list(&mut app).2.y > 0.);
        }
        key(&mut app, keyboard::key::Named::End, Modifiers::empty());
        let end = list(&mut app).2.y;
        let expected_end = (content.height - bounds.height).max(0.);
        assert!(
            (end - expected_end).abs() <= 0.5,
            "{end} vs expected {expected_end} (bounds {} content {})",
            bounds.height,
            content.height
        );
        let last = label_bounds(&mut app, &prev::fl!("tips-replaced-file-body")).unwrap();
        assert!(last.y - end >= bounds.y);
        assert!(last.y + last.height - end <= bounds.y + bounds.height);
        assert_eq!(app.offset(), before);
        // Sample inside the header throughout its opening animation.
        let paper = iced::Point::new(bounds.center_x() + bounds.width / 3., bounds.y - 20.);
        for dark in [false, true] {
            let fill = if dark { [46, 43, 40] } else { [255, 255, 255] };
            assert_eq!(menu_color(&mut app, dark, paper), fill);
        }
        app.shortcut(Action::Escape);
    }
}

#[test]
fn tips_keys_follow_live_bindings() {
    const PROBE: &str = "COVE_TIPS_BINDING_PROBE";
    let mut app = fixture(889.);
    if std::env::var_os(PROBE).is_some() {
        let keys = toml::from_str("go-to-page = \"\"").unwrap();
        assert!(shortcuts::configure(&keys).is_empty());
        show_tips(&mut app);
        assert!(shortcuts::label(Action::GoToPage).is_none());
        assert!(label_bounds(&mut app, "⌥⌘G").is_none());
        assert!(label_bounds(&mut app, "Jump to a page").is_some());
        return;
    }
    show_tips(&mut app);
    for action in [
        Action::GoToPage,
        Action::Back,
        Action::Forward,
        Action::ToggleBookmark,
        Action::Thumbnails,
    ] {
        assert!(label_bounds(&mut app, &shortcuts::label(action).unwrap()).is_some());
    }
    // Change the process-wide key map in a disposable test process.
    let test = format!(
        "{}::tips_keys_follow_live_bindings",
        module_path!().split_once("::").unwrap().1
    );
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &test])
        .env(PROBE, "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "{stdout}"
    );
}

#[test]
fn page_commands_do_nothing_under_tips() {
    let mut app = fixture(889.);
    app.shortcut(Action::Thumbnails);
    let y = (65..700)
        .step_by(8)
        .find(|&y| {
            click_at(&mut app, 80., y as f32)
                .iter()
                .any(|m| matches!(m, pdf_window::Message::ThumbnailPressed(0)))
        })
        .unwrap();
    toolbar_click(&mut app, iced::Point::new(80., y as f32));
    app.deliver(vec![Message::MouseReleased(app.id)]);
    app.settle(vec![]);
    let source = app.pdf().path().to_owned();
    let before = std::fs::read(&source).unwrap();
    let snapshot = |app: &App| {
        let viewer = app.pdf().viewer().unwrap();
        (
            viewer.current,
            viewer.info.page_sizes.clone(),
            viewer.page_count(),
            viewer.edit.history.can_undo(),
            viewer.edit.history.can_redo(),
        )
    };
    let bookmarks = || {
        let store = prev_store::bookmarks::default_path().unwrap();
        prev_store::bookmarks::BookmarkStore::load_from(&store)
            .get(&source)
            .to_vec()
    };
    let original_bookmarks = bookmarks();
    let original = snapshot(&app);
    show_tips(&mut app);
    for action in [
        Action::RotateLeft,
        Action::ToggleBookmark,
        Action::Undo,
        Action::NextPage,
    ] {
        app.shortcut(action);
    }
    key(&mut app, keyboard::key::Named::Backspace, Modifiers::LOGO);
    key(&mut app, keyboard::key::Named::Delete, Modifiers::empty());
    finish(&mut app);
    assert_eq!(snapshot(&app), original);
    assert_eq!(bookmarks(), original_bookmarks);
    assert_eq!(std::fs::read(&source).unwrap(), before);
    assert!(tips_are_open(&mut app));
    app.shortcut(Action::Escape);
    assert!(!tips_are_open(&mut app));
}

#[test]
fn escape_closes_front_settings_before_customizing() {
    let mut app = fixture(889.);
    open_customizing(&mut app);
    app.shortcut(Action::Settings);
    assert!(app.prev.windows[&app.id].settings_open);
    app.shortcut(Action::Escape);
    assert!(!app.prev.windows[&app.id].settings_open);
    assert!(app.pdf().is_customizing());
    app.shortcut(Action::Escape);
    assert!(!app.pdf().is_customizing());
}

#[test]
fn remapped_right_arrow_rearranges_selected_tool_without_changing_document() {
    const PROBE: &str = "PREV_CUSTOMIZE_ARROW_PROBE";
    if std::env::var_os(PROBE).is_some() {
        for (key_name, action) in [
            ("zoom-in", Action::ZoomIn),
            ("next-page", Action::NextPage),
            ("rotate-right", Action::RotateRight),
        ] {
            let mut table = toml::Table::new();
            table.insert(key_name.into(), toml::Value::String("Right".into()));
            assert!(shortcuts::configure(&table).is_empty());

            let mut app = fixture(889.);
            let source = app.pdf().path().to_owned();
            let before_bytes = std::fs::read(&source).unwrap();
            let before_zoom = app.pdf().viewer().unwrap().layout.zoom;
            let before_page = app.pdf().viewer().unwrap().current;
            let before_sizes = app.pdf().viewer().unwrap().info.page_sizes.clone();

            open_customizing(&mut app);
            // Select Sidebar (first tool in the left zone) and press the
            // remapped menu action bound to bare Right.
            toolbar_click(&mut app, iced::Point::new(98., 27.));
            app.shortcut(action);
            finish(&mut app);

            let saved = app.pdf().reading_bar_layout().to_settings().unwrap();
            assert_eq!(
                &saved.left[..2],
                ["back", "sidebar"],
                "{key_name}: bare Right should move the selected Sidebar tool right"
            );
            assert_eq!(app.pdf().viewer().unwrap().layout.zoom, before_zoom);
            assert_eq!(app.pdf().viewer().unwrap().current, before_page);
            assert_eq!(app.pdf().viewer().unwrap().info.page_sizes, before_sizes);
            assert_eq!(std::fs::read(&source).unwrap(), before_bytes);

            // Exit customization via Done and confirm the remapped action works again.
            toolbar_click_label(&mut app, "Done");
            assert!(!app.pdf().is_customizing());
            app.shortcut(action);
            finish(&mut app);
            match action {
                Action::ZoomIn => assert!(app.pdf().viewer().unwrap().layout.zoom > before_zoom),
                Action::NextPage => {
                    assert_eq!(app.pdf().viewer().unwrap().current, before_page + 1)
                }
                Action::RotateRight => {
                    assert_ne!(app.pdf().viewer().unwrap().info.page_sizes, before_sizes)
                }
                _ => unreachable!(),
            }
        }
        return;
    }
    let test = format!(
        "{}::remapped_right_arrow_rearranges_selected_tool_without_changing_document",
        module_path!().split_once("::").unwrap().1
    );
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &test])
        .env(PROBE, "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "{stdout}"
    );
}

#[test]
fn package_a_zoom_tip_names_all_three_ways_to_zoom() {
    let mut app = fixture(889.);
    show_tips(&mut app);
    assert!(label_bounds(&mut app, "Zoom smoothly").is_some());
    let text = "Pinch on the trackpad, hold ⌘ and scroll with your mouse, or press ⌘+ and ⌘− to zoom. Press ⌘0 for actual size.";
    assert!(label_bounds(&mut app, text).is_some());
}
