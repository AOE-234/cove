use super::*;
use crate::pdf::viewer::Zoom;
use crate::pdf::viewer::tests::navigation_pdf;
use iced::futures::{StreamExt, executor::block_on};
use iced_runtime::{Action, image};
use prev_pdf::worker::flatten;

#[allow(unsafe_code, reason = "No picture is really uploaded")]
fn uploaded(handle: &ImageHandle) -> Allocation {
    // SAFETY: nothing draws in these tests.
    unsafe { iced::advanced::image::allocate(handle, iced::Size::new(1, 1)) }
}

fn answers(viewer: &mut PdfViewer, task: Task<PdfMessage>, painted: bool) {
    let Some(mut stream) = iced_runtime::task::into_stream(task) else {
        return;
    };
    while let Some(action) = block_on(stream.next()) {
        match action {
            Action::Output(message) => {
                let next = viewer.update(message);
                answers(viewer, next, painted);
            }
            Action::Image(image::Action::Allocate(handle, sender)) => {
                let uploaded = painted.then(|| uploaded(&handle));
                let _ = sender.send(uploaded.ok_or(image::Error::Unsupported));
            }
            _ => {}
        }
    }
}

fn typing(rect: Rect) -> (tempfile::TempDir, PdfViewer) {
    let (dir, mut viewer) = navigation_pdf();
    viewer.live_text_enabled = false;
    let mut words = Annotation::new("words", Kind::FreeText, rect);
    words.contents = "Keep the units".into();
    let added = viewer.handle.edit(0, Edit::Add(words.clone(), None));
    let page = flatten(block_on(added)).unwrap().snapshot.unwrap().unwrap();
    viewer.displays.insert(0, page.display);
    viewer.markup.insert(0, page.markup.into());
    assert!(viewer.open_text(0, &words));
    (dir, viewer)
}

fn background(viewer: &PdfViewer) -> (f32, ImageHandle) {
    let lift = viewer.edit.lift.as_ref().unwrap();
    let ((image, area), alone) = viewer.lift_images(0).expect("the old words would show");
    assert!(alone.is_none());
    let ImageHandle::Rgba { width, height, .. } = image else {
        panic!("no pixels")
    };
    assert!((area.width() * lift.scale - *width as f32).abs() < 0.1);
    assert!((area.height() * lift.scale - *height as f32).abs() < 0.1);
    (lift.scale, image.clone())
}

#[test]
fn the_page_behind_words_being_typed_is_drawn_anew_after_a_zoom() {
    let (_dir, mut viewer) = typing(Rect::new(40., 40., 240., 80.));
    let first = viewer.typing_background();
    answers(&mut viewer, first, true);
    let old = background(&viewer);
    assert_eq!(old.0, viewer.render_scale());

    let anchor = (10., 10.);
    let pinch = Zoom::By { factor: 2., anchor };
    let _ = viewer.update(PdfMessage::Zoom(pinch));
    assert!(viewer.edit.lift.as_ref().unwrap().sharper.is_none());
    let _ = viewer.update(PdfMessage::ZoomStill);
    viewer.zooming = None;
    let anew = viewer.typing_background();
    assert!(viewer.edit.lift.as_ref().unwrap().sharper.is_some());
    assert!(iced_runtime::task::into_stream(viewer.typing_background()).is_none());
    assert!(background(&viewer) == old);
    answers(&mut viewer, anew, false);
    assert!(background(&viewer) == old);

    let anew = viewer.typing_background();
    answers(&mut viewer, anew, true);
    let new = background(&viewer);
    assert!(new.0 == viewer.render_scale() && new.0 > old.0 && new.1 != old.1);
    assert!(iced_runtime::task::into_stream(viewer.typing_background()).is_none());
}

#[test]
fn an_answer_for_a_zoom_no_longer_shown_does_not_take_the_place_of_a_later_one() {
    let (_dir, mut viewer) = typing(Rect::new(40., 40., 240., 80.));
    let first = viewer.typing_background();
    viewer.layout.zoom *= 2.;
    let second = viewer.typing_background();
    viewer.layout.zoom *= 1.5;
    let third = viewer.typing_background();
    answers(&mut viewer, third, true);
    let shown = background(&viewer);
    assert_eq!(shown.0, viewer.render_scale());
    for late in [second, first] {
        answers(&mut viewer, late, true);
        assert!(background(&viewer) == shown);
    }
}

#[test]
fn a_large_mark_is_held_as_a_sensible_picture() {
    let (_dir, mut viewer) = navigation_pdf();
    let mark = Annotation::new("mark", Kind::Square, Rect::new(60., 60., 540., 740.));
    let mut held = |zoom: f32| {
        viewer.layout.zoom = zoom;
        let _ = viewer.lift(0, &mark);
        let lift = viewer.edit.lift.as_ref().unwrap();
        let pixels = lift.area.width() * lift.area.height() * lift.scale * lift.scale;
        (lift.scale, pixels, viewer.render_scale())
    };
    for zoom in [1., 3.] {
        let (scale, _, full) = held(zoom);
        assert_eq!(scale, full);
    }
    let (_, pixels, _) = held(16.);
    assert!((60e6..65e6).contains(&pixels), "{pixels}");
}

#[test]
fn the_page_behind_a_large_box_or_an_unseen_stroke_is_a_sensible_picture() {
    let (_dir, mut viewer) = navigation_pdf();
    let area = Rect::new(60., 60., 540., 740.);
    for kind in [Kind::FreeText, Kind::Square] {
        let mark = Annotation::new("mark", kind, area);
        for (zoom, whole) in [(3., true), (16., false)] {
            viewer.layout.zoom = zoom;
            // Scrolled away from the stroke, so nothing of it can be cut off.
            (viewer.view.x, viewer.view.y) = (-9e6, -9e6);
            let _ = viewer.lift_background_only(0, &mark);
            let lift = viewer.edit.lift.as_ref().unwrap();
            assert_eq!(lift.scale == viewer.render_scale(), whole);
            let pixels = lift.area.width() * lift.area.height() * lift.scale * lift.scale;
            assert!(pixels < 65e6, "{pixels}");
        }
    }
}
