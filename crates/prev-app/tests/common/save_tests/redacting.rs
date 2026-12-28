use super::*;
use iced::futures::executor::block_on;
use prev_store::versions::VersionStore;

fn graded(pages: usize) -> (tempfile::TempDir, PathBuf) {
    let page = |contents: usize| {
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents {contents} 0 R /Resources << /Font << /F1 5 0 R >> >> >>").into_bytes()
    };
    let words = "BT /F1 18 Tf 72 200 Td (SECRETwords) Tj ET";
    let refused = "q 20 0 0 20 200 50 cm BI /W 1 /H 1 /BPC 8 ID x EI Q";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("graded.pdf");
    let kids = ["3 0 R", "3 0 R 4 0 R"][pages - 1];
    let file = fixture::assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!("<< /Type /Pages /Kids [{kids}] /Count {pages} >>").into_bytes(),
        page(6),
        page(7),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        fixture::stream_object("", words.as_bytes()),
        fixture::stream_object("", format!("{words} {refused}").as_bytes()),
    ]);
    std::fs::write(&path, file).unwrap();
    (dir, path)
}

fn mark(d: &mut Driver, id: window::Id, pages: usize) {
    d.edit(id, note("Grade A"));
    for page in 0..pages {
        let area = Rect::new(60., 70., 280., 120.);
        let annotation = Annotation::new(new_id(), Kind::Redact, area);
        d.edit(id, AgentEdit::Add { page, annotation });
    }
    settle(d, id);
}

fn settle(d: &mut Driver, id: window::Id) {
    let quiet =
        |d: &Driver| !d.viewer(id).has_edits_in_flight() && !d.pdf(id).unwrap().has_saves_running();
    assert!(d.run_until(LIMIT, quiet));
}

fn redact(d: &mut Driver, id: window::Id) {
    d.send_pdf(d.prev.doc(id), pdf_window::Message::ApplyRedactions);
    settle(d, id);
}

fn words_in(display: &dyn prev_pdf::engine::PageDisplay) -> usize {
    display.text().unwrap().search("SECRETwords").len()
}

#[test]
fn nothing_is_redacted_when_the_edits_before_it_cannot_be_saved() {
    for case in ["replaced", "read-only", "failed before", "repaired"] {
        let (dir, path) = graded(1);
        if case == "repaired" {
            let mut bytes = std::fs::read(&path).unwrap();
            let end = bytes.windows(10).rposition(|w| w == b"startxref\n");
            bytes[end.unwrap() + 10] = b'9';
            std::fs::write(&path, bytes).unwrap();
        }
        let store = {
            isolate_stores();
            VersionStore::default_location().unwrap()
        };
        store.keep(&path).unwrap();
        let versions = store.list(&path);
        let (mut d, id) = Driver::new().with_file(&path);
        mark(&mut d, id, 1);
        let mut guard = None;
        match case {
            "replaced" => replace_on_disk(&path, &std::fs::read(graded(2).1).unwrap()),
            "repaired" => {}
            _ => guard = Some(ReadOnlyFolder::lock_parent(&path)),
        }
        if case == "failed before" {
            d.save_now(id);
            settle(&mut d, id);
            assert!(d.pdf(id).unwrap().save_failed());
            guard = None;
        }
        let on_disk = std::fs::read(&path).unwrap();
        redact(&mut d, id);
        drop(guard);

        let pdf = d.pdf(id).unwrap();
        let page = block_on(pdf.document().unwrap().display(0))
            .unwrap()
            .unwrap();
        assert_eq!(words_in(&*page), 1, "{case}");
        assert!(pdf.undo_state().available(false), "{case}");
        let left = store.list(&path);
        assert!(versions.iter().all(|kept| left.contains(kept)), "{case}");
        assert!(pdf.save_failed(), "{case}");
        let half = prev::fl!("pdf-half-redacted");
        assert!(pdf.shown_notice().is_some_and(|n| n != half), "{case}");
        assert_eq!(std::fs::read(&path).unwrap(), on_disk, "{case}");

        let copy = dir.path().join("copy.pdf");
        d.export(id, &[], &copy);
        assert!(d.run_until(LIMIT, |d| copy.exists()
            && !d.pdf(id).unwrap().has_exports_running()));
        assert!(notes_on_disk(&copy).contains(&"Grade A".into()), "{case}");
        let copy = MupdfEngine.open(&copy).unwrap();
        assert_eq!(words_in(&*copy.display(0).unwrap()), 1, "{case}");
    }
}

#[test]
fn a_half_redacted_window_closes_without_offering_a_copy() {
    let (_dir, path) = graded(2);
    let (mut d, id) = Driver::new().with_file(&path);
    mark(&mut d, id, 2);
    redact(&mut d, id);
    let saved = std::fs::read(&path).unwrap();
    let half = prev::fl!("pdf-half-redacted");
    let doc = d.prev.doc(id);
    for _ in 0..3 {
        let pdf = d.pdf(id).unwrap();
        assert_eq!(pdf.shown_notice(), Some(half.as_str()));
        assert!(!pdf.save_failed() && !pdf.blocks_title_bar_drag());
        assert_eq!(pdf.save_state(), SaveState::Saved);
        assert!(!pdf.share_status().permits(true));
        assert!(!pdf.share_status().waits_for_save(true));
        assert!(pdf.file_gap().is_some());
        d.send_pdf(doc, pdf_window::Message::DismissNotice);
        let save = d.prev.shortcut(doc, Action::Save);
        d.add(save);
        d.send(Message::Nothing);
        settle(&mut d, id);
    }
    d.close_and_wait(id, LIMIT);
    assert!(notes_on_disk(&path).contains(&"Grade A".into()));
    let kept = MupdfEngine.open(&path).unwrap();
    for page in [0, 1] {
        assert_eq!(words_in(&*kept.display(page).unwrap()), 1);
    }
    assert_eq!(std::fs::read(&path).unwrap(), saved);
}

#[test]
fn pages_of_a_half_redacted_pdf_never_go_into_another_one() {
    use prev::dnd::DragEvent;
    for title in [false, true] {
        let file = std::fs::read(graded(2).1).unwrap();
        let mut s = prev_test_kit::drop_window::setup("Half.pdf", Some(file));
        let source = s.source;
        mark(&mut s.driver, source, 2);
        redact(&mut s.driver, source);
        let before = std::fs::read(&s.target_path).unwrap();
        if title {
            let (surface, at) = (40602, pdf_window::drop_card_bounds(s.canvas).0.center());
            let (x, y) = (f64::from(at.x), f64::from(at.y));
            let prev = &mut s.driver.prev;
            prev.windows.get_mut(&s.target).unwrap().surface = Some(surface);
            (prev.drag_origin, prev.drag_whole) = (Some(s.source_doc), true);
            for event in [
                DragEvent::Entered {
                    surface,
                    accepted: true,
                    x,
                    y,
                },
                DragEvent::Dropped {
                    surface,
                    x,
                    y,
                    mime: prev::dnd::URI_LIST_MIME.into(),
                    data: prev::drag::uri_list(&s.source_path),
                    action: prev::drag::Action::Copy,
                },
            ] {
                let info = prev::dnd::DragPayloadInfo {
                    file_count: 1,
                    is_single_image: false,
                };
                let task = s.driver.prev.handle_surface_drag(event, surface, info);
                s.driver.add(task);
            }
        } else {
            let add = s.card(true);
            s.move_on(add);
            s.settle();
            s.let_go();
        }
        settle(&mut s.driver, s.target);
        s.save_target();
        assert_eq!(s.pages(s.target), 1);
        let target = s.driver.pdf(s.target).unwrap();
        let said = target.shown_notice().unwrap_or_default();
        assert!(said.contains("Redacting stopped partway"), "{said}");
        assert_eq!(std::fs::read(&s.target_path).unwrap(), before);
        let half = prev::fl!("pdf-half-redacted");
        let source = s.driver.pdf(source).unwrap();
        assert_eq!(source.shown_notice(), Some(half.as_str()));
    }
}

#[test]
fn a_window_closed_while_redacting_stays_until_the_earlier_versions_are_gone() {
    let (_dir, path) = graded(1);
    let (mut d, id) = Driver::new().with_file(&path);
    mark(&mut d, id, 1);
    d.save_now(id);
    settle(&mut d, id);
    let store = VersionStore::default_location().unwrap();
    assert_eq!(store.list(&path).len(), 1);

    let apply = Message::Pdf(d.prev.doc(id), pdf_window::Message::ApplyRedactions);
    let redacted = d.prev.update(apply);
    assert!(d.viewer(id).page_change_pending());
    d.send(Message::CloseRequested(id));
    let saved = |d: &Driver| {
        !d.pdf(id)
            .is_some_and(prev::pdf::window::PdfWindow::has_saves_running)
    };
    assert!(d.run_until(LIMIT, saved));
    let closed_early = d.run_until(Duration::from_millis(50), |d| !d.closed.is_empty());
    assert!(!closed_early, "closed before the redaction answered");
    d.add(redacted);
    assert!(d.run_until(LIMIT, |d| d.closed.contains(&id)));
    assert!(store.list(&path).is_empty());
    let kept = MupdfEngine.open(&path).unwrap();
    assert_eq!(words_in(&*kept.display(0).unwrap()), 0);
    assert!(notes_on_disk(&path).contains(&"Grade A".into()));
}

#[test]
fn a_closed_tab_still_deletes_the_versions_a_redaction_made_unsafe() {
    let (_dir, path) = graded(1);
    let (mut d, id) = Driver::new().with_file(&path);
    mark(&mut d, id, 1);
    d.save_now(id);
    settle(&mut d, id);
    let store = VersionStore::default_location().unwrap();
    assert_eq!(store.list(&path).len(), 1);

    let doc = d.prev.doc(id);
    let apply = Message::Pdf(doc, pdf_window::Message::ApplyRedactions);
    let redacted = d.prev.update(apply);
    let tab = d.prev.windows.remove(&id).unwrap().tabs.remove(0);
    d.prev.pending_saves.insert(doc, tab);
    d.add(redacted);
    assert!(d.run_until(LIMIT, |_| store.list(&path).is_empty()));
}

fn many_pages(count: usize) -> (tempfile::TempDir, PathBuf) {
    let kids: String = (0..count).map(|n| format!("{} 0 R ", n + 5)).collect();
    let page = b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents 4 0 R /Resources << /Font << /F1 3 0 R >> >> >>";
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!("<< /Type /Pages /Kids [{kids}] /Count {count} >>").into_bytes(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        fixture::stream_object("", b"BT /F1 18 Tf 72 200 Td (SECRETwords) Tj ET"),
    ];
    objects.extend(vec![page.to_vec(); count]);
    let dir = test_folder();
    let path = dir.path().join("long.pdf");
    std::fs::write(&path, fixture::assemble_pdf(&objects)).unwrap();
    (dir, path)
}

#[test]
fn redactions_are_not_applied_while_chosen_words_still_wait_for_their_marks() {
    use pdf_window::Message as P;
    const PAGES: usize = 10;
    let wait = prev::fl!("pages-redact-wait");
    let other_tab = "Finish the edit in the other tab before changing pages.";
    for way in ["asked", "applied", "other tab"] {
        let (_dir, path) = many_pages(PAGES);
        isolate_stores();
        let versions = VersionStore::default_location().unwrap();
        versions.keep(&path).unwrap();
        let (mut d, id) = Driver::new().with_file(&path);
        let doc = d.prev.doc(id);
        let area = Rect::new(20., 20., 60., 40.);
        let annotation = Annotation::new(new_id(), Kind::Redact, area);
        d.edit(
            id,
            AgentEdit::Add {
                page: 0,
                annotation,
            },
        );
        settle(&mut d, id);
        let mut from = doc;
        if way == "other tab" {
            let open = d.prev.open_from(vec![path.clone()], OpenFrom::Strip(id));
            d.add(open);
            assert!(d.run_until(LIMIT, |d| d.tabs(id).len() == 2
                && d.pdf(id).is_some_and(|p| p.viewer().is_some())));
            from = d.prev.doc(id);
            d.send(Message::Strip(id, tabs::StripMessage::Select(doc)));
        }
        d.send_edit(doc, EditMessage::SetTool(prev::pdf::markup::Tool::Select));
        settle(&mut d, id);
        let kept = versions.list(&path);
        assert!(!kept.is_empty(), "{way}");

        let task = d.prev.shortcut(doc, Action::SelectAll);
        d.add(task);
        d.send_edit(doc, EditMessage::SetTool(prev::pdf::markup::Tool::Redact));
        d.send_pdf(
            from,
            if way == "asked" {
                P::ConfirmRedactions(true)
            } else {
                P::ApplyRedactions
            },
        );
        let marks = |d: &Driver, page| {
            let markup = d.viewer(id).handle.markup(page);
            block_on(markup).unwrap().unwrap().annotations.len()
        };
        assert!(
            d.run_until(LIMIT, |d| marks(d, PAGES - 1) == 1),
            "{way}: the mark was dropped"
        );
        settle(&mut d, id);
        let told = match &d.prev.tab(from).unwrap().content {
            Content::Document(document) => document.pdf.as_ref().unwrap().shown_notice(),
            _ => None,
        };
        assert_eq!(
            told,
            Some(if way == "other tab" { other_tab } else { &wait })
        );
        assert_eq!(marks(&d, 0), 2, "{way}");
        let left = versions.list(&path);
        assert!(kept.iter().all(|kept| left.contains(kept)), "{way}");

        d.send_pdf(from, P::ApplyRedactions);
        let applied = "Applied 11 redactions.";
        assert!(
            d.run_until(LIMIT, |d| match &d.prev.tab(from).unwrap().content {
                Content::Document(document) => {
                    document.pdf.as_ref().unwrap().shown_notice() == Some(applied)
                }
                _ => false,
            })
        );
        settle(&mut d, id);
        d.close_and_wait(id, LIMIT);
        let saved = MupdfEngine.open(&path).unwrap();
        for page in 0..PAGES {
            let display = saved.display(page).unwrap();
            assert_eq!(words_in(&*display), 0, "{way}: page {page}");
        }
    }
}
