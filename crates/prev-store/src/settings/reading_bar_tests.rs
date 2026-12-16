use super::*;

#[test]
fn existing_settings_file_loads_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("prev-dev.toml");
    // Include every field written by the previous settings schema.
    Settings::default().save_to(&path).unwrap();
    let mut before = b"# Keep this comment and the file bytes\n".to_vec();
    before.extend(std::fs::read(&path).unwrap());
    std::fs::write(&path, &before).unwrap();
    assert_eq!(
        Settings::load_or_create(&path, None).unwrap().reading_bar,
        None
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn damaged_reading_bar_never_fails_loading() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("testing.toml");
    for (value, expected) in [
        ("reading-bar = 3", None),
        ("reading-bar = \"x\"", None),
        ("[reading-bar]\nleft = 5", None),
        (
            "[reading-bar]\nleft = 5\nright = [\"share\", 7, \"nonsense\", \"more\", \"share\"]",
            Some(ReadingBar {
                left: vec![],
                right: ["share", "nonsense", "more", "share"]
                    .map(str::to_owned)
                    .to_vec(),
            }),
        ),
    ] {
        std::fs::write(&path, format!("appearance = \"dark\"\n{value}")).unwrap();
        let settings = Settings::load_or_create(&path, None).unwrap();
        assert_eq!(settings.appearance, Appearance::Dark);
        assert_eq!(settings.reading_bar, expected);
    }
}

#[test]
fn custom_layout_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("testing.toml");
    let custom = Settings {
        reading_bar: Some(ReadingBar {
            left: vec!["forward".into(), "back".into()],
            right: vec!["bookmark".into(), "fit-width".into()],
        }),
        ..Settings::default()
    };
    custom.save_to(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("[reading-bar]"));
    assert_eq!(Settings::load_or_create(&path, None).unwrap(), custom);
}

#[test]
fn standard_layout_writes_no_key() {
    let text = toml::to_string(&Settings::default()).unwrap();
    assert!(!text.contains("reading-bar"));
}
