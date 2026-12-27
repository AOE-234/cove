//! The bar and menu mismatches the continuity audit found,
//! each checked on what the reader sees or what a click does.

use super::context_menus::right_click;
use super::*;

const PRESS: [Event; 2] = [
    Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
    Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
];

fn shown(app: &mut App, label: &str) -> bool {
    label_bounds(app, label).is_some()
}

/// What a click at `x` on the bar would send, without sending it.
fn bar_click(app: &mut App, x: f32) -> Vec<Message> {
    app.pointer = mouse::Cursor::Available(iced::Point::new(x, 27.));
    app.pass(&PRESS)
}

/// The first place along the bar, from its left end, where a click sends
/// a message `wanted` accepts.
fn first_on_bar(app: &mut App, wanted: impl Fn(&Message) -> bool) -> Option<f32> {
    let width = app.window().size.width as u32;
    (2..width)
        .step_by(2)
        .map(|x| x as f32)
        .find(|&x| bar_click(app, x).iter().any(&wanted))
}

/// What a click on the open menu's `row` would send, without sending it.
fn row_click(app: &mut App, row: &str) -> Vec<Message> {
    let at = label_bounds(app, row).unwrap_or_else(|| panic!("no {row} row"));
    app.pointer = mouse::Cursor::Available(at.center());
    app.pass(&PRESS)
}

fn open_more(app: &mut App) {
    let doc = app.doc();
    app.deliver(vec![Message::Image(doc, I::ToggleOverflow)]);
    app.settle(vec![]);
}

/// D1: File ▸ Export says what the ⋯ menu says for the document in front.
#[test]
fn ui_invariant_341_file_export_names_an_image_for_markdown_and_svg() {
    let image = prev::fl!("reading-export-image");
    let plain = prev::fl!("menu-export");
    assert_eq!(
        (image.as_str(), plain.as_str()),
        ("Export Image…", "Export…")
    );
    let markdown = markdown_app(900.).prev.menu_state();
    assert!(markdown.enabled_for("back") && markdown.enabled_for("forward"));
    assert_eq!(markdown.export_title(), image);
    assert_eq!(svg_app(900.).prev.menu_state().export_title(), image);
    assert_eq!(photo_app(900.).prev.menu_state().export_title(), plain);
    assert_eq!(fixture(900.).prev.menu_state().export_title(), plain);
    // The ⋯ menus say the same.
    let mut md = markdown_app(900.);
    md.send_markdown(M::More(true));
    assert!(shown(&mut md, &image));
    let mut svg = svg_app(900.);
    open_more(&mut svg);
    assert!(shown(&mut svg, &image));
    let mut photo = photo_app(900.);
    open_more(&mut photo);
    assert!(shown(&mut photo, &plain) && !shown(&mut photo, &image));
}

/// D3: Markdown's ⋯ menu has the Undo and Redo row the PDF and photo menus
/// start with, above its groups.
#[test]
fn ui_invariant_341_markdown_more_has_the_undo_and_redo_row() {
    let mut md = markdown_app(900.);
    md.send_markdown(M::More(true));
    let row = |app: &mut App, label: &str| {
        label_bounds(app, label).unwrap_or_else(|| panic!("no {label} row"))
    };
    let (undo, redo) = (row(&mut md, "Undo"), row(&mut md, "Redo"));
    let (start, paper) = (row(&mut md, "Start Screen"), row(&mut md, "Paper"));
    assert!((undo.y - redo.y).abs() < 1. && undo.x < redo.x, "one row");
    assert!(start.y < undo.y && undo.y < paper.y, "{start:?} {undo:?}");
    // Nothing to undo while only reading: a click sends nothing.
    md.pointer = mouse::Cursor::Available(undo.center());
    assert!(
        !md.pass(&PRESS)
            .iter()
            .any(|m| matches!(m, Message::Markdown(_, M::Replay { .. })))
    );
}

/// D2 and D7: a photo's and an SVG's ⋯ menu has Inspector at its top level,
/// and holds the Assistant, then Share, only while the bar has no room for
/// their buttons, as on the PDF bar.
#[test]
fn ui_invariant_341_photo_and_svg_bar_has_the_assistant_and_more_the_inspector() {
    let assistant = |m: &Message| matches!(m, Message::Image(_, I::OpenReadingAssistant));
    let share = |m: &Message| matches!(m, Message::Image(_, I::Share));
    for (name, open) in [("photo", photo_app as fn(f32) -> App), ("svg", svg_app)] {
        // Room on the bar: the Assistant leads the tools, before Fit.
        let mut wide = open(1100.);
        let at = first_on_bar(&mut wide, assistant).unwrap_or_else(|| panic!("{name}: no button"));
        let fit = first_on_bar(&mut wide, |m| {
            matches!(m, Message::Image(_, I::ActualSize | I::FitToWindow))
        })
        .unwrap();
        assert!(at < fit, "{name}: Assistant {at}, Fit {fit}");
        open_more(&mut wide);
        assert!(shown(&mut wide, "Inspector"), "{name}: Inspector row");
        assert!(!shown(&mut wide, "Assistant"), "{name}: repeated in More");
        assert!(!shown(&mut wide, "Share…"), "{name}: repeated in More");

        // A narrow bar: the buttons step into ⋯ as named rows.
        let mut narrow = open(420.);
        assert_eq!(first_on_bar(&mut narrow, assistant), None, "{name}");
        assert_eq!(first_on_bar(&mut narrow, share), None, "{name}: Share");
        open_more(&mut narrow);
        assert!(shown(&mut narrow, "Inspector"), "{name}: narrow Inspector");
        assert!(row_click(&mut narrow, "Assistant").iter().any(assistant));
        assert!(row_click(&mut narrow, "Share…").iter().any(share));
    }
}

/// B1: the photo bar's one rotate button turns right, as the PDF bar's
/// does. Full screen shows Rotate Left beside it, and so does a window as
/// wide, as on the PDF bar.
#[test]
fn ui_invariant_341_photo_rotate_turns_right_and_full_screen_shows_both() {
    use image_window::Edit;
    let left = |m: &Message| matches!(m, Message::Image(_, I::Edit(Edit::RotateLeft)));
    let right = |m: &Message| matches!(m, Message::Image(_, I::Edit(Edit::RotateRight)));
    let mut app = photo_app(1100.);
    assert_eq!(first_on_bar(&mut app, left), None);
    assert!(first_on_bar(&mut app, right).is_some());
    for (width, fullscreen) in [(1100., true), (1512., true), (1512., false)] {
        app.frame(
            if fullscreen { 0. } else { TITLE_BAR },
            Size::new(width, 900.),
            fullscreen,
        );
        finish(&mut app);
        let (l, r) = (
            first_on_bar(&mut app, left).expect("Rotate Left"),
            first_on_bar(&mut app, right).expect("Rotate Right"),
        );
        assert!(
            l < r && r - l <= 44.,
            "{width} fullscreen={fullscreen}: left {l}, right {r}"
        );
    }
}

/// B2: in full screen the Markdown bar starts at the screen's edge, where
/// the PDF bar starts, not after the room the window buttons take in a
/// window. A photo's name moves left with it.
#[test]
fn ui_invariant_341_full_screen_bars_start_at_the_left_edge() {
    let outline = |m: &Message| matches!(m, Message::Markdown(_, M::Outline));
    let mut md = markdown_app(1512.);
    let windowed = first_on_bar(&mut md, outline).expect("outline button");
    md.frame(0., Size::new(1512., 900.), true);
    finish(&mut md);
    let full = first_on_bar(&mut md, outline).expect("outline button");
    assert!(windowed > 79., "after the window buttons: {windowed}");
    assert!(full <= 14., "at the screen's edge: {full}");

    let mut pdf = fixture(1512.);
    pdf.frame(0., Size::new(1512., 900.), true);
    finish(&mut pdf);
    let sidebar = first_on_bar(&mut pdf, |m| {
        matches!(m, Message::Pdf(_, P::ShowSidebar(_)))
    })
    .expect("PDF sidebar button");
    assert!((full - sidebar).abs() <= 12., "md {full}, pdf {sidebar}");

    let mut start = start_app(1512., true);
    let before = label_bounds(&mut start, "Cove").unwrap().x;
    start.frame(0., Size::new(1512., 900.), true);
    start.settle(vec![]);
    assert!(label_bounds(&mut start, "Cove").unwrap().x < before - 60.);

    let mut photo = photo_app(1512.);
    let name = |app: &mut App| label_bounds(app, "lab-bench.png").unwrap().x;
    let before = name(&mut photo);
    photo.frame(0., Size::new(1512., 900.), true);
    finish(&mut photo);
    let after = name(&mut photo);
    assert!(after < before - 20., "name at {before}, then {after}");
}

/// B4: at one window width the Markdown Search field shows ⌘F as the PDF
/// field does (the audit's 1040-point window).
#[test]
fn ui_invariant_341_markdown_search_shows_its_shortcut_like_the_pdf_bar() {
    assert!(shown(&mut fixture(1040.), "⌘F"), "PDF");
    assert!(shown(&mut markdown_app(1040.), "⌘F"), "Markdown");
}

/// D6: right-clicking a document's tab offers Show in Finder for that
/// tab's own file, in front or not. A Start tab has no file, so no row.
#[test]
fn ui_invariant_341_a_tabs_right_click_menu_shows_its_file_in_finder() {
    let mut tabs = super::tab_drag_out::two_tabs(1100.);
    let theme = tabs.prev.theme.clone();
    draw_only(&mut tabs, &theme);
    let id = tabs.id;
    let front = tabs.doc();
    let (index, other) = tabs
        .window()
        .tabs
        .iter()
        .enumerate()
        .find_map(|(i, tab)| (tab.id != front).then_some((i, tab.id)))
        .expect("a tab behind");
    let at = super::tab_drag_out::tab_name_at(&tabs, index);
    right_click(&mut tabs, at);
    for label in ["Close Tab", "Close Other Tabs", "Show in Finder"] {
        assert!(shown(&mut tabs, label), "{label}");
    }
    let Content::Document(document) = &tabs.window().tabs[index].content else {
        panic!("a document tab")
    };
    let expected = document.shown_path().to_path_buf();
    let front_file = tabs.prev.tab_file(id, front).map(Path::to_path_buf);
    assert_eq!(tabs.prev.tab_file(id, other), Some(expected.as_path()));
    assert_ne!(front_file, Some(expected), "the tab's own file");
    tabs.send(Message::WindowMenu(id, None));
    tabs.settle(vec![]);

    // A tab showing Start has no file: Close Tab, and nothing about Finder.
    let start = tabs.prev.new_tab(Content::Start(Default::default()));
    let start_id = start.id;
    tabs.prev.windows.get_mut(&id).unwrap().tabs.push(start);
    tabs.settle(vec![]);
    draw_only(&mut tabs, &theme);
    assert_eq!(tabs.prev.tab_file(id, start_id), None);
    let last = tabs.window().tabs.len() - 1;
    let strip = tabs.window().strip.bounds.get().expect("tab row");
    let pill = (strip.width - 44.0 - 2.0 * last as f32) / (last + 1) as f32;
    let at = iced::Point::new(
        strip.x + 8.0 + last as f32 * (pill + 2.0) + pill / 2.0,
        strip.y + 16.0,
    );
    right_click(&mut tabs, at);
    assert!(shown(&mut tabs, "Close Tab"), "the Start tab's menu");
    assert!(!shown(&mut tabs, "Show in Finder"));
}

/// D4: B steps a photo's backdrop as it steps an SVG's, and ⇧B steps back.
#[test]
fn ui_invariant_341_b_changes_a_photos_backdrop() {
    for (name, open) in [("photo", photo_app as fn(f32) -> App), ("svg", svg_app)] {
        let mut app = open(900.);
        let backdrop = |app: &App| {
            let Content::Document(document) = &app.window().active_tab().content else {
                panic!("a document")
            };
            document.images.as_ref().unwrap().backdrop()
        };
        let first = backdrop(&app);
        app.shortcut(Action::CycleBackdrop(false));
        let second = backdrop(&app);
        assert_ne!(first, second, "{name}: B");
        app.shortcut(Action::CycleBackdrop(true));
        assert_eq!(backdrop(&app), first, "{name}: ⇧B");
    }
}

#[test]
fn markdown_assistant_precedes_edit() {
    let mut app = markdown_app(1100.);
    let assistant = first_on_bar(&mut app, |m| {
        matches!(m, Message::Markdown(_, M::OpenReadingAssistant))
    })
    .unwrap();
    let edit = first_on_bar(&mut app, |m| {
        matches!(m, Message::Markdown(_, M::ToggleEdit))
    })
    .unwrap();
    assert!(assistant < edit && edit - assistant <= 44.);
}

#[test]
fn command_hand_tracks_the_first_point_and_stops_on_new_input() {
    let md = App::open("long.md", |path| {
        std::fs::write(path, "Notes\n\n".repeat(120)).unwrap()
    });
    let jpeg = App::open("portrait.jpg", |path| {
        ImageFixture::rgb(path, 600, 1200, [42, 80, 160]);
    });
    for mut app in [fixture(900.), jpeg, photo_app(900.), svg_app(900.), md] {
        for _ in 0..12 {
            let (view, content, offset) = app.scroller();
            if content.height - view.height - offset.y > 200. {
                break;
            }
            app.shortcut(Action::ZoomIn);
        }
        let (view, content, before) = app.scroller();
        assert!(content.height - view.height - before.y > 100.);
        let at = view.center();
        app.pointer = mouse::Cursor::Available(at);
        app.shortcut(Action::Pointer(false));
        app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        move_pointer(&mut app, iced::Point::new(at.x, at.y - 25.));
        assert!(!matches!(
            reading_cursor(&mut app),
            mouse::Interaction::Grab | mouse::Interaction::Grabbing
        ));
        app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        assert_eq!(app.offset(), before);
        move_pointer(&mut app, at);
        let key = Event::Keyboard(iced::keyboard::Event::ModifiersChanged(
            iced::keyboard::Modifiers::COMMAND,
        ));
        let start = app.pass(&[key, PRESS[0].clone()]);
        app.deliver(start);
        for dy in [1., 18., 35.] {
            let point = iced::Point::new(at.x, at.y - dy);
            app.pointer = mouse::Cursor::Available(point);
            let messages = app.pass(&[Event::Mouse(mouse::Event::CursorMoved { position: point })]);
            app.deliver(messages);
            assert!(
                (app.offset().y - before.y - dy).abs() < 0.51,
                "missing hand displacement at {dy}"
            );
        }
        let release = app.pass(std::slice::from_ref(&PRESS[1]));
        app.deliver(release);
        let now = Instant::now();
        let tick = |ms| {
            Event::Window(iced::window::Event::RedrawRequested(
                now + Duration::from_millis(ms),
            ))
        };
        let glide = app.pass(&[tick(10)]);
        app.deliver(glide);
        let after = app.offset();
        assert!(after.y > before.y + 35.);
        let stop = app.pass(&[PRESS[0].clone(), tick(20), tick(30)]);
        app.deliver(stop);
        assert_eq!(app.offset(), after);
        app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    }
}

#[test]
fn command_hand_changes_on_the_key_and_press_without_waiting_for_motion() {
    let mut selecting = photo_app(1100.);
    selecting.send(Message::Image(selecting.doc(), I::ToggleSelecting));
    for mut app in [fixture(1100.), photo_app(1100.), svg_app(1100.), selecting] {
        move_pointer(&mut app, iced::Point::new(500., 350.));
        let command = |mods| Event::Keyboard(iced::keyboard::Event::ModifiersChanged(mods));
        let key = app.pass(&[command(iced::keyboard::Modifiers::COMMAND)]);
        assert_eq!(reading_cursor(&mut app), mouse::Interaction::Grab);
        app.deliver(key);
        app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        assert_eq!(reading_cursor(&mut app), mouse::Interaction::Grabbing);
        move_pointer(&mut app, iced::Point::new(520., 355.));
        assert_eq!(reading_cursor(&mut app), mouse::Interaction::Grabbing);
        app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        assert_eq!(reading_cursor(&mut app), mouse::Interaction::Grab);
        app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        app.settle(vec![
            Event::Window(window::Event::Unfocused),
            Event::Window(window::Event::Focused),
        ]);
        let hover = move_pointer(&mut app, iced::Point::new(500., 350.));
        assert!(!hover.iter().any(|m| matches!(
            m,
            Message::Pdf(_, P::Viewer(PdfMessage::Pan { .. }))
                | Message::Image(_, I::Canvas(prev::image::canvas::CanvasEvent::Pan { .. }))
        )));
        assert!(!matches!(
            reading_cursor(&mut app),
            mouse::Interaction::Grab | mouse::Interaction::Grabbing
        ));
    }
}

#[test]
fn inactive_reader_hover_first_click_and_typing_reach_search() {
    let mut app = fixture(1100.);
    let at = search_bounds(&mut app).center();
    app.settle(vec![Event::Window(window::Event::Unfocused)]);
    app.send(Message::WindowUnfocused(app.id));
    move_pointer(&mut app, at);
    assert_eq!(reading_cursor(&mut app), mouse::Interaction::Text);
    app.settle(vec![
        PRESS[0].clone(),
        Event::Window(window::Event::Focused),
        PRESS[1].clone(),
        typed("q"),
    ]);
    app.send(Message::WindowFocused(app.id));
    assert_eq!(app.viewer().search.query, "q");

    let mut photo = photo_app(1100.);
    let x = first_on_bar(&mut photo, |m| {
        matches!(m, Message::Image(_, I::OpenReadingAssistant))
    })
    .unwrap();
    photo.settle(vec![Event::Window(window::Event::Unfocused)]);
    photo.send(Message::WindowUnfocused(photo.id));
    let click = photo.mouse_click(iced::Point::new(x + 5., 27.));
    assert_eq!(
        click
            .iter()
            .filter(|m| matches!(m, Message::Image(_, I::OpenReadingAssistant)))
            .count(),
        1
    );
}

#[test]
fn photo_and_svg_find_visible_words_and_step_in_both_directions() {
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="900" height="600">
        <rect width="900" height="600" fill="white"/>
        <g font-family="Helvetica Neue" font-size="46" fill="black">
        <text x="50" y="90">Grading rubric</text>
        <text x="510" y="520">Grading rubric</text></g></svg>"#;
    let mut photo = App::open_with(
        "Rubric.png",
        |path| {
            let frame = prev_image::svg::Svg::parse_generated(svg)
                .unwrap()
                .render(2.)
                .unwrap();
            ::image::RgbaImage::from_raw(frame.width, frame.height, frame.pixels)
                .unwrap()
                .save(path)
                .unwrap();
        },
        held,
    );
    photo.frame(TITLE_BAR, Size::new(1100., 650.), false);
    finish(&mut photo);
    for (photographed, mut app) in [
        (true, photo),
        (false, svg_with_bytes("Rubric.svg", svg, 1100.)),
    ] {
        for command in ["find", "find-next", "find-previous"] {
            assert!(app.prev.menu_state().enabled_for(command), "{command}");
        }
        assert!(shown(&mut app, "⌘F"));
        for _ in 0..5 {
            app.shortcut(Action::ZoomIn);
        }
        finish(&mut app);
        // Real text recognition has its own tests, in prev-pdf-ui's ocr.rs.
        if photographed {
            let words = [
                ("Grading rubric", 0.055, 0.1),
                ("Grading rubric", 0.56, 0.82),
            ];
            super::continuity::recognized_words(&mut app, &words);
        }
        // Zoom preserves the center. Start at the top for this wraparound check.
        let at = app.scroller().0.center();
        wheel_at(&mut app, at, 100_000.);
        app.shortcut(Action::Find);
        app.settle("grading".chars().map(|ch| typed(&ch.to_string())).collect());
        let until = std::time::Instant::now() + std::time::Duration::from_secs(120);
        while shown(&mut app, "Searching…") {
            std::thread::sleep(std::time::Duration::from_millis(2));
            finish(&mut app);
            assert!(
                std::time::Instant::now() < until,
                "{:?}",
                laid_out_labels(&mut app)
            );
        }
        assert!(shown(&mut app, "1 / 2"), "{:?}", laid_out_labels(&mut app));
        // The two occurrences are in opposite corners of the zoomed image.
        let scroll = |app: &mut App| {
            app.prev
                .images_mut(app.doc())
                .unwrap()
                .scroll_place()
                .unwrap()
        };
        let first = scroll(&mut app);
        for (action, label) in [
            (Action::FindNext, "2 / 2"),
            (Action::FindNext, "1 / 2"),
            (Action::FindPrevious, "2 / 2"),
        ] {
            app.shortcut(action);
            assert!(shown(&mut app, label), "{label}");
            let offset = scroll(&mut app);
            if label == "2 / 2" {
                assert!(
                    offset.0 > first.0 && offset.1 > first.1,
                    "{first:?} to {offset:?}"
                );
            } else {
                assert_eq!(offset, first);
            }
            let canvas = app.scroller().0;
            let picture = reading_image(&mut app, false);
            assert!(
                picture.enumerate_pixels().any(|(x, y, p)| {
                    p[0] > 160
                        && p[1] < 100
                        && p[2] < 80
                        && canvas.contains(iced::Point::new(x as f32 / 2., y as f32 / 2.))
                }),
                "current match ring on the visible page"
            );
        }
        app.settle(vec![named_key(keyboard::key::Named::Escape)]);
        assert!(!shown(&mut app, "2 / 2"));
        app.frame(TITLE_BAR, Size::new(420., 520.), false);
        assert!(!shown(&mut app, "⌘F"));
        app.shortcut(Action::Find);
        app.settle(vec![typed("g"), typed("r")]);
        // The second occurrence is still in view after narrowing the window.
        assert!(shown(&mut app, "2 / 2"), "{:?}", laid_out_labels(&mut app));
    }
}

#[test]
fn picture_popovers_dismiss_on_escape_and_pointer_commands_change_the_cursor() {
    for mut app in [photo_app(480.), svg_app(480.)] {
        open_more(&mut app);
        assert!(shown(&mut app, "Inspector"));
        dispatch_real_escape(&mut app);
        assert!(!shown(&mut app, "Inspector"));
        app.send_image(I::Named(true));
        assert!(shown(&mut app, "Show in Finder"));
        dispatch_real_escape(&mut app);
        assert!(!shown(&mut app, "Show in Finder"));
        app.shortcut(Action::Find);
        assert!(shown(&mut app, "⌘F"));
        dispatch_real_escape(&mut app);
        assert!(!shown(&mut app, "⌘F"));
        for hand in [true, false] {
            app.shortcut(Action::Pointer(hand));
            move_pointer(&mut app, iced::Point::new(230., 320.));
            assert_eq!(app.prev.menu_state().hand, hand);
            assert_eq!(reading_cursor(&mut app) == mouse::Interaction::Grab, hand);
        }
    }
}

#[test]
fn pdf_keeps_its_top_margin_on_open_resize_and_return() {
    let mut app = fixture(900.);
    for width in [900., 1100.] {
        app.frame(TITLE_BAR, Size::new(width, 700.), false);
        let top = app.viewer().layout.page_area(0).unwrap().y;
        assert_eq!(top - app.offset().y, 16.);
        app.tell_pdf(PdfMessage::GoTo {
            page: 4,
            point: None,
        });
        assert_eq!(app.viewer().layout.visible_pages(&app.viewer().view), [4]);
        app.tell_pdf(PdfMessage::GoTo {
            page: 0,
            point: None,
        });
        assert_eq!(top - app.offset().y, 16.);
    }
}
