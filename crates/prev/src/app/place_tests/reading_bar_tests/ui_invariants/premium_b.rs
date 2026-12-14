//! Premium pass B: clearer feedback and calmer popovers. Each test below
//! checks one item of `work/Premium pass B - clearer feedback and calmer
//! popovers (spec).md` on the real laid-out window or its drawn frames.

use super::*;
use prev::pdf::viewer::PdfMessage;

fn search_pdf(app: &mut App, query: &str) {
    app.deliver(vec![Message::Pdf(
        app.doc(),
        P::Viewer(PdfMessage::SearchChanged(query.into())),
    )]);
}

/// The windowed PDF bar is 54 points tall and its field is centred in it.
const FIELD_MIDDLE: f32 = 27.;

/// Whether a status line sits in the Search field, beside the typed word.
fn in_field(status: iced::Rectangle) -> bool {
    (status.center_y() - FIELD_MIDDLE).abs() <= 4.
}

/// Every message a click anywhere along the reading bar's middle line sends.
fn bar_clicks(app: &mut App) -> Vec<P> {
    let width = app.size.width;
    (0..(width as u32))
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

/// Item 1: a PDF search with a query always says what happened: "Searching…",
/// "No matches" or "1 of N", in 12 pt. Since the 8c15d49a check it says so
/// in the field beside the typed word, as it already did with tabs or the
/// Mark up row, rather than in a small box hanging under the field. With no
/// matches the arrows are gone, Clear stays, and the page stays put.
#[test]
fn ui_invariant_pdf_find_always_shows_its_status() {
    load_ui_fonts();
    let mut pdf = fixture(1000.);
    pdf.tell_pdf(PdfMessage::GoTo {
        page: 3,
        point: None,
    });
    finish(&mut pdf);
    let before = (pdf.offset(), pdf.place().0);

    // Searching: the query is set and the search has not finished yet.
    search_pdf(&mut pdf, "zzzzzzz");
    pdf.settle(vec![]);
    assert!(!pdf.pdf().viewer().unwrap().search.finished);
    let searching = label_bounds(&mut pdf, &prev::fl!("pdf-searching"))
        .expect("a running search shows \"Searching…\"");
    assert!(
        in_field(searching),
        "the status sits in the field: {searching:?}"
    );

    // No matches.
    finish(&mut pdf);
    let none = label_bounds(&mut pdf, "No matches").expect("an empty search says \"No matches\"");
    assert!(in_field(none), "the status sits in the field: {none:?}");
    assert!(
        (none.height - 15.).abs() <= 1.5,
        "the status is set at 12 points (line {:.1})",
        none.height
    );
    assert!(label_bounds(&mut pdf, "Not found").is_none());
    assert!(!has_step_arrows(&mut pdf), "no arrows with zero matches");
    assert!(
        bar_clicks(&mut pdf).iter().any(|m| matches!(m, P::ClearSearch)),
        "Clear stays with zero matches"
    );
    assert_eq!(
        (pdf.offset(), pdf.place().0),
        before,
        "a search with no matches leaves the page where it was"
    );

    // Matches (wish #212: from page 4, the nearest forward page containing "1"
    // is page 10, which is match 2 of 4; wish #211: step arrows show already at 1000 pt).
    search_pdf(&mut pdf, "1");
    finish(&mut pdf);
    let total = pdf.pdf().viewer().unwrap().search.matches.len();
    assert!(total > 0);
    let current = pdf.pdf().viewer().unwrap().search.current.unwrap() + 1;
    assert_eq!(current, 2, "from page 4, Find jumps forward to page 10 (2 of 4)");
    let status = prev::fl!("pdf-search-match", current = current, total = total);
    let found = label_bounds(&mut pdf, &status).unwrap_or_else(|| panic!("shows {status}"));
    assert!(in_field(found), "the count sits in the field: {found:?}");
    assert!(has_step_arrows(&mut pdf), "arrows show with matches at 1000 pt");

    // Clearing the query removes the status.
    pdf.deliver(vec![Message::Pdf(pdf.doc(), P::ClearSearch)]);
    pdf.settle(vec![]);
    assert!(label_bounds(&mut pdf, &status).is_none());
}

/// Everything a click at `at` sends, in any format.
fn click_messages(app: &mut App, at: iced::Point) -> Vec<Message> {
    app.pointer = mouse::Cursor::Available(at);
    let moved = app.pass(&[Event::Mouse(mouse::Event::CursorMoved { position: at })]);
    app.deliver(moved);
    app.pass(&[
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    ])
}

/// The Rename card's title and button are laid out, and the title is above
/// the button; returns the button's centre.
fn rename_card(app: &mut App, format: &str) -> iced::Point {
    let title = label_bounds(app, "Rename File")
        .unwrap_or_else(|| panic!("{format}: the card is titled \"Rename File\""));
    let button = label_bounds(app, "Rename")
        .unwrap_or_else(|| panic!("{format}: the card has a Rename button"));
    let reveal = label_bounds(app, "Show in Finder")
        .unwrap_or_else(|| panic!("{format}: the card keeps Show in Finder"));
    assert!(button.y > title.y + 28., "{format}: the buttons sit under the field");
    assert!(
        (reveal.center_y() - button.center_y()).abs() <= 1.,
        "{format}: Show in Finder and Rename share one row"
    );
    assert!(
        reveal.x < button.x,
        "{format}: Show in Finder is on the left, Rename on the right"
    );
    assert!(
        (title.height - 13. * 1.3).abs() <= 1.5,
        "{format}: the title is 13 points (line {:.1})",
        title.height
    );
    button.center()
}

/// Item 2: one Rename card in every format. Its Rename button does nothing
/// while the name is unchanged or empty, and renames once it differs.
#[test]
fn ui_invariant_rename_button_waits_for_a_new_name() {
    load_ui_fonts();
    let renames = |messages: &[Message]| {
        messages.iter().any(|m| {
            matches!(
                m,
                Message::Pdf(_, P::RenameSubmitted)
                    | Message::Image(_, I::ImageRename)
                    | Message::Markdown(_, M::Rename)
            )
        })
    };

    // Photo.
    let mut photo = photo_app(1040.);
    let doc = photo.doc();
    photo.deliver(vec![Message::Image(doc, I::Named(true))]);
    finish(&mut photo);
    let at = rename_card(&mut photo, "Photo");
    assert!(!renames(&click_messages(&mut photo, at)), "Photo: unchanged name");
    photo.deliver(vec![Message::Image(doc, I::ImageNamed("   ".into()))]);
    photo.settle(vec![]);
    assert!(!renames(&click_messages(&mut photo, at)), "Photo: empty name");
    photo.deliver(vec![Message::Image(doc, I::ImageNamed("bench notes.png".into()))]);
    photo.settle(vec![]);
    assert!(renames(&click_messages(&mut photo, at)), "Photo: a new name renames");

    // Markdown.
    let mut md = markdown_app(1040.);
    let doc = md.doc();
    md.deliver(vec![Message::Markdown(doc, M::Name(true))]);
    finish(&mut md);
    let at = rename_card(&mut md, "Markdown");
    assert!(!renames(&click_messages(&mut md, at)), "Markdown: unchanged name");
    md.deliver(vec![Message::Markdown(doc, M::RenameInput("Week 2.md".into()))]);
    md.settle(vec![]);
    assert!(renames(&click_messages(&mut md, at)), "Markdown: a new name renames");

    // PDF: typing replaces the selected base name.
    let mut pdf = fixture(1040.);
    let doc = pdf.doc();
    pdf.deliver(vec![Message::Pdf(doc, P::ToggleNamePopover)]);
    finish(&mut pdf);
    let at = rename_card(&mut pdf, "PDF");
    assert!(!renames(&click_messages(&mut pdf, at)), "PDF: unchanged name");
    pdf.deliver(vec![Message::Pdf(
        doc,
        P::NamePopoverAction(iced::widget::text_editor::Action::Edit(
            iced::widget::text_editor::Edit::Insert('Q'),
        )),
    )]);
    pdf.settle(vec![]);
    assert!(renames(&click_messages(&mut pdf, at)), "PDF: a new name renames");
}

/// Item 2: opening Rename selects the name before its extension.
#[test]
fn ui_invariant_rename_selects_the_base_name() {
    load_ui_fonts();
    let mut photo = photo_app(1040.);
    let doc = photo.doc();
    photo.deliver(vec![Message::Image(doc, I::Named(true))]);
    finish(&mut photo);
    // Typing replaces the selection: only ".png" survives.
    let typed = photo.pass(&[typed("x")]);
    assert!(
        typed
            .iter()
            .any(|m| matches!(m, Message::Image(_, I::ImageNamed(name)) if name == "x.png")),
        "typing over the selected base name keeps the extension: {typed:?}"
    );
}

/// Item 3: Eraser Options is two flat 42-point rows with a check on the
/// chosen eraser, then one switch row with wording that covers both erasers.
#[test]
fn ui_invariant_eraser_options_are_two_rows_and_a_switch() {
    load_ui_fonts();
    let mut pdf = fixture(1040.);
    let doc = pdf.doc();
    pdf.deliver(vec![
        Message::Pdf(doc, P::ToggleMarkupBar),
        Message::Pdf(
            doc,
            P::MarkupOption(
                prev_store::settings::MarkupItem::Eraser,
                pdf_window::Menu::EraserOptions,
                false,
            ),
        ),
    ]);
    pdf.settle(vec![]);
    let circle = label_bounds(&mut pdf, "Circle Eraser").expect("Circle Eraser row");
    let stroke = label_bounds(&mut pdf, "Stroke Eraser").expect("Stroke Eraser row");
    let circle_detail = label_bounds(&mut pdf, "Erase where you drag").expect("Circle detail");
    let stroke_detail = label_bounds(&mut pdf, "Erase whole strokes").expect("Stroke detail");
    let switch = label_bounds(&mut pdf, "Also erase highlights").expect("switch row");
    let switch_detail = label_bounds(&mut pdf, "When off, highlighted text is never erased.")
        .expect("switch detail");
    for old in [
        "Erase highlights",
        "Also erase highlighted text",
        "Removes a whole stroke at once",
        "Erases just the ink it touches",
    ] {
        assert!(label_bounds(&mut pdf, old).is_none(), "old wording {old:?} is gone");
    }
    // Rows, not side-by-side tiles: same left edge, one under the other,
    // 42 points apart (plus the 2-point gap between rows).
    assert!((circle.x - stroke.x).abs() <= 0.5, "{circle:?} {stroke:?}");
    let pitch = stroke.y - circle.y;
    assert!((pitch - 44.).abs() <= 1., "row pitch {pitch}");
    assert!((circle.height - 13. * 1.3).abs() <= 1.5, "13-point names");
    assert!((circle_detail.height - 11. * 1.3).abs() <= 1.5, "11-point details");
    assert!(circle_detail.y > circle.y && circle_detail.y < stroke.y);
    assert!(stroke_detail.y > stroke.y && stroke_detail.y < switch.y);
    assert!(switch_detail.y > switch.y);

    // Choosing a row still sets the eraser.
    let clicks = click_at(&mut pdf, stroke.center_x(), stroke.center_y());
    assert!(
        clicks
            .iter()
            .any(|m| format!("{m:?}").contains("EraserMode(Object)")),
        "clicking Stroke Eraser chooses it: {clicks:?}"
    );
}

/// Item 4: the Notes sidebar has one utility row, "All Markup (n)" and a "…"
/// button. Delete All is only in that button's Markup Actions menu (last,
/// after New Folder… and a divider), and choosing it still goes through the
/// same confirmation, so nothing is removed without one.
#[test]
fn ui_invariant_notes_sidebar_keeps_delete_all_in_markup_actions() {
    load_ui_fonts();
    let mut app = super::super::cove_05_pkg_a::notes();
    let doc = app.doc();
    let notes_before = app.pdf().viewer().unwrap().edits_sent();
    let labels: Vec<String> = laid_out_labels(&mut app).into_iter().map(|(t, _)| t).collect();
    let count = labels
        .iter()
        .find(|t| t.starts_with("All Markup ("))
        .unwrap_or_else(|| panic!("the filter shows \"All Markup (n)\": {labels:?}"))
        .clone();
    for gone in ["Clear All…", "Delete All…", "New Folder…"] {
        assert!(!labels.iter().any(|t| t == gone), "{gone} is not on view");
    }
    assert!(
        !labels.iter().any(|t| t.ends_with(" items") || t.ends_with(" item")),
        "the separate item-count row is gone: {labels:?}"
    );
    let filter = label_bounds(&mut app, &count).unwrap();
    assert!((filter.height - 12. * 1.3).abs() <= 1.5, "12-point filter label");

    // The "…" button at the end of the same row opens Markup Actions.
    let row_y = filter.center_y();
    let open = (0..400)
        .rev()
        .step_by(2)
        .find(|&x| {
            click_at(&mut app, x as f32, row_y)
                .iter()
                .any(|m| matches!(m, P::NoteActions(true)))
        })
        .expect("a Markup Actions button on the filter's row");
    assert!(open as f32 > filter.x + filter.width, "the button is right of the filter");
    app.deliver(vec![Message::Pdf(doc, P::NoteActions(true))]);
    app.settle(vec![]);
    let new_folder = label_bounds(&mut app, "New Folder…").expect("New Folder… in the menu");
    let delete = label_bounds(&mut app, "Delete All…").expect("Delete All… in the menu");
    assert!(delete.y > new_folder.y + 28., "Delete All… is last, after a divider");
    let chose = click_at(&mut app, delete.center_x(), delete.center_y());
    assert!(
        chose.iter().any(|m| matches!(m, P::ClearNotes)),
        "Delete All… asks to clear the notes: {chose:?}"
    );
    // The confirmation cannot be answered here, so nothing may be removed.
    app.deliver(vec![Message::Pdf(doc, P::ClearNotes)]);
    finish(&mut app);
    assert_eq!(app.pdf().viewer().unwrap().edits_sent(), notes_before);
    assert!(label_bounds(&mut app, &count).is_some(), "every note is still listed");
    assert!(
        label_bounds(&mut app, "Delete All…").is_none(),
        "choosing closes the menu"
    );
}

/// The Background choices a picture window's More menu lists, top to bottom.
fn background_menu(app: &mut App) -> Vec<String> {
    toolbar_click_label(app, "Canvas Backdrop");
    let labels = laid_out_labels(app);
    let heading = labels
        .iter()
        .find(|(t, _)| t == "Canvas Backdrop")
        .map(|(_, r)| *r)
        .expect("a Canvas Backdrop heading in More");
    let mut names: Vec<(String, Rectangle)> = labels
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

/// Item 5: Photo and SVG name their backgrounds the same way, "Warm",
/// "White", "Dark" and "Checkerboard", under "Background"; the pixel grid
/// says when it shows so it is not taken for the checkerboard.
#[test]
fn ui_invariant_photo_and_svg_share_background_names() {
    load_ui_fonts();
    let expected = ["Warm", "White", "Dark", "Checkerboard"];

    let mut photo = photo_app(1040.);
    photo.deliver(vec![Message::Image(photo.doc(), I::ToggleOverflow)]);
    photo.settle(vec![]);
    assert_eq!(background_menu(&mut photo), expected, "Photo");

    // A narrow SVG window moves its Background strip into More.
    let mut svg = svg_app(1040.);
    svg.frame(TITLE_BAR, Size::new(430., 700.), false);
    svg.settle(vec![]);
    svg.deliver(vec![Message::Image(svg.doc(), I::ToggleOverflow)]);
    svg.settle(vec![]);
    assert_eq!(background_menu(&mut svg), expected, "SVG");

    assert_eq!(prev::fl!("reading-pixel-grid"), "Pixel Grid (600% and above)");
    for (key, tip) in [
        (prev::fl!("reading-backdrop-warm-tip"), "Warm background"),
        (prev::fl!("reading-backdrop-light-tip"), "White background"),
        (prev::fl!("reading-backdrop-dark-tip"), "Dark background"),
        (prev::fl!("reading-backdrop-check-tip"), "Checkerboard background"),
    ] {
        assert_eq!(key, tip);
    }
}

/// Item 6: the active adjustable tool's hover help names its setting and
/// how to change it, e.g. "Pen · 2 pt · click again for options".
#[test]
fn ui_invariant_active_markup_tool_help_names_its_setting() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    let mut pdf = fixture(1040.);
    let doc = pdf.doc();
    pdf.deliver(vec![Message::Pdf(doc, P::ToggleMarkupBar)]);
    pdf.settle(vec![]);
    let pen = label_bounds(&mut pdf, &prev::fl!("reading-pen")).expect("Pen on the markup bar");
    // Choose the Pen, leave it, then rest on it again.
    toolbar_click(&mut pdf, pen.center());
    let away = iced::Point::new(500., 400.);
    pdf.pointer = mouse::Cursor::Available(away);
    let left = pdf.pass(&[Event::Mouse(mouse::Event::CursorMoved { position: away })]);
    pdf.deliver(left);
    let width = pdf.pdf().viewer().unwrap().edit.pen_style().line_width;
    super::premium_audit::hover_until_tip(&mut pdf, pen.center());
    let expected = prev::fl!(
        "markup-adjust-tip",
        tool = prev::fl!("reading-pen"),
        setting = format!("{} pt", width.round() as i32)
    );
    let labels = laid_out_labels(&mut pdf);
    assert!(
        labels.iter().any(|(t, _)| *t == expected),
        "the Pen's help reads {expected:?}: {:?}",
        labels.iter().map(|(t, _)| t).collect::<Vec<_>>()
    );
}

/// Section 7: Start focuses its filter by itself whenever its window is
/// active, so typing filters at once. That automatic focus keeps the 1 pt
/// outline; the 2 pt ring appears only after a click into the field, typing
/// or ⌘F, and goes again when the field loses focus.
#[test]
fn ui_invariant_start_ring_waits_for_the_person() {
    use super::premium_a::{color_box, image_of, rgb, ring_pixels};
    ui::motion::set_reduced(true);
    for dark in [false, true] {
        let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true);
        let mut start = start_app(960., true);
        let id = start.id;
        let field = rgb(ui::reading::field(&theme));
        let img = image_of(&mut start, &theme);
        let well = color_box(
            &img,
            field,
            Rectangle::new(iced::Point::new(150., 20.), Size::new(660., 14.)),
            4,
        )
        .expect("Start's search well on the bar");
        let band = Rectangle::new(
            iced::Point::new(well.x + 16., 9.),
            Size::new(well.width - 32., 7.),
        );
        let state = |app: &App| match &app.prev.windows[&id].active_tab().content {
            Content::Start(s) => (s.search_focused, s.search_engaged),
            Content::Document(_) => unreachable!(),
        };

        // The window comes forward: Start focuses its filter by itself.
        let auto = start.prev.focus_start(id, false);
        start.absorb(auto);
        start.settle(vec![]);
        assert_eq!(state(&start), (true, false), "dark {dark}: focused automatically");
        let at_rest = image_of(&mut start, &theme);
        assert_eq!(
            ring_pixels(&at_rest, band),
            0,
            "dark {dark}: automatic focus keeps the 1 pt outline"
        );

        // A click into the field.
        toolbar_click(&mut start, iced::Point::new(well.center_x(), 27.));
        assert_eq!(state(&start), (true, true));
        assert!(
            ring_pixels(&image_of(&mut start, &theme), band) > 20,
            "dark {dark}: clicking into the filter shows the 2 pt ring"
        );

        // Clicking away drops focus and the ring; coming back by itself
        // keeps it quiet again.
        toolbar_click(&mut start, iced::Point::new(20., 400.));
        let auto = start.prev.focus_start(id, false);
        start.absorb(auto);
        start.settle(vec![]);
        assert_eq!(state(&start), (true, false));
        assert_eq!(ring_pixels(&image_of(&mut start, &theme), band), 0);

        // Typing.
        type_text_in_app(&mut start, "La");
        assert_eq!(state(&start), (true, true));
        assert!(
            ring_pixels(&image_of(&mut start, &theme), band) > 20,
            "dark {dark}: typing shows the ring"
        );

        // ⌘F (what Start's Find shortcut runs), from a field without focus.
        toolbar_click(&mut start, iced::Point::new(20., 400.));
        let find = start.prev.find_on_start(id);
        start.absorb(find);
        start.settle(vec![]);
        assert_eq!(state(&start), (true, true), "dark {dark}: ⌘F engages the filter");
        assert!(ring_pixels(&image_of(&mut start, &theme), band) > 20);
    }
}

/// Section 7: a web app's detail in Share settings is one short line, so it
/// fits the fixed 40-point row that drag-to-reorder depends on.
#[test]
fn ui_invariant_share_web_app_detail_is_one_line() {
    load_ui_fonts();
    let detail = prev::fl!("settings-share-web-short");
    assert!(detail.chars().count() < 48, "{detail:?} is under 48 characters");
    let mut pdf = fixture(1000.);
    pdf.prev.focused = Some(pdf.id);
    pdf.deliver(vec![Message::External(crate::External::Share(
        prev::share_macos::Event::Customize,
    ))]);
    pdf.settle(vec![]);
    pdf.prev.share_customizer_entries.push(prev::share_macos::ShareEntry {
        id: "Gradebook".into(),
        label: "Gradebook".into(),
        sf_symbol: None,
        app_path: None,
        kind: Some(prev::share_macos::AppKind::Web),
        present: true,
    });
    pdf.settle(vec![]);
    let name = label_bounds(&mut pdf, "Gradebook").expect("the web app's row");
    let line = label_bounds(&mut pdf, &detail).expect("its detail");
    assert!(
        line.height <= 12. * 1.3 + 1.,
        "the detail fits on one line ({:.1} points tall)",
        line.height
    );
    assert!(
        line.y + line.height - name.y <= 40.,
        "name and detail fit the 40-point row"
    );
}

