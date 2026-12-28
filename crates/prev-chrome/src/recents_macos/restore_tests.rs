use super::*;

#[test]
fn a_late_recent_check_cannot_restore_a_cleared_list() {
    let a = PathBuf::from("/grades/a.pdf");
    let b = PathBuf::from("/grades/b.pdf");
    let checked = vec![a.clone(), b.clone()];
    merge_checked(
        vec![],
        vec![],
        &checked,
        &checked,
        |_| unreachable!(),
        |_| unreachable!(),
    );
    merge_checked(
        checked.clone(),
        checked.clone(),
        &checked,
        &checked,
        |_| unreachable!(),
        |_| unreachable!(),
    );
    let mut restored = Vec::new();
    let mut saved = Vec::new();
    merge_checked(
        vec![a.clone()],
        vec![b.clone()],
        &checked,
        &checked,
        |p| restored = p.to_owned(),
        |paths| saved = paths,
    );
    assert_eq!(restored, [b, a]);
    assert_eq!(saved, restored);
}
