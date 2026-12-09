//! Drive actual document widgets, including the press that dismisses laser options.
use super::*;
use iced::Point as WindowPoint;
use mouse::Event::{ButtonPressed, ButtonReleased, CursorMoved};
use prev::pdf::window::laser::Event as Laser;
use prev_pdf::engine::LinkTarget;

struct SeededClipboard;

impl iced::advanced::Clipboard for SeededClipboard {
    fn read(&self, _: clipboard::Kind) -> Option<String> {
        Some("copied before presenting".into())
    }

    fn write(&mut self, kind: clipboard::Kind, _: String) {
        panic!("laser gesture overwrote the {kind:?} clipboard");
    }
}

fn gesture(app: &mut App, points: &[WindowPoint]) -> Vec<Message> {
    let first = points[0];
    let mut events = vec![
        (first, CursorMoved { position: first }),
        (first, ButtonPressed(mouse::Button::Left)),
    ];
    events.extend(
        points[1..]
            .iter()
            .map(|&p| (p, CursorMoved { position: p })),
    );
    events.push((*points.last().unwrap(), ButtonReleased(mouse::Button::Left)));
    let mut all = Vec::new();
    for (at, event) in events {
        app.pointer = mouse::Cursor::Available(at);
        let messages = app.pass_with_clipboard(&[Event::Mouse(event)], &mut SeededClipboard);
        app.deliver(messages.clone());
        all.extend(messages);
    }
    all
}

fn pdf_point(app: &mut App, x: f32, y: f32) -> WindowPoint {
    let (bounds, _, offset) = app.scroller();
    let (x, y) = app
        .pdf()
        .viewer()
        .unwrap()
        .layout
        .to_document(0, Point::new(x, y))
        .unwrap();
    WindowPoint::new(x + bounds.x - offset.x, y + bounds.y - offset.y)
}

/// Opens the PDF and runs its opening work until the first page's text
/// layer is in, which the laser test below checks against ("is the pointer
/// over text", "the drag selects text"). `App::load` stops after a short
/// quiet spell instead, and on a busy machine (all 18 test threads) the
/// text could still be on its way, so that test used to fail by timing.
/// This waits on the state itself; the 30-second limit only reports a
/// file that never loads.
fn load_until_first_page_text(app: &mut App, opening: Task<Message>) {
    use iced::futures::{FutureExt, StreamExt};
    use std::time::{Duration, Instant};
    let mut streams: Vec<_> = iced_runtime::task::into_stream(opening)
        .into_iter()
        .collect();
    let started = Instant::now();
    let text_ready = |app: &App| match &app.prev.windows[&app.id].active_tab().content {
        Content::Document(Document { pdf: Some(pdf), .. }) => pdf
            .viewer()
            .is_some_and(|viewer| viewer.texts.contains_key(&0)),
        _ => false,
    };
    loop {
        let mut outputs = Vec::new();
        for stream in &mut streams {
            while let Some(Some(action)) = stream.next().now_or_never() {
                match action {
                    iced_runtime::Action::Widget(operation) => app.pending.push(operation),
                    iced_runtime::Action::Output(message) => outputs.push(message),
                    _ => {}
                }
            }
        }
        if outputs.is_empty() {
            if text_ready(app) {
                return;
            }
            assert!(
                started.elapsed() < Duration::from_secs(30),
                "the first page's text never loaded"
            );
            std::thread::sleep(Duration::from_millis(5));
            continue;
        }
        for message in outputs {
            let task = app.prev.update(message);
            streams.extend(iced_runtime::task::into_stream(task));
        }
    }
}

#[test]
fn ui_invariant_pdf_laser_keeps_text_and_page_links_untouched() {
    let mut app = App::open_with(
        "Lesson.pdf",
        |p| std::fs::write(p, pdf_fixtures::navigation_fixture()).unwrap(),
        load_until_first_page_text,
    );
    assert!(
        app.pdf().viewer().unwrap().texts.contains_key(&0),
        "the first page's text layer is ready before the laser is tried"
    );
    let doc = app.doc();
    let links = iced::futures::executor::block_on(app.pdf().viewer().unwrap().handle.links(0))
        .unwrap()
        .unwrap();
    app.tell_pdf(PdfMessage::LinksReady(0, links));
    let start = pdf_point(&mut app, 75., 84.);
    let end = pdf_point(&mut app, 177., 84.);
    let (x, y) = app.in_view(start);
    assert!(matches!(
        app.pdf().viewer().unwrap().link_at(x, y),
        Some(LinkTarget::Page { index: 1, .. })
    ));
    assert!(app.pdf().viewer().unwrap().is_over_text(x, y));
    for tail in [true, false] {
        app.deliver(vec![Message::Pdf(
            doc,
            pdf_window::Message::Laser(Laser::SetTail(tail)),
        )]);
        app.shortcut(Action::LaserPointer);
        for options in [false, true] {
            if options {
                app.deliver(vec![Message::Pdf(
                    doc,
                    pdf_window::Message::Laser(Laser::Button),
                )]);
            }
            let messages = gesture(&mut app, &[start, end]);
            let viewer = app.pdf().viewer().unwrap();
            assert!(
                viewer.selection.is_none() && viewer.selected_text().is_none(),
                "tail {tail} options {options}: {messages:?}"
            );
            assert!(
                !messages.iter().any(|m| matches!(
                    m,
                    Message::Pdf(
                        _,
                        pdf_window::Message::Viewer(
                            PdfMessage::Press { .. }
                                | PdfMessage::Drag { .. }
                                | PdfMessage::Release { .. }
                        )
                    )
                )),
                "{messages:?}"
            );
            for _ in 0..3 {
                gesture(&mut app, &[start]);
            }
            assert_eq!(app.pdf().viewer().unwrap().current, 0);
            assert!(app.pdf().viewer().unwrap().selection.is_none());
        }
        app.shortcut(Action::LaserPointer);
    }
    // The very same drag must select the printed PDF text with Laser off.
    gesture(&mut app, &[start, end]);
    let selected = app
        .pdf()
        .viewer()
        .unwrap()
        .selected_text()
        .expect("selectable PDF text");
    app.shortcut(Action::LaserPointer);
    gesture(&mut app, &[end, start]);
    assert_eq!(app.pdf().viewer().unwrap().selected_text(), Some(selected));
}

fn picture(app: &mut App, dark: bool) -> ::image::RgbaImage {
    let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true);
    app.prev.theme = theme.clone();
    app.settle(vec![]);
    let mut view = UserInterface::build(
        app.prev.view(app.id),
        app.size,
        app.cache.take().unwrap_or_default(),
        &mut app.renderer,
    );
    view.draw(
        &mut app.renderer,
        &theme,
        &iced::advanced::renderer::Style {
            text_color: theme.palette().text,
        },
        app.pointer,
    );
    let size = Size::new((app.size.width * 2.) as u32, (app.size.height * 2.) as u32);
    let rgba = app
        .renderer
        .screenshot(size, 2., theme.palette().background);
    app.cache = Some(view.into_cache());
    ::image::RgbaImage::from_raw(size.width, size.height, rgba).unwrap()
}

#[test]
fn ui_invariant_markdown_laser_keeps_text_and_links_untouched() {
    let mut app = App::open("Lesson.md", |p| {
        std::fs::write(p,
        "Read the lesson and discuss the evidence.\n\n[Jump to discussion](#discussion)\n\n## Discussion\n").unwrap()
    });
    let doc = app.doc();
    // Locate the ink of the first two lines in the rendered page.
    let image = picture(&mut app, false);
    let mut lines = Vec::new();
    let mut previous = false;
    for y in 152..440 {
        let first = (80..1250).find(|&x| {
            let [r, g, b, _] = image.get_pixel(x, y).0;
            r.min(g).min(b) < 148
        });
        if !previous && let Some(x) = first {
            lines.push(WindowPoint::new(x as f32 / 2. + 4., y as f32 / 2. + 4.));
        }
        previous = first.is_some();
    }
    assert!(
        lines.len() >= 2,
        "expected visible paragraph and link: {lines:?}"
    );
    let start = lines[0];
    let end = start + Vector::new(142., 0.);
    let link = lines[1];
    // Positive control: the link really receives this click when laser is off.
    let clicked = gesture(&mut app, &[link]);
    assert!(
        clicked
            .iter()
            .any(|m| matches!(m, Message::Markdown(_, markdown::Message::LinkClicked(_)))),
        "{clicked:?} at {link:?}"
    );

    for tail in [true, false] {
        app.deliver(vec![Message::Markdown(
            doc,
            markdown::Message::Laser(Laser::SetTail(tail)),
        )]);
        app.shortcut(Action::LaserPointer);
        for options in [false, true] {
            if options {
                app.deliver(vec![Message::Markdown(
                    doc,
                    markdown::Message::Laser(Laser::Button),
                )]);
            }
            let messages = gesture(&mut app, &[start, end]);
            assert!(
                !app.prev.markdown_mut(doc).unwrap().has_selection(),
                "tail {tail} options {options}: {messages:?}"
            );
            for _ in 0..3 {
                let clicked = gesture(&mut app, &[link]);
                assert!(
                    !clicked.iter().any(|m| matches!(
                        m,
                        Message::Markdown(_, markdown::Message::LinkClicked(_))
                    ))
                );
            }
        }
        app.shortcut(Action::LaserPointer);
    }
    gesture(&mut app, &[start, end]);
    let selected = app
        .prev
        .markdown_mut(doc)
        .unwrap()
        .selected_text()
        .expect("selectable Markdown text")
        .to_owned();
    app.shortcut(Action::LaserPointer);
    gesture(&mut app, &[end, start]);
    assert_eq!(
        app.prev.markdown_mut(doc).unwrap().selected_text(),
        Some(selected.as_str())
    );
}

#[test]
fn ui_invariant_photo_and_svg_laser_drags_leave_the_canvas_alone() {
    use image_window::Message as I;
    use prev::image::canvas::CanvasEvent;
    for name in ["Diagram.svg", "Diagram.png"] {
        let mut app = App::open(name, |p| {
            if p.extension().unwrap() == "svg" {
                std::fs::write(p, r#"<svg xmlns="http://www.w3.org/2000/svg" width="800" height="800"><circle cx="400" cy="400" r="300"/></svg>"#).unwrap();
            } else {
                ::image::RgbaImage::from_pixel(800, 800, ::image::Rgba([255; 4]))
                    .save(p)
                    .unwrap();
            }
        });
        let doc = app.doc();
        let start = WindowPoint::new(300., 350.);
        let end = WindowPoint::new(380., 365.);
        let page_action = |m: &Message| {
            matches!(
                m,
                Message::Image(
                    _,
                    I::Canvas(CanvasEvent::Pan { .. } | CanvasEvent::Selection(_))
                )
            )
        };
        let control = gesture(&mut app, &[start, end]);
        assert!(
            control.iter().any(page_action),
            "{name} must have a live canvas: {control:?}"
        );
        app.shortcut(Action::LaserPointer);
        for tail in [false, true] {
            app.deliver(vec![Message::Image(doc, I::Laser(Laser::SetTail(tail)))]);
            for options in [false, true] {
                if options {
                    app.deliver(vec![Message::Image(doc, I::Laser(Laser::Button))]);
                }
                let events = gesture(&mut app, &[start, WindowPoint::new(300., 40.), end]);
                assert!(
                    !events.iter().any(page_action),
                    "{name} tail {tail} options {options}: {events:?}"
                );
            }
        }
    }
}

#[test]
fn ui_invariant_laser_draws_two_disconnected_strokes_in_light_and_dark() {
    for dark in [false, true] {
        let mut app = App::open("Class discussion.md", |p| {
            std::fs::write(p,
            "# Class discussion\n\nCompare the two curves. Where does each one change direction?").unwrap()
        });
        app.shortcut(Action::LaserPointer);
        let doc = app.doc();
        app.deliver(vec![Message::Markdown(
            doc,
            markdown::Message::Laser(Laser::SetDuration(
                prev_store::settings::LaserTrailDuration::Long,
            )),
        )]);
        let a = [
            (145., 305.),
            (180., 282.),
            (220., 270.),
            (260., 276.),
            (300., 300.),
        ];
        let b = [
            (515., 340.),
            (552., 362.),
            (585., 365.),
            (625., 352.),
            (660., 330.),
        ];
        for points in [a, b] {
            gesture(&mut app, &points.map(|(x, y)| WindowPoint::new(x, y)));
        }
        let image = picture(&mut app, dark);
        let mut count = [0; 3];
        for y in 500..780 {
            for x in 250..1360 {
                let [r, g, b, _] = image.get_pixel(x, y).0;
                if r > g.saturating_add(60) && r > b.saturating_add(60) {
                    count[if x < 620 {
                        0
                    } else if x < 1000 {
                        1
                    } else {
                        2
                    }] += 1;
                }
            }
        }
        assert!(
            count[0] > 300 && count[1] == 0 && count[2] > 300,
            "dark {dark}: {count:?}"
        );
        if let Some(dir) = std::env::var_os("PREV_LASER_PICTURES") {
            let mode = if dark { "dark" } else { "light" };
            image
                .save(Path::new(&dir).join(format!("two-strokes-{mode}.png")))
                .unwrap();
        }
    }
}
