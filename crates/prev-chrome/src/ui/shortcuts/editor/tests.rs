use super::*;
use prev_store::settings::Settings;

const PEN: Action = Action::Tool(ToolKey::Pen);
const ERASER: Action = Action::Tool(ToolKey::Eraser);

fn assign(keys: &toml::Table, action: Action, key: &str) -> Proposal {
    propose(keys, action, Change::Set(Binding::parse(key).unwrap())).unwrap()
}

fn resolve(keys: &toml::Table, key: &str) -> Option<Action> {
    let binding = Binding::parse(key).unwrap();
    let (map, problems) = build(keys);
    assert!(problems.is_empty(), "{problems:?}");
    map.into_iter()
        .find_map(|(b, a)| (b == binding).then_some(a))
}

#[test]
fn shortcut_catalog_is_unique_and_defaults_are_unchanged() {
    for (i, (a, n)) in NAMES.iter().enumerate() {
        assert!(!NAMES[..i].iter().any(|(k, s)| k == a || s == n), "{a:?}");
        assert_eq!(CATALOG[i].0, *a);
    }
    for (i, (key, a)) in defaults().iter().enumerate() {
        assert!(
            defaults()[..i]
                .iter()
                .all(|(k, b)| k != key || shares(*a, *b)),
            "{a:?}"
        );
        assert_eq!(Binding::parse(&key.label()).unwrap(), *key);
    }
    assert_eq!(resolve(&toml::Table::new(), "P"), Some(PEN));
    assert_eq!(resolve(&toml::Table::new(), "Shift+P"), None);
    assert!(CATALOG.iter().all(|(_, _, title)| *title != "Unlock All"));
}

#[test]
fn shortcuts_save_reload_clear_reset_restore_and_preserve_other_systems() {
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join("settings.toml");
    let mut s = Settings::default();
    s.keys = toml::from_str("[future]\npen = 'F5'\n[macos]\npen = 'F6'").unwrap();
    s.keys = assign(&s.keys, PEN, "J").keys;
    s.keys = assign(&s.keys, ERASER, "Cmd+Shift+E").keys;
    s.keys = assign(&s.keys, Action::ToggleSplitView, "Cmd+Alt+B").keys;
    s.save_to(&file).unwrap();
    let mut keys = Settings::load_from(&file).unwrap().keys;
    assert_eq!(resolve(&keys, "J"), Some(PEN));
    assert_eq!(resolve(&keys, "Ctrl+Shift+E"), Some(ERASER));
    assert_eq!(resolve(&keys, "Ctrl+Alt+B"), Some(Action::ToggleSplitView));
    assert_eq!(resolve(&keys, "P"), None);
    keys = propose(&keys, PEN, Change::Reset).unwrap().keys;
    assert!(!customized(&keys, PEN));
    assert_eq!(resolve(&keys, "P"), Some(PEN));
    assert_eq!(resolve(&keys, "Ctrl+Shift+E"), Some(ERASER));
    keys = propose(&keys, ERASER, Change::Clear).unwrap().keys;
    assert_eq!(resolve(&keys, "Ctrl+Shift+E"), None);
    assert_eq!(resolve(&keys, "E"), None);
    let restored = restore(&keys);
    assert_eq!(restored["future"]["pen"].as_str(), Some("F5"));
    assert_eq!(build(&restored).0, defaults());
}

#[test]
fn shortcuts_replacement_is_explicit_for_both_recording_and_reset() {
    let keys = toml::Table::new();
    let proposed = assign(&keys, PEN, "E");
    assert_eq!(proposed.conflicts, [(Binding::parse("E").unwrap(), ERASER)]);
    assert_eq!(resolve(&keys, "E"), Some(ERASER));
    assert_eq!(resolve(&proposed.keys, "E"), Some(PEN));
    assert!(customized(&proposed.keys, ERASER));
    let reset = propose(&proposed.keys, ERASER, Change::Reset).unwrap();
    assert_eq!(reset.conflicts[0].1, PEN);
    assert_eq!(resolve(&reset.keys, "E"), Some(ERASER));
    assert_eq!(resolve(&reset.keys, "P"), None);
    let tabs = assign(&keys, PEN, "Cmd+Shift+]");
    assert_eq!(tabs.conflicts[0].1, Action::NextTab);
    assert_eq!(
        build(&tabs.keys)
            .0
            .iter()
            .filter(|(_, a)| *a == Action::NextTab)
            .count(),
        1
    );
}

#[test]
fn shortcuts_suggestions_rank_the_same_letter_and_preserve_aliases() {
    let keys = toml::Table::new();
    let mut draft = assign(&keys, PEN, "E");
    let choices = draft.suggestions();
    assert_eq!(choices.len(), 3);
    assert_eq!(choices[0], Binding::parse("Shift+E").unwrap());
    assert_eq!(choices[1], Binding::parse("Alt+E").unwrap());
    for key in ["Cmd+Q", "Cmd+H", "Cmd+Shift+]", "E", "L"] {
        assert!(
            draft
                .resolve_next(Some(Binding::parse(key).unwrap()))
                .is_err()
        );
    }
    draft.resolve_next(Some(choices[0].clone())).unwrap();
    validate(&draft.keys).unwrap();
    assert_eq!(resolve(&draft.keys, "Shift+E"), Some(ERASER));
    let mut aliases = assign(&keys, PEN, "Cmd+Shift+]");
    let other = build(&aliases.keys)
        .0
        .into_iter()
        .find(|(_, a)| *a == Action::NextTab)
        .unwrap()
        .0;
    aliases
        .resolve_next(Some(Binding::parse("Shift+J").unwrap()))
        .unwrap();
    assert_eq!(
        resolve(&aliases.keys, &other.label()),
        Some(Action::NextTab)
    );
    validate(&aliases.keys).unwrap();
}

#[test]
fn shortcuts_pending_choices_exclude_other_assignments_and_protected_keys() {
    let mut keys = toml::Table::new();
    write(
        &mut keys,
        Action::LaserPointer,
        &[
            Binding::parse("Shift+E").unwrap(),
            Binding::parse("Alt+E").unwrap(),
        ],
    );
    let mut draft = assign(&keys, PEN, "E");
    assert!(
        draft
            .suggestions()
            .iter()
            .all(|b| b.reserved().is_none() && resolve(&draft.keys, &b.written()).is_none())
    );
    draft.resolve_next(None).unwrap();
    assert_eq!(resolve(&draft.keys, "E"), Some(PEN));
    assert!(!build(&draft.keys).0.iter().any(|(_, a)| *a == ERASER));
    write(&mut keys, PEN, &[Binding::parse("Shift+E").unwrap()]);
    assert!(validate(&keys).is_err());
}

#[test]
fn shortcuts_protect_system_keys_and_accept_modifiers() {
    for c in ["c", "x", "v", "z", "w", "q", "a", "s", ","] {
        assert!(
            Binding::record(&Key::Character(c.into()), Modifiers::COMMAND).is_err(),
            "{c}"
        );
    }
    let key = Binding::record(
        &Key::Character("j".into()),
        Modifiers::CTRL | Modifiers::ALT | Modifiers::SHIFT | Modifiers::COMMAND,
    )
    .unwrap();
    assert_eq!(key.label(), "⌃⌥⇧⌘J");
    assert_eq!(Binding::parse(&key.label()).unwrap(), key);
}

#[test]
fn a_displaced_italic_shortcut_can_share_with_inspector() {
    let italic = Action::Format(Format::Italic);
    let keys = assign(&toml::Table::new(), italic, "J").keys;
    let mut draft = assign(&keys, PEN, "J");
    assert_eq!(draft.conflicts[0].1, italic);
    let shared = Binding::parse("Cmd+I").unwrap();
    draft.resolve_next(Some(shared.clone())).unwrap();
    validate(&draft.keys).unwrap();
    let map = build(&draft.keys).0;
    for action in [italic, Action::Inspector] {
        assert!(map.contains(&(shared.clone(), action)));
    }
}
