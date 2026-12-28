use super::*;

#[test]
fn text_tickets_async_copy_and_edit_reply_ordering() {
    use prev_pdf::worker::Edit;

    let (_d1, mut v) = parsed_pdf();
    let _ = v.schedule();
    let first = v.texts_requested[&0].clone();
    let page = SharedDisplay(Arc::clone(&v.displays[&0]));
    let _ = v.update(PdfMessage::GoTo {
        page: 1,
        point: None,
    });
    assert!(!first.is_cancelled());
    let _ = v.update(PdfMessage::GoTo {
        page: 2,
        point: None,
    });
    assert!(first.is_cancelled() && !v.texts_requested.contains_key(&0));
    v.select_all();
    let copy = v.copy_selection();
    let second = v.texts_requested[&0].clone();
    let _ = v.schedule();
    assert!(!second.is_cancelled());
    let _ = v.update(PdfMessage::TextReady(0, page, None, Some(first)));
    assert!(v.texts_requested[&0].is(&second) && !v.pending_uses.is_empty());
    drain_text(&mut v, copy);
    assert!(v.texts.contains_key(&0) && !v.texts_requested.contains_key(&0));

    let (_d2, mut v) = parsed_pdf();
    let disp = Arc::clone(&v.displays[&0]);
    let _ = v.update(PdfMessage::Zoom(Zoom::By {
        factor: 1.2,
        anchor: (120., 90.),
    }));
    v.select_all();
    let _ = v.copy_selection();
    let _ = v.request_ocr(0, &disp, false);
    let _ = v.request_ocr(0, &disp, true);
    assert!(
        v.ocr_manual_waiting.contains(&0)
            && v.ocr_attempted.is_empty()
            && v.ocr_in_flight.is_empty()
            && v.texts_requested.is_empty()
            && !v.pending_uses.is_empty()
    );
    v.ocr_manual_waiting.clear();
    v.zooming.as_mut().unwrap().0 = Instant::now() - ZOOM_STILL;
    let _ = v.update(PdfMessage::ZoomStill);
    assert!(v.zooming.is_none() && v.texts_requested.len() == 3);
    let t0 = v.texts_requested[&0].clone();
    drop(v);
    assert!(t0.is_cancelled());

    let (_d3, mut v) = navigation_pdf();
    v.live_text_enabled = false;
    for (p, grade) in [(0, "PAGE ONE"), (1, "PAGE TWO")] {
        let mut note = grade_box(100.);
        note.contents = grade.into();
        let ch = flatten(block_on(v.handle.edit(p, Edit::Add(note, None))))
            .unwrap()
            .snapshot
            .unwrap()
            .unwrap();
        if p == 1 {
            v.texts.insert(p, Arc::new(ch.display.text().unwrap()));
        }
        v.displays.insert(p, ch.display);
    }
    let select = |v: &mut PdfViewer, p| {
        let (x0, y0) = v.layout.to_document(p, Point::new(37., 37.)).unwrap();
        let _ = v.text_press(x0, y0, 1);
        let (x1, y1) = v.layout.to_document(p, Point::new(445., 95.)).unwrap();
        v.drag(x1, y1);
    };
    select(&mut v, 0);
    let asked = v.copy_selection();
    assert!(!v.pending_uses.is_empty());
    select(&mut v, 1);
    let mut copied = None;
    drain(&mut v, asked, &mut copied);
    assert_eq!(copied.as_deref(), Some("PAGE ONE"));

    let (_d4, mut v) = parsed_pdf();
    v.select_all();
    for p in [0, 1] {
        v.texts.insert(p, Arc::new(TextLayout::default()));
    }
    let waiting = v.copy_selection();
    assert!(!v.pending_uses.is_empty() && v.texts_requested.contains_key(&2));
    let edited = prev_pdf::worker::Edited {
        other_pages: Vec::new(),
        page: 2,
        snapshot: Some(Ok(prev_pdf::worker::EditedPage {
            display: v.displays[&2].clone(),
            markup: PageMarkup::default(),
        })),
        removed: None,
        revision: 1,
    };
    let t = v.update(PdfMessage::Edited(editing::Sent::plain(&v), Ok(edited)));
    let mut copied = None;
    drain(&mut v, t, &mut copied);
    drain(&mut v, waiting, &mut copied);
    assert!(v.pending_uses.is_empty() && v.texts.contains_key(&2));

    struct Unreadable;
    impl PageDisplay for Unreadable {
        fn size(&self) -> Size {
            Size::new(600., 800.)
        }
        fn render(&self, _: f32, a: PixelRect) -> prev_pdf::engine::Result<Bitmap> {
            Ok(Bitmap {
                width: a.width,
                height: a.height,
                pixels: vec![255; (a.width * a.height * 4) as usize],
            })
        }
        fn shared_text(&self) -> prev_pdf::engine::Result<Arc<TextLayout>> {
            Err(prev_pdf::engine::Error::Engine(
                "cannot read this page".into(),
            ))
        }
    }
    let (_d5, mut v) = navigation_pdf();
    v.displays.insert(0, Arc::new(Unreadable));
    v.select_all();
    v.selection.get_mut().as_mut().unwrap().focus.0 = 0;
    let mut task = v.copy_selection();
    let (x, y) = v.layout.to_document(0, Point::new(50., 50.)).unwrap();
    let _ = v.text_press(x, y, 1);
    let _ = v.release(x, y);
    let mut replies = 0;
    while replies < 5 {
        let Some(mut s) = iced_runtime::task::into_stream(task) else {
            break;
        };
        let Some(iced_runtime::Action::Output(m)) = block_on(s.next()) else {
            break;
        };
        replies += 1;
        task = v.update(m);
    }
    let notices: Vec<_> = v
        .take_requests()
        .into_iter()
        .filter(|r| matches!(r, Request::Notice(_)))
        .collect();
    assert!(replies == 1 && v.pending_uses.is_empty() && notices.len() == 1);
    assert!(matches!(&notices[0], Request::Notice(n) if n.contains('1')));

    let (_d6, mut v) = navigation_pdf();
    v.select_all();
    let _ = v.copy_selection();
    assert!(!v.pending_uses.is_empty() && v.displays_requested.contains(&1));
    let _ = v.update(PdfMessage::DisplayReady(1, None));
    assert!(
        v.pending_uses.is_empty()
            && v.take_requests()
                .iter()
                .any(|r| matches!(r, Request::Notice(n) if n.contains('2')))
    );
    let (_d7, mut v) = navigation_pdf();
    v.select_all();
    v.selection.get_mut().as_mut().unwrap().focus.0 = 0;
    let _ = v.copy_selection();
    let _ = v.update(PdfMessage::DisplayReady(1, None));
    assert!(!v.pending_uses.is_empty());

    for redact in [true, false] {
        let (_d, mut v) = navigation_pdf();
        v.live_text_enabled = false;
        for page in 0..3 {
            let mut note = grade_box(100.);
            note.contents = "Grade".into();
            let edited = block_on(v.handle.edit(page, Edit::Add(note, None)));
            let shown = flatten(edited).unwrap().snapshot.unwrap().unwrap();
            v.displays.insert(page, shown.display);
        }
        v.select_all();
        let task = if redact {
            v.redact_selection()
        } else {
            v.highlight_selection(prev_pdf::annotation::TextMarkup::Highlight)
        };
        assert!(!v.pending_uses.is_empty() && v.selection().is_some());
        if redact {
            select(&mut v, 1);
        }
        let other = v.selection().filter(|_| redact);
        drain(&mut v, task, &mut None);
        assert_eq!(v.edits_sent(), 3);
        assert!(v.selection() == other);
    }
    let (_d9, mut v) = navigation_pdf();
    v.select_all();
    let sent = v.edits_sent();
    let _ = v.redact_selection();
    let _ = v.update(PdfMessage::DisplayReady(1, None));
    assert_eq!(v.edits_sent(), sent);
    assert!(v.selection().is_some() && v.pending_uses.is_empty());
    let said = v.take_requests();
    assert!(
        said.iter()
            .any(|r| matches!(r, Request::Notice(n) if n.contains("page 2")))
    );

    let (_d8, mut v) = parsed_pdf();
    let _ = v.update(PdfMessage::ViewChanged(v.view));
    let before = SharedDisplay(v.displays[&0].clone());
    let edited = flatten(block_on(v.handle.edit(0, Edit::Add(grade_box(100.), None)))).unwrap();
    let _ = v.edited(editing::Sent::plain(&v), Ok(edited));
    let _ = v.update(PdfMessage::TextReady(
        0,
        before,
        Some(Arc::new(TextLayout::default())),
        None,
    ));
    assert!(!v.texts.contains_key(&0));
    let new_txt = Arc::new(TextLayout::default());
    let now = SharedDisplay(v.displays[&0].clone());
    let _ = v.update(PdfMessage::TextReady(0, now, Some(new_txt.clone()), None));
    assert!(Arc::ptr_eq(&v.texts[&0], &new_txt));

    let (_d9, mut v) = navigation_pdf();
    let before_m = flatten(block_on(v.handle.markup(0))).unwrap();
    let mut note = grade_box(120.);
    note.contents = "FINAL GRADE".into();
    let ed = flatten(block_on(v.handle.edit(0, Edit::Add(note, None)))).unwrap();
    let _ = v.update(PdfMessage::Edited(editing::Sent::plain(&v), Ok(ed)));
    let _ = v.update(PdfMessage::MarkupReady(0, Some(before_m)));
    assert!(
        v.markup[&0].annotations.len() == 1
            && v.markup[&0].annotations[0].contents == "FINAL GRADE"
    );

    let (_d10, mut v) = navigation_pdf();
    v.live_text_enabled = false;
    let mut note = grade_box(120.);
    note.contents = "FIRST GRADE".into();
    let e1 = flatten(block_on(v.handle.edit(0, Edit::Add(note.clone(), None)))).unwrap();
    note.contents = "FINAL GRADE".into();
    let e2 = flatten(block_on(v.handle.edit(0, Edit::Update(note, None)))).unwrap();
    for (ord, rep) in [(2, e2), (1, e1)] {
        let t = v.update(PdfMessage::Edited(
            editing::Sent::numbered(&v, ord),
            Ok(rep),
        ));
        drain_text(&mut v, t);
    }
    v.select_all();
    assert!(
        v.selected_text()
            .unwrap_or_default()
            .contains("FINAL GRADE")
            && v.markup[&0].annotations[0].contents == "FINAL GRADE"
    );

    let (_d11, mut v) = navigation_pdf();
    v.live_text_enabled = false;
    let old = v.ensure_display(2);
    let mut note = grade_box(100.);
    note.contents = "FINAL GRADE".into();
    let ed = flatten(block_on(v.handle.edit(2, Edit::Add(note, None)))).unwrap();
    let fresh = Arc::clone(&ed.snapshot.as_ref().unwrap().as_ref().unwrap().display);
    let _ = v.update(PdfMessage::Edited(editing::Sent::numbered(&v, 1), Ok(ed)));
    let mut s = iced_runtime::task::into_stream(old).unwrap();
    while let Some(a) = block_on(s.next()) {
        if let iced_runtime::Action::Output(m) = a {
            let _ = v.update(m);
        }
    }
    assert!(Arc::ptr_eq(&v.displays[&2], &fresh));
    let go = v.update(PdfMessage::GoTo {
        page: 2,
        point: None,
    });
    drain_text(&mut v, go);
    v.select_all();
    assert!(
        v.selected_text()
            .unwrap_or_default()
            .contains("FINAL GRADE")
    );

    let (_d12, mut v) = parsed_pdf();
    let before_g = v.generation(0);
    let ed = flatten(block_on(v.handle.edit(0, Edit::Add(grade_box(100.), None)))).unwrap();
    let _ = v.edited(editing::Sent::plain(&v), Ok(ed));
    let (old_h, new_h) = (
        Handle::from_rgba(1, 1, vec![1; 4]),
        Handle::from_rgba(1, 1, vec![2; 4]),
    );
    let _ = v.update(PdfMessage::PreviewReady(0, before_g, Some(old_h.clone())));
    assert!(v.previews.get(&0).is_none_or(|k| k.id() != old_h.id()));
    let _ = v.update(PdfMessage::PreviewReady(
        0,
        v.generation(0),
        Some(new_h.clone()),
    ));
    assert_eq!(v.previews[&0].id(), new_h.id());
}

/// `count` pages, each with its own word.
fn worded_pdf(count: usize) -> (tempfile::TempDir, PdfViewer) {
    use crate::pdf::test_fixtures::{assemble_pdf, stream_object};
    let kids: String = (0..count).map(|at| format!("{} 0 R ", 4 + at)).collect();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!("<< /Type /Pages /Kids [{kids}] /Count {count} >>").into_bytes(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ];
    for page in 0..count {
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] \
                 /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>",
                4 + count + page
            )
            .into_bytes(),
        );
    }
    for page in 0..count {
        let words = format!("BT /F1 30 Tf 60 600 Td (word{page:03}) Tj ET");
        objects.push(stream_object("", words.as_bytes()));
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("words.pdf");
    std::fs::write(&path, assemble_pdf(&objects)).unwrap();
    let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path);
    let Opened::Ready(info) = flatten(block_on(opened)).unwrap() else {
        panic!("expected unlocked PDF")
    };
    let mut viewer = PdfViewer::new(handle, info, RenderPool::new(1));
    viewer.live_text_enabled = false;
    (dir, viewer)
}

/// Runs `task` with reading slower than parsing: a page's words arrive only
/// once nothing else is on its way. `between` sees the words on their way
/// before the first arrive. Gives what was copied, or nothing after `most`
/// answers with words, or after far more tasks than those take.
fn copy_read_slowly(
    viewer: &mut PdfViewer,
    task: Task<PdfMessage>,
    most: usize,
    between: impl FnOnce(&mut PdfViewer) -> Task<PdfMessage>,
) -> Option<String> {
    let (mut tasks, mut words) = (vec![task], std::collections::VecDeque::new());
    let (mut between, mut copied, mut read) = (Some(between), None, 0);
    let mut left = 20 * most;
    loop {
        while let Some(task) = tasks.pop() {
            left = left.checked_sub(1)?;
            let Some(mut stream) = iced_runtime::task::into_stream(task) else {
                continue;
            };
            while let Some(action) = block_on(stream.next()) {
                match action {
                    iced_runtime::Action::Output(message) => {
                        if matches!(&message, PdfMessage::Fresh(_, inner)
                            if matches!(**inner, PdfMessage::TextReady(..)))
                        {
                            words.push_back(message);
                        } else {
                            tasks.push(viewer.update(message));
                        }
                    }
                    iced_runtime::Action::Clipboard(iced_runtime::clipboard::Action::Write {
                        contents,
                        ..
                    }) => copied = Some(contents),
                    _ => {}
                }
            }
        }
        if let Some(between) = between.take() {
            tasks.push(between(viewer));
            continue;
        }
        let Some(message) = words
            .pop_front()
            .filter(|_| copied.is_none() && read < most)
        else {
            return copied;
        };
        read += 1;
        tasks.push(viewer.update(message));
    }
}

#[test]
fn a_copy_of_more_pages_than_are_held_ends_with_every_page() {
    const PAGES: usize = 120;
    let (_dir, mut v) = worded_pdf(PAGES);
    v.select_all();
    let copy = v.copy_selection();
    let copied = copy_read_slowly(&mut v, copy, 3 * PAGES, |_| Task::none());
    let copied = copied.expect("nothing was copied");
    for page in 0..PAGES {
        assert!(copied.contains(&format!("word{page:03}")), "page {page}");
    }
    assert!(v.pending_uses.is_empty() && v.texts_requested.is_empty());
}

#[test]
fn a_page_edited_while_a_long_copy_reads_it_is_copied_as_edited() {
    const PAGES: usize = 60;
    let (_dir, mut v) = worded_pdf(PAGES);
    v.select_all();
    let copy = v.copy_selection();
    let copied = copy_read_slowly(&mut v, copy, 3 * PAGES, |v| {
        let mut note = grade_box(100.);
        note.contents = "REGRADED".into();
        let edit = prev_pdf::worker::Edit::Add(note, None);
        let edited = flatten(block_on(v.handle.edit(50, edit))).unwrap();
        v.update(PdfMessage::Edited(editing::Sent::plain(v), Ok(edited)))
    });
    let copied = copied.expect("nothing was copied");
    assert!(copied.contains("REGRADED") && copied.contains("word059"));
}
