use super::*;

#[test]
fn a_picture_put_in_its_place_shows_when_the_window_comes_to_the_front() {
    let mut app = open("![block](red.png)\n", SIZES[1]);
    app.pointer = mouse::Cursor::Unavailable;
    let theme = cove_theme(false);
    let red = |app: &mut App| {
        let page = image_of(app, &theme);
        page.pixels()
            .any(|p| p.0[0] > 245 && p.0[1] < 10 && p.0[2] < 10)
    };
    assert!(!red(&mut app));
    let id = app.doc();
    let note = app.prev.markdown_mut(id).unwrap().path().to_owned();
    ::image::RgbImage::from_pixel(90, 90, ::image::Rgb([255, 0, 0]))
        .save(note.with_file_name("red.png"))
        .unwrap();
    app.send(Message::WindowFocused(app.id));
    finish(&mut app);
    app.pointer = mouse::Cursor::Unavailable;
    assert!(red(&mut app));
}
