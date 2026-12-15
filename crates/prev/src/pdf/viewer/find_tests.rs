//! Find's matches in the PDF viewer (wish 185): one match per place, in
//! document order, however late a scanned page's matches arrive.

use super::tests::navigation_pdf;
use super::*;

fn hit(page_y: f32) -> Hit {
    Hit::from(Rect::new(50., page_y, 90., page_y + 12.))
}

#[test]
fn find_274_native_results_are_usable_past_a_cover_before_the_next_page_is_searched() {
    use iced::futures::{StreamExt, executor::block_on};
    let (_dir, mut viewer) = glycogen_with_background(b"");
    let _ = viewer.set_live_text_enabled(true);
    let task = viewer.update(PdfMessage::SearchChanged("glycogen".into()));
    let mut stream = iced_runtime::task::into_stream(task).unwrap();
    while viewer.search.matches.is_empty() {
        if let iced_runtime::Action::Output(event) = block_on(stream.next()).unwrap() {
            let _ = viewer.update(event);
        }
    }
    assert!(viewer.search.to_read.contains(&0));
    assert_eq!(
        viewer.search.searched, 1,
        "only the cover has reported progress"
    );
    assert!(!viewer.search.finished);
    assert_eq!(viewer.search.matches.len(), 3);
    assert_eq!(viewer.search.current, Some(0));
    assert_eq!(viewer.current, 1);
    let _ = viewer.update(PdfMessage::NextMatch);
    assert_eq!(viewer.search.current, Some(1));
    let _ = viewer.update(PdfMessage::PreviousMatch);
    assert_eq!(viewer.search.current, Some(0));
}

#[test]
fn find_274_explicit_steps_use_known_hits_even_before_native_progress() {
    for (step, expected) in [(PdfMessage::NextMatch, 0), (PdfMessage::PreviousMatch, 1)] {
        let (_dir, mut viewer) = navigation_pdf();
        let _ = viewer.update(PdfMessage::SearchChanged("page".into()));
        let generation = viewer.search.generation;
        let _ = viewer.search_event(generation, SearchEvent::NeedsReading { page: 0 });
        let _ = viewer.search_event(
            generation,
            SearchEvent::Matches {
                page: 1,
                hits: vec![hit(100.), hit(300.)],
            },
        );
        assert_eq!(viewer.search.current, None);
        let _ = viewer.update(step);
        assert_eq!(viewer.search.current, Some(expected));
        assert_eq!(viewer.current, 1);
        assert_eq!(viewer.search.pending_steps, 0);
    }
}

#[test]
fn find_274_step_across_pending_scan_and_keep_the_exact_word_when_it_arrives() {
    let (_dir, mut viewer) = glycogen_pdf();
    let _ = viewer.set_live_text_enabled(true);
    let _ = viewer.update(PdfMessage::SearchChanged("page".into()));
    let generation = viewer.search.generation;
    for page in 0..3 {
        let event = match page {
            0 => SearchEvent::Matches {
                page,
                hits: vec![hit(100.)],
            },
            1 => SearchEvent::NeedsReading { page },
            _ => SearchEvent::Matches {
                page,
                hits: vec![hit(100.), hit(400.)],
            },
        };
        let _ = viewer.search_event(generation, event);
        let _ = viewer.search_event(
            generation,
            SearchEvent::Progress {
                searched: page + 1,
                total: 3,
            },
        );
    }
    for native_finished in [false, true] {
        if native_finished {
            let _ = viewer.search_event(generation, SearchEvent::Finished);
            assert_eq!(viewer.search.ocr_scanning, Some((0, 1)));
        }
        let _ = viewer.update(PdfMessage::NextMatch);
        assert_eq!((viewer.current, viewer.search.current), (2, Some(1)));
        let _ = viewer.update(PdfMessage::PreviousMatch);
        assert_eq!((viewer.current, viewer.search.current), (0, Some(0)));
    }
    let _ = viewer.update(PdfMessage::ChooseMatch {
        generation,
        page: 2,
        hit: Box::new(hit(400.)),
    });
    assert_eq!((viewer.current, viewer.search.current), (2, Some(2)));
    let before = (viewer.view, viewer.search.focused_at, viewer.back.clone());
    let display = iced::futures::executor::block_on(viewer.handle.display(1))
        .unwrap()
        .unwrap();
    let _ = viewer.update(PdfMessage::SearchOcrPage {
        generation,
        page: 1,
        read_from: SharedDisplay(display),
        text: Arc::new(TextLayout::default()),
        matches: vec![hit(200.), hit(350.)],
        scanned: 1,
        total: 1,
    });
    assert_eq!(
        viewer
            .search
            .matches
            .iter()
            .map(|m| m.0)
            .collect::<Vec<_>>(),
        [0, 1, 1, 2, 2]
    );
    assert_eq!((viewer.current, viewer.search.current), (2, Some(4)));
    assert_eq!(viewer.search.matches[4].1.quads, hit(400.).quads);
    assert_eq!(
        (viewer.view, viewer.search.focused_at, viewer.back.clone()),
        before
    );
}

#[test]
fn find_274_ocr_worker_reports_skips_and_failures_before_finishing() {
    use iced::futures::{StreamExt, executor::block_on};
    let (_dir, mut viewer) = glycogen_pdf();
    let _ = viewer.set_live_text_enabled(true);
    let _ = viewer.update(PdfMessage::SearchChanged("missing".into()));
    let generation = viewer.search.generation;
    // Force a readable page, a failed display lookup and another readable page.
    let candidates = [0, viewer.page_count(), 1];
    for page in candidates {
        let _ = viewer.search_event(generation, SearchEvent::NeedsReading { page });
    }
    let task = viewer.search_event(generation, SearchEvent::Finished);
    let mut stream = iced_runtime::task::into_stream(task).unwrap();
    let _ = viewer.update(PdfMessage::SearchOcrSkipped {
        generation: generation - 1,
        page: 2,
    });
    assert!(viewer.search.ocr_done.is_empty());
    for (i, page) in candidates.into_iter().enumerate() {
        let iced_runtime::Action::Output(message) = block_on(stream.next()).unwrap() else {
            panic!("missing page outcome");
        };
        let _ = viewer.update(message);
        assert!(viewer.search.ocr_done.contains(&page));
        assert_eq!(viewer.search.ocr_scanning, Some((i + 1, candidates.len())));
        assert!(!viewer.ocr_attempted.contains(&page));
    }
    let iced_runtime::Action::Output(done) = block_on(stream.next()).unwrap() else {
        panic!("missing completion");
    };
    let _ = viewer.update(done);
    assert_eq!(viewer.search.ocr_scanning, None);
}

#[cfg(target_os = "macos")]
#[test]
fn find_274_a_picture_only_pdf_selects_the_first_recognized_match_before_completion() {
    use iced::futures::{StreamExt, executor::block_on};
    use prev_pdf::worker::{Opened, flatten};

    // Print the sample to pixels so the new document has no embedded words.
    let (dir, printed) =
        glycogen_with_background(b"BT /F1 36 Tf 50 690 Td (Photosynthesis Exam) Tj ET");
    let page = flatten(block_on(printed.handle.display(0))).unwrap();
    let pixels = page
        .render(
            2.,
            PixelRect {
                x: 0,
                y: 0,
                width: 1200,
                height: 480,
            },
        )
        .unwrap();
    let path = dir.path().join("scan.pdf");
    std::fs::write(
        &path,
        prev_pdf::image_page_document(&pixels, Size::new(600., 240.)).unwrap(),
    )
    .unwrap();
    let (handle, opened) =
        DocumentHandle::open(Arc::new(prev_pdf::mupdf_engine::MupdfEngine), path);
    let Opened::Ready(info) = flatten(block_on(opened)).unwrap() else {
        panic!("expected an unlocked scan");
    };
    let mut viewer = PdfViewer::new(handle, info, RenderPool::new(1));
    let _ = viewer.set_live_text_enabled(true);
    let task = viewer.update(PdfMessage::SearchChanged("photosynthesis".into()));
    let mut native = iced_runtime::task::into_stream(task).unwrap();
    let reading = loop {
        if let iced_runtime::Action::Output(msg) = block_on(native.next()).unwrap() {
            let task = viewer.update(msg);
            if viewer.search.finished {
                break task;
            }
        }
    };
    assert!(viewer.search.matches.is_empty());
    let mut ocr = iced_runtime::task::into_stream(reading).unwrap();
    let iced_runtime::Action::Output(result) = block_on(ocr.next()).unwrap() else {
        panic!("missing recognized page");
    };
    let _ = viewer.update(result);
    assert!(viewer.search.ocr_scanning.is_some());
    assert_eq!(viewer.search.current, Some(0));
    assert!(viewer.search.matches[0].1.from_ocr);
}

// Hold back native results so a requested jump really is pending. Once a
// second word is known, #274 makes Next immediate even if OCR is unfinished.
pub(in crate::pdf) fn pending_find(
    viewer: &mut PdfViewer,
    origin: usize,
    ready: usize,
) -> Vec<PdfMessage> {
    let _ = viewer.set_live_text_enabled(true);
    let _ = viewer.update(PdfMessage::GoTo {
        page: origin,
        point: None,
    });
    let _ = viewer.update(PdfMessage::SearchChanged("page".into()));
    let generation = viewer.search.generation;
    let mut remaining = Vec::new();
    for (i, page) in (origin..3).chain((0..origin).rev()).enumerate() {
        let mut send = |event| {
            let msg = PdfMessage::SearchEvent(generation, event);
            if i < ready {
                let _ = viewer.update(msg);
            } else {
                remaining.push(msg);
            }
        };
        send(SearchEvent::Matches {
            page,
            hits: vec![hit(100.)],
        });
        if page == origin {
            send(SearchEvent::NeedsReading { page });
        }
        send(SearchEvent::Progress {
            searched: i + 1,
            total: 3,
        });
    }
    remaining.push(PdfMessage::SearchEvent(generation, SearchEvent::Finished));
    remaining.push(PdfMessage::SearchOcrFinished(generation));
    remaining
}

#[test]
fn previous_steps_from_the_origin_before_recognition_finishes() {
    let (_dir, mut viewer) = navigation_pdf();
    let mut remaining = pending_find(&mut viewer, 2, 3);
    let done = remaining.pop().unwrap();
    for msg in remaining {
        let _ = viewer.update(msg);
    }
    assert!(viewer.search.ocr_scanning.is_some());
    assert_eq!(viewer.search.current, Some(2));
    let _ = viewer.update(PdfMessage::PreviousMatch);
    assert_eq!((viewer.current, viewer.search.current), (1, Some(1)));
    let _ = viewer.update(done);
    assert_eq!(viewer.search.current, Some(1));
    assert_eq!(viewer.current, 1);
}

#[test]
fn later_page_choices_supersede_find_while_recognition_is_pending() {
    for choice in ["click", "extend", "go to", "select all", "initial"] {
        let (_dir, mut viewer) = navigation_pdf();
        let remaining = pending_find(&mut viewer, 0, usize::from(choice != "initial"));
        if choice != "initial" {
            assert_eq!(viewer.search.current, Some(0));
            let _ = viewer.update(PdfMessage::NextMatch);
            assert_eq!(viewer.current, 0);
        }
        match choice {
            "extend" => viewer.pick_page(2, Pick::Extend),
            "select all" => viewer.select_all_pages(),
            _ => {
                if choice == "click" {
                    viewer.pick_page(2, Pick::Only);
                }
                let _ = viewer.update(PdfMessage::GoTo { page: 2, point: None });
            }
        }
        let targets = viewer.target_pages();
        assert!(targets.contains(&2));
        for msg in remaining {
            let _ = viewer.update(msg);
        }
        assert_eq!(viewer.target_pages(), targets, "lost {choice} to late recognition");
        assert_eq!(viewer.search.matches.len(), 3);
        let _ = viewer.update(PdfMessage::NextMatch);
        assert!(viewer.search.current.is_some(), "Find is still available");
    }
}

#[test]
fn a_pending_find_step_cannot_move_the_page_during_a_text_drag() {
    let (_dir, mut viewer) = glycogen_pdf();
    let remaining = pending_find(&mut viewer, 0, 1);
    let display = iced::futures::executor::block_on(viewer.handle.display(0))
        .unwrap()
        .unwrap();
    viewer.texts.insert(0, Arc::new(display.text().unwrap()));
    let _ = viewer.update(PdfMessage::NextMatch);
    assert_eq!(viewer.search.pending_steps, 1);

    let point = |x| viewer.layout.to_document(0, Point::new(x, 96.)).unwrap();
    let (x, y) = point(72.);
    let (end, _) = point(156.);
    let _ = viewer.update(PdfMessage::Press { x, y, clicks: 1, link: None });
    let _ = viewer.update(PdfMessage::Drag { x: end, y });
    assert!(viewer.is_dragging_selection());
    let selected = viewer.selected_text().unwrap();
    assert!(selected.contains("page"), "{selected}");
    let before = viewer.view;

    for msg in remaining {
        let _ = viewer.update(msg);
    }
    assert_eq!(viewer.current, 0, "the reader is still dragging on page one");
    assert_eq!(viewer.view, before);
    let _ = viewer.update(PdfMessage::Release { x: end, y });
    assert_eq!(viewer.selected_text(), Some(selected));
    let _ = viewer.update(PdfMessage::NextMatch);
    assert_eq!(viewer.current, 1, "a new Next still works");
}

#[test]
fn only_reader_scrolling_supersedes_an_early_next() {
    for from_input in [true, false] {
        let (_dir, mut viewer) = navigation_pdf();
        let remaining = pending_find(&mut viewer, 0, 1);
        let _ = viewer.update(PdfMessage::NextMatch);
        let view = Area { y: viewer.view.y + 10., ..viewer.view };
        let _ = viewer.update(if from_input {
            PdfMessage::UserViewChanged(view)
        } else {
            PdfMessage::ViewChanged(view)
        });
        for msg in remaining {
            let _ = viewer.update(msg);
        }
        assert_eq!(viewer.search.current, Some(if from_input { 0 } else { 1 }));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn creating_text_from_the_page_menu_supersedes_an_unfinished_find_jump() {
    for note in [false, true] {
        let (_dir, mut viewer) = navigation_pdf();
        let remaining = pending_find(&mut viewer, 0, 1);
        let _ = viewer.update(PdfMessage::NextMatch);
        assert_eq!(viewer.search.pending_steps, 1);
        let before = viewer.view;
        let _ = viewer.update(PdfMessage::Editing(editing::EditMessage::CreateContextText {
            page: 0,
            point: Point::new(100., 140.),
            note,
        }));
        let id = viewer.edit.text.as_ref().unwrap().annotation.id.clone();
        for msg in remaining {
            let _ = viewer.update(msg);
        }
        assert_eq!(viewer.current, 0, "Find moved away from the new editor");
        assert_eq!(viewer.view, before);
        let edit = viewer.edit.text.as_ref().unwrap();
        assert_eq!(edit.page, 0);
        assert_eq!(edit.annotation.id, id);
        let _ = viewer.update(PdfMessage::Editing(editing::EditMessage::CommitText));
        let _ = viewer.update(PdfMessage::NextMatch);
        assert_eq!(viewer.current, 1, "the next explicit search still works");
    }
}

#[test]
fn previous_during_find_waits_for_the_nearest_earlier_page_before_wrapping() {
    let (_dir, mut viewer) = navigation_pdf();
    let _ = viewer.update(PdfMessage::GoTo { page: 1, point: None });
    let _ = viewer.update(PdfMessage::SearchChanged("page".into()));
    let generation = viewer.search.generation;
    let deliver = |viewer: &mut PdfViewer, event| {
        let _ = viewer.update(PdfMessage::SearchEvent(generation, event));
    };
    for (page, searched) in [(1, 1), (2, 2)] {
        deliver(&mut viewer, SearchEvent::Matches { page, hits: vec![hit(100.)] });
        deliver(&mut viewer, SearchEvent::Progress { searched, total: 3 });
    }
    assert_eq!(viewer.current, 1);
    let _ = viewer.update(PdfMessage::PreviousMatch);
    assert_eq!(viewer.current, 1, "the preceding page hasn't arrived yet");
    deliver(&mut viewer, SearchEvent::Matches { page: 0, hits: vec![hit(20.), hit(90.)] });
    deliver(&mut viewer, SearchEvent::Progress { searched: 3, total: 3 });
    assert_eq!(viewer.current, 0);
    assert_eq!(viewer.search.current, Some(1), "last word on the preceding page");
    deliver(&mut viewer, SearchEvent::Finished);
    let _ = viewer.update(PdfMessage::NextMatch);
    assert_eq!(viewer.current, 1);
}

#[test]
fn pending_steps_count_each_press_and_do_not_cross_queries() {
    let (_dir, mut viewer) = navigation_pdf();
    let _ = viewer.update(PdfMessage::SearchChanged("page".into()));
    let generation = viewer.search.generation;
    let page_ready = |viewer: &mut PdfViewer, page: usize| {
        let _ = viewer.update(PdfMessage::SearchEvent(
            generation, SearchEvent::Matches { page, hits: vec![hit(100.)] },
        ));
        let _ = viewer.update(PdfMessage::SearchEvent(
            generation, SearchEvent::Progress { searched: page + 1, total: 3 },
        ));
    };
    page_ready(&mut viewer, 0);
    let _ = viewer.update(PdfMessage::NextMatch);
    let _ = viewer.update(PdfMessage::PreviousMatch);
    page_ready(&mut viewer, 1);
    assert_eq!(viewer.search.current, Some(0), "opposite presses cancel");
    let _ = viewer.update(PdfMessage::NextMatch);
    let _ = viewer.update(PdfMessage::NextMatch);
    assert_eq!(viewer.search.current, Some(1));
    page_ready(&mut viewer, 2);
    assert_eq!(viewer.search.current, Some(2));

    let _ = viewer.update(PdfMessage::SearchChanged("page two".into()));
    let generation = viewer.search.generation;
    let _ = viewer.update(PdfMessage::SearchEvent(
        generation, SearchEvent::Matches { page: 2, hits: vec![hit(100.)] },
    ));
    let _ = viewer.update(PdfMessage::SearchEvent(
        generation, SearchEvent::Progress { searched: 1, total: 3 },
    ));
    let _ = viewer.update(PdfMessage::PreviousMatch);
    assert_eq!(viewer.search.pending_steps, -1);
    let _ = viewer.update(PdfMessage::SearchChanged("second".into()));
    assert_eq!(viewer.search.pending_steps, 0);
    let _ = viewer.update(PdfMessage::SearchEvent(
        generation, SearchEvent::Finished,
    ));
    assert!(viewer.search.current.is_none());
}

#[test]
fn a_closed_viewer_cancels_find_even_while_the_runtime_holds_the_stream() {
    let (_dir, mut viewer) = navigation_pdf();
    let stream = viewer.update(PdfMessage::SearchChanged("page".into()));
    let ticket = viewer.search.ticket.clone().unwrap();
    drop(viewer);
    assert!(ticket.is_cancelled());
    drop(stream);
}

#[test]
fn the_nearest_earlier_hit_can_settle_before_search_reaches_page_one() {
    let (_dir, mut viewer) = navigation_pdf();
    let _ = viewer.update(PdfMessage::GoTo { page: 2, point: None });
    let _ = viewer.update(PdfMessage::SearchChanged("page".into()));
    let generation = viewer.search.generation;
    let _ = viewer.search_event(generation, SearchEvent::Progress { searched: 1, total: 3 });
    let _ = viewer.search_event(generation, SearchEvent::Matches {
        page: 1, hits: vec![hit(100.), hit(200.)],
    });
    assert_eq!(viewer.search.current, Some(0), "the native match is already usable");
    let _ = viewer.search_event(generation, SearchEvent::Progress { searched: 2, total: 3 });
    assert_eq!(viewer.search.current, Some(0));
    let _ = viewer.search_event(generation, SearchEvent::Matches {
        page: 0, hits: vec![hit(100.)],
    });
    assert_eq!(viewer.search.current, Some(1));
    assert_eq!(viewer.search.matches[1].0, 1);
}

#[test]
fn a_native_hit_on_the_origin_stays_selected_when_ocr_adds_a_word_above_it() {
    let (_dir, mut viewer) = navigation_pdf();
    let _ = viewer.set_live_text_enabled(true);
    let _ = viewer.update(PdfMessage::SearchChanged("page".into()));
    let generation = viewer.search.generation;
    let _ = viewer.search_event(generation, SearchEvent::Matches {
        page: 0, hits: vec![hit(300.)],
    });
    assert_eq!(viewer.search.current, Some(0));
    let _ = viewer.search_event(generation, SearchEvent::NeedsReading { page: 0 });
    let _ = viewer.search_event(generation, SearchEvent::Progress { searched: 1, total: 3 });
    assert_eq!(viewer.search.current, Some(0));
    let before = viewer.view;
    viewer.append_patch_matches(0, vec![hit(100.)]);
    assert_eq!(viewer.search.current, Some(1));
    assert_eq!(viewer.search.matches[0].1.bounds().y0, 100.);
    assert_eq!(viewer.search.matches[1].1.bounds().y0, 300.);
    assert_eq!(viewer.view, before);
}

#[test]
fn a_match_across_a_line_break_counts_once_and_marks_both_lines() {
    let (_dir, mut viewer) = navigation_pdf();
    let across = Hit {
        quads: vec![
            Rect::new(400., 100., 560., 112.).into(),
            Rect::new(50., 116., 90., 128.).into(),
        ],
        ..Hit::default()
    };
    viewer.append_search_matches(0, vec![across, hit(300.)]);
    assert_eq!(viewer.search.matches.len(), 2, "two matches, not three");
    let _ = viewer.update(PdfMessage::NextMatch);
    let marks: Vec<(Rect, bool)> = viewer.page_matches(0).collect();
    assert_eq!(marks.len(), 3, "a mark for each line of each match");
    assert_eq!(
        marks.iter().filter(|(_, current)| *current).count(),
        2,
        "both lines of the current match are current"
    );
    let _ = viewer.update(PdfMessage::NextMatch);
    assert_eq!(viewer.search.current, Some(1), "Next goes to the second match, once");
}

#[test]
fn matches_from_a_page_read_late_keep_document_order() {
    let (_dir, mut viewer) = navigation_pdf();
    viewer.append_search_matches(0, vec![hit(100.)]);
    viewer.append_search_matches(2, vec![hit(100.), hit(200.)]);
    let _ = viewer.update(PdfMessage::NextMatch);
    let _ = viewer.update(PdfMessage::NextMatch);
    assert_eq!(viewer.search.current, Some(1));
    // A scanned page in between is read later and its match arrives last.
    viewer.append_search_matches(1, vec![hit(150.)]);
    let pages: Vec<usize> = viewer.search.matches.iter().map(|(page, _)| *page).collect();
    assert_eq!(pages, [0, 1, 2, 2]);
    assert_eq!(
        viewer.search.current,
        Some(2),
        "the current match stays the same match"
    );
    let _ = viewer.update(PdfMessage::NextMatch);
    assert_eq!(viewer.search.current, Some(3));
}

#[test]
fn page_marks_stay_local_and_keep_focus_as_earlier_pages_arrive() {
    let (_dir, mut viewer) = navigation_pdf();
    viewer.append_search_matches(2, vec![hit(100.), hit(300.)]);
    viewer.select_match(1);
    viewer.append_search_matches(0, vec![hit(40.), hit(90.)]);
    viewer.append_patch_matches(2, vec![hit(100.), hit(200.)]);
    assert_eq!(viewer.page_matches(1).count(), 0);
    assert!(viewer.page_matches(0).all(|(_, current)| !current));
    assert_eq!(viewer.search.current, Some(4));
    assert_eq!(
        viewer.page_matches(2).map(|(r, current)| (r.y0, current)).collect::<Vec<_>>(),
        [(100., false), (200., false), (300., true)]
    );
}

#[test]
fn the_current_match_focuses_when_it_moves_but_not_while_typing_on() {
    let (_dir, mut viewer) = navigation_pdf();
    viewer.append_search_matches(0, vec![hit(100.), hit(300.)]);
    let _ = viewer.update(PdfMessage::NextMatch);
    let first = viewer.search.focused_at.expect("focus starts");
    // The same first match, found again as the word grows.
    viewer.search.current = None;
    viewer.select_match(0);
    assert_eq!(viewer.search.focused_at, Some(first));
    let place = viewer.search.focused_place;
    viewer.select_match(1);
    assert_ne!(viewer.search.focused_place, place, "a new place draws its focus");
    assert!(viewer.search.focused_at.unwrap() >= first);
}

/// Three 600×800 pages; the middle one says "glycogen" three times, one
/// under another (baselines 700, 500 and 300 points from the bottom).
fn glycogen_pdf() -> (tempfile::TempDir, PdfViewer) {
    glycogen_with_background(b"BT /F1 12 Tf 72 700 Td (A page about something else.) Tj ET")
}

fn glycogen_with_background(background: &[u8]) -> (tempfile::TempDir, PdfViewer) {
    use crate::pdf::test_fixtures::{assemble_pdf, stream_object};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("glycogen.pdf");
    let page = |contents: usize| {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents {contents} 0 R \
/Resources << /Font << /F1 6 0 R >> >> >>"
        )
        .into_bytes()
    };
    let objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>".to_vec(),
        page(7),
        page(8),
        page(7),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        stream_object("", background),
        stream_object(
            "",
            b"BT /F1 12 Tf 72 700 Td (glycogen one) Tj ET\n\
BT /F1 12 Tf 72 500 Td (glycogen two) Tj ET\n\
BT /F1 12 Tf 72 300 Td (glycogen three) Tj ET",
        ),
    ];
    std::fs::write(&path, assemble_pdf(&objects)).unwrap();
    let (handle, opened) = DocumentHandle::open(Arc::new(prev_pdf::mupdf_engine::MupdfEngine), path);
    let prev_pdf::worker::Opened::Ready(info) =
        prev_pdf::worker::flatten(iced::futures::executor::block_on(opened)).unwrap()
    else {
        panic!("expected an unlocked PDF")
    };
    (dir, PdfViewer::new(handle, info, RenderPool::new(1)))
}

#[test]
fn find_visits_the_current_page_before_earlier_pages_and_keeps_the_same_hit() {
    use iced::futures::{StreamExt, executor::block_on};
    let (_dir, mut viewer) = glycogen_pdf();
    let _ = viewer.update(PdfMessage::GoTo { page: 1, point: None });
    let task = viewer.update(PdfMessage::SearchChanged("o".into()));
    let mut stream = iced_runtime::task::into_stream(task).unwrap();
    let mut pages = Vec::new();
    let mut first = None;
    let mut progress = Vec::new();
    while let Some(action) = block_on(stream.next()) {
        let iced_runtime::Action::Output(PdfMessage::SearchEvent(id, event)) = action else {
            continue;
        };
        match &event {
            SearchEvent::Matches { page, .. } => pages.push(*page),
            SearchEvent::Progress { searched, .. } => progress.push(*searched),
            _ => {}
        }
        let _ = viewer.update(PdfMessage::SearchEvent(id, event));
        if let Some(i) = viewer.search.current {
            let (page, hit) = &viewer.search.matches[i];
            assert_eq!(*page, 1);
            assert_eq!(*first.get_or_insert(hit.bounds()), hit.bounds());
        }
        if progress == [1] {
            assert!(first.is_some(), "no other page is needed to choose this hit");
        }
    }
    assert_eq!(pages, [1, 2, 0]);
    assert_eq!(progress, [1, 2, 3]);
    assert!(viewer.search.finished);
    assert!(viewer.search.matches.iter().map(|m| m.0).is_sorted());
    let _ = viewer.update(PdfMessage::PreviousMatch);
    assert_eq!(viewer.search.matches[viewer.search.current.unwrap()].0, 0);
    let _ = viewer.update(PdfMessage::NextMatch);
    assert_eq!(viewer.search.matches[viewer.search.current.unwrap()].1.bounds(), first.unwrap());
}

/// Run `task` to the end and hand the viewer every Find result it gives,
/// as the window would.
fn deliver_search(viewer: &mut PdfViewer, task: Task<PdfMessage>) {
    use iced::futures::StreamExt;
    let Some(mut stream) = iced_runtime::task::into_stream(task) else {
        return;
    };
    let mut found = Vec::new();
    while let Some(action) = iced::futures::executor::block_on(stream.next()) {
        if let iced_runtime::Action::Output(
            message @ (PdfMessage::SearchEvent(..)
            | PdfMessage::SearchOcrPage { .. }
            | PdfMessage::SearchOcrPatch { .. }
            | PdfMessage::SearchOcrFinished(..)
            | PdfMessage::Fresh(..)),
        ) = action
        {
            found.push(message);
        }
    }
    for message in found {
        let more = viewer.update(message);
        deliver_search(viewer, more);
    }
}

#[test]
fn rotating_a_page_keeps_the_current_match_and_the_marks_follow_it() {
    let (_dir, mut viewer) = glycogen_pdf();
    let search = viewer.update(PdfMessage::SearchChanged("glycogen".into()));
    deliver_search(&mut viewer, search);
    assert_eq!(viewer.search.matches.len(), 3);
    let _ = viewer.update(PdfMessage::NextMatch);
    assert_eq!(viewer.search.current, Some(1), "on \"glycogen two\"");
    let before = viewer.search.matches[1].1.bounds();
    let focused = viewer.search.focused_at;

    // Turn the middle page a quarter turn clockwise, as Cmd-R does.
    let rotation = viewer.rotate_pages_at(1, Some(1));
    let mut stream = iced_runtime::task::into_stream(rotation).expect("a rotation was sent");
    let reply = loop {
        use iced::futures::StreamExt;
        match iced::futures::executor::block_on(stream.next()) {
            Some(iced_runtime::Action::Output(message)) => break message,
            Some(_) => {}
            None => panic!("no reply to the rotation"),
        }
    };
    let rerun = viewer.update(reply);
    assert_eq!(
        viewer.search.held_count(),
        Some((2, 3)),
        "while Find runs again the counter keeps saying 2 of 3"
    );
    deliver_search(&mut viewer, rerun);

    assert_eq!(viewer.search.matches.len(), 3, "still three matches");
    assert_eq!(
        viewer.search.current,
        Some(1),
        "the counter still shows the second match, not 0 of 3"
    );
    let (page, ref hit) = viewer.search.matches[1];
    assert_eq!(page, 1);
    // A quarter turn clockwise takes a point (x, y) on the 600×800 page to
    // (800 - y, x) on the 800×600 one, so the word now stands upright on
    // its side where the old one was.
    let after = hit.bounds();
    let expected = Rect::new(800. - before.y1, before.x0, 800. - before.y0, before.x1);
    assert!(
        (after.x0 - expected.x0).abs() < 2.
            && (after.y0 - expected.y0).abs() < 2.
            && (after.x1 - expected.x1).abs() < 2.
            && (after.y1 - expected.y1).abs() < 2.,
        "the mark follows the rotated word: {after:?} vs {expected:?}"
    );
    assert_eq!(viewer.search.focused_at, focused, "no fresh focus animation");
    // Turning it back the other way lands on the same word again.
    let back = viewer.rotate_pages_at(-1, Some(1));
    let mut stream = iced_runtime::task::into_stream(back).expect("a rotation was sent");
    let reply = loop {
        use iced::futures::StreamExt;
        match iced::futures::executor::block_on(stream.next()) {
            Some(iced_runtime::Action::Output(message)) => break message,
            Some(_) => {}
            None => panic!("no reply to the rotation"),
        }
    };
    let rerun = viewer.update(reply);
    deliver_search(&mut viewer, rerun);
    assert_eq!(viewer.search.current, Some(1));
    let again = viewer.search.matches[1].1.bounds();
    assert!(
        (again.x0 - before.x0).abs() < 2. && (again.y0 - before.y0).abs() < 2.,
        "back where it started: {again:?} vs {before:?}"
    );
    // Upside down, the page's matches still count in reading order, so
    // the same word keeps its number.
    let half = viewer.rotate_pages_at(2, Some(1));
    let mut stream = iced_runtime::task::into_stream(half).expect("a rotation was sent");
    let reply = loop {
        use iced::futures::StreamExt;
        match iced::futures::executor::block_on(stream.next()) {
            Some(iced_runtime::Action::Output(message)) => break message,
            Some(_) => {}
            None => panic!("no reply to the rotation"),
        }
    };
    let rerun = viewer.update(reply);
    deliver_search(&mut viewer, rerun);
    assert_eq!(viewer.search.current, Some(1), "still 2 of 3 upside down");
    let _ = viewer.update(PdfMessage::NextMatch);
    assert_eq!(viewer.search.current, Some(2), "Return goes on to the next match");
    let (_, ref last) = viewer.search.matches[2];
    let (_, ref middle) = viewer.search.matches[1];
    assert!(
        last.bounds().y0 < middle.bounds().y0,
        "upside down, \"glycogen three\" is above \"glycogen two\" yet comes after it"
    );
}

/// One page: a readable line ("Readable words about glycogen") above
/// "protein structure" printed in a font that draws each letter but never
/// says which letter it is, as in the printed questions of a science
/// homework. The file reads those letters as unreadable marks.
#[cfg(target_os = "macos")]
fn unnamed_letters_pdf() -> (tempfile::TempDir, PdfViewer) {
    unnamed_letters_pdf_with("Readable words about glycogen")
}

/// The same page with `readable` as its readable line.
fn unnamed_letters_pdf_with(readable: &str) -> (tempfile::TempDir, PdfViewer) {
    unnamed_letters_pdf_after(readable, None)
}

/// The same page, after an ordinary page reading `before`, when given.
fn unnamed_letters_pdf_after(
    readable: &str,
    before: Option<&str>,
) -> (tempfile::TempDir, PdfViewer) {
    use crate::pdf::test_fixtures::{assemble_pdf, stream_object};
    // Each letter, its Helvetica width, and the code it is drawn with.
    let letters = [
        ('c', 500),
        ('e', 556),
        ('i', 222),
        ('n', 556),
        ('o', 556),
        ('p', 556),
        ('r', 333),
        ('s', 500),
        ('t', 278),
        ('u', 556),
    ];
    let code = |letter: char| letters.iter().position(|(c, _)| *c == letter).unwrap() + 1;
    let first_proc = 8;
    let mut procs = Vec::new();
    let mut names = String::new();
    let mut differences = String::new();
    for (index, (letter, width)) in letters.iter().enumerate() {
        let id = first_proc + index;
        procs.push(stream_object(
            "",
            format!("{width} 0 d0 BT /H 1000 Tf 0 0 Td ({letter}) Tj ET").as_bytes(),
        ));
        names.push_str(&format!("/g{} {id} 0 R ", index + 1));
        differences.push_str(&format!("{} /g{} ", index + 1, index + 1));
    }
    let space = first_proc + letters.len();
    procs.push(stream_object("", b"278 0 d0"));
    names.push_str(&format!("/space {space} 0 R"));
    differences.push_str("32 /space");
    let widths: Vec<String> = (1..=32)
        .map(|code| match letters.get(code - 1) {
            Some((_, width)) => width.to_string(),
            None => "278".into(),
        })
        .collect();
    let coded: String = "protein structure"
        .chars()
        .map(|c| match c {
            ' ' => " ".to_string(),
            c => format!("\\{:03o}", code(c)),
        })
        .collect();
    let content = format!(
        "BT /F1 20 Tf 72 700 Td ({readable}) Tj ET\n\
BT /T 28 Tf 72 600 Td ({coded}) Tj ET"
    );
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /T 5 0 R /F1 6 0 R >> >> >>"
            .to_vec(),
        stream_object("", content.as_bytes()),
        format!(
            "<< /Type /Font /Subtype /Type3 /FontBBox [0 -200 1000 900] \
/FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << {names} >> \
/Encoding << /Type /Encoding /Differences [{differences}] >> \
/FirstChar 1 /LastChar 32 /Widths [{}] /Resources << /Font << /H 6 0 R >> >> >>",
            widths.join(" ")
        )
        .into_bytes(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ];
    objects.extend(procs);
    if let Some(before) = before {
        let page = objects.len() + 1;
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {} 0 R \
/Resources << /Font << /F1 6 0 R >> >> >>",
                page + 1
            )
            .into_bytes(),
        );
        objects.push(stream_object(
            "",
            format!("BT /F1 20 Tf 72 700 Td ({before}) Tj ET").as_bytes(),
        ));
        objects[1] = format!("<< /Type /Pages /Kids [{page} 0 R 3 0 R] /Count 2 >>").into_bytes();
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("unnamed.pdf");
    std::fs::write(&path, assemble_pdf(&objects)).unwrap();
    let (handle, opened) = DocumentHandle::open(Arc::new(prev_pdf::mupdf_engine::MupdfEngine), path);
    let prev_pdf::worker::Opened::Ready(info) =
        prev_pdf::worker::flatten(iced::futures::executor::block_on(opened)).unwrap()
    else {
        panic!("expected an unlocked PDF")
    };
    (dir, PdfViewer::new(handle, info, RenderPool::new(1)))
}

#[cfg(target_os = "macos")]
#[test]
fn printed_words_the_file_does_not_name_are_found_where_they_are_printed() {
    let (_dir, mut viewer) = unnamed_letters_pdf();
    let search = viewer.update(PdfMessage::SearchChanged("protein".into()));
    deliver_search(&mut viewer, search);
    assert_eq!(
        viewer.search.matches.len(),
        1,
        "the printed \"protein\" is found once: {:?}",
        viewer.search.matches
    );
    let (page, ref hit) = viewer.search.matches[0];
    assert_eq!(page, 0);
    // Printed at baseline 600 from the bottom, 28 points tall: 164–200
    // points from the top, starting at x = 72.
    let at = hit.bounds();
    assert!(
        at.y0 > 160. && at.y1 < 205. && at.x0 > 66. && at.x0 < 80. && at.x1 < 200.,
        "the mark sits on the printed word: {at:?}"
    );
    assert_eq!(viewer.search.current, Some(0), "and Find goes to it");

    // Words the file spells out are found once, not again from the picture.
    let search = viewer.update(PdfMessage::SearchChanged("glycogen".into()));
    deliver_search(&mut viewer, search);
    assert_eq!(viewer.search.matches.len(), 1);

    // The words read from the picture are kept, so the next search finds
    // them at once.
    let search = viewer.update(PdfMessage::SearchChanged("structure".into()));
    assert_eq!(viewer.search.matches.len(), 1, "found before the page is read again");
    deliver_search(&mut viewer, search);
    assert_eq!(viewer.search.matches.len(), 1);
}

/// Independent check (Opus review of wish 189): while the picture of a page
/// with unreadable letters is still being read, Find must still say it is
/// working, which is what puts the "+" on the counter ("1 of 1+"). Only when
/// the reading is done may the count read as final.
#[cfg(target_os = "macos")]
#[test]
fn opus_counter_says_more_may_come_while_a_page_is_still_being_read() {
    use iced::futures::StreamExt;
    let (_dir, mut viewer) = unnamed_letters_pdf();
    let search = viewer.update(PdfMessage::SearchChanged("glycogen".into()));
    // Deliver the file's own search only; hold back the reading of the
    // page's picture, as when macOS is still loading its recognition.
    let mut own = Vec::new();
    if let Some(mut stream) = iced_runtime::task::into_stream(search) {
        while let Some(action) = iced::futures::executor::block_on(stream.next()) {
            if let iced_runtime::Action::Output(message @ PdfMessage::SearchEvent(..)) = action {
                own.push(message);
            }
        }
    }
    let mut reading = Vec::new();
    for message in own {
        reading.push(viewer.update(message));
    }
    assert!(viewer.search.finished, "the file's own search is done");
    assert_eq!(viewer.search.matches.len(), 1, "the readable \"glycogen\"");
    assert!(
        viewer.search.ocr_scanning.is_some(),
        "the page's picture is still being read, so the counter must end in \"+\""
    );
    for task in reading {
        deliver_search(&mut viewer, task);
    }
    assert!(
        viewer.search.ocr_scanning.is_none(),
        "reading done: the count is final"
    );
    assert_eq!(viewer.search.matches.len(), 1);
}

/// Independent coupled check: a match supplied by the new OCR patch must
/// survive rotation too, rather than silently selecting a native word.
#[cfg(target_os = "macos")]
#[test]
fn sol_rotating_a_recognised_printed_match_keeps_that_match() {
    let (_dir, mut viewer) = unnamed_letters_pdf();
    let task = viewer.update(PdfMessage::SearchChanged("protein".into()));
    deliver_search(&mut viewer, task);
    assert_eq!(viewer.search.matches.len(), 1);
    assert_eq!(viewer.search.current, Some(0));
    let before = viewer.search.matches[0].1.bounds();
    let task = viewer.rotate_pages_at(1, Some(0));
    use iced::futures::StreamExt;
    let mut stream = iced_runtime::task::into_stream(task).unwrap();
    let reply = loop {
        match iced::futures::executor::block_on(stream.next()) {
            Some(iced_runtime::Action::Output(message)) => break message,
            Some(_) => {},
            None => panic!("rotation returned no result"),
        }
    };
    let task = viewer.update(reply);
    deliver_search(&mut viewer, task);
    assert_eq!(viewer.search.matches.len(), 1, "the printed word is still found");
    assert_eq!(viewer.search.current, Some(0), "the current printed word survives rotation");
    let expected = Rect::new(792. - before.y1, before.x0, 792. - before.y0, before.x1);
    let actual = viewer.search.matches[0].1.bounds();
    assert!((actual.x0 - expected.x0).abs() < 6. && (actual.y0 - expected.y0).abs() < 6.);
}

/// Wish 190 with a word read from the picture: a page's readable and
/// printed matches keep their numbers when the page is turned.
#[cfg(target_os = "macos")]
#[test]
fn turning_a_page_keeps_the_numbers_of_its_read_and_printed_matches() {
    let (_dir, mut viewer) = unnamed_letters_pdf_with("Readable words about protein");
    let task = viewer.update(PdfMessage::SearchChanged("protein".into()));
    deliver_search(&mut viewer, task);
    assert_eq!(viewer.search.matches.len(), 2, "the readable and the printed word");
    // Second: the printed word, below the readable one.
    let task = viewer.update(PdfMessage::NextMatch);
    let _ = task;
    assert_eq!(viewer.search.current, Some(1));
    let printed = viewer.search.matches[1].1.bounds();
    assert!(printed.y0 > viewer.search.matches[0].1.bounds().y0);
    for turn in 1..=2 {
        let task = viewer.rotate_pages_at(1, Some(0));
        use iced::futures::StreamExt;
        let mut stream = iced_runtime::task::into_stream(task).unwrap();
        let reply = loop {
            match iced::futures::executor::block_on(stream.next()) {
                Some(iced_runtime::Action::Output(message)) => break message,
                Some(_) => {}
                None => panic!("rotation returned no result"),
            }
        };
        let task = viewer.update(reply);
        deliver_search(&mut viewer, task);
        assert_eq!(viewer.search.matches.len(), 2, "turn {turn}: both still found");
        assert_eq!(
            viewer.search.current,
            Some(1),
            "turn {turn}: the printed word is still the second match"
        );
    }
}

/// Wish 193 + Wish 212: once a page's printed words have been read from its
/// picture, starting a new search on page 1 still lands on page 1's match
/// (not page 2's cached OCR match that arrives first), while starting on page
/// 2 lands on page 2's match (current page first).
#[cfg(target_os = "macos")]
#[test]
fn a_new_search_starts_on_the_first_match_after_pages_were_read() {
    let (_dir, mut viewer) =
        unnamed_letters_pdf_after("Readable words about glycogen", Some("A first page about protein"));
    let task = viewer.update(PdfMessage::SearchChanged("protein".into()));
    deliver_search(&mut viewer, task);
    let pages: Vec<usize> = viewer.search.matches.iter().map(|(page, _)| *page).collect();
    assert_eq!(pages, vec![0, 1], "the first page's word, then the printed one");
    assert_eq!(viewer.search.current, Some(0), "the first search starts on page 1");
    // Searching "glycogen" moves to page 2; searching "protein" while on page 2
    // stays on page 2 (wish 212: current page first).
    let task = viewer.update(PdfMessage::SearchChanged("glycogen".into()));
    deliver_search(&mut viewer, task);
    assert_eq!(viewer.current, 1, "glycogen is on page 2");
    let task = viewer.update(PdfMessage::SearchChanged("protein".into()));
    deliver_search(&mut viewer, task);
    assert_eq!(viewer.search.matches.len(), 2);
    assert_eq!(
        viewer.search.current,
        Some(1),
        "starting a search on page 2 lands on page 2's match (\"2 of 2\")"
    );
    // Returning to page 1 and searching "protein" again (with page 2's OCR
    // reading already cached and ready immediately) still lands on page 1 (wish 193).
    let _ = viewer.update(PdfMessage::GoTo { page: 0, point: None });
    assert_eq!(viewer.current, 0);
    let task = viewer.update(PdfMessage::SearchChanged("protein".into()));
    deliver_search(&mut viewer, task);
    assert_eq!(viewer.search.matches.len(), 2);
    assert_eq!(
        viewer.search.current,
        Some(0),
        "starting a search on page 1 lands on page 1's match (\"1 of 2\"), not page 2's cached OCR"
    );
}

/// Wish 209: a page's reading that was already on its way when a turn ran
/// Find again still counts. Here page 2's printed word is read, the
/// result is held back (as a slow reading on a busy Mac would be), page 1
/// is turned, and the held result comes in before the new search finishes.
/// The new search then treats page 2 as read, so its word must be counted.
#[cfg(target_os = "macos")]
#[test]
fn a_reading_that_lands_after_a_turn_still_counts() {
    use iced::futures::StreamExt;
    let (_dir, mut viewer) =
        unnamed_letters_pdf_after("Readable words about glycogen", Some("A first page about protein"));
    let messages = |task: Task<PdfMessage>| -> Vec<PdfMessage> {
        let Some(mut stream) = iced_runtime::task::into_stream(task) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        while let Some(action) = iced::futures::executor::block_on(stream.next()) {
            if let iced_runtime::Action::Output(message) = action {
                out.push(message);
            }
        }
        out
    };
    // The first search: page 1's word comes in; page 2 waits to be read.
    let task = viewer.update(PdfMessage::SearchChanged("protein".into()));
    let mut reading = Task::none();
    for message in messages(task) {
        let more = viewer.update(message);
        reading = Task::batch([reading, more]);
    }
    assert_eq!(viewer.search.matches.len(), 1, "page 1's word, before reading");
    assert!(viewer.search.ocr_scanning.is_some(), "page 2 waits to be read");
    // Page 2 is read, but its result is held back.
    let held: Vec<PdfMessage> = messages(reading)
        .into_iter()
        .filter(|message| {
            matches!(message, PdfMessage::Fresh(_, inner)
                if matches!(**inner, PdfMessage::SearchOcrPatch { page: 1, .. }))
        })
        .collect();
    assert_eq!(held.len(), 1, "page 2's printed word was read");
    // Page 1 is turned, which runs Find again.
    let turn = viewer.rotate_pages_at(1, Some(0));
    let reply = messages(turn).into_iter().next().expect("the turn's result");
    let search = viewer.update(reply);
    // The held reading lands before the new search has finished.
    for message in held {
        let _ = viewer.update(message);
    }
    deliver_search(&mut viewer, search);
    let pages: Vec<usize> = viewer.search.matches.iter().map(|(page, _)| *page).collect();
    assert_eq!(pages, vec![0, 1], "both words are counted after the turn");
    assert!(viewer.search.ocr_scanning.is_none(), "and nothing is left to read");
}

/// Wish 209, as it went on the real window: the window holds its own parse
/// of page 2 (it was drawn), page 1 is turned while page 2's first reading
/// is still on its way, and the reader parses every page again after the
/// turn. Page 2's reading for the new search must count, though it was read
/// from another parse of the page than the one the window holds.
#[cfg(target_os = "macos")]
#[test]
fn a_page_read_again_after_another_page_turned_counts() {
    use iced::futures::StreamExt;
    let (_dir, mut viewer) =
        unnamed_letters_pdf_after("Readable words about glycogen", Some("A first page about protein"));
    let messages = |task: Task<PdfMessage>| -> Vec<PdfMessage> {
        let Some(mut stream) = iced_runtime::task::into_stream(task) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        while let Some(action) = iced::futures::executor::block_on(stream.next()) {
            if let iced_runtime::Action::Output(message) = action {
                out.push(message);
            }
        }
        out
    };
    // Page 2 is on screen: the window holds its parse.
    let shown = iced::futures::executor::block_on(viewer.handle.display(1))
        .unwrap()
        .unwrap();
    let _ = viewer.update(PdfMessage::DisplayReady(1, Some(SharedDisplay(shown))));
    // The first search; its reading of page 2 is still on its way.
    let task = viewer.update(PdfMessage::SearchChanged("protein".into()));
    for message in messages(task) {
        let _ = viewer.update(message);
    }
    assert!(viewer.search.ocr_scanning.is_some(), "page 2 waits to be read");
    // Page 1 is turned, which runs Find again; page 2 is read for it.
    let turn = viewer.rotate_pages_at(1, Some(0));
    let reply = messages(turn).into_iter().next().expect("the turn's result");
    let search = viewer.update(reply);
    deliver_search(&mut viewer, search);
    let pages: Vec<usize> = viewer.search.matches.iter().map(|(page, _)| *page).collect();
    assert_eq!(pages, vec![0, 1], "page 2's printed word counts after the turn");
    assert!(viewer.search.ocr_scanning.is_none(), "and nothing is left to read");
}

/// Wish #212: a new PDF search checks the reader's current page first, then
/// jumps forward to the nearest following page that matches, and wraps around
/// to page 1 only when no match exists on or after the current page.
#[test]
fn a_new_search_starts_on_the_current_page_then_forward_and_wraps_last() {
    use crate::pdf::test_fixtures::{assemble_pdf, stream_object};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("forward-find.pdf");
    // 5 pages: "glycogen" on pages 1, 3, 5 (0-based: 0, 2, 4); "alpha" only on pages 1, 2 (0, 1).
    let texts = [
        "Page one alpha glycogen",
        "Page two alpha only",
        "Page three glycogen here",
        "Page four plain notes",
        "Page five glycogen end",
    ];
    let mut objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 5 /Kids [3 0 R 4 0 R 5 0 R 6 0 R 7 0 R] >>".to_vec(),
    ];
    for page in 0..5 {
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 13 0 R >> >> /Contents {} 0 R >>",
                8 + page
            )
            .into_bytes(),
        );
    }
    for line in texts {
        objects.push(stream_object(
            "",
            format!("BT /F1 18 Tf 72 700 Td ({line}) Tj ET").as_bytes(),
        ));
    }
    objects.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec());
    std::fs::write(&path, assemble_pdf(&objects)).unwrap();

    let (handle, opened) = DocumentHandle::open(Arc::new(prev_pdf::mupdf_engine::MupdfEngine), path);
    let prev_pdf::worker::Opened::Ready(info) =
        prev_pdf::worker::flatten(iced::futures::executor::block_on(opened)).unwrap()
    else {
        panic!("expected an unlocked PDF")
    };
    let mut viewer = PdfViewer::new(handle, info, RenderPool::new(1));
    let _ = viewer.set_live_text_enabled(false);

    // On page 1 (0): lands on page 1's match (index 0).
    let _ = viewer.update(PdfMessage::GoTo { page: 0, point: None });
    let task = viewer.update(PdfMessage::SearchChanged("glycogen".into()));
    deliver_search(&mut viewer, task);
    assert_eq!(viewer.search.matches.len(), 3);
    assert_eq!(viewer.search.current, Some(0));
    assert_eq!(viewer.search.matches[0].0, 0);

    // On page 2 (1, no match; page 1 behind, page 3 ahead): moves FORWARD to page 3 (index 1).
    let _ = viewer.update(PdfMessage::GoTo { page: 1, point: None });
    let task = viewer.update(PdfMessage::SearchChanged("glycogen".into()));
    deliver_search(&mut viewer, task);
    assert_eq!(viewer.search.current, Some(1), "from page 2, move forward to page 3, not back to page 1");
    assert_eq!(viewer.search.matches[1].0, 2);

    // On page 3 (2, has match): stays on page 3 (index 1).
    let _ = viewer.update(PdfMessage::GoTo { page: 2, point: None });
    let task = viewer.update(PdfMessage::SearchChanged("glycogen".into()));
    deliver_search(&mut viewer, task);
    assert_eq!(viewer.search.current, Some(1), "from page 3, stay on page 3");

    // On page 4 (3, no match; page 5 ahead): moves FORWARD to page 5 (index 2).
    let _ = viewer.update(PdfMessage::GoTo { page: 3, point: None });
    let task = viewer.update(PdfMessage::SearchChanged("glycogen".into()));
    deliver_search(&mut viewer, task);
    assert_eq!(viewer.search.current, Some(2), "from page 4, move forward to page 5");
    assert_eq!(viewer.search.matches[2].0, 4);

    // On page 4 (3), searching "alpha" (only on pages 1 and 2): no match ahead ->
    // wish #215 steps BACKWARD from the current page to the nearest earlier page (page 2, index 1).
    let _ = viewer.update(PdfMessage::GoTo { page: 3, point: None });
    let task = viewer.update(PdfMessage::SearchChanged("alpha".into()));
    deliver_search(&mut viewer, task);
    assert_eq!(viewer.search.matches.len(), 2);
    assert_eq!(
        viewer.search.current,
        Some(1),
        "with no match ahead, step backward from current page to nearest earlier page (page 2)"
    );
    assert_eq!(viewer.search.matches[1].0, 1);

    // When the nearest earlier page has multiple matches, land on the first match on that page.
    let _ = viewer.update(PdfMessage::GoTo { page: 4, point: None });
    let _ = viewer.update(PdfMessage::SearchChanged("beta".into()));
    let generation = viewer.search.generation;
    let _ = viewer.update(PdfMessage::SearchEvent(
        generation,
        SearchEvent::Matches {
            page: 0,
            hits: vec![hit(100.0)],
        },
    ));
    let _ = viewer.update(PdfMessage::SearchEvent(
        generation,
        SearchEvent::Matches {
            page: 2,
            hits: vec![hit(120.0), hit(260.0)],
        },
    ));
    let _ = viewer.update(PdfMessage::SearchEvent(generation, SearchEvent::Finished));
    assert_eq!(viewer.search.matches.len(), 3);
    assert_eq!(
        viewer.search.current,
        Some(1),
        "on nearest earlier page 3 with two hits, select its first hit (index 1)"
    );
    assert_eq!(viewer.search.matches[1].0, 2);
}

/// Wishes #215 and #274: use the nearest earlier native hit when nothing
/// matches forward. A closer word found by OCR must not take over the view.
#[test]
fn backward_fallback_keeps_the_earlier_native_hit_during_forward_and_nearer_backward_ocr() {
    let (_dir, mut viewer) = glycogen_pdf();
    let _ = viewer.set_live_text_enabled(true);
    let display = iced::futures::executor::block_on(viewer.handle.display(1))
        .unwrap()
        .unwrap();

    // 3-page glycogen_pdf (pages 0, 1, 2): start on page 3 (index 2).
    // Native match on page 1 (index 0); page 3 (index 2, forward/current) and
    // page 2 (index 1, nearer backward) both need OCR.
    let setup = |viewer: &mut PdfViewer| -> u64 {
        let _ = viewer.update(PdfMessage::GoTo { page: 2, point: None });
        viewer.ocr_pages.clear();
        viewer.ocr_patches.clear();
        viewer.ocr_forced_native.clear();
        viewer.ocr_attempted.clear();
        let _ = viewer.update(PdfMessage::SearchChanged("protein".into()));
        let generation = viewer.search.generation;
        let _ = viewer.update(PdfMessage::SearchEvent(
            generation,
            SearchEvent::Matches {
                page: 0,
                hits: vec![hit(100.0)],
            },
        ));
        let _ = viewer.update(PdfMessage::SearchEvent(
            generation,
            SearchEvent::NeedsReading { page: 1 },
        ));
        let _ = viewer.update(PdfMessage::SearchEvent(
            generation,
            SearchEvent::NeedsReading { page: 2 },
        ));
        viewer.search.finished = true;
        viewer.search.ocr_scanning = Some((0, 2));
        viewer.select_first_when_settled();
        assert_eq!((viewer.current, viewer.search.current), (0, Some(0)));
        // Current page 3 finishes OCR with 0 matches.
        let _ = viewer.update(PdfMessage::SearchOcrPage {
            generation,
            page: 2,
            read_from: SharedDisplay(display.clone()),
            text: Arc::new(TextLayout::default()),
            matches: Vec::new(),
            scanned: 1,
            total: 2,
        });
        assert_eq!((viewer.current, viewer.search.current), (0, Some(0)));
        generation
    };

    // Case 1: a nearer backward match joins the list without moving the reader.
    let generation = setup(&mut viewer);
    let _ = viewer.update(PdfMessage::SearchOcrPage {
        generation,
        page: 1,
        read_from: SharedDisplay(display.clone()),
        text: Arc::new(TextLayout::default()),
        matches: vec![hit(200.0)],
        scanned: 2,
        total: 2,
    });
    assert_eq!(viewer.search.matches.len(), 2);
    assert_eq!((viewer.current, viewer.search.current), (0, Some(0)));
    assert_eq!(viewer.search.matches[1].0, 1);

    // Case 2: nearer backward page 2 yields 0 matches.
    let generation = setup(&mut viewer);
    let _ = viewer.update(PdfMessage::SearchOcrPage {
        generation,
        page: 1,
        read_from: SharedDisplay(display.clone()),
        text: Arc::new(TextLayout::default()),
        matches: Vec::new(),
        scanned: 2,
        total: 2,
    });
    assert_eq!(viewer.search.matches.len(), 1);
    assert_eq!(viewer.search.current, Some(0));
    assert_eq!(
        viewer.search.matches[0].0, 0,
        "empty OCR on page 2 keeps earlier native page 1"
    );

    // Case 3: nearer backward page 2 is skipped.
    let generation = setup(&mut viewer);
    let _ = viewer.update(PdfMessage::SearchOcrFinished(generation));
    assert_eq!(viewer.search.current, Some(0));
    assert_eq!(viewer.search.matches[0].0, 0);

    // Case 4: a hit on the chosen earlier page itself can have a patch above it.
    let setup_same_page_patch = |viewer: &mut PdfViewer| -> u64 {
        let _ = viewer.update(PdfMessage::GoTo { page: 2, point: None });
        viewer.ocr_pages.clear();
        viewer.ocr_patches.clear();
        viewer.ocr_forced_native.clear();
        viewer.ocr_attempted.clear();
        let _ = viewer.update(PdfMessage::SearchChanged("protein".into()));
        let generation = viewer.search.generation;
        let _ = viewer.update(PdfMessage::SearchEvent(
            generation,
            SearchEvent::Matches {
                page: 1,
                hits: vec![hit(300.0)],
            },
        ));
        let _ = viewer.update(PdfMessage::SearchEvent(
            generation,
            SearchEvent::NeedsReading { page: 1 },
        ));
        viewer.search.finished = true;
        viewer.search.ocr_scanning = Some((0, 1));
        viewer.select_first_when_settled();
        assert_eq!((viewer.current, viewer.search.current), (1, Some(0)));
        generation
    };

    // Subcase 4a: a patch at y = 100 moves the index of y = 300.
    let generation = setup_same_page_patch(&mut viewer);
    let _ = viewer.update(PdfMessage::SearchOcrPatch {
        generation,
        page: 1,
        read_from: SharedDisplay(display.clone()),
        patch: Arc::new(TextLayout::default()),
        matches: vec![hit(100.0)],
        scanned: 1,
        total: 1,
    });
    assert_eq!(viewer.search.matches.len(), 2);
    assert_eq!(viewer.search.current, Some(1));
    assert_eq!(viewer.search.matches[0].1.bounds().y0, 100.0);
    assert_eq!(viewer.search.matches[1].1.bounds().y0, 300.0);

    // Subcase 4b: an empty patch keeps y = 300.
    let generation = setup_same_page_patch(&mut viewer);
    let _ = viewer.update(PdfMessage::SearchOcrPatch {
        generation,
        page: 1,
        read_from: SharedDisplay(display.clone()),
        patch: Arc::new(TextLayout::default()),
        matches: Vec::new(),
        scanned: 1,
        total: 1,
    });
    assert_eq!(viewer.search.matches.len(), 1);
    assert_eq!(viewer.search.current, Some(0));
    assert_eq!(viewer.search.matches[0].1.bounds().y0, 300.0);
}

/// Wishes #212 and #274: select the first native hit forward while the
/// origin page awaits recognition. A late origin hit goes before it.
#[test]
fn nearer_pending_scan_does_not_block_or_replace_a_later_native_hit() {
    let (_dir, mut viewer) = glycogen_pdf();
    let _ = viewer.set_live_text_enabled(true);
    let _ = viewer.update(PdfMessage::GoTo { page: 1, point: None });

    let setup_native_before_finished = |viewer: &mut PdfViewer| -> u64 {
        let _ = viewer.update(PdfMessage::GoTo { page: 1, point: None });
        viewer.ocr_pages.clear();
        viewer.ocr_patches.clear();
        viewer.ocr_forced_native.clear();
        viewer.ocr_attempted.clear();
        let _ = viewer.update(PdfMessage::SearchChanged("protein".into()));
        let generation = viewer.search.generation;
        // Another background OCR request has started but has not completed.
        viewer.ocr_attempted.insert(1);
        let _ = viewer.update(PdfMessage::SearchEvent(
            generation,
            SearchEvent::NeedsReading { page: 1 },
        ));
        let _ = viewer.update(PdfMessage::SearchEvent(
            generation,
            SearchEvent::Progress {
                searched: 2,
                total: 3,
            },
        ));
        let _ = viewer.update(PdfMessage::SearchEvent(
            generation,
            SearchEvent::Matches {
                page: 2,
                hits: vec![hit(300.0)],
            },
        ));
        assert_eq!((viewer.current, viewer.search.current), (2, Some(0)));
        // Native search finishes; OCR is still running (simulate ocr_scanning = Some).
        viewer.search.finished = true;
        viewer.search.ocr_scanning = Some((0, 1));
        viewer.select_first_when_settled();
        assert_eq!((viewer.current, viewer.search.current), (2, Some(0)));
        generation
    };

    // Dummy display handle for OCR reply messages.
    let display = iced::futures::executor::block_on(viewer.handle.display(1))
        .unwrap()
        .unwrap();

    // Case 1: nearer scanned page 2 yields a match before the selected word.
    let generation = setup_native_before_finished(&mut viewer);
    let _ = viewer.update(PdfMessage::SearchOcrPage {
        generation,
        page: 1,
        read_from: SharedDisplay(display.clone()),
        text: Arc::new(TextLayout::default()),
        matches: vec![hit(200.0)],
        scanned: 1,
        total: 1,
    });
    assert_eq!(viewer.search.matches.len(), 2);
    assert_eq!((viewer.current, viewer.search.current), (2, Some(1)));
    assert_eq!(viewer.search.matches[0].0, 1);
    assert_eq!(viewer.search.matches[1].0, 2);

    // Case 2: nearer scanned page 2 yields zero matches.
    let generation = setup_native_before_finished(&mut viewer);
    let _ = viewer.update(PdfMessage::SearchOcrPage {
        generation,
        page: 1,
        read_from: SharedDisplay(display),
        text: Arc::new(TextLayout::default()),
        matches: Vec::new(),
        scanned: 1,
        total: 1,
    });
    assert_eq!(viewer.search.matches.len(), 1);
    assert_eq!(viewer.search.current, Some(0));
    assert_eq!(
        viewer.search.matches[0].0, 2,
        "zero-match OCR on page 2 keeps page 3"
    );

    // Case 3: even with only a final completion, keep the current word.
    let generation = setup_native_before_finished(&mut viewer);
    let _ = viewer.update(PdfMessage::SearchOcrFinished(generation));
    assert_eq!(viewer.search.matches.len(), 1);
    assert_eq!(viewer.search.current, Some(0));
    assert_eq!(
        viewer.search.matches[0].0, 2,
        "finishing recognition keeps page 3 selected"
    );
}

#[test]
fn search_result_tracks_the_same_word_across_ocr_insertions_and_rejects_stale_queries() {
    let (_dir, mut viewer) = navigation_pdf();
    // OCR missed these printed words, so only the added patch is a scan hit.
    viewer.ocr_pages.insert(2);
    viewer.append_search_matches(2, vec![hit(100.), hit(300.)]);
    let choose = PdfMessage::ChooseMatch {
        generation: viewer.search.generation,
        page: 2,
        hit: Box::new(hit(300.)),
    };
    viewer.append_patch_matches(2, vec![hit(200.)]);
    viewer.ocr_pages.insert(0);
    viewer.append_recognized_matches(0, vec![hit(90.)]);
    assert_eq!(viewer.search.groups, [0, 2]);
    assert_eq!(viewer.search.matches.iter().map(|(_, h)| h.from_ocr).collect::<Vec<_>>(), [true, false, true, false]);
    let _ = viewer.update(choose.clone());
    assert_eq!(viewer.search.current, Some(3));
    assert_eq!(viewer.current, 2);
    viewer.search.generation += 1;
    viewer.select_match(0);
    let _ = viewer.update(choose);
    assert_eq!(viewer.search.current, Some(0));
}

#[test]
fn property_p4_visible_find_tracks_late_ocr_and_page_turns() {
    let mut rng = random::Rng::new(0xc06e_0004);
    for round in 0..8 {
        let y = 200 + rng.usize(450);
        let content = format!(
            "BT /F1 12 Tf 72 {y} Td (glycogen) Tj ET 1 g 60 {} 150 35 re f",
            y - 10
        );
        let (_dir, mut viewer) = glycogen_with_background(content.as_bytes());
        let _ = viewer.set_live_text_enabled(false);
        let origin = rng.usize(3);
        let _ = viewer.update(PdfMessage::GoTo {
            page: origin,
            point: None,
        });
        let task = viewer.update(PdfMessage::SearchChanged("glycogen".into()));
        deliver_search(&mut viewer, task);
        assert_eq!(
            viewer
                .search
                .matches
                .iter()
                .map(|m| m.0)
                .collect::<Vec<_>>(),
            [1, 1, 1]
        );
        assert_eq!(viewer.search.current, Some(0));
        // Rotate during Find. The covered words must stay hidden after
        // the viewer rebuilds the search against the edited page.
        let turns = 1 + rng.usize(3) as i32;
        let rotation = viewer.rotate_pages_at(turns, Some(1));
        let mut stream = iced_runtime::task::into_stream(rotation).unwrap();
        let reply = loop {
            use iced::futures::StreamExt;
            match iced::futures::executor::block_on(stream.next()) {
                Some(iced_runtime::Action::Output(message)) => break message,
                Some(_) => {}
                None => panic!("missing rotation result"),
            }
        };
        let rerun = viewer.update(reply);
        deliver_search(&mut viewer, rerun);
        assert_eq!(viewer.search.matches.len(), 3);
        assert_eq!(viewer.search.current, Some(0));
        let chosen = viewer.search.matches[0].1.bounds();
        let order = if round % 2 == 0 { [2, 0] } else { [0, 2] };
        for (i, page) in order.into_iter().enumerate() {
            viewer.ocr_pages.insert(page);
            viewer.append_recognized_matches(page, vec![hit(50. + rng.usize(120) as f32)]);
            assert_eq!(viewer.search.matches.len(), 4 + i);
            let current = &viewer.search.matches[viewer.search.current.unwrap()];
            assert_eq!((current.0, current.1.bounds()), (1, chosen));
        }
        assert_eq!(viewer.search.groups, [0, 1, 2]);
        let page = rng.usize(3);
        let _ = viewer.update(PdfMessage::GoTo { page, point: None });
        let stale = viewer.search.generation;
        let _ = viewer.update(PdfMessage::SearchChanged("new query".into()));
        let _ = viewer.update(PdfMessage::SearchEvent(
            stale,
            SearchEvent::Matches {
                page,
                hits: vec![hit(23.)],
            },
        ));
        assert!(viewer.search.matches.is_empty());
        assert_eq!(viewer.current, page);
    }
}

#[test]
fn clicked_result_replaces_live_preview_as_one_reversible_jump() {
    let (_dir, mut viewer) = navigation_pdf();
    let origin = viewer.here().unwrap();
    let _ = viewer.update(PdfMessage::SearchChanged("section".into()));
    viewer.search.finished = true;
    viewer.append_search_matches(1, vec![hit(100.)]);
    assert_eq!(viewer.current, 1);
    viewer.append_search_matches(2, vec![hit(400.)]);
    let choose = PdfMessage::ChooseMatch {
        generation: viewer.search.generation, page: 2, hit: Box::new(hit(400.)),
    };
    let _ = viewer.update(choose.clone());
    let destination = viewer.here().unwrap();
    assert_eq!(destination.0, 2);
    let _ = viewer.update(choose);
    assert_eq!(viewer.back, [origin]);
    let _ = viewer.travel(true);
    assert_eq!(viewer.here(), Some(origin));
    let _ = viewer.travel(false);
    assert_eq!(viewer.here(), Some(destination));
}
