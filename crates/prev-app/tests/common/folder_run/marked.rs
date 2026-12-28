use super::*;
use prev_app::shortcuts::ToolKey;

#[test]
fn a_marked_picture_is_named_for_what_it_is() {
    let _guard = options();
    for (name, bytes, says) in [
        (
            "1.png",
            ImageFixture::png(320, 240, [190, 90, 50, 255]),
            "photo",
        ),
        (
            "1.svg",
            ImageFixture::svg(false).into_bytes(),
            "SVG drawing",
        ),
    ] {
        let mut app = class(&[(name, bytes), ("2.md", b"# Next".to_vec())], &[]);
        mark(&mut app);
        step(&mut app, true);
        assert!(settle_for(&mut app, Duration::from_secs(5), |app| app
            .window()
            .active_tab()
            .notice
            .is_some()));
        let notice = app.window().active_tab().notice.clone().unwrap();
        assert!(notice.contains(says), "{name}: {notice}");
        assert_eq!(at(&app), name);
    }
}

fn mark(app: &mut App) {
    app.shortcut(Command::Tool(ToolKey::Pen));
    reading::finish(app);
    let ready = |app: &mut App| {
        let Content::Document(d) = &app.window().active_tab().content else {
            return false;
        };
        d.images.as_ref().unwrap().markup_ready_shown()
    };
    assert!(settle_for(app, Duration::from_secs(10), ready));
    let (from, to) = (Point::new(460., 330.), Point::new(560., 380.));
    prev_test_kit::formats::drag(app, from, to);
    let marked = |app: &mut App| {
        let Content::Document(d) = &app.window().active_tab().content else {
            return false;
        };
        d.images.as_ref().unwrap().has_unexported_markup()
    };
    assert!(settle_for(app, Duration::from_secs(10), marked));
}

#[test]
fn a_picture_or_markdown_file_shows_one_sheet_at_a_time() {
    let _guard = options();
    let sheets = |app: &mut App| {
        [
            prev_app::fl!("export-format"),
            prev_app::fl!("image-close-title"),
            "Save a marked-up copy?".into(),
            prev_app::fl!("tips-subtitle"),
        ]
        .iter()
        .filter(|&title| label_bounds(app, title).is_some())
        .count()
    };
    for (name, bytes) in [
        ("1.png", ImageFixture::png(320, 240, [190, 90, 50, 255])),
        ("1.svg", ImageFixture::svg(false).into_bytes()),
    ] {
        let mut app = class(&[(name, bytes)], &[]);
        mark(&mut app);
        app.shortcut(Command::Export);
        app.settle(vec![]);
        assert_eq!(sheets(&mut app), 1, "{name}: Export");
        app.shortcut(Command::CloseWindow);
        app.settle(vec![]);
        assert!(!shows(&mut app, &prev_app::fl!("export-format")), "{name}");
        assert_eq!(sheets(&mut app), 1, "{name}: closing over Export");
        app.shortcut(Command::Escape);
        app.settle(vec![]);
        assert_eq!(sheets(&mut app), 0, "{name}: Escape leaves nothing behind");
        app.send_image(Img::Tips(true));
        app.shortcut(Command::Export);
        app.settle(vec![]);
        assert_eq!(sheets(&mut app), 1, "{name}: Export over Cove Tips");
    }
    let mut app = class(&[("1.md", b"# Work\n\nText".to_vec())], &[]);
    // The folder's bar is there before the note's text is read.
    let read = |app: &mut App| {
        let Content::Document(d) = &app.window().active_tab().content else {
            return false;
        };
        d.markdown.as_ref().is_some_and(|note| note.has_content())
    };
    assert!(settle_for(&mut app, Duration::from_secs(10), read));
    app.shortcut(Command::Tips);
    app.shortcut(Command::Export);
    app.settle(vec![]);
    assert_eq!(sheets(&mut app), 1, "Markdown: Export over Cove Tips");
}
