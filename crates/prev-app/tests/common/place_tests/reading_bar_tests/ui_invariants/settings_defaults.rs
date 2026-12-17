//! Settings → Reading's Default Paper, its PDF Page Layout behind
//! More…, and Settings → Storage's Show in Finder.

use super::*;

fn settings_labels(app: &mut App) -> Vec<String> {
    laid_out_labels(app).into_iter().map(|(text, _)| text).collect()
}

#[test]
fn reading_shows_default_paper_and_tucks_the_pdf_layout_behind_more() {
    let mut app = open_settings_tab(start_app(960., false), settings_view::SettingsTab::Reading);
    let shown = settings_labels(&mut app);
    for label in ["Default Paper", "Original", "Night", "Hearth", "More…"] {
        assert!(shown.iter().any(|t| t == label), "{label} missing: {shown:?}");
    }
    assert!(!shown.iter().any(|t| t == "PDF Page Layout"));
    app.send(Message::MoreReadingOptions(true));
    app.settle(vec![]);
    let shown = settings_labels(&mut app);
    for label in ["PDF Page Layout", "One Page", "Two Pages", "Fewer Options"] {
        assert!(shown.iter().any(|t| t == label), "{label} missing: {shown:?}");
    }
    let mut storage = open_settings_tab(start_app(960., false), settings_view::SettingsTab::Storage);
    assert!(settings_labels(&mut storage).iter().any(|t| t == "Show in Finder"));
}

/// Pictures of the changed tabs, light and dark. Run by hand with
/// `PREV_WISH_SHOTS_OUT` set.
#[test]
#[ignore = "writes pictures when PREV_WISH_SHOTS_OUT is set"]
fn new_settings_pictures() {
    let out = PathBuf::from(std::env::var_os("PREV_WISH_SHOTS_OUT").expect("PREV_WISH_SHOTS_OUT"));
    std::fs::create_dir_all(&out).unwrap();
    ui::motion::set_reduced(true);
    load_ui_fonts();
    for dark in [false, true] {
        let shade = if dark { "dark" } else { "light" };
        let theme = cove_theme(dark);
        let mut reading = open_settings_tab(start_app(960., false), settings_view::SettingsTab::Reading);
        reading.prev.theme = theme.clone();
        reading.settle(vec![]);
        render_with_theme(&mut reading, theme.clone(), &out, &format!("312-settings-reading-{shade}.png"));
        reading.send(Message::MoreReadingOptions(true));
        reading.settle(vec![]);
        wheel_at(&mut reading, iced::Point::new(480., 450.), -2000.);
        render_with_theme(&mut reading, theme.clone(), &out, &format!("312-settings-reading-more-{shade}.png"));

        let mut storage = open_settings_tab(start_app(960., false), settings_view::SettingsTab::Storage);
        storage.prev.theme = theme.clone();
        storage.prev.reset_storage_drafts();
        storage.settle(vec![]);
        render_with_theme(&mut storage, theme, &out, &format!("312-settings-storage-{shade}.png"));
    }
}
