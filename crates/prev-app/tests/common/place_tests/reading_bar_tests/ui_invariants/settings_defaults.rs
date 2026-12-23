//! Settings → Reading's Default Paper, its PDF Page Layout behind
//! More…, and Settings → Storage's Show in File Explorer.

use super::*;

fn settings_labels(app: &mut App) -> Vec<String> {
    laid_out_labels(app)
        .into_iter()
        .map(|(text, _)| text)
        .collect()
}

#[test]
fn reading_shows_default_paper_and_tucks_the_pdf_layout_behind_more() {
    let mut app = open_settings_tab(start_app(960., false), settings_view::SettingsTab::Reading);
    let shown = settings_labels(&mut app);
    for label in ["Default Paper", "Original", "Night", "Hearth", "More…"] {
        assert!(
            shown.iter().any(|t| t == label),
            "{label} missing: {shown:?}"
        );
    }
    assert!(!shown.iter().any(|t| t == "PDF Page Layout"));
    app.send(Message::MoreReadingOptions(true));
    app.settle(vec![]);
    let shown = settings_labels(&mut app);
    for label in ["PDF Page Layout", "One Page", "Two Pages", "Fewer Options"] {
        assert!(
            shown.iter().any(|t| t == label),
            "{label} missing: {shown:?}"
        );
    }
    let mut storage =
        open_settings_tab(start_app(960., false), settings_view::SettingsTab::Storage);
    assert!(
        settings_labels(&mut storage)
            .iter()
            .any(|t| *t == "Show in File Explorer")
    );
}

/// What's New beside Updates lists what changed, from the words
/// kept with the program, and Back or reopening Settings returns to General.
#[test]
fn whats_new_opens_beside_updates_and_goes_back() {
    let mut app = open_settings_tab(start_app(960., false), settings_view::SettingsTab::General);
    let click = |app: &mut App, name: &str| {
        let at = label_bounds(app, name).unwrap_or_else(|| panic!("no {name}"));
        let sent = app.mouse_click(at.center());
        app.deliver(sent);
        app.settle(vec![]);
    };
    let (_, content, _) = app.scroller();
    let updates = label_bounds(&mut app, "Updates").unwrap();
    let button = label_bounds(&mut app, "What’s New").unwrap();
    assert!(
        // A build that updates itself has a switch and a line between them.
        button.y > updates.y
            && button.y
                < updates.y
                    + if cfg!(feature = "public-updates") {
                        120.
                    } else {
                        60.
                    }
            && content.contains(button.center()),
        "{button:?} is beside Updates {updates:?}"
    );
    app.send(Message::SettingsTab(settings_view::SettingsTab::WhatsNew));
    let words = include_str!("../../../../../../../WHATS_NEW.md");
    let names: Vec<_> = words
        .lines()
        .filter_map(|l| l.strip_prefix("- **")?.split_once(".**"))
        .collect();
    assert!(names.len() > 3);
    let shown = laid_out_labels(&mut app);
    for (name, rest) in &names {
        for part in [*name, rest.trim()] {
            assert!(shown.iter().any(|(t, _)| t == part), "missing: {part}");
        }
    }
    assert!(
        !shown
            .iter()
            .any(|(t, _)| t.contains("**") || t.contains('#'))
    );
    click(&mut app, "Back");
    assert!(label_bounds(&mut app, "Updates").is_some());

    app.send(Message::SettingsTab(settings_view::SettingsTab::WhatsNew));
    let id = app.id;
    app.send(Message::CloseSettings(id));
    assert_eq!(app.prev.settings_tab, settings_view::SettingsTab::General);
}
