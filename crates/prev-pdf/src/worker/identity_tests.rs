#![allow(clippy::disallowed_methods, reason = "Only disposable test files")]
use super::*;
use crate::annotation::{Annotation, Kind, new_id};
use crate::mupdf_engine::MupdfEngine;
use futures::executor::block_on;

pub(super) fn sample_pdf() -> Vec<u8> {
    let mut doc = crate::PictureDocument::new();
    let bitmap = Bitmap {
        width: 8,
        height: 8,
        pixels: vec![255; 8 * 8 * 4],
    };
    doc.add(
        &bitmap,
        Size::new(200.0, 200.0),
        Rect::new(0.0, 0.0, 200.0, 200.0),
    )
    .unwrap();
    doc.finish().unwrap()
}

#[test]
fn stamp_does_not_follow_a_link_back_to_the_open_file() {
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("paper.pdf");
    let link = dir.path().join("alias.pdf");
    fs::write(&original, sample_pdf()).unwrap();
    std::os::unix::fs::symlink(&original, &link).unwrap();
    assert!(FileStamp::of_path(&link).is_err());
    assert!(FileStamp::of_path(&original).is_ok());
}

#[test]
fn worker_records_identity_at_open_and_after_save_and_updates_on_rename() {
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("paper.pdf");
    let new = dir.path().join("graded.pdf");
    std::fs::write(&old, sample_pdf()).unwrap();
    let open_id = FileStamp::of_path(&old).unwrap();

    let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), old.clone());
    assert!(matches!(flatten(block_on(opened)), Ok(Opened::Ready(_))));
    assert_eq!(handle.last_stamp(), Some(open_id));

    // First rename probe sees the identity recorded at open.
    let seen = flatten(block_on(handle.rename(Box::new(move |path, identity| {
        assert_eq!(path, old.as_path());
        assert_eq!(identity, Some(open_id));
        RenameMove::Refused("probe".into())
    }))))
    .unwrap();
    assert_eq!(seen, RenameMove::Refused("probe".into()));

    // An edit + save replaces the file atomically (new inode/size) and refreshes identity.
    let mut note = Annotation::new(new_id(), Kind::Note, Rect::new(10.0, 10.0, 40.0, 40.0));
    note.contents = "95".into();
    flatten(block_on(handle.edit(0, Edit::Add(note, None)))).unwrap();
    let old_for_save = dir.path().join("paper.pdf");
    flatten(block_on(handle.save_guarded(Box::new(
        move |bytes, expected| {
            assert_eq!(expected, Some(&open_id));
            let tmp = old_for_save.with_extension("tmp");
            std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
            std::fs::rename(&tmp, &old_for_save).map_err(|e| e.to_string())?;
            FileStamp::of_path(&old_for_save)
                .map(Some)
                .map_err(|e| e.to_string())
        },
    ))))
    .unwrap();
    let saved_id = FileStamp::of_path(&dir.path().join("paper.pdf")).unwrap();
    assert_ne!(saved_id.ino, open_id.ino);
    assert_eq!(handle.last_stamp(), Some(saved_id));

    // Move the file via Request::Rename and confirm worker path + identity update.
    let new_for_move = new.clone();
    let moved = flatten(block_on(handle.rename(Box::new(move |path, identity| {
        assert_eq!(identity, Some(saved_id));
        std::fs::rename(path, &new_for_move).unwrap();
        let after = FileStamp::of_path(&new_for_move).unwrap();
        RenameMove::Moved {
            path: new_for_move,
            identity: Some(after),
        }
    }))))
    .unwrap();
    let moved_id = FileStamp::of_path(&new).unwrap();
    assert_eq!(
        moved,
        RenameMove::Moved {
            path: new.clone(),
            identity: Some(moved_id),
        }
    );
    assert_eq!(handle.last_stamp(), Some(moved_id));
    assert!(block_on(handle.disk_matches_opened()).unwrap());

    // A subsequent rename sees the new path and updated identity.
    let new_check = new.clone();
    let probe = flatten(block_on(handle.rename(Box::new(move |path, identity| {
        assert_eq!(path, new_check.as_path());
        assert_eq!(identity, Some(moved_id));
        RenameMove::Refused("ok".into())
    }))))
    .unwrap();
    assert_eq!(probe, RenameMove::Refused("ok".into()));
}

#[test]
fn rename_stopped_latches_writes_stopped_on_worker() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("paper.pdf");
    std::fs::write(&path, sample_pdf()).unwrap();

    let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path.clone());
    assert!(matches!(flatten(block_on(opened)), Ok(Opened::Ready(_))));

    let stopped =
        flatten(block_on(handle.rename(Box::new(|_, _| {
            RenameMove::Stopped("swap detected".into())
        }))))
        .unwrap();
    assert_eq!(stopped, RenameMove::Stopped("swap detected".into()));

    // A rejected edit does not invent a grade that needs recovery.
    assert!(flatten(block_on(handle.pages(PageEdit::Remove(vec![0])))).is_err());
    assert_eq!(
        flatten(block_on(
            handle.save(Box::new(|_| Err("unexpected write".into())))
        )),
        Ok(())
    );
    assert!(flatten(block_on(handle.edit(0, Edit::Remove("missing".into())))).is_err());
    assert_eq!(
        flatten(block_on(
            handle.save(Box::new(|_| Err("unexpected write".into())))
        )),
        Ok(())
    );

    // A later edit and save must refuse with WritesStopped(Failed) without calling Writer.
    let mut note = Annotation::new(new_id(), Kind::Note, Rect::new(10.0, 10.0, 40.0, 40.0));
    note.contents = "99".into();
    flatten(block_on(handle.edit(0, Edit::Add(note, None)))).unwrap();
    let result = flatten(block_on(handle.save(Box::new(|_| {
        panic!("writer must not be called after RenameMove::Stopped");
    }))));
    assert_eq!(result, Err(Error::WritesStopped(WriteStop::Failed)));

    // Another rename also refuses with WritesStopped(Failed).
    let again = flatten(block_on(handle.rename(Box::new(|_, _| {
        panic!("renamer must not be called after WritesStopped");
    }))));
    assert_eq!(again, Err(Error::WritesStopped(WriteStop::Failed)));
}

#[test]
fn contents_asked_for_during_find_do_not_wait_for_its_end() {
    let mut doc = crate::PictureDocument::new();
    let bitmap = Bitmap {
        width: 8,
        height: 8,
        pixels: vec![255; 8 * 8 * 4],
    };
    for _ in 0..60 {
        let size = Size::new(200.0, 200.0);
        doc.add(&bitmap, size, Rect::new(0.0, 0.0, 200.0, 200.0))
            .unwrap();
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.pdf");
    fs::write(&path, doc.finish().unwrap()).unwrap();
    let engine: Arc<dyn Engine> = Arc::new(MupdfEngine);
    let document = engine.open(&path).unwrap();
    let mut thread = DocumentThread::new(document, engine, path, None, Arc::default());
    let (_requests, queue) = mpsc::channel();
    let (events, mut found) = stream::unbounded();
    let find = Request::Search {
        view: None,
        origin: 0,
        needle: "tide".into(),
        ticket: Ticket::new(),
        events,
    };
    thread.handle(find, &queue);
    let (reply, mut contents) = oneshot::channel();
    thread.handle(Request::Outline(reply), &queue);
    while contents.try_recv().unwrap().is_none() {
        assert!(!thread.searches.is_empty(), "Find ended first");
        thread.advance();
    }
    // And Find goes on to its end.
    while !thread.searches.is_empty() {
        thread.advance();
    }
    let mut last = None;
    while let Ok(event) = found.try_recv() {
        last = Some(event);
    }
    assert!(matches!(last, Some(SearchEvent::Finished)));
}
