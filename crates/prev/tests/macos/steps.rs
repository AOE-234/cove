use super::*;

pub(super) const NAMES: [(&str, &str); 20] = [
    ("typing", "Typing"),
    ("form-entry", "Form Entry"),
    ("move", "Move"),
    ("erase", "Erase"),
    ("delete-marks", "Delete Marks"),
    ("rotate-pages", "Rotate Pages"),
    ("move-pages", "Move Pages"),
    ("delete-pages", "Delete Pages"),
    ("insert-pages", "Insert Pages"),
    ("crop-pages", "Crop Pages"),
    ("sharpen-images", "Sharpen Images"),
    ("rotate", "Rotate"),
    ("flip", "Flip"),
    ("crop", "Crop"),
    ("resize", "Resize"),
    ("adjust-color", "Adjust Color"),
    ("sharpen", "Sharpen"),
    ("formatting", "Formatting"),
    ("checkbox", "Checkbox"),
    ("revert", "Revert"),
];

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

pub(super) fn check_formats(view: &Submenu, tools: &Submenu, [pdf, md, photo]: [MenuState; 3]) {
    let names = [
        "Bold",
        "Italic",
        "Heading",
        "List",
        "Code",
        "Quote",
        "Link",
        "Checklist",
        "Divider",
    ];
    let editing = MenuState {
        formatting: true,
        inspector: true,
        ..md
    };
    let reading = MenuState {
        formatting: false,
        ..editing
    };
    let command = |menu: &Submenu, title: &str| {
        let (key, flags) = equivalent(menu, title);
        assert!(key.is_empty() || flags.contains(Flags::Command), "{title}");
        key.to_lowercase()
    };
    for (state, on) in [(reading, false), (editing, true), (reading, false)] {
        sync_menu_state(state);
        let format = group(tools.items(), "Format");
        children(&format, &names);
        for name in names {
            assert!(has_item(&format, name, Some(on)), "{name}");
        }
        assert_eq!(
            ["Bold", "Italic", "Link"].map(|n| command(&format, n)),
            ["b", "i", "k"]
        );
        assert_eq!(
            command(view, &prev::fl!("menu-inspector")),
            if on { "" } else { "i" }
        );
        assert!(has_item(view, &prev::fl!("menu-inspector"), Some(true)));
    }
    sync_menu_state(editing);
    sync_menu_state(MenuState {
        settings_open: true,
        ..editing
    });
    assert!(has_item(view, &prev::fl!("menu-inspector"), Some(false)));
    for state in [pdf, photo] {
        sync_menu_state(editing);
        sync_menu_state(state);
        let titles = tools.items().into_iter().filter_map(|entry| match entry {
            MenuItemKind::Submenu(sub) => Some(sub.text()),
            _ => None,
        });
        assert!(titles.into_iter().all(|title| title != "Format"));
        assert_eq!(command(view, &prev::fl!("menu-inspector")), "i");
    }
}
