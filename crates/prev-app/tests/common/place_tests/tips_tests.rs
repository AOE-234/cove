use super::*;

fn tips_are_open(app: &mut App) -> bool {
    label_bounds(app, &prev::fl!("tips-subtitle")).is_some()
}

fn show_tips(app: &mut App) {
    app.send_pdf(pdf_window::Message::Tips(true));
    assert!(tips_are_open(app));
}

fn key(app: &mut App, named: keyboard::key::Named, modifiers: Modifiers) {
    let task = app
        .prev
        .document_key(app.doc(), Key::Named(named), modifiers);
    app.absorb(task);
    app.settle(vec![]);
}

fn run_isolated_probe(fn_name: &str, env_var: &str) {
    let test = format!("{}::{fn_name}", module_path!().split_once("::").unwrap().1);
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &test])
        .env(env_var, "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && stdout.contains("1 passed"),
        "{stdout}"
    );
}

#[test]
fn tips_open_dismiss_zoom_copy_and_escape_order() {
    let mut app = fixture(889.);
    let more = more_spot(&mut app);
    toolbar_click(&mut app, more);
    toolbar_click_label(&mut app, "Cove Tips");
    assert!(tips_are_open(&mut app) && label_bounds(&mut app, "Page Layout").is_none());
    assert!(label_bounds(&mut app, &prev::fl!("tips-zoom")).is_some());
    assert!(label_bounds(&mut app, &prev::fl!("tips-zoom-pinch")).is_some());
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

    // Escape closes front Settings before Customize mode
    open_customizing(&mut app);
    app.shortcut(Action::Settings);
    assert!(app.window().settings_open);
    app.shortcut(Action::Escape);
    assert!(!app.window().settings_open && app.pdf().is_customizing());
    app.shortcut(Action::Escape);
    assert!(!app.pdf().is_customizing());
}

#[test]
fn tips_fit_and_scroll_to_the_last_row() {
    let mut app = fixture(889.);
    for (width, height) in [(889., 700.), (SMALLEST, 320.)] {
        app.frame(TITLE_BAR, Size::new(width, height), false);
        show_tips(&mut app);
        toolbar_click_label(&mut app, &prev::fl!("tips-more"));
        let expected_w = (width - 48.).clamp(300., 560.);
        let list = |app: &mut App| {
            app.scrollers()
                .into_iter()
                .find(|(b, _, _)| (b.width - expected_w).abs() < 1.5)
                .expect("scrolling tips list")
        };
        let (bounds, content, offset) = list(&mut app);
        let done = label_bounds(&mut app, "Done").unwrap();
        assert_eq!((offset.y, bounds.width), (0., expected_w));
        assert!(bounds.height >= 140. && bounds.x >= 24. && bounds.x + bounds.width <= width - 24.);
        if width >= 800. {
            assert!(bounds.width >= 540. && bounds.height <= 540.);
        }
        assert!(done.y >= bounds.y + bounds.height && done.y + done.height <= height - 24.);
        let before = app.offset();
        if content.height > bounds.height + 1.0 {
            key(&mut app, keyboard::key::Named::PageDown, Modifiers::empty());
            assert!(list(&mut app).2.y > 0.);
        }
        key(&mut app, keyboard::key::Named::End, Modifiers::empty());
        let end = list(&mut app).2.y;
        assert!((end - (content.height - bounds.height).max(0.)).abs() <= 0.5);
        let last = label_bounds(&mut app, &prev::fl!("tips-replaced-file-line")).unwrap();
        assert!(last.y - end >= bounds.y && last.y + last.height - end <= bounds.y + bounds.height);
        assert_eq!(app.offset(), before);
        let paper = iced::Point::new(bounds.center_x() + bounds.width / 3., bounds.y - 20.);
        for dark in [false, true] {
            let fill = if dark { [46, 43, 40] } else { [255, 255, 255] };
            assert_eq!(menu_color(&mut app, dark, paper), fill);
        }
        app.shortcut(Action::Escape);
    }
}

/// The keys shown on the row whose title is `title`, left to right.
fn row_caps(app: &mut App, title: &str) -> Vec<String> {
    let title = label_bounds(app, title).unwrap_or_else(|| panic!("no {title} row"));
    let mut caps: Vec<_> = laid_out_labels(app)
        .into_iter()
        .filter(|(_, b)| b.x > title.x + 180. && (b.center_y() - title.center_y()).abs() < 24.)
        .collect();
    caps.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
    caps.into_iter().map(|(text, _)| text).collect()
}

/// Each key is its own cap, Zoom In reads Ctrl+ + (never Ctrl+=), and the caps
/// follow shortcuts changed in Settings → Shortcuts.
#[test]
fn tips_keys_follow_live_bindings() {
    const PROBE: &str = "COVE_TIPS_BINDING_PROBE";
    let mut app = fixture(889.);
    if std::env::var_os(PROBE).is_some() {
        let keys = toml::from_str("zoom-in = \"Ctrl+Alt+Z\"\ngo-to-page = \"\"").unwrap();
        assert!(shortcuts::configure(&keys).is_empty());
        show_tips(&mut app);
        assert_eq!(
            row_caps(&mut app, &prev::fl!("tips-zoom")),
            ["Ctrl", "Alt", "Z", "Ctrl", "−"]
        );
        toolbar_click_label(&mut app, &prev::fl!("tips-more"));
        assert!(row_caps(&mut app, &prev::fl!("tips-go-to-page")).is_empty());
        return;
    }
    show_tips(&mut app);
    assert_eq!(
        row_caps(&mut app, &prev::fl!("tips-zoom")),
        ["Ctrl", "+", "Ctrl", "−"]
    );
    assert_eq!(
        row_caps(&mut app, &prev::fl!("tips-markup")),
        ["Ctrl", "Shift", "A"]
    );
    toolbar_click_label(&mut app, &prev::fl!("tips-more"));
    assert_eq!(
        row_caps(&mut app, &prev::fl!("tips-go-to-page")),
        ["Ctrl", "Alt", "G"]
    );
    assert_eq!(
        row_caps(&mut app, &prev::fl!("tips-back")),
        ["Ctrl", "[", "Ctrl", "]"]
    );
    run_isolated_probe("tips_keys_follow_live_bindings", PROBE);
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
    app.send(Message::MouseReleased(app.id));
    let source = app.pdf().path().to_owned();
    let before = std::fs::read(&source).unwrap();
    let snapshot = |a: &App| {
        let v = a.viewer();
        (
            v.current,
            v.info.page_sizes.clone(),
            v.page_count(),
            v.edit.history.labels().undo.is_some(),
            v.edit.history.labels().redo.is_some(),
        )
    };
    let bookmarks = || {
        let store = prev_store::bookmarks::default_path().unwrap();
        prev_store::bookmarks::BookmarkStore::load_from(&store)
            .get(&source)
            .to_vec()
    };
    let (original_bookmarks, original) = (bookmarks(), snapshot(&app));
    show_tips(&mut app);
    for action in [
        Action::RotateLeft,
        Action::ToggleBookmark,
        Action::Undo,
        Action::NextPage,
    ] {
        app.shortcut(action);
    }
    key(&mut app, keyboard::key::Named::Backspace, Modifiers::CTRL);
    key(&mut app, keyboard::key::Named::Delete, Modifiers::empty());
    finish(&mut app);
    assert_eq!(
        (snapshot(&app), bookmarks()),
        (original, original_bookmarks)
    );
    assert_eq!(std::fs::read(&source).unwrap(), before);
    assert!(tips_are_open(&mut app));
    app.shortcut(Action::Escape);
    assert!(!tips_are_open(&mut app));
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
            let (before_zoom, before_page, before_sizes) = (
                app.viewer().layout.zoom,
                app.viewer().current,
                app.viewer().info.page_sizes.clone(),
            );
            let sidebar = bar_spot(&mut app, |m| {
                matches!(m, pdf_window::Message::ShowSidebar(_))
            });
            open_customizing(&mut app);
            toolbar_click(&mut app, sidebar);
            app.shortcut(action);
            finish(&mut app);
            let saved = app.pdf().reading_bar_layout().to_settings().unwrap();
            assert_eq!(&saved.left[..2], ["back", "sidebar"], "{key_name}");
            assert_eq!(
                (app.viewer().layout.zoom, app.viewer().current),
                (before_zoom, before_page)
            );
            assert_eq!(app.viewer().info.page_sizes, before_sizes);
            assert_eq!(std::fs::read(&source).unwrap(), before_bytes);

            toolbar_click_label(&mut app, "Done");
            assert!(!app.pdf().is_customizing());
            app.shortcut(action);
            finish(&mut app);
            match action {
                Action::ZoomIn => assert!(app.viewer().layout.zoom > before_zoom),
                Action::NextPage => assert_eq!(app.viewer().current, before_page + 1),
                Action::RotateRight => assert_ne!(app.viewer().info.page_sizes, before_sizes),
                _ => unreachable!(),
            }
        }
        return;
    }
    run_isolated_probe(
        "remapped_right_arrow_rearranges_selected_tool_without_changing_document",
        PROBE,
    );
}
