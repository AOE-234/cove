use super::*;

struct Counting(Arc<Mutex<Vec<usize>>>);

impl Engine for Counting {
    fn open(&self, path: &Path) -> Result<Box<dyn Document>> {
        let document = MupdfEngine.open(path)?;
        Ok(Box::new(StubSave(
            document,
            Vec::new(),
            true,
            Arc::clone(&self.0),
        )))
    }

    fn open_bytes(&self, bytes: &[u8]) -> Result<Box<dyn Document>> {
        MupdfEngine.open_bytes(bytes)
    }
}

pub(super) fn book(pages: usize) -> Vec<u8> {
    let kids: String = (0..pages)
        .map(|page| format!("{} 0 R ", 4 + 2 * page))
        .collect();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!("<< /Type /Pages /Kids [{kids}] /Count {pages} >>").into_bytes(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ];
    for page in 0..pages {
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents {} 0 R \
/Resources << /Font << /F1 3 0 R >> >> >>",
                5 + 2 * page
            )
            .into_bytes(),
        );
        let words = format!("BT /F1 12 Tf 20 200 Td (thesis {page}) Tj ET");
        objects.push(stream_object("", words.as_bytes()));
    }
    assemble_pdf(&objects)
}

fn matches(handle: &DocumentHandle, needle: &str) -> usize {
    let events = block_on(
        handle
            .search(needle.into(), Ticket::new())
            .collect::<Vec<_>>(),
    );
    let found = events
        .iter()
        .filter(|event| matches!(event, SearchEvent::Matches { .. }));
    found.count()
}

#[test]
fn find_opens_a_page_again_only_when_a_mark_changed_it() {
    const PAGES: usize = 70;
    let dir = tempfile::tempdir().unwrap();
    let path = write_file(&dir, "book.pdf", &book(PAGES));
    let opens = Arc::new(Mutex::new(Vec::new()));
    let (handle, opened) = DocumentHandle::open(Arc::new(Counting(Arc::clone(&opens))), path);
    flatten(block_on(opened)).unwrap();
    let opened = |needle: &str, found: usize| {
        assert_eq!(matches(&handle, needle), found, "{needle}");
        std::mem::take(&mut *opens.lock().unwrap()).len()
    };
    assert_eq!(opened("the", PAGES), PAGES);
    let mut opened_again = vec![opened("thes", PAGES), opened("thesis 6", 11)];
    edit_doc(&handle, 0, Edit::Add(note("Good", 30.), None));
    opened_again.extend([opened("absent", 0), opened("thesis", PAGES)]);
    assert_eq!(opened_again, [0, 0, 1, 0]);
}

#[test]
fn find_reads_only_the_changed_page_and_never_keeps_old_text() {
    let dir = tempfile::tempdir().unwrap();
    let mut doc = MupdfEngine.open_bytes(&common::form_fixture()).unwrap();
    doc.insert_document(1, &book(70)).unwrap();
    let path = write_file(&dir, "form.pdf", &doc.save().unwrap());
    let opens = Arc::new(Mutex::new(Vec::new()));
    let (handle, opened) = DocumentHandle::open(Arc::new(Counting(opens.clone())), path);
    flatten(block_on(opened)).unwrap();
    let field = markup_of(&handle, 0)
        .fields
        .into_iter()
        .find(|f| f.name == "name")
        .unwrap();
    assert_eq!(matches(&handle, "thesis"), 70);
    assert_eq!(std::mem::take(&mut *opens.lock().unwrap()).len(), 71);
    let check = |edit, present: &str, absent: &str| {
        edit_doc(&handle, 0, edit);
        assert_eq!(matches(&handle, present), 1, "{present}");
        assert_eq!(matches(&handle, absent), 0, "{absent}");
        assert_eq!(matches(&handle, "thesis"), 70);
        assert_eq!(
            std::mem::take(&mut *opens.lock().unwrap()).len(),
            1,
            "{present}"
        );
    };
    let mut mark = Annotation::new(new_id(), Kind::FreeText, Rect::new(72., 400., 300., 440.));
    mark.contents = "Zebra".into();
    check(Edit::Add(mark.clone(), None), "Zebra", "Gazelle");
    mark.contents = "Gazelle".into();
    check(Edit::Update(mark.clone(), None), "Gazelle", "Zebra");
    check(Edit::Remove(mark.id), "Annotate", "Gazelle");
    for (value, old) in [("Lemon", "Berry"), ("Berry", "Lemon")] {
        check(
            Edit::SetField {
                id: field.id,
                value: value.into(),
            },
            value,
            old,
        );
    }
}

#[test]
fn a_save_that_swaps_or_turns_pages_never_replaces_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = book(3);
    let changed = |change: fn(&mut dyn Document)| {
        let mut document = MupdfEngine.open_bytes(&bytes).unwrap();
        change(document.as_mut());
        document.save().unwrap()
    };
    for (written, kept) in [
        (changed(|_| {}), true),
        (changed(|document| document.move_page(0, 2).unwrap()), false),
        (
            changed(|document| document.rotate_page(1, 2).unwrap()),
            false,
        ),
        (
            changed(|document| document.rotate_page(1, 1).unwrap()),
            false,
        ),
    ] {
        let path = write_file(&dir, "pages.pdf", &bytes);
        let engine = Arc::new(StubSaveEngine(Some(written.clone())));
        let (handle, opened) = DocumentHandle::open(engine, path.clone());
        flatten(block_on(opened)).unwrap();
        let size = Rect::new(5., 5., 9., 9.);
        let mark = Annotation::new(new_id(), Kind::Square, size);
        let removed = edit_doc(&handle, 0, Edit::Add(mark.clone(), None));
        assert!(removed.is_none());
        edit_doc(&handle, 0, Edit::Remove(mark.id));
        let writes = Arc::new(AtomicUsize::new(0));
        let result = flatten(block_on(
            handle.save(counting_writer(&writes, path.clone())),
        ));
        assert_eq!(
            (result.is_ok(), writes.load(Ordering::SeqCst) == 1),
            (kept, kept)
        );
        let expected = if kept { &written } else { &bytes };
        assert_eq!(&std::fs::read(&path).unwrap(), expected);
    }
}

#[test]
fn the_pages_in_front_are_read_first_and_none_is_left_out() {
    use prev_pdf::worker::RenameMove;
    let dir = tempfile::tempdir().unwrap();
    let path = write_file(&dir, "book.pdf", &book(8));
    let opens = Arc::new(Mutex::new(Vec::new()));
    let (handle, opened) = DocumentHandle::open(Arc::new(Counting(opens.clone())), path);
    assert!(flatten(block_on(opened)).is_ok());
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let held = handle.rename(Box::new(move |_, _| {
        let _ = wait.recv();
        RenameMove::Refused(String::new())
    }));
    let mut pages: Vec<_> = (0..5).map(|page| handle.display(page)).collect();
    let mark = Annotation::new(new_id(), Kind::Square, Rect::new(10., 10., 50., 50.));
    let edited = handle.edit(0, Edit::Add(mark, None));
    pages.push(handle.display(6));
    handle.read_first(vec![6, 3, 2]);
    release.send(()).unwrap();
    let _ = block_on(held);
    assert!(flatten(block_on(edited)).is_ok());
    for page in pages {
        assert!(flatten(block_on(page)).is_ok());
    }
    // Page 6 was asked for after the edit, which nothing passes.
    assert_eq!(*opens.lock().unwrap(), [3, 2, 0, 1, 4, 0, 6]);
}
