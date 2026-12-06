//! Tests through the real widget tree, plus the review images from the
//! same renderer at two physical pixels per logical point.
use super::*;

fn add_pdfs(app: &mut App, names: &[&str]) -> Vec<DocId> {
    let paths: Vec<_> = names
        .iter()
        .map(|name| {
            let path = app._dir.path().join(name);
            numbered_packet(&path, &[(612, 792); 12]);
            path
        })
        .collect();
    app.deliver(vec![
        Message::WindowFocused(app.id),
        Message::External(External::OpenPaths(paths.clone())),
    ]);
    app.settle(vec![]);
    finish(app);
    paths
        .iter()
        .map(|path| app.prev.tab_showing(path).unwrap())
        .collect()
}

fn select(app: &mut App, doc: DocId) {
    app.deliver(vec![Message::Strip(
        app.id,
        tabs::StripMessage::Select(doc),
    )]);
    app.settle(vec![]);
    finish(app);
}

#[test]
fn switching_and_closing_keep_each_tab_at_its_own_place() {
    ui::motion::set_reduced(true);
    let mut app = named_fixture(800.0, "First.pdf");
    let a = app.doc();
    let b = add_pdfs(&mut app, &["Second.pdf"])[0];
    let first_view_of_b = app.offset();
    select(&mut app, a);
    app.shortcut(Action::NotesSidebar);
    app.tell_pdf(PdfMessage::SearchChanged("unmatched note".into()));
    app.tell_pdf(PdfMessage::Zoom(prev::pdf::viewer::Zoom::To(1.7)));
    app.tell_pdf(PdfMessage::GoTo {
        page: 6,
        point: None,
    });
    finish(&mut app);
    let a_offset = app.offset();
    assert!(a_offset.y > 4000.0);
    assert_eq!(app.place().0, 6);
    let a_zoom = app.pdf().zoom();
    let a_sidebar = app.pdf().sidebar();
    assert_eq!(a_sidebar, Some(prev::pdf::window::Sidebar::Notes));
    select(&mut app, b);
    assert_eq!(app.offset(), first_view_of_b);
    assert_ne!(app.pdf().zoom(), a_zoom);
    assert_eq!(app.pdf().sidebar(), None);
    assert_eq!(app.pdf().viewer().unwrap().search.query, "");
    select(&mut app, a);
    assert_eq!(app.offset(), a_offset);
    assert_eq!(app.pdf().zoom(), a_zoom);
    assert_eq!(app.pdf().sidebar(), a_sidebar);
    assert_eq!(app.pdf().viewer().unwrap().search.query, "unmatched note");
    let from = app.scroller().0;
    app.deliver(vec![Message::Strip(app.id, tabs::StripMessage::Close(b))]);
    app.settle(vec![]);
    finish(&mut app);
    assert_eq!(app.prev.windows[&app.id].tabs.len(), 1);
    assert_eq!(app.offset(), a_offset);
    assert_eq!(app.scroller().0.y + tabs::HEIGHT, from.y);
    assert!(app.prev.tab(b).is_none());
}

#[test]
fn strip_wheel_scrolls_horizontally_and_press_selects_without_a_release() {
    ui::motion::set_reduced(true);
    let mut app = named_fixture(420.0, "First.pdf");
    let names: Vec<_> = (2..=12).map(|n| format!("Tab {n}.pdf")).collect();
    let b = add_pdfs(
        &mut app,
        &names.iter().map(String::as_str).collect::<Vec<_>>(),
    )[0];
    assert_eq!(app.doc(), b);
    let _ = reading_image(&mut app, false);
    let bounds = app.prev.windows[&app.id].strip.bounds.get().unwrap();
    app.pointer = mouse::Cursor::Available(iced::Point::new(191.0, bounds.y + 16.0));
    app.settle(vec![Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x: 0.0, y: -200.0 },
    })]);
    assert!(app.prev.windows[&app.id].strip.scroll >= 200.0);
    app.settle(vec![Event::Mouse(mouse::Event::ButtonPressed(
        mouse::Button::Left,
    ))]);
    assert_ne!(app.doc(), b);
}

#[test]
#[ignore = "writes the 15 Retina review PNGs"]
fn tab_previews() {
    let out = PathBuf::from(std::env::var_os("COVE_TAB_PREVIEWS").unwrap());
    std::fs::create_dir_all(&out).unwrap();
    ui::motion::set_reduced(true);
    ui::component::set_floating_bars(false);
    for font in ui::reading::fonts() {
        iced::advanced::graphics::text::font_system()
            .write()
            .unwrap()
            .load_font(font);
    }

    let mut app = named_fixture(800.0, "Exam 4 – Lee.pdf");
    let lee = app.doc();
    let other = add_pdfs(&mut app, &["Exam 4 – Park.pdf", "Field notes – Ruiz.pdf"]);
    select(&mut app, lee);
    for width in [420.0, 800.0, 1512.0] {
        app.frame(TITLE_BAR, Size::new(width, 700.0), false);
        finish(&mut app);
        for dark in [false, true] {
            capture(&mut app, dark, &out, "pdf-tabs");
        }
    }
    app.frame(0.0, FULL_SCREEN, true);
    finish(&mut app);
    for dark in [false, true] {
        capture(&mut app, dark, &out, "pdf-tabs-fullscreen");
    }

    app.frame(TITLE_BAR, Size::new(800.0, 700.0), false);
    let far = add_pdfs(
        &mut app,
        &["Very long field study review with a steady filename tail – Morgan.pdf"],
    )[0];
    select(&mut app, lee);
    let task = app.prev.with_pdf(other[0], |pdf| {
        pdf.update(pdf_window::Message::Edit(
            prev::pdf::viewer::editing::EditMessage::Agent(Box::new(save_tests::note(
                "Pending edit",
            ))),
        ))
    });
    // Enqueue the real engine edit and take the preview before delivering
    // its success and autosave. Its fixture is in a temporary folder.
    app.absorb(task);
    app.prev
        .pdf_mut(other[1])
        .unwrap()
        .mark_save_failed_for_rename();
    assert!(matches!(
        app.prev.save_state(other[0]),
        SaveState::Owed | SaveState::Saving
    ));
    assert_eq!(app.prev.save_state(other[1]), SaveState::Failed);
    assert_eq!(app.prev.save_state(far), SaveState::Saved);
    for dark in [false, true] {
        capture(&mut app, dark, &out, "pdf-tabs-badges");
    }

    let names = [
        "Exam 4 – Nguyen.pdf",
        "Exam 4 – Kim.pdf",
        "Exam 4 – Patel.pdf",
        "Exam 4 – Fox.pdf",
        "Exam 4 – Smith.pdf",
        "Exam 4 – Liu.pdf",
        "Exam 4 – Chen.pdf",
        "Exam 4 – Jones.pdf",
    ];
    let more = add_pdfs(&mut app, &names);
    app.frame(TITLE_BAR, Size::new(420.0, 700.0), false);
    // Scrolled to the middle tab: both edges are clipped and faded while the
    // active pill stays clear of both 20-pt fades.
    select(&mut app, more[2]);
    for dark in [false, true] {
        let name = if dark {
            "pdf-tabs-overflow-12-middle-420-dark.png"
        } else {
            "pdf-tabs-overflow-12-middle-420-light.png"
        };
        reading_image(&mut app, dark).save(out.join(name)).unwrap();
    }
    // Scrolled to the last tab: only the left edge is clipped, so no right fade.
    select(&mut app, *more.last().unwrap());
    for dark in [false, true] {
        let name = if dark {
            "pdf-tabs-overflow-12-420-dark.png"
        } else {
            "pdf-tabs-overflow-12-420-light.png"
        };
        reading_image(&mut app, dark).save(out.join(name)).unwrap();
    }

    let mut viewer = App::open_with(
        "Coastal survey.png",
        |path| {
            ::image::RgbaImage::from_pixel(120, 80, ::image::Rgba([102, 153, 138, 255]))
                .save(path)
                .unwrap()
        },
        |app, opening| {
            app.held = Some(Held::new());
            app.absorb(opening);
        },
    );
    let notes = viewer._dir.path().join("Survey notes.md");
    std::fs::write(&notes, "# Coastal survey\n\nField observations from the south ridge.\n\n## Transect A\n\nWe checked the shoreline at the morning low tide.\n\n- Water was clear across the first 20 metres.\n- Grass covered the dunes above the tide line.\n").unwrap();
    viewer.deliver(vec![
        Message::WindowFocused(viewer.id),
        Message::External(External::OpenPaths(vec![notes])),
    ]);
    viewer.frame(TITLE_BAR, Size::new(800.0, 700.0), false);
    viewer.deliver(vec![Message::ScaleFactor(viewer.id, 2.0)]);
    finish(&mut viewer);
    assert_eq!(viewer.prev.windows[&viewer.id].tabs.len(), 2);
    assert_eq!(viewer.prev.windows[&viewer.id].kind, Kind::Viewer);
    for dark in [false, true] {
        capture(&mut viewer, dark, &out, "viewer-tabs");
    }
    viewer.deliver(vec![Message::Perform(viewer.id, Action::Settings)]);
    reading_image(&mut viewer, false)
        .save(out.join("settings-general-tabs-light.png"))
        .unwrap();
}
