//! Whatever Cove calls a tab, window or list row must be the file it covers.
use super::*;
use prev_test_kit::save;

/// Tab names, left to right, and the folder position, against the files
/// the window holds.
fn names_agree(app: &mut App, step: &str) {
    draw_only(app, &reading_theme(false));
    let labels = laid_out_labels(app);
    let files: Vec<_> = app
        .window()
        .tabs
        .iter()
        .map(|t| t.content.title())
        .collect();
    let strip = app.window().strip.bounds.get().expect("a tab row");
    let mut tabs: Vec<_> = labels
        .iter()
        .filter(|(text, at)| strip.contains(at.center()) && text.ends_with(".pdf"))
        .collect();
    tabs.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
    let tabs: Vec<_> = tabs.into_iter().map(|(text, _)| text).collect();
    assert_eq!(tabs, files.iter().collect::<Vec<_>>(), "{step}");
}

#[test]
fn every_name_on_screen_is_the_file_it_covers() {
    load_ui_fonts();
    let mut app = fixture(1200.);
    app.prev.settings.open_in_tabs = true;
    // In the folder Dan comes last, so a count that is one behind shows.
    let paths = ["Dan.pdf", "Ana.pdf", "Ben.pdf"].map(|name| {
        let path = app._dir.path().join(name);
        numbered_packet(&path, &[(612, 792); 2]);
        path
    });
    let open = app.prev.open_paths(paths.to_vec());
    app.absorb(open);
    finish(&mut app);
    assert_eq!(app.window().active_tab().content.title(), "Dan.pdf");
    names_agree(&mut app, "opened");

    app.send_pdf(P::ToggleNamePopover);
    finish(&mut app);
    let labels = laid_out_labels(&mut app);
    let count: Vec<_> = labels
        .iter()
        .filter(|(text, _)| text.starts_with("File "))
        .map(|(text, _)| text.as_str())
        .collect();
    assert!(
        !count.is_empty() && count.iter().all(|text| text.starts_with("File 4 of 4")),
        "{count:?}"
    );
    app.send_pdf(P::ToggleNamePopover);

    app.shortcut(Action::ToggleSplitView);
    toolbar_click_label(&mut app, "+");
    finish(&mut app);
    let labels = laid_out_labels(&mut app);
    for name in ["Coastal survey.pdf", "Ana.pdf", "Ben.pdf"] {
        let shown = labels.iter().filter(|(text, _)| text == name).count();
        assert!(shown >= 2, "{name}: a tab, but not in the Split View list");
    }
}

#[test]
fn stepping_to_another_photo_renames_its_tab_window_and_shared_file() {
    let dir = prev_test_kit::test_folder();
    let files = ["Ana.png", "Ben.png"].map(|name| {
        let path = dir.path().join(name);
        prev_test_kit::ImageFixture::rgb(&path, 60, 80, [90; 3]);
        let source = prev::image::window::image_source_by_extension(&path).unwrap();
        (path, source)
    });
    let mut d = save::Driver::new();
    let open = d.prev.open_images(files.to_vec());
    d.add(open);
    let id = *d.prev.windows.keys().next().unwrap();
    for (index, (path, _)) in files.iter().enumerate() {
        let doc = d.prev.doc(id);
        d.send_image(doc, prev::image::window::Message::Select(index));
        assert!(d.run_until(Duration::from_secs(10), |d| {
            d.images(id)
                .is_some_and(|i| i.current_path() == path && i.shown_image().is_some())
        }));
        let name = path.file_name().unwrap().to_str().unwrap();
        let tab = &d.prev.windows[&id].active_tab().content;
        assert_eq!(tab.title(), name);
        assert_eq!(tab.share_path(false), Some(path.as_path()));
        assert_eq!(d.prev.title(id), name);
    }
}

#[test]
fn ask_in_a_photos_or_svgs_menu_names_the_app_chosen_in_settings() {
    use prev_store::settings::AssistantMode::{ExternalApp, SidePanel};
    let names = ["Ask AI App", "Ask Example", "Ask Assistant"];
    for mut app in [photo_app(900.), svg_app(900.)] {
        for (mode, path, name) in [
            (ExternalApp, None, names[0]),
            (ExternalApp, Some("/Applications/Example.app"), names[1]),
            (SidePanel, None, names[2]),
        ] {
            app.prev.settings.assistant_mode = mode;
            app.prev.settings.reading_assistant_app = path.map(Into::into);
            app.send_image(I::Context(Some(iced::Point::new(420., 300.))));
            for other in names {
                let shown = label_bounds(&mut app, other).is_some();
                assert_eq!(shown, other == name, "{name}: {other}");
            }
        }
    }
}
