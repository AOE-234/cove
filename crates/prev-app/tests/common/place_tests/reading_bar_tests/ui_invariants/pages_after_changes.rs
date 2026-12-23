//! After pages change, everything shown on a page must belong to that page.
use super::*;
use prev::pdf::markup::Tool;
use prev::pdf::viewer::editing::EditMessage;
use prev::pdf::window::PageAction;
use prev_pdf::annotation::{Annotation, Kind, new_id};
use prev_pdf::engine::Engine;

const COLOURS: [[u8; 3]; 5] = [
    [230, 60, 60],
    [60, 160, 70],
    [60, 90, 220],
    [230, 160, 30],
    [150, 60, 200],
];

#[test]
fn notes_and_words_move_with_their_page() {
    let mut app = pdf_fixture_with(900., "Notes.pdf", |path| {
        let mut doc = prev_pdf::mupdf_engine::MupdfEngine
            .open_bytes(&numbered_packet_bytes(&[(600, 200); 5]))
            .unwrap();
        for page in 0..5 {
            let mut note = Annotation::new(new_id(), Kind::Note, Rect::new(20., 20., 40., 40.));
            note.contents = format!("note {}", page + 1);
            doc.add_annotation(page, &note, None).unwrap();
        }
        std::fs::write(path, doc.copy_whole().unwrap()).unwrap();
    });
    finish_sharp(&mut app);
    app.send_pdf(P::PageAction(PageAction::Delete));
    finish_sharp(&mut app);
    let v = app.viewer();
    assert_eq!(v.page_count(), 4);
    for page in 0..2 {
        let note = &v.markup[&page].annotations[0].contents;
        assert_eq!(note, &format!("note {}", page + 2));
        let words = &v.texts[&page];
        let words = words.text(words.select_all().unwrap());
        assert_eq!(words.trim(), (page + 2).to_string());
    }
}

#[test]
fn pictures_move_with_their_page() {
    let mut app = pdf_fixture_with(900., "Colours.pdf", |path| {
        let mut doc = prev_pdf::PictureDocument::new();
        for [r, g, b] in COLOURS {
            let bitmap = prev_pdf::engine::Bitmap {
                width: 60,
                height: 20,
                pixels: [r, g, b, 255].repeat(1200),
            };
            let size = prev_pdf::geometry::Size::new(600., 200.);
            doc.add(&bitmap, size, Rect::new(0., 0., 600., 200.))
                .unwrap();
        }
        std::fs::write(path, doc.finish().unwrap()).unwrap();
    });
    finish_sharp(&mut app);
    app.send_pdf(P::PageAction(PageAction::Delete));
    finish_sharp(&mut app);
    let picture = reading_image(&mut app, false);
    for page in 0..2 {
        let at = page_point(&mut app, page, 300., 100.);
        let drawn = picture.get_pixel((at.x * 2.) as u32, (at.y * 2.) as u32).0;
        let own = COLOURS[page + 1];
        assert!(
            (0..3).all(|c| drawn[c].abs_diff(own[c]) < 12),
            "page {page} is drawn {drawn:?}, its own colour is {own:?}"
        );
    }
}

#[test]
fn crop_cuts_the_page_that_holds_the_selection() {
    let mut app = pdf_fixture_with(900., "Crop.pdf", |path| {
        numbered_packet(path, &[(600, 200); 5]);
    });
    finish_sharp(&mut app);
    app.send_pdf(P::Edit(EditMessage::SetTool(Tool::Area)));
    app.settle(vec![]);
    let from = page_point(&mut app, 1, 100., 40.);
    let to = page_point(&mut app, 1, 300., 140.);
    for (at, event) in [
        (from, mouse::Event::ButtonPressed(mouse::Button::Left)),
        (to, mouse::Event::CursorMoved { position: to }),
        (to, mouse::Event::ButtonReleased(mouse::Button::Left)),
    ] {
        app.pointer = mouse::Cursor::Available(at);
        app.settle(vec![Event::Mouse(event)]);
    }
    assert_eq!(app.viewer().current, 0, "the counter is on another page");
    app.send_pdf(P::PageAction(PageAction::Crop));
    finish_sharp(&mut app);
    let sizes = app.page_sizes();
    assert_eq!(sizes[0], (600, 200));
    assert!(sizes[1].0.abs_diff(200) <= 1 && sizes[1].1.abs_diff(100) <= 1);
}

#[test]
fn a_new_page_goes_after_the_last_page_picked() {
    let sizes = [(600, 200), (500, 210), (400, 220), (300, 230)];
    let mut app = pdf_fixture_with(900., "Insert.pdf", |path| numbered_packet(path, &sizes));
    finish_sharp(&mut app);
    app.send_pdf(P::PageAction(PageAction::SelectAll));
    app.send_pdf(P::PageAction(PageAction::InsertBlank));
    finish_sharp(&mut app);
    let now = app.page_sizes();
    assert_eq!((now.len(), &now[..4]), (5, &sizes[..]));
}
