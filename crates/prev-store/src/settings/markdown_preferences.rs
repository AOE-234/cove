use super::*;

#[test]
fn accepts_whole_points_and_ignores_unknown_values() {
    let valid: Settings = toml::from_str(
        "appearance = \"dark\"\nmarkdown-text-size = 17\nmarkdown-full-width = true",
    )
    .unwrap();
    assert_eq!(valid.appearance, Appearance::Dark);
    assert_eq!(valid.markdown_text_size, 17);
    assert!(valid.markdown_full_width);
    let encoded = toml::to_string(&valid).unwrap();
    assert_eq!(toml::from_str::<Settings>(&encoded).unwrap(), valid);
    for supplied in ["false", "\"large\"", "3", "100", "12.5", "[16]"] {
        let invalid: Settings = toml::from_str(&format!(
            "appearance = \"dark\"\nmarkdown-text-size = {supplied}\nmarkdown-full-width = \"unknown\"",
        )).unwrap();
        assert_eq!(invalid.appearance, Appearance::Dark);
        assert_eq!(invalid.markdown_text_size, 16);
        assert!(!invalid.markdown_full_width);
    }
}

#[test]
fn reading_motion_defaults_and_round_trip() {
    let mut prefs: Settings = toml::from_str("").unwrap();
    assert!(prefs.laser_gravity);
    assert_eq!(prefs.scroll_speed, ScrollSpeed::Normal);
    assert_eq!(prefs.linked_scroll_mode, LinkedScrollMode::EqualDistance);
    assert_eq!(prefs.edge_split_delay, EdgeSplitDelay::BriefHold);
    for (name, value) in [
        ("brief-hold", EdgeSplitDelay::BriefHold),
        ("instant", EdgeSplitDelay::Instant),
        ("off", EdgeSplitDelay::Off),
    ] {
        let raw = format!("edge-split-delay = \"{name}\"");
        let setting: Settings = toml::from_str(&raw).unwrap();
        assert_eq!(setting.edge_split_delay, value);
        assert!(toml::to_string(&setting).unwrap().contains(&raw));
    }
    prefs.edge_split_delay = EdgeSplitDelay::Instant;
    prefs.laser_gravity = false;
    prefs.linked_scroll_mode = LinkedScrollMode::MatchPagePosition;
    for speed in [ScrollSpeed::Slow, ScrollSpeed::Normal, ScrollSpeed::Fast] {
        prefs.scroll_speed = speed;
        let saved = toml::to_string(&prefs).unwrap();
        assert_eq!(toml::from_str::<Settings>(&saved).unwrap(), prefs);
        assert!(!saved.contains("view-lock"));
    }
}

#[test]
fn migrates_legacy_laser_red_to_notability_red_and_preserves_other_colors() {
    let legacy: Settings = toml::from_str("laser-color = [255, 45, 32]\n").unwrap();
    assert_eq!(legacy.laser_color, [0xEA, 0x33, 0x23]);

    let green: Settings = toml::from_str("laser-color = [40, 205, 65]\n").unwrap();
    assert_eq!(green.laser_color, [0x28, 0xCD, 0x41]);

    let default_settings: Settings = toml::from_str("").unwrap();
    assert_eq!(default_settings.laser_color, [0xEA, 0x33, 0x23]);
}
