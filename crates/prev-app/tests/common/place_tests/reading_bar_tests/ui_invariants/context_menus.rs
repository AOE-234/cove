//! Right-click Cove menus across PDF, Markdown, Photo, SVG, Start and tabs:
//! ordering, submenus, upward flip, bounds fitting, readability, hover/pointer
//! seams, target locking, and repeated page-targeted rotations saved to disk.

use super::*;
use pdf_window::Sidebar;
use prev::pdf::markup::Tool;
use prev::pdf::viewer::editing::EditMessage;
use prev::pdf::window::laser::Event as Laser;

const PAGE_TOOLS: &str = "Page Tools";
const MORE: &str = "View, Share and Print";
const IN_PAGE_TOOLS: [&str; 4] = [
    "Add Bookmark",
    "Rotate Left",
    "Rotate Right",
    "Recognize Text on This Page",
];
const IN_MORE: [&str; 8] = [
    "Zoom In",
    "Zoom Out",
    "Actual Size",
    "Fit Page",
    "Back",
    "Forward",
    "Share",
    "Print",
];
const LOWER_HALF_LINE: &str = "Compare each root with its Latin meaning before the quiz.";
const LOWER_HALF_WORD: iced::Point = iced::Point::new(130., 580.);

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
        stream_object("", br#".11 .13 .16 rg BT /B 22 Tf 72 720 Td (Review) Tj ET"#),
    ])
}

pub(super) fn handout_app(width: f32, height: f32) -> App {
    let bytes = handout();
    let mut app = pdf_fixture_with(width, "Renal handout.pdf", |p| {
        std::fs::write(p, &bytes).unwrap()
    });
    if height != 700. {
        app.frame(TITLE_BAR, Size::new(width, height), false);
    }
    wait_page_text(&mut app, 0);
    app
}

pub(super) fn wait_page_text(app: &mut App, page: usize) {
    let started = Instant::now();
    while !app.viewer().texts.contains_key(&page) {
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "page {page} text"
        );
        finish(app);
    }
}

pub(super) fn right_click(app: &mut App, at: iced::Point) {
    let theme = app.prev.theme.clone();
    app.probe(|probe| probe.draw(&theme, theme.palette().text));
    move_pointer(app, at);
    app.mouse(mouse::Event::ButtonPressed(mouse::Button::Right));
    app.mouse(mouse::Event::ButtonReleased(mouse::Button::Right));
    if app.held.is_some() {
        finish(app);
    }
    app.settle(vec![]);
}

fn drag_select(app: &mut App, start: iced::Point, end: iced::Point) {
    move_pointer(app, start);
    app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    move_pointer(app, end);
    app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    app.settle(vec![]);
}

fn word(app: &mut App) -> iced::Point {
    reading_point(app, 228., 107.)
}
pub(super) fn blank(app: &mut App) -> iced::Point {
    reading_point(app, 420., 250.)
}
fn shown(app: &mut App, label: &str) -> bool {
    label_bounds(app, label).is_some()
}
fn y_of(app: &mut App, label: &str, ctx: &str) -> f32 {
    label_bounds(app, label)
        .unwrap_or_else(|| panic!("{ctx}: missing {label}"))
        .y
}
fn is_arrow(cursor: mouse::Interaction) -> bool {
    matches!(
        cursor,
        mouse::Interaction::Idle | mouse::Interaction::Pointer
    )
}

pub(super) fn select_paragraph(app: &mut App) {
    let (s, e) = (
        reading_point(app, 150., 107.),
        reading_point(app, 300., 127.),
    );
    drag_select(app, s, e);
    assert!(
        app.viewer()
            .selected_text()
            .is_some_and(|t| t.contains("kidneys"))
    );
}

fn assert_y_order(app: &mut App, labels: &[&str], upward: bool, ctx: &str) -> Vec<f32> {
    let ys: Vec<f32> = labels.iter().map(|l| y_of(app, l, ctx)).collect();
    assert!(
        ys.windows(2)
            .all(|w| if upward { w[0] > w[1] } else { w[0] < w[1] }),
        "{ctx}: {labels:?} {ys:?}"
    );
    ys
}

fn look_up_label(app: &mut App) -> Option<String> {
    laid_out_labels(app)
        .into_iter()
        .map(|(t, _)| t)
        .find(|t| t.starts_with("Look Up"))
}

fn ask_label(app: &mut App, ctx: &str) -> String {
    laid_out_labels(app)
        .into_iter()
        .find(|(t, _)| t.starts_with("Ask "))
        .unwrap_or_else(|| panic!("{ctx}: Ask"))
        .0
}

fn open_submenu(app: &mut App, name: &str) {
    toolbar_click_label(app, name);
    finish(app);
    app.settle(vec![]);
}

fn hover_row(app: &mut App, name: &str) -> Rectangle {
    let row = label_bounds(app, name).unwrap_or_else(|| panic!("Missing {name}"));
    move_pointer(app, row.center());
    row
}

fn names(app: &mut App) -> Vec<String> {
    laid_out_labels(app).into_iter().map(|(t, _)| t).collect()
}
fn new_names(app: &mut App, before: &[String]) -> Vec<String> {
    names(app)
        .into_iter()
        .filter(|t| !before.contains(t))
        .collect()
}

fn menu_span(app: &mut App, first: &str, last: &str) -> (f32, f32) {
    let (f, l) = (
        label_bounds(app, first).unwrap(),
        label_bounds(app, last).unwrap(),
    );
    (f.y, l.y + l.height)
}

pub(super) fn open_thumbnails(app: &mut App) {
    app.send_pdf(P::ShowSidebar(Some(Sidebar::Thumbnails)));
    finish(app);
    app.settle(vec![]);
}

fn open_markdown_word(md: &mut App, at: iced::Point) {
    let doc = md.doc();
    md.deliver(vec![
        Message::Markdown(
            doc,
            M::RightClickWord {
                block: 1,
                offset: 6,
                plain: SAMPLE_MD.lines().nth(2).unwrap().into(),
            },
        ),
        Message::Markdown(doc, M::Context(Some(at))),
    ]);
    md.settle(vec![]);
}

pub(super) fn right_click_start_card(start: &mut App) {
    let card = laid_out_labels(start)
        .into_iter()
        .find(|(t, _)| t.starts_with("Latin Vocabulary"))
        .unwrap()
        .1;
    right_click(start, card.center());
}

fn on_second_page() -> (App, iced::Point) {
    let mut app = handout_app(900., 700.);
    app.tell_pdf(PdfMessage::GoTo {
        page: 1,
        point: None,
    });
    wait_page_text(&mut app, 1);
    app.settle(vec![]);
    let review = page_point(&mut app, 1, 100., 66.);
    (app, review)
}

fn review_in_the_lower_half() -> (App, iced::Point) {
    let (mut app, _) = on_second_page();
    app.tell_pdf(PdfMessage::ScrollBy { dx: 0., dy: -440. });
    finish(&mut app);
    app.settle(vec![]);
    let review = page_point(&mut app, 1, 100., 66.);
    assert!(review.y > 450. && review.y < 600.);
    (app, review)
}

fn click_again(app: &mut App, label: &str, expected: &str) {
    toolbar_click_label(app, label);
    finish(app);
    app.settle(vec![]);
    assert!(shown(app, expected) && is_arrow(reading_cursor(app)));
}

fn one_shot(app: &mut App, label: &str) {
    hover_row(app, label);
    app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    let messages = app.pass(&[Event::Mouse(mouse::Event::ButtonReleased(
        mouse::Button::Left,
    ))]);
    assert!(!messages.is_empty(), "{label} disabled");
    for msg in messages {
        drop(app.prev.update(msg));
    }
    app.settle(vec![]);
    assert!(!shown(app, MORE));
}

fn assert_note_on_page_at(app: &App, page: usize, x: f32, y: f32) {
    let edit = app.viewer().edit.text.as_ref().expect("new note opens");
    let c = edit.annotation.rect.center();
    assert!(edit.page == page && (c.x - x).abs() < 1. && (c.y - y).abs() < 1.);
}

#[test]
fn ui_invariant_pdf_right_click_selection_word_page_dismiss_target_lock_and_bounds() {
    load_ui_fonts();

    // 1. Selection & word menus start short, open Page Tools & View/Share/Print cleanly, and Highlight works.
    for scene in ["selection", "word"] {
        let mut app = handout_app(900., 700.);
        let at = if scene == "selection" {
            select_paragraph(&mut app);
            reading_point(&mut app, 200., 107.)
        } else {
            word(&mut app)
        };
        right_click(&mut app, at);
        assert!(app.pdf().context_open());
        let look_up = look_up_label(&mut app).unwrap();
        if scene == "word" {
            assert_eq!(
                (look_up.as_str(), app.viewer().selected_text().as_deref()),
                ("Look Up “kidneys”", Some("kidneys"))
            );
        } else {
            assert_eq!(look_up, "Look Up");
        }
        let ask = ask_label(&mut app, scene);
        assert!(!ask.ends_with('…'));
        let order = assert_y_order(
            &mut app,
            &[
                &look_up,
                "Search with Google",
                &ask,
                "Copy",
                "Paste",
                "Highlight",
                "Add Note",
                "Add Text",
                PAGE_TOOLS,
                MORE,
            ],
            false,
            scene,
        );
        assert!((order[4] - order[3] - 26.).abs() < 1. && order[0] > at.y && order[0] - at.y < 26.);
        assert!(
            IN_PAGE_TOOLS
                .iter()
                .chain(&IN_MORE)
                .all(|l| !shown(&mut app, l))
                && shown(&mut app, "Page 1")
        );
        let (top, bottom) = menu_span(&mut app, &look_up, MORE);
        assert!(top >= 4. && bottom <= 696. && bottom - top <= 9. * 26. + 44. + 4. * 7. + 1.);

        open_submenu(&mut app, PAGE_TOOLS);
        assert!(
            app.pdf().context_open()
                && IN_PAGE_TOOLS.iter().all(|l| shown(&mut app, l))
                && shown(&mut app, "Copy")
                && shown(&mut app, "Page 1")
        );
        let (t, b) = menu_span(&mut app, PAGE_TOOLS, "Recognize Text on This Page");
        assert!(t >= 4. && b <= 696.);

        hover_row(&mut app, MORE);
        assert!(!shown(&mut app, "Add Bookmark") && IN_MORE.iter().all(|l| shown(&mut app, l)));
        let (t, b) = menu_span(&mut app, MORE, "Print");
        assert!(t >= 4. && b <= 696.);
    }
    let mut app = handout_app(1100., 700.);
    let at = word(&mut app);
    right_click(&mut app, at);
    let before = app.viewer().edits_sent();
    toolbar_click_label(&mut app, "Highlight");
    finish(&mut app);
    app.settle(vec![]);
    assert!(!app.pdf().context_open() && app.viewer().edits_sent() == before + 1);

    // 2. Blank page menu, dismiss triggers, scroll lock, stale page command refusal, and window-bounds fit.
    let mut app = handout_app(1100., 700.);
    let at = blank(&mut app);
    right_click(&mut app, at);
    let order = assert_y_order(
        &mut app,
        &["Add Note", "Add Text", "Paste", PAGE_TOOLS, MORE],
        false,
        "page",
    );
    assert!(
        look_up_label(&mut app).is_none()
            && !shown(&mut app, "Rotate Right")
            && !shown(&mut app, "Zoom In")
            && order[4] - order[0] <= 6. * 26. + 3. * 7.
    );
    open_submenu(&mut app, PAGE_TOOLS);
    let before = app.viewer().edits_sent();
    toolbar_click_label(&mut app, "Rotate Right");
    finish(&mut app);
    assert!(
        app.pdf().context_open()
            && shown(&mut app, "Rotate Right")
            && app.viewer().edits_sent() == before + 1
    );

    for close in ["escape", "outside", "unfocus"] {
        right_click(&mut app, at);
        hover_row(&mut app, PAGE_TOOLS);
        assert!(shown(&mut app, "Rotate Left"));
        let before = app.viewer().edits_sent();
        match close {
            "escape" => dispatch_real_escape(&mut app),
            "outside" => {
                let p = reading_point(&mut app, 120., 300.);
                move_pointer(&mut app, p);
                let left = mouse::Button::Left;
                let sent = app.pass(&[Event::Mouse(mouse::Event::ButtonPressed(left))]);
                assert!(
                    !format!("{sent:?}").contains("Press {"),
                    "the page took the click too: {sent:?}"
                );
                app.deliver(sent);
                app.mouse(mouse::Event::ButtonReleased(left));
            }
            _ => {
                let msgs = app.pass(&[Event::Window(window::Event::Unfocused)]);
                app.deliver(msgs);
            }
        }
        app.settle(vec![]);
        assert!(!app.pdf().context_open() && app.viewer().edits_sent() == before);
    }

    right_click(&mut app, at);
    let offset = app.offset();
    let out = app.pass(&[Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x: 0., y: -240. },
    })]);
    app.deliver(out);
    app.settle(vec![]);
    assert!(app.offset() == offset && app.pdf().context_open());
    app.send_pdf(P::PageAction(pdf_window::PageAction::RotateLeft));
    finish(&mut app);
    let before = app.viewer().edits_sent();
    if shown(&mut app, PAGE_TOOLS) {
        open_submenu(&mut app, PAGE_TOOLS);
    }
    if shown(&mut app, "Rotate Right") {
        toolbar_click_label(&mut app, "Rotate Right");
        finish(&mut app);
    }
    assert_eq!(app.viewer().edits_sent(), before);

    for (w, h) in [(1100., 700.), (520., 420.), (420., 300.)] {
        let mut app = handout_app(w, h);
        let (bounds, _, _) = app.scroller();
        let corner = iced::Point::new(
            bounds.x + bounds.width - 40.,
            bounds.y + bounds.height - 16.,
        );
        right_click(&mut app, corner);
        let first = label_bounds(&mut app, "Add Note").unwrap();
        assert!(
            app.pdf().context_open()
                && first.x >= 4.
                && first.y >= 4.
                && first.x < corner.x
                && first.y < corner.y
        );
        for l in ["Paste", PAGE_TOOLS, MORE] {
            let r = label_bounds(&mut app, l).unwrap();
            assert!(r.x + r.width <= w - 4.);
        }
        if h >= 600. {
            let last = label_bounds(&mut app, MORE).unwrap();
            assert!(last.y + last.height <= h - 4.);
        }
    }
}

#[test]
fn ui_invariant_pdf_right_click_cursor_readability_sidebar_toolbar_and_fade() {
    use super::motion::Stage;
    load_ui_fonts();

    // 1. Visible arrow cursor over menu & disabled submenu rows with Eraser and Laser.
    for (eraser, laser) in [(true, false), (false, true), (false, false)] {
        let mut app = handout_app(1100., 700.);
        if eraser {
            app.send_pdf(P::Edit(EditMessage::SetTool(Tool::Eraser)));
        }
        let at = blank(&mut app);
        right_click(&mut app, at);
        if laser {
            app.send_pdf(P::Laser(Laser::SetActive(true)));
        }
        hover_row(&mut app, MORE);
        let tools = menu_cursor::menu_rows(&mut app, "Zoom In", "Print", 155.);
        menu_cursor::assert_arrow_over(&mut app, tools, "right-click submenu with disabled rows");
        let (top, bottom) = (
            label_bounds(&mut app, "Add Note").unwrap(),
            label_bounds(&mut app, MORE).unwrap(),
        );
        let mut y = top.y - 2.;
        while y <= bottom.y + bottom.height + 2. {
            let mut x = top.x - 20.;
            while x <= top.x + 160. {
                app.pointer = mouse::Cursor::Available(iced::Point::new(x, y));
                assert!(is_arrow(reading_cursor(&mut app)));
                x += 8.;
            }
            y += 8.;
        }
        app.pointer = mouse::Cursor::Unavailable;
    }

    // 2. Menu rows read at >= 4.5:1 in Light & Dark, and markup strip shares menu fill.
    for dark in [false, true] {
        let theme = cove_theme(dark);
        let mut app = handout_app(1100., 700.);
        let at = word(&mut app);
        right_click(&mut app, at);
        let fill = ui::reading::menu_fill(&theme);
        let surface = [fill.r, fill.g, fill.b].map(|c| (c * 255.).round() as u8);
        let labels: Vec<_> = [
            "Copy",
            "Search with Google",
            "Highlight",
            "Strikethrough",
            PAGE_TOOLS,
            "Page 1",
            MORE,
        ]
        .into_iter()
        .map(|l| (l, label_bounds(&mut app, l).unwrap()))
        .collect();
        let (hl, ul) = (labels[2].1, label_bounds(&mut app, "Underline").unwrap());
        let (pw, ph, rgba) = render_app_rgba(&mut app, theme);
        for (l, rect) in labels {
            assert!(
                max_contrast_in_rect(&rgba, pw, ph, rect, surface) >= 4.5,
                "dark {dark} {l}"
            );
        }
        assert!(rgb_near(
            rgba_rgb(&rgba, pw, ph, (hl.x + hl.width + ul.x) / 2., hl.center_y()),
            surface,
            3
        ));
    }

    // 3. Thumbnail, toolbar, and fade-replacement menus.
    let mut app = handout_app(1100., 700.);
    open_thumbnails(&mut app);
    let second = label_bounds(&mut app, "2").unwrap();
    right_click(&mut app, second.center());
    let order = [
        "Copy Page",
        "Add Bookmark",
        "Rotate Left",
        "Rotate Right",
        "Insert Pages",
        "Export",
        "Delete Page",
    ]
    .map(|l| y_of(&mut app, l, "thumbnail"));
    let away = |y: f32| (y - second.center().y).abs();
    assert!(order.windows(2).all(|w| away(w[0]) < away(w[1])));
    assert!(!shown(&mut app, "Zoom In") && !shown(&mut app, "Insert Blank Page"));
    hover_row(&mut app, "Insert Pages");
    assert!(
        shown(&mut app, "Insert Blank Page")
            && shown(&mut app, "Insert from File")
            && shown(&mut app, "Copy Page")
    );
    let before = app.viewer().edits_sent();
    toolbar_click_label(&mut app, "Rotate Left");
    finish(&mut app);
    assert!(!app.pdf().context_open() && app.viewer().edits_sent() == before + 1);
    let name = label_bounds(&mut app, "Renal handout.pdf")
        .unwrap()
        .center();
    right_click(&mut app, name);
    assert!(shown(&mut app, "Customize Toolbar"));
    app.send_pdf(P::ContextClose);
    assert!(!app.pdf().context_open());

    let mut stage = Stage::new(handout_app(1100., 700.), true);
    let (at, word_at) = (blank(&mut stage.app), word(&mut stage.app));
    for _ in 0..2 {
        right_click(&mut stage.app, at);
        let _ = stage.frame(vec![]);
        right_click(&mut stage.app, word_at);
        let _ = stage.frame(vec![]);
        let doc = stage.app.doc();
        stage.app.deliver(vec![Message::Pdf(doc, P::ContextClose)]);
        for _ in 0..3 {
            let _ = stage.frame(vec![]);
        }
        assert!(
            stage.frames_to_rest() <= super::motion::LONGEST && !stage.app.pdf().context_open()
        );
    }
}

#[test]
fn ui_invariant_pdf_text_menu_page_targeting_and_upward_ordering() {
    let _file = prev_test_kit::bookmark_file_lock();
    load_ui_fonts();

    // 1. Page-2 word menu acts on page 2 (bookmark, note position, rotation) and preserves hit spot.
    let open = |app: &mut App, at: iced::Point| {
        right_click(app, at);
        assert!(
            app.pdf().context_open() && app.viewer().selected_text().as_deref() == Some("Review")
        );
        let (page, point) = app.pdf().context_target().unwrap();
        assert_eq!(page, 1);
        point.unwrap()
    };
    let (mut app, review) = on_second_page();
    open(&mut app, review);
    assert!(
        ["Add Note", "Add Text", "Paste", PAGE_TOOLS, MORE, "Page 2"]
            .iter()
            .all(|l| shown(&mut app, l))
    );
    open_submenu(&mut app, PAGE_TOOLS);
    assert!(
        IN_PAGE_TOOLS.iter().all(|l| shown(&mut app, l))
            && app.pdf().context_target().map(|(p, _)| p) == Some(1)
    );
    toolbar_click_label(&mut app, "Add Bookmark");
    finish(&mut app);
    app.settle(vec![]);
    assert!(app.pdf().context_open() && shown(&mut app, "Remove Bookmark"));
    assert_eq!(
        app.pdf()
            .bookmarks()
            .iter()
            .map(|b| b.page)
            .collect::<Vec<_>>(),
        [1]
    );
    click_again(&mut app, "Remove Bookmark", "Add Bookmark");
    assert!(app.pdf().bookmarks().is_empty());

    let (mut app, review) = on_second_page();
    let (x, y) = open(&mut app, review);
    toolbar_click_label(&mut app, "Add Note");
    finish(&mut app);
    app.settle(vec![]);
    assert!(!app.pdf().context_open());
    assert_note_on_page_at(&app, 1, x, y);

    let (mut app, review) = on_second_page();
    open(&mut app, review);
    let portrait = |a: &App, p: usize| {
        let ar = a.viewer().layout.pages[p].unwrap();
        ar.height > ar.width
    };
    assert!(portrait(&app, 0) && portrait(&app, 1));
    let before = app.viewer().edits_sent();
    open_submenu(&mut app, PAGE_TOOLS);
    toolbar_click_label(&mut app, "Rotate Right");
    let started = Instant::now();
    while portrait(&app, 1) {
        assert!(started.elapsed() < Duration::from_secs(30));
        finish(&mut app);
    }
    assert!(app.viewer().edits_sent() == before + 1 && portrait(&app, 0));

    let mut app = handout_app(900., 700.);
    select_paragraph(&mut app);
    let at = reading_point(&mut app, 200., 107.);
    right_click(&mut app, at);
    let (page, point) = app.pdf().context_target().unwrap();
    let (x, y) = point.unwrap();
    let (bounds, _, offset) = app.scroller();
    let spot = app
        .viewer()
        .layout
        .hit(at.x - bounds.x + offset.x, at.y - bounds.y + offset.y)
        .unwrap()
        .1;
    assert!(page == 0 && (spot.x - x).abs() < 0.5 && (spot.y - y).abs() < 0.5);

    // 2. Upward menus keep first rows closest to pointer across PDF, Markdown, and Photo.
    for scene in ["selection", "word"] {
        let (mut app, review) = review_in_the_lower_half();
        if scene == "selection" {
            let (s, e) = (
                page_point(&mut app, 1, 70., 66.),
                page_point(&mut app, 1, 160., 66.),
            );
            drag_select(&mut app, s, e);
            assert_eq!(app.viewer().selected_text().as_deref(), Some("Review"));
        }
        right_click(&mut app, review);
        let look_up = look_up_label(&mut app).unwrap();
        let ask = ask_label(&mut app, scene);
        assert_eq!(look_up, "Look Up “Review”");
        let order = assert_y_order(
            &mut app,
            &[
                &look_up,
                "Search with Google",
                &ask,
                "Copy",
                "Paste",
                "Highlight",
                "Add Note",
                "Add Text",
                PAGE_TOOLS,
                MORE,
            ],
            true,
            scene,
        );
        assert!(
            order[0] < review.y
                && review.y - order[0] < 40.
                && (order[3] - order[4] - 26.).abs() < 1.
        );
        let (top, bottom) = menu_span(&mut app, MORE, &look_up);
        assert!(top >= 4. && bottom <= review.y && shown(&mut app, "Page 2"));
        hover_row(&mut app, MORE);
        assert!((assert_y_order(&mut app, &IN_MORE, true, scene)[0] - order[9]).abs() < 1.);
        hover_row(&mut app, PAGE_TOOLS);
        assert!(
            !shown(&mut app, "Zoom In")
                && (assert_y_order(&mut app, &IN_PAGE_TOOLS, true, scene)[0] - order[8]).abs() < 1.
        );
        toolbar_click_label(&mut app, "Add Bookmark");
        finish(&mut app);
        app.settle(vec![]);
        assert_eq!(
            app.pdf()
                .bookmarks()
                .iter()
                .map(|b| b.page)
                .collect::<Vec<_>>(),
            [1]
        );
    }
    let (mut app, review) = review_in_the_lower_half();
    right_click(&mut app, review);
    let (_, point) = app.pdf().context_target().unwrap();
    let (x, y_at) = point.unwrap();
    toolbar_click_label(&mut app, "Add Note");
    finish(&mut app);
    app.settle(vec![]);
    assert_note_on_page_at(&app, 1, x, y_at);

    let notes = format!("{SAMPLE_MD}\n## Week 2\n\n{LOWER_HALF_LINE}\n");
    let mut md = App::open_with(
        "Latin Vocabulary Weeks 01-08.md",
        move |p| std::fs::write(p, &notes).unwrap(),
        held,
    );
    md.frame(TITLE_BAR, Size::new(900., 700.), false);
    finish(&mut md);
    let doc = md.doc();
    md.deliver(vec![
        Message::Markdown(
            doc,
            M::RightClickWord {
                block: 16,
                offset: 0,
                plain: LOWER_HALF_LINE.into(),
            },
        ),
        Message::Markdown(doc, M::Context(Some(LOWER_HALF_WORD))),
    ]);
    md.settle(vec![]);
    let order = assert_y_order(
        &mut md,
        &[
            "Look Up “Compare”",
            "Search “Compare”",
            "Search with Google",
            "Copy",
            MORE,
        ],
        true,
        "MD lower",
    );
    assert!(order[0] < LOWER_HALF_WORD.y && LOWER_HALF_WORD.y - order[0] < 40.);
    hover_row(&mut md, MORE);
    assert!(
        (assert_y_order(
            &mut md,
            &["Larger Text", "Smaller Text", "Print"],
            true,
            "MD sub"
        )[0] - order[4])
            .abs()
            < 1.
    );

    let mut md = markdown_app(900.);
    open_markdown_word(&mut md, iced::Point::new(420., 170.));
    let order = assert_y_order(
        &mut md,
        &[
            "Look Up “paragraph”",
            "Search “paragraph”",
            "Search with Google",
            "Copy",
            MORE,
        ],
        false,
        "MD upper",
    );
    assert!(order[0] > 170. && order[0] - 170. < 26.);

    let mut photo = photo_app(900.);
    for (pt, upward) in [
        (iced::Point::new(300., 120.), false),
        (iced::Point::new(880., 690.), true),
    ] {
        photo.send_image(I::Context(Some(pt)));
        assert_y_order(&mut photo, &["Copy Image", "Markup", MORE], upward, "Photo");
    }
}

#[test]
fn ui_invariant_every_right_click_menu_fits_keeps_commands_and_shows_no_ellipsis() {
    load_ui_fonts();

    // 1. Fit without scrolling in 900×700 windowed & 1512×982 full screen.
    for (size, full) in [
        (Size::new(900., 700.), false),
        (Size::new(1512., 982.), true),
    ] {
        let inside = |app: &mut App, first: &str, last: &str, what: &str| {
            let (f, l) = (
                label_bounds(app, first).unwrap_or_else(|| panic!("{what}: no {first}")),
                label_bounds(app, last).unwrap_or_else(|| panic!("{what}: no {last}")),
            );
            assert!(
                f.y >= 4.
                    && f.x >= 4.
                    && l.y + l.height <= size.height - 4.
                    && l.x + l.width <= size.width - 4.,
                "{what}"
            );
            (f.y, l.y + l.height)
        };
        let pdf = || {
            let mut app = handout_app(900., 700.);
            if full {
                app.frame(0., size, true);
                finish(&mut app);
                app.settle(vec![]);
            }
            app
        };
        let mut app = pdf();
        select_paragraph(&mut app);
        let at = reading_point(&mut app, 200., 107.);
        right_click(&mut app, at);
        let first = look_up_label(&mut app).unwrap();
        let (top, bottom) = inside(&mut app, &first, MORE, "selection");
        assert!(bottom - top + 7. * 26. + 2. * 7. + 30. <= size.height - 8.);
        open_submenu(&mut app, PAGE_TOOLS);
        inside(
            &mut app,
            PAGE_TOOLS,
            "Recognize Text on This Page",
            "Page Tools",
        );
        open_submenu(&mut app, MORE);
        inside(&mut app, MORE, "Print", "More");

        let mut app = pdf();
        let (bounds, _, _) = app.scroller();
        // Near the page's own corners: its side gaps grow with the pane
        //.
        let page = app.viewer().layout.page_area(0).unwrap();
        let (left, right) = (bounds.x + page.x + 26., bounds.x + page.right() - 36.);
        for (x, y) in [
            (left, bounds.y + 16.),
            (right, bounds.y + 16.),
            (left, bounds.y + bounds.height - 16.),
            (right, bounds.y + bounds.height - 16.),
        ] {
            right_click(&mut app, iced::Point::new(x, y));
            inside(&mut app, "Add Note", MORE, "corner");
            open_submenu(&mut app, MORE);
            inside(&mut app, MORE, "Print", "corner More");
            app.send_pdf(P::ContextClose);
        }
    }
    let mut md = markdown_app(900.);
    open_markdown_word(&mut md, iced::Point::new(880., 690.));
    let (f, c, l) = (
        label_bounds(&mut md, "Look Up “paragraph”").unwrap(),
        label_bounds(&mut md, "Copy").unwrap(),
        label_bounds(&mut md, MORE).unwrap(),
    );
    assert!(l.y >= 4. && f.y + f.height <= 696. && f.x + f.width <= 896. && f.y > c.y && c.y > l.y);
    hover_row(&mut md, MORE);
    let p = label_bounds(&mut md, "Print").unwrap();
    assert!(p.y + p.height <= 696. && p.x + p.width <= 896.);
    for mut app in [photo_app(900.), svg_app(900.)] {
        app.send_image(I::Context(Some(iced::Point::new(880., 690.))));
        let l = label_bounds(&mut app, MORE).unwrap();
        assert!(l.x + l.width <= 896. && l.y + l.height <= 696.);
        hover_row(&mut app, MORE);
        let p = label_bounds(&mut app, "Print").unwrap();
        assert!(p.x + p.width <= 896. && p.y + p.height <= 696.);
    }

    // 2. Markdown, Photo & SVG command ordering.
    let mut md = markdown_app(900.);
    md.send_markdown(M::Context(Some(iced::Point::new(420., 260.))));
    assert_y_order(&mut md, &["Copy All as Markdown", MORE], false, "MD page");
    assert!(!shown(&mut md, "Larger Text"));
    open_submenu(&mut md, MORE);
    assert_y_order(
        &mut md,
        &[
            "Larger Text",
            "Smaller Text",
            "Actual Size",
            "Share",
            "Print",
        ],
        false,
        "MD sub",
    );
    hover_row(&mut md, "Copy All as Markdown");
    assert!(!shown(&mut md, "Larger Text"));

    let mut photo = photo_app(900.);
    photo.send_image(I::Context(Some(iced::Point::new(420., 300.))));
    assert_y_order(
        &mut photo,
        &[
            "Ask Assistant",
            "Copy Image",
            "Markup",
            "Crop",
            "Rotate Left",
            "Rotate Right",
            "Sharpen Image",
            MORE,
        ],
        false,
        "Photo",
    );
    open_submenu(&mut photo, MORE);
    assert_y_order(
        &mut photo,
        &[
            "Zoom In",
            "Zoom Out",
            "Actual Size",
            "Fit Width",
            "Zoom to Fit",
            "Share",
            "Print",
        ],
        false,
        "Photo sub",
    );

    let mut svg = svg_app(900.);
    svg.send_image(I::Context(Some(iced::Point::new(420., 300.))));
    let export = prev::fl!("reading-export-image")
        .trim_end_matches('…')
        .to_owned();
    assert_y_order(
        &mut svg,
        &[
            "Ask Assistant",
            "Copy as PNG @2x",
            "Copy SVG Source",
            "Markup",
            "Rotate Left",
            "Rotate Right",
            "Export PNG @2x",
            &export,
            MORE,
        ],
        false,
        "SVG",
    );

    // 3. No ellipsis in any reader's menu or submenu.
    let no_ellipsis = |app: &mut App, before: &[String], what: &str| {
        let added = new_names(app, before);
        assert!(
            added.len() >= 2 && added.iter().all(|n| !n.contains('…') && !n.contains("...")),
            "{what}: {added:?}"
        );
    };
    let mut app = handout_app(900., 700.);
    select_paragraph(&mut app);
    let before = names(&mut app);
    let at = reading_point(&mut app, 200., 107.);
    right_click(&mut app, at);
    no_ellipsis(&mut app, &before, "PDF selection");
    open_submenu(&mut app, PAGE_TOOLS);
    no_ellipsis(&mut app, &before, "Page Tools");
    open_submenu(&mut app, MORE);
    no_ellipsis(&mut app, &before, "More");

    let mut app = handout_app(900., 700.);
    open_thumbnails(&mut app);
    let before = names(&mut app);
    let second = label_bounds(&mut app, "2").unwrap().center();
    right_click(&mut app, second);
    no_ellipsis(&mut app, &before, "thumbnail");
    open_submenu(&mut app, "Insert Pages");
    no_ellipsis(&mut app, &before, "Insert Pages");
    app.send_pdf(P::ContextClose);
    let title = label_bounds(&mut app, "Renal handout.pdf")
        .unwrap()
        .center();
    right_click(&mut app, title);
    assert!(
        new_names(&mut app, &before)
            .iter()
            .any(|n| n == "Customize Toolbar")
    );

    let mut md = markdown_app(900.);
    let before = names(&mut md);
    open_markdown_word(&mut md, iced::Point::new(420., 170.));
    no_ellipsis(&mut md, &before, "MD word");
    open_submenu(&mut md, MORE);
    no_ellipsis(&mut md, &before, "MD sub");
    for (mut app, what) in [(photo_app(900.), "Photo"), (svg_app(900.), "SVG")] {
        let before = names(&mut app);
        app.send_image(I::Context(Some(iced::Point::new(420., 300.))));
        no_ellipsis(&mut app, &before, what);
        open_submenu(&mut app, MORE);
        no_ellipsis(&mut app, &before, what);
    }
    let mut start = start_app(960., true);
    let before = names(&mut start);
    right_click_start_card(&mut start);
    no_ellipsis(&mut start, &before, "Start");
}

#[test]
fn ui_invariant_pdf_note_menus_swatches_folders_window_menus_diagrams_and_tiles() {
    use pdf_fixtures::{assemble_pdf, stream_object};
    load_ui_fonts();

    // 1. Note swatches & Move to Folder submenu.
    let mut app = super::super::cove_05_pkg_a::notes();
    let card = label_bounds(&mut app, "Page 1").unwrap().center();
    right_click(&mut app, card);
    assert!(
        [
            "Go to Page 1",
            "Edit Note",
            "Copy",
            "Change Color",
            "Delete Note"
        ]
        .iter()
        .all(|l| shown(&mut app, l))
    );
    let (heading, delete) = (
        label_bounds(&mut app, "Change Color").unwrap(),
        label_bounds(&mut app, "Delete Note").unwrap(),
    );
    assert!(heading.y < delete.y);
    let before = app.viewer().edits_sent();
    toolbar_click(
        &mut app,
        iced::Point::new(
            heading.center_x(),
            (heading.y + heading.height + delete.y) / 2.,
        ),
    );
    finish(&mut app);
    app.settle(vec![]);
    assert!(!app.pdf().context_open() && app.viewer().edits_sent() == before + 1);

    let mut app = super::super::cove_05_pkg_a::notes();
    let path = app.pdf().path().to_owned();
    app.send_pdf(P::EditSidebarNote(0, "note-a".into()));
    finish(&mut app);
    app.send_pdf_batch(vec![
        P::Edit(pasted_title("Hepcidin question")),
        P::Edit(EditMessage::CommitText),
        P::NewNoteFolder,
        P::NoteFolderName("Needs a second look".into()),
        P::SaveNoteFolderName,
    ]);
    finish(&mut app);
    let card = label_bounds(&mut app, "Hepcidin question")
        .unwrap()
        .center();
    right_click(&mut app, card);
    let (move_to, none) = (
        prev::fl!("notes-move-folder"),
        prev::fl!("notes-folder-none"),
    );
    hover_row(&mut app, &move_to);
    assert!(app.pdf().context_open() && shown(&mut app, "Delete Note"));
    let checked = |a: &mut App, label: &str| {
        let row = label_bounds(a, label).unwrap();
        laid_out_labels(a).iter().any(|(s, b)| {
            *s == ui::Icon::Check.codepoint().to_string()
                && b.x > row.x
                && (b.center_y() - row.center_y()).abs() < 2.
        })
    };
    assert!(checked(&mut app, &none));
    click_again(&mut app, "Needs a second look", &none);
    assert!(
        checked(&mut app, "Needs a second look")
            && !checked(&mut app, &none)
            && app.pdf().context_open()
    );
    let store = prev_store::note_folders::NoteFolderStore::load_from(
        &prev_store::note_folders::default_path().unwrap(),
    )
    .unwrap();
    assert_eq!(store.get(&path)[0].notes, ["note-a"]);
    click_again(&mut app, &none, "Needs a second look");
    assert!(checked(&mut app, &none) && !checked(&mut app, "Needs a second look"));

    // 2. Start card & tab-strip right-click menus.
    let mut start = start_app(960., true);
    right_click_start_card(&mut start);
    assert!(
        start.window().menu.is_some()
            && [
                "Open",
                "Show in Finder",
                "Remove from Recents",
                "Move to Trash"
            ]
            .iter()
            .all(|l| shown(&mut start, l))
    );
    let msgs = start.pass(&[Event::Window(window::Event::Unfocused)]);
    start.deliver(msgs);
    start.settle(vec![]);
    assert!(start.window().menu.is_none());

    let mut tabs = super::tab_drag_out::two_tabs(1100.);
    let theme = tabs.prev.theme.clone();
    draw_only(&mut tabs, &theme);
    let second = super::tab_drag_out::tab_name_at(&tabs, 1);
    right_click(&mut tabs, second);
    assert!(
        tabs.window().menu.is_some()
            && shown(&mut tabs, "Close Tab")
            && shown(&mut tabs, "Close Other Tabs")
    );
    toolbar_click_label(&mut tabs, "Close Other Tabs");
    finish(&mut tabs);
    tabs.settle(vec![]);
    assert!(tabs.window().menu.is_none() && tabs.window().tabs.len() == 1);

    // 3. Vector diagram hit detection & centered markup tiles.
    let bytes = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F 4 0 R /B 5 0 R >> >> /Contents 6 0 R >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>".to_vec(),
        stream_object("", br#"
            .10 .16 .23 rg BT /B 21 Tf 66 737 Td (Calcium and phosphorus) Tj ET
            BT /F 12 Tf 66 711 Td (Compare the two feedback pathways below.) Tj ET
            1.3 w .12 .38 .48 RG .89 .96 .98 rg 66 606 196 44 re B 66 524 196 44 re B 66 442 196 44 re B
            .12 .38 .48 rg 164 606 m 164 574 l S 158 578 m 170 578 l 164 568 l h f 164 524 m 164 492 l S 158 496 m 170 496 l 164 486 l h f
            BT /B 14 Tf 90 662 Td (Normal Ca-P Feedback) Tj ET
            .68 .30 .19 RG .99 .93 .88 rg 298 606 196 44 re B 298 524 196 44 re B 298 442 196 44 re B
            .68 .30 .19 rg 396 606 m 396 574 l S 390 578 m 402 578 l 396 568 l h f 396 524 m 396 492 l S 390 496 m 402 496 l 396 486 l h f
            BT /B 14 Tf 322 662 Td (What Breaks in CKD) Tj ET
            .10 .16 .23 rg BT /F 13 Tf 116 624 Td (Phosphate rises) Tj 10 -82 Td (FGF23 rises) Tj -22 -82 Td (Excretion increases) Tj ET
            BT /F 13 Tf 343 624 Td (Kidney injury) Tj -10 -82 Td (Filtration declines) Tj -9 -82 Td (Phosphate retention) Tj ET
            BT /F 12 Tf 66 400 Td (Review the role of the kidneys in phosphate balance.) Tj ET
        "#),
    ]);
    let mut diag = pdf_fixture_with(1100., "Feedback pathways.pdf", |p| {
        std::fs::write(p, bytes).unwrap()
    });
    diag.prev.settings.assistant_mode = prev_store::settings::AssistantMode::ExternalApp;
    diag.prev.settings.reading_assistant_app = None;
    let before = diag.viewer().edits_sent();
    for (x, y, is_diag) in [
        (485., 167., true),
        (143., 164., true),
        (164., 202., true),
        (280., 210., true),
        (350., 125., true),
        (105., 48., false),
        (133., 78., false),
        (556., 167., false),
    ] {
        let at = reading_point(&mut diag, x, y);
        right_click(&mut diag, at);
        assert!(
            diag.pdf().context_open()
                && shown(&mut diag, "Copy Image") == is_diag
                && !shown(&mut diag, "Sharpen Image")
        );
        if is_diag {
            assert!(shown(&mut diag, "Ask AI App") && diag.viewer().selection().is_none());
        }
        diag.send_pdf(P::ContextClose);
    }
    assert_eq!(diag.viewer().edits_sent(), before);

    for selection in [false, true] {
        let mut app = handout_app(900., 700.);
        if selection {
            select_paragraph(&mut app);
        }
        let pt = word(&mut app);
        right_click(&mut app, pt);
        let tree = inspect_geometry(&mut app);
        let buttons = [
            ("Highlight", ui::Icon::InkHighlighter),
            ("Underline", ui::Icon::FormatUnderlined),
            ("Strikethrough", ui::Icon::FormatStrikethrough),
        ]
        .map(|(name, icon)| {
            let (_, label, anc) = tree
                .text_ancestors
                .iter()
                .rev()
                .find(|(s, _, _)| s == name)
                .unwrap();
            let btn = *anc
                .iter()
                .rev()
                .find(|b| (b.height - 44.).abs() < 0.1)
                .unwrap();
            let code = icon.codepoint().to_string();
            let (_, glyph, _) = tree
                .text_ancestors
                .iter()
                .find(|(s, _, p)| *s == code && p.contains(&btn))
                .unwrap();
            assert!(
                glyph.center_y() < label.center_y()
                    && (glyph.center_x() - btn.center_x()).abs() <= 0.5
                    && (label.center_x() - btn.center_x()).abs() <= 0.5
            );
            btn
        });
        assert!(
            buttons
                .windows(2)
                .all(|p| (p[0].width - p[1].width).abs() < 0.1
                    && p[0].y == p[1].y
                    && (p[1].x - p[0].x - p[0].width - 2.).abs() < 0.1)
        );
    }
}

fn sibling_rows(width: f32, upward: bool) -> (App, [iced::Point; 2]) {
    load_ui_fonts();
    let mut app = handout_app(width, 700.);
    let x = if width < 500. {
        108.
    } else if upward {
        width - 50.
    } else {
        55.
    };
    right_click(
        &mut app,
        iced::Point::new(x, if upward { 670. } else { 110. }),
    );
    let (page, view) = (
        label_bounds(&mut app, PAGE_TOOLS).unwrap().center(),
        label_bounds(&mut app, MORE).unwrap().center(),
    );
    assert_eq!(view.y < page.y, upward);
    (app, [iced::Point::new(view.x, page.y), view])
}

fn assert_submenu(app: &mut App, expected: &str) {
    let cmds = ["Rotate Right", "Zoom In"];
    assert_eq!(cmds.map(|n| shown(app, n)), cmds.map(|n| n == expected));
    assert!(is_arrow(reading_cursor(app)));
}

#[test]
fn ui_invariant_right_click_submenu_switching_across_all_pointer_paths() {
    // 1. One move, small steps, from flyout, and after rotation across widths & orientations.
    for width in [900., 420.] {
        for upward in [false, true] {
            let (mut app, [page, view]) = sibling_rows(width, upward);
            move_pointer(&mut app, page);
            assert_submenu(&mut app, "Rotate Right");
            for steps in [1, 13] {
                for (from, to, cmd) in [(page, view, "Zoom In"), (view, page, "Rotate Right")] {
                    for step in 1..=steps {
                        move_pointer(&mut app, from + (to - from) * (step as f32 / steps as f32));
                        if step * 2 > steps {
                            assert_submenu(&mut app, cmd);
                        } else {
                            assert!(is_arrow(reading_cursor(&mut app)));
                        }
                    }
                }
            }
            for rotate in [false, true] {
                if rotate {
                    let before = app.viewer().edits_sent();
                    click_again(&mut app, "Rotate Right", "Rotate Right");
                    assert_eq!(app.viewer().edits_sent(), before + 1);
                } else {
                    hover_row(&mut app, "Rotate Right");
                }
                assert_submenu(&mut app, "Rotate Right");
                move_pointer(&mut app, view);
                assert_submenu(&mut app, "Zoom In");
                hover_row(&mut app, "Zoom Out");
                move_pointer(&mut app, page);
                assert_submenu(&mut app, "Rotate Right");
            }
        }
    }

    // 2. Diagonal turn or pause, return from diagonal, out-of-sync motion, and reversed leave order.
    for upward in [false, true] {
        for reverse in [false, true] {
            for pause in [false, true] {
                let (mut app, [page, view]) = sibling_rows(900., upward);
                let (from, to, old, new) = if reverse {
                    (view, page, "Zoom In", "Rotate Right")
                } else {
                    (page, view, "Rotate Right", "Zoom In")
                };
                move_pointer(&mut app, from);
                let first =
                    label_bounds(&mut app, if reverse { "Zoom In" } else { "Add Bookmark" })
                        .unwrap();
                let dx = if upward { -46. } else { first.x - from.x - 62. };
                let stop = iced::Point::new(from.x + dx, from.y + (to.y - from.y) * 0.65);
                move_pointer(&mut app, stop);
                assert_submenu(&mut app, old);
                if pause {
                    let msgs = app.pass(&[Event::Window(window::Event::RedrawRequested(
                        Instant::now() + Duration::from_millis(400),
                    ))]);
                    app.deliver(msgs);
                    app.settle(vec![]);
                    assert_submenu(&mut app, new);
                }
                move_pointer(&mut app, iced::Point::new(stop.x, to.y));
                assert_submenu(&mut app, new);
            }
        }
        let (mut app, [page, view]) = sibling_rows(900., upward);
        let toward = if upward { -1. } else { 1. };
        for steps in [1, 40] {
            move_pointer(&mut app, page);
            let rotate = label_bounds(&mut app, "Rotate Right").unwrap().center();
            for step in 1..=steps {
                move_pointer(
                    &mut app,
                    page + (rotate - page) * (step as f32 / steps as f32),
                );
                assert_submenu(&mut app, "Rotate Right");
            }
            move_pointer(&mut app, iced::Point::new(view.x + toward * 60., view.y));
            assert_submenu(&mut app, "Zoom In");
            hover_row(&mut app, "Zoom Out");
            move_pointer(&mut app, iced::Point::new(page.x + toward * 65., page.y));
            assert_submenu(&mut app, "Rotate Right");
        }
    }

    // Bottom edge flyout reachability.
    let mut app = handout_app(420., 350.);
    right_click(&mut app, iced::Point::new(108., 185.));
    let (page, view) = (hover_row(&mut app, PAGE_TOOLS), hover_row(&mut app, MORE));
    assert_submenu(&mut app, "Zoom In");
    let zoom = label_bounds(&mut app, "Zoom In").unwrap();
    assert!(zoom.y < page.y && page.y < view.y);
    let mut at = view.center();
    for next in [iced::Point::new(zoom.center_x(), at.y), zoom.center()] {
        let steps = (at.distance(next) / 4.).ceil() as usize;
        for i in 1..=steps {
            move_pointer(&mut app, at + (next - at) * (i as f32 / steps as f32));
            assert_submenu(&mut app, "Zoom In");
        }
        at = next;
    }
    move_pointer(&mut app, page.center());
    assert_submenu(&mut app, "Rotate Right");

    // Motion inside entered row & delayed leave arriving last.
    let (mut app, [page, view]) = sibling_rows(900., false);
    let mut earlier = move_pointer(&mut app, page);
    earlier.retain(|m| matches!(m, Message::Pdf(_, P::ContextDrill { .. })));
    move_pointer(&mut app, view);
    assert_submenu(&mut app, "Zoom In");
    app.deliver(earlier);
    assert_submenu(&mut app, "Rotate Right");
    move_pointer(&mut app, iced::Point::new(view.x - 1., view.y));
    assert_submenu(&mut app, "Zoom In");

    let (mut app, [page, view]) = sibling_rows(900., false);
    move_pointer(&mut app, page);
    app.pointer = mouse::Cursor::Available(view);
    let mut msgs = app.pass(&[Event::Mouse(mouse::Event::CursorMoved { position: view })]);
    msgs.retain(|m| matches!(m, Message::Pdf(_, P::ContextDrill { .. })));
    assert_eq!(msgs.len(), 2);
    msgs.reverse();
    app.deliver(msgs);
    app.settle(vec![]);
    assert_submenu(&mut app, "Zoom In");
}

#[test]
fn ui_invariant_right_click_hover_submenus_in_all_readers() {
    load_ui_fonts();
    for bottom in [false, true] {
        for (format, mut app, other, cmd) in [
            ("PDF", handout_app(900., 700.), "Add Note", "Zoom In"),
            (
                "Markdown",
                markdown_app(900.),
                "Copy All as Markdown",
                "Larger Text",
            ),
            ("Photo", photo_app(900.), "Copy Image", "Zoom In"),
            ("SVG", svg_app(900.), "Copy SVG Source", "Zoom In"),
        ] {
            let pt = if bottom {
                iced::Point::new(850., 670.)
            } else {
                iced::Point::new(55., 110.)
            };
            right_click(&mut app, pt);
            let parent = hover_row(&mut app, MORE);
            let (first, last) = (
                label_bounds(&mut app, cmd).unwrap(),
                label_bounds(&mut app, "Print").unwrap(),
            );
            assert!(
                label_bounds(&mut app, MORE) == Some(parent)
                    && (first.x < parent.x) == bottom
                    && (last.y < first.y) == bottom
            );
            assert!(
                (first.x - parent.x).abs() > 175.
                    && (first.center_y() - parent.center_y()).abs() <= 1.
            );
            for r in [first, last] {
                assert!(r.x >= 4. && r.y >= 4. && r.x + r.width <= 896. && r.y + r.height <= 696.);
            }
            toolbar_click(&mut app, parent.center());
            assert_eq!(label_bounds(&mut app, cmd), Some(first));
            hover_row(&mut app, other);
            assert!(!shown(&mut app, cmd));
            hover_row(&mut app, MORE);
            for step in 0..=20 {
                move_pointer(
                    &mut app,
                    parent.center() + (first.center() - parent.center()) * (step as f32 / 20.),
                );
                assert!(is_arrow(reading_cursor(&mut app)));
            }
            let zoom = |a: &mut App| match format {
                "PDF" => a.viewer().layout.zoom,
                "Markdown" => f32::from(a.prev.settings.markdown_text_size),
                _ => a.prev.images_mut(a.doc()).unwrap().zoom(),
            };
            let before = zoom(&mut app);
            toolbar_click(&mut app, first.center());
            finish(&mut app);
            let once = zoom(&mut app);
            assert!(shown(&mut app, MORE) && shown(&mut app, cmd) && once > before);
            click_again(&mut app, cmd, cmd);
            assert!(zoom(&mut app) > once);
            let smaller = if format == "Markdown" {
                "Smaller Text"
            } else {
                "Zoom Out"
            };
            click_again(&mut app, smaller, smaller);
            assert!((zoom(&mut app) - once).abs() < 0.001);
            click_again(&mut app, "Actual Size", cmd);
            assert_eq!(zoom(&mut app), if format == "Markdown" { 16. } else { 1. });
            if format != "Markdown" {
                if matches!(format, "Photo" | "SVG") {
                    click_again(&mut app, "Fit Width", cmd);
                    assert_eq!(image_fit(&mut app), Some(SavedFit::Width));
                }
                let fit = if format == "PDF" {
                    "Fit Page"
                } else {
                    "Zoom to Fit"
                };
                click_again(&mut app, fit, cmd);
            }
        }
    }
    for y in [120., 670.] {
        let mut app = photo_app(420.);
        right_click(&mut app, iced::Point::new(80., y));
        let (parent, child) = (
            hover_row(&mut app, MORE),
            label_bounds(&mut app, "Zoom In").unwrap(),
        );
        let before = app.prev.images_mut(app.doc()).unwrap().zoom();
        toolbar_click(&mut app, parent.center());
        assert!(
            app.prev.images_mut(app.doc()).unwrap().zoom() == before && shown(&mut app, "Zoom In")
        );
        toolbar_click(&mut app, child.center());
        assert!(app.prev.images_mut(app.doc()).unwrap().zoom() > before && shown(&mut app, MORE));
    }
}

#[test]
fn ui_invariant_right_click_repeated_rotations_save_only_the_clicked_page() {
    load_ui_fonts();
    for rapid in [false, true] {
        let (mut app, at) = on_second_page();
        right_click(&mut app, at);
        open_submenu(&mut app, PAGE_TOOLS);
        let before = app.viewer().edits_sent();
        let row = label_bounds(&mut app, "Rotate Right").unwrap().center();
        toolbar_click(&mut app, row);
        if rapid {
            assert!(app.viewer().page_change_pending());
        } else {
            finish(&mut app);
        }
        toolbar_click(&mut app, row);
        finish(&mut app);
        assert!(app.viewer().edits_sent() == before + 2 && shown(&mut app, "Rotate Right"));
        if rapid {
            click_again(&mut app, "Rotate Right", "Rotate Left");
        }
        let doc = app.doc();
        app.deliver(vec![Message::Pdf(doc, P::ContextClose)]);
        app.shortcut(Action::Save);
        super::damaged_files::wait(&mut app, |a| {
            a.pdf().save_state() == prev::saving::SaveState::Saved
        });
        let saved = mupdf::pdf::PdfDocument::open(app.pdf().path().to_str().unwrap()).unwrap();
        assert_eq!(
            [0, 1].map(|i| saved.load_pdf_page(i).unwrap().rotation().unwrap()),
            [0, if rapid { 270 } else { 180 }]
        );
    }
}

#[test]
fn ui_invariant_right_click_page_targeting_repeats_one_shots_and_photo_markup_zoom() {
    load_ui_fonts();

    // 1. History navigation cannot turn an offscreen page; queued rotation drops on navigation.
    let (mut app, at) = on_second_page();
    right_click(&mut app, at);
    open_submenu(&mut app, MORE);
    let before = app.viewer().edits_sent();
    click_again(&mut app, "Back", "Forward");
    assert!(
        !app.viewer()
            .layout
            .visible_pages(&app.viewer().view)
            .contains(&1)
    );
    hover_row(&mut app, PAGE_TOOLS);
    toolbar_click_label(&mut app, "Rotate Right");
    finish(&mut app);
    assert_eq!(app.viewer().edits_sent(), before);
    hover_row(&mut app, MORE);
    click_again(&mut app, "Forward", "Back");
    assert_eq!(app.viewer().current, 1);
    hover_row(&mut app, PAGE_TOOLS);
    click_again(&mut app, "Rotate Left", "Rotate Right");
    assert_eq!(app.viewer().edits_sent(), before + 1);

    let (mut app, at) = on_second_page();
    right_click(&mut app, at);
    open_submenu(&mut app, PAGE_TOOLS);
    let before = app.viewer().edits_sent();
    toolbar_click_label(&mut app, "Rotate Right");
    toolbar_click_label(&mut app, "Rotate Right");
    assert!(app.viewer().page_change_pending() && app.viewer().edits_sent() == before + 1);
    app.tell_pdf(PdfMessage::GoTo {
        page: 0,
        point: None,
    });
    finish(&mut app);
    assert!(!app.pdf().context_open() && app.viewer().edits_sent() == before + 1);

    // 2. Insert Blank repeats after newly inserted page; Insert from File & one-shots dismiss; Recognize stays open.
    let mut app = handout_app(900., 700.);
    open_thumbnails(&mut app);
    let second = label_bounds(&mut app, "2").unwrap().center();
    right_click(&mut app, second);
    hover_row(&mut app, "Insert Pages");
    for count in [3, 4] {
        click_again(&mut app, "Insert Blank Page", "Insert from File");
        assert_eq!(
            (app.viewer().page_count(), app.pdf().context_target()),
            (count, Some((count - 1, None)))
        );
        assert_eq!(app.viewer().selected_pages, [count - 1].into());
    }
    one_shot(&mut app, "Insert from File");
    assert!(!app.pdf().context_open());

    for label in ["Share", "Print"] {
        for mut app in [
            handout_app(900., 700.),
            markdown_app(900.),
            photo_app(900.),
            svg_app(900.),
        ] {
            right_click(&mut app, iced::Point::new(55., 110.));
            hover_row(&mut app, MORE);
            one_shot(&mut app, label);
        }
    }
    let mut app = handout_app(900., 700.);
    let at = word(&mut app);
    right_click(&mut app, at);
    one_shot(&mut app, "Copy");
    for (mut app, label) in [
        (markdown_app(900.), "Copy All as Markdown"),
        (photo_app(900.), "Copy Image"),
        (svg_app(900.), "Copy SVG Source"),
        (svg_app(900.), "Export PNG @2x"),
    ] {
        right_click(&mut app, iced::Point::new(55., 110.));
        one_shot(&mut app, label);
    }
    for mut app in [markdown_app(900.), photo_app(900.), svg_app(900.)] {
        right_click(&mut app, iced::Point::new(55., 110.));
        hover_row(&mut app, MORE);
        app.shortcut(Action::ZoomIn);
        finish(&mut app);
        assert!(!shown(&mut app, MORE));
    }
    let mut app = handout_app(900., 700.);
    let at = word(&mut app);
    right_click(&mut app, at);
    open_submenu(&mut app, PAGE_TOOLS);
    hover_row(&mut app, "Recognize Text on This Page");
    app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    let msgs = app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    assert!(msgs.iter().any(|m| matches!(
        m,
        Message::Pdf(
            _,
            P::ContextPick(prev::pdf::MenuPick::Page(
                prev::pdf::ContextCommand::RecognizeText
            ))
        )
    )));
    assert!(
        shown(&mut app, "Rotate Right")
            && shown(&mut app, PAGE_TOOLS)
            && is_arrow(reading_cursor(&mut app))
    );

    // 3. Zoom on marked-up photo routes to markup viewer.
    let mut photo = photo_app(900.);
    let doc = photo.doc();
    photo.send_image(I::ToggleMarkup);
    super::damaged_files::wait(&mut photo, |a| {
        a.prev.images_mut(doc).unwrap().markup_ready_shown()
    });
    finish(&mut photo);
    let zoom = |a: &mut App| {
        a.prev
            .images_mut(doc)
            .unwrap()
            .agent_markup()
            .unwrap()
            .1
            .unwrap()
            .layout
            .zoom
    };
    right_click(&mut photo, iced::Point::new(420., 300.));
    hover_row(&mut photo, MORE);
    let before = zoom(&mut photo);
    click_again(&mut photo, "Zoom In", "Zoom Out");
    assert!(zoom(&mut photo) > before);
    click_again(&mut photo, "Zoom Out", "Actual Size");
    assert!((zoom(&mut photo) - before).abs() < 0.001);
    click_again(&mut photo, "Actual Size", "Zoom to Fit");
    let scale = photo
        .prev
        .images_mut(doc)
        .unwrap()
        .agent_markup()
        .unwrap()
        .2;
    assert!((prev_pdf::engine::zoom_to_scale(zoom(&mut photo)) - scale).abs() < 0.001);
    click_again(&mut photo, "Zoom to Fit", "Zoom In");
    assert_eq!(
        photo
            .prev
            .images_mut(doc)
            .unwrap()
            .agent_markup()
            .unwrap()
            .1
            .unwrap()
            .fit,
        prev::pdf::layout::Fit::Page
    );
}

#[test]
fn ui_invariant_310_switching_submenus_paints_only_the_new_commands() {
    use super::motion::Stage;
    load_ui_fonts();
    let mut stage = Stage::new(handout_app(900., 700.), true);
    right_click(&mut stage.app, iced::Point::new(55., 110.));
    stage.rest();
    let page = label_bounds(&mut stage.app, PAGE_TOOLS).unwrap().center();
    let view = label_bounds(&mut stage.app, MORE).unwrap().center();
    let page = iced::Point::new(view.x, page.y);
    move_pointer(&mut stage.app, page);
    stage.rest();
    for at in [view, page] {
        stage.app.pointer = mouse::Cursor::Available(at);
        stage.frame(vec![Event::Mouse(mouse::Event::CursorMoved {
            position: at,
        })]);
        let first = stage.picture();
        stage.rest();
        let settled = stage.picture();
        let changed = first
            .as_chunks::<{ 900 * 4 }>()
            .0
            .iter()
            .zip(settled.as_chunks::<{ 900 * 4 }>().0)
            .filter(|(a, b)| a[280 * 4..490 * 4] != b[280 * 4..490 * 4])
            .count();
        assert_eq!(changed, 0, "submenu at {at:?} still sliding or fading");
    }
}

#[test]
fn ui_invariant_310_returning_diagonally_keeps_the_same_submenu() {
    for upward in [false, true] {
        for steps in [5, 10, 12, 20] {
            let (mut app, [_, view]) = sibling_rows(900., upward);
            move_pointer(&mut app, view);
            let print = label_bounds(&mut app, "Print").unwrap().center();
            for i in 1..=steps {
                move_pointer(&mut app, view + (print - view) * (i as f32 / steps as f32));
                assert_submenu(&mut app, "Zoom In");
            }
            for i in 1..=steps {
                move_pointer(&mut app, print + (view - print) * (i as f32 / steps as f32));
                assert_submenu(&mut app, "Zoom In");
            }
        }
    }
    for mut app in [markdown_app(900.), photo_app(900.), svg_app(900.)] {
        right_click(&mut app, iced::Point::new(55., 110.));
        let view = hover_row(&mut app, MORE).center();
        let print = hover_row(&mut app, "Print").center();
        for i in 1..=20 {
            move_pointer(&mut app, print + (view - print) * (i as f32 / 20.));
            assert!(shown(&mut app, "Print"), "step {i}");
        }
    }
}

#[test]
fn ui_invariant_310_narrow_markdown_can_reach_print_diagonally() {
    for steps in [10, 12, 20] {
        let mut app = markdown_app(420.);
        right_click(&mut app, iced::Point::new(18., 110.));
        let view = hover_row(&mut app, MORE).center();
        let print = label_bounds(&mut app, "Print").unwrap().center();
        for i in (0..=steps).chain((0..steps).rev()) {
            move_pointer(&mut app, view + (print - view) * (i as f32 / steps as f32));
            assert!(
                shown(&mut app, "Print") && is_arrow(reading_cursor(&mut app)),
                "{steps} steps, step {i}"
            );
        }
    }
}
