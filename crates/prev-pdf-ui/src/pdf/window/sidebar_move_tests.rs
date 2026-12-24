use super::*;
use prev_pdf::annotation::{Annotation, Kind, StampContent};
use prev_pdf::geometry::{PixelRect, Rect};
use prev_pdf::worker::Edit;

#[test]
fn sidebar_move_keeps_the_stamp_until_its_page_arrives() {
    crate::pdf::window::save_tests::isolate_stores();
    for success in [false, true] {
        let (_dir, mut w) = open_form(0);
        let pixels = Bitmap {
            width: 2,
            height: 2,
            pixels: [255, 0, 0, 255].repeat(4),
        };
        let stamp = Annotation::new("stamp", Kind::Stamp, Rect::new(10., 30., 50., 70.));
        let body = StampContent::Image {
            image: Arc::new(pixels.clone()),
            round: false,
            border: None,
        };
        let viewer = w.viewer_mut().unwrap();
        flatten(block_on(
            viewer.handle.edit(0, Edit::Add(stamp, Some(body))),
        ))
        .unwrap();
        let markup = flatten(block_on(viewer.handle.markup(0))).unwrap();
        let mark = markup
            .annotations
            .iter()
            .find(|m| m.id == "stamp")
            .unwrap()
            .clone();
        viewer.markup.insert(0, markup.into());
        let source = Box::new(SidebarStamp {
            order: PageOrder::of(viewer),
            page: 0,
            mark,
        });
        let prepared = w.annotation_rendered(Ok(pixels), 0, source, true);
        let Message::InsertRead(id, result) = test_output(prepared) else {
            panic!("no insertion")
        };
        assert!(w.viewer().unwrap().annotation(0, "stamp").is_some());
        let next = w.update(Message::InsertRead(
            id,
            if success {
                result
            } else {
                Err("not enough room".into())
            },
        ));
        drain_tasks(&mut w, next);
        let path = w.path().to_path_buf();
        let target = path.clone();
        flatten(block_on(w.viewer().unwrap().handle.save(Box::new(
            move |bytes| std::fs::write(target, bytes).map_err(|e| e.to_string()),
        ))))
        .unwrap();
        let reopened = MupdfEngine.open(&path).unwrap();
        assert_eq!(
            reopened.page_count().unwrap(),
            SOURCE_PAGES + usize::from(success)
        );
        let marks = reopened.annotations(usize::from(success)).unwrap();
        assert_eq!(marks.iter().any(|mark| mark.id == "stamp"), !success);
        if success {
            let image = reopened
                .display(0)
                .unwrap()
                .render(
                    0.25,
                    PixelRect {
                        x: 0,
                        y: 0,
                        width: 153,
                        height: 198,
                    },
                )
                .unwrap();
            assert!(
                image
                    .pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|p| p[0] > 220 && p[1] < 20)
            );
        }
    }
}
