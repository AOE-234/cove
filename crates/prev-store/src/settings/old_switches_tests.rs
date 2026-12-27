use super::*;

#[test]
fn settings_with_switches_for_removed_tools_still_load_whole() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::write(
        &path,
        "appearance = \"dark\"\nask-before-trash = false\n\n[ask-before]\nreading = true\n\
         viewing = false\nmarking-up = true\nediting = false\nsigning = true\n\
         redacting = true\nexporting = false\nprinting = true\n",
    )
    .unwrap();
    let old = Settings::load_from(&path).unwrap();
    assert!(old.ask_before.reading && !old.ask_before.viewing && old.ask_before.marking_up);
    assert!(old.appearance == Appearance::Dark && !old.ask_before_trash);
    old.save_to(&path).unwrap();
    assert_eq!(Settings::load_from(&path).unwrap(), old);
}
