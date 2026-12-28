use super::*;

#[test]
fn recent_previews_import_and_symlink_safety() {
    for (legacy, expected) in [("on\n", true), ("off\n", false), ("invalid", false)] {
        for fresh in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let (path, switch) = (
                dir.path().join("prev.toml"),
                dir.path().join("recent-previews"),
            );
            std::fs::write(&switch, legacy).unwrap();
            if !fresh {
                std::fs::write(&path, "language = 'fr'").unwrap();
            }
            let mut settings = Settings::load_or_create(&path, None).unwrap();
            assert_eq!(settings.show_recent_previews, expected);
            assert!(
                std::fs::read_to_string(&path)
                    .unwrap()
                    .contains("show-recent-previews")
            );
            settings.show_recent_previews = !expected;
            settings.save_to(&path).unwrap();
            assert_eq!(
                Settings::load_or_create(&path, None)
                    .unwrap()
                    .show_recent_previews,
                !expected
            );
            assert_eq!(std::fs::read_to_string(&switch).unwrap(), legacy);
        }
    }
    {
        let dir = tempfile::tempdir().unwrap();
        let (actual, switch) = (dir.path().join("other"), dir.path().join("recent-previews"));
        std::fs::write(&actual, b"on\n").unwrap();
        std::os::unix::fs::symlink(&actual, &switch).unwrap();
        let s = Settings::load_or_create(&dir.path().join("prev.toml"), None).unwrap();
        assert!(
            !s.show_recent_previews
                && switch.is_symlink()
                && std::fs::read(&actual).unwrap() == b"on\n"
        );

        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("recent-previews"),
            format!("on{}", " ".repeat(32)),
        )
        .unwrap();
        assert!(
            !Settings::load_or_create(&dir.path().join("prev.toml"), None)
                .unwrap()
                .show_recent_previews
        );
    }
}

#[test]
fn asking_before_the_trash_is_on_by_default_and_turning_it_off_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    // A settings file from before the setting existed keeps asking.
    std::fs::write(&path, "appearance = \"dark\"\n").unwrap();
    assert!(Settings::load_from(&path).unwrap().ask_before_trash);
    assert!(Settings::default().ask_before_trash);
    let settings = Settings {
        ask_before_trash: false,
        ..Settings::default()
    };
    settings.save_to(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("ask-before-trash = false"), "{text}");
    assert!(!Settings::load_from(&path).unwrap().ask_before_trash);
}

#[test]
fn defaults_migrations_and_upgrades() {
    // 1. Missing file gives defaults; start-view falls back to Grid and persists List.
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        Settings::load_from(&dir.path().join("settings.toml")).unwrap(),
        Settings::default()
    );
    let old = Settings {
        animations: false,
        ..Settings::default()
    };
    assert_eq!(toml::from_str::<Settings>("").unwrap(), old);
    assert_eq!(toml::from_str::<Settings>("unknown = true").unwrap(), old);
    assert_eq!(old.start_view, StartView::Grid);
    for bad in ["\"gallery\"", "3", "{ mode = \"list\" }"] {
        assert_eq!(
            Settings::parse(&format!("start-view = {bad}"))
                .unwrap()
                .start_view,
            StartView::Grid
        );
    }
    let list_toml = toml::to_string(&Settings {
        start_view: StartView::List,
        ..Settings::default()
    })
    .unwrap();
    assert!(
        list_toml.contains("start-view = \"list\"")
            && toml::from_str::<Settings>(&list_toml).unwrap().start_view == StartView::List
    );

    // 2. Assistant mode, PDF margins, and legacy models.
    let path = dir.path().join("assistant.toml");
    std::fs::write(
        &path,
        "reading-assistant-app = \"/Applications/Helper.app\"\nassistant-model = \"saved-model\"\n",
    )
    .unwrap();
    let mut s = Settings::load_from(&path).unwrap();
    assert_eq!(s.assistant_mode, AssistantMode::ExternalApp);
    for (mode, val) in [
        (AssistantMode::SidePanel, "side-panel"),
        (AssistantMode::ExternalApp, "external-app"),
    ] {
        s.assistant_mode = mode;
        s.save_to(&path).unwrap();
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains(&format!("assistant-mode = {val:?}"))
        );
        let read = Settings::load_from(&path).unwrap();
        assert_eq!(
            (
                read.assistant_mode,
                read.reading_assistant_app.as_deref(),
                read.assistant_model.as_deref()
            ),
            (
                mode,
                Some(Path::new("/Applications/Helper.app")),
                Some("saved-model")
            )
        );
    }

    let path = dir.path().join("margins.toml");
    std::fs::write(&path, "open-in-tabs = false\n").unwrap();
    let s = Settings::load_from(&path).unwrap();
    assert_eq!(s.width_margins, WidthMargins::Medium);
    for (name, choice) in [
        ("edge", WidthMargins::Edge),
        ("small", WidthMargins::Small),
        ("wide", WidthMargins::Wide),
        ("extra-wide", WidthMargins::ExtraWide),
    ] {
        std::fs::write(&path, format!("width-margins = \"{name}\"\n")).unwrap();
        assert_eq!(Settings::load_from(&path).unwrap().width_margins, choice);
    }
    std::fs::write(&path, "open-in-tabs = false\n").unwrap();
    let mut s = Settings::load_from(&path).unwrap();
    for choice in [
        WidthMargins::Edge,
        WidthMargins::Medium,
        WidthMargins::Wide,
        WidthMargins::ExtraWide,
        WidthMargins::Small,
    ] {
        s.width_margins = choice;
        s.save_to(&path).unwrap();
        let read = Settings::load_from(&path).unwrap();
        assert!(read.width_margins == choice && !read.open_in_tabs);
    }

    let path = dir.path().join("legacy-models.toml");
    std::fs::write(&path, "assistant-model = \"ollama-a\"\n\n[[assistant-models]]\nid = \"ollama-a\"\nprovider = \"ollama\"\nmodel = \"a\"\n").unwrap();
    let mut loaded = Settings::load_or_create(&path, None).unwrap();
    assert!(
        loaded.assistant_models.len() == 1
            && std::fs::read_to_string(&path)
                .unwrap()
                .contains("[[assistant-models]]")
    );
    loaded.assistant_models.clear();
    loaded.save_to(&path).unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(
        !saved.contains("assistant-models") && saved.contains("assistant-model = \"ollama-a\"")
    );

    // 3. Fresh download enables animations; existing/upgraded files keep their choice.
    let fresh_dir = tempfile::tempdir().unwrap();
    let (path, no_legacy) = (
        fresh_dir.path().join("prev.toml"),
        fresh_dir.path().join("prev").join("settings.toml"),
    );
    let mut s = Settings::load_or_create(&path, Some(&no_legacy)).unwrap();
    assert!(
        s.animations
            && std::fs::read_to_string(&path)
                .unwrap()
                .contains("animations = true")
    );
    assert!(
        Settings::load_or_create(&path, Some(&no_legacy))
            .unwrap()
            .animations
    );
    s.animations = false;
    s.save_to(&path).unwrap();
    for _ in 0..2 {
        assert!(
            !Settings::load_or_create(&path, Some(&no_legacy))
                .unwrap()
                .animations
        );
    }
    for (text, expected) in [
        ("", false),
        ("appearance = \"dark\"\n", false),
        ("appearance = \"dark\"\nanimations = false\n", false),
        ("animations = true\n", true),
    ] {
        for legacy in [false, true] {
            let d = tempfile::tempdir().unwrap();
            let (p, old) = (d.path().join("prev.toml"), d.path().join("settings.toml"));
            std::fs::write(if legacy { &old } else { &p }, text).unwrap();
            for _ in 0..3 {
                assert_eq!(
                    Settings::load_or_create(&p, Some(&old)).unwrap().animations,
                    expected
                );
            }
            assert!(
                std::fs::read_to_string(&p)
                    .unwrap()
                    .contains(&format!("animations = {expected}"))
            );
        }
    }

    // 4. Legacy takeover lists all storage paths and yields once new file exists.
    let d = tempfile::tempdir().unwrap();
    let (legacy, path) = (
        d.path().join("prev").join("settings.toml"),
        d.path().join("prev.toml"),
    );
    std::fs::create_dir_all(legacy.parent().unwrap()).unwrap();
    std::fs::write(&legacy, "appearance = \"dark\"\n").unwrap();
    assert_eq!(
        Settings::load_or_create(&path, Some(&legacy))
            .unwrap()
            .appearance,
        Appearance::Dark
    );
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        ["appearance", "signatures", "versions", "bookmarks"]
            .iter()
            .all(|k| text.contains(k))
    );
    std::fs::write(&path, "appearance = \"dark\"\n").unwrap();
    Settings::load_or_create(&path, None).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("appearance = \"dark\"") && text.contains("versions"));
    std::fs::write(&legacy, "appearance = \"light\"\n").unwrap();
    assert_eq!(
        Settings::load_or_create(&path, Some(&legacy))
            .unwrap()
            .appearance,
        Appearance::Dark
    );
}

#[test]
fn settings_round_trips_paths_languages_and_errors() {
    let dir = tempfile::tempdir().unwrap();

    // 1. Full round-trip, keys table, tilde path, accent color, partial/legacy keys, invalid parse.
    let path = dir.path().join("nested").join("settings.toml");
    let settings = Settings {
        appearance: Appearance::Dark,
        system_accent: false,
        colors: Some(ColorChoice::Cove),
        auto_hide_toolbar: true,
        signatures: PathBuf::from("/srv/signatures"),
        allowed_agents: vec!["sample-tool".into()],
        assistant_model: Some("ollama-test-model".into()),
        ..Settings::default()
    };
    settings.save_to(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    for want in [
        "appearance = \"dark\"",
        "auto-hide-toolbar = true",
        "corner-radius = 20",
        "animations = true",
        "outside-control = true",
        "[ask-before]",
        "marking-up = false",
        "allowed-agents = [\"sample-tool\"]",
        "signatures = \"/srv/signatures\"",
        "versions = ",
        "bookmarks = ",
    ] {
        assert!(text.contains(want), "missing {want} in {text}");
    }
    assert!(!text.contains("system-accent =") && !text.contains("[[assistant-models]]"));
    assert_eq!(Settings::load_from(&path).unwrap(), settings);

    assert!(!text.contains("overlay-transparency"));
    let legacy = format!("overlay-transparency = 44.0\n{text}");
    std::fs::write(&path, &legacy).unwrap();
    assert_eq!(Settings::load_or_create(&path, None).unwrap(), settings);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), legacy);

    let keys_path = dir.path().join("keys.toml");
    std::fs::write(&keys_path, "animations = false\n\n[keys]\nexport = \"Ctrl+E\"\nfind-next = [\"Ctrl+G\", \"F3\"]\n\n[keys.macos]\nexport = \"Cmd+Shift+E\"\n").unwrap();
    let s = Settings::load_or_create(&keys_path, None).unwrap();
    assert!(s.keys["export"].as_str() == Some("Ctrl+E") && !s.animations);
    s.save_to(&keys_path).unwrap();
    let again = Settings::load_from(&keys_path).unwrap();
    assert!(again.keys == s.keys && again.keys["macos"]["export"].as_str() == Some("Cmd+Shift+E"));

    let home = crate::paths::home().unwrap();
    let tilde_path = dir.path().join("tilde.toml");
    let versions = home.join("Archive").join("versions");
    Settings {
        versions: versions.clone(),
        ..Settings::default()
    }
    .save_to(&tilde_path)
    .unwrap();
    let table: toml::Table =
        toml::from_str(&std::fs::read_to_string(&tilde_path).unwrap()).unwrap();
    assert_eq!(
        table["versions"].as_str(),
        Path::new("~").join("Archive").join("versions").to_str()
    );
    assert_eq!(Settings::load_from(&tilde_path).unwrap().versions, versions);

    let accent_path = dir.path().join("accent.toml");
    Settings::default().save_to(&accent_path).unwrap();
    assert!(
        !std::fs::read_to_string(&accent_path)
            .unwrap()
            .contains("accent-color")
    );
    let accented = Settings {
        accent_color: Some("#E53935".into()),
        ..Settings::default()
    };
    accented.save_to(&accent_path).unwrap();
    assert!(
        std::fs::read_to_string(&accent_path)
            .unwrap()
            .contains("accent-color = \"#E53935\"")
    );
    assert_eq!(Settings::load_from(&accent_path).unwrap(), accented);

    let misc = dir.path().join("misc.toml");
    std::fs::write(&misc, "appearance = \"light\"\nfuture-option = 3\n").unwrap();
    let partial = Settings::load_from(&misc).unwrap();
    assert!(
        partial.appearance == Appearance::Light
            && partial.system_accent
            && !partial.auto_hide_toolbar
    );
    std::fs::write(&misc, "system-accent = false\n").unwrap();
    assert!(!Settings::load_from(&misc).unwrap().system_accent);
    std::fs::write(&misc, "appearance = \n").unwrap();
    assert!(matches!(
        Settings::load_from(&misc),
        Err(LoadError::Parse(_))
    ));

    // 2. Display & input language follow system unless explicitly chosen.
    let mut lang = Settings::default();
    assert!(
        lang.language == SYSTEM_LANGUAGE
            && lang.chosen_language().is_none()
            && lang.chosen_input_language().is_none()
    );
    lang.language = "he".into();
    lang.input_language = "ar".into();
    assert_eq!(
        (lang.chosen_language(), lang.chosen_input_language()),
        (Some("he"), Some("ar"))
    );
    lang.language.clear();
    assert_eq!(lang.chosen_language(), None);
    let default_toml = toml::to_string(&Settings::default()).unwrap();
    assert!(
        default_toml.contains("language = \"system\"")
            && default_toml.contains("input-language = \"system\"")
    );
}

/// A later Cove may add a choice this one does not know, and a person can
/// mistype one. That setting alone goes back to its default, and changing
/// another afterwards keeps the rest, shortcuts included.
#[test]
fn one_unknown_word_resets_only_its_own_setting() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("prev.toml");
    let unread = toml::Table::try_from(Settings::parse("").unwrap()).unwrap();
    for bad in [
        "appearance = \"later\"",
        "cove-tone = \"later\"",
        "colors = \"later\"",
        "colors = 42",
        "assistant-mode = \"later\"",
        "scroll-speed = \"later\"",
        "linked-scroll-mode = \"later\"",
        "laser-trail-duration = \"later\"",
        "laser-size = \"later\"",
        "split-orientation = \"later\"",
        "edge-split-delay = \"later\"",
        "width-margins = \"later\"",
        "start-view = \"later\"",
        "corner-radius = \"later\"",
        "ask-before-trash = \"later\"",
        "laser-color = [300, 0, 0]",
        "signatures = 5",
        // One setting under its old name and its new one.
        "start_view = \"list\"\nstart-view = \"list\"",
    ] {
        let good = "language = \"fr\"\nopen-in-tabs = false\n";
        let keys = "[keys]\nexport = \"Ctrl+E\"\n";
        std::fs::write(&path, format!("{good}{bad}\n{keys}")).unwrap();
        let before = Settings::load_or_create(&path, None).unwrap();
        let mut after = before.clone();
        after.selection_pill = !before.selection_pill;
        Settings::save_changes(&path, &before, &after).unwrap();
        let read = Settings::load_from(&path).unwrap();
        assert_eq!(read, after, "{bad}");
        assert_eq!(read.keys["export"].as_str(), Some("Ctrl+E"), "{bad}");
        assert!(read.language == "fr" && !read.open_in_tabs, "{bad}");
        let name = bad.split(' ').next().unwrap();
        if name != "start_view" {
            let read = toml::Table::try_from(&read).unwrap();
            assert_eq!(read.get(name), unread.get(name), "{bad}");
        }
    }
}

/// Where Start opens several picked files survives a reload; an
/// older file without it, or with a way this build does not know, keeps
/// today's tabs.
#[test]
fn open_several_survives_a_reload_and_older_files_open_in_tabs() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("prev.toml");
    std::fs::write(&path, "open-in-tabs = false\n").unwrap();
    let mut s = Settings::load_from(&path).unwrap();
    assert_eq!(s.open_several, OpenSeveral::Tabs);
    for (choice, word) in [
        (OpenSeveral::SplitView, Some("split-view")),
        (OpenSeveral::SeparateWindows, Some("separate-windows")),
        (OpenSeveral::Tabs, None),
    ] {
        s.open_several = choice;
        s.save_to(&path).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        match word {
            Some(word) => assert!(saved.contains(&format!("open-several = \"{word}\""))),
            None => assert!(
                !saved.contains("open-several"),
                "the default stays unwritten"
            ),
        }
        let read = Settings::load_from(&path).unwrap();
        assert!(read.open_several == choice && !read.open_in_tabs);
    }
    for unknown in ["\"in-a-grid\"", "3"] {
        std::fs::write(
            &path,
            format!("open-several = {unknown}\nopen-in-tabs = false\n"),
        )
        .unwrap();
        let read = Settings::load_from(&path).unwrap();
        assert!(read.open_several == OpenSeveral::Tabs && !read.open_in_tabs);
    }
}

/// Default Paper and PDF Page Layout survive a reload. An older
/// file without them, or with a value this build does not know, keeps
/// today's Original paper and One Page.
#[test]
fn default_paper_and_pdf_layout_survive_a_reload_and_older_files_keep_today() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("prev.toml");
    std::fs::write(&path, "open-in-tabs = false\n").unwrap();
    let mut s = Settings::load_from(&path).unwrap();
    assert_eq!(
        (s.default_paper, s.pdf_layout),
        (DefaultPaper::Original, PdfLayout::OnePage)
    );
    for (paper, layout, words) in [
        (
            DefaultPaper::Night,
            PdfLayout::TwoPages,
            Some(("night", "two-pages")),
        ),
        (
            DefaultPaper::Hearth,
            PdfLayout::TwoPages,
            Some(("hearth", "two-pages")),
        ),
        (DefaultPaper::Original, PdfLayout::OnePage, None),
    ] {
        s.default_paper = paper;
        s.pdf_layout = layout;
        s.save_to(&path).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        match words {
            Some((paper, layout)) => assert!(
                saved.contains(&format!("default-paper = \"{paper}\""))
                    && saved.contains(&format!("pdf-layout = \"{layout}\""))
            ),
            None => assert!(
                !saved.contains("default-paper") && !saved.contains("pdf-layout"),
                "the defaults stay unwritten"
            ),
        }
        let read = Settings::load_from(&path).unwrap();
        assert!(read.default_paper == paper && read.pdf_layout == layout && !read.open_in_tabs);
    }
    for unknown in ["\"sepia\"", "3"] {
        std::fs::write(
            &path,
            format!("default-paper = {unknown}\npdf-layout = {unknown}\nopen-in-tabs = false\n"),
        )
        .unwrap();
        let read = Settings::load_from(&path).unwrap();
        assert_eq!(
            (read.default_paper, read.pdf_layout),
            (DefaultPaper::Original, PdfLayout::OnePage)
        );
        assert!(!read.open_in_tabs);
    }
}

#[test]
fn settings_that_were_read_stay_when_the_file_cannot_be_completed() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let mode = |mode| {
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(mode)).unwrap();
    };
    let (path, legacy) = (dir.path().join("prev.toml"), dir.path().join("old.toml"));
    let chosen = dir.path().join("my versions");
    let text = format!("open-in-tabs = false\nversions = {chosen:?}\n");
    std::fs::write(&legacy, &text).unwrap();
    for file in [&path, &legacy] {
        std::fs::write(file, &text).unwrap();
        if file == &legacy {
            std::fs::remove_file(&path).unwrap();
        }
        mode(0o555);
        let loaded = Settings::load_or_create(&path, Some(&legacy));
        mode(0o755);
        let loaded = loaded.unwrap();
        assert!(!loaded.open_in_tabs);
        assert_eq!(loaded.locations().versions, chosen);
        assert_eq!(std::fs::read_to_string(file).unwrap(), text);
    }
}
