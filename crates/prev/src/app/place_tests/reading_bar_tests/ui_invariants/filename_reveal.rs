//! Real event dispatch into document overlays and the Start gallery.
use super::premium_audit::{hover_until_tip, photo_folder, start_listing};
use super::*;
use crate::app::tabs::StripMessage;
use pdf_window::Message as P;
use prev::ui::reading::open_menu::{OpenMenuEvent, OpenTarget};
use prev_store::settings::StartView;

const LONG: &str = "Waterways_and_Wetlands_Lab_Review_Three_Deliverables_Weather_Charts_Comments_and_Final_Evaluation_Section_2_Revised_➜_Élodie.pdf";


fn elision(app: &mut App, prefix: &str) -> Rectangle {
    let labels = laid_out_labels(app);
    labels
        .iter()
        .find(|(name, _)| name.starts_with(prefix) && name.contains('…'))
        .unwrap_or_else(|| panic!("missing a shortened {prefix} among {labels:?}"))
        .1
}

fn reveal(app: &mut App, row: Rectangle, name: &str, case: &str) {
    assert!(
        label_bounds(app, name).is_none(),
        "unexpected full label before hover"
    );
    app.pointer = mouse::Cursor::Available(row.center());
    let moved = app.pass(&[Event::Mouse(mouse::Event::CursorMoved {
        position: row.center(),
    })]);
    app.deliver(moved);
    assert!(
        label_bounds(app, name).is_none(),
        "do not flash on a quick pass"
    );
    hover_until_tip(app, row.center());
    let all = laid_out_labels(app);
    let expanded = label_bounds(app, name)
        .unwrap_or_else(|| panic!("{case}: full name missing after hover: {all:?}"));
    assert!(
        expanded.x >= 0.
            && expanded.y >= 0.
            && expanded.x + expanded.width <= app.size.width + 0.5
            && expanded.y + expanded.height <= app.size.height + 0.5,
        "{case}: {expanded:?} outside {:?}",
        app.size
    );
    assert!(
        expanded.width <= 360.,
        "{case}: unbroken filename must wrap {expanded:?}"
    );
    assert!(
        !expanded.contains(row.center()),
        "{case}: pointer covered by {expanded:?}"
    );
    assert!(
        all.iter().all(|(s, _)| !s.contains("/.tmp")
            && !s.contains("/private/")
            && !s.starts_with("Modified ")),
        "never show the temporary path or a metadata dump: {all:?}"
    );
}

#[test]
fn ui_invariant_a_full_name_leaves_the_parent_menu_readable_at_default_width() {
    load_ui_fonts();
    let mut app = fixture(900.);
    app.frame(TITLE_BAR, Size::new(900., 700.), false);
    let doc = app.doc();
    let path = app._dir.path().join(LONG);
    app.prev
        .pdf_mut(doc)
        .unwrap()
        .set_recent_files(vec![(LONG.into(), path)]);
    app.deliver(vec![Message::Pdf(
        doc,
        P::Overflow(Some(pdf_window::Bar::Main)),
    )]);
    app.settle(vec![]);
    for label in ["Open File", "Open in New Tab"] {
        let position = label_bounds(&mut app, label).unwrap().center();
        app.pointer = mouse::Cursor::Available(position);
        app.settle(vec![Event::Mouse(mouse::Event::CursorMoved { position })]);
    }
    let row = elision(&mut app, "W");
    let parent = label_bounds(&mut app, "Open in New Window").unwrap();
    reveal(&mut app, row, LONG, "standard-menu");
    let name = label_bounds(&mut app, LONG).unwrap();
    assert!(
        name.intersection(&parent).is_none(),
        "{name:?} obscures {parent:?}"
    );
}

#[test]
fn ui_invariant_recent_filename_opens_below_the_active_flyout_and_clicks_the_same_file() {
    load_ui_fonts();
    let mut app = fixture(1060.);
    let doc = app.doc();
    let file = app._dir.path().join(LONG);
    let wide = "WWWWWWWWWWWWWWWWWWWW.pdf";
    app.prev.pdf_mut(doc).unwrap().set_recent_files(vec![
        (LONG.into(), file.clone()),
        (wide.into(), app._dir.path().join(wide)),
        (
            "Field Notes.md".into(),
            app._dir.path().join("Field Notes.md"),
        ),
    ]);
    app.deliver(vec![Message::Pdf(
        doc,
        P::Overflow(Some(pdf_window::Bar::Main)),
    )]);
    app.settle(vec![]);
    for label in ["Open File", "Open in New Tab"] {
        let position = label_bounds(&mut app, label)
            .unwrap_or_else(|| panic!("missing {label} in {:?}", laid_out_labels(&mut app)))
            .center();
        app.pointer = mouse::Cursor::Available(position);
        app.settle(vec![Event::Mouse(mouse::Event::CursorMoved { position })]);
    }
    let row = elision(&mut app, "W");
    reveal(&mut app, row, LONG, "nested-recents");
    let wide_row = elision(&mut app, "WWW");
    assert!(wide_row.width < 198.);
    reveal(&mut app, wide_row, wide, "wide-recents");
    assert!(
        label_bounds(&mut app, LONG).is_none(),
        "old hover stayed open"
    );
    assert!(label_bounds(&mut app, "Open from Finder…").is_some());
    let messages = click_at(&mut app, wide_row.center_x(), wide_row.center_y());
    assert_eq!(
        messages
            .iter()
            .filter(|m| matches!(m,
                P::OpenMenu(OpenMenuEvent::OpenRecent(OpenTarget::NewTab,p)) if p.ends_with(wide)
            ))
            .count(),
        1,
        "one click must select precisely the hovered file"
    );
}

#[test]
fn ui_invariant_an_expanded_tab_menu_name_still_accepts_its_click() {
    let mut app = fixture(920.);
    let second = app._dir.path().join("Survey.pdf");
    numbered_packet(&second, &[(612, 792); 2]);
    app.prev.settings.open_in_tabs = true;
    let open = app.prev.open_paths(vec![second]);
    app.absorb(open);
    finish(&mut app);
    let file = app._dir.path().join(LONG);
    numbered_packet(&file, &[(612, 792); 3]);
    app.prev.recent_files = vec![start::RecentFile {
        path: file.clone(),
        preview: None,
        modified: None,
    }];
    let doc = app.doc();
    app.deliver(vec![Message::Strip(
        app.id,
        StripMessage::PlusTogglePin(doc),
    )]);
    app.settle(vec![]);
    let row = elision(&mut app, "W");
    reveal(&mut app, row, LONG, "tab-recents");
    let sent = app.pass(&[
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    ]);
    let opened = sent.iter().filter_map(|m| match m {
        Message::Pdf(id, P::Side(action)) if *id == doc => action.clone().take::<Message>(),
        _ => None,
    });
    assert_eq!(opened.filter(|m| matches!(m,
        Message::Strip(win, StripMessage::OpenRecent(id, p)) if *win == app.id && *id == doc && *p == file
    )).count(), 1);
    app.deliver(sent);
    finish(&mut app);
    assert_eq!(app.prev.tab_showing(&file), Some(app.doc()));
    assert_eq!(app.prev.windows[&app.id].tabs.len(), 3);
}

#[test]
fn ui_invariant_start_reveals_hidden_names_without_the_machine_path() {
    for view in [StartView::Grid, StartView::List] {
        let mut app = start_listing(&[LONG, "Field notes.pdf"]);
        let folder = app._dir.path().join("Teaching").join("Classwork");
        for entry in &mut app.prev.recent_files {
            entry.path = folder.join(entry.path.file_name().unwrap());
            entry.modified = Some(std::time::SystemTime::now());
        }
        app.deliver(vec![Message::StartView(app.id, view)]);
        app.settle(vec![]);
        let row = elision(&mut app, "W");
        reveal(&mut app, row, LONG, &format!("start-{view:?}"));
        let small = label_bounds(&mut app, "Field notes.pdf").unwrap();
        hover_until_tip(&mut app, small.center());
        assert!(label_bounds(&mut app, LONG).is_none());
        let texts = laid_out_labels(&mut app);
        assert!(
            texts
                .iter()
                .all(|(s, _)| !s.contains("/Classwork/") && !s.contains("Modified "))
        );
        if view == StartView::List {
            assert_eq!(
                texts.iter().filter(|(s, _)| s == "Field notes.pdf").count(),
                1,
                "nothing is hidden in the short list row"
            );
        }
    }
}

#[test]
fn ui_invariant_photo_sidebar_expands_the_stem_with_its_extension() {
    let mut app = photo_folder();
    let mut labels = laid_out_labels(&mut app)
        .into_iter()
        .filter(|(s, r)| s.contains('…') && r.x < 150. && r.y > 60.);
    let row = labels.nth(1).unwrap().1;
    reveal(&mut app, row, "Lab bench after titration.png", "photo-row");
}

#[test]
fn ui_invariant_last_file_in_a_short_window_keeps_its_own_click_target_clear() {
    load_ui_fonts();
    let mut app = fixture(1060.);
    let long = format!("Results_{}.pdf", "W".repeat(214));
    app.frame(TITLE_BAR, Size::new(1060., 570.), false);
    let doc = app.doc();
    let files = (0..6)
        .map(|i| format!("Field Notes {i}.md"))
        .chain([long.clone()])
        .map(|name| (name.clone(), app._dir.path().join(name)))
        .collect();
    app.prev.pdf_mut(doc).unwrap().set_recent_files(files);
    app.deliver(vec![Message::Pdf(
        doc,
        P::Overflow(Some(pdf_window::Bar::Main)),
    )]);
    app.settle(vec![]);
    for label in ["Open File", "Open in New Tab"] {
        let position = label_bounds(&mut app, label)
            .unwrap_or_else(|| panic!("missing {label} in {:?}", laid_out_labels(&mut app)))
            .center();
        assert!(position.y < app.size.height);
        app.pointer = mouse::Cursor::Available(position);
        app.settle(vec![Event::Mouse(mouse::Event::CursorMoved { position })]);
    }
    let row = elision(&mut app, "Res");
    assert!(row.center_y() < app.size.height);
    reveal(&mut app, row, &long, "short-window");
    let messages = click_at(&mut app, row.center_x(), row.center_y());
    assert!(messages.iter().any(|m| matches!(
        m, P::OpenMenu(OpenMenuEvent::OpenRecent(OpenTarget::NewTab, path)) if path.ends_with(&long)
    )));
}

fn click_reader_label(app: &mut App, position: iced::Point) -> Vec<Message> {
    app.pointer = mouse::Cursor::Available(position);
    app.pass(&[
        Event::Mouse(mouse::Event::CursorMoved { position }),
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    ])
}

#[test]
fn ui_invariant_title_card_wraps_below_the_page_control_and_leaves_it_clickable() {
    let mut app = named_fixture(900., LONG);
    let name = elision(&mut app, "W");
    let page = label_bounds(&mut app, &prev::fl!("reading-page")).unwrap();
    hover_until_tip(&mut app, name.center());
    let card = label_bounds(&mut app, LONG).expect("complete name at rest");
    assert!(
        card.y >= page.y + page.height + 4. && card.width <= 356. && card.height >= 26.,
        "a reader needs to see the whole page field and full name together, page {page:?}, full {card:?}"
    );
    let messages = click_reader_label(&mut app, page.center());
    assert!(
        messages
            .iter()
            .any(|m| matches!(m, Message::Pdf(_, P::PageInputFocused)))
    );
}

#[test]
fn ui_invariant_history_preserves_the_section_of_a_long_markdown_name() {
    load_ui_fonts();
    let full = LONG.replace(".pdf", ".md");
    let mut app = App::open_with(
        &full,
        |path| {
            let text = ["Watershed", "Observations", "Measurements"]
                .map(|s| format!("## {s}\n\n{}", "Some field notes.\n\n".repeat(48)))
                .join("\n");
            std::fs::write(path, text).unwrap();
        },
        held,
    );
    app.frame(TITLE_BAR, Size::new(960., 700.), false);
    finish(&mut app);
    let doc = app.doc();
    for section in ["#observations", "#measurements"] {
        app.deliver(vec![Message::Markdown(doc, M::LinkClicked(section.into()))]);
        finish(&mut app);
    }
    app.deliver(vec![Message::Markdown(doc, M::HistoryMenu(Some(true)))]);
    app.settle(vec![]);
    let labels = laid_out_labels(&mut app);
    let (shown, row) = labels
        .iter()
        .find(|(s, _)| s.ends_with(" — Observations"))
        .unwrap_or_else(|| panic!("expected the section, {labels:?}"));
    assert!(
        shown.contains('…') && row.width <= 189.,
        "unreadable stop {shown:?} {row:?}"
    );
    reveal(&mut app, *row, &full, "history-reveal");
    assert!(label_bounds(&mut app, "Observations").is_some());
    let clicked = click_reader_label(&mut app, row.center());
    assert!(
        clicked
            .iter()
            .any(|m| matches!(m, Message::Markdown(_, M::JumpHistory(true, 1))))
    );
}

fn nested_file_menu(app: &mut App) {
    let doc = app.doc();
    app.deliver(vec![Message::Pdf(
        doc,
        P::Overflow(Some(pdf_window::Bar::Main)),
    )]);
    app.settle(vec![]);
    for label in ["Open File", "Open in New Tab"] {
        let position = label_bounds(app, label).unwrap().center();
        app.pointer = mouse::Cursor::Available(position);
        app.settle(vec![Event::Mouse(mouse::Event::CursorMoved { position })]);
    }
}

#[test]
fn ui_invariant_a_name_in_a_narrow_recent_menu_does_not_cover_its_parent() {
    let mut app = fixture(818.);
    let doc = app.doc();
    let path = app._dir.path().join(LONG);
    app.prev
        .pdf_mut(doc)
        .unwrap()
        .set_recent_files(vec![(LONG.into(), path)]);
    nested_file_menu(&mut app);
    let row = elision(&mut app, "W");
    let commands = ["Open in New Window", "Open in New Tab", "Open File"]
        .map(|s| label_bounds(&mut app, s).unwrap());
    reveal(&mut app, row, LONG, "narrow-menu");
    let name = label_bounds(&mut app, LONG).unwrap();
    assert!(
        commands.iter().all(|b| b.intersection(&name).is_none()),
        "name {name:?} over {commands:?}"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn ui_invariant_duplicate_recent_names_show_just_enough_folder_in_both_menus() {
    for plus in [false, true] {
        let mut app = fixture(980.);
        if plus {
            let second = app._dir.path().join("Survey.pdf");
            numbered_packet(&second, &[(612, 792); 2]);
            app.prev.settings.open_in_tabs = true;
            let open = app.prev.open_paths(vec![second]);
            app.absorb(open);
            finish(&mut app);
        }
        let doc = app.doc();
        let mut paths = vec![];
        for week in ["Week 4", "Week 5"] {
            let folder = app
                ._dir
                .path()
                .join("HiddenParent")
                .join(week)
                .join("Class");
            std::fs::create_dir_all(&folder).unwrap();
            for name in ["Report.pdf", LONG] {
                let path = folder.join(name);
                numbered_packet(&path, &[(612, 792); 1]);
                paths.push(path);
            }
        }
        drop(
            app.prev.set_recent_files(
                paths
                    .iter()
                    .map(|p| (p.clone(), p.metadata().unwrap()))
                    .collect(),
            ),
        );
        if plus {
            app.deliver(vec![Message::Strip(
                app.id,
                StripMessage::PlusTogglePin(doc),
            )]);
            app.settle(vec![]);
        } else {
            nested_file_menu(&mut app);
        }
        let labels = laid_out_labels(&mut app);
        for (which, name) in ["Report.pdf", LONG].into_iter().enumerate() {
            let prefix = if which == 0 { "Report" } else { "W" };
            let rows: Vec<_> = labels
                .iter()
                .filter(|(s, _)| s.starts_with(prefix) && s.contains("Week"))
                .collect();
            assert_eq!(
                rows.len(),
                2,
                "indistinguishable grading choices {labels:?}"
            );
            assert_ne!(rows[0].0, rows[1].0);
            let target = rows[1].1;
            let case = format!("duplicate-{}-{}", if plus { "plus" } else { "menu" }, which);
            reveal(&mut app, target, name, &case);
            let visible = laid_out_labels(&mut app);
            assert!(
                visible
                    .iter()
                    .any(|(s, _)| s.contains("Class") && s.contains("Week 5"))
            );
            assert!(!visible.iter().any(|(s, _)| s.contains("HiddenParent")));
            if which == 1 {
                let clicked = click_reader_label(&mut app, target.center());
                app.deliver(clicked);
                finish(&mut app);
                assert_eq!(app.prev.tab_showing(&paths[3]), Some(app.doc()));
            }
        }
    }
}

#[test]
fn ui_invariant_start_fits_complete_words_into_two_lines_or_offers_the_whole_name() {
    // Two long words are too wide together, even though the three words
    // total less than twice the card width. Losing the extension is silent.
    let name = "Measurements2025 MeasurementNotes Assessment.pdf";
    let mut app = start_listing(&[name]);
    app.prev.recent_files[0].path = app._dir.path().join("Teaching").join("Lab").join(name);
    app.deliver(vec![Message::StartView(app.id, StartView::Grid)]);
    app.settle(vec![]);
    let (shown, line) = laid_out_labels(&mut app)
        .into_iter()
        .find(|(s, _)| s.starts_with("Measure"))
        .unwrap();
    assert!(
        shown.contains('…') && shown.ends_with(".pdf") && line.height <= 34.1,
        "expected two lines with a visible extension, got {shown:?} {line:?}"
    );
    reveal(&mut app, line, name, "grid-word-wrap-rest");
}

#[test]
fn ui_invariant_duplicate_open_tabs_reveal_their_own_folder_and_keep_the_drag_hint() {
    use super::search_text::tab_row;
    ui::motion::set_reduced(true);
    let mut app = pdf_fixture_with(860., &format!("Week 4/Class/{LONG}"), |path| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        numbered_packet(path, &[(612, 792); 2]);
    });
    let other = app._dir.path().join("Week 5").join("Class").join(LONG);
    std::fs::create_dir_all(other.parent().unwrap()).unwrap();
    numbered_packet(&other, &[(612, 792); 3]);
    app.prev.settings.open_in_tabs = true;
    let open = app.prev.open_paths(vec![other]);
    app.absorb(open);
    finish(&mut app);
    let row = tab_row(&mut app).expect("two tabs");
    let width = (row.width - 44. - 2.) / 2.;
    for (index, week) in ["Week 4", "Week 5"].into_iter().enumerate() {
        let x = row.x + 8. + index as f32 * (width + 2.) + width / 2.;
        hover_until_tip(&mut app, iced::Point::new(x, row.center_y()));
        let labels = laid_out_labels(&mut app);
        assert!(
            labels.iter().any(|(s, b)| s.contains(LONG)
                && s.contains(week)
                && s.contains("Class")
                && !s.contains("/.")
                && b.width <= 356.
                && b.y >= row.y + row.height - 0.5),
            "wrong tab label: {labels:?}"
        );
        assert!(label_bounds(&mut app, &prev::fl!("tab-drag-out-hint")).is_some());
        app.pointer = mouse::Cursor::Unavailable;
        app.settle(vec![Event::Mouse(mouse::Event::CursorLeft)]);
    }
}

#[test]
fn ui_invariant_other_readers_wrap_the_full_title_below_their_chrome() {
    for extension in ["md", "png", "svg"] {
        let name = LONG.replace(".pdf", &format!(".{extension}"));
        let mut app = App::open_with(
            &name,
            |path| match extension {
                "md" => std::fs::write(path, SAMPLE_MD).unwrap(),
                "svg" => std::fs::write(path, SAMPLE_SVG).unwrap(),
                _ => ::image::RgbaImage::from_pixel(320, 240, ::image::Rgba([220, 140, 110, 255]))
                    .save(path)
                    .unwrap(),
            },
            held,
        );
        app.frame(TITLE_BAR, Size::new(890., 700.), false);
        finish(&mut app);
        let title = elision(&mut app, "W");
        reveal(&mut app, title, &name, &format!("long-title-{extension}"));
        let card = label_bounds(&mut app, &name).unwrap();
        assert!(card.y >= title.y + title.height && card.height >= 26.);
    }
}

#[test]
fn ui_invariant_a_local_markdown_link_reveals_the_complete_unbroken_filename() {
    let name = format!("Practice_{}.md", "Sample".repeat(25));
    let mut app = App::open_with(
        "Field.md",
        |path| {
            let text =
                format!("# Watershed\n\n[Go to observations]({name})\n\nSee the upper basin.");
            std::fs::write(path, text).unwrap();
        },
        held,
    );
    app.frame(TITLE_BAR, Size::new(900., 700.), false);
    finish(&mut app);
    let point = (90..220)
        .step_by(3)
        .find_map(|y| {
            let position = iced::Point::new(160., y as f32);
            app.pointer = mouse::Cursor::Available(position);
            let moved = app.pass(&[Event::Mouse(mouse::Event::CursorMoved { position })]);
            let found = moved.iter().any(
                |m| matches!(m, Message::Markdown(_, M::LinkHovered(_, Some(url))) if url == &name),
            );
            app.deliver(moved);
            found.then_some(position)
        })
        .expect("actual link");
    hover_until_tip(&mut app, point);
    let (_, rect) = laid_out_labels(&mut app)
        .into_iter()
        .find(|(s, _)| s.contains(&name))
        .expect("whole linked name");
    assert!(
        rect.height > 45. && rect.width <= 320.,
        "name did not wrap into the link hint: {rect:?}"
    );
    let messages = click_reader_label(&mut app, point);
    assert_eq!(
        messages
            .iter()
            .filter(|m| matches!(m, Message::Markdown(_, M::LinkClicked(url)) if url == &name))
            .count(),
        1
    );
}

#[test]
fn ui_invariant_storage_reveals_a_long_unbroken_filename_and_leaves_it_editable() {
    let mut app = start_app(800., false);
    app.prev.windows.get_mut(&app.id).unwrap().settings_open = true;
    let full = format!("~/Library/Grading/{}_bookmarks.json", "Practice".repeat(26));
    app.prev.settings.bookmarks = PathBuf::from(&full);
    app.prev.settings.signatures = PathBuf::from("~/Library/Grading/Signatures");
    app.prev.settings.versions = PathBuf::from("~/Library/Grading/Versions");
    app.prev.reset_storage_drafts();
    app.prev.settings_tab = settings_view::SettingsTab::Storage;
    app.settle(vec![]);
    let label = label_bounds(&mut app, &prev::fl!("settings-storage-bookmarks")).unwrap();
    hover_until_tip(&mut app, label.center());
    let card = label_bounds(&mut app, &full).expect("complete storage path");
    assert!(
        card.height >= 64. && card.width <= 356.,
        "unreadable path {card:?}"
    );
    let clicked = click_reader_label(&mut app, label.center());
    assert!(
        clicked
            .iter()
            .any(|m| matches!(m, Message::StorageEdit(Storage::Bookmarks)))
    );
}

#[test]
fn ui_invariant_inspector_wraps_the_long_full_title_in_its_card() {
    let mut app = named_fixture(1050., LONG);
    ui::motion::set_reduced(true);
    app.deliver(vec![Message::Pdf(app.doc(), P::ToggleInspector)]);
    finish(&mut app);
    let (_, line) = laid_out_labels(&mut app)
        .into_iter()
        .find(|(s, b)| b.y > 54. && s.starts_with("W") && s.contains('…'))
        .expect("shortened name in the Inspector");
    hover_until_tip(&mut app, line.center());
    let full = label_bounds(&mut app, LONG).expect("complete name");
    assert!(
        full.width <= 356. && full.height >= 32. && !full.contains(line.center()),
        "{full:?} over {line:?}"
    );
}

#[test]
fn ui_invariant_tab_plus_stays_open_along_the_pointer_path_to_recents() {
    use crate::app::tabs::PlusMenu;
    use iced::Point;
    let mut app = fixture(920.);
    let second = app._dir.path().join("Survey.pdf");
    numbered_packet(&second, &[(612, 792); 2]);
    app.prev.settings.open_in_tabs = true;
    let open = app.prev.open_paths(vec![second]);
    app.absorb(open);
    finish(&mut app);
    let files = ["Fieldwork.pdf", "Lab.pdf", "Notebook.pdf"].map(|name| {
        let path = app._dir.path().join(name);
        numbered_packet(&path, &[(612, 792); 3]);
        path
    });
    app.recent(&files);
    let theme = app.prev.theme.clone();
    let _ = render_app_rgba(&mut app, theme);
    let strip = app.prev.windows[&app.id].strip.bounds.get().unwrap();
    let plus = Point::new(strip.x + strip.width - 20., strip.y + 16.);
    let mode = |a: &App| a.prev.windows[&a.id].strip.plus_menu;
    let outside = Point::new(400., 410.);
    for diagonal in [false, true] {
        move_pointer(&mut app, plus);
        assert_eq!(mode(&app), PlusMenu::Hover);
        let first = label_bounds(&mut app, "Fieldwork.pdf").unwrap().center();
        // Deliver separate redraws through each point of the four-point gap.
        for step in 1..=20 {
            let dx = if diagonal {
                (first.x - plus.x) * step as f32 / (first.y - plus.y)
            } else {
                0.
            };
            move_pointer(&mut app, Point::new(plus.x + dx, plus.y + step as f32));
            assert_eq!(
                mode(&app),
                PlusMenu::Hover,
                "step {step}, diagonal {diagonal}"
            );
        }
        for name in ["Fieldwork.pdf", "Lab.pdf", "Notebook.pdf"] {
            let at = label_bounds(&mut app, name).unwrap().center();
            move_pointer(&mut app, at);
            assert_eq!(mode(&app), PlusMenu::Hover);
        }
        if diagonal {
            toolbar_click_label(&mut app, "Notebook.pdf");
            finish(&mut app);
            assert_eq!(app.prev.tab_showing(&files[2]), Some(app.doc()));
        } else {
            move_pointer(&mut app, outside);
        }
        assert_eq!(mode(&app), PlusMenu::Closed);
    }
    for exit in ["escape", "outside", "switch"] {
        toolbar_click(&mut app, plus);
        move_pointer(&mut app, outside);
        assert_eq!(mode(&app), PlusMenu::Pinned);
        match exit {
            "escape" => dispatch_real_escape(&mut app),
            "outside" => toolbar_click(&mut app, outside),
            _ => {
                let other = app.prev.windows[&app.id].tabs[0].id;
                let switch = app.prev.select(app.id, other);
                app.absorb(switch);
                app.settle(vec![]);
            }
        }
        assert_eq!(mode(&app), PlusMenu::Closed, "{exit}");
    }
}
