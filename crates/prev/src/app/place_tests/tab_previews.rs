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
fn background_tabs_keep_distinct_save_states_and_mixed_viewer_tabs() {
    ui::motion::set_reduced(true);
    let _floating = prev::ui::component::scoped_floating_bars(false);

    let mut app = named_fixture(800.0, "Exam 4 – Lee.pdf");
    let lee = app.doc();
    let other = add_pdfs(&mut app, &["Exam 4 – Park.pdf", "Field notes – Ruiz.pdf"]);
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
    std::fs::write(&notes, "# Coastal survey\n\nField observations.\n").unwrap();
    viewer.deliver(vec![
        Message::WindowFocused(viewer.id),
        Message::External(External::OpenPaths(vec![notes])),
    ]);
    viewer.frame(TITLE_BAR, Size::new(800.0, 700.0), false);
    finish(&mut viewer);
    assert_eq!(viewer.prev.windows[&viewer.id].tabs.len(), 2);
    assert_eq!(viewer.prev.windows[&viewer.id].kind, Kind::Viewer);
}
