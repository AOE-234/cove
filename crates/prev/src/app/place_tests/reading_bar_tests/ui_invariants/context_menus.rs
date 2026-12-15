//! Wish #281: "this is the ugliest menu i have ever seen in my life."
//!
//! A right-click in a PDF opened AppKit's plain menu: twenty-two rows of
//! text with no icons or shortcuts, the page's zoom, history, rotation and
//! printing piled onto a text selection. These checks right-click the real
//! window, as a person does, and look at the Cove menu that opens: what it
//! offers for the spot clicked, that its commands reach the page, that it
//! stays inside the window, keeps a visible arrow pointer, reads clearly in
//! light and dark, and closes on Escape, a click beside it or leaving the
//! window, during and after its fade.

use super::*;
use prev::pdf::markup::Tool;
use prev::pdf::viewer::editing::EditMessage;
use prev::pdf::window::laser::Event as Laser;
use pdf_window::Sidebar;

/// A one-page handout with a heading and a paragraph of real text.
fn handout() -> Vec<u8> {
    use pdf_fixtures::{assemble_pdf, stream_object};
    assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] /MediaBox [0 0 612 792] /Resources << /Font << /F 5 0 R /B 6 0 R >> >> >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /Contents 7 0 R >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /Contents 8 0 R >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>".to_vec(),
        stream_object("", br#"
            .11 .13 .16 rg BT /B 22 Tf 72 720 Td (Renal Physiology) Tj ET
            BT /F 14 Tf 72 680 Td (The nephrons, and both kidneys combined, filter) Tj ET
            BT /F 14 Tf 72 660 Td (electrolytes, organic solutes and acids each day.) Tj ET
            BT /F 14 Tf 72 620 Td (Aldosterone regulates sodium reabsorption.) Tj ET
        "#),
        stream_object("", br#"
            .11 .13 .16 rg BT /B 22 Tf 72 720 Td (Review) Tj ET
        "#),
    ])
}

pub(super) fn handout_app(width: f32, height: f32) -> App {
    let bytes = handout();
    let mut app = pdf_fixture_with(width, "Renal handout.pdf", |path| {
        std::fs::write(path, &bytes).unwrap()
    });
    if height != 700. {
        app.frame(TITLE_BAR, Size::new(width, height), false);
    }
    let started = Instant::now();
    while !app.pdf().viewer().unwrap().texts.contains_key(&0) {
        assert!(started.elapsed() < Duration::from_secs(30), "first page text");
        finish(&mut app);
    }
    app
}

/// A right-click at `at`, as the mouse sends it.
fn right_click(app: &mut App, at: iced::Point) {
    move_pointer(app, at);
    app.mouse(mouse::Event::ButtonPressed(mouse::Button::Right));
    app.mouse(mouse::Event::ButtonReleased(mouse::Button::Right));
    if app.held.is_some() {
        finish(app);
    }
    app.settle(vec![]);
}

/// A word of the paragraph, in window points: "kidneys" on its first line.
fn word(app: &mut App) -> iced::Point {
    reading_point(app, 228., 107.)
}

/// A spot on the page with nothing on it.
fn blank(app: &mut App) -> iced::Point {
    reading_point(app, 420., 250.)
}

/// Selects the paragraph's first two lines with a drag, as the user did.
fn select_paragraph(app: &mut App) {
    let start = reading_point(app, 150., 107.);
    let end = reading_point(app, 300., 127.);
    move_pointer(app, start);
    app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    move_pointer(app, end);
    app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    app.settle(vec![]);
    assert!(
        app.pdf().viewer().unwrap().selected_text().is_some_and(|t| t.contains("kidneys")),
        "the drag selects the paragraph"
    );
}

fn shown(app: &mut App, label: &str) -> bool {
    label_bounds(app, label).is_some()
}

fn look_up_label(app: &mut App) -> Option<String> {
    laid_out_labels(app)
        .into_iter()
        .map(|(text, _)| text)
        .find(|text| text.starts_with("Look Up “"))
}

const PAGE_ONLY: [&str; 9] = [
    "Zoom In",
    "Zoom Out",
    "Back",
    "Forward",
    "Rotate Left",
    "Rotate Right",
    "Print…",
    "Add Note",
    "Recognize Text on This Page",
];

#[test]
fn ui_invariant_pdf_right_click_on_a_selection_or_word_opens_its_own_short_menu() {
    load_ui_fonts();
    for scene in ["selection", "word"] {
        let mut app = handout_app(1100., 700.);
        let at = if scene == "selection" {
            select_paragraph(&mut app);
            reading_point(&mut app, 200., 107.)
        } else {
            word(&mut app)
        };
        right_click(&mut app, at);
        assert!(app.pdf().context_open(), "{scene}: a Cove menu opens");
        for label in ["Copy", "Search with Google", "Highlight", "Underline", "Strikethrough"] {
            assert!(shown(&mut app, label), "{scene}: {label} is offered");
        }
        let look_up = look_up_label(&mut app).unwrap_or_else(|| panic!("{scene}: Look Up is offered"));
        if scene == "word" {
            assert_eq!(look_up, "Look Up “kidneys”");
            assert_eq!(app.pdf().viewer().unwrap().selected_text().as_deref(), Some("kidneys"));
        }
        for label in PAGE_ONLY {
            assert!(!shown(&mut app, label), "{scene}: the page's {label} stays off a selection's menu");
        }
        // The three markups share one row: their names sit side by side.
        let [h, u, s] = ["Highlight", "Underline", "Strikethrough"].map(|l| label_bounds(&mut app, l).unwrap());
        assert!((h.center_y() - u.center_y()).abs() < 1. && (u.center_y() - s.center_y()).abs() < 1.);
        assert!(h.x < u.x && u.x < s.x);
        // Every row's name fits inside the menu.
        let copy = label_bounds(&mut app, "Copy").unwrap();
        let look = label_bounds(&mut app, &look_up).unwrap();
        assert!(look.x + look.width <= copy.x + 272., "{scene}: Look Up fits on its row");
    }
}

#[test]
fn ui_invariant_pdf_right_click_highlight_reaches_the_page_and_closes_the_menu() {
    load_ui_fonts();
    let mut app = handout_app(1100., 700.);
    let at = word(&mut app);
    right_click(&mut app, at);
    let before = app.pdf().viewer().unwrap().edits_sent();
    toolbar_click_label(&mut app, "Highlight");
    finish(&mut app);
    app.settle(vec![]);
    assert!(!app.pdf().context_open(), "choosing a command closes the menu");
    assert_eq!(
        app.pdf().viewer().unwrap().edits_sent(),
        before + 1,
        "Highlight goes through the page's edit history, as the toolbar's does"
    );
}

#[test]
fn ui_invariant_pdf_right_click_on_the_page_is_a_short_paired_menu() {
    load_ui_fonts();
    let mut app = handout_app(1100., 700.);
    let at = blank(&mut app);
    right_click(&mut app, at);
    assert!(app.pdf().context_open());
    for label in [
        "Add Note", "Add Text", "Paste", "Rotate Left", "Rotate Right", "Bookmark Page",
        "Recognize Text on This Page", "Zoom Out", "Zoom In", "Actual Size", "Zoom to Fit",
        "Back", "Forward", "Share…", "Print…",
    ] {
        assert!(shown(&mut app, label), "the page menu offers {label}");
    }
    assert!(look_up_label(&mut app).is_none());
    // Short related commands share a row.
    for (a, b) in [("Rotate Left", "Rotate Right"), ("Zoom Out", "Zoom In"), ("Back", "Forward"), ("Share…", "Print…")] {
        let (a, b) = (label_bounds(&mut app, a).unwrap(), label_bounds(&mut app, b).unwrap());
        assert!((a.center_y() - b.center_y()).abs() < 1. && a.x < b.x, "{a:?} and {b:?} share a row");
    }
    // The whole menu is at most about a dozen 26-point rows tall.
    let top = label_bounds(&mut app, "Add Note").unwrap();
    let bottom = label_bounds(&mut app, "Print…").unwrap();
    assert!(bottom.y - top.y < 12. * 26. + 4. * 7., "{} points tall", bottom.y - top.y);

    // Rotate Right on the page reaches the clicked page through the page commands.
    let before = app.pdf().viewer().unwrap().edits_sent();
    toolbar_click_label(&mut app, "Rotate Right");
    finish(&mut app);
    assert!(!app.pdf().context_open());
    assert_eq!(app.pdf().viewer().unwrap().edits_sent(), before + 1);
}

#[test]
fn ui_invariant_pdf_right_click_menu_closes_on_escape_outside_click_and_leaving_the_window() {
    load_ui_fonts();
    let mut app = handout_app(1100., 700.);
    let at = blank(&mut app);
    for close in ["escape", "outside", "unfocus"] {
        right_click(&mut app, at);
        assert!(app.pdf().context_open(), "{close}: opened");
        let before = app.pdf().viewer().unwrap().edits_sent();
        match close {
            "escape" => {
                let messages = app.pass(&[Event::Keyboard(keyboard::Event::KeyPressed {
                    key: keyboard::Key::Named(keyboard::key::Named::Escape),
                    modified_key: keyboard::Key::Named(keyboard::key::Named::Escape),
                    physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Escape),
                    location: keyboard::Location::Standard,
                    modifiers: Modifiers::empty(),
                    text: None,
                    repeat: false,
                })]);
                app.deliver(messages);
            }
            "outside" => {
                let beside = reading_point(&mut app, 120., 300.);
                move_pointer(&mut app, beside);
                app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
                app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
            }
            _ => {
                let messages = app.pass(&[Event::Window(window::Event::Unfocused)]);
                app.deliver(messages);
            }
        }
        app.settle(vec![]);
        assert!(!app.pdf().context_open(), "{close}: the menu closes");
        assert_eq!(app.pdf().viewer().unwrap().edits_sent(), before, "{close}: closing runs nothing");
    }
}

/// While the menu is open the page beneath takes neither keys nor the
/// scroll wheel, and a command is refused when what it acts on changed.
#[test]
fn ui_invariant_pdf_right_click_menu_holds_the_page_it_was_opened_for() {
    load_ui_fonts();
    let mut app = handout_app(1100., 700.);
    let at = blank(&mut app);
    right_click(&mut app, at);
    let offset = app.offset();
    let out = app.pass(&[Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x: 0., y: -240. },
    })]);
    app.deliver(out);
    app.settle(vec![]);
    assert_eq!(app.offset(), offset, "the page does not scroll under an open menu");
    assert!(app.pdf().context_open());
    // The page is rotated from elsewhere: the open menu's Rotate is refused.
    let doc = app.doc();
    app.deliver(vec![Message::Pdf(doc, P::PageAction(pdf_window::PageAction::RotateLeft))]);
    finish(&mut app);
    let before = app.pdf().viewer().unwrap().edits_sent();
    if shown(&mut app, "Rotate Right") {
        toolbar_click_label(&mut app, "Rotate Right");
        finish(&mut app);
    }
    assert_eq!(
        app.pdf().viewer().unwrap().edits_sent(),
        before,
        "a command from a menu opened before the page changed is not run"
    );
}

#[test]
fn ui_invariant_pdf_right_click_menu_stays_inside_the_window() {
    load_ui_fonts();
    for (width, height) in [(1100., 700.), (520., 420.), (420., 300.)] {
        let mut app = handout_app(width, height);
        let (bounds, _, _) = app.scroller();
        // By the bottom right corner of the visible page, clear of the
        // scroll bar.
        let corner = iced::Point::new(bounds.x + bounds.width - 40., bounds.y + bounds.height - 16.);
        right_click(&mut app, corner);
        assert!(app.pdf().context_open(), "{width}×{height}: opened");
        let first = label_bounds(&mut app, "Add Note").expect("first row");
        assert!(first.x >= 4. && first.y >= 4., "{width}×{height}: {first:?} inside the window");
        // The rows open up and to the left of a click by the corner.
        assert!(first.x < corner.x && first.y < corner.y, "{width}×{height}: opens away from the corner");
        let rows = ["Paste", "Zoom In", "Print…"].map(|l| label_bounds(&mut app, l).unwrap());
        for row in rows {
            assert!(row.x + row.width <= width - 4., "{width}×{height}: {row:?} inside on the right");
        }
        if height >= 600. {
            let last = label_bounds(&mut app, "Print…").unwrap();
            assert!(last.y + last.height <= height - 4., "{width}×{height}: {last:?} inside at the bottom");
        }
    }
}

fn pdf_with(eraser: bool, laser: bool) -> App {
    let mut app = handout_app(1100., 700.);
    let doc = app.doc();
    if eraser {
        app.deliver(vec![Message::Pdf(doc, P::Edit(EditMessage::SetTool(Tool::Eraser)))]);
        app.settle(vec![]);
        assert_eq!(app.pdf().viewer().unwrap().edit.tool, Tool::Eraser);
    }
    if laser {
        app.deliver(vec![Message::Pdf(doc, P::Laser(Laser::SetActive(true)))]);
        app.settle(vec![]);
    }
    app
}

#[test]
fn ui_invariant_pdf_right_click_menu_keeps_a_visible_arrow_with_eraser_and_laser() {
    load_ui_fonts();
    for (eraser, laser) in [(true, false), (false, true), (false, false)] {
        // The Laser takes the page's own right-clicks, so the menu is open
        // before the Laser comes on (a sidebar's menu opens with it on).
        let mut app = pdf_with(eraser, false);
        let at = blank(&mut app);
        right_click(&mut app, at);
        if laser {
            let doc = app.doc();
            app.deliver(vec![Message::Pdf(doc, P::Laser(Laser::SetActive(true)))]);
            app.settle(vec![]);
            assert!(app.pdf().laser_active());
        }
        assert!(app.pdf().context_open(), "eraser {eraser}, laser {laser}: opened");
        let top = label_bounds(&mut app, "Add Note").unwrap();
        let bottom = label_bounds(&mut app, "Print…").unwrap();
        let mut y = top.y - 2.;
        while y <= bottom.y + bottom.height + 2. {
            let mut x = top.x - 20.;
            while x <= top.x + 160. {
                app.pointer = mouse::Cursor::Available(iced::Point::new(x, y));
                let interaction = reading_cursor(&mut app);
                assert!(
                    matches!(interaction, mouse::Interaction::Idle | mouse::Interaction::Pointer),
                    "eraser {eraser}, laser {laser}: {interaction:?} at ({x}, {y}) over the menu"
                );
                x += 8.;
            }
            y += 8.;
        }
        app.pointer = mouse::Cursor::Unavailable;
    }
}

#[test]
fn ui_invariant_pdf_right_click_menu_rows_read_clearly_in_light_and_dark() {
    load_ui_fonts();
    for dark in [false, true] {
        let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true);
        let mut app = handout_app(1100., 700.);
        let at = word(&mut app);
        right_click(&mut app, at);
        let fill = ui::reading::menu_fill(&theme);
        let surface = [fill.r, fill.g, fill.b].map(|c| (c * 255.).round() as u8);
        let labels: Vec<_> = ["Copy", "Search with Google", "Highlight", "Strikethrough"]
            .into_iter()
            .map(|l| (l, label_bounds(&mut app, l).unwrap()))
            .collect();
        let (pw, ph, rgba) = render_app_rgba(&mut app, theme);
        for (label, rect) in labels {
            let contrast = max_contrast_in_rect(&rgba, pw, ph, rect, surface);
            assert!(contrast >= 4.5, "dark {dark}: {label} is {contrast:.2}:1 on the menu");
        }
    }
}

#[test]
fn ui_invariant_pdf_sidebar_and_note_menus_are_cove_menus() {
    load_ui_fonts();
    // A page thumbnail.
    let mut app = handout_app(1100., 700.);
    let doc = app.doc();
    app.deliver(vec![Message::Pdf(doc, P::ShowSidebar(Some(Sidebar::Thumbnails)))]);
    finish(&mut app);
    app.settle(vec![]);
    let second = label_bounds(&mut app, "2").expect("thumbnail 2");
    right_click(&mut app, second.center());
    assert!(app.pdf().context_open(), "a thumbnail opens a Cove menu");
    for label in ["Rotate Left", "Rotate Right", "Bookmark Page", "Copy Page", "Insert Blank Page", "Insert from File…", "Export…", "Delete Page"] {
        assert!(shown(&mut app, label), "the thumbnail menu offers {label}");
    }
    assert!(!shown(&mut app, "Zoom In"));
    let before = app.pdf().viewer().unwrap().edits_sent();
    toolbar_click_label(&mut app, "Rotate Left");
    finish(&mut app);
    assert!(!app.pdf().context_open());
    assert_eq!(app.pdf().viewer().unwrap().edits_sent(), before + 1, "Rotate Left rotates the chosen page");

    // The toolbar.
    let name = label_bounds(&mut app, "Renal handout.pdf").unwrap().center();
    right_click(&mut app, name);
    assert!(shown(&mut app, "Customize Toolbar…"), "the toolbar menu");
    app.deliver(vec![Message::Pdf(doc, P::ContextClose)]);
    app.settle(vec![]);
    assert!(!app.pdf().context_open());
}

/// The menu fades in and out with the other Cove menus, and closing it in
/// the middle of its fade, or opening another, never leaves a stale layout.
#[test]
fn ui_invariant_pdf_right_click_menu_fades_without_a_stale_layout() {
    use super::motion::Stage;
    load_ui_fonts();
    let app = handout_app(1100., 700.);
    let mut stage = Stage::new(app, true);
    let at = blank(&mut stage.app);
    let word_at = word(&mut stage.app);
    for _ in 0..2 {
        right_click(&mut stage.app, at);
        assert!(stage.app.pdf().context_open());
        let _ = stage.frame(vec![]);
        // Another right-click mid-fade replaces it.
        right_click(&mut stage.app, word_at);
        let _ = stage.frame(vec![]);
        let doc = stage.app.doc();
        stage.app.deliver(vec![Message::Pdf(doc, P::ContextClose)]);
        for _ in 0..3 {
            let _ = stage.frame(vec![]);
        }
        assert!(stage.frames_to_rest() <= super::motion::LONGEST);
        assert!(!stage.app.pdf().context_open());
    }
}

/// Full-window 2× pictures of the redesigned menus for the audit sheet.
pub(super) fn pictures(out: &Path, light: &Theme, dark: &Theme) {
    load_ui_fonts();
    let mut app = handout_app(1100., 700.);
    select_paragraph(&mut app);
    let at = reading_point(&mut app, 200., 107.);
    right_click(&mut app, at);
    app.pointer = mouse::Cursor::Unavailable;
    render_with_theme(&mut app, light.clone(), out, "83-wish281-pdf-selection-menu-light.png");
    render_with_theme(&mut app, dark.clone(), out, "83-wish281-pdf-selection-menu-dark.png");

    let mut app = handout_app(1100., 700.);
    let at = blank(&mut app);
    right_click(&mut app, at);
    let hover = label_bounds(&mut app, "Bookmark Page").unwrap().center();
    app.pointer = mouse::Cursor::Available(hover);
    render_with_theme(&mut app, light.clone(), out, "83-wish281-pdf-page-menu-light.png");
    render_with_theme(&mut app, dark.clone(), out, "83-wish281-pdf-page-menu-dark.png");

    let mut app = handout_app(1100., 700.);
    let (bounds, _, _) = app.scroller();
    right_click(&mut app, iced::Point::new(bounds.x + bounds.width - 40., bounds.y + bounds.height - 16.));
    app.pointer = mouse::Cursor::Unavailable;
    render_with_theme(&mut app, light.clone(), out, "83-wish281-pdf-page-menu-corner-light.png");

    let mut app = handout_app(1100., 700.);
    let doc = app.doc();
    app.deliver(vec![Message::Pdf(doc, P::ShowSidebar(Some(Sidebar::Thumbnails)))]);
    finish(&mut app);
    app.settle(vec![]);
    let second = label_bounds(&mut app, "2").unwrap();
    right_click(&mut app, second.center());
    app.pointer = mouse::Cursor::Unavailable;
    render_with_theme(&mut app, light.clone(), out, "83-wish281-pdf-thumbnail-menu-light.png");
    render_with_theme(&mut app, dark.clone(), out, "83-wish281-pdf-thumbnail-menu-dark.png");
    note_pictures(out, light, dark);
    window_pictures(out, light);
}

/// A note's menu, from its card in Notes and from the page: its color is
/// chosen from swatches in the menu, and Delete is last, set apart.
#[test]
fn ui_invariant_pdf_note_menus_choose_a_color_from_swatches() {
    load_ui_fonts();
    let mut app = super::super::cove_05_pkg_a::notes();
    let card = label_bounds(&mut app, "Page 1").unwrap().center();
    right_click(&mut app, card);
    assert!(app.pdf().context_open(), "a note card opens a Cove menu");
    for label in ["Go to Page 1", "Edit Note", "Copy", "Change Color", "Delete Note"] {
        assert!(shown(&mut app, label), "the note menu offers {label}");
    }
    let heading = label_bounds(&mut app, "Change Color").unwrap();
    let delete = label_bounds(&mut app, "Delete Note").unwrap();
    assert!(heading.y < delete.y, "Delete comes last");
    // The second swatch, Sunflower, sits on the row under the heading.
    let sunflower = iced::Point::new(heading.x + 42., heading.y + heading.height + 19.);
    let before = app.pdf().viewer().unwrap().edits_sent();
    toolbar_click(&mut app, sunflower);
    finish(&mut app);
    app.settle(vec![]);
    assert!(!app.pdf().context_open(), "choosing a color closes the menu");
    assert_eq!(app.pdf().viewer().unwrap().edits_sent(), before + 1, "the note takes the color");
}

/// Move to Folder opens its folders in place of the menu, with a row back.
#[test]
fn ui_invariant_pdf_note_menu_moves_a_note_to_a_folder_from_its_submenu() {
    load_ui_fonts();
    let mut app = super::super::cove_05_pkg_a::notes();
    let path = app.pdf().path().to_owned();
    let send = |app: &mut App, message: P| {
        let doc = app.doc();
        app.deliver(vec![Message::Pdf(doc, message)]);
        app.settle(vec![]);
    };
    send(&mut app, P::EditSidebarNote(0, "note-a".into()));
    finish(&mut app);
    send(&mut app, P::Edit(EditMessage::NoteTitle("Hepcidin question".into())));
    send(&mut app, P::Edit(EditMessage::CommitText));
    finish(&mut app);
    send(&mut app, P::NewNoteFolder);
    send(&mut app, P::NoteFolderName("Needs a second look".into()));
    send(&mut app, P::SaveNoteFolderName);
    let card = label_bounds(&mut app, "Hepcidin question").expect("the titled note's card").center();
    right_click(&mut app, card);
    let move_to = prev::fl!("notes-move-folder");
    assert!(shown(&mut app, &move_to), "a titled note can move to a folder");
    toolbar_click_label(&mut app, &move_to);
    assert!(app.pdf().context_open(), "the folders open in place of the menu");
    assert!(!shown(&mut app, "Delete Note"), "the rest of the menu waits behind the row back");
    assert!(shown(&mut app, &prev::fl!("notes-folder-none")));
    toolbar_click_label(&mut app, "Needs a second look");
    finish(&mut app);
    app.settle(vec![]);
    assert!(!app.pdf().context_open());
    let store = prev_store::note_folders::NoteFolderStore::load_from(
        &prev_store::note_folders::default_path().unwrap(),
    )
    .unwrap();
    assert_eq!(store.get(&path)[0].notes, ["note-a"], "the note is filed in the folder chosen");
}

pub(super) fn note_pictures(out: &Path, light: &Theme, dark: &Theme) {
    let mut app = super::super::cove_05_pkg_a::notes();
    let card = label_bounds(&mut app, "Page 1").unwrap().center();
    right_click(&mut app, card);
    app.pointer = mouse::Cursor::Unavailable;
    render_with_theme(&mut app, light.clone(), out, "83-wish281-pdf-note-menu-light.png");
    render_with_theme(&mut app, dark.clone(), out, "83-wish281-pdf-note-menu-dark.png");
}

/// The Start screen's files and the tab row open the same Cove menu.
#[test]
fn ui_invariant_start_and_tab_right_click_menus_are_cove_menus() {
    load_ui_fonts();
    let mut start = start_app(960., true);
    let card = laid_out_labels(&mut start)
        .into_iter()
        .find(|(text, _)| text.starts_with("Latin Vocabulary"))
        .expect("the recent file's card")
        .1;
    right_click(&mut start, card.center());
    assert!(start.prev.windows[&start.id].menu.is_some(), "a Start file opens a Cove menu");
    for label in ["Open", "Show in Finder", "Remove from Recents", "Move to Trash"] {
        assert!(shown(&mut start, label), "the Start menu offers {label}");
    }
    let messages = start.pass(&[Event::Window(window::Event::Unfocused)]);
    start.deliver(messages);
    start.settle(vec![]);
    assert!(start.prev.windows[&start.id].menu.is_none(), "leaving the window closes it");

    let mut app = super::tab_drag_out::two_tabs(1100.);
    // The row's place is noted as it is drawn.
    let theme = app.prev.theme.clone();
    let _ = render_app_rgba(&mut app, theme);
    let second = super::tab_drag_out::tab_name_at(&app, 1);
    right_click(&mut app, second);
    assert!(app.prev.windows[&app.id].menu.is_some(), "a tab opens a Cove menu");
    assert!(shown(&mut app, "Close Tab") && shown(&mut app, "Close Other Tabs"));
    toolbar_click_label(&mut app, "Close Other Tabs");
    finish(&mut app);
    app.settle(vec![]);
    assert!(app.prev.windows[&app.id].menu.is_none());
    assert_eq!(app.prev.windows[&app.id].tabs.len(), 1, "the other tab closed");
}

pub(super) fn window_pictures(out: &Path, light: &Theme) {
    let mut start = start_app(960., true);
    let card = laid_out_labels(&mut start)
        .into_iter()
        .find(|(text, _)| text.starts_with("Latin Vocabulary"))
        .unwrap()
        .1;
    right_click(&mut start, card.center());
    start.pointer = mouse::Cursor::Unavailable;
    render_with_theme(&mut start, light.clone(), out, "83-wish281-start-menu-light.png");
    let mut app = super::tab_drag_out::two_tabs(1100.);
    // The row's place is noted as it is drawn.
    let theme = app.prev.theme.clone();
    let _ = render_app_rgba(&mut app, theme);
    let second = super::tab_drag_out::tab_name_at(&app, 1);
    right_click(&mut app, second);
    app.pointer = mouse::Cursor::Unavailable;
    render_with_theme(&mut app, light.clone(), out, "83-wish281-tab-menu-light.png");
}

/// Writes the pictures on their own, to look at while working.
#[test]
#[ignore = "writes pictures to PREV_UI_AUDIT_OUT"]
fn wish_281_pictures() {
    let out = PathBuf::from(std::env::var_os("PREV_UI_AUDIT_OUT").expect("PREV_UI_AUDIT_OUT"));
    std::fs::create_dir_all(&out).unwrap();
    ui::motion::set_reduced(true);
    let light = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);
    let dark = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, true, true);
    pictures(&out, &light, &dark);
}
