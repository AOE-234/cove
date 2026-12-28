//! Settings → Reading's Default Paper, its PDF Page Layout behind
//! More…, and Settings → Storage's Show in Finder.

use super::*;

#[test]
fn reading_shows_default_paper_and_tucks_the_pdf_layout_behind_more() {
    let mut app = open_settings_tab(start_app(960., false), settings_view::SettingsTab::Reading);
    let shown = every_label(&mut app);
    for label in ["Default Paper", "Original", "Night", "Hearth", "More…"] {
        assert!(
            shown.iter().any(|t| t == label),
            "{label} missing: {shown:?}"
        );
    }
    assert!(!shown.iter().any(|t| t == "PDF Page Layout"));
    app.send(Message::MoreReadingOptions(true));
    app.settle(vec![]);
    let shown = every_label(&mut app);
    for label in ["PDF Page Layout", "One Page", "Two Pages", "Fewer Options"] {
        assert!(
            shown.iter().any(|t| t == label),
            "{label} missing: {shown:?}"
        );
    }
    let mut storage =
        open_settings_tab(start_app(960., false), settings_view::SettingsTab::Storage);
    assert!(
        every_label(&mut storage)
            .iter()
            .any(|t| t == "Show in Finder")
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
        button.y > updates.y && button.y < updates.y + 60. && content.contains(button.center()),
        "{button:?} is beside Updates {updates:?}"
    );
    app.send(Message::SettingsTab(settings_view::SettingsTab::WhatsNew));
    let words = include_str!("../../../../../../../WHATS_NEW.md");
    let plain = words.replace('`', "");
    let names: Vec<_> = (plain.lines())
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| {
            let line = line.trim_start_matches("- ");
            let named = line.strip_prefix("**").and_then(|l| l.split_once("**"));
            named.unwrap_or(("", line))
        })
        .collect();
    assert!(names.iter().any(|(name, _)| !name.is_empty()));
    let shown = laid_out_labels(&mut app);
    for (name, rest) in &names {
        for part in [name.trim_end_matches('.'), rest.trim()] {
            let seen = part.is_empty() || shown.iter().any(|(t, _)| t == part);
            assert!(seen, "missing: {part}");
        }
    }
    for heading in words.lines().filter_map(|l| l.strip_prefix("### ")) {
        assert!(
            shown.iter().any(|(t, _)| t == heading),
            "missing: {heading}"
        );
    }
    assert!(
        !shown
            .iter()
            .any(|(t, _)| t.contains("**") || t.contains(['#', '`']))
    );
    click(&mut app, "Back");
    assert!(label_bounds(&mut app, "Updates").is_some());

    app.send(Message::SettingsTab(settings_view::SettingsTab::WhatsNew));
    let id = app.id;
    app.send(Message::CloseSettings(id));
    assert_eq!(app.prev.settings_tab, settings_view::SettingsTab::General);
}
