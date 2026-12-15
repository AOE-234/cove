//! Exercise actual viewer workers and deliver their results out of order.
use super::*;
use iced::futures::{StreamExt, executor::block_on};
use prev_pdf::engine::Engine;
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{Opened, flatten};

fn open() -> (tempfile::TempDir, PdfViewer) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("grade.pdf");
    std::fs::write(&path, fixture::form_fixture()).unwrap();
    let (handle, ready) = DocumentHandle::open(Arc::new(MupdfEngine), path);
    let Opened::Ready(info) = flatten(block_on(ready)).unwrap() else {
        panic!("form is locked")
    };
    let mut viewer = PdfViewer::new(handle, info, RenderPool::new(1));
    viewer.live_text_enabled = false;
    let display = flatten(block_on(viewer.handle.display(0))).unwrap();
    viewer.displays.insert(0, display);
    (dir, viewer)
}

fn outputs(task: Task<PdfMessage>) -> Vec<PdfMessage> {
    let mut messages = Vec::new();
    if let Some(mut stream) = iced_runtime::task::into_stream(task) {
        while let Some(action) = block_on(stream.next()) {
            if let iced_runtime::Action::Output(message) = action {
                messages.push(message);
            }
        }
    }
    messages
}

fn apply(viewer: &mut PdfViewer, messages: Vec<PdfMessage>) {
    for message in messages {
        let task = viewer.update(message);
        apply(viewer, outputs(task));
    }
}

fn assert_pixels(viewer: &PdfViewer, expected: [u8; 4]) {
    let first = |handle: &Handle| {
        let Handle::Rgba { pixels, .. } = handle else {
            panic!("expected display pixels")
        };
        assert_eq!(&pixels[..4], &expected);
    };
    first(&viewer.previews[&0]);
    let key = viewer
        .tiles
        .keys()
        .find(|key| key.x == 0 && key.y == 0)
        .unwrap();
    first(viewer.tile(key).unwrap());
    assert!(viewer.page_tiles_ready(0));
    let counted: usize = viewer.tiles.values().map(|(_, bytes, _)| bytes).sum();
    assert_eq!(counted, viewer.tile_bytes);
}

#[test]
fn only_the_current_paper_can_supply_tiles_previews_and_peeks() {
    let (_dir, mut viewer) = open();
    assert_eq!(viewer.paper_mode(), PaperMode::Original);
    let position = viewer.view;
    viewer.peek = Some(Peek {
        page: 0,
        point: None,
        anchor: (12., 50.),
        size: (0., 0.),
        image: None,
        generation: 2,
    });
    let display = viewer.displays[&0].clone();
    let original = outputs(Task::batch([
        viewer.schedule(),
        viewer.render_peek(&display),
    ]));
    let tickets: Vec<_> = viewer
        .tiles_in_flight
        .values()
        .map(|(ticket, _)| ticket.clone())
        .collect();
    assert!(!tickets.is_empty());
    let first = viewer.pictures.clone();
    let dark = outputs(viewer.set_paper_mode(PaperMode::Night));
    assert!(first.is_cancelled() && tickets.iter().all(Ticket::is_cancelled));
    let light = outputs(viewer.set_paper_mode(PaperMode::Original));
    let cold = outputs(viewer.set_paper_mode(PaperMode::Night));
    let current = outputs(viewer.set_paper_mode(PaperMode::Hearth));
    for late in [dark, original, light, cold] {
        apply(&mut viewer, late);
        assert!(viewer.tiles.is_empty() && viewer.previews.is_empty());
        assert!(viewer.peek.as_ref().unwrap().image.is_none());
        assert_eq!(viewer.tile_bytes, 0);
    }
    apply(&mut viewer, current);
    assert_pixels(&viewer, [43, 38, 34, 255]);
    let Handle::Rgba { pixels, .. } = viewer.peek.as_ref().unwrap().image.as_ref().unwrap() else {
        panic!()
    };
    assert_eq!(&pixels[..4], &[43, 38, 34, 255]);
    assert!(
        viewer.texts.contains_key(&0),
        "original text arrived across the switch"
    );
    let id = viewer.previews[&0].id();
    assert!(outputs(viewer.set_paper_mode(PaperMode::Hearth)).is_empty());
    assert_eq!(id, viewer.previews[&0].id());
    let active = outputs(viewer.set_paper_mode(PaperMode::Original));
    assert!(
        viewer.tiles.is_empty()
            && viewer.previews.is_empty()
            && viewer.stand_in_tiles(0).is_empty()
    );
    apply(&mut viewer, active);
    assert_pixels(&viewer, [255; 4]);
    assert_eq!(viewer.view, position);
    assert_eq!(viewer.edits_sent(), 0);
    assert!(!viewer.has_edits_in_flight());
}

#[test]
fn paper_preserves_selection_area_copy_and_an_in_flight_grade_when_saved() {
    let (dir, mut viewer) = open();
    let first = outputs(viewer.schedule());
    apply(&mut viewer, first);
    viewer.select_all();
    let selected = viewer.selected_text().unwrap();
    assert!(selected.contains("Annotate this line"));
    let area = Rect::new(0., 0., 220., 120.);
    let before = block_on(viewer.render_area(0, area).unwrap()).unwrap();
    let field = viewer.markup[&0].fields[0].clone();
    let grade = outputs(viewer.set_field(0, &field, "A minus".to_owned()));
    assert!(viewer.has_edits_in_flight());
    let paper = outputs(viewer.set_paper_mode(PaperMode::Night));
    assert_eq!(viewer.selected_text().as_ref(), Some(&selected));
    assert_eq!(
        block_on(viewer.render_area(0, area).unwrap()).unwrap(),
        before
    );
    assert_eq!(
        std::fs::read(dir.path().join("grade.pdf")).unwrap(),
        fixture::form_fixture()
    );
    apply(&mut viewer, grade);
    apply(&mut viewer, paper);
    assert!(!viewer.has_edits_in_flight());
    assert_eq!(viewer.edits_sent(), 1);
    assert_pixels(&viewer, PaperMode::Night.page());
    let source = viewer.displays[&0].clone();
    let (width, height) = prev_pdf::engine::page_pixels(source.size(), 1.);
    let full = PixelRect {
        x: 0,
        y: 0,
        width,
        height,
    };
    let unchanged = source.render(1., full).unwrap();
    let print = flatten(block_on(viewer.handle.print_copy())).unwrap();
    let printed = MupdfEngine.open_bytes(&print).unwrap();
    assert_eq!(printed.fields(0).unwrap()[0].value, "A minus");
    assert_eq!(
        printed.display(0).unwrap().render(1., full).unwrap(),
        unchanged
    );
    let path = dir.path().join("saved.pdf");
    let dest = path.clone();
    flatten(block_on(viewer.handle.save(Box::new(move |bytes| {
        std::fs::write(dest, bytes).map_err(|err| err.to_string())
    }))))
    .unwrap();
    let saved = MupdfEngine.open(&path).unwrap();
    assert_eq!(saved.fields(0).unwrap()[0].value, "A minus");
    assert_eq!(
        saved.display(0).unwrap().render(1., full).unwrap(),
        unchanged
    );
    assert_eq!(&unchanged.pixels[..4], &[255; 4]);
}

#[test]
fn typed_and_drawn_signatures_keep_their_ink_without_a_white_box() {
    use crate::pdf::signature;
    use prev_pdf::annotation::{Annotation, Kind, StampContent};
    let strokes = vec![vec![(10., 10.), (60., 40.), (110., 10.)]];
    for signature in [
        signature::from_strokes(&strokes, 3., signature::INK).unwrap(),
        signature::from_text("Example Name", signature::INK).unwrap(),
    ] {
        let bitmap = signature::decode(&signature).unwrap();
        let mut doc = MupdfEngine.open_bytes(&fixture::form_fixture()).unwrap();
        let mut stamp = Annotation::new("signed", Kind::Stamp, Rect::new(72., 350., 273., 410.));
        stamp.subject = Some("Signature".to_owned());
        doc.add_annotation(
            0,
            &stamp,
            Some(&StampContent::Image {
                image: Arc::new(bitmap),
                round: false,
                border: None,
            }),
        )
        .unwrap();
        let area = PixelRect {
            x: 72,
            y: 350,
            width: 201,
            height: 60,
        };
        let source = doc.display(0).unwrap();
        let original = source.render(1., area).unwrap();
        let lifted = doc.lift_annotation(0, &stamp.id).unwrap();
        let mark = lifted.alone.render(1., area).unwrap();
        let alpha = |image: &Bitmap| {
            image
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| p[3])
                .collect::<Vec<_>>()
        };
        for mode in [PaperMode::Night, PaperMode::Hearth] {
            let page = paper::for_screen(source.clone(), mode)
                .render(1., area)
                .unwrap();
            assert_eq!(&page.pixels[..4], &mode.page());
            assert!(
                page.pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|p| p[0] > 85)
                    .count()
                    > 30
            );
            let moving = paper::for_ink(lifted.alone.clone(), paper::moving_ink(&stamp, mode))
                .render(1., area)
                .unwrap();
            assert_ne!(moving, mark);
            assert_eq!(alpha(&moving), alpha(&mark));
        }
        assert_eq!(source.render(1., area).unwrap(), original);
        assert_eq!(lifted.alone.render(1., area).unwrap(), mark);
        stamp.subject = Some("Loupe".to_owned());
        assert_eq!(
            paper::moving_ink(&stamp, PaperMode::Night),
            PaperMode::Original
        );
    }
}

#[test]
fn split_inherits_paper_before_first_draw_and_photos_stay_original() {
    let (_dir, mut viewer) = open();
    viewer.init_paper_mode(PaperMode::Night);
    let mut split = PdfViewer::new(
        viewer.handle.clone(),
        viewer.info.clone(),
        viewer.render_pool(),
    );
    split.init_paper_mode(viewer.paper_mode());
    split.read_only = true;
    split.live_text_enabled = false;
    let first = outputs(split.schedule());
    apply(&mut split, first);
    assert_pixels(&split, PaperMode::Night.page());
    let (_dir, mut photo) = open();
    photo.edit.image_mode = true;
    photo.init_paper_mode(PaperMode::Night);
    assert!(outputs(photo.set_paper_mode(PaperMode::Night)).is_empty());
    assert_eq!(photo.paper_mode(), PaperMode::Original);
    assert_eq!(photo.paper_color(), iced::Color::WHITE);
}

fn add_black_mark(viewer: &mut PdfViewer) -> prev_pdf::annotation::Annotation {
    use prev_pdf::annotation::{Annotation, Kind, Rgb};
    use prev_pdf::worker::Edit;
    let mut ink = Annotation::new(
        "mark",
        Kind::Ink(vec![vec![Point::new(90., 120.), Point::new(160., 120.)]]),
        Rect::new(86., 116., 164., 124.),
    );
    ink.style.color = Some(Rgb::BLACK);
    ink.style.line_width = 5.;
    let edited = flatten(block_on(
        viewer.handle.edit(0, Edit::Add(ink.clone(), None)),
    ))
    .unwrap()
    .snapshot
    .unwrap();
    viewer.displays.insert(0, edited.display);
    viewer.markup.insert(0, edited.markup.into());
    viewer.edit.tool = crate::pdf::markup::Tool::Select;
    ink
}

#[test]
fn a_moving_pen_mark_and_the_eraser_render_the_chosen_paper() {
    use editing::EditMessage;
    use prev_pdf::annotation::Rgb;
    let (_dir, mut viewer) = open();
    let ink = add_black_mark(&mut viewer);
    let (x, y) = viewer
        .layout
        .to_document(0, Point::new(118., 120.))
        .unwrap();
    for mode in [PaperMode::Night, PaperMode::Hearth, PaperMode::Original] {
        let schedule = outputs(viewer.set_paper_mode(mode));
        apply(&mut viewer, schedule);
        for erase in [false, true] {
            let task = if erase {
                viewer.lift_background_only(0, &ink)
            } else {
                viewer.editing_press(x, y, 1).expect("hit the mark")
            };
            let PdfMessage::Fresh(revision, reply) = outputs(task).pop().unwrap() else {
                panic!("missing appearance on a moving mark")
            };
            assert!(revision.pictures.unwrap().is(&viewer.pictures));
            let PdfMessage::Editing(EditMessage::Lifted(_, Some((background, mark, _)))) = *reply
            else {
                panic!("missing moving mark")
            };
            let Handle::Rgba { pixels, .. } = background else {
                panic!()
            };
            assert_eq!(&pixels[..4], &mode.page());
            assert_eq!(mark.is_none(), erase);
            if let Some(Handle::Rgba { pixels, .. }) = mark {
                let [r, g, b] = paper::pen(Rgb::BLACK, mode).channels();
                assert!(pixels.as_chunks::<4>().0.contains(&[r, g, b, 255]));
                assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[3] == 0));
            }
        }
    }
}

#[test]
fn late_image_allocation_cannot_replace_a_new_eraser_preview_of_the_same_mark() {
    use iced_runtime::{Action, image};
    let (_dir, mut viewer) = open();
    let ink = add_black_mark(&mut viewer);
    let ready = outputs(viewer.lift_background_only(0, &ink)).pop().unwrap();
    let mut allocation = iced_runtime::task::into_stream(viewer.update(ready)).unwrap();
    let Some(Action::Image(image::Action::Allocate(_, sender))) = block_on(allocation.next())
    else {
        panic!("missing image allocation request")
    };
    let schedule = outputs(viewer.set_paper_mode(PaperMode::Night));
    apply(&mut viewer, schedule);
    let _new = viewer.lift_background_only(0, &ink);
    // A failed upload drops its lift. It must never drop the new one.
    sender.send(Err(image::Error::Unsupported)).unwrap();
    let Some(Action::Output(late)) = block_on(allocation.next()) else {
        panic!("missing image allocation reply")
    };
    let _ = viewer.update(late);
    assert!(viewer.edit.lift.is_some());
}

#[test]
fn switching_paper_after_a_drag_removes_only_the_patch_and_keeps_the_move() {
    let (_dir, mut viewer) = open();
    let mark = add_black_mark(&mut viewer);
    let (x, y) = viewer
        .layout
        .to_document(0, Point::new(118., 120.))
        .unwrap();
    let (to, _) = viewer
        .layout
        .to_document(0, Point::new(168., 120.))
        .unwrap();
    let old_patch = outputs(viewer.editing_press(x, y, 1).unwrap());
    assert!(viewer.editing_drag(to, y));
    let moved = outputs(viewer.editing_release(to, y).unwrap());
    assert!(viewer.has_edits_in_flight());
    assert!(viewer.edit.lift.as_ref().unwrap().placed.is_some());
    let paper = outputs(viewer.set_paper_mode(PaperMode::Hearth));
    assert!(viewer.edit.lift.is_none());
    apply(&mut viewer, old_patch);
    apply(&mut viewer, moved);
    apply(&mut viewer, paper);
    assert!(!viewer.has_edits_in_flight());
    let print = flatten(block_on(viewer.handle.print_copy())).unwrap();
    let reopened = MupdfEngine.open_bytes(&print).unwrap();
    let annotations = reopened.annotations(0).unwrap();
    let saved = annotations.iter().find(|a| a.id == mark.id).unwrap();
    let prev_pdf::annotation::Kind::Ink(strokes) = &saved.kind else {
        panic!()
    };
    assert!((strokes[0][0].x - 140.).abs() < 0.1);
    assert_eq!(saved.style.color, mark.style.color);
}

#[cfg(target_os = "macos")]
#[test]
fn sharpen_worker_tiles_restore_exactly_at_the_same_zoom() {
    use prev_pdf::sharpen::{Enhancement, Enhancements, Strength};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Diagram.pdf");
    let image = Bitmap {
        width: 160,
        height: 80,
        pixels: (0..160 * 80)
            .flat_map(|i| {
                let level = [245, 234, 196, 110, 72, 110, 196, 234][i % 8];
                [level, level, level, 255]
            })
            .collect(),
    };
    let bytes = prev_pdf::image_document(&image, Size::new(160., 80.)).unwrap();
    std::fs::write(&path, &bytes).unwrap();
    let (handle, ready) = DocumentHandle::open(Arc::new(MupdfEngine), path.clone());
    let Opened::Ready(info) = flatten(block_on(ready)).unwrap() else {
        panic!()
    };
    let mut v = PdfViewer::new(handle, info, RenderPool::new(2));
    v.live_text_enabled = false;
    let tasks = outputs(v.schedule());
    apply(&mut v, tasks);
    let tile = |viewer: &PdfViewer| {
        let key = viewer.tile_key(
            0,
            &PixelRect {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            },
        );
        let Handle::Rgba { pixels, .. } = viewer.tile(&key).unwrap() else {
            panic!()
        };
        pixels.to_vec()
    };
    let orig = tile(&v);
    let id = v.displays[&0].image_at(Point::new(50., 30.)).unwrap();
    let edits = Enhancements::from([(
        0,
        vec![Enhancement {
            image: id,
            strength: Strength::Normal,
        }],
    )]);
    let tasks = outputs(v.set_enhancements(edits));
    apply(&mut v, tasks);
    assert_ne!(tile(&v), orig);
    let tasks = outputs(v.set_enhancements(Enhancements::new()));
    apply(&mut v, tasks);
    assert_eq!(tile(&v), orig);
    assert_eq!(std::fs::read(path).unwrap(), bytes);
}
