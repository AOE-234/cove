use super::*;

#[test]
fn a_file_that_arrived_after_the_question_is_not_trashed() {
    let mut prev = bare();
    let id = start_window(&mut prev);
    let dir = crate::app::test_folder();
    let path = dir.path().join(format!("{}-late.md", marker()));
    let _ = prev.ask_to_trash(id, vec![path.clone()], None);
    std::fs::write(&path, "new arrival").unwrap();
    answer(&mut prev, true, false);
    let landed = Landed(std::mem::take(&mut prev.trash_landed));
    assert!(landed.0.is_empty());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "new arrival");
}
