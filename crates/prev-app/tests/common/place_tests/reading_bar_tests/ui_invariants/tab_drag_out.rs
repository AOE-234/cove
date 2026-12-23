//! Tab strip hover cards, drag-out, reorder, incoming-window gaps, lone-tab
//! rows, tab edges/shadows, bubble fit, crowded-strip stability, and join card.

use super::hover_until_tip;
use super::premium_a::{color_box, image_of, rgb};
use super::*;

const HINT: &str = "Drag out to open in a new window";

fn open_tabs(width: f32, names: &[&str]) -> App {
    let mut app = fixture(width);
    app.prev.settings.open_in_tabs = true;
    let paths: Vec<_> = names
        .iter()
        .map(|name| {
            let path = app._dir.path().join(name);
            numbered_packet(&path, &[(612, 792); 2]);
            path
        })
        .collect();
    let open = app.prev.open_paths(paths);
    app.absorb(open);
    let began = std::time::Instant::now();
    loop {
        finish(&mut app);
        if app.prev.open_batches.is_empty() {
            break;
        }
        // Looking at each file takes longer on a slow machine.
        assert!(began.elapsed().as_secs() < 20, "the tabs never opened");
    }
    app
}

pub(super) fn two_tabs(width: f32) -> App {
    open_tabs(width, &["Second reader's copy of the survey.pdf"])
}

fn many_tabs(width: f32, extra: usize) -> App {
    let names: Vec<String> = (0..extra).map(|i| format!("Student {i}.pdf")).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    open_tabs(width, &refs)
}

pub(super) fn tab_name_at(app: &App, index: usize) -> iced::Point {
    let strip = app.window().strip.bounds.get().expect("tab row was drawn");
    let pill = (strip.width - 44.0 - 2.0) / 2.0;
    iced::Point::new(
        strip.x + 8.0 + index as f32 * (pill + 2.0) + pill / 2.0,
        strip.y + 16.0,
    )
}

fn strongest(img: &::image::RgbaImage, card: Rectangle, rows: (f32, f32), fill: [u8; 3]) -> f64 {
    let mut best = 1.0_f64;
    for y in ((card.y + rows.0) * 2.) as u32..((card.y + rows.1) * 2.) as u32 {
        for x in (card.x * 2.) as u32..((card.x + card.width) * 2.) as u32 {
            let p = img.get_pixel(x, y).0;
            best = best.max(wcag_contrast([p[0], p[1], p[2]], fill));
        }
    }
    best
}

fn pointer_event(app: &mut App, at: iced::Point, event: mouse::Event) {
    app.pointer = mouse::Cursor::Available(at);
    let messages = app.pass(&[Event::Mouse(event)]);
    app.deliver(messages);
    app.settle(vec![]);
}

fn frames(app: &mut App) {
    let start = Instant::now();
    for frame in 0..32 {
        let at = start + Duration::from_millis(16 * frame);
        let messages = app.pass(&[Event::Window(window::Event::RedrawRequested(at))]);
        app.deliver(messages);
    }
}

fn tab_docs(app: &App) -> Vec<DocId> {
    app.window().tabs.iter().map(|tab| tab.id).collect()
}

fn drag_along(app: &mut App, start: iced::Point, dx_per_step: f32, steps: usize) {
    pointer_event(app, start, mouse::Event::ButtonPressed(mouse::Button::Left));
    for step in 1..=steps {
        let to = start + iced::Vector::new(dx_per_step * step as f32, 0.0);
        pointer_event(app, to, mouse::Event::CursorMoved { position: to });
    }
}

fn hover_card_box(
    app: &mut App,
    theme: &Theme,
) -> Option<(::image::RgbaImage, Rectangle, [u8; 3])> {
    let img = image_of(app, theme);
    let strip = app.window().strip.bounds.get().unwrap();
    let fill = rgb(ui::style::tooltip_colors(&ui::Scheme::of(theme)).0);
    let below = Rectangle::new(
        iced::Point::new(0., strip.y + 30.),
        Size::new(app.size.width, 84.),
    );
    let card = color_box(&img, fill, below, 12)?.expand(ui::style::tooltip(theme).border.width);
    Some((img, card, fill))
}

fn assert_hover_card_padded(
    img: &::image::RgbaImage,
    card: Rectangle,
    fill: [u8; 3],
    width: f32,
    ctx: &str,
) {
    assert!(
        card.x >= 0. && card.x + card.width <= width,
        "{ctx}: {card:?}"
    );
    assert!(
        (card.height - 42.).abs() <= 1.0,
        "{ctx}: height {}",
        card.height
    );
    let inside = Rectangle::new(
        iced::Point::new(card.x + 2., card.y + 2.),
        Size::new(card.width - 4., card.height - 4.),
    );
    let text = RgbaAssert::non_blank_bounds(img, inside, fill, 40).expect("text in card");
    assert!(
        text.x >= card.x + 5. && text.x + text.width <= card.x + card.width - 5.,
        "{ctx}: text {text:?} horizontal in {card:?}"
    );
    assert!(
        text.y >= card.y + 3. && text.y + text.height <= card.y + card.height - 3.,
        "{ctx}: text {text:?} vertical in {card:?}"
    );
}

fn off(img: &::image::RgbaImage, x: f32, y: f32, scale: f32, color: [u8; 3]) -> u32 {
    let pixel = img.get_pixel((x * scale) as u32, (y * scale) as u32);
    (0..3).map(|c| u32::from(pixel[c].abs_diff(color[c]))).sum()
}

#[test]
fn ui_invariant_tab_hover_card_names_the_tab_and_says_it_drags_out() {
    load_test_fonts();
    ui::motion::set_reduced(true);
    for dark in [false, true] {
        let theme = cove_theme(dark);
        let mut app = two_tabs(1100.);
        app.prev.theme = theme.clone();
        let _ = image_of(&mut app, &theme);
        assert_eq!(app.window().tabs.len(), 2);
        let at = tab_name_at(&app, 0);
        hover_until_tip(&mut app, at);
        let strip = app.window().strip.bounds.get().unwrap();
        let (img, card, fill) = hover_card_box(&mut app, &theme)
            .unwrap_or_else(|| panic!("dark {dark}: no hover card under tab"));
        assert!(
            (card.y - (strip.y + 34.)).abs() <= 1.0,
            "dark {dark}: card top {}",
            card.y
        );
        assert!(
            card.x <= at.x && at.x <= card.x + card.width,
            "dark {dark}: under tab"
        );
        assert_hover_card_padded(&img, card, fill, app.size.width, &format!("dark {dark}"));
        let (_, ink) = ui::style::tooltip_colors(&ui::Scheme::of(&theme));
        let name = strongest(&img, card, (4., 20.), fill);
        let hint = strongest(&img, card, (22., 38.), fill);
        assert!(hint >= 4.5 && hint < name - 0.5 && name >= wcag_contrast(rgb(ink), fill) - 1.5);
        assert_eq!(prev::fl!("tab-drag-out-hint"), HINT);
    }
}

#[test]
fn ui_invariant_a_markdown_tab_dragged_into_a_new_window_opens_where_it_was_read() {
    load_test_fonts();
    let mut app = App::open_with(
        "More notes.md",
        |path| std::fs::write(path, "# More notes\n\nShort.").unwrap(),
        held,
    );
    app.frame(TITLE_BAR, Size::new(900., 700.), false);
    finish(&mut app);
    let notes = app._dir.path().join("Lab notes.md");
    let long: String = (1..300)
        .map(|n| format!("Paragraph {n} of the lab notes.\n\n"))
        .collect();
    std::fs::write(&notes, long).unwrap();
    app.prev.settings.open_in_tabs = true;
    let open = app.prev.open_paths(vec![notes.clone()]);
    app.absorb(open);
    finish(&mut app);
    let source = app.id;
    let doc = app.doc();
    assert_eq!(app.prev.windows[&source].tabs.len(), 2);
    assert_eq!(app.prev.tab_showing(&notes), Some(doc));

    for _ in 0..6 {
        app.wheel(-300.0);
    }
    let read = app.offset().y;
    assert!(read > 600.0);

    app.prev.windows.get_mut(&source).unwrap().position = Some(iced::Point::new(100., 100.));
    app.deliver(vec![Message::Strip(
        source,
        tabs::StripMessage::DragOut {
            doc,
            from: iced::Point::new(650., 16.),
            to: iced::Point::new(650., 900.),
        },
    )]);
    let (moved, _) = app.prev.locate(doc).unwrap();
    assert_ne!(moved, source);
    assert_eq!(app.prev.windows[&source].tabs.len(), 1);

    app.id = moved;
    app.cache = None;
    app.size = app.prev.windows[&moved].size;
    let _ = app.pass(&[]);
    app.send(Message::WindowOpened(moved));
    app.send(Message::TitleBarMeasured(moved, TITLE_BAR));
    finish(&mut app);
    assert!((app.offset().y - read).abs() <= 2.0 && app.prev.carried.is_empty());
}

#[test]
fn ui_invariant_tab_clicks_lost_release_and_no_hover_card_while_carried() {
    load_test_fonts();
    let theme = cove_theme(false);
    let mut app = two_tabs(1100.);
    app.prev.theme = theme.clone();
    let _ = image_of(&mut app, &theme);
    let source = app.id;
    let tab = |a: &App, i: usize| a.prev.windows[&source].tabs[i].id;
    let idle = |a: &App| {
        let strip = &a.prev.windows[&source].strip;
        strip.dragging().is_none() && !strip.pressing()
    };
    let press = mouse::Event::ButtonPressed(mouse::Button::Left);
    let release = mouse::Event::ButtonReleased(mouse::Button::Left);
    let (first, second) = (tab_name_at(&app, 0), tab_name_at(&app, 1));
    let page = iced::Point::new(first.x, 400.);

    // Whole click, lost release + move, lost release + next press on page.
    pointer_event(&mut app, first, press);
    assert_eq!(app.doc(), tab(&app, 0));
    pointer_event(&mut app, first, release);
    assert!(idle(&app));
    pointer_event(&mut app, page, mouse::Event::CursorMoved { position: page });
    assert!(idle(&app));

    tabs::BUTTON_DOWN.set(Some(true));
    pointer_event(&mut app, second, press);
    assert_eq!(app.doc(), tab(&app, 1));
    tabs::BUTTON_DOWN.set(Some(false));
    for y in [60., 200., 400.] {
        let at = iced::Point::new(second.x, y);
        pointer_event(&mut app, at, mouse::Event::CursorMoved { position: at });
        assert!(idle(&app), "press left waiting at {y}");
    }

    tabs::BUTTON_DOWN.set(Some(true));
    pointer_event(&mut app, first, press);
    assert_eq!(app.doc(), tab(&app, 0));
    pointer_event(&mut app, page, press);
    assert!(idle(&app));
    pointer_event(&mut app, page, release);
    tabs::BUTTON_DOWN.set(None);
    assert_eq!(app.prev.windows[&source].tabs.len(), 2);
    assert_eq!(app.doc(), tab(&app, 0));

    // No hover card while carried; reorder on release; hover card returns after.
    let before = tab_docs(&app);
    drag_along(&mut app, first, (second.x - first.x) / 8., 8);
    let later = app.pass(&[Event::Window(window::Event::RedrawRequested(
        Instant::now() + Duration::from_millis(650),
    ))]);
    app.deliver(later);
    assert!(app.window().strip.dragging().is_some());
    assert!(
        hover_card_box(&mut app, &theme).is_none(),
        "no hover card during drag"
    );
    pointer_event(&mut app, second, release);
    assert_eq!(tab_docs(&app), [before[1], before[0]]);
    hover_until_tip(&mut app, second);
    assert!(
        hover_card_box(&mut app, &theme).is_some(),
        "hover card returns after drag"
    );
}

#[test]
fn ui_invariant_incoming_window_tabs_gap_fade_multi_tab_and_lone_tab_row() {
    load_test_fonts();
    let theme = cove_theme(false);
    let active = rgb(ui::reading::tab_active(&theme));
    let near = |a: [u8; 3], b: [u8; 3]| (0..3).all(|c| a[c].abs_diff(b[c]) <= 6);

    // 1. Single visitor: faint when passing over, solid & exact geometry when settled, closes off-row.
    let mut app = two_tabs(1100.);
    app.prev.theme = theme.clone();
    let _ = image_of(&mut app, &theme);
    let id = app.id;
    let docs = tab_docs(&app);
    let row = app.window().strip.bounds.get().unwrap();
    let visitor = DocId(998);
    let three = (1056.0 - 4.0) / 3.0;
    let centre = (
        ((row.x + 300.0 + three / 2.0) * 2.0) as u32,
        ((row.y + 16.0) * 2.0) as u32 - 12,
    );
    let pixel = |img: &::image::RgbaImage| {
        let p = img.get_pixel(centre.0, centre.1).0;
        [p[0], p[1], p[2]]
    };
    let set_in = |a: &mut App, incoming: Option<tabs::Incoming>| {
        a.prev
            .windows
            .get_mut(&id)
            .unwrap()
            .strip
            .set_incoming(incoming);
        a.settle(vec![]);
        frames(a);
    };
    let mk_in = |settled| tabs::Incoming {
        doc: visitor,
        name: "Student C.pdf".into(),
        left: 300.0,
        settled,
        group: Vec::new(),
    };
    set_in(&mut app, Some(mk_in(false)));
    assert!((0.3..0.6).contains(&app.window().strip.incoming_strength()));
    assert_eq!(app.window().strip.landing(), Some(1));
    assert!(
        !near(pixel(&image_of(&mut app, &theme)), active),
        "faint tab is not solid"
    );

    set_in(&mut app, Some(mk_in(true)));
    assert!(app.window().strip.incoming_strength() > 0.99);
    let right = row.width - 44.0 + 8.0;
    let strip = &app.window().strip;
    assert!((strip.drawn(docs[0]).unwrap().x - 8.0).abs() < 0.5);
    assert!((strip.drawn(docs[1]).unwrap().x - (8.0 + 2.0 * (three + 2.0))).abs() < 0.5);
    assert!((strip.drawn(visitor).unwrap().x - 300.0).abs() < 0.5);
    for doc in [docs[0], docs[1], visitor] {
        let pill = strip.drawn(doc).unwrap();
        assert!(
            (pill.width - three).abs() < 0.5 && pill.x >= 7.5 && pill.x + pill.width <= right + 0.5
        );
        assert_eq!((pill.y, pill.height), (4.0, 24.0));
    }
    assert!(
        near(pixel(&image_of(&mut app, &theme)), active),
        "settled tab is solid"
    );

    set_in(&mut app, None);
    let strip = &app.window().strip;
    assert_eq!(strip.landing(), None);
    assert!((strip.drawn(docs[1]).unwrap().x - (8.0 + 527.0 + 2.0)).abs() < 0.5);
    assert_eq!(strip.drawn(visitor), None);

    // 2. Two-tab incoming window opens room for both waiting tabs side by side.
    let (first, second) = (DocId(997), DocId(998));
    app.prev
        .windows
        .get_mut(&id)
        .unwrap()
        .strip
        .set_incoming(Some(tabs::Incoming {
            doc: second,
            name: "Student E.pdf".into(),
            left: 300.0,
            settled: true,
            group: vec![
                (first, "Student C.pdf".into()),
                (second, "Student E.pdf".into()),
            ],
        }));
    app.settle(vec![]);
    for _ in 0..4 {
        frames(&mut app);
    }
    let strip = &app.window().strip;
    let (a, b) = (strip.drawn(first).unwrap(), strip.drawn(second).unwrap());
    assert!(a.x < b.x && a.x + a.width <= b.x + 0.5 && b.x - (a.x + a.width) < 12.0);
    for rect in [a, b] {
        assert!(rect.x >= -0.5 && rect.x + rect.width <= row.width + 0.5);
    }
    let mine: Vec<_> = docs.iter().map(|d| strip.drawn(*d).unwrap()).collect();
    assert!(mine[1].x - (mine[0].x + mine[0].width) >= 2.0 * a.width);
    assert_eq!(strip.landing(), Some(1));

    // 3. Lone tab shows its row only while another window is open.
    let mut lone = fixture(1100.);
    lone.prev.theme = theme.clone();
    let _ = image_of(&mut lone, &theme);
    assert_eq!(lone.window().strip.bounds.get(), None);
    let other = lone._dir.path().join("Other student.pdf");
    numbered_packet(&other, &[(612, 792); 2]);
    lone.prev.settings.open_in_tabs = false;
    let open = lone.prev.open_paths(vec![other]);
    lone.absorb(open);
    finish(&mut lone);
    assert_eq!((lone.prev.windows.len(), lone.window().tabs.len()), (2, 1));
    lone.settle(vec![]);
    frames(&mut lone);
    let _ = image_of(&mut lone, &theme);
    let strip = &lone.window().strip;
    let row = strip.bounds.get().expect("tab row with second window open");
    assert_eq!(row.height, tabs::HEIGHT);
    let pill = strip.drawn(lone.window().tabs[0].id).unwrap();
    assert_eq!((pill.x, pill.y, pill.height), (8.0, 4.0, 24.0));
    assert!((pill.width - (row.width - 44.0)).abs() < 0.5);
}

#[test]
fn ui_invariant_tabs_show_their_edges_while_a_tab_is_carried() {
    load_test_fonts();
    for (width, extra) in [(NARROWEST, 5), (900.0, 2), (1512.0, 3)] {
        for dark in [false, true] {
            let theme = cove_theme(dark);
            let mut app = many_tabs(width, extra);
            app.prev.theme = theme.clone();
            let at = format!("{width} pt, {} tabs, dark={dark}", extra + 1);
            let well = rgb(ui::reading::tab_well(&theme));
            let _ = image_of(&mut app, &theme);
            frames(&mut app);
            let docs = tab_docs(&app);
            let visible = |a: &App| -> Vec<(DocId, Rectangle)> {
                let row = a.window().strip.bounds.get().unwrap();
                let fade = if width == NARROWEST { 21.0 } else { 4.0 };
                docs.iter()
                    .filter_map(|&doc| {
                        let pill = a.window().strip.drawn(doc)? + iced::Vector::new(row.x, row.y);
                        (pill.x >= row.x + fade
                            && pill.x + pill.width <= row.x + row.width - 30.0 - fade)
                            .then_some((doc, pill))
                    })
                    .collect()
            };
            let edge_of = |img: &::image::RgbaImage, pill: Rectangle, scale: f32| {
                (0..3)
                    .map(|dx| off(img, pill.x + dx as f32 + 0.25, pill.center_y(), scale, well))
                    .max()
                    .unwrap()
            };

            let img = image_of(&mut app, &theme);
            let scale = img.width() as f32 / app.size.width;
            let quiet = visible(&app);
            let active = app.prev.active(app.id).unwrap();
            for &(doc, pill) in quiet.iter().filter(|(d, _)| *d != active) {
                assert!(
                    edge_of(&img, pill, scale) < 6,
                    "{at}: {doc:?} has edge before drag"
                );
            }

            let (held, pill) = quiet[0];
            drag_along(&mut app, pill.center(), 9.0, 6);
            frames(&mut app);
            assert!(app.window().strip.dragging().is_some() && app.window().strip.edges() > 0.99);
            let img = image_of(&mut app, &theme);
            let carrying = visible(&app);
            let others: Vec<_> = carrying.iter().filter(|(d, _)| *d != held).collect();
            assert!(!others.is_empty());
            for &&(doc, pill) in &others {
                assert!(
                    edge_of(&img, pill, scale) >= 10,
                    "{at}: {doc:?} shows no edge"
                );
                let fill = off(&img, pill.center_x(), pill.y + 3.0, scale, well);
                assert!((3..60).contains(&fill), "{at}: {doc:?} fill {fill}");
            }
            let row = app.window().strip.bounds.get().unwrap();
            let carried = app.window().strip.drawn(held).unwrap() + iced::Vector::new(row.x, row.y);
            let under = img.get_pixel(
                (carried.center_x() * scale) as u32,
                ((carried.y + carried.height + 2.0) * scale) as u32,
            );
            let lum = |c: [u8; 3]| u32::from(c[0]) + u32::from(c[1]) + u32::from(c[2]);
            assert!(
                lum([under[0], under[1], under[2]]) + 4 <= lum(well),
                "{at}: shadow under tab"
            );

            let to = app.pointer.position().unwrap();
            pointer_event(
                &mut app,
                to,
                mouse::Event::ButtonReleased(mouse::Button::Left),
            );
            app.pointer = mouse::Cursor::Available(iced::Point::new(to.x, to.y + 300.0));
            frames(&mut app);
            assert!(app.window().strip.edges() < 0.01);
            let img = image_of(&mut app, &theme);
            let active = app.prev.active(app.id).unwrap();
            for (doc, pill) in visible(&app).into_iter().filter(|(d, _)| *d != active) {
                assert!(
                    edge_of(&img, pill, scale) < 6,
                    "{at}: {doc:?} kept edge after drag"
                );
            }
        }
    }
}

#[test]
fn ui_invariant_drag_and_hover_text_fits_its_bubble_at_every_size() {
    load_test_fonts();
    ui::motion::set_reduced(true);
    let names = ["Second reader's copy of the survey.pdf", "Student 1.pdf"];
    for width in [NARROWEST, 656.0, 900.0, 1512.0] {
        for dark in [false, true] {
            let theme = cove_theme(dark);
            let at = format!("{width} pt, dark={dark}");
            let mut app = open_tabs(width, &names);
            app.prev.theme = theme.clone();
            let _ = image_of(&mut app, &theme);
            frames(&mut app);
            let row = app.window().strip.bounds.get().unwrap();
            let docs = tab_docs(&app);
            let pill_of =
                |a: &App, d| a.window().strip.drawn(d).unwrap() + iced::Vector::new(row.x, row.y);
            let shown: Vec<_> = docs
                .iter()
                .map(|&d| pill_of(&app, d))
                .filter(|p| p.x >= row.x && p.x + p.width <= row.x + row.width - 24.0)
                .collect();
            for pill in [shown[0], *shown.last().unwrap()] {
                hover_until_tip(&mut app, pill.center());
                let (img, card, fill) = hover_card_box(&mut app, &theme)
                    .unwrap_or_else(|| panic!("{at}: no hover card"));
                assert_hover_card_padded(&img, card, fill, app.size.width, &at);
                let away = iced::Point::new(pill.center_x(), row.y + 300.);
                pointer_event(&mut app, away, mouse::Event::CursorMoved { position: away });
                frames(&mut app);
            }

            let held = docs[1];
            let held_center = pill_of(&app, held).center();
            drag_along(&mut app, held_center, -8.0, 4);
            frames(&mut app);
            assert!(app.window().strip.dragging().is_some());
            let img = image_of(&mut app, &theme);
            let raised = pill_of(&app, held);
            let face = rgb(ui::reading::tab_active(&theme));
            let inside = Rectangle::new(
                iced::Point::new(raised.x + 3., raised.y + 3.),
                Size::new(raised.width - 6., raised.height - 6.),
            );
            let text = RgbaAssert::non_blank_bounds(&img, inside, face, 40)
                .unwrap_or_else(|| panic!("{at}: no name on carried tab"));
            assert!(
                text.x >= raised.x + 10. && text.x + text.width <= raised.x + raised.width - 10.,
                "{at}: carried name horizontal {text:?} vs {raised:?}"
            );
            assert!(
                text.y >= raised.y + 4. && text.y + text.height <= raised.y + raised.height - 4.,
                "{at}: carried name vertical {text:?} vs {raised:?}"
            );
            let cur = app.pointer.position().unwrap();
            pointer_event(
                &mut app,
                cur,
                mouse::Event::ButtonReleased(mouse::Button::Left),
            );
        }
    }
}

#[test]
fn ui_invariant_pressing_a_visible_tab_in_a_small_crowded_window_leaves_the_row_still() {
    load_test_fonts();
    let mut app = many_tabs(prev::pdf::window::MIN_WINDOW.width, 7);
    let theme = app.prev.theme.clone();
    let _ = image_of(&mut app, &theme);
    frames(&mut app);
    let id = app.id;
    let docs = tab_docs(&app);
    assert_eq!(docs.len(), 8);
    let row = |a: &App| a.window().strip.bounds.get().unwrap();
    let places = |a: &App| -> Vec<f32> {
        docs.iter()
            .map(|&d| a.window().strip.drawn(d).map_or(f32::NAN, |p| p.x))
            .collect()
    };
    let in_view = |a: &App| -> Vec<(usize, Rectangle)> {
        let area = row(a).width - 44.0;
        docs.iter()
            .enumerate()
            .filter_map(|(i, &d)| {
                let p = a.window().strip.drawn(d)?;
                (p.x >= 7.5 && p.x + p.width <= 8.5 + area).then_some((i, p))
            })
            .collect()
    };
    let mut pressed = 0;
    for (start, chosen) in [("end", 7), ("start", 0)] {
        let task = app.prev.select(id, docs[chosen]);
        app.absorb(task);
        let _ = image_of(&mut app, &theme);
        frames(&mut app);
        for (index, pill) in in_view(&app) {
            let before = places(&app);
            let corner = row(&app);
            let at = iced::Point::new(corner.x + pill.center_x(), corner.y + pill.center_y());
            for event in [
                mouse::Event::ButtonPressed(mouse::Button::Left),
                mouse::Event::ButtonReleased(mouse::Button::Left),
            ] {
                pointer_event(&mut app, at, event);
                frames(&mut app);
                let _ = image_of(&mut app, &theme);
                assert_eq!(app.doc(), docs[index], "{start}: tab {index}");
                let after = places(&app);
                assert!(!before.iter().zip(&after).any(|(w, n)| (w - n).abs() > 0.5));
                let under = app.window().strip.drawn(docs[index]).unwrap()
                    + iced::Vector::new(corner.x, corner.y);
                assert!(under.contains(at), "{start}: tab {index} left pointer");
            }
            pressed += 1;
        }
    }
    assert!(pressed >= 4);
}

#[test]
fn ui_invariant_new_window_card_and_markdown_join_card_arrow() {
    use prev::pdf::window::{
        CardLook, Fade, NEW_WINDOW_HINT, NEW_WINDOW_LINE, NEW_WINDOW_TITLE, join_card_bounds,
    };
    load_test_fonts();
    ui::motion::set_reduced(true);
    let found = |labels: &[(String, Rectangle)], choices: [&str; 2], what: &str| {
        labels
            .iter()
            .rev()
            .find(|(text, _)| choices.contains(&text.as_str()))
            .cloned()
            .unwrap_or_else(|| panic!("{what}: not drawn"))
    };
    let inside = |i: Rectangle, o: Rectangle, m: f32| {
        i.x >= o.x + m
            && i.y >= o.y + m
            && i.x + i.width <= o.x + o.width - m
            && i.y + i.height <= o.y + o.height - m
    };
    let mut checked = 0;
    for dark in [false, true] {
        let theme = cove_theme(dark);
        let card_fill = if dark {
            [0x35, 0x29, 0x27]
        } else {
            [0xFD, 0xF3, 0xF0]
        };
        for (width, height) in [
            (NARROWEST, 320.),
            (640., 560.),
            (900., 700.),
            (1100., 800.),
            (1512., 982.),
        ] {
            let case = format!("dark {dark}, {width}×{height}");
            let mut app = two_tabs(1100.);
            app.prev.theme = theme.clone();
            // Not the Folder Bar settings another test saved.
            app.prev.pdf_mut(app.doc()).unwrap().folder.prefs = Default::default();
            app.frame(TITLE_BAR, Size::new(width, height), false);
            let _ = image_of(&mut app, &theme);
            let row = app.window().strip.bounds.get().unwrap();
            let below = Rectangle::new(
                iced::Point::new(0., row.y + row.height),
                Size::new(width, height - row.y - row.height),
            );
            app.prev.new_window_card = Some(app.id);
            let at = join_card_bounds(below.size()).center() + iced::Vector::new(0., below.y);
            app.window()
                .strip
                .carry_pulled_for_test(app.doc(), row.center(), at);
            let labels = laid_out_labels(&mut app);
            let (title_text, title) = found(&labels, NEW_WINDOW_TITLE, &case);
            let (line_text, line) = found(&labels, NEW_WINDOW_LINE, &case);
            let (_, hint) = found(&labels, NEW_WINDOW_HINT, &case);
            assert_eq!(
                (title_text.as_str(), line_text.as_str()),
                (NEW_WINDOW_TITLE[0], NEW_WINDOW_LINE[0])
            );
            assert!(title.height <= 24. && line.height <= 20. && hint.height <= 20.);

            let img = image_of(&mut app, &theme);
            let card = color_box(&img, card_fill, below, 40).expect("card below row");
            assert!(inside(card, below, 8.) && inside(title, card, 6.) && inside(line, card, 6.));
            assert!(title.y + title.height <= line.y + 0.5);

            let edges = app.window().split_targets(false).unwrap();
            let (left, right, bottom) = (edges[0].bounds(), edges[1].bounds(), edges[3].bounds());
            let pill_region = Rectangle::new(
                iced::Point::new(left.x + left.width + 1., card.y + card.height),
                Size::new(
                    right.x - left.x - left.width - 2.,
                    bottom.y - card.y - card.height - 1.,
                ),
            );
            let pill = color_box(&img, rgb(ui::reading::menu_fill(&theme)), pill_region, 20)
                .expect("hint pill");
            assert!(
                pill.y >= card.y + card.height + 8.
                    && inside(hint, pill, 2.)
                    && inside(pill, below, 4.)
            );
            let title_c = strongest(
                &img,
                card,
                (title.y - card.y, title.y + title.height - card.y),
                card_fill,
            );
            let line_c = strongest(
                &img,
                card,
                (line.y - card.y, line.y + line.height - card.y),
                card_fill,
            );
            assert!(
                title_c >= 4.5 && line_c >= 4.5,
                "{case}: {title_c:.2} / {line_c:.2}"
            );
            checked += 1;
        }
    }
    assert_eq!(checked, 10);

    // Markdown join card shows arrow, not page text pointer.
    let text: String = (1..120)
        .map(|n| format!("Line {n} of the reading notes, long enough to run across the page. "))
        .collect();
    let mut md = App::open_with(
        "Reading notes.md",
        |p| std::fs::write(p, format!("# Reading notes\n\n{text}")).unwrap(),
        held,
    );
    md.frame(TITLE_BAR, Size::new(900., 700.), false);
    finish(&mut md);
    let (top, area) = md.prev.page_area(md.id).unwrap();
    let card = join_card_bounds(area) + iced::Vector::new(0.0, top);
    md.pointer = mouse::Cursor::Available(card.center());
    assert_eq!(reading_cursor(&mut md), mouse::Interaction::Text);
    md.prev.join_card = Some(window_drop::JoinCard {
        window: md.id,
        tabs: 1,
        look: CardLook {
            lit: true,
            fill: 1.0,
            fade: Fade::shown(),
        },
    });
    let mut y = card.y + 2.0;
    while y < card.y + card.height {
        let mut x = card.x + 2.0;
        while x < card.x + card.width {
            md.pointer = mouse::Cursor::Available(iced::Point::new(x, y));
            assert_eq!(
                reading_cursor(&mut md),
                mouse::Interaction::Idle,
                "at ({x}, {y})"
            );
            x += 8.0;
        }
        y += 8.0;
    }
    md.pointer = mouse::Cursor::Unavailable;
}
