use super::counted::book;
use super::*;
use prev_pdf::worker::{FileStamp, GuardedWriter};

fn guarded(writes: &Arc<AtomicUsize>, path: &Path) -> GuardedWriter {
    let write = counting_writer(writes, path.to_owned());
    let path = path.to_owned();
    Box::new(move |bytes, _| {
        write(bytes)?;
        Ok(FileStamp::of_path(&path).ok())
    })
}

#[test]
fn a_grade_refused_together_with_its_pictures_is_never_called_saved() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = book(1);
    let mut grade = note("92", 40.);
    grade.id = "grade".into();

    // What the document gives to write has other words on the page.
    let mut other = bytes.clone();
    let words = b"thesis 0";
    let at = other
        .windows(words.len())
        .position(|part| part == words)
        .unwrap();
    other[at + words.len() - 1] = b'9';
    let (changed, _, written) = open_handle(&dir, "other.pdf", &other);
    edit_doc(&changed, 0, Edit::Add(grade.clone(), None));
    save_handle(&changed, &written);
    let written = std::fs::read(&written).unwrap();

    let path = write_file(&dir, "graded.pdf", &bytes);
    let engine = Arc::new(StubSaveEngine(Some(written)));
    let (handle, opened) = DocumentHandle::open(engine, path.clone());
    flatten(block_on(opened)).unwrap();
    edit_doc(&handle, 0, Edit::Add(grade, None));
    handle.set_figures([(0, Vec::new())].into());
    let writes = Arc::new(AtomicUsize::new(0));
    let refused = flatten(block_on(handle.save_guarded(guarded(&writes, &path))));
    assert!(matches!(refused, Err(Error::Engine(_))), "{refused:?}");
    let again = handle.save_markup(guarded(&writes, &path), None);
    assert_eq!(
        flatten(block_on(again)),
        Err(Error::WritesStopped(WriteStop::Failed))
    );
    assert_eq!(writes.load(Ordering::SeqCst), 0);
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

/// Counts how often saved bytes are read back. `loses` gives documents whose
/// save leaves out whatever was changed.
#[derive(Default)]
struct ReadsBack {
    count: AtomicUsize,
    loses: bool,
}

impl Engine for ReadsBack {
    fn open(&self, path: &Path) -> Result<Box<dyn Document>> {
        MupdfEngine.open(path)
    }

    fn open_bytes(&self, bytes: &[u8]) -> Result<Box<dyn Document>> {
        self.count.fetch_add(1, Ordering::SeqCst);
        let document = MupdfEngine.open_bytes(bytes)?;
        if !self.loses {
            return Ok(document);
        }
        let saved = bytes.to_vec();
        Ok(Box::new(StubSave(document, saved, false, Arc::default())))
    }
}

fn typing(words: &str) -> Option<(usize, Edit)> {
    Some((0, Edit::Add(note(words, 40.), None)))
}

fn notes(path: &Path) -> Vec<String> {
    let file = MupdfEngine.open(path).unwrap();
    assert!(!file.was_repaired());
    let marks = file.annotations(0).unwrap();
    let mut words: Vec<_> = marks.into_iter().map(|mark| mark.contents).collect();
    words.sort();
    words
}

#[test]
fn a_draft_over_an_unchanged_document_is_written_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_file(&dir, "essay.pdf", &book(3));
    let engine = Arc::new(ReadsBack::default());
    let (handle, opened) = DocumentHandle::open(engine.clone(), path.clone());
    flatten(block_on(opened)).unwrap();
    let writes = Arc::new(AtomicUsize::new(0));
    let save = |draft| {
        engine.count.store(0, Ordering::SeqCst);
        writes.store(0, Ordering::SeqCst);
        let saved = handle.save_markup(guarded(&writes, &path), draft);
        flatten(block_on(saved)).unwrap();
        assert_eq!(writes.load(Ordering::SeqCst), 1);
        engine.count.load(Ordering::SeqCst)
    };
    // One reading for the copy the draft goes on, one for what was written.
    for words in ["9", "92"] {
        assert_eq!(save(typing(words)), 2);
        assert_eq!(notes(&path), [words]);
        assert!(markup_of(&handle, 0).annotations.is_empty());
    }
    // A change of the document itself is still checked on its own first.
    edit_doc(&handle, 0, Edit::Add(note("Good", 100.), None));
    assert_eq!(save(typing("92")), 3);
    assert_eq!(notes(&path), ["92", "Good"]);
    assert_eq!(save(typing("93")), 2);
    assert_eq!(notes(&path), ["93", "Good"]);
    assert_eq!(save(None), 1);
    assert_eq!(notes(&path), ["Good"]);
}

#[test]
fn a_save_that_loses_a_draft_or_a_grade_beside_it_replaces_nothing() {
    let lossy = || ReadsBack {
        loses: true,
        ..Default::default()
    };
    let cases: [(&str, Arc<dyn Engine>, bool); 3] = [
        ("draft alone", Arc::new(lossy()), false),
        ("draft after a grade", Arc::new(lossy()), true),
        ("grade before a draft", Arc::new(StubSaveEngine(None)), true),
    ];
    for (name, engine, graded) in cases {
        let dir = tempfile::tempdir().unwrap();
        let bytes = book(2);
        let path = write_file(&dir, "essay.pdf", &bytes);
        let (handle, opened) = DocumentHandle::open(engine, path.clone());
        flatten(block_on(opened)).unwrap();
        if graded {
            edit_doc(&handle, 0, Edit::Add(note("Good", 100.), None));
        }
        let writes = Arc::new(AtomicUsize::new(0));
        let save = || {
            let saved = handle.save_markup(guarded(&writes, &path), typing("92"));
            flatten(block_on(saved))
        };
        assert_eq!(save(), Err(Error::SavedLostNotes), "{name}");
        let stopped = Err(Error::WritesStopped(WriteStop::Failed));
        assert_eq!(save(), stopped, "{name}");
        assert_eq!(writes.load(Ordering::SeqCst), 0, "{name}");
        assert_eq!(std::fs::read(&path).unwrap(), bytes, "{name}");
        let kept = markup_of(&handle, 0).annotations;
        assert_eq!(kept.len(), usize::from(graded), "{name}");
    }
}

#[test]
fn an_unchanged_document_gives_back_the_bytes_it_was_read_from() {
    let mut files = vec![
        book(3),
        common::form_fixture(),
        common::navigation_fixture(),
    ];
    let mut saved = MupdfEngine.open_bytes(&files[0]).unwrap();
    saved.add_annotation(0, &note("Good", 40.), None).unwrap();
    assert_eq!(saved.unchanged_bytes(), None);
    files.push(saved.save().unwrap());
    let locked = ExportOptions {
        password: Some("open".into()),
        ..Default::default()
    };
    files.push(saved.export(&locked).unwrap());
    for (at, bytes) in files.iter().enumerate() {
        let mut document = MupdfEngine.open_bytes(bytes).unwrap();
        assert!(!document.needs_password() || document.authenticate("open"));
        let marks = document.annotations(0).unwrap().len();
        assert!(document.unchanged_bytes().as_ref() == Some(bytes), "{at}");
        // Asking changed nothing: the document still takes a mark and saves.
        document.add_annotation(0, &note("92", 100.), None).unwrap();
        assert_eq!(document.unchanged_bytes(), None, "{at}");
        let mut again = MupdfEngine.open_bytes(&document.save().unwrap()).unwrap();
        assert!(!again.needs_password() || again.authenticate("open"));
        assert_eq!(again.annotations(0).unwrap().len(), marks + 1, "{at}");
    }
}

#[test]
fn a_draft_no_pdf_can_hold_does_not_stop_the_saving_of_a_grade() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_file(&dir, "essay.pdf", &book(2));
    let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path.clone());
    flatten(block_on(opened)).unwrap();
    let writes = Arc::new(AtomicUsize::new(0));
    let save = |draft| flatten(block_on(handle.save_markup(guarded(&writes, &path), draft)));
    assert_eq!(save(typing("9\0")), Ok(()));
    assert_eq!(writes.load(Ordering::SeqCst), 0);
    edit_doc(&handle, 0, Edit::Add(note("Good", 100.), None));
    assert_eq!(save(typing("9\0")), Ok(()));
    assert_eq!(notes(&path), ["Good"]);
    assert_eq!(save(typing("92")), Ok(()));
    assert_eq!(notes(&path), ["92", "Good"]);
}
