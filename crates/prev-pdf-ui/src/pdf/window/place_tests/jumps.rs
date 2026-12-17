//! Actual scrollbar input, scroller offsets and canvas image submissions.
//! Deliver the initial zoom's worker messages, then outrun every new reply.
use super::*;
use iced::futures::{StreamExt, executor::block_on};

pub(super) fn prepare(h: &mut Harness, task: Task<Message>) {
    let mut tasks = vec![task];
    while let Some(task) = tasks.pop() {
        let Some(mut stream) = iced_runtime::task::into_stream(task) else {
            continue;
        };
        while let Some(action) = block_on(stream.next()) {
            match action {
                iced_runtime::Action::Output(message) => tasks.push(h.pdf.update(message)),
                iced_runtime::Action::Widget(op) => h.pending.push(op),
                _ => {}
            }
        }
    }
    h.settle(vec![]);
}

#[test]
fn scroll_thumb_and_page_jumps_keep_visible_images_in_each_layout() {
    let packet = crate::pdf::test_fixtures::jump_packet();
    let mut missing = Vec::new();
    for (name, size) in [
        ("window", WINDOW),
        ("narrow", Size::new(420., 700.)),
        ("full", Size::new(1728., 1117.)),
        ("split", Size::new(1400., 900.)),
    ] {
        let mut h = Harness::with_document(size, packet.clone());
        if name == "full" {
            h.title_bar = 0.;
        }
        let split = name == "split";
        let task = h.pdf.set_device_scale(2.);
        prepare(&mut h, task);
        if split {
            let task = h
                .pdf
                .shortcut(Action::ToggleSplitView)
                .expect("Split View shortcut");
            prepare(&mut h, task);
        }
        let (id, send) = if split {
            (
                h.pdf.split_canvas_id.clone(),
                Message::SplitViewer as fn(_) -> _,
            )
        } else {
            (h.pdf.canvas_id.clone(), Message::Viewer as fn(_) -> _)
        };
        let task = h.pdf.update(send(PdfMessage::Zoom(Zoom::To(4.))));
        prepare(&mut h, task);
        let (bounds, _) = h.query_scroller(id.clone());
        // Split View places the reference pane's track at the center divider.
        let track = if split {
            bounds.x + 4.
        } else {
            bounds.x + bounds.width - 4.
        };
        let mut pos = iced::Point::new(track, bounds.y + bounds.height * 0.4);
        let mut last = 0.;
        for (index, dy) in [0., 8., 9., 10., 1., -1., -9., -10., -8., 0.]
            .into_iter()
            .enumerate()
        {
            pos.y += dy;
            let event = match index {
                0 => mouse::Event::ButtonPressed(mouse::Button::Left),
                9 => mouse::Event::ButtonReleased(mouse::Button::Left),
                _ => mouse::Event::CursorMoved { position: pos },
            };
            let messages =
                h.pass_with_cursor(&[Event::Mouse(event)], mouse::Cursor::Available(pos));
            h.deliver(messages);
            if index == 9 {
                h.deliver(vec![send(PdfMessage::GoTo {
                    page: 255,
                    point: None,
                })]);
            }
            h.settle(vec![]);
            let (bounds, offset) = h.query_scroller(id.clone());
            h.drawn();
            let viewer = h.pdf.split_viewer.as_deref().unwrap_or_else(|| h.viewer());
            assert_eq!(viewer.layout.zoom, 4.);
            if split {
                assert_eq!(h.viewer().current, 0);
                assert!(viewer.read_only && bounds.width < size.width * 0.6);
            }
            if index == 9 {
                assert_eq!(viewer.current, 255);
            } else if index == 0 {
                assert!(viewer.current > 90, "missed the {name} scrollbar");
            } else {
                assert!(
                    (offset.y - last) * dy > 0.,
                    "{name} step {index} did not move"
                );
            }
            last = offset.y;
            let view = Area {
                x: offset.x,
                y: offset.y,
                width: bounds.width,
                height: bounds.height,
            };
            let pages = viewer.layout.visible_pages(&view);
            assert!(!pages.is_empty());
            for page in pages {
                let submitted = viewer
                    .page_preview(page)
                    .is_some_and(|image| viewer.drawn_pictures.borrow().contains(&image.id()));
                println!(
                    "layout={name} frame={index} dy={dy} page={} content={submitted}",
                    page + 1
                );
                if !submitted {
                    missing.push((name, index, page + 1));
                }
            }
        }
    }
    assert!(missing.is_empty(), "missing images {missing:?}");
}
