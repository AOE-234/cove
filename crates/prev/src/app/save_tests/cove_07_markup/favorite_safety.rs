//! Exercise the app's actual cross-window broadcasts, then read the PDF back.
use super::*;
use pdf_window::{Customize, FavoriteEvent as F, Message as P};
use prev_store::settings::{Favorite, FavoriteStyle, MarkupTools};

fn favorite_ink(other_window: bool) {
    let (dir, path) = fixture(&[]);
    let other = dir.path().join("other.pdf");
    std::fs::copy(&path, &other).unwrap();
    let prefs = dir.path().join("prefs.toml");
    let mut driver = Driver::new();
    driver.prev.settings_path = Some(prefs.clone());
    let blue = Favorite {
        id: 7,
        name: "Blue".into(),
        color: COBALT.channels(),
        style: FavoriteStyle::Pen { width: 3.5 },
    };
    driver.prev.settings.toolbar_favorites = vec![blue.clone()];
    let mut expected = MarkupTools {
        note_color: [30, 31, 32],
        text_size: 27.,
        ..Default::default()
    };
    driver.prev.settings.markup_tools = Some(expected);
    let first = setup(&mut driver, &path, "");
    let second = setup(&mut driver, &other, "");
    driver.send(Message::WindowFocused(first));
    send(&mut driver, first, P::Favorite(F::Use(blue.id)));
    let editor = driver.pdf(first).unwrap().viewer().unwrap();
    assert_eq!(editor.edit.tool, Tool::Draw);
    assert_eq!(editor.edit.tools.pen_color, blue.color);
    expected.pen_color = blue.color;
    if other_window {
        driver.send(Message::WindowFocused(second));
        edit(
            &mut driver,
            second,
            EditMessage::ToolSetting(ToolSetting::EraserSize(CircleSize::Large), false),
        );
        expected.eraser_size = CircleSize::Large;
        expected.pen_width = 3.5;
    } else {
        edit(
            &mut driver,
            first,
            EditMessage::ToolSetting(ToolSetting::PenWidth(5.), false),
        );
        expected.pen_width = 5.;
    }
    assert!(driver.run_until(WAIT, |d| {
        let tools = d.prev.settings.markup_tools.unwrap();
        tools.eraser_size == expected.eraser_size
            && (other_window || tools.pen_width == expected.pen_width)
    }));
    driver.send(Message::WindowFocused(first));
    sweep(&mut driver, first, (45., 63.), (130., 63.), true);
    driver.send(Message::CloseRequested(first));
    assert!(driver.run_until(WAIT, |d| d.closed.contains(&first)));
    evidence(
        &path,
        if other_window {
            "eraser.pdf"
        } else {
            "width.pdf"
        },
    );
    let marks = MupdfEngine.open(&path).unwrap().annotations(0).unwrap();
    assert_eq!(marks.len(), 1, "{marks:?}");
    assert!(matches!(marks[0].kind, Kind::Ink(_)));
    assert_eq!(
        marks[0].style.color.unwrap().channels(),
        blue.color,
        "saved ink"
    );
    assert_eq!(marks[0].style.line_width, expected.pen_width);
    assert_eq!(
        driver.pdf(second).unwrap().viewer().unwrap().edit.tools,
        expected
    );
    let loaded = Settings::load_from(&prefs).unwrap();
    assert_eq!(loaded.markup_tools, Some(expected));
    assert_eq!(loaded.toolbar_favorites, [blue]);
    assert!(
        MupdfEngine
            .open(&other)
            .unwrap()
            .annotations(0)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn favorite_ink_survives_adjusting_width() {
    favorite_ink(false);
}

#[test]
fn favorite_ink_survives_another_windows_eraser() {
    favorite_ink(true);
}

#[test]
fn unfinished_favorite_survives_both_window_focus_paths() {
    let (dir, path) = fixture(&[]);
    let other = dir.path().join("other.pdf");
    std::fs::copy(&path, &other).unwrap();
    let mut d = Driver::new();
    let first = d.open(&path);
    let second = d.open(&other);
    d.send(Message::WindowFocused(first));
    send(&mut d, first, P::Customize(Customize::Open));
    send(&mut d, first, P::Favorite(F::New));
    send(&mut d, first, P::Favorite(F::Name("In progress".into())));
    assert!(d.pdf(first).unwrap().is_typing());
    d.send(Message::WindowUnfocused(first));
    assert!(d.pdf(first).unwrap().is_typing());
    d.send(Message::WindowFocused(second));
    d.send(Message::WindowFocused(first));
    assert!(d.pdf(first).unwrap().is_typing());
    assert!(d.prev.settings.toolbar_favorites.is_empty());
    send(&mut d, first, P::Favorite(F::Save));
    assert!(d.run_until(WAIT, |d| !d.prev.settings.toolbar_favorites.is_empty()));
    assert_eq!(d.prev.settings.toolbar_favorites[0].name, "In progress");
    d.send(Message::WindowUnfocused(first));
    assert!(!d.pdf(first).unwrap().is_customizing());
}

#[test]
fn favorite_settings_reach_a_second_document_without_styling_its_draft() {
    use prev_pdf::annotation::{Font, TextMarkup};
    use prev_store::settings::{FavoriteFont, HighlightStyle};
    let (dir, path) = fixture(&[]);
    let other = dir.path().join("other.pdf");
    std::fs::copy(&path, &other).unwrap();
    let mut d = Driver::new();
    d.prev.settings_path = Some(dir.path().join("settings.toml"));
    d.prev.settings.toolbar_favorites = vec![
        Favorite {
            id: 1,
            name: "Explain".into(),
            color: COBALT.channels(),
            style: FavoriteStyle::Text {
                font: FavoriteFont::Times,
                size: 22.,
                text: "Explain why".into(),
            },
        },
        Favorite {
            id: 2,
            name: "Underline".into(),
            color: COBALT.channels(),
            style: FavoriteStyle::Highlight {
                style: HighlightStyle::Underline,
            },
        },
    ];
    let first = setup(&mut d, &path, "");
    let second = setup(&mut d, &other, "");
    edit(&mut d, second, EditMessage::SetTool(Tool::TextBox));
    click(&mut d, second, 50., 120.);
    assert!(d.run_until(WAIT, |d| {
        d.pdf(second).unwrap().viewer().unwrap().edit.text.is_some()
    }));
    enter(&mut d, second, "Existing");
    let draft = |d: &Driver| {
        let text = d
            .pdf(second)
            .unwrap()
            .viewer()
            .unwrap()
            .edit
            .text
            .as_ref()
            .unwrap();
        (text.annotation.style, text.content.text())
    };
    let before = draft(&d);
    send(&mut d, first, P::Favorite(F::Use(1)));
    assert!(d.run_until(WAIT, |d| {
        d.pdf(second)
            .unwrap()
            .viewer()
            .unwrap()
            .edit
            .tools
            .text_size
            == 22.
    }));
    assert_eq!(draft(&d), before);
    let peer = &d.pdf(second).unwrap().viewer().unwrap().edit;
    assert_eq!(peer.text_style.text_color.channels(), COBALT.channels());
    assert_eq!(peer.text_style.font, Font::Times);
    edit(
        &mut d,
        second,
        EditMessage::SetTool(Tool::Highlight(TextMarkup::Highlight)),
    );
    send(&mut d, first, P::Favorite(F::Use(2)));
    assert!(d.run_until(WAIT, |d| {
        d.pdf(second)
            .unwrap()
            .viewer()
            .unwrap()
            .edit
            .tools
            .highlight_style
            == HighlightStyle::Underline
    }));
    let peer = &d.pdf(second).unwrap().viewer().unwrap().edit;
    assert_eq!(peer.tool, Tool::Highlight(TextMarkup::Underline));
    assert_eq!(peer.tools.line_color, COBALT.channels());
    assert_eq!(
        peer.tools.highlight_color,
        MarkupTools::default().highlight_color
    );
}

#[test]
fn favorite_font_changes_keep_legacy_palettes_and_saved_layouts() {
    use prev::pdf::viewer::editing::StyleChange;
    use prev_pdf::annotation::Font;
    use prev_store::settings::FavoriteFont;
    let (dir, path) = fixture(&[]);
    let prefs = dir.path().join("settings.toml");
    std::fs::write(
        &prefs,
        r##"[reading-bar]
left = ["notes", "share"]
right = []
[markup-tools]
pen-color = "#1F5FD1"
note-color = "#030405"
text-size = 15
"##,
    )
    .unwrap();
    let settings = Settings::load_from(&prefs).unwrap();
    let layout = settings.reading_bar.clone();
    let mut d = Driver::new();
    d.prev = Prev::with_settings(settings, Some(prefs.clone()), None, None);
    let id = d.open(&path);
    assert_eq!(
        d.pdf(id).unwrap().viewer().unwrap().edit.text_style.font,
        Font::Helvetica
    );
    edit(
        &mut d,
        id,
        EditMessage::Style(StyleChange::Font(Font::Courier)),
    );
    assert!(
        d.run_until(WAIT, |d| d.prev.settings.markup_tools.unwrap().text_font
            == FavoriteFont::Courier)
    );
    let loaded = Settings::load_from(&prefs).unwrap();
    let tools = loaded.markup_tools.unwrap();
    assert_eq!(tools.text_font, FavoriteFont::Courier);
    assert_eq!(tools.text_size, 15.);
    assert_eq!(tools.pen_color, [0, 122, 255]);
    assert_eq!(tools.note_color, [3, 4, 5]);
    assert_eq!(loaded.reading_bar, layout);
    let mut restarted = Driver::new();
    restarted.prev = Prev::with_settings(loaded, Some(prefs), None, None);
    let id = restarted.open(&path);
    assert_eq!(
        restarted
            .pdf(id)
            .unwrap()
            .viewer()
            .unwrap()
            .edit
            .text_style
            .font,
        Font::Courier
    );
}
