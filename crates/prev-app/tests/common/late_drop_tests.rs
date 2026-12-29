use super::*;
use crate::app::save_tests::{Driver, isolate_stores};
use iced::keyboard::key::Named;
use prev::dnd::DragPayloadInfo;
use prev::drag::{Action as DragAction, Dropped};
use prev::pdf::viewer::PdfMessage;
use prev::ui::component::STANDS;
use prev_pdf::engine::Engine;
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(30);
const SURFACE: usize = 29_113;
const PAYLOADS: [&str; 2] = ["image/png", "text/plain"];

fn picture() -> prev_pdf::engine::Bitmap {
    prev_pdf::engine::Bitmap {
        width: 12,
        height: 8,
        pixels: [200, 40, 40, 255].repeat(96),
    }
}

fn payload(mime: &str) -> Vec<u8> {
    if mime == "text/plain" {
        return b"https://example.com/chart.png".to_vec();
    }
    prev::drag::png(&picture()).unwrap()
}

fn let_go(d: &mut Driver, id: window::Id, mime: &str) -> iced::Task<Message> {
    let window = d.prev.windows.get_mut(&id).unwrap();
    window.surface = Some(SURFACE);
    window.size = Size::new(800., 600.);
    let info = DragPayloadInfo {
        file_count: 0,
        is_single_image: mime == "image/png",
    };
    let (x, y) = (400., 320.);
    let over = DragEvent::Entered {
        surface: SURFACE,
        x,
        y,
        accepted: true,
    };
    let entered = d.prev.handle_surface_drag(over, SURFACE, info);
    d.add(entered);
    let dropped = DragEvent::Dropped {
        surface: SURFACE,
        x,
        y,
        mime: mime.into(),
        data: payload(mime),
        action: DragAction::Copy,
    };
    d.prev.handle_surface_drag(dropped, SURFACE, info)
}

fn two_pages(width: u32) -> Vec<u8> {
    prev_test_kit::PdfBuilder::V1_7.assemble(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} 792] >>").into_bytes(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 500 792] >>".to_vec(),
    ])
}

fn marks(path: &Path) -> Vec<(u32, usize)> {
    let saved = prev_pdf::mupdf_engine::MupdfEngine.open(path).unwrap();
    (0..saved.page_count().unwrap())
        .map(|page| {
            let width = saved.page_size(page).unwrap().width as u32;
            (width, saved.annotations(page).unwrap().len())
        })
        .collect()
}

#[test]
fn a_late_drop_goes_on_the_page_it_was_dropped_on_or_nowhere() {
    isolate_stores();
    let cancelled = prev::fl!("pages-insert-cancelled");
    for mime in PAYLOADS {
        for meanwhile in ["nothing", "scroll", "delete", "close the bar"] {
            let dir = crate::app::test_folder();
            let path = std::fs::canonicalize(dir.path()).unwrap().join("Paper.pdf");
            std::fs::write(&path, two_pages(400)).unwrap();
            let (mut d, id) = Driver::new().with_file(&path);
            let doc = d.prev.doc(id);
            let canvas = iced::Rectangle::new(iced::Point::new(0., 86.), Size::new(800., 510.));
            d.pdf(id).unwrap().lay_out_canvas(canvas);
            d.send_viewer(
                doc,
                PdfMessage::ViewChanged(prev::pdf::layout::Area {
                    x: 0.,
                    y: 0.,
                    width: 800.,
                    height: 510.,
                }),
            );
            d.send_pdf(doc, pdf_window::Message::ToggleMarkupBar);
            assert_eq!(d.viewer(id).current, 0);
            let late = let_go(&mut d, id, mime);
            match meanwhile {
                "scroll" => {
                    d.send_viewer(
                        doc,
                        PdfMessage::GoTo {
                            page: 1,
                            point: None,
                        },
                    );
                    assert_eq!(d.viewer(id).current, 1);
                }
                "delete" => {
                    d.page_action(doc, pdf_window::PageAction::Delete);
                    assert!(d.run_until(LIMIT, |d| d.viewer(id).page_count() == 1));
                }
                "close the bar" => d.send_pdf(doc, pdf_window::Message::ToggleMarkupBar),
                _ => {}
            }
            d.add(late);
            let arrived = |d: &Driver| match meanwhile {
                "delete" => d.pdf(id).unwrap().notice().is_some(),
                _ => d.viewer(id).edits_sent() > 0,
            };
            assert!(d.run_until(LIMIT, arrived), "{mime}, {meanwhile}");
            d.send(Message::Perform(id, Action::Save));
            assert!(d.run_until(LIMIT, |d| d.prev.save_state(doc) == SaveState::Saved));
            let (expected, notice) = if meanwhile == "delete" {
                (vec![(500, 0)], Some(cancelled.as_str()))
            } else {
                (vec![(400, 1), (500, 0)], None)
            };
            assert_eq!(marks(&path), expected, "{mime}, {meanwhile}");
            assert_eq!(d.pdf(id).unwrap().notice(), notice, "{mime}, {meanwhile}");
        }
    }
}

#[test]
fn a_late_picture_becomes_no_page_when_the_pages_moved_or_the_list_opened() {
    isolate_stores();
    let dir = crate::app::test_folder();
    let path = std::fs::canonicalize(dir.path()).unwrap().join("Paper.pdf");
    std::fs::write(&path, two_pages(400)).unwrap();
    let (mut d, id) = Driver::new().with_file(&path);
    let doc = d.prev.doc(id);
    let gap = pdf_window::DropTarget::PagesGap(1);
    let place = d.prev.drop_place(doc, 20., 200.);
    let end = pdf_window::DropTarget::AddToThisPdf;
    d.page_action(doc, pdf_window::PageAction::Delete);
    assert!(d.run_until(LIMIT, |d| d.viewer(id).page_count() == 1));
    d.send(Message::DropDecodedTargeted(
        doc,
        place.clone(),
        DragAction::Copy,
        Dropped::Image(picture()),
        false,
        gap,
    ));
    // waits: proves that no page comes, which would take a moment to go in.
    d.run_for(Duration::from_millis(300));
    assert_eq!(d.viewer(id).page_count(), 1);
    let cancelled = prev::fl!("pages-insert-cancelled");
    assert_eq!(d.pdf(id).unwrap().notice(), Some(cancelled.as_str()));
    d.send(Message::DropDecodedTargeted(
        doc,
        place,
        DragAction::Copy,
        Dropped::Image(picture()),
        false,
        end,
    ));
    assert!(d.run_until(LIMIT, |d| d.viewer(id).page_count() == 2));

    let place = d.prev.drop_place(doc, 20., 200.);
    d.send_pdf(
        doc,
        pdf_window::Message::ShowSidebar(Some(pdf_window::Sidebar::Thumbnails)),
    );
    assert!(d.pdf(id).unwrap().drops_on_pages(20., 200.));
    d.send(Message::DropDecodedTargeted(
        doc,
        place,
        DragAction::Copy,
        Dropped::Image(picture()),
        false,
        pdf_window::DropTarget::Default,
    ));
    // waits: proves that no page comes, and nothing says so.
    d.run_for(Duration::from_millis(300));
    assert_eq!(d.viewer(id).page_count(), 2);
}

#[test]
fn a_late_drop_marks_the_photo_it_was_dropped_on_or_none() {
    isolate_stores();
    for mime in PAYLOADS {
        for (step, open_first) in [(false, false), (true, false), (true, true)] {
            let dir = crate::app::test_folder();
            let folder = std::fs::canonicalize(dir.path()).unwrap();
            let (first, second) = (folder.join("One.png"), folder.join("Two.png"));
            image::RgbaImage::from_pixel(300, 200, image::Rgba([220; 4]))
                .save(&first)
                .unwrap();
            std::fs::copy(&first, &second).unwrap();
            let before = std::fs::read(&first).unwrap();
            let (mut d, id) = Driver::new().with_file(&first);
            let doc = d.prev.doc(id);
            let joined = d.prev.drop_in(
                doc,
                20.,
                100.,
                DragAction::Copy,
                Dropped::Files(vec![second.clone()]),
                true,
            );
            d.add(joined);
            let ready = |d: &Driver| {
                d.images(id)
                    .is_some_and(|images| images.shown_image().is_some())
                    && d.prev.save_state(doc) == SaveState::Saved
            };
            assert!(d.run_until(LIMIT, ready));
            if open_first {
                d.open_photo_markup(id, None, LIMIT);
            }
            d.send_image(doc, image_window::Message::Select(0));
            assert!(d.run_until(LIMIT, ready));
            assert_eq!(d.images(id).unwrap().current_path(), first);
            let late = let_go(&mut d, id, mime);
            assert_eq!(d.prev.save_state(doc), SaveState::Saving);
            if step {
                d.send_image(doc, image_window::Message::Select(1));
                assert!(d.run_until(LIMIT, |d| {
                    d.images(id).is_some_and(|images| {
                        images.current_path() == second && images.shown_image().is_some()
                    })
                }));
            }
            d.add(late);
            let missed = prev::fl!("image-drop-missed");
            let arrived = |d: &Driver| {
                let images = d.images(id).unwrap();
                if step {
                    return images.notices().contains(&missed.as_str());
                }
                images.has_unexported_markup() || d.prev.save_state(doc) != SaveState::Saved
            };
            assert!(d.run_until(LIMIT, arrived), "{mime}");
            let images = d.images(id).unwrap();
            let marked = d.prev.save_state(doc) != SaveState::Saved;
            assert_eq!(images.has_unexported_markup() || marked, !step, "{mime}");
            assert_eq!(images.notices().contains(&missed.as_str()), step, "{mime}");
            if step {
                assert_eq!(images.current_path(), second);
                assert_eq!(images.markup_shown(), open_first);
                d.send_image(doc, image_window::Message::Select(0));
                assert!(d.run_until(LIMIT, ready));
                let images = d.images(id).unwrap();
                assert!(!images.has_unexported_markup());
                assert!(open_first || !images.markup_shown());
            } else {
                assert!(d.run_until(LIMIT, |d| { d.images(id).unwrap().has_unexported_markup() }));
            }
            assert_eq!(std::fs::read(&first).unwrap(), before);
            assert_eq!(std::fs::read(&second).unwrap(), before);
        }
    }
}

#[test]
fn a_close_or_quit_waits_for_a_late_drop_and_ends_without_one() {
    isolate_stores();
    for quit in [false, true] {
        for arrives in [true, false] {
            let dir = crate::app::test_folder();
            let folder = std::fs::canonicalize(dir.path()).unwrap();
            let (path, other) = (folder.join("Paper.pdf"), folder.join("Other.pdf"));
            std::fs::write(&path, two_pages(400)).unwrap();
            std::fs::write(&other, two_pages(410)).unwrap();
            let before = std::fs::read(&other).unwrap();
            let (mut d, id) = Driver::new().with_file(&path);
            d.open(&other);
            let doc = d.prev.doc(id);
            let canvas = iced::Rectangle::new(iced::Point::new(0., 86.), Size::new(800., 510.));
            d.pdf(id).unwrap().lay_out_canvas(canvas);
            d.send_pdf(doc, pdf_window::Message::ToggleMarkupBar);
            let late = let_go(&mut d, id, PAYLOADS[0]);
            assert_eq!(d.prev.save_state(doc), SaveState::Saving);
            if quit {
                d.quit(id);
            } else {
                d.send(Message::CloseRequested(id));
            }
            // waits: proves that nothing closes while the drop is on its way.
            d.run_for(Duration::from_millis(300));
            assert!(!d.closed.contains(&id) && !d.exited);
            if arrives {
                d.add(late);
            } else {
                drop(late);
                d.send(Message::Nothing);
            }
            assert!(d.run_until(LIMIT, |d| if quit {
                d.exited
            } else {
                d.closed.contains(&id)
            }));
            let expected = usize::from(arrives);
            assert_eq!(marks(&path), [(400, expected), (500, 0)]);
            assert_eq!(std::fs::read(&other).unwrap(), before);
        }
    }
}

#[test]
fn a_photo_asks_before_closing_once_a_late_drop_is_on_it() {
    isolate_stores();
    let dir = crate::app::test_folder();
    let path = std::fs::canonicalize(dir.path()).unwrap().join("One.png");
    image::RgbaImage::from_pixel(300, 200, image::Rgba([220; 4]))
        .save(&path)
        .unwrap();
    let before = std::fs::read(&path).unwrap();
    let (mut d, id) = Driver::new().with_file(&path);
    let doc = d.prev.doc(id);
    assert!(d.run_until(LIMIT, |d| {
        d.images(id).is_some_and(|i| i.shown_image().is_some())
            && d.prev.save_state(doc) == SaveState::Saved
    }));
    let late = let_go(&mut d, id, PAYLOADS[0]);
    d.send(Message::CloseRequested(id));
    // waits: proves that nothing closes or asks before the drop is there.
    d.run_for(Duration::from_millis(300));
    assert!(!d.closed.contains(&id) && d.prev.close_prompts.is_empty());
    d.add(late);
    assert!(d.run_until(LIMIT, |d| d.prev.close_prompts.contains_key(&doc)));
    assert!(!d.closed.contains(&id));
    assert!(d.images(id).unwrap().has_unexported_markup());
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn a_drop_that_never_comes_lets_the_pdf_or_photo_close_when_asked() {
    use image_window::{CloseChoice, Message as I};
    isolate_stores();
    for photo in [false, true] {
        let dir = crate::app::test_folder();
        let folder = std::fs::canonicalize(dir.path()).unwrap();
        let path = folder.join(if photo { "One.png" } else { "Paper.pdf" });
        if photo {
            image::RgbaImage::from_pixel(300, 200, image::Rgba([220; 4]))
                .save(&path)
                .unwrap();
        } else {
            std::fs::write(&path, two_pages(400)).unwrap();
        }
        let before = std::fs::read(&path).unwrap();
        let (mut d, id) = Driver::new().with_file(&path);
        let doc = d.prev.doc(id);
        assert!(d.run_until(LIMIT, |d| {
            let shown = |images: &ImageWindow| images.shown_image().is_some();
            (!photo || d.images(id).is_some_and(shown))
                && d.prev.save_state(doc) == SaveState::Saved
        }));
        let never = let_go(&mut d, id, PAYLOADS[0]);
        let asked = |d: &Driver| match d.pdf(id) {
            Some(pdf) => pdf.blocks_title_bar_drag(),
            None => d.images(id).unwrap().blocks_title_bar_drag(),
        };
        let ask = |d: &mut Driver| {
            d.send(Message::CloseRequested(id));
            let ticket = d.prev.closing[&doc].ticket;
            d.send(Message::CloseWaitOver(doc, ticket));
            assert!(d.prev.closing.is_empty() && asked(d));
        };
        let close_anyway = |d: &mut Driver| {
            if photo {
                d.send_image(doc, I::Close(CloseChoice::Discard));
            } else {
                d.send_pdf(doc, pdf_window::Message::AnswerLate(true));
            }
        };
        let key = |d: &mut Driver, key| {
            d.send(Message::Key(id, Key::Named(key), Modifiers::empty()));
        };
        ask(&mut d);
        key(&mut d, Named::Escape);
        assert!(!asked(&d), "{photo}");
        for safe in [Named::Enter, Named::Space] {
            ask(&mut d);
            key(&mut d, safe);
            close_anyway(&mut d);
            assert!(asked(&d), "{photo} {safe:?}");
            // waits: until the question can be answered.
            d.run_for(STANDS);
            key(&mut d, safe);
            assert!(!asked(&d), "{photo} {safe:?}");
        }
        // waits: proves that Cancel closes nothing.
        d.run_for(Duration::from_millis(300));
        assert!(!d.closed.contains(&id), "{photo}");
        ask(&mut d);
        // waits: until the question can be answered.
        d.run_for(STANDS);
        close_anyway(&mut d);
        assert!(d.run_until(LIMIT, |d| d.closed.contains(&id)), "{photo}");
        drop(never);
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}

#[test]
fn close_anyway_never_counts_for_a_drop_made_after_the_closing_was_called_off() {
    use crate::app::save_tests::closing::{add_unsaved_note, answer};
    use image_window::{CloseChoice, Message as I};
    use markdown::LeaveChoice::{Cancel, DontSave};
    isolate_stores();
    for photo in [true, false] {
        let dir = crate::app::test_folder();
        let folder = std::fs::canonicalize(dir.path()).unwrap();
        let path = folder.join(if photo { "One.png" } else { "Paper.pdf" });
        if photo {
            image::RgbaImage::from_pixel(300, 200, image::Rgba([220; 4]))
                .save(&path)
                .unwrap();
        } else {
            std::fs::write(&path, two_pages(400)).unwrap();
        }
        let (mut d, id) = Driver::new().with_file(&path);
        let doc = d.prev.doc(id);
        assert!(d.run_until(LIMIT, |d| d.prev.save_state(doc) == SaveState::Saved));
        let note = add_unsaved_note(&mut d, id, &folder.join("Note.md"));
        d.send(Message::Strip(id, tabs::StripMessage::Select(doc)));
        let too_late = |d: &mut Driver| {
            let ticket = d.prev.closing[&doc].ticket;
            d.send(Message::CloseWaitOver(doc, ticket));
            // waits: until the question can be answered.
            d.run_for(STANDS);
        };
        let first = if photo {
            let first = let_go(&mut d, id, PAYLOADS[0]);
            d.send(Message::CloseRequested(id));
            answer(&mut d, note, DontSave);
            too_late(&mut d);
            d.send_image(doc, I::Close(CloseChoice::Discard));
            first
        } else {
            let canvas = iced::Rectangle::new(iced::Point::new(0., 86.), Size::new(800., 510.));
            d.pdf(id).unwrap().lay_out_canvas(canvas);
            d.send_pdf(doc, pdf_window::Message::ToggleMarkupBar);
            let first = let_go(&mut d, id, PAYLOADS[0]);
            let release = d.block_pdf_worker(id, LIMIT);
            d.edit(id, crate::app::save_tests::note("Grade 90"));
            let close = d.prev.shortcut(doc, Action::CloseWindow);
            d.add(close);
            too_late(&mut d);
            d.send_pdf(doc, pdf_window::Message::AnswerLate(true));
            assert!(d.run_until(LIMIT, |d| d.prev.closing.contains_key(&doc)));
            d.quit(id);
            release();
            first
        };
        answer(&mut d, note, Cancel);
        assert!(d.prev.closing.is_empty() && !d.prev.quit_in_progress());

        d.send(Message::Strip(id, tabs::StripMessage::Select(doc)));
        let second = let_go(&mut d, id, PAYLOADS[0]);
        d.quit(id);
        answer(&mut d, note, DontSave);
        // waits: proves that Cove does not quit while the drop is on its way.
        d.run_for(Duration::from_millis(300));
        assert!(
            !d.exited && d.prev.save_state(doc) == SaveState::Saving,
            "{photo}"
        );
        drop(first);
        d.add(second);
        if photo {
            assert!(d.run_until(LIMIT, |d| d.prev.close_prompts.contains_key(&doc)));
            assert!(!d.exited && d.images(id).unwrap().has_unexported_markup());
        } else {
            assert!(d.run_until(LIMIT, |d| d.exited));
            assert_eq!(marks(&path), [(400, 2), (500, 0)]);
        }
    }
}

#[test]
fn a_picture_that_cannot_be_read_says_so() {
    isolate_stores();
    let dir = crate::app::test_folder();
    let folder = std::fs::canonicalize(dir.path()).unwrap();
    let (paper, photo) = (folder.join("Paper.pdf"), folder.join("Photo.png"));
    std::fs::write(&paper, two_pages(400)).unwrap();
    image::RgbaImage::from_pixel(300, 200, image::Rgba([220; 4]))
        .save(&photo)
        .unwrap();
    for path in [paper, photo] {
        let (mut d, id) = Driver::new().with_file(&path);
        let doc = d.prev.doc(id);
        let dropped = d
            .prev
            .drop_in(doc, 400., 320., DragAction::Copy, Dropped::Nothing, false);
        d.add(dropped);
        let notice = |d: &Driver| match &d.prev.tab(doc).unwrap().content {
            Content::Document(Document { pdf: Some(pdf), .. }) => {
                pdf.notice().into_iter().map(str::to_owned).collect()
            }
            Content::Document(Document {
                images: Some(images),
                ..
            }) => images.notices().into_iter().map(str::to_owned).collect(),
            _ => Vec::<String>::new(),
        };
        assert!(d.run_until(LIMIT, |d| !notice(d).is_empty()));
        let expected = prev::fl!("drag-image-unsupported");
        assert_eq!(notice(&d), [expected.as_str()], "{}", path.display());
    }
}

/// Serves pictures `/<width>.png` on this Mac only, and names what was asked.
fn pictures_on_this_mac() -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = asked.clone();
    std::thread::spawn(move || {
        for socket in listener.incoming() {
            let mut socket = socket.unwrap();
            let mut lines = BufReader::new(socket.try_clone().unwrap()).lines();
            let request = lines.next().unwrap().unwrap();
            for line in lines {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            let path = request.split(' ').nth(1).unwrap().to_owned();
            let width = path[1..].split('.').next().unwrap().parse().unwrap_or(1);
            let png = prev::drag::png(&prev_pdf::engine::Bitmap {
                width,
                height: 8,
                pixels: [200, 40, 40, 255].repeat(8 * width as usize),
            });
            let png = png.unwrap();
            log.lock().unwrap().push(path);
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n", png.len());
            let _ = write!(socket, "{head}Connection: close\r\n\r\n");
            let _ = socket.write_all(&png);
        }
    });
    (address, asked)
}

fn let_go_list(d: &mut Driver, id: window::Id, list: &[&str], at: (f64, f64)) {
    let window = d.prev.windows.get_mut(&id).unwrap();
    window.surface = Some(SURFACE);
    window.size = Size::new(800., 600.);
    let (surface, (x, y)) = (SURFACE, at);
    let info = DragPayloadInfo {
        file_count: list.iter().filter(|uri| uri.starts_with("file:")).count(),
        is_single_image: false,
    };
    let over = DragEvent::Entered {
        surface,
        x,
        y,
        accepted: true,
    };
    let entered = d.prev.handle_surface_drag(over, SURFACE, info);
    d.add(entered);
    let dropped = DragEvent::Dropped {
        surface,
        x,
        y,
        mime: prev::dnd::URI_LIST_MIME.into(),
        data: list.join("\r\n").into_bytes(),
        action: DragAction::Copy,
    };
    let task = d.prev.handle_surface_drag(dropped, SURFACE, info);
    d.add(task);
}

#[test]
fn several_web_pictures_all_arrive_in_their_order() {
    use base64::Engine as _;
    isolate_stores();
    let (address, asked) = pictures_on_this_mac();
    let web = |name: &str| format!("{address}/{name}");
    let inline = base64::prelude::BASE64_STANDARD.encode(payload("image/png"));
    let inline = format!("data:image/png;base64,{inline}");
    let (first, last, page) = (web("20.png"), web("30.png"), web("about"));
    let list = [&first, &inline, &page, &last].map(String::as_str);

    let dir = crate::app::test_folder();
    let folder = std::fs::canonicalize(dir.path()).unwrap();
    let path = folder.join("Paper.pdf");
    std::fs::write(&path, two_pages(400)).unwrap();
    let (mut d, id) = Driver::new().with_file(&path);
    let doc = d.prev.doc(id);
    let canvas = iced::Rectangle::new(iced::Point::new(0., 86.), Size::new(800., 510.));
    d.pdf(id).unwrap().lay_out_canvas(canvas);
    d.send_pdf(doc, pdf_window::Message::ToggleMarkupBar);
    let_go_list(&mut d, id, &list, (400., 320.));
    assert!(d.run_until(LIMIT, |d| {
        (d.viewer(id).markup.get(&0)).is_some_and(|page| page.annotations.len() == 4)
    }));
    let marks: Vec<_> = (d.viewer(id).markup[&0].annotations.iter())
        .map(|mark| ((mark.rect.x1 - mark.rect.x0).round(), mark.contents.clone()))
        .collect();
    assert_eq!([marks[0].0, marks[1].0, marks[3].0], [15., 9., 23.]);
    assert_eq!(marks[2].1, page);
    let places: std::collections::BTreeSet<_> = (d.viewer(id).markup[&0].annotations.iter())
        .map(|mark| ((mark.rect.x0 + mark.rect.x1) * 5.).round() as i32)
        .collect();
    assert_eq!(places.len(), 4, "one covers another");
    // The link is not a picture's address, so it was not asked for.
    let mut fetched = std::mem::take(&mut *asked.lock().unwrap());
    fetched.sort();
    assert_eq!(fetched, ["/20.png", "/30.png"]);
}

#[test]
fn web_pictures_beside_files_become_pages_in_their_order() {
    isolate_stores();
    let (address, _) = pictures_on_this_mac();
    let dir = crate::app::test_folder();
    let folder = std::fs::canonicalize(dir.path()).unwrap();
    let (path, other) = (folder.join("Paper.pdf"), folder.join("Other.pdf"));
    std::fs::write(&path, two_pages(400)).unwrap();
    std::fs::write(&other, two_pages(410)).unwrap();
    let (mut d, id) = Driver::new().with_file(&path);
    let doc = d.prev.doc(id);
    d.send_pdf(
        doc,
        pdf_window::Message::ShowSidebar(Some(pdf_window::Sidebar::Thumbnails)),
    );
    let canvas = iced::Rectangle::new(iced::Point::new(180., 86.), Size::new(620., 510.));
    d.pdf(id).unwrap().lay_out_canvas(canvas);
    let file = String::from_utf8(prev::drag::uri_list(&other)).unwrap();
    let (first, last) = (format!("{address}/20.png"), format!("{address}/300.png"));
    d.prev.control = true;
    let_go_list(&mut d, id, &[&first, file.trim(), &last], (400., 320.));
    d.prev.control = false;
    assert!(d.run_until(LIMIT, |d| d.viewer(id).page_count() == 6));
    let widths: Vec<_> = (d.viewer(id).info.page_sizes.iter())
        .map(|size| size.width.round() as u32)
        .collect();
    let added = widths.iter().position(|&width| width == 410).unwrap();
    assert_eq!(widths[added + 1], 500, "the PDF stays whole");
    assert!(added >= 1 && added + 2 < widths.len(), "{widths:?}");
    assert_eq!(std::fs::read(&other).unwrap(), two_pages(410));
}
