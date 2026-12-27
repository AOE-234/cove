use super::*;
use crate::annotation::{Annotation, Kind};
use crate::engine::{Document, Result};
use crate::geometry::Rect;
use crate::worker::{DocumentHandle, Edit, FileStamp, flatten};
use futures::executor::block_on;
use std::sync::Mutex;

#[derive(Default)]
struct UndoesWhileChecking(Mutex<Option<DocumentHandle>>);

impl Engine for UndoesWhileChecking {
    fn open(&self, path: &std::path::Path) -> Result<Box<dyn Document>> {
        MupdfEngine.open(path)
    }
    fn open_bytes(&self, bytes: &[u8]) -> Result<Box<dyn Document>> {
        if let Some(handle) = self.0.lock().unwrap().take() {
            handle.set_figures(Default::default());
        }
        MupdfEngine.open_bytes(bytes)
    }
}

#[test]
fn a_grade_saves_after_an_image_edit_was_undone_during_its_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Sample.pdf");
    std::fs::write(&path, sample("", CONTENT, false)).unwrap();
    let engine = Arc::new(UndoesWhileChecking::default());
    let (handle, opened) = DocumentHandle::open(engine.clone(), path.clone());
    flatten(block_on(opened)).unwrap();
    let page = flatten(block_on(handle.display(0))).unwrap();
    let image = page.image_at(Point::new(100., 128.)).unwrap();
    for grade in ["91", "92"] {
        handle.set_figures(BTreeMap::from([(0, vec![normal(image)])]));
        *engine.0.lock().unwrap() = Some(handle.clone());
        let unwritten = handle.save_guarded(Box::new(|_, _| panic!("wrote an undone edit")));
        flatten(block_on(unwritten)).unwrap();
        assert!(engine.0.lock().unwrap().is_none());

        let mut note = Annotation::new(grade, Kind::Note, Rect::new(10., 10., 34., 34.));
        note.contents = grade.into();
        flatten(block_on(handle.edit(0, Edit::Add(note, None)))).unwrap();
        let file = path.clone();
        let written = handle.save_guarded(Box::new(move |bytes, _| {
            std::fs::write(&file, bytes).unwrap();
            Ok(FileStamp::of_path(&file).ok())
        }));
        flatten(block_on(written)).unwrap();
        let saved = MupdfEngine.open(&path).unwrap();
        assert!(!saved.was_repaired());
        assert_eq!(saved.page_count().unwrap(), 2);
        let notes = saved.annotations(0).unwrap();
        assert!(notes.iter().any(|note| note.contents == grade));
    }
}
