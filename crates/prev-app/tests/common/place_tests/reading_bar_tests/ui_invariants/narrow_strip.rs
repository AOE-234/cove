use super::*;

const BESIDE: iced::Point = iced::Point::new(400., 360.);

fn strip_over(mut app: App, name: &str, source: image_window::Source) -> App {
    let id = app.doc();
    let first = app.prev.images_mut(id).unwrap().current_path().to_owned();
    let next = first.with_file_name(name);
    std::fs::copy(first, &next).unwrap();
    let add = app
        .prev
        .with_images(id, |images| images.add_photo(1, next, source));
    app.absorb(add);
    app.shortcut(Action::HideSidebar);
    app.frame(TITLE_BAR, Size::new(540., 720.), false);
    finish(&mut app);
    assert!(!strip(&mut app));
    app
}

fn photos() -> App {
    let png = image_window::Source::Raster(prev_image::ImageFormat::Png);
    strip_over(photo_app(540.), "Next.png", png)
}

fn drawings() -> App {
    strip_over(svg_app(540.), "Next.svg", image_window::Source::Svg)
}

fn strip(app: &mut App) -> bool {
    let id = app.doc();
    app.prev.images_mut(id).unwrap().filmstrip_shown()
}

fn open_strip(app: &mut App) {
    app.send_image(I::ToggleSidebar);
    app.settle(vec![]);
    assert!(strip(app));
}

fn place(app: &mut App) -> (f32, f32, f32, f32) {
    let id = app.doc();
    app.prev.images_mut(id).unwrap().view_rect()
}

fn drag_from(app: &mut App, at: iced::Point) -> Vec<Message> {
    move_pointer(app, at);
    let mut sent = app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    sent.extend(move_pointer(app, at + iced::Vector::new(40., 30.)));
    sent.extend(app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left)));
    sent
}

fn a_press_beside_only_closes(mut app: App) {
    let check = |app: &mut App, tool: &str| {
        open_strip(app);
        let before = place(app);
        let sent = drag_from(app, BESIDE);
        assert!(
            matches!(sent.as_slice(), [Message::Image(_, I::ToggleSidebar)]),
            "{tool}: {sent:?}"
        );
        assert!(!strip(app), "{tool}");
        assert_eq!(place(app), before, "{tool}");
    };
    app.send_image(I::ZoomTo(6.));
    app.settle(vec![]);
    check(&mut app, "no tool");
    app.shortcut(Action::Pointer(true));
    check(&mut app, "Hand");
    app.shortcut(Action::Pointer(false));
    if app.prev.menu_state().crop {
        app.shortcut(Action::Crop);
        check(&mut app, "Crop");
        app.shortcut(Action::Escape);
    }
    app.send_image(I::ToggleMarkup);
    finish(&mut app);
    app.shortcut(Action::Tool(prev::shortcuts::ToolKey::Pen));
    finish(&mut app);
    check(&mut app, "Pen");
}

#[test]
fn a_press_beside_the_narrow_photo_strip_only_closes_it() {
    a_press_beside_only_closes(photos());
}

#[test]
fn a_press_beside_the_narrow_drawing_strip_only_closes_it() {
    a_press_beside_only_closes(drawings());
}

fn the_menu_shows_the_strip(mut app: App) {
    let wide = |app: &mut App| {
        let id = app.doc();
        app.prev.images_mut(id).unwrap().sidebar_shown()
    };
    assert!(!wide(&mut app));
    app.shortcut(Action::Thumbnails);
    assert!(strip(&mut app) && !wide(&mut app));
}

#[test]
fn thumbnails_shows_the_narrow_photo_strip() {
    the_menu_shows_the_strip(photos());
}

#[test]
fn thumbnails_shows_the_narrow_drawing_strip() {
    the_menu_shows_the_strip(drawings());
}

fn escape_closes_the_strip(mut app: App) {
    app.frame(TITLE_BAR, Size::new(1100., 720.), false);
    app.settle(vec![]);
    app.shortcut(Action::Thumbnails);
    assert!(strip(&mut app));
    toolbar_click(&mut app, BESIDE);
    dispatch_real_escape(&mut app);
    assert!(strip(&mut app), "beside the picture when wide");
    app.frame(TITLE_BAR, Size::new(540., 720.), false);
    app.settle(vec![]);
    open_strip(&mut app);
    dispatch_real_escape(&mut app);
    assert!(!strip(&mut app));
    app.frame(TITLE_BAR, Size::new(1100., 720.), false);
    app.settle(vec![]);
    assert!(strip(&mut app), "the wide choice is kept");
}

#[test]
fn escape_closes_the_narrow_photo_strip() {
    escape_closes_the_strip(photos());
}

#[test]
fn escape_closes_the_narrow_drawing_strip() {
    escape_closes_the_strip(drawings());
}

fn the_strip_and_the_picture_keep_their_own_input(mut app: App) {
    app.send_image(I::ZoomTo(6.));
    app.shortcut(Action::Pointer(true));
    open_strip(&mut app);
    let before = place(&mut app);
    drag_from(&mut app, iced::Point::new(60., 690.));
    assert!(strip(&mut app));
    assert_eq!(place(&mut app), before);
    move_pointer(&mut app, BESIDE);
    app.mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x: 0., y: -40. },
    });
    assert_ne!(place(&mut app), before);
    let mut sent = app.mouse(mouse::Event::ButtonPressed(mouse::Button::Right));
    sent.extend(app.mouse(mouse::Event::ButtonReleased(mouse::Button::Right)));
    assert!(
        sent.iter()
            .any(|m| matches!(m, Message::Image(_, I::Context(Some(_))))),
        "{sent:?}"
    );
    app.send_image(I::Context(None));
    assert!(strip(&mut app));
    let id = app.doc();
    let next = label_bounds(&mut app, "Next").unwrap().center();
    toolbar_click(&mut app, next);
    assert_eq!(app.prev.images_mut(id).unwrap().current_index(), 1);
}

#[test]
fn a_narrow_strip_leaves_scrolling_and_its_own_rows_alone() {
    the_strip_and_the_picture_keep_their_own_input(photos());
    the_strip_and_the_picture_keep_their_own_input(drawings());
}

#[test]
fn a_press_beside_the_narrow_contents_only_closes_them() {
    load_ui_fonts();
    let mut app = App::open_with(
        "Field Notes.md",
        |path| {
            let words = "Reeds and sedges line the channel. ".repeat(12);
            let link = "Reeds and sedges line the channel. ".repeat(8);
            let text = format!("# Marsh\n\n{words}\n\n[{link}](#dunes)\n\n## Dunes\n\nSand.\n");
            std::fs::write(path, text).unwrap();
        },
        held,
    );
    app.frame(TITLE_BAR, Size::new(540., 720.), false);
    finish(&mut app);
    let id = app.doc();
    let shown = |app: &mut App| app.prev.markdown_mut(id).unwrap().sidebar_shown();
    let mut find = |wanted: mouse::Interaction| {
        (60..700)
            .map(|y| iced::Point::new(400., y as f32))
            .find(|&at| {
                move_pointer(&mut app, at);
                reading_cursor(&mut app) == wanted
            })
            .unwrap()
            + iced::Vector::new(0., 4.)
    };
    let (word, link) = (
        find(mouse::Interaction::Text),
        find(mouse::Interaction::Alias),
    );
    let mut failures = Vec::new();
    for hand in [false, true] {
        app.shortcut(Action::Pointer(hand));
        for (name, at) in [
            ("word", word),
            ("link", link),
            ("blank", iced::Point::new(400., 700.)),
        ] {
            for results in [false, true] {
                if results {
                    app.shortcut(Action::ShowAllResults);
                    type_text_in_app(&mut app, "sedges");
                } else {
                    app.send_markdown(M::Outline);
                }
                finish(&mut app);
                assert!(shown(&mut app));
                let sent = drag_from(&mut app, at);
                let rest: Vec<_> = sent
                    .iter()
                    .filter(|m| !matches!(m, Message::Markdown(_, M::FoldFind)))
                    .collect();
                let only = matches!(rest.as_slice(), [Message::Markdown(_, M::Outline)]);
                if !only || shown(&mut app) {
                    failures.push(format!("{name} hand={hand} results={results}: {sent:?}"));
                }
                app.shortcut(Action::HideSidebar);
                app.send_markdown(M::DismissSearch);
                finish(&mut app);
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
