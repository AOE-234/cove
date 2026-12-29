use super::*;

pub(super) fn mark_photo(app: &mut App, grade: &str) {
    use prev::pdf::viewer::editing::{AgentEdit, EditMessage};
    use prev_pdf::annotation::{Annotation, Kind, new_id};
    use prev_pdf::geometry::Rect;

    send_image(app, I::ToggleMarkup);
    finish(app);
    let mut annotation = Annotation::new(new_id(), Kind::FreeText, Rect::new(25., 34., 140., 73.));
    annotation.contents = grade.into();
    send_image(
        app,
        I::Markup(
            1,
            pdf_window::Message::Edit(EditMessage::Agent(Box::new(AgentEdit::Add {
                page: 0,
                annotation,
            }))),
        ),
    );
    finish(app);
}

#[test]
fn a_marked_photo_shares_the_same_pixels_as_export_and_never_its_neighbour() {
    let mut app = photo_fixture(false);
    let photos = app.prev.images_mut(app.doc()).unwrap();
    let files = [photos.current_path(), photos.item_path(0).unwrap()].map(Path::to_owned);
    let before = files.each_ref().map(|file| std::fs::read(file).unwrap());
    mark_photo(&mut app, "Grade B");
    let task = app
        .prev
        .images_mut(app.doc())
        .unwrap()
        .prepare_share()
        .expect("marked photo staged");
    let (origin, copy) = await_share_prepared!(task);
    let rendered = ::image::open(&copy.path).unwrap().to_rgba8();
    let unchanged = ::image::load_from_memory(&before[0]).unwrap().to_rgba8();
    assert_eq!(rendered.dimensions(), unchanged.dimensions());
    let out = app._dir.path().join("marked-export.png");
    send_image(&mut app, I::Export);
    send_image(&mut app, I::ExportFormat("png"));
    send_image(&mut app, I::ExportTarget(Ok(Some(out.clone()))));
    finish(&mut app);
    let exported = ::image::open(&out).unwrap().to_rgba8();
    assert!(rendered == exported, "Share and PNG export differ");
    assert!(
        rendered.enumerate_pixels().any(|(x, y, pixel)| {
            (25..140).contains(&x) && (34..73).contains(&y) && pixel != unchanged.get_pixel(x, y)
        }),
        "the grade area did not change"
    );
    assert!(
        app.prev
            .images_mut(app.doc())
            .unwrap()
            .still_showing_share(origin)
    );
    send_image(&mut app, I::Select(0));
    finish(&mut app);
    let b = app.prev.images_mut(app.doc()).unwrap();
    assert!(!b.still_showing_share(origin));
    assert!(
        b.prepare_share().is_none(),
        "unmarked neighbour shares directly"
    );
    assert_eq!(b.current_path(), files[1]);
    assert_eq!(files.map(|file| std::fs::read(file).unwrap()), before);
}

#[test]
fn a_mark_made_right_after_share_is_in_the_copy_that_is_shared() {
    use prev::pdf::viewer::editing::{AgentEdit, EditMessage};
    use prev_pdf::annotation::{Annotation, Kind, new_id};
    use prev_pdf::geometry::Rect;

    let mut app = photo_fixture(false);
    mark_photo(&mut app, "Grade B");
    let doc = app.doc();
    let id = *app.prev.windows.keys().next().unwrap();
    app.prev.windows.get_mut(&id).unwrap().surface = Some(29_114);
    let asked = app.prev.images_mut(doc).unwrap().prepare_share().unwrap();
    let (origin, first) = await_share_prepared!(asked);
    let mut late = Annotation::new(new_id(), Kind::FreeText, Rect::new(25., 90., 140., 130.));
    late.contents = "Late".into();
    let add = EditMessage::Agent(Box::new(AgentEdit::Add {
        page: 0,
        annotation: late,
    }));
    // The answer to this mark is still on its way when the copy is ready.
    let on_its_way = app.prev.update(Message::Image(
        doc,
        I::Markup(1, pdf_window::Message::Edit(add)),
    ));
    let pixels = |path: &Path| ::image::open(path).unwrap().to_rgba8();
    let before = pixels(&first.path);
    let again = app
        .prev
        .update(Message::Image(doc, I::SharePrepared(origin, Ok(first))));
    let (origin, second) = {
        use iced::futures::{StreamExt, executor::block_on};
        let mut stream = iced_runtime::task::into_stream(again).expect("a copy made anew");
        loop {
            let action = block_on(stream.next()).expect("a copy made anew");
            if let iced_runtime::Action::Output(Message::Image(_, I::SharePrepared(origin, copy))) =
                action
            {
                break (origin, copy.unwrap());
            }
        }
    };
    assert!(
        pixels(&second.path) != before,
        "the late mark is not in the shared copy"
    );
    app.absorb(on_its_way);
    finish(&mut app);
    // Its answer changes nothing the copy lacks, so that one is shared.
    assert!(
        app.prev
            .images_mut(doc)
            .unwrap()
            .still_showing_share(origin)
    );
}

#[test]
fn photos_in_markup_are_read_by_themselves_only_while_the_setting_is_on() {
    let mut app = photo_fixture(false);
    let doc = app.doc();
    for on in [true, false] {
        let _ = app.prev.update(Message::LiveTextOcrToggled(on));
        assert_eq!(app.prev.images_mut(doc).unwrap().live_text_enabled, on);
    }
}
