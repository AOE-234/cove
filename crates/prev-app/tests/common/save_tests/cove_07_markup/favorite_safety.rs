//! Exercise the app's actual cross-window broadcasts, then read the PDF back.
use super::*;
use pdf_window::{Customize, FavoriteEvent as F, Message as P};
use prev_store::settings::{Favorite, FavoriteStyle, MarkupTools};

#[test]
fn favorite_ink_survives_width_change_and_other_window_eraser() {
    for other_window in [false, true] {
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
        let (first, second) = (
            setup(&mut driver, &path, ""),
            setup(&mut driver, &other, ""),
        );
        driver.send(Message::WindowFocused(first));
        send(&mut driver, first, P::Favorite(F::Use(blue.id)));
        assert_eq!(
            (
                driver.viewer(first).edit.tool,
                driver.viewer(first).edit.tools.pen_color
            ),
            (Tool::Draw, blue.color)
        );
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
        driver.close_and_wait(first, WAIT);
        let marks = MupdfEngine.open(&path).unwrap().annotations(0).unwrap();
        assert!(marks.len() == 1 && matches!(marks[0].kind, Kind::Ink(_)));
        assert_eq!(
            (
                marks[0].style.color.unwrap().channels(),
                marks[0].style.line_width
            ),
            (blue.color, expected.pen_width)
        );
        assert_eq!(driver.viewer(second).edit.tools, expected);
        driver.prev.drain_preferences();
        let loaded = Settings::load_from(&prefs).unwrap();
        assert_eq!(
            (loaded.markup_tools, loaded.toolbar_favorites),
            (Some(expected), vec![blue])
        );
        assert!(
            MupdfEngine
                .open(&other)
                .unwrap()
                .annotations(0)
                .unwrap()
                .is_empty()
        );
    }
}

#[test]
fn unfinished_favorite_cross_window_broadcast_and_font_persistence() {
    use prev::pdf::viewer::editing::StyleChange;
    use prev_pdf::annotation::{Font, TextMarkup};
    use prev_store::settings::{FavoriteFont, HighlightStyle};

    // 1. Unfinished favorite survives unfocus and window focus switches.
    let (dir, path) = fixture(&[]);
    let other = dir.path().join("other.pdf");
    std::fs::copy(&path, &other).unwrap();
    let (mut d, first) = Driver::new().with_file(&path);
    let second = d.open(&other);
    d.send(Message::WindowFocused(first));
    send(&mut d, first, P::Customize(Customize::Open));
    send(&mut d, first, P::Favorite(F::New));
    send(&mut d, first, P::Favorite(F::Name("In progress".into())));
    assert!(d.pdf(first).unwrap().is_typing());
    for msg in [
        Message::WindowUnfocused(first),
        Message::WindowFocused(second),
        Message::WindowFocused(first),
    ] {
        d.send(msg);
    }
    assert!(d.pdf(first).unwrap().is_typing() && d.prev.settings.toolbar_favorites.is_empty());
    send(&mut d, first, P::Favorite(F::Save));
    assert!(d.run_until(WAIT, |d| !d.prev.settings.toolbar_favorites.is_empty()));
    assert_eq!(d.prev.settings.toolbar_favorites[0].name, "In progress");
    d.send(Message::WindowUnfocused(first));
    assert!(!d.pdf(first).unwrap().is_customizing());

    // 2. Favorite settings reach a second document without restyling an active draft.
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
    let (first, second) = (setup(&mut d, &path, ""), setup(&mut d, &other, ""));
    edit(&mut d, second, EditMessage::SetTool(Tool::TextBox));
    click(&mut d, second, 50., 120.);
    assert!(d.run_until(WAIT, |d| d.viewer(second).edit.text.is_some()));
    enter(&mut d, second, "Existing");
    let draft = |d: &Driver| {
        let t = d.viewer(second).edit.text.as_ref().unwrap();
        (t.annotation.style, t.content.text())
    };
    let before = draft(&d);
    send(&mut d, first, P::Favorite(F::Use(1)));
    assert!(d.run_until(WAIT, |d| d.viewer(second).edit.tools.text_size == 22.));
    assert_eq!(draft(&d), before);
    let peer = &d.viewer(second).edit;
    assert_eq!(
        (peer.text_style.text_color.channels(), peer.text_style.font),
        (COBALT.channels(), Font::Times)
    );
    edit(
        &mut d,
        second,
        EditMessage::SetTool(Tool::Highlight(TextMarkup::Highlight)),
    );
    send(&mut d, first, P::Favorite(F::Use(2)));
    assert!(
        d.run_until(WAIT, |d| d.viewer(second).edit.tools.highlight_style
            == HighlightStyle::Underline)
    );
    let peer = &d.viewer(second).edit;
    assert_eq!(
        (peer.tool, peer.tools.line_color, peer.tools.highlight_color),
        (
            Tool::Highlight(TextMarkup::Underline),
            COBALT.channels(),
            MarkupTools::default().highlight_color
        )
    );

    // 3. Font changes preserve legacy palettes and saved toolbar layouts across restarts.
    let prefs = dir.path().join("legacy.toml");
    std::fs::write(
        &prefs,
        "[reading-bar]\nleft = [\"notes\", \"share\"]\nright = []\n[markup-tools]\npen-color = \"#1F5FD1\"\nnote-color = \"#030405\"\ntext-size = 15\n",
    )
    .unwrap();
    let settings = Settings::load_from(&prefs).unwrap();
    let layout = settings.reading_bar.clone();
    let mut d = Driver::new();
    d.prev = Prev::with_settings(settings, Some(prefs.clone()), None);
    let id = d.open(&path);
    assert_eq!(d.viewer(id).edit.text_style.font, Font::Helvetica);
    edit(
        &mut d,
        id,
        EditMessage::Style(StyleChange::Font(Font::Courier)),
    );
    assert!(
        d.run_until(WAIT, |d| d.prev.settings.markup_tools.unwrap().text_font
            == FavoriteFont::Courier)
    );
    d.prev.drain_preferences();
    let loaded = Settings::load_from(&prefs).unwrap();
    let tools = loaded.markup_tools.unwrap();
    assert_eq!(
        (
            tools.text_font,
            tools.text_size,
            tools.pen_color,
            tools.note_color,
            &loaded.reading_bar
        ),
        (
            FavoriteFont::Courier,
            15.,
            [0x1F, 0x5F, 0xD1],
            [3, 4, 5],
            &layout
        )
    );
    let mut restarted = Driver::new();
    restarted.prev = Prev::with_settings(loaded, Some(prefs), None);
    let id = restarted.open(&path);
    assert_eq!(restarted.viewer(id).edit.text_style.font, Font::Courier);
}
