use super::*;

fn character(text: &str) -> Key {
    Key::Character(text.into())
}

#[test]
fn command_shortcuts() {
    assert_eq!(
        lookup(&character("t"), Modifiers::COMMAND),
        Some(Action::NewTab)
    );
    assert_eq!(
        lookup(&character("T"), Modifiers::COMMAND | Modifiers::SHIFT),
        Some(Action::ReopenClosedTab)
    );
    assert_eq!(
        lookup(&character("o"), Modifiers::COMMAND),
        Some(Action::Open)
    );
    assert_eq!(
        lookup(&character("W"), Modifiers::COMMAND),
        Some(Action::CloseWindow)
    );
    assert_eq!(
        lookup(&character(","), Modifiers::COMMAND),
        Some(Action::Settings)
    );
    assert_eq!(
        lookup(&character("F"), Modifiers::COMMAND | Modifiers::SHIFT),
        Some(Action::ShowAllResults)
    );
    assert_eq!(
        lookup(&character("p"), Modifiers::COMMAND | Modifiers::ALT),
        Some(Action::Slideshow)
    );
    assert_eq!(
        lookup(&character("f"), Modifiers::COMMAND),
        Some(Action::Find)
    );
    assert_eq!(
        lookup(&character("G"), Modifiers::COMMAND | Modifiers::SHIFT),
        Some(Action::FindPrevious)
    );
    assert_eq!(
        lookup(&character("2"), Modifiers::COMMAND | Modifiers::ALT),
        Some(Action::Thumbnails)
    );
}

#[test]
fn zoom_in_with_or_without_shift() {
    assert_eq!(
        lookup(&character("="), Modifiers::COMMAND),
        Some(Action::ZoomIn)
    );
    assert_eq!(
        lookup(&character("+"), Modifiers::COMMAND | Modifiers::SHIFT),
        Some(Action::ZoomIn)
    );
    assert_eq!(
        lookup(&character("-"), Modifiers::COMMAND),
        Some(Action::ZoomOut)
    );
}

#[test]
fn modifiers_must_match_exactly() {
    assert_eq!(lookup(&character("o"), Modifiers::empty()), None);
    assert_eq!(
        lookup(&character("o"), Modifiers::COMMAND | Modifiers::ALT),
        None
    );
    assert_eq!(
        lookup(&character("q"), Modifiers::COMMAND | Modifiers::CTRL),
        None
    );
    assert_eq!(
        lookup(&character("o"), Modifiers::COMMAND | Modifiers::SHIFT),
        None
    );
    assert_eq!(lookup(&Key::Named(Named::Escape), Modifiers::COMMAND), None);
}

#[test]
fn named_keys() {
    assert_eq!(
        lookup(&Key::Named(Named::F11), Modifiers::empty()),
        Some(Action::ToggleFullscreen)
    );
    assert_eq!(
        lookup(&Key::Named(Named::Escape), Modifiers::empty()),
        Some(Action::Escape)
    );
    assert_eq!(
        lookup(&Key::Named(Named::ArrowDown), Modifiers::ALT),
        Some(Action::NextPage)
    );
    assert_eq!(
        lookup(&Key::Named(Named::Home), Modifiers::empty()),
        Some(Action::FirstPage)
    );
}

fn keys(text: &str) -> toml::Table {
    toml::from_str(text).unwrap()
}

fn bound(map: &[(Binding, Action)], action: Action) -> Vec<String> {
    map.iter()
        .filter(|(_, candidate)| *candidate == action)
        .map(|(binding, _)| binding.written())
        .collect()
}

#[test]
fn search_results_and_slideshow_respect_explicit_keys() {
    let keys = toml::from_str("slideshow = 'Cmd+Shift+F'").unwrap();
    let (map, problems) = build(&keys);
    assert!(problems.is_empty());
    assert_eq!(bound(&map, Action::Slideshow), ["Ctrl+Shift+F"]);
    assert!(bound(&map, Action::ShowAllResults).is_empty());
    let keys = toml::from_str("show-all-results = 'Cmd+J'\nslideshow = 'Cmd+Shift+Y'").unwrap();
    let (map, problems) = build(&keys);
    assert!(problems.is_empty());
    assert_eq!(bound(&map, Action::ShowAllResults), ["Ctrl+J"]);
    assert_eq!(bound(&map, Action::Slideshow), ["Ctrl+Shift+Y"]);
}

#[test]
fn every_action_has_a_name_but_escape() {
    for (_, _, action) in TABLE {
        assert!(
            *action == Action::Escape || NAMES.iter().any(|(named, _)| named == action),
            "{action:?}"
        );
    }
}

#[test]
fn shortcuts_are_read() {
    let parse = |text| Binding::parse(text).map(|binding| binding.written());
    assert_eq!(parse("Ctrl+Shift+e").as_deref(), Ok("Ctrl+Shift+E"));
    assert_eq!(parse("cmd+alt+g").as_deref(), Ok("Ctrl+Alt+G"));
    assert_eq!(parse("⇧⌘+Z").ok(), None);
    assert_eq!(parse("Shift+⌘+Z").as_deref(), Ok("Ctrl+Shift+Z"));
    assert_eq!(parse("Ctrl++").as_deref(), Ok("Ctrl++"));
    assert_eq!(parse("Alt+Down").as_deref(), Ok("Alt+Down"));
    assert_eq!(parse("f3").as_deref(), Ok("F3"));
    assert_eq!(parse("Page Down").as_deref(), Ok("Page Down"));
    assert!(parse("Hyper+E").is_err());
    assert!(parse("Ctrl+Enterr").is_err());
    assert!(parse("Ctrl+").is_err());
}

#[test]
fn settings_replace_an_actions_shortcuts() {
    let (map, problems) = build(&keys(
        "export = \"Ctrl+E\"\nfind-next = [\"Ctrl+G\", \"F3\"]\ncrop = []",
    ));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(bound(&map, Action::Export), ["Ctrl+E"]);
    assert_eq!(bound(&map, Action::FindNext), ["Ctrl+G", "F3"]);
    assert!(bound(&map, Action::Crop).is_empty());
    assert_eq!(bound(&map, Action::Open), ["Ctrl+O"]);
}

#[test]
fn a_taken_shortcut_leaves_its_old_action() {
    let (map, _) = build(&keys("export = \"Ctrl+I\""));
    assert!(bound(&map, Action::Inspector).is_empty());
    assert_eq!(bound(&map, Action::Export), ["Ctrl+I"]);
}

#[test]
fn mac_shortcuts_override_defaults_and_ignore_unrecognized_tables() {
    let table =
        keys("export = \"Ctrl+E\"\n[macos]\nexport = \"Ctrl+Shift+E\"\n[future]\nprint = \"F4\"");
    let (map, problems) = build(&table);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(bound(&map, Action::Export), ["Ctrl+Shift+E"]);
    assert_eq!(bound(&map, Action::Print), ["Ctrl+P"]);
}

#[test]
fn problems_are_reported_and_the_rest_applies() {
    let (map, problems) = build(&keys(
        "teleport = \"Ctrl+T\"\nexport = \"Hyper+E\"\nprint = 4\ncrop = \"Ctrl+J\"\nmacos = 1",
    ));
    assert_eq!(problems.len(), 4, "{problems:?}");
    assert_eq!(bound(&map, Action::Crop), ["Ctrl+J"]);
    assert_eq!(bound(&map, Action::Export), ["Ctrl+Shift+S"]);
    assert_eq!(bound(&map, Action::Print), ["Ctrl+P"]);
}

#[test]
fn redo_supports_both_shift_z_and_y() {
    let cmd = Modifiers::LOGO;
    assert_eq!(
        lookup(&Key::Character("z".into()), cmd | Modifiers::SHIFT),
        Some(Action::Redo)
    );
    assert_eq!(lookup(&Key::Character("y".into()), cmd), Some(Action::Redo));
}

#[test]
fn the_list_calls_the_markup_tools_and_crop_what_their_buttons_do() {
    for (tool, name) in [
        (ToolKey::Pen, crate::fl!("reading-pen")),
        (ToolKey::Text, crate::fl!("reading-text")),
        (ToolKey::Note, crate::fl!("markup-tool-note")),
        (ToolKey::Signature, crate::fl!("markup-tool-sign")),
        (ToolKey::Redact, crate::fl!("markup-tool-redact")),
        (ToolKey::Area, crate::fl!("markup-tool-area")),
    ] {
        assert_eq!(title(Action::Tool(tool)), name);
    }
    for name in [crate::fl!("menu-crop"), crate::fl!("reading-crop")] {
        assert_eq!(title(Action::Crop), name);
    }
}
