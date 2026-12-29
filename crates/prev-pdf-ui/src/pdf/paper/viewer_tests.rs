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
    let key = viewer.tiles.keys().find(|k| k.x == 0 && k.y == 0).unwrap();
    first(viewer.tile(key).unwrap());
    assert!(viewer.page_tiles_ready(0));
    assert_eq!(
        viewer.tiles.values().map(|(_, b, _)| b).sum::<usize>(),
        viewer.tile_bytes
    );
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
    .unwrap()
    .unwrap();
    viewer.displays.insert(0, edited.display);
    viewer.markup.insert(0, edited.markup.into());
    viewer.edit.tool = crate::pdf::markup::Tool::Select;
    ink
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
fn paper_generations_split_inheritance_and_photo_isolation() {
    // Only current paper generation supplies tiles, previews, and peeks.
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
        .map(|(t, _)| t.clone())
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
        assert!(
            viewer.tiles.is_empty()
                && viewer.previews.is_empty()
                && viewer.peek.as_ref().unwrap().image.is_none()
                && viewer.tile_bytes == 0
        );
    }
    apply(&mut viewer, current);
    assert_pixels(&viewer, [43, 38, 34, 255]);
    let Handle::Rgba { pixels, .. } = viewer.peek.as_ref().unwrap().image.as_ref().unwrap() else {
        panic!()
    };
    assert_eq!(&pixels[..4], &[43, 38, 34, 255]);
    assert!(viewer.texts.contains_key(&0));
    let id = viewer.previews[&0].id();
    assert!(
        outputs(viewer.set_paper_mode(PaperMode::Hearth)).is_empty()
            && id == viewer.previews[&0].id()
    );
    let active = outputs(viewer.set_paper_mode(PaperMode::Original));
    assert!(
        viewer.tiles.is_empty()
            && viewer.previews.is_empty()
            && viewer.stand_in_tiles(0).is_empty()
    );
    apply(&mut viewer, active);
    assert_pixels(&viewer, [255; 4]);
    assert!(
        (
            viewer.view,
            viewer.edits_sent(),
            viewer.has_edits_in_flight()
        ) == (position, 0, false)
    );

    // Split inherits paper before first draw; photo mode stays Original/white.
    let (_d2, mut primary) = open();
    primary.init_paper_mode(PaperMode::Night);
    let mut split = PdfViewer::new(
        primary.handle.clone(),
        primary.info.clone(),
        primary.render_pool(),
    );
    split.init_paper_mode(primary.paper_mode());
    split.read_only = true;
    split.live_text_enabled = false;
    let first = outputs(split.schedule());
    apply(&mut split, first);
    assert_pixels(&split, PaperMode::Night.page());
    let (_d3, mut photo) = open();
    photo.edit.image_mode = true;
    photo.init_paper_mode(PaperMode::Night);
    assert!(outputs(photo.set_paper_mode(PaperMode::Night)).is_empty());
    assert_eq!(
        (photo.paper_mode(), photo.paper_color()),
        (PaperMode::Original, iced::Color::WHITE)
    );
}

#[test]
fn signatures_moving_marks_eraser_and_drag_paper_switch() {
    use crate::pdf::signature;
    use editing::EditMessage;
    use prev_pdf::annotation::{Annotation, Kind, Rgb, StampContent};

    // 1. Typed & drawn signatures keep ink without a white box; Loupe stays Original.
    let strokes = vec![vec![(10., 10.), (60., 40.), (110., 10.)]];
    for sig in [
        signature::from_strokes(&strokes, 3., signature::INK).unwrap(),
        signature::from_text("Example Name", signature::INK)
            .unwrap()
            .0,
    ] {
        let bitmap = signature::decode(&sig).unwrap();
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
        let alpha = |img: &Bitmap| {
            img.pixels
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
            assert!(moving != mark && alpha(&moving) == alpha(&mark));
        }
        assert!(
            source.render(1., area).unwrap() == original
                && lifted.alone.render(1., area).unwrap() == mark
        );
        stamp.subject = Some("Loupe".to_owned());
        assert_eq!(
            paper::moving_ink(&stamp, PaperMode::Night),
            PaperMode::Original
        );
    }

    // 2. Moving pen mark & eraser background use chosen paper.
    let (_d1, mut viewer) = open();
    let ink = add_black_mark(&mut viewer);
    let (x, y) = viewer
        .layout
        .to_document(0, Point::new(118., 120.))
        .unwrap();
    for mode in [PaperMode::Night, PaperMode::Hearth, PaperMode::Original] {
        let sched = outputs(viewer.set_paper_mode(mode));
        apply(&mut viewer, sched);
        for erase in [false, true] {
            let task = if erase {
                viewer.lift_background_only(0, &ink)
            } else {
                viewer.editing_press(x, y, 1).expect("hit")
            };
            let PdfMessage::Fresh(rev, reply) = outputs(task).pop().unwrap() else {
                panic!("missing appearance")
            };
            assert!(rev.pictures.unwrap().is(&viewer.pictures));
            let PdfMessage::Editing(EditMessage::Lifted(
                _,
                _,
                Some((Handle::Rgba { pixels, .. }, mark, _)),
            )) = *reply
            else {
                panic!("missing moving mark")
            };
            assert!(pixels[..4] == mode.page() && mark.is_none() == erase);
            if let Some(Handle::Rgba { pixels, .. }) = mark {
                let [r, g, b] = paper::pen(Rgb::BLACK, mode).channels();
                assert!(
                    pixels.as_chunks::<4>().0.contains(&[r, g, b, 255])
                        && pixels.as_chunks::<4>().0.iter().any(|p| p[3] == 0)
                );
            }
        }
    }

    // 3. Switching paper after drag drops only the stale patch and preserves the move.
    let (_d2, mut viewer) = open();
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
    assert!(viewer.has_edits_in_flight() && viewer.edit.lift.as_ref().unwrap().placed.is_some());
    let paper = outputs(viewer.set_paper_mode(PaperMode::Hearth));
    assert!(viewer.edit.lift.is_none());
    for batch in [old_patch, moved, paper] {
        apply(&mut viewer, batch);
    }
    assert!(!viewer.has_edits_in_flight());
    let print = flatten(block_on(viewer.handle.print_copy())).unwrap();
    let reopened = MupdfEngine.open_bytes(&print).unwrap();
    let saved = reopened
        .annotations(0)
        .unwrap()
        .into_iter()
        .find(|a| a.id == mark.id)
        .unwrap();
    let Kind::Ink(strokes) = &saved.kind else {
        panic!()
    };
    assert!((strokes[0][0].x - 140.).abs() < 0.1 && saved.style.color == mark.style.color);
}

#[test]
fn sharpen_worker_tiles_restore_exactly_at_the_same_zoom() {
    use prev_pdf::sharpen::{Enhancement, Enhancements};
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
    let init = outputs(v.schedule());
    apply(&mut v, init);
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
    let Some(prev_pdf::engine::Figure::Image(id)) =
        v.displays[&0].figure_at(Point::new(50., 30.), None)
    else {
        panic!("no picture there")
    };
    let sharpened = outputs(v.set_enhancements(Enhancements::from([(
        0,
        vec![Enhancement {
            image: id,
            settings: Default::default(),
        }],
    )])));
    apply(&mut v, sharpened);
    assert_ne!(tile(&v), orig);
    let restored = outputs(v.set_enhancements(Enhancements::new()));
    apply(&mut v, restored);
    assert!(tile(&v) == orig && std::fs::read(path).unwrap() == bytes);
}

mod review_321 {
    use super::*;
    use crate::pdf::markup::{Shape, Tool};
    use prev_pdf::sharpen::{Enhancement, Enhancements};

    fn profile() -> Vec<u8> {
        std::fs::read("/System/Library/ColorSync/Profiles/Display P3.icc").unwrap()
    }

    fn wide_fill() -> Vec<u8> {
        fixture::assemble_pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents 4 0 R /Resources << /ColorSpace << /Wide [/ICCBased 5 0 R] >> >> >>".to_vec(),
            fixture::stream_object("", b"/Wide cs 0.8 0.4 0.2 scn 0 0 300 300 re f"),
            fixture::stream_object("/N 3", &profile()),
        ])
    }

    /// Draw a magnifier over a page that is one flat Display P3 colour, save,
    /// reopen the saved file. Magnified flat colour must equal the page.
    #[test]
    fn review_321_magnifier_saves_the_pages_own_colour() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wide.pdf");
        std::fs::write(&path, wide_fill()).unwrap();
        let (handle, ready) = DocumentHandle::open(Arc::new(MupdfEngine), path);
        let Opened::Ready(info) = flatten(block_on(ready)).unwrap() else {
            panic!("locked")
        };
        let mut viewer = PdfViewer::new(handle, info, RenderPool::new(1));
        viewer.live_text_enabled = false;
        let display = flatten(block_on(viewer.handle.display(0))).unwrap();
        viewer.displays.insert(0, display);
        let first = outputs(viewer.schedule());
        apply(&mut viewer, first);
        viewer.edit.tool = Tool::Shape(Shape::Loupe);
        let (x, y) = viewer.layout.to_document(0, Point::new(90., 90.)).unwrap();
        let press = viewer.editing_press(x, y, 1).expect("press");
        apply(&mut viewer, outputs(press));
        let (x, y) = viewer
            .layout
            .to_document(0, Point::new(210., 210.))
            .unwrap();
        assert!(viewer.editing_drag(x, y));
        let release = viewer.editing_release(x, y).expect("release");
        apply(&mut viewer, outputs(release));
        let saved_path = dir.path().join("magnifier-saved.pdf");
        let dest = saved_path.clone();
        flatten(block_on(viewer.handle.save(Box::new(move |bytes| {
            std::fs::write(dest, bytes).map_err(|err| err.to_string())
        }))))
        .unwrap();
        let saved = MupdfEngine.open(&saved_path).unwrap();
        assert_eq!(
            saved.annotations(0).unwrap().len(),
            1,
            "one magnifier saved"
        );
        let area = PixelRect {
            x: 0,
            y: 0,
            width: 300,
            height: 300,
        };
        let bitmap = saved.display(0).unwrap().render(1., area).unwrap();
        let at = |x: usize, y: usize| bitmap.pixels[(y * 300 + x) * 4..][..3].to_vec();
        let (page, magnified) = (at(20, 20), at(150, 150));
        assert!(
            page.iter()
                .zip(&magnified)
                .all(|(a, b)| a.abs_diff(*b) <= 3),
            "page {page:?} but the saved magnifier holds {magnified:?}"
        );
    }

    /// Stripes in Display P3 on a page of 160 by 80, sharpened.
    fn sharpened_stripes() -> (tempfile::TempDir, PdfViewer) {
        let stripes: Vec<u8> = (0..160 * 80)
            .flat_map(|i| [245, [234, 196, 110, 72, 110, 196, 234, 245][i % 8], 60])
            .collect();
        let bytes = fixture::assemble_pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 160 80] /Contents 4 0 R /Resources << /XObject << /I 6 0 R >> >> >>".to_vec(),
            fixture::stream_object("", b"160 0 0 80 0 0 cm /I Do"),
            fixture::stream_object("/N 3", &profile()),
            fixture::stream_object(
                "/Type /XObject /Subtype /Image /Width 160 /Height 80 /BitsPerComponent 8 /ColorSpace [/ICCBased 5 0 R]",
                &stripes,
            ),
        ]);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stripes.pdf");
        std::fs::write(&path, bytes).unwrap();
        let (handle, ready) = DocumentHandle::open(Arc::new(MupdfEngine), path);
        let Opened::Ready(info) = flatten(block_on(ready)).unwrap() else {
            panic!("locked")
        };
        let mut viewer = PdfViewer::new(handle, info, RenderPool::new(1));
        viewer.live_text_enabled = false;
        let display = flatten(block_on(viewer.handle.display(0))).unwrap();
        let Some(prev_pdf::engine::Figure::Image(image)) =
            display.figure_at(Point::new(50., 30.), None)
        else {
            panic!("no picture there")
        };
        viewer.displays.insert(0, display);
        let settings = Default::default();
        let edits = Enhancements::from([(0, vec![Enhancement { image, settings }])]);
        let drawn = outputs(viewer.set_enhancements(edits));
        apply(&mut viewer, drawn);
        (dir, viewer)
    }

    #[test]
    fn an_area_of_a_sharpened_page_is_copied_sharp_and_in_the_pages_own_colors() {
        let (_dir, mut viewer) = sharpened_stripes();
        let page = viewer.displays[&0].clone();
        let sharp = page.sharpened(viewer.image_edits(0)).unwrap();
        let area = Rect::new(8., 8., 72., 40.);
        let scale = viewer.render_scale() * 2.;
        let pixels = PixelRect {
            x: (8. * scale).round() as i32,
            y: (8. * scale).round() as i32,
            width: (64. * scale).round() as u32,
            height: (32. * scale).round() as u32,
        };
        let expected = sharp.render(scale, pixels).unwrap();
        assert!(expected != page.render(scale, pixels).unwrap());
        for compare in [false, true] {
            let _ = viewer.compare(compare);
            let copied = block_on(viewer.render_area(0, area).unwrap()).unwrap();
            assert!(copied == expected, "Compare: {compare}");
        }
    }

    #[test]
    fn a_look_at_a_link_shows_the_pictures_as_compare_does() {
        let (_dir, mut viewer) = sharpened_stripes();
        let page = viewer.displays[&0].clone();
        let mut look = |compare: bool| {
            let redrawn = outputs(viewer.compare(compare));
            apply(&mut viewer, redrawn);
            viewer.peek = Some(Peek {
                page: 0,
                point: None,
                anchor: (0., 0.),
                size: (0., 0.),
                image: None,
                generation: 7,
            });
            let drawn = outputs(viewer.render_peek(&page));
            apply(&mut viewer, drawn);
            let peek = viewer.peek.take().unwrap();
            let Some(Handle::Rgba { pixels, .. }) = peek.image else {
                panic!("nothing drawn")
            };
            pixels
        };
        let sharp = look(false);
        assert!(look(true) != sharp);
        assert!(look(false) == sharp);
    }

    fn magnified(viewer: &mut PdfViewer) -> Bitmap {
        viewer.edit.tool = Tool::Shape(Shape::Loupe);
        let (x, y) = viewer.layout.to_document(0, Point::new(20., 20.)).unwrap();
        let press = viewer.editing_press(x, y, 1).expect("press");
        apply(viewer, outputs(press));
        let (x, y) = viewer.layout.to_document(0, Point::new(60., 60.)).unwrap();
        assert!(viewer.editing_drag(x, y));
        let release = viewer.editing_release(x, y).expect("release");
        apply(viewer, outputs(release));
        let mark = viewer.markup[&0].annotations[0].id.clone();
        let lifted = flatten(block_on(viewer.handle.lift(0, mark))).unwrap();
        let area = PixelRect {
            x: 60,
            y: 60,
            width: 120,
            height: 120,
        };
        lifted.alone.render(3., area).unwrap()
    }

    #[test]
    fn a_magnifier_on_a_sharpened_page_holds_the_sharpened_picture() {
        let (_dir, mut viewer) = sharpened_stripes();
        let sharp = magnified(&mut viewer);
        let (_dir, mut viewer) = sharpened_stripes();
        let _ = viewer.compare(true);
        assert!(magnified(&mut viewer) == sharp, "Compare changed the file");
        let (_dir, mut viewer) = sharpened_stripes();
        let plain = outputs(viewer.set_enhancements(Enhancements::new()));
        apply(&mut viewer, plain);
        assert!(magnified(&mut viewer) != sharp);
    }

    /// A tiled pattern drawn for the screen first must not change what a
    /// later copy, export or print of the same page gets.
    #[test]
    fn review_321_pattern_tiles_do_not_carry_screen_colours_into_copies() {
        let pdf = fixture::assemble_pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents 4 0 R /Resources << /Pattern << /P1 6 0 R >> >> >>".to_vec(),
            fixture::stream_object("", b"/Pattern cs /P1 scn 0 0 300 300 re f"),
            fixture::stream_object("/N 3", &profile()),
            fixture::stream_object(
                "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 20 20] /XStep 20 /YStep 20 /Resources << /ColorSpace << /Wide [/ICCBased 5 0 R] >> >>",
                b"/Wide cs 0.8 0.4 0.2 scn 0 0 20 20 re f",
            ),
        ]);
        let area = PixelRect {
            x: 0,
            y: 0,
            width: 300,
            height: 300,
        };
        let at = |b: &Bitmap| b.pixels[(150 * 300 + 150) * 4..][..3].to_vec();
        let fresh = MupdfEngine.open_bytes(&pdf).unwrap();
        let portable = at(&fresh.display(0).unwrap().render(1., area).unwrap());
        drop(fresh);
        let doc = MupdfEngine.open_bytes(&pdf).unwrap();
        let display = doc.display(0).unwrap();
        let screen = at(&display.render_for_display(1., area).unwrap());
        let after = at(&display.render(1., area).unwrap());
        println!(
            "REVIEW pattern: portable {portable:?}  screen {screen:?}  portable after screen {after:?}"
        );
        assert_eq!(after, portable);
    }
}
