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

pub(super) fn check_full_screen(view: &Submenu, documents: [MenuState; 3]) {
    let names = || {
        view.items()
            .iter()
            .filter_map(|entry| match entry {
                MenuItemKind::Predefined(item) => Some(item.text()),
                _ => None,
            })
            .filter(|name| name.contains("Full Screen"))
            .collect::<Vec<_>>()
    };
    let shortcut = equivalent(view, "Enter Full Screen");
    for state in documents {
        for (settings_open, dialog_open) in [(false, false), (true, false), (false, true)] {
            for (fullscreen, name) in [(true, "Exit Full Screen"), (false, "Enter Full Screen")] {
                sync_menu_state(MenuState {
                    fullscreen,
                    settings_open,
                    dialog_open,
                    ..state
                });
                assert_eq!(names(), [name]);
                assert_eq!(equivalent(view, name), shortcut);
            }
        }
    }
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

fn inspector_key(view: &Submenu, app: &prev_test_kit::AppHarness) -> String {
    sync_menu_state(app.prev.menu_state());
    let name = prev::fl!("menu-inspector");
    assert!(has_item(view, &name, Some(true)));
    equivalent(view, &name).0.to_lowercase()
}

pub(super) fn check_text_boxes(view: &Submenu) {
    use prev::image::window::Message as Image;
    use prev::pdf::viewer::editing::EditMessage;
    use prev::pdf::window::Message as Pdf;
    use prev_test_kit::reading::finish;

    let start = || {
        Pdf::Edit(EditMessage::CreateContextText {
            page: 0,
            point: prev_pdf::geometry::Point::new(60., 60.),
            note: false,
        })
    };
    let commit = || Pdf::Edit(EditMessage::CommitText);
    let mut pdf = prev_test_kit::reading::fixture(1040.);
    let mut photo = prev_test_kit::formats::photo_fixture(false);
    photo.send_image(Image::ToggleMarkup);
    finish(&mut photo);
    for (message, key) in [(start(), ""), (commit(), "i")] {
        pdf.send_pdf(message);
        finish(&mut pdf);
        assert_eq!(inspector_key(view, &pdf), key, "PDF");
    }
    for (message, key) in [(start(), ""), (commit(), "i")] {
        photo.send_image(Image::Markup(1, message));
        finish(&mut photo);
        assert_eq!(inspector_key(view, &photo), key, "Photo");
    }
}
