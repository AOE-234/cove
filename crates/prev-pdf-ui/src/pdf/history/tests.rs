use super::*;
use prev_pdf::annotation::Kind;
use prev_pdf::geometry::Rect;

fn square() -> Annotation {
    Annotation::new("a", Kind::Square, Rect::new(0.0, 0.0, 10.0, 10.0))
}

#[test]
fn undo_and_redo_walk_the_changes() {
    let mut history = History::default();
    history.record(Change::Added {
        page: 2,
        annotation: square(),
        content: None,
        removed: None,
    });
    assert!(history.labels().undo.is_some() && history.labels().redo.is_none());
    let Some((Step::Annotation(page, edit), _)) = history.undo() else {
        panic!("no annotation step");
    };
    assert_eq!(page, 2);
    assert!(matches!(*edit, Edit::Remove(ref id) if id == "a"));
    let Some((Step::Annotation(_, edit), _)) = history.redo() else {
        panic!("no annotation step");
    };
    assert!(matches!(*edit, Edit::Add(..)), "no token yet, so add again");
    assert!(history.labels().undo.is_some() && history.labels().redo.is_none());
}

#[test]
fn new_changes_clear_redo() {
    let mut history = History::default();
    let field = |value: &str| Change::Field {
        page: 0,
        id: 7,
        before: String::new(),
        after: value.into(),
    };
    history.record(field("one"));
    history.undo();
    assert!(history.labels().redo.is_some());
    history.record(field("two"));
    assert!(history.labels().redo.is_none());
}

#[test]
fn failed_undo_and_redo_leave_the_same_step_available_to_retry() {
    let mut history = History::default();
    let entry = history.record(Change::Field {
        page: 0,
        id: 7,
        before: "B".into(),
        after: "A".into(),
    });
    history.undo().unwrap();
    history.failed(entry, Some(Replay::Undo));
    assert!(history.labels().redo.is_none());
    assert_eq!(history.undo().unwrap().1, entry);
    history.redo().unwrap();
    history.failed(entry, Some(Replay::Redo));
    assert!(history.labels().undo.is_none());
    assert_eq!(history.redo().unwrap().1, entry);
}

#[test]
fn page_changes_wait_for_their_outcome() {
    let mut history = History::default();
    let entry = history.record(Change::Pages(PageChange::Removed {
        pages: vec![1],
        removed: None,
    }));
    assert!(history.undo().is_none(), "nothing to put back yet");
    history.page_outcome(entry, &PageOutcome::Removed(Vec::new()));
    assert!(matches!(
        history.undo(),
        Some((Step::Pages(PageEdit::Restore(_)), _))
    ));
    assert!(matches!(
        history.redo(),
        Some((Step::Pages(PageEdit::Remove(ref pages)), _)) if pages == &[1]
    ));
}

#[test]
fn answers_go_to_their_change_after_later_ones() {
    let mut history = History::default();
    let inserted = history.record(Change::Pages(PageChange::Inserted {
        at: 1,
        count: 0,
        source: Insertion::Blank(prev_pdf::geometry::Size::new(612.0, 792.0)),
        removed: None,
    }));
    let rotated = history.record(Change::Pages(PageChange::Rotated {
        pages: vec![0],
        quarter_turns: 1,
    }));
    history.page_outcome(inserted, &PageOutcome::Inserted { at: 1, count: 1 });
    history.page_outcome(rotated, &PageOutcome::Done);
    assert!(matches!(
        history.undo(),
        Some((Step::Pages(PageEdit::Rotate { .. }), _))
    ));
    assert!(matches!(
        history.undo(),
        Some((Step::Pages(PageEdit::Remove(ref pages)), _)) if pages == &[1]
    ));
}
