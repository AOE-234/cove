//! Full-filename hover reveals across menus, tabs, Start, sidebars, history,
//! links, Storage settings, Inspector, and the tab `+` recents path.
use super::*;
use super::{hover_until_tip, photo_folder, start_listing};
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
        .unwrap_or_else(|| panic!("missing shortened {prefix} in {labels:?}"))
        .1
}

fn reveal(app: &mut App, row: Rectangle, name: &str, case: &str) {
    assert!(
        label_bounds(app, name).is_none(),
        "{case}: unexpected full label before hover"
    );
    move_pointer(app, row.center());
    assert!(
        label_bounds(app, name).is_none(),
        "{case}: do not flash on quick pass"
    );
    hover_until_tip(app, row.center());
    let all = laid_out_labels(app);
    let expanded = label_bounds(app, name)
        .unwrap_or_else(|| panic!("{case}: full name missing after hover: {all:?}"));
    assert!(
        expanded.x >= 0.
            && expanded.y >= 0.
            && expanded.x + expanded.width <= app.size.width + 0.5
            && expanded.y + expanded.height <= app.size.height + 0.5
            && expanded.width <= 360.
            && !expanded.contains(row.center()),
        "{case}: {expanded:?} in {:?}",
        app.size
    );
    assert!(
        all.iter().all(|(s, _)| !s.contains("/.tmp")
            && !s.contains("/private/")
            && !s.starts_with("Modified ")),
        "never show temp path or metadata dump: {all:?}"
    );
}

fn nested_file_menu(app: &mut App) {
    app.send_pdf(P::Overflow(Some(pdf_window::Bar::Main)));
    for label in ["Open File", "Open in New Tab"] {
        let pos = label_bounds(app, label)
            .unwrap_or_else(|| panic!("missing {label}"))
            .center();
        assert!(pos.y < app.size.height);
        app.pointer = mouse::Cursor::Available(pos);
        app.settle(vec![Event::Mouse(mouse::Event::CursorMoved {
            position: pos,
        })]);
    }
}

fn click_reader_label(app: &mut App, position: iced::Point) -> Vec<Message> {
    app.pointer = mouse::Cursor::Available(position);
    app.pass(&[
        Event::Mouse(mouse::Event::CursorMoved { position }),
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    ])
}

fn two_tab_app(width: f32) -> App {
    let mut app = fixture(width);
    let second = app._dir.path().join("Survey.pdf");
    numbered_packet(&second, &[(612, 792); 2]);
    app.prev.settings.open_in_tabs = true;
    let open = app.prev.open_paths(vec![second]);
    app.absorb(open);
    finish(&mut app);
    app
}

#[test]
fn ui_invariant_recent_menus_reveal_full_names_without_obscuring_parent_or_click() {
    load_ui_fonts();

    // 1. Default & narrow widths keep parent menu readable.
    for (width, height, parents, case) in [
        (900., 700., &["Open in New Window"][..], "standard-menu"),
        (
            818.,
            700.,
            &["Open in New Window", "Open in New Tab", "Open File"][..],
            "narrow-menu",
        ),
    ] {
        let mut app = fixture(width);
        app.frame(TITLE_BAR, Size::new(width, height), false);
        let doc = app.doc();
        let path = app._dir.path().join(LONG);
        app.prev
            .pdf_mut(doc)
            .unwrap()
            .set_recent_files(vec![(LONG.into(), path)]);
        nested_file_menu(&mut app);
        let row = elision(&mut app, "W");
        let rects: Vec<_> = parents
            .iter()
            .map(|s| label_bounds(&mut app, s).unwrap())
            .collect();
        reveal(&mut app, row, LONG, case);
        let name = label_bounds(&mut app, LONG).unwrap();
        assert!(
            rects.iter().all(|b| b.intersection(&name).is_none()),
            "{case}: {name:?} over {rects:?}"
        );
    }

    // 2. Switching hover between wide recent names closes previous and clicks exact file.
    let mut app = fixture(1060.);
    let doc = app.doc();
    let wide = "WWWWWWWWWWWWWWWWWWWW.pdf";
    app.prev.pdf_mut(doc).unwrap().set_recent_files(vec![
        (LONG.into(), app._dir.path().join(LONG)),
        (wide.into(), app._dir.path().join(wide)),
        (
            "Field Notes.md".into(),
            app._dir.path().join("Field Notes.md"),
        ),
    ]);
    nested_file_menu(&mut app);
    let row = elision(&mut app, "W");
    reveal(&mut app, row, LONG, "nested-recents");
    let wide_row = elision(&mut app, "WWW");
    assert!(wide_row.width < 198.);
    reveal(&mut app, wide_row, wide, "wide-recents");
    assert!(
        label_bounds(&mut app, LONG).is_none()
            && label_bounds(&mut app, "Open from Finder…").is_some()
    );
    let msgs = click_at(&mut app, wide_row.center_x(), wide_row.center_y());
    assert_eq!(
        msgs.iter().filter(|m| matches!(m, P::OpenMenu(OpenMenuEvent::OpenRecent(OpenTarget::NewTab, p)) if p.ends_with(wide))).count(),
        1
    );

    // 3. Last file in a short 570pt window stays clickable.
    let mut short = fixture(1060.);
    let long_w = format!("Results_{}.pdf", "W".repeat(214));
    short.frame(TITLE_BAR, Size::new(1060., 570.), false);
    let doc = short.doc();
    let files = (0..6)
        .map(|i| format!("Field Notes {i}.md"))
        .chain([long_w.clone()])
        .map(|n| (n.clone(), short._dir.path().join(n)))
        .collect();
    short.prev.pdf_mut(doc).unwrap().set_recent_files(files);
    nested_file_menu(&mut short);
    let row = elision(&mut short, "Res");
    assert!(row.center_y() < short.size.height);
    reveal(&mut short, row, &long_w, "short-window");
    let msgs = click_at(&mut short, row.center_x(), row.center_y());
    assert!(msgs.iter().any(|m| matches!(m, P::OpenMenu(OpenMenuEvent::OpenRecent(OpenTarget::NewTab, p)) if p.ends_with(&long_w))));
}

#[test]
fn ui_invariant_tab_recents_start_and_photo_sidebar_reveals() {
    // 1. Expanded tab `+` menu name still accepts its click.
    let mut app = two_tab_app(920.);
    let file = app._dir.path().join(LONG);
    numbered_packet(&file, &[(612, 792); 3]);
    app.prev.recent_files = vec![start::RecentFile {
        path: file.clone(),
        preview: None,
        modified: None,
    }];
    let doc = app.doc();
    app.send(Message::Strip(app.id, StripMessage::PlusTogglePin(doc)));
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
    assert_eq!(
        opened.filter(|m| matches!(m, Message::Strip(w, StripMessage::OpenRecent(i, p)) if *w == app.id && *i == doc && *p == file)).count(),
        1
    );
    app.deliver(sent);
    finish(&mut app);
    assert_eq!(
        (app.prev.tab_showing(&file), app.window().tabs.len()),
        (Some(app.doc()), 3)
    );

    // 2. Start Grid & List hide machine paths, show every file's Finder location on hover, and wrap word-breaks with extension.
    for view in [StartView::Grid, StartView::List] {
        let mut app = start_listing(&[LONG, "Field notes.pdf"]);
        let folder = app._dir.path().join("Teaching").join("Classwork");
        for entry in &mut app.prev.recent_files {
            entry.path = folder.join(entry.path.file_name().unwrap());
            entry.modified = Some(std::time::SystemTime::now());
        }
        app.send(Message::StartView(app.id, view));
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
        assert!(
            texts
                .iter()
                .any(|(s, _)| s.ends_with("Teaching › Classwork"))
        );
        if view == StartView::List {
            assert_eq!(
                texts.iter().filter(|(s, _)| s == "Field notes.pdf").count(),
                2
            );
        }
    }
    let name = "Measurements2025 MeasurementNotes Assessment.pdf";
    let mut wrap = start_listing(&[name]);
    wrap.prev.recent_files[0].path = wrap._dir.path().join("Teaching").join("Lab").join(name);
    wrap.send(Message::StartView(wrap.id, StartView::Grid));
    let (shown, line) = laid_out_labels(&mut wrap)
        .into_iter()
        .find(|(s, _)| s.starts_with("Measure"))
        .unwrap();
    assert!(shown.contains('…') && shown.ends_with(".pdf") && line.height <= 34.1);
    reveal(&mut wrap, line, name, "grid-word-wrap-rest");

    // 3. Photo sidebar expands stem with extension.
    let mut photo = photo_folder();
    let row = laid_out_labels(&mut photo)
        .into_iter()
        .filter(|(s, r)| s.contains('…') && r.x < 150. && r.y > 60.)
        .nth(1)
        .unwrap()
        .1;
    reveal(
        &mut photo,
        row,
        "Lab bench after titration.png",
        "photo-row",
    );
}

#[test]
fn ui_invariant_titles_history_links_storage_and_inspector_wrap_full_names() {
    load_ui_fonts();

    // 1. PDF title wraps below page field and leaves page control clickable.
    let mut pdf = named_fixture(900., LONG);
    let name = elision(&mut pdf, "W");
    let page = label_bounds(&mut pdf, &prev::fl!("reading-page")).unwrap();
    hover_until_tip(&mut pdf, name.center());
    let card = label_bounds(&mut pdf, LONG).expect("complete name");
    assert!(card.y >= page.y + page.height + 4. && card.width <= 356. && card.height >= 26.);
    assert!(
        click_reader_label(&mut pdf, page.center())
            .iter()
            .any(|m| matches!(m, Message::Pdf(_, P::PageInputFocused)))
    );

    // 2. Markdown, Photo, SVG titles wrap below chrome.
    for ext in ["md", "png", "svg"] {
        let full = LONG.replace(".pdf", &format!(".{ext}"));
        let mut app = App::open_with(
            &full,
            |path| match ext {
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
        reveal(&mut app, title, &full, &format!("long-title-{ext}"));
        let card = label_bounds(&mut app, &full).unwrap();
        assert!(card.y >= title.y + title.height && card.height >= 26.);
    }

    // 3. Markdown history menu preserves section name and reveals full filename.
    let full = LONG.replace(".pdf", ".md");
    let mut md = App::open_with(
        &full,
        |path| {
            let text = ["Watershed", "Observations", "Measurements"]
                .map(|s| format!("## {s}\n\n{}", "Some field notes.\n\n".repeat(48)))
                .join("\n");
            std::fs::write(path, text).unwrap();
        },
        held,
    );
    md.frame(TITLE_BAR, Size::new(960., 700.), false);
    finish(&mut md);
    for section in ["#observations", "#measurements"] {
        md.send_markdown(M::LinkClicked(section.into()));
        finish(&mut md);
    }
    md.send_markdown(M::HistoryMenu(Some(true)));
    let labels = laid_out_labels(&mut md);
    let (shown, row) = labels
        .iter()
        .find(|(s, _)| s.ends_with(" — Observations"))
        .unwrap();
    assert!(shown.contains('…') && row.width <= 189.);
    reveal(&mut md, *row, &full, "history-reveal");
    assert!(label_bounds(&mut md, "Observations").is_some());
    assert!(
        click_reader_label(&mut md, row.center())
            .iter()
            .any(|m| matches!(m, Message::Markdown(_, M::JumpHistory(true, 1))))
    );

    // 4. Local Markdown link reveals complete unbroken filename and stays clickable.
    let link_name = format!("Practice_{}.md", "Sample".repeat(25));
    let mut link_md = App::open_with(
        "Field.md",
        |p| {
            std::fs::write(
                p,
                format!("# Watershed\n\n[Go to observations]({link_name})\n\nSee the upper basin."),
            )
            .unwrap()
        },
        held,
    );
    link_md.frame(TITLE_BAR, Size::new(900., 700.), false);
    finish(&mut link_md);
    let point = (90..link_md.size.height as usize)
        .step_by(3)
        .find_map(|y| {
            let p = iced::Point::new(160., y as f32);
            link_md.pointer = mouse::Cursor::Available(p);
            let moved = link_md.pass(&[Event::Mouse(mouse::Event::CursorMoved { position: p })]);
            let hit = moved.iter().any(|m| matches!(m, Message::Markdown(_, M::LinkHovered(_, Some(u))) if u == &link_name));
            link_md.deliver(moved);
            hit.then_some(p)
        })
        .expect("actual link");
    hover_until_tip(&mut link_md, point);
    let (_, rect) = laid_out_labels(&mut link_md)
        .into_iter()
        .find(|(s, _)| s.contains(&link_name))
        .unwrap();
    assert!(rect.height > 45. && rect.width <= 320.);
    assert_eq!(
        click_reader_label(&mut link_md, point)
            .iter()
            .filter(|m| matches!(m, Message::Markdown(_, M::LinkClicked(u)) if u == &link_name))
            .count(),
        1
    );

    // 5. Storage path reveals complete unbroken path and remains editable.
    let mut storage = start_app(800., false);
    storage
        .prev
        .windows
        .get_mut(&storage.id)
        .unwrap()
        .settings_open = true;
    let full_storage = format!("~/Library/Grading/{}_bookmarks.json", "Practice".repeat(26));
    storage.prev.settings.bookmarks = PathBuf::from(&full_storage);
    storage.prev.settings.signatures = PathBuf::from("~/Library/Grading/Signatures");
    storage.prev.settings.versions = PathBuf::from("~/Library/Grading/Versions");
    storage.prev.reset_storage_drafts();
    storage.prev.settings_tab = settings_view::SettingsTab::Storage;
    storage.settle(vec![]);
    let label = label_bounds(&mut storage, &prev::fl!("settings-storage-bookmarks")).unwrap();
    hover_until_tip(&mut storage, label.center());
    let card = label_bounds(&mut storage, &full_storage).unwrap();
    assert!(card.height >= 64. && card.width <= 356.);
    assert!(
        click_reader_label(&mut storage, label.center())
            .iter()
            .any(|m| matches!(m, Message::StorageEdit(Storage::Bookmarks)))
    );

    // 6. Inspector wraps full long title cleanly.
    let mut insp = named_fixture(1050., LONG);
    ui::motion::set_reduced(true);
    insp.send_pdf(P::ToggleInspector);
    finish(&mut insp);
    let (_, line) = laid_out_labels(&mut insp)
        .into_iter()
        .find(|(s, b)| b.y > 54. && s.starts_with("W") && s.contains('…'))
        .unwrap();
    hover_until_tip(&mut insp, line.center());
    let full_card = label_bounds(&mut insp, LONG).unwrap();
    assert!(
        full_card.width <= 356. && full_card.height >= 32. && !full_card.contains(line.center())
    );
}

#[test]
fn ui_invariant_duplicate_recent_names_show_just_enough_folder_in_both_menus() {
    for plus in [false, true] {
        let mut app = if plus {
            two_tab_app(980.)
        } else {
            fixture(980.)
        };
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
            app.send(Message::Strip(app.id, StripMessage::PlusTogglePin(doc)));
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
            assert!(rows.len() == 2 && rows[0].0 != rows[1].0);
            let target = rows[1].1;
            reveal(&mut app, target, name, &format!("dup-{plus}-{which}"));
            let visible = laid_out_labels(&mut app);
            // The row tells the twins apart; its card gives the whole
            // location, outer to inner.
            assert!(visible.iter().any(|(s, _)| s.ends_with("Week 5 › Class")));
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
fn ui_invariant_duplicate_open_tabs_and_tab_plus_hover_path() {
    use super::search_text::tab_row;
    use crate::app::tabs::PlusMenu;
    use iced::Point;

    // 1. Duplicate open tabs show disambiguating folder and drag hint.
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
        hover_until_tip(&mut app, Point::new(x, row.center_y()));
        let labels = laid_out_labels(&mut app);
        assert!(labels.iter().any(|(s, b)| {
            s.contains(LONG)
                && s.contains(week)
                && s.contains("Class")
                && !s.contains("/.")
                && b.width <= 356.
                && b.y >= row.y + row.height - 0.5
        }));
        assert!(label_bounds(&mut app, &prev::fl!("tab-drag-out-hint")).is_some());
        app.pointer = mouse::Cursor::Unavailable;
        app.settle(vec![Event::Mouse(mouse::Event::CursorLeft)]);
    }

    // 2. Tab `+` stays open along straight and diagonal paths to recents, and closes cleanly when pinned.
    let mut app = two_tab_app(920.);
    let files = ["Fieldwork.pdf", "Lab.pdf", "Notebook.pdf"].map(|name| {
        let path = app._dir.path().join(name);
        numbered_packet(&path, &[(612, 792); 3]);
        path
    });
    app.recent(&files);
    let theme = app.prev.theme.clone();
    let _ = render_app_rgba(&mut app, theme);
    let strip = app.window().strip.bounds.get().unwrap();
    let plus = Point::new(strip.x + strip.width - 20., strip.y + 16.);
    let outside = Point::new(400., 410.);
    for diagonal in [false, true] {
        move_pointer(&mut app, plus);
        assert_eq!(app.window().strip.plus_menu, PlusMenu::Hover);
        let first = label_bounds(&mut app, "Fieldwork.pdf").unwrap().center();
        for step in 1..=20 {
            let dx = if diagonal {
                (first.x - plus.x) * step as f32 / (first.y - plus.y)
            } else {
                0.
            };
            move_pointer(&mut app, Point::new(plus.x + dx, plus.y + step as f32));
            assert_eq!(app.window().strip.plus_menu, PlusMenu::Hover);
        }
        for name in ["Fieldwork.pdf", "Lab.pdf", "Notebook.pdf"] {
            let at = label_bounds(&mut app, name).unwrap().center();
            move_pointer(&mut app, at);
            assert_eq!(app.window().strip.plus_menu, PlusMenu::Hover);
        }
        if diagonal {
            toolbar_click_label(&mut app, "Notebook.pdf");
            finish(&mut app);
            assert_eq!(app.prev.tab_showing(&files[2]), Some(app.doc()));
        } else {
            move_pointer(&mut app, outside);
        }
        assert_eq!(app.window().strip.plus_menu, PlusMenu::Closed);
    }
    for exit in ["escape", "outside", "switch"] {
        toolbar_click(&mut app, plus);
        move_pointer(&mut app, outside);
        assert_eq!(app.window().strip.plus_menu, PlusMenu::Pinned);
        match exit {
            "escape" => dispatch_real_escape(&mut app),
            "outside" => toolbar_click(&mut app, outside),
            _ => {
                let other = app.window().tabs[0].id;
                let switch = app.prev.select(app.id, other);
                app.absorb(switch);
                app.settle(vec![]);
            }
        }
        assert_eq!(app.window().strip.plus_menu, PlusMenu::Closed, "{exit}");
    }
}

/// Pictures: the recent-file hover card in the ⋯ Open File
/// submenu, the + tab's Recents and Start, light and dark, with a file in
/// iCloud Drive and one that has gone. Run by hand with
/// `PREV_WISH_SHOTS_OUT` set and `HOME` and `PREV_WISH_HOME` both naming
/// the same throwaway folder.
#[test]
#[ignore = "writes pictures when PREV_WISH_SHOTS_OUT is set"]
fn hover_card_pictures() {
    let out = PathBuf::from(std::env::var_os("PREV_WISH_SHOTS_OUT").expect("PREV_WISH_SHOTS_OUT"));
    std::fs::create_dir_all(&out).unwrap();
    ui::motion::set_reduced(true);
    load_ui_fonts();
    // HOME must be the throwaway folder named in PREV_WISH_HOME, so the
    // files below never land in a real home folder.
    let home = PathBuf::from(std::env::var_os("PREV_WISH_HOME").expect("PREV_WISH_HOME"));
    assert_eq!(prev_store::paths::home().as_deref(), Some(home.as_path()));
    let mut app = two_tab_app(1100.);
    let files = [
        "Desktop/Coastal Survey/Final Exam/Answer Key.pdf",
        "Library/Mobile Documents/com~apple~CloudDocs/Grading/Week 5 Responses.pdf",
        "Documents/Courses 2026/Regional Climate Patterns/Case Studies/Submitted/Second Round/Case 4.pdf",
        "Desktop/Old Drafts/Draft Rubric.pdf",
    ];
    let mut recents = vec![];
    for (i, file) in files.iter().enumerate() {
        let path = home.join(file);
        if i < 3 {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            numbered_packet(&path, &[(612, 792); 1]);
        }
        recents.push((
            path.file_name().unwrap().to_string_lossy().into_owned(),
            path,
        ));
    }
    let doc = app.doc();
    let shots = [
        ("315-open-file-key", "Answer Key.pdf", false),
        ("315-open-file-icloud", "Week 5 Responses.pdf", false),
        ("315-open-file-long-path", "Case 4.pdf", false),
        ("315-open-file-missing", "Draft Rubric.pdf", false),
        ("315-open-file-key-dark", "Answer Key.pdf", true),
    ];
    for (name, row, dark) in shots {
        app.prev
            .pdf_mut(doc)
            .unwrap()
            .set_recent_files(recents.clone());
        nested_file_menu(&mut app);
        let at = label_bounds(&mut app, row).unwrap_or_else(|| panic!("missing {row}"));
        hover_until_tip(&mut app, at.center());
        render_with_theme(&mut app, cove_theme(dark), &out, &format!("{name}.png"));
        app.send_pdf(P::Overflow(None));
        finish(&mut app);
    }
    app.prev.recent_files = recents[..3]
        .iter()
        .map(|(_, path)| start::RecentFile {
            path: path.clone(),
            preview: None,
            modified: Some(std::time::SystemTime::now()),
        })
        .collect();
    app.send(Message::Strip(app.id, StripMessage::PlusTogglePin(doc)));
    let at = label_bounds(&mut app, "Week 5 Responses.pdf").unwrap();
    hover_until_tip(&mut app, at.center());
    render_with_theme(
        &mut app,
        cove_theme(false),
        &out,
        "315-tab-plus-recents.png",
    );

    for view in [StartView::List, StartView::Grid] {
        let mut start = start_listing(&["Answer Key.pdf", "Week 5 Responses.pdf", "Case 4.pdf"]);
        for (entry, (_, path)) in start.prev.recent_files.iter_mut().zip(&recents) {
            entry.path = path.clone();
            entry.modified = Some(std::time::SystemTime::now());
        }
        start.send(Message::StartView(start.id, view));
        let at = label_bounds(&mut start, "Answer Key.pdf").unwrap();
        hover_until_tip(&mut start, at.center());
        render_with_theme(
            &mut start,
            cove_theme(false),
            &out,
            &format!("315-start-{view:?}.png"),
        );
    }
}
