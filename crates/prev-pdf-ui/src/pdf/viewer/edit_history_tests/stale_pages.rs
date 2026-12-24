use super::*;

#[test]
fn tab_skips_a_damaged_page() {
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
    assert!(flatten(block_on(viewer.handle.markup(1))).is_err());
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
