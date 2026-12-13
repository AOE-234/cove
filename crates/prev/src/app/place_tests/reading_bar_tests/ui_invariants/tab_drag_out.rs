//! Wish 158: pointing at a tab shows, in Cove's one hover card, the tab's
//! full name and under it the hint "Drag out to open in a new window",
//! quieter but readable, both lines inside the card and the card inside the
//! window, in light and dark. With `PREV_TAB_HINT_PICTURE` set to a file
//! path, the light and dark windows are also written there side by side at
//! 2× (real size on a Retina screen).

use super::premium_a::{color_box, image_of, rgb};
use super::premium_audit::hover_until_tip;
use super::*;

const HINT: &str = "Drag out to open in a new window";

/// Coastal survey.pdf with a second, longer-named PDF as its second tab.
fn two_tabs(width: f32) -> App {
    let mut app = fixture(width);
    let second = app
        ._dir
        .path()
        .join("Second reader's copy of the survey.pdf");
    numbered_packet(&second, &[(612, 792); 2]);
    app.prev.settings.open_in_tabs = true;
    let open = app.prev.open_paths(vec![second]);
    app.absorb(open);
    finish(&mut app);
    app
}

/// The middle of tab `index`'s name, from where the strip was last drawn:
/// two tabs share the row after its 8 pt inset, the 24 pt `+` and 4 pt.
fn tab_name_at(app: &App, index: usize) -> iced::Point {
    let strip = app.prev.windows[&app.id]
        .strip
        .bounds
        .get()
        .expect("the tab row was drawn");
    let pill = (strip.width - 44.0 - 2.0) / 2.0;
    iced::Point::new(
        strip.x + 8.0 + index as f32 * (pill + 2.0) + pill / 2.0,
        strip.y + 16.0,
    )
}

/// Pixels in `card` that differ from its fill: the box around them.
fn ink_box(img: &::image::RgbaImage, card: Rectangle, fill: [u8; 3]) -> Option<Rectangle> {
    let (mut left, mut top, mut right, mut bottom) = (u32::MAX, u32::MAX, 0, 0);
    for y in (card.y * 2.) as u32..((card.y + card.height) * 2.) as u32 {
        for x in (card.x * 2.) as u32..((card.x + card.width) * 2.) as u32 {
            let p = img.get_pixel(x, y).0;
            if (0..3).any(|c| p[c].abs_diff(fill[c]) > 40) {
                left = left.min(x);
                top = top.min(y);
                right = right.max(x);
                bottom = bottom.max(y);
            }
        }
    }
    (left <= right).then(|| {
        Rectangle::new(
            iced::Point::new(left as f32 / 2., top as f32 / 2.),
            Size::new(
                (right + 1 - left) as f32 / 2.,
                (bottom + 1 - top) as f32 / 2.,
            ),
        )
    })
}

/// The strongest contrast with `fill` of any pixel in `rows` of the card.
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

#[test]
fn ui_invariant_tab_hover_card_names_the_tab_and_says_it_drags_out() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    let picture = std::env::var_os("PREV_TAB_HINT_PICTURE").map(PathBuf::from);
    let mut shots = Vec::new();
    for dark in [false, true] {
        let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true);
        let mut app = two_tabs(1100.);
        app.prev.theme = theme.clone();
        let _ = image_of(&mut app, &theme);
        assert_eq!(app.prev.windows[&app.id].tabs.len(), 2);
        // The background tab, whose name fits: the card still shows it.
        let at = tab_name_at(&app, 0);
        hover_until_tip(&mut app, at);
        let img = image_of(&mut app, &theme);
        let (fill, ink) = ui::style::tooltip_colors(&ui::Scheme::of(&theme));
        let fill = rgb(fill);
        let strip = app.prev.windows[&app.id].strip.bounds.get().unwrap();
        let below = Rectangle::new(
            iced::Point::new(0., strip.y + 24.),
            Size::new(app.size.width, 90.),
        );
        let card = color_box(&img, fill, below, 12)
            .unwrap_or_else(|| panic!("dark {dark}: no hover card under the tab"));
        // Under the pointed tab, 6 pt below its pill, inside the window.
        assert!(
            (card.y - (strip.y + 4. + 24. + 6.)).abs() <= 1.0,
            "dark {dark}: card top {} for a row at {}",
            card.y,
            strip.y
        );
        assert!(
            card.x >= 0. && card.x + card.width <= app.size.width,
            "dark {dark}: {card:?}"
        );
        assert!(
            card.x <= at.x && at.x <= card.x + card.width,
            "dark {dark}: card {card:?} is not under the tab at {at:?}"
        );
        // Two 16 pt lines 2 pt apart, 4 pt above and below.
        assert!(
            (card.height - 42.).abs() <= 1.0,
            "dark {dark}: card height {}",
            card.height
        );
        // Both lines inside the card, clear of its edges.
        // (Its rounded corners left out: they blend into the window.)
        let inside = Rectangle::new(
            iced::Point::new(card.x + 2., card.y + 2.),
            Size::new(card.width - 4., card.height - 4.),
        );
        let text = ink_box(&img, inside, fill).expect("text in the card");
        assert!(
            text.x >= card.x + 5. && text.x + text.width <= card.x + card.width - 5.,
            "dark {dark}: text {text:?} runs to the card's sides {card:?}"
        );
        assert!(
            text.y >= card.y + 3. && text.y + text.height <= card.y + card.height - 3.,
            "dark {dark}: text {text:?} runs to the card's top or bottom {card:?}"
        );
        // The name in the card's ink; the hint quieter, still 4.5:1.
        let name = strongest(&img, card, (4., 20.), fill);
        let hint = strongest(&img, card, (22., 38.), fill);
        assert!(hint >= 4.5, "dark {dark}: hint contrast {hint:.2}");
        assert!(
            hint < name - 0.5,
            "dark {dark}: hint {hint:.2} is not quieter than the name {name:.2}"
        );
        assert!(
            name >= wcag_contrast(rgb(ink), fill) - 1.5,
            "dark {dark}: name {name:.2}"
        );
        assert_eq!(prev::fl!("tab-drag-out-hint"), HINT);
        shots.push(img);
    }
    if let Some(path) = picture {
        let (width, height) = (shots[0].width(), shots[0].height());
        let gap = 48;
        let mut sheet = ::image::RgbaImage::from_pixel(
            2 * width + 3 * gap,
            height + 2 * gap,
            ::image::Rgba([128, 128, 128, 255]),
        );
        for (index, shot) in shots.iter().enumerate() {
            ::image::imageops::overlay(
                &mut sheet,
                shot,
                i64::from(gap + index as u32 * (width + gap)),
                i64::from(gap),
            );
        }
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).unwrap();
        }
        sheet.save(&path).unwrap();
    }
}

/// Fable's real-window check of 28d66898: a scrolled Markdown tab let go
/// outside its window opened in its new window at the top. The new window
/// learned its title bar only after it opened, and the page, built afresh
/// then, lost the place it had just been scrolled back to. Here the new
/// window is shown as iced shows it: its view built first, then told it
/// opened, then told its title bar's height as macOS measures it.
#[cfg(target_os = "macos")]
#[test]
fn ui_invariant_a_markdown_tab_dragged_into_a_new_window_opens_where_it_was_read() {
    load_ui_fonts();
    let mut app = App::open_with(
        "More notes.md",
        |path| std::fs::write(path, "# More notes\n\nShort.").unwrap(),
        |app, opening| {
            app.held = Some(Held::new());
            app.absorb(opening);
        },
    );
    app.frame(TITLE_BAR, Size::new(900., 700.), false);
    finish(&mut app);
    let notes = app._dir.path().join("Lab notes.md");
    let long = (1..300)
        .map(|n| format!("Paragraph {n} of the lab notes.\n\n"))
        .collect::<String>();
    std::fs::write(&notes, long).unwrap();
    app.prev.settings.open_in_tabs = true;
    let open = app.prev.open_paths(vec![notes.clone()]);
    app.absorb(open);
    finish(&mut app);
    let source = app.id;
    assert_eq!(app.prev.windows[&source].tabs.len(), 2);
    let doc = app.doc();
    assert_eq!(app.prev.tab_showing(&notes), Some(doc));

    for _ in 0..6 {
        app.wheel(-300.0);
    }
    let read = app.offset().y;
    assert!(read > 600.0, "the notes did not scroll: {read}");

    app.prev.windows.get_mut(&source).unwrap().position = Some(iced::Point::new(100., 100.));
    // Pressed on the second tab, let go 200 pt below the window.
    let from = iced::Point::new(650., 16.);
    let to = iced::Point::new(650., 900.);
    app.deliver(vec![Message::Strip(
        source,
        tabs::StripMessage::DragOut { doc, from, to },
    )]);
    let (moved, _) = app.prev.locate(doc).unwrap();
    assert_ne!(moved, source, "the tab did not leave for a new window");
    assert_eq!(app.prev.windows[&source].tabs.len(), 1);

    // The new window, as iced shows it.
    app.id = moved;
    app.cache = None;
    app.size = app.prev.windows[&moved].size;
    let _ = app.pass(&[]);
    app.deliver(vec![Message::WindowOpened(moved)]);
    app.settle(vec![]);
    app.deliver(vec![Message::TitleBarMeasured(moved, TITLE_BAR)]);
    app.settle(vec![]);
    finish(&mut app);
    let shown = app.offset().y;
    assert!(
        (shown - read).abs() <= 2.0,
        "the notes opened in their new window at {shown}, not where they were read ({read})"
    );
    assert!(app.prev.carried.is_empty());
}

/// Fable's real-window check of 28d66898: a plain click on a tab that was
/// not the selected one left a floating copy of it on the pointer, button
/// up, and the next click's release went to the tab row instead of the
/// page, which then selected text as the pointer moved. The click's release
/// was lost on its way (the Mac handed it to a view the tab switch had just
/// removed). Here a click's press and release come apart, as a hand makes
/// them, the tab switching between them, then the same with the release
/// lost: the pointer moves on with the button up, or the next press comes.
#[test]
fn ui_invariant_a_click_on_another_tab_leaves_nothing_on_the_pointer() {
    load_ui_fonts();
    let mut app = two_tabs(1100.);
    let theme = app.prev.theme.clone();
    let _ = image_of(&mut app, &theme);
    let source = app.id;
    let tab = |app: &App, index: usize| app.prev.windows[&source].tabs[index].id;
    let pointer = |app: &mut App, at: iced::Point, event: mouse::Event| {
        app.pointer = mouse::Cursor::Available(at);
        let messages = app.pass(&[Event::Mouse(event)]);
        app.deliver(messages);
        app.settle(vec![]);
    };
    let idle = |app: &App| {
        let strip = &app.prev.windows[&source].strip;
        strip.dragging().is_none() && !strip.pressing()
    };
    let press = mouse::Event::ButtonPressed(mouse::Button::Left);
    let release = mouse::Event::ButtonReleased(mouse::Button::Left);
    let (first, second) = (tab_name_at(&app, 0), tab_name_at(&app, 1));
    let page = iced::Point::new(first.x, 400.);
    let moved = |at: iced::Point| mouse::Event::CursorMoved { position: at };

    // A whole click: the tab is chosen, nothing is left waiting.
    pointer(&mut app, first, press);
    assert_eq!(app.doc(), tab(&app, 0), "the press did not select the tab");
    pointer(&mut app, first, release);
    assert!(idle(&app), "the tab row missed the click's release");
    pointer(&mut app, page, moved(page));
    assert!(idle(&app));

    // The release lost, the pointer goes on over the page, button up:
    // nothing follows it.
    tabs::BUTTON_DOWN.set(Some(true));
    pointer(&mut app, second, press);
    assert_eq!(app.doc(), tab(&app, 1));
    tabs::BUTTON_DOWN.set(Some(false));
    for y in [60., 200., 400.] {
        let at = iced::Point::new(second.x, y);
        pointer(&mut app, at, moved(at));
        assert!(
            idle(&app),
            "a press left waiting at {y}: {:?}",
            app.prev.windows[&source].strip.dragging()
        );
    }

    // The release lost and the next press comes straight after, on the
    // page: its release is the page's, not the tab row's.
    tabs::BUTTON_DOWN.set(Some(true));
    pointer(&mut app, first, press);
    assert_eq!(app.doc(), tab(&app, 0));
    pointer(&mut app, page, press);
    assert!(idle(&app), "the tab row still waits for a release");
    pointer(&mut app, page, release);
    tabs::BUTTON_DOWN.set(None);
    assert_eq!(app.prev.windows[&source].tabs.len(), 2);
    assert_eq!(app.doc(), tab(&app, 0));
}

/// Wish 166: while a tab is carried along its row, no hover card opens
/// for the tab under the pointer, however long the pointer rests there;
/// once it is let go, resting on a tab shows its card again as usual.
#[test]
fn ui_invariant_no_tab_hover_card_while_a_tab_is_carried_along_the_row() {
    load_ui_fonts();
    let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);
    let mut app = two_tabs(1100.);
    app.prev.theme = theme.clone();
    let _ = image_of(&mut app, &theme);
    let fill = rgb(ui::style::tooltip_colors(&ui::Scheme::of(&theme)).0);
    let card = |app: &mut App| {
        let img = image_of(app, &theme);
        let strip = app.prev.windows[&app.id].strip.bounds.get().unwrap();
        let below = Rectangle::new(
            iced::Point::new(0., strip.y + 24.),
            Size::new(app.size.width, 90.),
        );
        color_box(&img, fill, below, 12)
    };
    let pointer = |app: &mut App, at: iced::Point, event: mouse::Event| {
        app.pointer = mouse::Cursor::Available(at);
        let messages = app.pass(&[Event::Mouse(event)]);
        app.deliver(messages);
        app.settle(vec![]);
    };
    let (first, second) = (tab_name_at(&app, 0), tab_name_at(&app, 1));
    pointer(
        &mut app,
        first,
        mouse::Event::ButtonPressed(mouse::Button::Left),
    );
    // Carried along the row onto the second tab, and held there.
    for step in 1..=8 {
        let at = iced::Point::new(first.x + (second.x - first.x) * step as f32 / 8., first.y);
        pointer(&mut app, at, mouse::Event::CursorMoved { position: at });
    }
    std::thread::sleep(Duration::from_millis(600));
    let later = app.pass(&[Event::Window(
        window::Event::RedrawRequested(Instant::now()),
    )]);
    app.deliver(later);
    assert!(
        app.prev.windows[&app.id].strip.dragging().is_some(),
        "the tab is not being carried"
    );
    assert_eq!(card(&mut app), None, "a hover card opened during the drag");

    let before: Vec<_> = app.prev.windows[&app.id]
        .tabs
        .iter()
        .map(|tab| tab.id)
        .collect();
    pointer(
        &mut app,
        second,
        mouse::Event::ButtonReleased(mouse::Button::Left),
    );
    // Let go over the second tab's place: it takes it (wish 165).
    let after: Vec<_> = app.prev.windows[&app.id]
        .tabs
        .iter()
        .map(|tab| tab.id)
        .collect();
    assert_eq!(
        after,
        [before[1], before[0]],
        "the tab did not take its new place"
    );
    hover_until_tip(&mut app, second);
    assert!(card(&mut app).is_some(), "no hover card after letting go");
}

/// Frames drawn 16 ms apart for half a second, as the window draws while
/// its tabs slide.
fn frames(app: &mut App) {
    let start = Instant::now();
    for frame in 0..32 {
        let at = start + Duration::from_millis(16 * frame);
        let messages = app.pass(&[Event::Window(window::Event::RedrawRequested(at))]);
        app.deliver(messages);
    }
}

/// A dragged window immediately opens a gap in the target tab row. Its tab starts
/// faint and takes the selected colour when the drop is ready.
#[test]
fn ui_invariant_a_window_passing_over_the_row_shows_its_tab_faint_then_solid() {
    load_ui_fonts();
    let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);
    let mut app = two_tabs(1100.);
    app.prev.theme = theme.clone();
    let _ = image_of(&mut app, &theme);
    let id = app.id;
    let row = app.prev.windows[&id].strip.bounds.get().unwrap();
    let visitor = DocId(998);
    let incoming = |settled| tabs::Incoming {
        doc: visitor,
        name: "Student C.pdf".into(),
        left: 300.0,
        settled,
        group: Vec::new(),
    };
    let three = (1056.0 - 4.0) / 3.0;
    let centre = (
        ((row.x + 300.0 + three / 2.0) * 2.0) as u32,
        ((row.y + 16.0) * 2.0) as u32 - 12,
    );
    let active = rgb(ui::reading::tab_active(&theme));
    let pixel = |img: &::image::RgbaImage| {
        let p = img.get_pixel(centre.0, centre.1).0;
        [p[0], p[1], p[2]]
    };
    let near = |a: [u8; 3], b: [u8; 3]| (0..3).all(|c| a[c].abs_diff(b[c]) <= 6);

    // Passing over: the gap is there, the tab in it faint.
    app.prev.windows[&id]
        .strip
        .set_incoming(Some(incoming(false)));
    app.settle(vec![]);
    frames(&mut app);
    let strength = app.prev.windows[&id].strip.incoming_strength();
    assert!(
        (0.3..0.6).contains(&strength),
        "passing over, the tab shows faint: {strength}"
    );
    assert_eq!(
        app.prev.windows[&id].strip.landing(),
        Some(1),
        "a gap at once"
    );
    let faint = image_of(&mut app, &theme);
    assert!(
        !near(pixel(&faint), active),
        "a faint tab is not drawn solid: {:?}",
        pixel(&faint)
    );

    // Settled: it firms up to the selected tab's colour.
    app.prev.windows[&id]
        .strip
        .set_incoming(Some(incoming(true)));
    app.settle(vec![]);
    frames(&mut app);
    let strength = app.prev.windows[&id].strip.incoming_strength();
    assert!(strength > 0.99, "settled, it shows solid: {strength}");
    let solid = image_of(&mut app, &theme);
    assert!(
        near(pixel(&solid), active),
        "a settled tab is drawn solid: {:?} vs {active:?}",
        pixel(&solid)
    );
}

/// Wish 191, the #186 Council: a window of two tabs held over this row
/// showed only one waiting tab, the second appearing only once let go.
/// Both now wait in the gap, side by side in the order they land, inside
/// the row, the row's own tabs slid aside for them.
#[test]
fn ui_invariant_a_two_tab_window_over_the_row_shows_both_tabs_waiting() {
    load_ui_fonts();
    let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);
    let mut app = two_tabs(1100.);
    app.prev.theme = theme.clone();
    let _ = image_of(&mut app, &theme);
    let id = app.id;
    let row = app.prev.windows[&id].strip.bounds.get().unwrap();
    let own: Vec<_> = app.prev.windows[&id]
        .tabs
        .iter()
        .map(|tab| tab.id)
        .collect();
    let (first, second) = (DocId(997), DocId(998));
    app.prev.windows[&id]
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
    // The row's own tabs ease aside over a few frames.
    for _ in 0..4 {
        frames(&mut app);
    }
    let strip = &app.prev.windows[&id].strip;
    let a = strip.drawn(first).expect("the first waiting tab is drawn");
    let b = strip
        .drawn(second)
        .expect("the second waiting tab is drawn");
    assert!(a.x < b.x, "in the order they land: {a:?} then {b:?}");
    assert!(
        a.x + a.width <= b.x + 0.5 && b.x - (a.x + a.width) < 12.0,
        "side by side: {a:?} {b:?}"
    );
    for (name, rect) in [("first", a), ("second", b)] {
        assert!(
            rect.x >= -0.5 && rect.x + rect.width <= row.width + 0.5,
            "the {name} waiting tab {rect:?} stays inside the row {row:?}"
        );
    }
    // The row opens room for both: its own two tabs slid apart by two
    // places (the waiting tabs float raised above it, as one does).
    let mine: Vec<_> = own
        .iter()
        .map(|doc| strip.drawn(*doc).expect("the row's own tab is drawn"))
        .collect();
    let room = mine[1].x - (mine[0].x + mine[0].width);
    assert!(
        room >= 2.0 * a.width,
        "room for two waiting tabs between {:?} and {:?}: {room}",
        mine[0],
        mine[1]
    );
    assert_eq!(strip.landing(), Some(1), "they land where the gap opened");
}

/// A tab carried over another window’s tab row opens a gap
/// where it would land, its picture there under the pointer, the row's
/// own tabs narrowed and slid aside to make room, all inside the row; off
/// the row, the gap closes again. With `PREV_TAB_GAP_PICTURE` set to a
/// file path, the row before and with the gap is written there at 2×.
#[test]
fn ui_invariant_another_windows_tab_opens_a_gap_in_the_row() {
    load_ui_fonts();
    let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);
    let mut app = two_tabs(1100.);
    app.prev.theme = theme.clone();
    let before = image_of(&mut app, &theme);
    let id = app.id;
    let docs: Vec<_> = app.prev.windows[&id]
        .tabs
        .iter()
        .map(|tab| tab.id)
        .collect();
    let row = app.prev.windows[&id].strip.bounds.get().unwrap();
    // The row's places begin 8 pt in and end 44 pt from its right (the
    // `+` and its room); two tabs share 1056 pt, three 352⅔ pt each.
    let right = row.width - 44.0 + 8.0;
    let visitor = DocId(999);
    app.prev.windows[&id]
        .strip
        .set_incoming(Some(tabs::Incoming {
            doc: visitor,
            name: "Student C.pdf".into(),
            left: 300.0,
            settled: true,
            group: Vec::new(),
        }));
    app.settle(vec![]);
    frames(&mut app);
    let strip = &app.prev.windows[&id].strip;
    assert_eq!(strip.landing(), Some(1), "the gap is not under the tab");
    let three = (1056.0 - 4.0) / 3.0;
    let drawn = |doc| strip.drawn(doc).unwrap();
    assert!((drawn(docs[0]).x - 8.0).abs() < 0.5, "{:?}", drawn(docs[0]));
    assert!((drawn(docs[1]).x - (8.0 + 2.0 * (three + 2.0))).abs() < 0.5);
    assert!((drawn(visitor).x - 300.0).abs() < 0.5);
    for doc in [docs[0], docs[1], visitor] {
        let pill = drawn(doc);
        assert!((pill.width - three).abs() < 0.5, "{pill:?}");
        assert!(
            pill.x >= 8.0 - 0.5 && pill.x + pill.width <= right + 0.5,
            "{pill:?} leaves the row"
        );
        assert_eq!(
            (pill.y, pill.height),
            (4.0, 24.0),
            "{pill:?} is not centred in the row"
        );
    }
    let during = image_of(&mut app, &theme);
    // The visitor's picture is drawn in the row's selected-tab colour.
    let centre = (
        ((row.x + 300.0 + three / 2.0) * 2.0) as u32,
        ((row.y + 16.0) * 2.0) as u32,
    );
    let active = rgb(ui::reading::tab_active(&theme));
    let pixel = |img: &::image::RgbaImage| {
        let p = img.get_pixel(centre.0, centre.1 - 12).0;
        [p[0], p[1], p[2]]
    };
    assert!(
        (0..3).all(|c| pixel(&during)[c].abs_diff(active[c]) <= 6),
        "no tab picture in the gap: {:?} vs {active:?}",
        pixel(&during)
    );

    // Off the row: it closes up, two tabs again.
    app.prev.windows[&id].strip.set_incoming(None);
    app.settle(vec![]);
    frames(&mut app);
    let strip = &app.prev.windows[&id].strip;
    assert_eq!(strip.landing(), None);
    assert!((strip.drawn(docs[1]).unwrap().x - (8.0 + 527.0 + 2.0)).abs() < 0.5);
    assert_eq!(strip.drawn(visitor), None);

    if let Some(path) = std::env::var_os("PREV_TAB_GAP_PICTURE") {
        let height = ((row.y + row.height + 24.0) * 2.0) as u32;
        let width = before.width();
        let mut sheet = ::image::RgbaImage::from_pixel(
            width,
            2 * height + 24,
            ::image::Rgba([128, 128, 128, 255]),
        );
        for (index, shot) in [&before, &during].into_iter().enumerate() {
            let crop = ::image::imageops::crop_imm(shot, 0, 0, width, height).to_image();
            ::image::imageops::overlay(
                &mut sheet,
                &crop,
                0,
                i64::from(index as u32 * (height + 24)),
            );
        }
        let path = PathBuf::from(path);
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).unwrap();
        }
        sheet.save(path).unwrap();
    }
}

/// Wish 164: a window's only tab shows in its tab row while another Cove
/// window of its kind is open, so it can be dragged into that window; on
/// its own, the window shows no tab row, as before.
#[test]
fn ui_invariant_a_lone_tab_shows_its_row_while_another_window_is_open() {
    load_ui_fonts();
    let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);
    let mut app = fixture(1100.);
    app.prev.theme = theme.clone();
    let _ = image_of(&mut app, &theme);
    assert_eq!(app.prev.windows[&app.id].strip.bounds.get(), None);

    let other = app._dir.path().join("Other student.pdf");
    numbered_packet(&other, &[(612, 792); 2]);
    app.prev.settings.open_in_tabs = false;
    let open = app.prev.open_paths(vec![other]);
    app.absorb(open);
    finish(&mut app);
    assert_eq!(app.prev.windows.len(), 2);
    assert_eq!(app.prev.windows[&app.id].tabs.len(), 1);
    app.settle(vec![]);
    frames(&mut app);
    let _ = image_of(&mut app, &theme);
    let strip = &app.prev.windows[&app.id].strip;
    let row = strip
        .bounds
        .get()
        .expect("no tab row with another window open");
    assert_eq!(row.height, tabs::HEIGHT);
    let doc = app.prev.windows[&app.id].tabs[0].id;
    let pill = strip.drawn(doc).unwrap();
    assert_eq!((pill.x, pill.y, pill.height), (8.0, 4.0, 24.0));
    assert!((pill.width - (row.width - 44.0)).abs() < 0.5, "{pill:?}");
}

/// Coastal survey.pdf and `extra` more PDFs, as tabs of one window
/// `width` wide.
fn many_tabs(width: f32, extra: usize) -> App {
    let mut app = fixture(width);
    app.prev.settings.open_in_tabs = true;
    let paths: Vec<_> = (0..extra)
        .map(|index| {
            let path = app._dir.path().join(format!("Student {index}.pdf"));
            numbered_packet(&path, &[(612, 792); 2]);
            path
        })
        .collect();
    let open = app.prev.open_paths(paths);
    app.absorb(open);
    finish(&mut app);
    app
}

/// How far a pixel is from `color`, summed over red, green and blue.
fn off(img: &::image::RgbaImage, x: f32, y: f32, scale: f32, color: [u8; 3]) -> u32 {
    let pixel = img.get_pixel((x * scale) as u32, (y * scale) as u32);
    (0..3)
        .map(|channel| u32::from(pixel[channel].abs_diff(color[channel])))
        .sum()
}

/// Wish 170 ("could be a little fine tuned to show the bounderies of
/// each"): while a tab is carried along the row, every other tab shows
/// where it begins and ends, and the carried tab is raised on a soft
/// shadow; before and after the drag the row looks as it always has. In
/// Cove's smallest window with narrow tabs, a usual one and the whole
/// screen, light and dark.
#[test]
fn ui_invariant_tabs_show_their_edges_while_a_tab_is_carried() {
    load_ui_fonts();
    for (width, extra) in [(420.0, 5), (900.0, 2), (1512.0, 3)] {
        for dark in [false, true] {
            let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true);
            let mut app = many_tabs(width, extra);
            app.prev.theme = theme.clone();
            let at = format!(
                "{width} pt, {} tabs, {}",
                extra + 1,
                if dark { "dark" } else { "light" }
            );
            let well = rgb(ui::reading::tab_well(&theme));
            let strip = |app: &App| app.prev.windows[&app.id].strip.bounds.get().unwrap();
            let _ = image_of(&mut app, &theme);
            frames(&mut app);
            let docs: Vec<_> = app.prev.windows[&app.id]
                .tabs
                .iter()
                .map(|tab| tab.id)
                .collect();
            // The tabs wholly in view, clear of the row's faded ends.
            let visible = |app: &App| -> Vec<(DocId, Rectangle)> {
                let row = strip(app);
                docs.iter()
                    .filter_map(|&doc| {
                        let drawn = app.prev.windows[&app.id].strip.drawn(doc)?;
                        let pill = drawn + iced::Vector::new(row.x, row.y);
                        // Only the smallest window's row scrolls, with
                        // faded ends.
                        let fade = if width < 500.0 { 21.0 } else { 4.0 };
                        (pill.x >= row.x + fade
                            && pill.x + pill.width <= row.x + row.width - 30.0 - fade)
                            .then_some((doc, pill))
                    })
                    .collect()
            };
            let active = app.prev.active(app.id).unwrap();
            let edge_of = |img: &::image::RgbaImage, pill: Rectangle, scale: f32| {
                (0..3)
                    .map(|dx| off(img, pill.x + dx as f32 + 0.25, pill.center_y(), scale, well))
                    .max()
                    .unwrap()
            };

            // Before: an unselected tab has no edges.
            let img = image_of(&mut app, &theme);
            let scale = img.width() as f32 / app.size.width;
            let quiet = visible(&app);
            for &(doc, pill) in quiet.iter().filter(|(doc, _)| *doc != active) {
                assert!(
                    edge_of(&img, pill, scale) < 6,
                    "{at}: tab {doc:?} has an edge before any drag"
                );
            }

            // Carried: press the first tab in view, move along the row.
            let (held, pill) = quiet[0];
            let start = iced::Point::new(pill.center_x(), pill.center_y());
            app.pointer = mouse::Cursor::Available(start);
            let messages = app.pass(&[Event::Mouse(mouse::Event::ButtonPressed(
                mouse::Button::Left,
            ))]);
            app.deliver(messages);
            for step in 1..=6 {
                let to = start + iced::Vector::new(9.0 * step as f32, 0.0);
                app.pointer = mouse::Cursor::Available(to);
                let messages =
                    app.pass(&[Event::Mouse(mouse::Event::CursorMoved { position: to })]);
                app.deliver(messages);
            }
            frames(&mut app);
            assert!(
                app.prev.windows[&app.id].strip.dragging().is_some(),
                "{at}: not carried"
            );
            assert!(
                app.prev.windows[&app.id].strip.edges() > 0.99,
                "{at}: the edges did not come up"
            );
            let img = image_of(&mut app, &theme);
            // With `PREV_TAB_EDGES_PICTURE` set to a folder, the window's
            // top during the drag is written there for a look.
            if let Some(folder) = std::env::var_os("PREV_TAB_EDGES_PICTURE") {
                let top =
                    ::image::imageops::crop_imm(&img, 0, 0, img.width(), (140.0 * scale) as u32)
                        .to_image();
                let name = format!("edges {width} {}.png", if dark { "dark" } else { "light" });
                top.save(Path::new(&folder).join(name)).unwrap();
            }
            let carrying = visible(&app);
            let others: Vec<_> = carrying.iter().filter(|(doc, _)| *doc != held).collect();
            assert!(!others.is_empty(), "{at}: no other tab in view");
            for &&(doc, pill) in &others {
                assert!(
                    edge_of(&img, pill, scale) >= 10,
                    "{at}: tab {doc:?} shows no edge while a tab is carried ({})",
                    edge_of(&img, pill, scale)
                );
                // Its middle, above its name, only lightly tinted.
                let fill = off(&img, pill.center_x(), pill.y + 3.0, scale, well);
                assert!((3..60).contains(&fill), "{at}: tab {doc:?} fill {fill}");
            }
            // The carried tab on a soft shadow, darker just below it.
            let carried = app.prev.windows[&app.id].strip.drawn(held).unwrap()
                + iced::Vector::new(strip(&app).x, strip(&app).y);
            let under = img.get_pixel(
                (carried.center_x() * scale) as u32,
                ((carried.y + carried.height + 2.0) * scale) as u32,
            );
            let lum = |c: [u8; 3]| u32::from(c[0]) + u32::from(c[1]) + u32::from(c[2]);
            assert!(
                lum([under[0], under[1], under[2]]) + 4 <= lum(well),
                "{at}: no shadow under the carried tab"
            );

            // Let go: the edges fade, and the row is as before.
            let to = app.pointer.position().unwrap();
            let messages = app.pass(&[Event::Mouse(mouse::Event::ButtonReleased(
                mouse::Button::Left,
            ))]);
            app.deliver(messages);
            app.pointer = mouse::Cursor::Available(iced::Point::new(to.x, to.y + 300.0));
            frames(&mut app);
            assert!(
                app.prev.windows[&app.id].strip.edges() < 0.01,
                "{at}: the edges stayed"
            );
            let img = image_of(&mut app, &theme);
            let active = app.prev.active(app.id).unwrap();
            for (doc, pill) in visible(&app).into_iter().filter(|(doc, _)| *doc != active) {
                assert!(
                    edge_of(&img, pill, scale) < 6,
                    "{at}: tab {doc:?} kept an edge after the drag"
                );
            }
        }
    }
}

/// Coastal survey.pdf and PDFs named `names`, as tabs of one window
/// `width` wide.
fn named_tabs(width: f32, names: &[&str]) -> App {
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
    finish(&mut app);
    app
}

/// Every line of text a tab drag or a tab's hover shows sits inside its bubble, with room around
/// it, on one line each, unclipped, in every window from Cove's smallest
/// to the whole screen, light and dark: the hover card's name and its
/// "Drag out to open in a new window" line under the first and the last
/// tab, and the name on a tab carried along the row. (The picture of a
/// window dragged out has no text of its own; another window's tab over
/// a row and the tab's small picture are drawn as the carried tab is.)
#[test]
fn ui_invariant_drag_and_hover_text_fits_its_bubble_at_every_size() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    let names = ["Second reader's copy of the survey.pdf", "Student 1.pdf"];
    for width in [420.0, 656.0, 900.0, 1512.0] {
        for dark in [false, true] {
            let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true);
            let at = format!("{width} pt, {}", if dark { "dark" } else { "light" });
            let mut app = named_tabs(width, &names);
            app.prev.theme = theme.clone();
            let _ = image_of(&mut app, &theme);
            frames(&mut app);
            let row = app.prev.windows[&app.id].strip.bounds.get().unwrap();
            let docs: Vec<_> = app.prev.windows[&app.id]
                .tabs
                .iter()
                .map(|tab| tab.id)
                .collect();
            let pill_of = |app: &App, doc| {
                app.prev.windows[&app.id].strip.drawn(doc).unwrap()
                    + iced::Vector::new(row.x, row.y)
            };
            let (fill, _) = ui::style::tooltip_colors(&ui::Scheme::of(&theme));
            let fill = rgb(fill);

            // The hover card under the first tab and under the last one in
            // view, near the window's right edge.
            let shown: Vec<_> = docs
                .iter()
                .map(|&doc| pill_of(&app, doc))
                .filter(|pill| pill.x >= row.x && pill.x + pill.width <= row.x + row.width - 24.0)
                .collect();
            for pill in [shown[0], *shown.last().unwrap()] {
                let point = iced::Point::new(pill.center_x(), pill.center_y());
                hover_until_tip(&mut app, point);
                let img = image_of(&mut app, &theme);
                let below = Rectangle::new(
                    iced::Point::new(0., row.y + 24.),
                    Size::new(app.size.width, 90.),
                );
                let card = color_box(&img, fill, below, 12)
                    .unwrap_or_else(|| panic!("{at}: no hover card under the tab at {point:?}"));
                assert!(
                    card.x >= 0. && card.x + card.width <= app.size.width,
                    "{at}: the card {card:?} leaves the window"
                );
                // Two lines, neither wrapped.
                assert!(
                    (card.height - 42.).abs() <= 1.0,
                    "{at}: card height {} (a line wrapped or was cut)",
                    card.height
                );
                let inside = Rectangle::new(
                    iced::Point::new(card.x + 2., card.y + 2.),
                    Size::new(card.width - 4., card.height - 4.),
                );
                let text = ink_box(&img, inside, fill).expect("text in the card");
                assert!(
                    text.x >= card.x + 5. && text.x + text.width <= card.x + card.width - 5.,
                    "{at}: text {text:?} runs to the card's sides {card:?}"
                );
                assert!(
                    text.y >= card.y + 3. && text.y + text.height <= card.y + card.height - 3.,
                    "{at}: text {text:?} runs to the card's top or bottom {card:?}"
                );
                // Away again: the card closes.
                app.pointer = mouse::Cursor::Available(iced::Point::new(point.x, row.y + 300.));
                let messages = app.pass(&[Event::Mouse(mouse::Event::CursorMoved {
                    position: iced::Point::new(point.x, row.y + 300.),
                })]);
                app.deliver(messages);
                frames(&mut app);
            }

            // The long-named tab carried along the row: its name inside
            // its raised pill, clear of the pill's ends and edges.
            let held = docs[1];
            let pill = pill_of(&app, held);
            let start = iced::Point::new(pill.center_x(), pill.center_y());
            app.pointer = mouse::Cursor::Available(start);
            let messages = app.pass(&[Event::Mouse(mouse::Event::ButtonPressed(
                mouse::Button::Left,
            ))]);
            app.deliver(messages);
            for step in 1..=4 {
                let to = start + iced::Vector::new(-8.0 * step as f32, 0.0);
                app.pointer = mouse::Cursor::Available(to);
                let messages =
                    app.pass(&[Event::Mouse(mouse::Event::CursorMoved { position: to })]);
                app.deliver(messages);
            }
            frames(&mut app);
            assert!(
                app.prev.windows[&app.id].strip.dragging().is_some(),
                "{at}: not carried"
            );
            let img = image_of(&mut app, &theme);
            let raised = pill_of(&app, held);
            let face = rgb(ui::reading::tab_active(&theme));
            let inside = Rectangle::new(
                iced::Point::new(raised.x + 3., raised.y + 3.),
                Size::new(raised.width - 6., raised.height - 6.),
            );
            let text = ink_box(&img, inside, face)
                .unwrap_or_else(|| panic!("{at}: no name on the carried tab"));
            assert!(
                text.x >= raised.x + 10. && text.x + text.width <= raised.x + raised.width - 10.,
                "{at}: the carried tab's name {text:?} runs to its ends {raised:?}"
            );
            assert!(
                text.y >= raised.y + 4. && text.y + text.height <= raised.y + raised.height - 4.,
                "{at}: the carried tab's name {text:?} runs to its edges {raised:?}"
            );
            let messages = app.pass(&[Event::Mouse(mouse::Event::ButtonReleased(
                mouse::Button::Left,
            ))]);
            app.deliver(messages);
        }
    }
}

/// Wish 171: in Cove's smallest window with eight tabs, pressing and then
/// letting go of any tab wholly in view leaves the row where it is: no tab
/// moves, and the pressed one stays under the pointer. Tried with the row
/// scrolled to its end (the last tab chosen) and to its start (the first).
#[test]
fn ui_invariant_pressing_a_visible_tab_in_a_small_crowded_window_leaves_the_row_still() {
    load_ui_fonts();
    let mut app = many_tabs(prev::pdf::window::MIN_WINDOW.width, 7);
    let theme = app.prev.theme.clone();
    let _ = image_of(&mut app, &theme);
    frames(&mut app);
    let id = app.id;
    let docs: Vec<_> = app.prev.windows[&id]
        .tabs
        .iter()
        .map(|tab| tab.id)
        .collect();
    assert_eq!(docs.len(), 8);
    let row = |app: &App| app.prev.windows[&app.id].strip.bounds.get().unwrap();
    let places = |app: &App| -> Vec<f32> {
        docs.iter()
            .map(|&doc| {
                app.prev.windows[&app.id]
                    .strip
                    .drawn(doc)
                    .map_or(f32::NAN, |pill| pill.x)
            })
            .collect()
    };
    // The tabs wholly inside the row's scrolling part: its 8 pt inset to
    // the 4 pt before the 24 pt `+`.
    let in_view = |app: &App| -> Vec<(usize, Rectangle)> {
        let area = row(app).width - 44.0;
        docs.iter()
            .enumerate()
            .filter_map(|(index, &doc)| {
                let pill = app.prev.windows[&app.id].strip.drawn(doc)?;
                (pill.x >= 8.0 - 0.5 && pill.x + pill.width <= 8.0 + area + 0.5)
                    .then_some((index, pill))
            })
            .collect()
    };
    let mut pressed = 0;
    for (start, chosen) in [("scrolled to its end", 7), ("scrolled to its start", 0)] {
        let task = app.prev.select(id, docs[chosen]);
        app.absorb(task);
        let _ = image_of(&mut app, &theme);
        frames(&mut app);
        for (index, pill) in in_view(&app) {
            let before = places(&app);
            let corner = row(&app);
            let at = iced::Point::new(corner.x + pill.center_x(), corner.y + pill.center_y());
            app.pointer = mouse::Cursor::Available(at);
            for (what, event) in [
                ("pressed", mouse::Event::ButtonPressed(mouse::Button::Left)),
                ("let go", mouse::Event::ButtonReleased(mouse::Button::Left)),
            ] {
                let messages = app.pass(&[Event::Mouse(event)]);
                app.deliver(messages);
                app.settle(vec![]);
                frames(&mut app);
                let _ = image_of(&mut app, &theme);
                assert_eq!(
                    app.doc(),
                    docs[index],
                    "{start}: tab {index} {what}: not chosen"
                );
                let after = places(&app);
                let moved = before
                    .iter()
                    .zip(&after)
                    .any(|(was, now)| (was - now).abs() > 0.5);
                assert!(
                    !moved,
                    "{start}: tab {index} {what}: the row slid from {before:?} to {after:?}"
                );
                let under = app.prev.windows[&id].strip.drawn(docs[index]).unwrap()
                    + iced::Vector::new(corner.x, corner.y);
                assert!(
                    under.contains(at),
                    "{start}: tab {index} {what}: left the pointer"
                );
            }
            pressed += 1;
        }
    }
    assert!(pressed >= 4, "only {pressed} tabs were in view to press");
}

/// A tab pulled down over its own window's page brings up the Open in New
/// Window card, styled as the cards a dragged file brings up (wishes 169,
/// 172), readable at every window size. From Cove's smallest window
/// (420 × 320 pt) to full-screen size, in light and dark: the card, with
/// its full wording, is
/// below the tab row and inside the window; its title, the line under it
/// and the hint are each one line, inside their card or pill; the title is
/// in the accent and the line under it quieter, both readable (4.5:1); the
/// hint's pill sits below the card. With `PREV_NEW_WINDOW_CARD_PICTURE`
/// set to a file path, the smallest and a normal window are written there
/// in light and dark at 2×.
#[test]
fn ui_invariant_a_tab_over_its_own_page_shows_the_open_in_new_window_card() {
    use prev::pdf::window::{NEW_WINDOW_HINT, NEW_WINDOW_LINE, NEW_WINDOW_TITLE};
    load_ui_fonts();
    ui::motion::set_reduced(true);
    let picture = std::env::var_os("PREV_NEW_WINDOW_CARD_PICTURE").map(PathBuf::from);
    let mut shots = Vec::new();
    let found = |labels: &[(String, Rectangle)], choices: [&str; 2], what: &str| {
        labels
            .iter()
            .rev()
            .find(|(text, _)| choices.contains(&text.as_str()))
            .cloned()
            .unwrap_or_else(|| panic!("{what}: not drawn"))
    };
    let inside = |inner: Rectangle, outer: Rectangle, margin: f32| {
        inner.x >= outer.x + margin
            && inner.y >= outer.y + margin
            && inner.x + inner.width <= outer.x + outer.width - margin
            && inner.y + inner.height <= outer.y + outer.height - margin
    };
    let mut checked = 0;
    for dark in [false, true] {
        let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true);
        let card_fill = if dark {
            [0x35, 0x29, 0x27]
        } else {
            [0xFD, 0xF3, 0xF0]
        };
        for (width, height) in [
            (420., 320.),
            (480., 400.),
            (640., 560.),
            (900., 700.),
            (1100., 800.),
            (1512., 982.),
        ] {
            let case = format!("dark {dark}, {width} × {height}");
            let mut app = two_tabs(1100.);
            app.prev.theme = theme.clone();
            app.frame(TITLE_BAR, Size::new(width, height), false);
            let _ = image_of(&mut app, &theme);
            let row = app.prev.windows[&app.id]
                .strip
                .bounds
                .get()
                .unwrap_or_else(|| panic!("{case}: the tab row was drawn"));
            let below = Rectangle::new(
                iced::Point::new(0., row.y + row.height),
                Size::new(width, height - row.y - row.height),
            );
            app.prev.new_window_card = Some(app.id);
            let labels = laid_out_labels(&mut app);
            let (title_text, title) = found(&labels, NEW_WINDOW_TITLE, &case);
            let (line_text, line) = found(&labels, NEW_WINDOW_LINE, &case);
            let (_, hint) = found(&labels, NEW_WINDOW_HINT, &case);
            // The one card has room for its full wording at every size.
            assert_eq!(title_text, NEW_WINDOW_TITLE[0], "{case}");
            assert_eq!(line_text, NEW_WINDOW_LINE[0], "{case}");
            // Each one line.
            for (what, bounds, size) in [
                ("title", title, 15.),
                ("line", line, 12.5),
                ("hint", hint, 12.5),
            ] {
                assert!(
                    bounds.height <= size * 1.6,
                    "{case}: the {what} {bounds:?} wraps"
                );
            }
            let img = image_of(&mut app, &theme);
            let card = color_box(&img, card_fill, below, 40)
                .unwrap_or_else(|| panic!("{case}: no card below the row"));
            assert!(
                inside(card, below, 8.),
                "{case}: card {card:?} not within {below:?}"
            );
            assert!(
                inside(title, card, 6.),
                "{case}: title {title:?} runs out of {card:?}"
            );
            assert!(
                inside(line, card, 6.),
                "{case}: line {line:?} runs out of {card:?}"
            );
            assert!(
                title.y + title.height <= line.y + 0.5,
                "{case}: title over line"
            );
            // The hint in its pill, below the card, inside the window.
            let pill_fill = rgb(ui::reading::menu_fill(&theme));
            let pill_region = Rectangle::new(
                iced::Point::new(0., card.y + card.height),
                Size::new(width, below.y + below.height - card.y - card.height),
            );
            let pill = color_box(&img, pill_fill, pill_region, 20)
                .unwrap_or_else(|| panic!("{case}: no hint pill below the card"));
            assert!(
                pill.y >= card.y + card.height + 8.,
                "{case}: pill {pill:?} card {card:?}"
            );
            assert!(
                inside(hint, pill, 2.),
                "{case}: hint {hint:?} runs out of its pill {pill:?}"
            );
            assert!(
                inside(pill, below, 4.),
                "{case}: pill {pill:?} not within {below:?}"
            );
            // Readable: the title in the accent, the line quieter.
            let title_contrast = strongest(
                &img,
                card,
                (title.y - card.y, title.y + title.height - card.y),
                card_fill,
            );
            let line_contrast = strongest(
                &img,
                card,
                (line.y - card.y, line.y + line.height - card.y),
                card_fill,
            );
            assert!(
                title_contrast >= 4.5,
                "{case}: title contrast {title_contrast:.2}"
            );
            assert!(
                line_contrast >= 4.5,
                "{case}: line contrast {line_contrast:.2}"
            );
            checked += 1;
            if (width, height) == (420., 320.) || (width, height) == (1100., 800.) {
                shots.push(img);
            }
        }
    }
    assert_eq!(checked, 12);
    if let Some(path) = picture {
        let gap = 48;
        let width: u32 = shots.iter().map(|shot| shot.width() + gap).sum::<u32>() + gap;
        let height = shots.iter().map(|shot| shot.height()).max().unwrap() + 2 * gap;
        let mut sheet =
            ::image::RgbaImage::from_pixel(width, height, ::image::Rgba([128, 128, 128, 255]));
        let mut x = gap;
        for shot in &shots {
            ::image::imageops::overlay(&mut sheet, shot, i64::from(x), i64::from(gap));
            x += shot.width() + gap;
        }
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).unwrap();
        }
        sheet.save(&path).unwrap();
    }
}

/// Wish 186, the Council (Fable's seat): while a window is held over a
/// Markdown page, the pointer over the Open in New Tab card is the ordinary
/// arrow, as over the PDF cards, never the text pointer of the page beneath.
#[test]
fn ui_invariant_the_markdown_join_card_shows_the_arrow_not_the_text_pointer() {
    use prev::pdf::window::{CardLook, Fade, join_card_bounds};
    load_ui_fonts();
    let text = (1..120)
        .map(|n| format!("Line {n} of the reading notes, long enough to run across the page. "))
        .collect::<String>();
    let mut app = App::open_with(
        "Reading notes.md",
        |path| std::fs::write(path, format!("# Reading notes\n\n{text}")).unwrap(),
        |app, opening| {
            app.held = Some(Held::new());
            app.absorb(opening);
        },
    );
    app.frame(TITLE_BAR, Size::new(900., 700.), false);
    finish(&mut app);
    let (top, area) = app.prev.page_area(app.id).expect("the Markdown page");
    let card = join_card_bounds(area) + iced::Vector::new(0.0, top);
    let middle = card.center();
    app.pointer = mouse::Cursor::Available(middle);
    assert_eq!(
        reading_cursor(&mut app),
        mouse::Interaction::Text,
        "the page's own text pointer shows there without the card"
    );
    app.prev.join_card = Some(window_drop::JoinCard {
        window: app.id,
        tabs: 1,
        look: CardLook {
            lit: true,
            fill: 1.0,
            fade: Fade::shown(),
        },
    });
    let mut wrong = Vec::new();
    let mut y = card.y + 2.0;
    while y < card.y + card.height {
        let mut x = card.x + 2.0;
        while x < card.x + card.width {
            app.pointer = mouse::Cursor::Available(iced::Point::new(x, y));
            let shown = reading_cursor(&mut app);
            if shown != mouse::Interaction::Idle {
                wrong.push((x, y, shown));
            }
            x += 8.0;
        }
        y += 8.0;
    }
    app.pointer = mouse::Cursor::Unavailable;
    assert!(
        wrong.is_empty(),
        "the arrow over the join card {card:?}, but {} points showed another pointer, e.g. {:?}",
        wrong.len(),
        &wrong[..wrong.len().min(6)]
    );
}
