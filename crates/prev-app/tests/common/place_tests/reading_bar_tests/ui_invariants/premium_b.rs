//! Premium pass B: inline Find status, unified Rename card, Eraser Options
//! rows, Notes Markup Actions, Photo/SVG background names, active tool hover
//! help, Start quiet-focus ring, and Share settings rows & arrow reorder.

use super::*;
use prev::pdf::viewer::PdfMessage;

const FIELD_MIDDLE: f32 = 27.;

fn in_field(status: iced::Rectangle) -> bool {
    (status.center_y() - FIELD_MIDDLE).abs() <= 4.
}

fn bar_clicks(app: &mut App) -> Vec<P> {
    (0..(app.size.width as u32))
        .step_by(3)
        .flat_map(|x| click_at(app, x as f32, 27.))
        .collect()
}

fn has_step_arrows(app: &mut App) -> bool {
    bar_clicks(app).iter().any(|m| {
        matches!(
            m,
            P::Viewer(PdfMessage::NextMatch | PdfMessage::PreviousMatch)
        )
    })
}

fn click_messages(app: &mut App, at: iced::Point) -> Vec<Message> {
    app.pointer = mouse::Cursor::Available(at);
    let moved = app.pass(&[Event::Mouse(mouse::Event::CursorMoved { position: at })]);
    app.deliver(moved);
    app.pass(&[
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    ])
}

/// Every format's Rename card is one line with no heading: the name field,
/// then Show in Finder. Rename appears inside the field once the name changes.
fn rename_card(app: &mut App, format: &str) -> Option<iced::Point> {
    assert!(label_bounds(app, "Rename File").is_none(), "{format}");
    let reveal = label_bounds(app, "Show in Finder").expect(format);
    let field = text_inputs(app)
        .into_iter()
        .find(|f| (f.center_y() - reveal.center_y()).abs() <= 1.5)
        .unwrap_or_else(|| panic!("{format}: no name field level with {reveal:?}"));
    assert!(
        field.height < 32. && field.x + field.width < reveal.x,
        "{format}: {field:?}"
    );
    label_bounds(app, "Rename").map(|button| {
        assert!(
            (button.center_y() - reveal.center_y()).abs() <= 1.
                && button.x > field.x + field.width
                && button.x + button.width < reveal.x,
            "{format}: {field:?} {button:?} {reveal:?}"
        );
        button.center()
    })
}

fn background_menu(app: &mut App) -> Vec<String> {
    toolbar_click_label(app, "Canvas Backdrop");
    let labels = laid_out_labels(app);
    let heading = labels
        .iter()
        .find(|(t, _)| t == "Canvas Backdrop")
        .unwrap()
        .1;
    let mut names: Vec<_> = labels
        .into_iter()
        .filter(|(t, r)| {
            ["Warm", "White", "Dark", "Checkerboard", "Light", "Check"].contains(&t.as_str())
                && r.x + r.width < heading.x
                && (r.y - heading.y).abs() < 160.
        })
        .collect();
    names.sort_by(|a, b| a.1.y.total_cmp(&b.1.y));
    names.into_iter().map(|(t, _)| t).collect()
}

#[test]
fn ui_invariant_pdf_find_status_and_rename_cards() {
    load_ui_fonts();

    // 1. Inline Find status ("Searching…", "No matches", "2 of N", Clear).
    let mut pdf = fixture(1000.);
    pdf.tell_pdf(PdfMessage::GoTo {
        page: 3,
        point: None,
    });
    finish(&mut pdf);
    let before = (pdf.offset(), pdf.place().0);
    pdf.deliver(vec![Message::Pdf(
        pdf.doc(),
        P::Viewer(PdfMessage::SearchChanged("zzzzzzz".into())),
    )]);
    pdf.settle(vec![]);
    assert!(!pdf.viewer().search.finished);
    assert!(in_field(
        label_bounds(&mut pdf, &prev::fl!("pdf-searching")).unwrap()
    ));
    finish(&mut pdf);
    let none = label_bounds(&mut pdf, "No matches").unwrap();
    assert!(
        in_field(none)
            && (none.height - 15.).abs() <= 1.5
            && label_bounds(&mut pdf, "Not found").is_none()
    );
    assert!(
        !has_step_arrows(&mut pdf)
            && bar_clicks(&mut pdf)
                .iter()
                .any(|m| matches!(m, P::ClearSearch))
    );
    assert_eq!((pdf.offset(), pdf.place().0), before);

    pdf.deliver(vec![Message::Pdf(
        pdf.doc(),
        P::Viewer(PdfMessage::SearchChanged("1".into())),
    )]);
    finish(&mut pdf);
    let total = pdf.viewer().search.matches.len();
    let current = pdf.viewer().search.current.unwrap() + 1;
    assert!(total > 0 && current == 2);
    let status = prev::fl!("pdf-search-match", current = current, total = total);
    assert!(in_field(label_bounds(&mut pdf, &status).unwrap()) && has_step_arrows(&mut pdf));
    pdf.send_pdf(P::ClearSearch);
    assert!(label_bounds(&mut pdf, &status).is_none());

    // 2. Rename button waits for a new non-empty name across Photo, Markdown, PDF, and selects base name.
    let renames = |msgs: &[Message]| {
        msgs.iter().any(|m| {
            matches!(
                m,
                Message::Pdf(_, P::RenameSubmitted)
                    | Message::Image(_, I::ImageRename)
                    | Message::Markdown(_, M::Rename)
            )
        })
    };
    for (mut photo, format, renamed) in [
        (photo_app(1040.), "Photo", "bench notes.png"),
        (svg_app(1040.), "SVG", "bench notes.svg"),
    ] {
        photo.send_image(I::Named(true));
        finish(&mut photo);
        assert_eq!(rename_card(&mut photo, format), None);
        photo.send_image(I::ImageNamed("   ".into()));
        assert_eq!(rename_card(&mut photo, format), None);
        photo.send_image(I::ImageNamed(renamed.into()));
        let at = rename_card(&mut photo, format).expect(format);
        assert!(renames(&click_messages(&mut photo, at)));
    }

    let mut photo_sel = photo_app(1040.);
    photo_sel.send_image(I::Named(true));
    finish(&mut photo_sel);
    assert!(
        photo_sel
            .pass(&[typed("x")])
            .iter()
            .any(|m| matches!(m, Message::Image(_, I::ImageNamed(n)) if n == "x.png"))
    );

    let mut md = markdown_app(1040.);
    md.send_markdown(M::Name(true));
    finish(&mut md);
    assert_eq!(rename_card(&mut md, "Markdown"), None);
    md.send_markdown(M::RenameInput("Week 2.md".into()));
    let at = rename_card(&mut md, "Markdown").unwrap();
    assert!(renames(&click_messages(&mut md, at)));

    let mut pdf = fixture(1040.);
    pdf.send_pdf(P::ToggleNamePopover);
    finish(&mut pdf);
    assert_eq!(rename_card(&mut pdf, "PDF"), None);
    // A pasted line break never makes a PDF's name two lines.
    pdf.send_pdf(P::NamePopoverInput("Q\nCoastal survey.pdf".into()));
    assert_eq!(
        pdf.pdf().name_popover_text().as_deref(),
        Some("QCoastal survey.pdf")
    );
    let at = rename_card(&mut pdf, "PDF").unwrap();
    assert!(renames(&click_messages(&mut pdf, at)));
}

#[test]
fn ui_invariant_eraser_notes_backgrounds_and_pen_help() {
    load_ui_fonts();
    ui::motion::set_reduced(true);

    // 1. Eraser Options: two 42pt rows + switch row.
    let mut pdf = fixture(1040.);
    pdf.send_pdf_batch(vec![
        P::ToggleMarkupBar,
        P::MarkupOption(
            prev_store::settings::MarkupItem::Eraser,
            pdf_window::Menu::EraserOptions,
            false,
        ),
    ]);
    let circle = label_bounds(&mut pdf, "Circle Eraser").unwrap();
    let stroke = label_bounds(&mut pdf, "Stroke Eraser").unwrap();
    let circle_detail = label_bounds(&mut pdf, "Erase where you drag").unwrap();
    let stroke_detail = label_bounds(&mut pdf, "Erase whole strokes").unwrap();
    let switch = label_bounds(&mut pdf, "Also erase highlights").unwrap();
    let switch_detail =
        label_bounds(&mut pdf, "When off, highlighted text is never erased.").unwrap();
    for old in [
        "Erase highlights",
        "Also erase highlighted text",
        "Removes a whole stroke at once",
        "Erases just the ink it touches",
    ] {
        assert!(label_bounds(&mut pdf, old).is_none());
    }
    assert!((circle.x - stroke.x).abs() <= 0.5 && (stroke.y - circle.y - 44.).abs() <= 1.);
    assert!(
        (circle.height - 13. * 1.3).abs() <= 1.5 && (circle_detail.height - 11. * 1.3).abs() <= 1.5
    );
    assert!(
        circle_detail.y > circle.y
            && circle_detail.y < stroke.y
            && stroke_detail.y > stroke.y
            && stroke_detail.y < switch.y
            && switch_detail.y > switch.y
    );
    assert!(
        click_at(&mut pdf, stroke.center_x(), stroke.center_y())
            .iter()
            .any(|m| format!("{m:?}").contains("EraserMode(Object)"))
    );

    // 2. Notes sidebar Markup Actions keeps Delete All behind confirmation.
    let mut app = super::super::cove_05_pkg_a::notes();
    let notes_before = app.viewer().edits_sent();
    let labels: Vec<_> = laid_out_labels(&mut app)
        .into_iter()
        .map(|(t, _)| t)
        .collect();
    let count = labels
        .iter()
        .find(|t| t.starts_with("All Markup ("))
        .unwrap()
        .clone();
    assert!(
        ["Clear All…", "Delete All…", "New Folder…"]
            .iter()
            .all(|g| !labels.iter().any(|t| t == g))
    );
    assert!(
        !labels
            .iter()
            .any(|t| t.ends_with(" items") || t.ends_with(" item"))
    );
    let filter = label_bounds(&mut app, &count).unwrap();
    assert!((filter.height - 12. * 1.3).abs() <= 1.5);
    let open_x = (0..400)
        .rev()
        .step_by(2)
        .find(|&x| {
            click_at(&mut app, x as f32, filter.center_y())
                .iter()
                .any(|m| matches!(m, P::NoteActions(true)))
        })
        .unwrap();
    assert!(open_x as f32 > filter.x + filter.width);
    app.send_pdf(P::NoteActions(true));
    let (new_folder, delete) = (
        label_bounds(&mut app, "New Folder…").unwrap(),
        label_bounds(&mut app, "Delete All…").unwrap(),
    );
    assert!(delete.y > new_folder.y + 28.);
    assert!(
        click_at(&mut app, delete.center_x(), delete.center_y())
            .iter()
            .any(|m| matches!(m, P::ClearNotes))
    );
    app.send_pdf(P::ClearNotes);
    finish(&mut app);
    assert!(
        app.viewer().edits_sent() == notes_before
            && label_bounds(&mut app, &count).is_some()
            && label_bounds(&mut app, "Delete All…").is_none()
    );

    // 3. Photo and SVG share Canvas Backdrop names and pixel-grid wording.
    let expected = ["Warm", "White", "Dark", "Checkerboard"];
    let mut photo = photo_app(1040.);
    photo.send_image(I::ToggleOverflow);
    assert_eq!(background_menu(&mut photo), expected);
    let mut svg = svg_app(1040.);
    svg.frame(TITLE_BAR, Size::new(430., 700.), false);
    svg.settle(vec![]);
    svg.send_image(I::ToggleOverflow);
    assert_eq!(background_menu(&mut svg), expected);
    assert_eq!(
        prev::fl!("reading-pixel-grid"),
        "Pixel Grid (600% and above)"
    );
    for (got, want) in [
        (prev::fl!("reading-backdrop-warm-tip"), "Warm background"),
        (prev::fl!("reading-backdrop-light-tip"), "White background"),
        (prev::fl!("reading-backdrop-dark-tip"), "Dark background"),
        (
            prev::fl!("reading-backdrop-check-tip"),
            "Checkerboard background",
        ),
    ] {
        assert_eq!(got, want);
    }

    // 4. Active Pen hover help names its stroke width and adjustment cue.
    let mut pen_pdf = fixture(1040.);
    pen_pdf.send_pdf(P::ToggleMarkupBar);
    let pen = label_bounds(&mut pen_pdf, &prev::fl!("reading-pen")).unwrap();
    toolbar_click(&mut pen_pdf, pen.center());
    move_pointer(&mut pen_pdf, iced::Point::new(500., 400.));
    let width = pen_pdf.viewer().edit.pen_style().line_width;
    hover_until_tip(&mut pen_pdf, pen.center());
    let want = prev::fl!(
        "markup-adjust-tip",
        tool = prev::fl!("reading-pen"),
        setting = format!("{} pt", width.round() as i32)
    );
    assert!(
        laid_out_labels(&mut pen_pdf)
            .iter()
            .any(|(t, _)| *t == want),
        "expected {want:?}"
    );
}

#[test]
fn ui_invariant_share_settings_rows_and_arrows() {
    load_ui_fonts();
    ui::motion::set_reduced(true);

    // Web app detail fits one line inside 40pt row; Up/Down arrows save only valid moves.
    let detail = prev::fl!("settings-share-web-short");
    assert!(detail.chars().count() < 48);
    let mut app = fixture(1000.);
    let prefs = app._dir.path().join("share-settings.toml");
    app.prev.settings_path = Some(prefs.clone());
    app.prev.focused = Some(app.id);
    app.send(Message::External(crate::External::Share(
        prev::share_macos::Event::Customize,
    )));
    app.prev
        .share_customizer_entries
        .push(prev::share_macos::ShareEntry {
            id: "Gradebook".into(),
            label: "Gradebook".into(),
            sf_symbol: None,
            app_path: None,
            kind: Some(prev::share_macos::AppKind::Web),
            present: true,
        });
    app.settle(vec![]);
    let (name, line) = (
        label_bounds(&mut app, "Gradebook").unwrap(),
        label_bounds(&mut app, &detail).unwrap(),
    );
    assert!(line.height <= 12. * 1.3 + 1. && line.y + line.height - name.y <= 40.);
    app.prev.share_customizer_entries.pop();
    app.settle(vec![]);

    let click = |a: &mut App, label, offset| {
        let y = label_bounds(a, label).unwrap().center_y();
        toolbar_click(a, iced::Point::new(a.size.width / 2. + offset, y));
    };
    let (up, down) = (76., 110.);
    click(&mut app, "AirDrop", up);
    click(&mut app, "Messages", down);
    assert!(!prefs.exists());
    let saved = |app: &mut App| {
        app.prev.drain_preferences();
        prev_store::settings::Settings::load_from(&prefs)
            .unwrap()
            .share_order
    };
    click(&mut app, "AirDrop", down);
    assert_eq!(saved(&mut app), ["mail", "airdrop", "messages"]);
    click(&mut app, "AirDrop", up);
    assert_eq!(saved(&mut app), ["airdrop", "mail", "messages"]);
    app.prev.share_customizer_entries.clear();
    app.settle(vec![]);
    click(&mut app, "Mail", up);
    assert_eq!(saved(&mut app), ["mail", "airdrop", "messages"]);
}

#[test]
fn ui_invariant_customize_share_draws_its_first_frame() {
    use iced::advanced::Renderer as _;
    let mut app = fixture(1000.);
    app.prev.focused = Some(app.id);
    let opening = app.prev.update(Message::External(crate::External::Share(
        prev::share_macos::Event::Customize,
    )));
    app.absorb(opening);
    let sheet = app.prev.view(app.id);
    let cache = app.cache.take().unwrap();
    let mut ui = UserInterface::build(sheet, app.size, cache, &mut app.renderer);
    let drawn = iced::advanced::renderer::Style {
        text_color: iced::Color::BLACK,
    };
    app.renderer.reset(Rectangle::with_size(app.size));
    ui.draw(&mut app.renderer, &Theme::Light, &drawn, app.pointer);
    app.cache = Some(ui.into_cache());
    assert!(label_bounds(&mut app, "AirDrop").is_some());
}

#[test]
fn ui_invariant_share_rows_drag_into_another_order() {
    use iced::keyboard::key::Named;
    load_ui_fonts();
    ui::motion::set_reduced(true);
    let mut app = fixture(1000.);
    app.prev.focused = Some(app.id);
    app.send(Message::External(crate::External::Share(
        prev::share_macos::Event::Customize,
    )));
    app.settle(vec![]);
    let order = |app: &App| -> Vec<String> {
        let rows = &app.prev.share_customizer_entries;
        rows.iter().map(|row| row.id.clone()).collect()
    };
    let icon = |app: &mut App, name| {
        let label = label_bounds(app, name).unwrap();
        iced::Point::new(label.x - 18., label.center_y())
    };
    let (top, last) = (icon(&mut app, "AirDrop"), icon(&mut app, "Messages"));
    toolbar_click(&mut app, top);
    assert_eq!(order(&app), ["airdrop", "mail", "messages"], "a click");
    assert!(app.prev.settings.share_order.is_empty());

    begin_toolbar_drag(&mut app, top, last);
    assert_eq!(order(&app), ["airdrop", "mail", "messages"], "still held");
    app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    app.settle(vec![]);
    assert_eq!(
        app.prev.settings.share_order,
        ["mail", "messages", "airdrop"]
    );
    assert_eq!(
        icon(&mut app, "AirDrop"),
        last,
        "the row lands in its place"
    );

    let name = label_bounds(&mut app, "AirDrop").unwrap().center();
    drag_mouse(&mut app, name, iced::Point::new(name.x, top.y));
    app.settle(vec![]);
    assert_eq!(
        app.prev.settings.share_order,
        ["airdrop", "mail", "messages"]
    );

    begin_toolbar_drag(&mut app, top, last);
    app.settle(vec![named_key(Named::Escape)]);
    app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    assert_eq!(
        app.prev.settings.share_order,
        ["airdrop", "mail", "messages"]
    );
    assert!(app.window().share_customizer_open);

    for i in 0..14 {
        app.prev
            .share_customizer_entries
            .push(prev::share_macos::ShareEntry {
                id: format!("app-{i}"),
                label: format!("App {i}"),
                sf_symbol: None,
                app_path: None,
                kind: None,
                present: true,
            });
    }
    app.settle(vec![]);
    let done = label_bounds(&mut app, "Done").unwrap();
    assert!(done.height > 10. && done.y + done.height < 630., "{done:?}");
    let bottom = done.y - 30.;
    let start = icon(&mut app, "AirDrop");
    begin_toolbar_drag(&mut app, start, start + iced::Vector::new(0., 60.));
    let position = iced::Point::new(start.x, bottom);
    app.pointer = mouse::Cursor::Available(position);
    let began = Instant::now();
    for frame in 0..120 {
        let messages = app.pass(&[
            Event::Mouse(mouse::Event::CursorMoved { position }),
            Event::Window(window::Event::RedrawRequested(
                began + Duration::from_millis(16 * frame),
            )),
        ]);
        app.deliver(messages);
    }
    app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    app.settle(vec![]);
    assert_eq!(app.prev.settings.share_order.last().unwrap(), "airdrop");
}
