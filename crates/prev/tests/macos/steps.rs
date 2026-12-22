use super::*;

pub(super) fn check(go: &Submenu, pdf: MenuState) {
    for (folder_steps, next, previous) in [
        ([false, true], true, false),
        ([true, false], false, true),
        ([false; 2], false, false),
    ] {
        sync_menu_state(MenuState {
            folder_steps,
            ..pdf
        });
        assert!(has_item(go, "Next File  ⌥→", Some(next)));
        assert!(has_item(go, "Previous File  ⌥←", Some(previous)));
    }
    assert_eq!(equivalent(go, "Next File  ⌥→").0, "");
}
