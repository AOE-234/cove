use super::*;
use iced::keyboard::key::Named;
use prev::pdf::markup::Tool;

fn letter(app: &mut App, letter: &str, modifiers: Modifiers) {
    strike(app, Key::Character(letter.into()), modifiers);
}

fn named(app: &mut App, key: Named) {
    strike(app, Key::Named(key), Modifiers::empty());
}

#[test]
fn ui_invariant_a_number_of_two_digits_typed_after_the_shortcut_goes_to_that_page() {
    let mut app = fifty_two_pages();
    app.held = Some(Held::new());
    letter(&mut app, "g", Modifiers::COMMAND | Modifiers::ALT);
    letter(&mut app, "5", Modifiers::empty());
    letter(&mut app, "2", Modifiers::empty());
    named(&mut app, Named::Enter);
    finish(&mut app);
    assert_eq!(app.viewer().current, 51);
    assert!(!app.prev.blocks_shortcut_input(app.id));
}

#[test]
fn ui_invariant_find_and_tab_end_a_page_number_that_was_being_typed() {
    for away in ["find", "tab"] {
        let mut app = fixture(1100.);
        letter(&mut app, "g", Modifiers::COMMAND | Modifiers::ALT);
        letter(&mut app, "3", Modifiers::empty());
        assert!(app.prev.blocks_shortcut_input(app.id), "{away}");
        if away == "find" {
            letter(&mut app, "f", Modifiers::COMMAND);
            letter(&mut app, "a", Modifiers::empty());
            assert_eq!(query(&app), "a");
            named(&mut app, Named::Escape);
            named(&mut app, Named::Escape);
        } else {
            named(&mut app, Named::Tab);
            app.operate(&mut iced::advanced::widget::operation::focusable::unfocus());
            app.settle(vec![]);
        }
        assert!(!app.prev.blocks_shortcut_input(app.id), "{away}");
        letter(&mut app, "p", Modifiers::empty());
        assert_eq!(app.viewer().edit.tool, Tool::Draw, "{away}");
    }
}

#[test]
fn ui_invariant_one_key_reaches_the_question_and_not_the_photo_behind_it() {
    let mut app = photo_folder();
    app.held = Some(Held::new());
    let doc = app.doc();
    let shown = |app: &mut App| {
        let images = app.prev.images_mut(doc).unwrap();
        images.current_path().to_owned()
    };
    let first = shown(&mut app);
    app.prev.images_mut(doc).unwrap().ask_unsaved();
    app.settle(vec![]);
    named(&mut app, Named::ArrowRight);
    letter(&mut app, "r", Modifiers::COMMAND);
    assert_eq!(shown(&mut app), first);
    assert!(app.prev.blocks_shortcut_input(app.id));
    named(&mut app, Named::Escape);
    finish(&mut app);
    assert!(!app.prev.blocks_shortcut_input(app.id));
    let images = app.prev.images_mut(doc).unwrap();
    assert_eq!(images.save_state(), prev::saving::SaveState::Saved);
    named(&mut app, Named::ArrowRight);
    finish(&mut app);
    assert_ne!(shown(&mut app), first);
}

fn names_on_hover(app: &mut App, points: impl IntoIterator<Item = iced::Point>) -> Vec<String> {
    app.pointer = mouse::Cursor::Unavailable;
    app.settle(vec![]);
    let still = every_label(app);
    let mut names = vec![];
    for at in points {
        hover_until_tip(app, at);
        names.extend(every_label(app).into_iter().filter(|l| !still.contains(l)));
    }
    names
}

fn along(app: &App, y: f32) -> impl Iterator<Item = iced::Point> + use<> {
    (90..app.size.width as u32 - 10)
        .step_by(20)
        .map(move |x| iced::Point::new(x as f32, y))
}

#[test]
fn ui_invariant_an_open_menu_hides_the_names_of_the_photo_bar_below_it() {
    let mut app = photo_app(1100.);
    let bar = along(&app, 27.);
    assert!(!names_on_hover(&mut app, bar).is_empty());
    app.send_image(I::ToggleOverflow);
    let bar = along(&app, 27.);
    assert_eq!(names_on_hover(&mut app, bar), Vec::<String>::new());
    assert!(app.prev.blocks_shortcut_input(app.id), "still open");
}

#[test]
fn ui_invariant_open_pen_options_hide_the_names_of_the_row_but_keep_their_own() {
    use pdf_window::Menu;
    use prev_store::settings::MarkupItem;
    let mut photo = photo_app(1300.);
    photo.send_image(I::ToggleMarkup);
    finish(&mut photo);
    let mut pdf = fixture(1300.);
    pdf.send_pdf(P::ToggleMarkupBar);
    finish(&mut pdf);
    for (mut app, marks) in [(pdf, None), (photo, Some(0))] {
        let row = label_bounds(&mut app, "Pen").unwrap().center_y();
        let points = along(&app, row);
        assert!(!names_on_hover(&mut app, points).is_empty());
        let open = P::MarkupOption(MarkupItem::Pen, Menu::PenOptions, false);
        match marks {
            Some(index) => app.send_image(I::Markup(index, open)),
            None => app.send_pdf(open),
        }
        app.settle(vec![]);
        let points = along(&app, row);
        assert_eq!(names_on_hover(&mut app, points), Vec::<String>::new());
        let bold = label_bounds(&mut app, "Bold").expect("still open").center();
        let own = names_on_hover(&mut app, [bold]);
        assert!(own.iter().any(|name| name.ends_with(" pt")), "{own:?}");
    }
}
