//! Find's matches in the PDF viewer: one match per place, in
//! document order, however late a scanned page's matches arrive.

use super::tests::navigation_pdf;
use super::*;
use iced::futures::{StreamExt, executor::block_on};

fn hit(page_y: f32) -> Hit {
    Hit::from(Rect::new(50., page_y, 90., page_y + 12.))
}

fn messages(task: Task<PdfMessage>) -> Vec<PdfMessage> {
    let mut out = Vec::new();
    if let Some(mut stream) = iced_runtime::task::into_stream(task) {
        while let Some(action) = block_on(stream.next()) {
            if let iced_runtime::Action::Output(msg) = action {
                out.push(msg);
            }
        }
    }
    out
}

fn deliver_search(viewer: &mut PdfViewer, task: Task<PdfMessage>) {
    for msg in messages(task) {
        if matches!(
            msg,
            PdfMessage::SearchEvent(..)
                | PdfMessage::CachedHits(..)
                | PdfMessage::SearchOcrPage { .. }
                | PdfMessage::SearchOcrPatch { .. }
                | PdfMessage::SearchOcrFinished(..)
                | PdfMessage::Fresh(..)
        ) {
            let more = viewer.update(msg);
            deliver_search(viewer, more);
        }
    }
}

fn rotate_for_find(viewer: &mut PdfViewer, page: usize, turns: i32) -> Task<PdfMessage> {
    let reply = messages(viewer.rotate_pages_at(turns, Some(page)))
        .into_iter()
        .next()
        .expect("rotation result");
    viewer.update(reply)
}

fn open_search_pdf(path: std::path::PathBuf, bytes: Vec<u8>) -> PdfViewer {
    std::fs::write(&path, bytes).unwrap();
    let (handle, opened) =
        DocumentHandle::open(Arc::new(prev_pdf::mupdf_engine::MupdfEngine), path);
    let prev_pdf::worker::Opened::Ready(info) =
        prev_pdf::worker::flatten(block_on(opened)).unwrap()
    else {
        panic!("expected unlocked PDF")
    };
    PdfViewer::new(handle, info, RenderPool::new(1))
}

fn glycogen_with_background(background: &[u8]) -> (tempfile::TempDir, PdfViewer) {
    use crate::pdf::test_fixtures::{assemble_pdf, stream_object};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("glycogen.pdf");
    let page = |c: usize| {
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents {c} 0 R /Resources << /Font << /F1 6 0 R >> >> >>").into_bytes()
    };
    let objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>".to_vec(),
        page(7), page(8), page(7),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        stream_object("", background),
        stream_object("", b"BT /F1 12 Tf 72 700 Td (glycogen one) Tj ET\nBT /F1 12 Tf 72 500 Td (glycogen two) Tj ET\nBT /F1 12 Tf 72 300 Td (glycogen three) Tj ET"),
    ];
    (dir, open_search_pdf(path, assemble_pdf(&objects)))
}

fn glycogen_pdf() -> (tempfile::TempDir, PdfViewer) {
    glycogen_with_background(b"BT /F1 12 Tf 72 700 Td (A page about something else.) Tj ET")
}

#[test]
fn the_menu_of_a_long_selection_stands_by_the_lines_in_view() {
    let (_dir, mut v) = glycogen_pdf();
    for page in 0..3 {
        let display = block_on(v.handle.display(page)).unwrap().unwrap();
        v.texts.insert(page, Arc::new(display.text().unwrap()));
    }
    let _ = v.update(PdfMessage::ViewChanged(Area {
        x: 0.,
        y: 0.,
        width: 800.,
        height: 600.,
    }));
    let _ = v.update(PdfMessage::GoTo {
        page: 1,
        point: None,
    });
    v.replace_selection(Some(TextSelection {
        anchor: (0, Point::new(0., 0.)),
        focus: (2, Point::new(600., 790.)),
        granularity: Granularity::Character,
    }));
    v.selection_by_mouse = true;
    let place = |v: &PdfViewer| {
        let menu = v.selection_pill_geometry().unwrap();
        (menu.page, menu.first_line, menu.last_line)
    };
    let long = place(&v);
    assert_eq!(long.0, 1);
    assert!(long.1.y >= 0. && long.1.y < long.2.y && long.2.y < 600.);
    v.texts.retain(|page, _| *page == 1);
    assert_eq!(place(&v), long);
}

fn unnamed_letters_pdf_after(
    readable: &str,
    before: Option<&str>,
) -> (tempfile::TempDir, PdfViewer) {
    use crate::pdf::test_fixtures::{assemble_pdf, stream_object};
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
    let (mut procs, mut names, mut diffs) = (Vec::new(), String::new(), String::new());
    for (i, (ch, w)) in letters.iter().enumerate() {
        procs.push(stream_object(
            "",
            format!("{w} 0 d0 BT /H 1000 Tf 0 0 Td ({ch}) Tj ET").as_bytes(),
        ));
        names.push_str(&format!("/g{} {} 0 R ", i + 1, 8 + i));
        diffs.push_str(&format!("{} /g{} ", i + 1, i + 1));
    }
    procs.push(stream_object("", b"278 0 d0"));
    names.push_str(&format!("/space {} 0 R", 8 + letters.len()));
    diffs.push_str("32 /space");
    let widths: Vec<String> = (1..=32)
        .map(|c| {
            letters
                .get(c - 1)
                .map_or("278".into(), |(_, w)| w.to_string())
        })
        .collect();
    let coded: String = "protein structure"
        .chars()
        .map(|c| {
            if c == ' ' {
                " ".into()
            } else {
                format!(
                    "\\{:03o}",
                    letters.iter().position(|(l, _)| *l == c).unwrap() + 1
                )
            }
        })
        .collect();
    let content =
        format!("BT /F1 20 Tf 72 700 Td ({readable}) Tj ET\nBT /T 28 Tf 72 600 Td ({coded}) Tj ET");
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /T 5 0 R /F1 6 0 R >> >> >>".to_vec(),
        stream_object("", content.as_bytes()),
        format!("<< /Type /Font /Subtype /Type3 /FontBBox [0 -200 1000 900] /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << {names} >> /Encoding << /Type /Encoding /Differences [{diffs}] >> /FirstChar 1 /LastChar 32 /Widths [{}] /Resources << /Font << /H 6 0 R >> >> >>", widths.join(" ")).into_bytes(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ];
    objects.extend(procs);
    if let Some(before) = before {
        let page = objects.len() + 1;
        objects.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {} 0 R /Resources << /Font << /F1 6 0 R >> >> >>", page + 1).into_bytes());
        objects.push(stream_object(
            "",
            format!("BT /F1 20 Tf 72 700 Td ({before}) Tj ET").as_bytes(),
        ));
        objects[1] = format!("<< /Type /Pages /Kids [{page} 0 R 3 0 R] /Count 2 >>").into_bytes();
    }
    let dir = tempfile::tempdir().unwrap();
    let pdf = open_search_pdf(dir.path().join("unnamed.pdf"), assemble_pdf(&objects));
    (dir, pdf)
}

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

fn start_protein_search(viewer: &mut PdfViewer, page: usize) -> u64 {
    let _ = viewer.update(PdfMessage::GoTo { page, point: None });
    viewer.ocr_pages.clear();
    viewer.ocr_patches.clear();
    viewer.ocr_forced_native.clear();
    viewer.ocr_attempted.clear();
    let _ = viewer.update(PdfMessage::SearchChanged("protein".into()));
    viewer.search.generation
}

fn check_late_scan(
    viewer: &mut PdfViewer,
    setup: impl Fn(&mut PdfViewer) -> u64,
    selected: usize,
    total: usize,
) {
    for result in [Some(vec![hit(200.0)]), Some(vec![]), None] {
        let generation = setup(viewer);
        let mut pages = vec![selected];
        let reply = match result {
            Some(matches) => {
                if !matches.is_empty() {
                    pages.push(1);
                    pages.sort_unstable();
                }
                PdfMessage::SearchOcrPage {
                    generation,
                    page: 1,
                    text: Arc::new(TextLayout::default()),
                    matches,
                    scanned: total,
                    total,
                }
            }
            None => PdfMessage::SearchOcrFinished(generation),
        };
        let _ = viewer.update(reply);
        assert_eq!(
            viewer
                .search
                .matches
                .iter()
                .map(|m| m.0)
                .collect::<Vec<_>>(),
            pages
        );
        assert!(
            viewer.current == selected
                && viewer.search.current == pages.iter().position(|&p| p == selected)
        );
    }
}

#[test]
fn find_274_streaming_results_pending_scans_and_ocr_progress() {
    // 1. Native results past a cover become usable before next page finishes.
    let (_d1, mut v) = glycogen_with_background(b"");
    let _ = v.set_live_text_enabled(true);
    let mut stream =
        iced_runtime::task::into_stream(v.update(PdfMessage::SearchChanged("glycogen".into())))
            .unwrap();
    while v.search.matches.is_empty() {
        if let iced_runtime::Action::Output(ev) = block_on(stream.next()).unwrap() {
            let _ = v.update(ev);
        }
    }
    assert!(v.search.to_read.contains(&0) && v.search.searched == 1 && !v.search.finished);
    assert_eq!(
        (v.search.matches.len(), v.search.current, v.current),
        (3, Some(0), 1)
    );
    let _ = v.update(PdfMessage::NextMatch);
    assert_eq!(v.search.current, Some(1));
    let _ = v.update(PdfMessage::PreviousMatch);
    assert_eq!(v.search.current, Some(0));

    // 2. Explicit Next/Previous steps use known hits even before native progress.
    for (step, expected) in [(PdfMessage::NextMatch, 0), (PdfMessage::PreviousMatch, 1)] {
        let (_d, mut v) = navigation_pdf();
        let _ = v.update(PdfMessage::SearchChanged("page".into()));
        let g = v.search.generation;
        let _ = v.search_event(g, SearchEvent::NeedsReading { page: 0 });
        let _ = v.search_event(
            g,
            SearchEvent::Matches {
                page: 1,
                hits: vec![hit(100.), hit(300.)],
            },
        );
        assert_eq!(v.search.current, None);
        let _ = v.update(step);
        assert_eq!(
            (v.search.current, v.current, v.search.pending_steps),
            (Some(expected), 1, 0)
        );
    }

    // 3. Stepping past a pending scan keeps the chosen word when OCR arrives.
    let (_d2, mut v) = glycogen_pdf();
    let _ = v.set_live_text_enabled(true);
    let _ = v.update(PdfMessage::SearchChanged("page".into()));
    let g = v.search.generation;
    for (p, ev) in [
        (
            0,
            SearchEvent::Matches {
                page: 0,
                hits: vec![hit(100.)],
            },
        ),
        (1, SearchEvent::NeedsReading { page: 1 }),
        (
            2,
            SearchEvent::Matches {
                page: 2,
                hits: vec![hit(100.), hit(400.)],
            },
        ),
    ] {
        let _ = v.search_event(g, ev);
        let _ = v.search_event(
            g,
            SearchEvent::Progress {
                searched: p + 1,
                total: 3,
            },
        );
    }
    for done in [false, true] {
        if done {
            let _ = v.search_event(g, SearchEvent::Finished);
            assert_eq!(v.search.ocr_scanning, Some((0, 1)));
        }
        let _ = v.update(PdfMessage::NextMatch);
        assert_eq!((v.current, v.search.current), (2, Some(1)));
        let _ = v.update(PdfMessage::PreviousMatch);
        assert_eq!((v.current, v.search.current), (0, Some(0)));
    }
    let _ = v.update(PdfMessage::ChooseMatch {
        generation: g,
        page: 2,
        hit: Box::new(hit(400.)),
    });
    assert_eq!((v.current, v.search.current), (2, Some(2)));
    let before = (v.view, v.search.focused_at, v.back.clone());
    let _ = v.update(PdfMessage::SearchOcrPage {
        generation: g,
        page: 1,
        text: Arc::new(TextLayout::default()),
        matches: vec![hit(200.), hit(350.)],
        scanned: 1,
        total: 1,
    });
    assert_eq!(
        v.search.matches.iter().map(|m| m.0).collect::<Vec<_>>(),
        [0, 1, 1, 2, 2]
    );
    assert!(
        v.current == 2
            && v.search.current == Some(4)
            && v.search.matches[4].1.quads == hit(400.).quads
    );
    assert_eq!((v.view, v.search.focused_at, v.back.clone()), before);

    // 4. OCR worker reports skips and failed lookups before finishing.
    let (_d3, mut v) = glycogen_pdf();
    let _ = v.set_live_text_enabled(true);
    let _ = v.update(PdfMessage::SearchChanged("missing".into()));
    let g = v.search.generation;
    let cands = [0, v.page_count(), 1];
    for p in cands {
        let _ = v.search_event(g, SearchEvent::NeedsReading { page: p });
    }
    let mut stream =
        iced_runtime::task::into_stream(v.search_event(g, SearchEvent::Finished)).unwrap();
    let _ = v.update(PdfMessage::SearchOcrSkipped {
        generation: g - 1,
        page: 2,
        failed: false,
    });
    assert!(v.search.ocr_done.is_empty());
    for (i, p) in cands.into_iter().enumerate() {
        let iced_runtime::Action::Output(msg) = block_on(stream.next()).unwrap() else {
            panic!()
        };
        let _ = v.update(msg);
        assert!(
            v.search.ocr_done.contains(&p)
                && v.search.ocr_scanning == Some((i + 1, cands.len()))
                && !v.ocr_attempted.contains(&p)
        );
    }
    let iced_runtime::Action::Output(done) = block_on(stream.next()).unwrap() else {
        panic!()
    };
    let _ = v.update(done);
    assert_eq!(v.search.ocr_scanning, None);

    // 5. macOS picture-only PDF selects first recognized hit before completion.
    {
        use prev_pdf::worker::{Opened, flatten};
        let (dir, printed) =
            glycogen_with_background(b"BT /F1 36 Tf 50 690 Td (Photosynthesis Exam) Tj ET");
        let px = flatten(block_on(printed.handle.display(0)))
            .unwrap()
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
            prev_pdf::image_page_document(&px, Size::new(600., 240.)).unwrap(),
        )
        .unwrap();
        let (handle, opened) =
            DocumentHandle::open(Arc::new(prev_pdf::mupdf_engine::MupdfEngine), path);
        let Opened::Ready(info) = flatten(block_on(opened)).unwrap() else {
            panic!()
        };
        let mut scan = PdfViewer::new(handle, info, RenderPool::new(1));
        let _ = scan.set_live_text_enabled(true);
        let mut native = iced_runtime::task::into_stream(
            scan.update(PdfMessage::SearchChanged("photosynthesis".into())),
        )
        .unwrap();
        let reading = loop {
            if let iced_runtime::Action::Output(msg) = block_on(native.next()).unwrap() {
                let t = scan.update(msg);
                if scan.search.finished {
                    break t;
                }
            }
        };
        assert!(scan.search.matches.is_empty());
        let mut ocr = iced_runtime::task::into_stream(reading).unwrap();
        let iced_runtime::Action::Output(res) = block_on(ocr.next()).unwrap() else {
            panic!()
        };
        let _ = scan.update(res);
        assert!(
            scan.search.ocr_scanning.is_some()
                && scan.search.current == Some(0)
                && scan.search.matches[0].1.from_ocr
        );
    }
}

/// A page whose picture could not be read was not searched. Find says so
/// instead of "No matches" or a final count.
#[test]
fn find_never_counts_a_page_it_could_not_read_as_searched() {
    for (query, status) in [("glycogen", "1 of 3+"), ("missing", "Couldn’t read 1 page")] {
        let (_dir, mut v) = glycogen_pdf();
        let _ = v.set_live_text_enabled(true);
        let task = v.update(PdfMessage::SearchChanged(query.into()));
        for message in messages(task) {
            // The document has no such page, so reading it fails for real.
            if matches!(message, PdfMessage::SearchEvent(_, SearchEvent::Finished)) {
                v.search.to_read = vec![0, v.page_count()];
            }
            let reading = v.update(message);
            deliver_search(&mut v, reading);
        }
        assert_eq!(crate::pdf::window::search_status(&v.search), status);
        assert!(v.take_requests().iter().any(
            |request| matches!(request, Request::Notice(text) if text.contains("couldn’t read 1 page"))
        ));
    }
}

/// Return, with nothing found, reads the pages that failed once more.
#[test]
fn return_in_find_reads_a_failed_page_again() {
    let dir = tempfile::tempdir().unwrap();
    let scan = crate::pdf::ocr::tests::make_scanned_pdf("Photosynthesis Exam", 0);
    let mut v = open_search_pdf(dir.path().join("scan.pdf"), scan);
    let _ = v.set_live_text_enabled(true);
    let task = v.update(PdfMessage::SearchChanged("photosynthesis".into()));
    for message in messages(task) {
        let _ = v.update(message);
    }
    let generation = v.search.generation;
    for reply in [
        PdfMessage::SearchOcrSkipped {
            generation,
            page: 0,
            failed: true,
        },
        PdfMessage::SearchOcrFinished(generation),
    ] {
        let _ = v.update(reply);
    }
    let status = |v: &PdfViewer| crate::pdf::window::search_status(&v.search);
    assert_eq!(status(&v), "Couldn’t read 1 page");
    let again = v.update(PdfMessage::NextMatch);
    assert_eq!(status(&v), "Searching…");
    deliver_search(&mut v, again);
    assert_eq!(status(&v), "1 of 1");
}

#[test]
fn typing_on_in_find_keeps_the_page_already_being_read() {
    let dir = tempfile::tempdir().unwrap();
    let scan = crate::pdf::ocr::tests::make_scanned_pdf("Photosynthesis Exam", 0);
    let mut v = open_search_pdf(dir.path().join("scan.pdf"), scan);
    let _ = v.set_live_text_enabled(true);
    let task = v.update(PdfMessage::SearchChanged("photo".into()));
    deliver_search(&mut v, task);
    let read = |v: &PdfViewer| {
        let last = v.last_read.lock().unwrap();
        last.as_ref().map(|(_, text)| Arc::clone(text)).unwrap()
    };
    let first = read(&v);
    v.ocr_pages.clear();
    let task = v.update(PdfMessage::SearchChanged("photosynthesis".into()));
    deliver_search(&mut v, task);
    assert!(v.search.matches.len() == 1 && Arc::ptr_eq(&first, &read(&v)));
}

#[test]
fn a_page_without_words_is_read_once_for_all_searches() {
    let (_dir, mut v) = navigation_pdf();
    let _ = v.set_live_text_enabled(true);
    let first = v.update(PdfMessage::SearchChanged("protein".into()));
    deliver_search(&mut v, first);
    assert!(v.search.finished && v.search.unread.is_empty());
    let to_read = |v: &mut PdfViewer, query: &str| {
        let task = v.update(PdfMessage::SearchChanged(query.into()));
        for message in messages(task) {
            let _ = v.update(message);
        }
        assert!(v.search.finished && v.search.to_read.len() == 3);
        v.search.ocr_scanning.map_or(0, |(_, pages)| pages)
    };
    assert_eq!(to_read(&mut v, "proteins"), 0);
    let _ = rotate_for_find(&mut v, 1, 1);
    assert_eq!(to_read(&mut v, "protein"), 1);
}

#[test]
fn pending_find_superseding_steps_wrap_and_cancellation() {
    // 1. Previous steps from origin before OCR finishes.
    let (_d1, mut v) = navigation_pdf();
    let mut rem = pending_find(&mut v, 2, 3);
    let done = rem.pop().unwrap();
    for msg in rem {
        let _ = v.update(msg);
    }
    assert!(v.search.ocr_scanning.is_some() && v.search.current == Some(2));
    let _ = v.update(PdfMessage::PreviousMatch);
    assert_eq!((v.current, v.search.current), (1, Some(1)));
    let _ = v.update(done);
    assert_eq!((v.current, v.search.current), (1, Some(1)));

    // 2. Page choices, text drag, scrolling and context text supersede pending Find.
    for choice in ["click", "extend", "go to", "select all", "initial"] {
        let (_d, mut v) = navigation_pdf();
        let rem = pending_find(&mut v, 0, usize::from(choice != "initial"));
        if choice != "initial" {
            assert_eq!(v.search.current, Some(0));
            let _ = v.update(PdfMessage::NextMatch);
            assert_eq!(v.current, 0);
        }
        match choice {
            "extend" => v.pick_page(2, Pick::Extend),
            "select all" => v.select_all_pages(),
            _ => {
                if choice == "click" {
                    v.pick_page(2, Pick::Only);
                }
                let _ = v.update(PdfMessage::GoTo {
                    page: 2,
                    point: None,
                });
            }
        }
        let targets = v.target_pages();
        assert!(targets.contains(&2));
        for msg in rem {
            let _ = v.update(msg);
        }
        assert!(
            v.target_pages() == targets && v.search.matches.len() == 3,
            "{choice}"
        );
        let _ = v.update(PdfMessage::NextMatch);
        assert!(v.search.current.is_some());
    }

    let (_d2, mut v) = glycogen_pdf();
    let rem = pending_find(&mut v, 0, 1);
    let disp = block_on(v.handle.display(0)).unwrap().unwrap();
    v.texts.insert(0, Arc::new(disp.text().unwrap()));
    let _ = v.update(PdfMessage::NextMatch);
    assert_eq!(v.search.pending_steps, 1);
    let (x, y) = v.layout.to_document(0, Point::new(72., 96.)).unwrap();
    let (end, _) = v.layout.to_document(0, Point::new(156., 96.)).unwrap();
    let _ = v.update(PdfMessage::Press {
        x,
        y,
        clicks: 1,
        link: None,
    });
    let _ = v.update(PdfMessage::Drag { x: end, y });
    let selected = v.selected_text().unwrap();
    assert!(v.is_dragging_selection() && selected.contains("page"));
    let before = v.view;
    for msg in rem {
        let _ = v.update(msg);
    }
    assert!(v.current == 0 && v.view == before);
    let _ = v.update(PdfMessage::Release { x: end, y });
    assert_eq!(v.selected_text(), Some(selected));
    let _ = v.update(PdfMessage::NextMatch);
    assert_eq!(v.current, 1);

    for from_input in [true, false] {
        let (_d, mut v) = navigation_pdf();
        let rem = pending_find(&mut v, 0, 1);
        let _ = v.update(PdfMessage::NextMatch);
        let view = Area {
            y: v.view.y + 10.,
            ..v.view
        };
        let _ = v.update(if from_input {
            PdfMessage::UserViewChanged(view)
        } else {
            PdfMessage::ViewChanged(view)
        });
        for msg in rem {
            let _ = v.update(msg);
        }
        assert_eq!(v.search.current, Some(usize::from(!from_input)));
    }

    for note in [false, true] {
        let (_d, mut v) = navigation_pdf();
        let rem = pending_find(&mut v, 0, 1);
        let _ = v.update(PdfMessage::NextMatch);
        let before = v.view;
        let _ = v.update(PdfMessage::Editing(
            editing::EditMessage::CreateContextText {
                page: 0,
                point: Point::new(100., 140.),
                note,
            },
        ));
        let id = v.edit.text.as_ref().unwrap().annotation.id.clone();
        for msg in rem {
            let _ = v.update(msg);
        }
        assert!(v.current == 0 && v.view == before);
        let edit = v.edit.text.as_ref().unwrap();
        assert!(edit.page == 0 && edit.annotation.id == id);
        let _ = v.update(PdfMessage::Editing(editing::EditMessage::CommitText));
        let _ = v.update(PdfMessage::NextMatch);
        assert_eq!(v.current, 1);
    }

    // 3. Previous waits for nearest earlier page, pending steps count/reset across queries, drop cancels ticket.
    let (_d3, mut v) = navigation_pdf();
    let _ = v.update(PdfMessage::GoTo {
        page: 1,
        point: None,
    });
    let _ = v.update(PdfMessage::SearchChanged("page".into()));
    let g = v.search.generation;
    for (p, s) in [(1, 1), (2, 2)] {
        let _ = v.update(PdfMessage::SearchEvent(
            g,
            SearchEvent::Matches {
                page: p,
                hits: vec![hit(100.)],
            },
        ));
        let _ = v.update(PdfMessage::SearchEvent(
            g,
            SearchEvent::Progress {
                searched: s,
                total: 3,
            },
        ));
    }
    let _ = v.update(PdfMessage::PreviousMatch);
    assert_eq!(v.current, 1);
    let _ = v.update(PdfMessage::SearchEvent(
        g,
        SearchEvent::Matches {
            page: 0,
            hits: vec![hit(20.), hit(90.)],
        },
    ));
    let _ = v.update(PdfMessage::SearchEvent(
        g,
        SearchEvent::Progress {
            searched: 3,
            total: 3,
        },
    ));
    assert_eq!((v.current, v.search.current), (0, Some(1)));
    let _ = v.update(PdfMessage::SearchEvent(g, SearchEvent::Finished));
    let _ = v.update(PdfMessage::NextMatch);
    assert_eq!(v.current, 1);

    let (_d4, mut v) = navigation_pdf();
    let _ = v.update(PdfMessage::SearchChanged("page".into()));
    let g = v.search.generation;
    let ready = |v: &mut PdfViewer, p: usize| {
        let _ = v.update(PdfMessage::SearchEvent(
            g,
            SearchEvent::Matches {
                page: p,
                hits: vec![hit(100.)],
            },
        ));
        let _ = v.update(PdfMessage::SearchEvent(
            g,
            SearchEvent::Progress {
                searched: p + 1,
                total: 3,
            },
        ));
    };
    ready(&mut v, 0);
    let _ = v.update(PdfMessage::NextMatch);
    let _ = v.update(PdfMessage::PreviousMatch);
    ready(&mut v, 1);
    assert_eq!(v.search.current, Some(0));
    let _ = v.update(PdfMessage::NextMatch);
    let _ = v.update(PdfMessage::NextMatch);
    assert_eq!(v.search.current, Some(1));
    ready(&mut v, 2);
    assert_eq!(v.search.current, Some(2));
    let _ = v.update(PdfMessage::SearchChanged("page two".into()));
    let g2 = v.search.generation;
    let _ = v.update(PdfMessage::SearchEvent(
        g2,
        SearchEvent::Matches {
            page: 2,
            hits: vec![hit(100.)],
        },
    ));
    let _ = v.update(PdfMessage::SearchEvent(
        g2,
        SearchEvent::Progress {
            searched: 1,
            total: 3,
        },
    ));
    let _ = v.update(PdfMessage::PreviousMatch);
    assert_eq!(v.search.pending_steps, -1);
    let _ = v.update(PdfMessage::SearchChanged("second".into()));
    assert_eq!(v.search.pending_steps, 0);
    let _ = v.update(PdfMessage::SearchEvent(g2, SearchEvent::Finished));
    assert!(v.search.current.is_none());

    let (_d5, mut v) = navigation_pdf();
    let stream = v.update(PdfMessage::SearchChanged("page".into()));
    let ticket = v.search.ticket.clone().unwrap();
    drop(v);
    assert!(ticket.is_cancelled());
    drop(stream);
}

#[test]
fn match_ordering_multiline_marks_focus_and_forward_wrap_behavior() {
    // 1. Earlier hit settles first; native origin hit survives OCR above it; multiline counts once.
    let (_d1, mut v) = navigation_pdf();
    let _ = v.update(PdfMessage::GoTo {
        page: 2,
        point: None,
    });
    let _ = v.update(PdfMessage::SearchChanged("page".into()));
    let g = v.search.generation;
    let _ = v.search_event(
        g,
        SearchEvent::Progress {
            searched: 1,
            total: 3,
        },
    );
    let _ = v.search_event(
        g,
        SearchEvent::Matches {
            page: 1,
            hits: vec![hit(100.), hit(200.)],
        },
    );
    assert_eq!(v.search.current, Some(0));
    let _ = v.search_event(
        g,
        SearchEvent::Progress {
            searched: 2,
            total: 3,
        },
    );
    let _ = v.search_event(
        g,
        SearchEvent::Matches {
            page: 0,
            hits: vec![hit(100.)],
        },
    );
    assert!(v.search.current == Some(1) && v.search.matches[1].0 == 1);

    let (_d2, mut v) = navigation_pdf();
    let _ = v.set_live_text_enabled(true);
    let _ = v.update(PdfMessage::SearchChanged("page".into()));
    let g = v.search.generation;
    let _ = v.search_event(
        g,
        SearchEvent::Matches {
            page: 0,
            hits: vec![hit(300.)],
        },
    );
    let _ = v.search_event(g, SearchEvent::NeedsReading { page: 0 });
    let _ = v.search_event(
        g,
        SearchEvent::Progress {
            searched: 1,
            total: 3,
        },
    );
    let before = v.view;
    v.append_patch_matches(0, vec![hit(100.)]);
    assert!(
        v.search.current == Some(1)
            && v.search.matches[0].1.bounds().y0 == 100.
            && v.search.matches[1].1.bounds().y0 == 300.
            && v.view == before
    );

    let (_d3, mut v) = navigation_pdf();
    let across = Hit {
        quads: vec![
            Rect::new(400., 100., 560., 112.).into(),
            Rect::new(50., 116., 90., 128.).into(),
        ],
        ..Hit::default()
    };
    v.append_search_matches(0, vec![across, hit(300.)]);
    assert_eq!(v.search.matches.len(), 2);
    let _ = v.update(PdfMessage::NextMatch);
    let marks: Vec<_> = v.page_matches(0).collect();
    assert!(marks.len() == 3 && marks.iter().filter(|(_, c)| *c).count() == 2);
    let _ = v.update(PdfMessage::NextMatch);
    assert_eq!(v.search.current, Some(1));

    // 2. Late page preserves order; local page marks keep focus; typing-on reuses focus; ChooseMatch replaces preview.
    let (_d4, mut v) = navigation_pdf();
    v.append_search_matches(0, vec![hit(100.)]);
    v.append_search_matches(2, vec![hit(100.), hit(200.)]);
    let _ = v.update(PdfMessage::NextMatch);
    let _ = v.update(PdfMessage::NextMatch);
    assert_eq!(v.search.current, Some(1));
    v.append_search_matches(1, vec![hit(150.)]);
    assert_eq!(
        v.search.matches.iter().map(|(p, _)| *p).collect::<Vec<_>>(),
        [0, 1, 2, 2]
    );
    assert_eq!(v.search.current, Some(2));
    let _ = v.update(PdfMessage::NextMatch);
    assert_eq!(v.search.current, Some(3));

    let (_d5, mut v) = navigation_pdf();
    v.append_search_matches(2, vec![hit(100.), hit(300.)]);
    v.select_match(1);
    v.append_search_matches(0, vec![hit(40.), hit(90.)]);
    v.append_patch_matches(2, vec![hit(100.), hit(200.)]);
    assert!(
        v.page_matches(1).count() == 0
            && v.page_matches(0).all(|(_, c)| !c)
            && v.search.current == Some(4)
    );
    assert_eq!(
        v.page_matches(2)
            .map(|(r, c)| (r.y0, c))
            .collect::<Vec<_>>(),
        [(100., false), (200., false), (300., true)]
    );

    let (_d6, mut v) = navigation_pdf();
    v.append_search_matches(0, vec![hit(100.), hit(300.)]);
    let _ = v.update(PdfMessage::NextMatch);
    let first = v.search.focused_at.unwrap();
    v.search.current = None;
    v.select_match(0);
    assert_eq!(v.search.focused_at, Some(first));
    let place = v.search.focused_place;
    v.select_match(1);
    assert!(v.search.focused_place != place && v.search.focused_at.unwrap() >= first);

    let (_d7, mut v) = navigation_pdf();
    v.ocr_pages.insert(2);
    v.append_search_matches(2, vec![hit(100.), hit(300.)]);
    let choose = PdfMessage::ChooseMatch {
        generation: v.search.generation,
        page: 2,
        hit: Box::new(hit(300.)),
    };
    v.append_patch_matches(2, vec![hit(200.)]);
    v.ocr_pages.insert(0);
    v.append_recognized_matches(0, vec![hit(90.)]);
    assert!(
        v.search.groups == [0, 2]
            && v.search
                .matches
                .iter()
                .map(|(_, h)| h.from_ocr)
                .collect::<Vec<_>>()
                == [true, false, true, false]
    );
    let _ = v.update(choose.clone());
    assert_eq!((v.search.current, v.current), (Some(3), 2));
    v.search.generation += 1;
    v.select_match(0);
    let _ = v.update(choose);
    assert_eq!(v.search.current, Some(0));

    let (_d8, mut v) = navigation_pdf();
    let origin = v.here().unwrap();
    let _ = v.update(PdfMessage::SearchChanged("section".into()));
    v.search.finished = true;
    v.append_search_matches(1, vec![hit(100.)]);
    assert_eq!(v.current, 1);
    v.append_search_matches(2, vec![hit(400.)]);
    let choose = PdfMessage::ChooseMatch {
        generation: v.search.generation,
        page: 2,
        hit: Box::new(hit(400.)),
    };
    let _ = v.update(choose.clone());
    let dest = v.here().unwrap();
    let _ = v.update(choose);
    assert!(dest.0 == 2 && v.back == [origin]);
    let _ = v.travel(true);
    assert_eq!(v.here(), Some(origin));
    let _ = v.travel(false);
    assert_eq!(v.here(), Some(dest));

    // 3. Current page searched first, then forward, then nearest earlier page.
    let (_d9, mut v) = glycogen_pdf();
    let _ = v.update(PdfMessage::GoTo {
        page: 1,
        point: None,
    });
    let mut stream =
        iced_runtime::task::into_stream(v.update(PdfMessage::SearchChanged("o".into()))).unwrap();
    let (mut pages, mut progress, mut first) = (Vec::new(), Vec::new(), None);
    while let Some(action) = block_on(stream.next()) {
        let iced_runtime::Action::Output(PdfMessage::SearchEvent(id, event)) = action else {
            continue;
        };
        match &event {
            SearchEvent::Matches { page, .. } => pages.push(*page),
            SearchEvent::Progress { searched, .. } => progress.push(*searched),
            _ => {}
        }
        let _ = v.update(PdfMessage::SearchEvent(id, event));
        if let Some(i) = v.search.current {
            let (p, h) = &v.search.matches[i];
            assert!(*p == 1 && *first.get_or_insert(h.bounds()) == h.bounds());
        }
        if progress == [1] {
            assert!(first.is_some());
        }
    }
    assert!(
        pages == [1, 2, 0]
            && progress == [1, 2, 3]
            && v.search.finished
            && v.search.matches.iter().map(|m| m.0).is_sorted()
    );
    let _ = v.update(PdfMessage::PreviousMatch);
    assert_eq!(v.search.matches[v.search.current.unwrap()].0, 0);
    let _ = v.update(PdfMessage::NextMatch);
    assert_eq!(
        v.search.matches[v.search.current.unwrap()].1.bounds(),
        first.unwrap()
    );

    use crate::pdf::test_fixtures::{assemble_pdf, stream_object};
    let dir = tempfile::tempdir().unwrap();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 5 /Kids [3 0 R 4 0 R 5 0 R 6 0 R 7 0 R] >>".to_vec(),
    ];
    for p in 0..5 {
        objects.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 13 0 R >> >> /Contents {} 0 R >>", 8 + p).into_bytes());
    }
    for line in [
        "Page one alpha glycogen",
        "Page two alpha only",
        "Page three glycogen here",
        "Page four plain notes",
        "Page five glycogen end",
    ] {
        objects.push(stream_object(
            "",
            format!("BT /F1 18 Tf 72 700 Td ({line}) Tj ET").as_bytes(),
        ));
    }
    objects.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec());
    let mut five = open_search_pdf(dir.path().join("forward-find.pdf"), assemble_pdf(&objects));
    let _ = five.set_live_text_enabled(false);
    for (page, query, count, index, dest) in [
        (0, "glycogen", 3, 0, 0),
        (1, "glycogen", 3, 1, 2),
        (2, "glycogen", 3, 1, 2),
        (3, "glycogen", 3, 2, 4),
        (3, "alpha", 2, 1, 1),
    ] {
        let _ = five.update(PdfMessage::GoTo { page, point: None });
        let t = five.update(PdfMessage::SearchChanged(query.into()));
        deliver_search(&mut five, t);
        assert!(
            five.search.matches.len() == count
                && five.search.current == Some(index)
                && five.search.matches[index].0 == dest,
            "{query} from {page}"
        );
    }
    let _ = five.update(PdfMessage::GoTo {
        page: 4,
        point: None,
    });
    let _ = five.update(PdfMessage::SearchChanged("beta".into()));
    let g = five.search.generation;
    for (page, hits) in [(0, vec![hit(100.)]), (2, vec![hit(120.), hit(260.)])] {
        let _ = five.update(PdfMessage::SearchEvent(
            g,
            SearchEvent::Matches { page, hits },
        ));
    }
    let _ = five.update(PdfMessage::SearchEvent(g, SearchEvent::Finished));
    assert!(
        five.search.matches.len() == 3
            && five.search.current == Some(1)
            && five.search.matches[1].0 == 2
    );
}

#[test]
fn rotation_fallback_ocr_settlement_and_property_p4() {
    // 1. Rotating a page preserves match index and transforms mark geometry across +90/-90/180°.
    let (_d1, mut v) = glycogen_pdf();
    let t = v.update(PdfMessage::SearchChanged("glycogen".into()));
    deliver_search(&mut v, t);
    let _ = v.update(PdfMessage::NextMatch);
    assert_eq!((v.search.matches.len(), v.search.current), (3, Some(1)));
    let (before, focused) = (v.search.matches[1].1.bounds(), v.search.focused_at);
    let rerun = rotate_for_find(&mut v, 1, 1);
    assert_eq!(v.search.held_count(), Some((2, 3)));
    deliver_search(&mut v, rerun);
    assert!(
        v.search.matches.len() == 3
            && v.search.current == Some(1)
            && v.search.focused_at == focused
    );
    let (after, exp) = (
        v.search.matches[1].1.bounds(),
        Rect::new(800. - before.y1, before.x0, 800. - before.y0, before.x1),
    );
    assert!(
        (after.x0 - exp.x0).abs() < 2.
            && (after.y0 - exp.y0).abs() < 2.
            && (after.x1 - exp.x1).abs() < 2.
            && (after.y1 - exp.y1).abs() < 2.
    );
    let rerun = rotate_for_find(&mut v, 1, -1);
    deliver_search(&mut v, rerun);
    let again = v.search.matches[1].1.bounds();
    assert!(
        v.search.current == Some(1)
            && (again.x0 - before.x0).abs() < 2.
            && (again.y0 - before.y0).abs() < 2.
    );
    let rerun = rotate_for_find(&mut v, 1, 2);
    deliver_search(&mut v, rerun);
    assert_eq!(v.search.current, Some(1));
    let _ = v.update(PdfMessage::NextMatch);
    assert!(
        v.search.current == Some(2)
            && v.search.matches[2].1.bounds().y0 < v.search.matches[1].1.bounds().y0
    );

    // 2. Backward fallback & forward native hit survive late OCR pages/patches.
    let (_d2, mut v) = glycogen_pdf();
    let _ = v.set_live_text_enabled(true);
    let display = block_on(v.handle.display(1)).unwrap().unwrap();
    let earlier_hit = |v: &mut PdfViewer, page: usize, y: f32, scans: usize| -> u64 {
        let g = start_protein_search(v, 2);
        let _ = v.update(PdfMessage::SearchEvent(
            g,
            SearchEvent::Matches {
                page,
                hits: vec![hit(y)],
            },
        ));
        for p in 1..=scans {
            let _ = v.update(PdfMessage::SearchEvent(
                g,
                SearchEvent::NeedsReading { page: p },
            ));
        }
        v.search.finished = true;
        v.search.ocr_scanning = Some((0, scans));
        v.select_first_when_settled();
        assert_eq!((v.current, v.search.current), (page, Some(0)));
        g
    };
    check_late_scan(
        &mut v,
        |v| {
            let g = earlier_hit(v, 0, 100., 2);
            let _ = v.update(PdfMessage::SearchOcrPage {
                generation: g,
                page: 2,
                text: Arc::new(TextLayout::default()),
                matches: vec![],
                scanned: 1,
                total: 2,
            });
            assert_eq!((v.current, v.search.current), (0, Some(0)));
            g
        },
        0,
        2,
    );
    for inserted in [true, false] {
        let g = earlier_hit(&mut v, 1, 300., 1);
        let _ = v.update(PdfMessage::SearchOcrPatch {
            generation: g,
            page: 1,
            read_from: SharedDisplay(display.clone()),
            patch: Arc::new(TextLayout::default()),
            matches: if inserted { vec![hit(100.)] } else { vec![] },
            scanned: 1,
            total: 1,
        });
        let cur = usize::from(inserted);
        assert!(
            v.search.matches.len() == cur + 1
                && v.search.current == Some(cur)
                && v.search.matches[cur].1.bounds().y0 == 300.
        );
        if inserted {
            assert_eq!(v.search.matches[0].1.bounds().y0, 100.);
        }
    }
    let _ = v.update(PdfMessage::GoTo {
        page: 1,
        point: None,
    });
    check_late_scan(
        &mut v,
        |v| {
            let g = start_protein_search(v, 1);
            v.ocr_attempted.insert(1);
            let _ = v.update(PdfMessage::SearchEvent(
                g,
                SearchEvent::NeedsReading { page: 1 },
            ));
            let _ = v.update(PdfMessage::SearchEvent(
                g,
                SearchEvent::Progress {
                    searched: 2,
                    total: 3,
                },
            ));
            let _ = v.update(PdfMessage::SearchEvent(
                g,
                SearchEvent::Matches {
                    page: 2,
                    hits: vec![hit(300.)],
                },
            ));
            assert_eq!((v.current, v.search.current), (2, Some(0)));
            v.search.finished = true;
            v.search.ocr_scanning = Some((0, 1));
            v.select_first_when_settled();
            assert_eq!((v.current, v.search.current), (2, Some(0)));
            g
        },
        2,
        1,
    );

    // 3. Property P4: visible find tracks late OCR and page turns while rejecting stale queries.
    let mut rng = random::Rng::new(0xc06e_0004);
    for round in 0..8 {
        let y = 200 + rng.usize(450);
        let content = format!(
            "BT /F1 12 Tf 72 {y} Td (glycogen) Tj ET 1 g 60 {} 150 35 re f",
            y - 10
        );
        let (_d, mut v) = glycogen_with_background(content.as_bytes());
        let _ = v.set_live_text_enabled(false);
        let _ = v.update(PdfMessage::GoTo {
            page: rng.usize(3),
            point: None,
        });
        let t = v.update(PdfMessage::SearchChanged("glycogen".into()));
        deliver_search(&mut v, t);
        assert!(
            v.search.matches.iter().map(|m| m.0).collect::<Vec<_>>() == [1, 1, 1]
                && v.search.current == Some(0)
        );
        let rerun = rotate_for_find(&mut v, 1, 1 + rng.usize(3) as i32);
        deliver_search(&mut v, rerun);
        assert!(v.search.matches.len() == 3 && v.search.current == Some(0));
        let chosen = v.search.matches[0].1.bounds();
        for (i, page) in (if round % 2 == 0 { [2, 0] } else { [0, 2] })
            .into_iter()
            .enumerate()
        {
            v.ocr_pages.insert(page);
            v.append_recognized_matches(page, vec![hit(50. + rng.usize(120) as f32)]);
            let cur = &v.search.matches[v.search.current.unwrap()];
            assert!(v.search.matches.len() == 4 + i && (cur.0, cur.1.bounds()) == (1, chosen));
        }
        assert_eq!(v.search.groups, [0, 1, 2]);
        let page = rng.usize(3);
        let _ = v.update(PdfMessage::GoTo { page, point: None });
        let stale = v.search.generation;
        let _ = v.update(PdfMessage::SearchChanged("new query".into()));
        let _ = v.update(PdfMessage::SearchEvent(
            stale,
            SearchEvent::Matches {
                page,
                hits: vec![hit(23.)],
            },
        ));
        assert!(v.search.matches.is_empty() && v.current == page);
    }
}

#[test]
fn unnamed_type3_ocr_find_counter_rotation_and_turn_races() {
    // 1. Printed unnamed glyphs are found at exact location, deduplicated, and cached.
    let (_d1, mut v) = unnamed_letters_pdf_after("Readable words about glycogen", None);
    let t = v.update(PdfMessage::SearchChanged("protein".into()));
    deliver_search(&mut v, t);
    assert!(
        v.search.matches.len() == 1 && v.search.matches[0].0 == 0 && v.search.current == Some(0)
    );
    let at = v.search.matches[0].1.bounds();
    assert!(at.y0 > 160. && at.y1 < 205. && at.x0 > 66. && at.x0 < 80. && at.x1 < 200.);
    let t = v.update(PdfMessage::SearchChanged("glycogen".into()));
    deliver_search(&mut v, t);
    assert_eq!(v.search.matches.len(), 1);
    let t = v.update(PdfMessage::SearchChanged("structure".into()));
    assert_eq!(v.search.matches.len(), 1);
    deliver_search(&mut v, t);
    assert_eq!(v.search.matches.len(), 1);

    // 2. Counter stays open ("+") while OCR picture reading is pending, then settles.
    let (_d2, mut v) = unnamed_letters_pdf_after("Readable words about glycogen", None);
    let own: Vec<_> = messages(v.update(PdfMessage::SearchChanged("glycogen".into())))
        .into_iter()
        .filter(|m| matches!(m, PdfMessage::SearchEvent(..)))
        .collect();
    let reading: Vec<_> = own.into_iter().map(|m| v.update(m)).collect();
    assert!(v.search.finished && v.search.matches.len() == 1 && v.search.ocr_scanning.is_some());
    for task in reading {
        deliver_search(&mut v, task);
    }
    assert!(v.search.ocr_scanning.is_none() && v.search.matches.len() == 1);

    // 3. Rotating a recognized printed match keeps its selection & transforms its bounds.
    let (_d3, mut v) = unnamed_letters_pdf_after("Readable words about glycogen", None);
    let t = v.update(PdfMessage::SearchChanged("protein".into()));
    deliver_search(&mut v, t);
    let before = v.search.matches[0].1.bounds();
    let t = rotate_for_find(&mut v, 0, 1);
    deliver_search(&mut v, t);
    let exp = Rect::new(792. - before.y1, before.x0, 792. - before.y0, before.x1);
    let act = v.search.matches[0].1.bounds();
    assert!(
        v.search.matches.len() == 1
            && v.search.current == Some(0)
            && (act.x0 - exp.x0).abs() < 6.
            && (act.y0 - exp.y0).abs() < 6.
    );

    // 4. Readable + printed matches on one page keep their numbers across rotations.
    let (_d4, mut v) = unnamed_letters_pdf_after("Readable words about protein", None);
    let t = v.update(PdfMessage::SearchChanged("protein".into()));
    deliver_search(&mut v, t);
    let _ = v.update(PdfMessage::NextMatch);
    assert!(
        v.search.matches.len() == 2
            && v.search.current == Some(1)
            && v.search.matches[1].1.bounds().y0 > v.search.matches[0].1.bounds().y0
    );
    for _ in 0..2 {
        let t = rotate_for_find(&mut v, 0, 1);
        deliver_search(&mut v, t);
        assert_eq!((v.search.matches.len(), v.search.current), (2, Some(1)));
    }

    // 5. New search after cached OCR starts on current page, then page 1.
    let (_d5, mut v) = unnamed_letters_pdf_after(
        "Readable words about glycogen",
        Some("A first page about protein"),
    );
    let t = v.update(PdfMessage::SearchChanged("protein".into()));
    deliver_search(&mut v, t);
    assert!(
        v.search.matches.iter().map(|(p, _)| *p).collect::<Vec<_>>() == [0, 1]
            && v.search.current == Some(0)
    );
    let t = v.update(PdfMessage::SearchChanged("glycogen".into()));
    deliver_search(&mut v, t);
    assert_eq!(v.current, 1);
    let t = v.update(PdfMessage::SearchChanged("protein".into()));
    deliver_search(&mut v, t);
    assert_eq!((v.search.matches.len(), v.search.current), (2, Some(1)));
    let _ = v.update(PdfMessage::GoTo {
        page: 0,
        point: None,
    });
    let t = v.update(PdfMessage::SearchChanged("protein".into()));
    deliver_search(&mut v, t);
    assert_eq!((v.search.matches.len(), v.search.current), (2, Some(0)));

    // 6. Held OCR landing after another page turns counts, as does a re-parsed page 2.
    let (_d6, mut v) = unnamed_letters_pdf_after(
        "Readable words about glycogen",
        Some("A first page about protein"),
    );
    let mut reading = Task::none();
    for msg in messages(v.update(PdfMessage::SearchChanged("protein".into()))) {
        let more = v.update(msg);
        reading = Task::batch([reading, more]);
    }
    assert!(v.search.matches.len() == 1 && v.search.ocr_scanning.is_some());
    let held: Vec<_> = messages(reading)
        .into_iter()
        .filter(|m| matches!(m, PdfMessage::Fresh(_, inner) if matches!(**inner, PdfMessage::SearchOcrPatch { page: 1, .. })))
        .collect();
    assert_eq!(held.len(), 1);
    let search = rotate_for_find(&mut v, 0, 1);
    for msg in held {
        let _ = v.update(msg);
    }
    deliver_search(&mut v, search);
    assert!(
        v.search.matches.iter().map(|(p, _)| *p).collect::<Vec<_>>() == [0, 1]
            && v.search.ocr_scanning.is_none()
    );

    let (_d7, mut v) = unnamed_letters_pdf_after(
        "Readable words about glycogen",
        Some("A first page about protein"),
    );
    let shown = block_on(v.handle.display(1)).unwrap().unwrap();
    let _ = v.update(PdfMessage::DisplayReady(1, Some(SharedDisplay(shown))));
    for msg in messages(v.update(PdfMessage::SearchChanged("protein".into()))) {
        let _ = v.update(msg);
    }
    assert!(v.search.ocr_scanning.is_some());
    let search = rotate_for_find(&mut v, 0, 1);
    deliver_search(&mut v, search);
    assert!(
        v.search.matches.iter().map(|(p, _)| *p).collect::<Vec<_>>() == [0, 1]
            && v.search.ocr_scanning.is_none()
    );
}
