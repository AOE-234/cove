use super::*;

struct FailedPages;

impl Engine for FailedPages {
    fn open(&self, path: &Path) -> Result<Box<dyn Document>> {
        let bytes = std::fs::read(path).map_err(|error| Error::Open(error.to_string()))?;
        Ok(Box::new(StubSave(
            MupdfEngine.open(path)?,
            bytes,
            true,
            Arc::default(),
        )))
    }

    fn open_bytes(&self, bytes: &[u8]) -> Result<Box<dyn Document>> {
        MupdfEngine.open_bytes(bytes)
    }
}

#[test]
fn after_a_page_change_that_stopped_halfway_nothing_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let nav = common::navigation_fixture();
    for change in [
        PageEdit::Insert {
            at: 0,
            bytes: Arc::new(nav.clone()),
        },
        PageEdit::Reorder(vec![2, 0, 1]),
    ] {
        let path = write_file(&dir, "half.pdf", &nav);
        let (handle, opened) = DocumentHandle::open(Arc::new(FailedPages), path.clone());
        assert!(matches!(
            flatten(block_on(opened)).unwrap(),
            Opened::Ready(_)
        ));
        edit_doc(&handle, 0, Edit::Add(note("Accepted", 30.0), None));
        let failed = flatten(block_on(handle.pages(change)));
        let mark = flatten(block_on(
            handle.edit(1, Edit::Add(note("Grade: A-", 10.0), None)),
        ));
        assert!(matches!(mark, Err(Error::WritesStopped(WriteStop::Failed))));
        assert!(flatten(block_on(handle.extract(vec![1]))).is_err());
        let writes = Arc::new(AtomicUsize::new(0));
        let selected = ExportOptions {
            pages: Some(vec![1]),
            ..Default::default()
        };
        assert!(
            flatten(block_on(
                handle.export(selected, counting_writer(&writes, path.clone()))
            ))
            .is_err()
        );
        let save = flatten(block_on(
            handle.save(counting_writer(&writes, path.clone())),
        ));
        assert_eq!(writes.load(Ordering::SeqCst), 0);
        assert_eq!(std::fs::read(&path).unwrap(), nav);
        assert!(matches!(
            failed,
            Err(Error::WritesStopped(WriteStop::Failed))
        ));
        assert!(matches!(save, Err(Error::WritesStopped(WriteStop::Failed))));
        handle.set_figures([(0, Vec::new())].into());
        let copy = dir.path().join("recover.pdf");
        flatten(block_on(handle.export(
            ExportOptions::default(),
            counting_writer(&writes, copy.clone()),
        )))
        .unwrap();
        assert_eq!(writes.load(Ordering::SeqCst), 1);
        let recovered = MupdfEngine.open(&copy).unwrap();
        let marks = recovered.annotations(1).unwrap();
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].contents, "Accepted");
    }
}

fn redaction() -> Edit {
    let area = Rect::new(60., 60., 280., 110.);
    Edit::Add(Annotation::new(new_id(), Kind::Redact, area), None)
}

fn second_page_has_a_picture_without_colors() -> Vec<u8> {
    let page = |contents: u32| {
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {contents} 0 R /Resources << /Font << /F1 7 0 R >> >> >>").into_bytes()
    };
    let words = "BT /F1 18 Tf 72 700 Td (SECRETwords) Tj ET";
    let picture = "q 20 0 0 20 400 300 cm BI /W 1 /H 1 /BPC 8 ID x EI Q";
    assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec(),
        page(5),
        page(6),
        stream_object("", words.as_bytes()),
        stream_object("", format!("{words} {picture}").as_bytes()),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ])
}

#[test]
fn a_redaction_that_stopped_halfway_is_never_written() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(
        &dir,
        "half.pdf",
        &second_page_has_a_picture_without_colors(),
    );
    edit_doc(&handle, 0, Edit::Add(note("Grade: A-", 300.0), None));
    save_handle(&handle, &path);
    let before = std::fs::read(&path).unwrap();
    for page in [0, 1] {
        edit_doc(&handle, page, redaction());
    }
    let failed = flatten(block_on(handle.pages(PageEdit::ApplyRedactions)));
    let shown = display_of(&handle, 0).text().unwrap();
    assert!(shown.search("SECRETwords").is_empty());

    let writes = Arc::new(AtomicUsize::new(0));
    let writer = || counting_writer(&writes, path.clone());
    let guarded = || -> prev_pdf::worker::GuardedWriter {
        let write = writer();
        Box::new(move |bytes, _| write(bytes).map(|()| None))
    };
    let saves = [
        handle.save_markup(guarded(), None),
        handle.save_guarded(guarded()),
        handle.save(writer()),
    ]
    .map(|save| flatten(block_on(save)));
    assert_eq!(writes.load(Ordering::SeqCst), 0);
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let stopped = Error::WritesStopped(WriteStop::HalfRedacted);
    assert_eq!(failed.err(), Some(stopped.clone()));
    assert_eq!(saves, [(); 3].map(|()| Err(stopped.clone())));
    let later = flatten(block_on(handle.edit(0, redaction())));
    assert_eq!(later.err(), Some(stopped.clone()));
    let again = flatten(block_on(handle.pages(PageEdit::ApplyRedactions)));
    assert_eq!(again.err(), Some(stopped));
    let kept = MupdfEngine.open(&path).unwrap().annotations(0).unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].contents, "Grade: A-");
}

#[test]
fn a_redaction_that_changed_nothing_leaves_edits_to_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_file(&dir, "whole.pdf", &common::navigation_fixture());
    let (handle, opened) = DocumentHandle::open(Arc::new(FailedPages), path.clone());
    flatten(block_on(opened)).unwrap();
    edit_doc(&handle, 1, Edit::Add(note("Grade: A-", 300.0), None));
    edit_doc(&handle, 0, redaction());
    let failed = flatten(block_on(handle.pages(PageEdit::ApplyRedactions)));
    assert!(matches!(failed, Err(Error::Engine(_))));
    edit_doc(&handle, 1, Edit::Add(note("Well done", 400.0), None));
    save_handle(&handle, &path);
    let saved = MupdfEngine.open(&path).unwrap();
    assert_eq!(saved.annotations(0).unwrap().len(), 1);
    assert_eq!(saved.annotations(1).unwrap().len(), 2);
}

#[test]
fn nothing_is_redacted_once_writes_have_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let whole = common::navigation_fixture();
    let mut damaged = whole.clone();
    let end = damaged.windows(10).rposition(|w| w == b"startxref\n");
    damaged[end.unwrap() + 10] = b'9';
    for (stop, bytes) in [(WriteStop::Failed, &whole), (WriteStop::Repaired, &damaged)] {
        let (handle, _, _) = open_handle(&dir, "stopped.pdf", bytes);
        edit_doc(&handle, 0, redaction());
        if stop == WriteStop::Failed {
            handle.stop_writes();
        }
        let refused = flatten(block_on(handle.pages(PageEdit::ApplyRedactions)));
        assert_eq!(refused.err(), Some(Error::WritesStopped(stop)));
        assert_eq!(markup_of(&handle, 0).annotations.len(), 1);
        edit_doc(&handle, 0, Edit::Add(note("Grade: A-", 300.0), None));
    }
}
