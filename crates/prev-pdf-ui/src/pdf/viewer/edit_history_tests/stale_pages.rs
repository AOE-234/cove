use super::*;

#[test]
fn tab_passes_a_page_with_a_damaged_mark() {
    let page = |id| {
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Annots [{id} 0 R] >>")
            .into_bytes()
    };
    let field = |name| {
        format!("<< /Type /Annot /Subtype /Widget /FT /Tx /T ({name}) /Rect [20 20 120 40] >>")
            .into_bytes()
    };
    let (_dir, mut viewer) = open_fixture(fixture::assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [6 0 R 8 0 R] >> >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>".to_vec(),
        page(6),
        page(7),
        page(8),
        field("first"),
        b"<< /Type /Annot /Subtype /Screen /NM (screen) >>".to_vec(),
        field("last"),
    ]));
    let middle = flatten(block_on(viewer.handle.markup(1))).unwrap();
    assert!(middle.annotations.is_empty() && middle.fields.is_empty());
    let first = flatten(block_on(viewer.handle.markup(0))).unwrap();
    viewer.focus_field(0, first.fields[0].clone());
    viewer.markup.insert(0, first.into());
    let next = reply(viewer.update(PdfMessage::Editing(EditMessage::TabField(false))));
    let _ = viewer.update(next);
    assert_eq!(viewer.edit.field.as_ref().map(|f| f.page), Some(2));
}

#[test]
fn split_discards_old_words_and_links_after_a_page_change() {
    let (_dir, mut owner) = super::tests::navigation_pdf();
    let mut split = PdfViewer::new(
        owner.handle.clone(),
        owner.info.clone(),
        owner.render_pool(),
    );
    let words = Arc::new(TextLayout::default());
    split.texts.insert(0, words.clone());
    split.native_texts.insert(0, words.clone());
    split.ocr_patches.insert(0, words);
    split.ocr_pages.insert(0);
    split.links.insert(0, Default::default());
    split.pinned_page = Some(1);
    owner.epoch += 1;
    let _ = split.sync_external_mutation(&owner);
    assert!(!split.is_page_ocr(0));
    assert!(
        split.texts.is_empty() && split.native_texts.is_empty() && split.ocr_patches.is_empty()
    );
    assert!(split.links.is_empty() && split.pinned_page.is_none());
}

#[test]
fn failed_edits_and_a_damaged_mark_preserve_undo_and_changed_signals() {
    for kind in ["add", "update", "remove", "field"] {
        let (dir, mut viewer) = open_fixture(fixture::form_fixture());
        let first = agent(
            &mut viewer,
            AgentEdit::Add {
                page: 0,
                annotation: note("first", "First grade"),
            },
        );
        assert_eq!(deliver(&mut viewer, first), 1);
        let bad = match kind {
            "add" => AgentEdit::Add {
                page: 99,
                annotation: note("missing", ""),
            },
            "update" => AgentEdit::Change {
                page: 0,
                before: Box::new(note("missing", "")),
                after: Box::new(note("missing", "Updated")),
            },
            "remove" => AgentEdit::Remove {
                page: 0,
                annotation: note("missing", ""),
            },
            _ => {
                let mut f = name_field(&viewer.handle);
                f.id = 999;
                AgentEdit::Field {
                    page: 0,
                    field: Box::new(f),
                    value: "Missing".into(),
                }
            }
        };
        let failure = agent(&mut viewer, bad);
        let last = agent(
            &mut viewer,
            AgentEdit::Add {
                page: 0,
                annotation: note("last", "Last grade"),
            },
        );
        assert_eq!(deliver(&mut viewer, last), 1);
        let _ = viewer.update(failure);
        let reqs = viewer.take_requests();
        assert!(
            reqs.iter().any(|r| matches!(r, Request::Notice(_)))
                && !reqs.iter().any(|r| matches!(r, Request::Changed))
        );
        step(&mut viewer, EditMessage::Undo);
        let after_one = flatten(block_on(viewer.handle.markup(0))).unwrap();
        assert!(after_one.annotations.len() == 1 && after_one.annotations[0].id == "first");
        let undo = reply(viewer.update(PdfMessage::Editing(EditMessage::Undo)));
        assert_eq!(deliver(&mut viewer, undo), 1);
        assert!(
            flatten(block_on(saved(&viewer, &dir).markup(0)))
                .unwrap()
                .annotations
                .is_empty(),
            "{kind}"
        );
    }

    let bytes = fixture::assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Annots [4 0 R] >>".to_vec(),
        b"<< /Type /Annot /Subtype /Screen /NM (screen) >>".to_vec(),
    ]);
    let (dir, mut viewer) = open_fixture(bytes);
    assert!(
        flatten(block_on(viewer.handle.markup(0)))
            .unwrap()
            .annotations
            .is_empty()
    );
    assert!(flatten(block_on(viewer.handle.markup(1))).is_err());
    let ann = add_stamp(&mut viewer, 20, [0, 180, 0, 255]);
    assert_eq!(colored_pixels(&saved(&viewer, &dir), 20, 1), 10_000);
    let rem = agent(
        &mut viewer,
        AgentEdit::Remove {
            page: 0,
            annotation: ann,
        },
    );
    assert!(deliver(&mut viewer, rem) == 1 && colored_pixels(&saved(&viewer, &dir), 20, 1) == 0);
    step(&mut viewer, EditMessage::Undo);
    assert_eq!(colored_pixels(&saved(&viewer, &dir), 20, 1), 10_000);
}
