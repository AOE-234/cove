use super::*;

#[test]
fn color_choice_migrates_without_writing_the_old_switch() {
    for (legacy, expected) in [
        ("system-accent = true", ColorChoice::Cove),
        ("system-accent = false", ColorChoice::Cove),
        (
            r##"system-accent = false
accent-color = "#43A047""##,
            ColorChoice::Custom,
        ),
        (
            r##"system-accent = true
accent-color = "#43A047""##,
            ColorChoice::Cove,
        ),
    ] {
        let mut settings: Settings = toml::from_str(legacy).unwrap();
        assert_eq!(settings.color_choice(), expected);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        settings.save_to(&path).unwrap();
        assert_eq!(Settings::load_from(&path).unwrap().color_choice(), expected);
        let original_accent = settings.accent_color.clone();
        for choice in [ColorChoice::Cove, ColorChoice::System, ColorChoice::Custom] {
            settings.set_color_choice(choice);
            let saved = toml::to_string(&settings).unwrap();
            let reopened: Settings = toml::from_str(&saved).unwrap();
            assert_eq!(reopened.color_choice(), choice);
            assert_eq!(reopened.accent_color, original_accent);
            assert!(!saved.contains("system-accent = "));
        }
    }
}

#[test]
fn unknown_colors_value_preserves_other_settings() {
    for raw in [
        r#"
colors = "ocean"
language = "fr"
open-in-tabs = false
"#,
        r#"
colors = 42
language = "fr"
open-in-tabs = false
"#,
    ] {
        let mut settings: Settings = toml::from_str(raw).unwrap();
        assert_eq!(settings.colors, None);
        assert_eq!(settings.color_choice(), ColorChoice::Cove);
        assert_eq!(settings.language, "fr");
        assert!(!settings.open_in_tabs);

        settings.animations = !settings.animations;
        let saved = toml::to_string(&settings).unwrap();
        let reopened: Settings = toml::from_str(&saved).unwrap();
        assert_eq!(reopened.language, "fr");
        assert!(!reopened.open_in_tabs);
        assert_eq!(reopened.color_choice(), ColorChoice::Cove);
    }
}
