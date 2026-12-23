use super::*;

#[test]
fn a_color_choice_keeps_the_picked_color() {
    let mut settings = Settings {
        accent_color: Some("#43A047".into()),
        ..Settings::default()
    };
    assert_eq!(settings.color_choice(), ColorChoice::Cove);
    for choice in [ColorChoice::Cove, ColorChoice::System, ColorChoice::Custom] {
        settings.set_color_choice(choice);
        let saved = toml::to_string(&settings).unwrap();
        let reopened: Settings = toml::from_str(&saved).unwrap();
        assert_eq!(reopened.color_choice(), choice);
        assert_eq!(reopened.accent_color, settings.accent_color);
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
        let mut settings = Settings::parse(raw).unwrap();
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
