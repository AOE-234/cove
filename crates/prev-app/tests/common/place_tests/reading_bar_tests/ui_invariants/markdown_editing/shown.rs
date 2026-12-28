use super::*;

/// The top line of the page is dragged over from its left end.
fn drag_first_line(app: &mut App) -> Option<String> {
    app.pointer = mouse::Cursor::Unavailable;
    let image = image_of(app, &cove_theme(false));
    let dark = |x, y| image.get_pixel(x, y).0[..3].iter().all(|c| *c < 120);
    let y = (130..image.height()).find(|y| (160..1900).any(|x| dark(x, *y)));
    let y = y.expect("words on the page");
    let x = (160..1900)
        .find(|x| (y..y + 24).any(|y| dark(*x, y)))
        .unwrap();
    let start = iced::Point::new(x as f32 / 2. + 0.5, y as f32 / 2. + 5.);
    move_pointer(app, start);
    app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    for right in [100., 300., 420.] {
        move_pointer(app, start + iced::Vector::new(right, 0.));
    }
    app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    finish(app);
    let id = app.doc();
    let note = app.prev.markdown_mut(id).unwrap();
    note.selected_text().map(str::to_owned)
}

#[test]
fn raised_lowered_and_struck_out_letters_are_copied_as_they_are_shown() {
    for (text, wanted) in [
        ("So 10<sup>6</sup> and H<sub>2</sub>O\n", "So 10⁶ and H₂O"),
        ("So <del>four</del> five eggs\n", "So four five eggs"),
    ] {
        let mut app = open(text, SIZES[1]);
        let copied = drag_first_line(&mut app);
        assert_eq!(copied.as_deref(), Some(wanted));
    }
}
