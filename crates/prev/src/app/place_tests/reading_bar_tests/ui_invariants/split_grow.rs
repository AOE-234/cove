//! Wish #273: one box for each side of the document. It rests at the edge,
//! warms while the pointer holds on it and, once chosen, is the very box
//! that grows to fill the half the file will open in, with everything else
//! out of the way. Wish #270: nothing pale is left behind the cards.

mod title;

use super::motion::{LONGEST, Stage};
use super::premium_a::image_of;
use super::split_drops::{SURFACE, drop_file, enter, hover, prepare, send, within};
use super::*;
use prev::dnd::DragEvent;
use prev_store::settings::EdgeSplitDelay::{BriefHold, Instant as Immediate};
use settings::SplitOrientation::{Horizontal, Vertical};

const NAMES: [&str; 4] = ["Split Left", "Split Right", "Split Top", "Split Bottom"];
const READY: &str = "Release to open here";
const SIZE: Size = Size::new(1100., 700.);

fn cove(dark: bool) -> Theme {
    ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true)
}

fn edges(app: &App) -> [paired::Edge; 4] {
    app.prev.windows[&app.id].split_targets(false).unwrap()
}

fn formats() -> [(&'static str, App); 4] {
    [
        ("PDF", fixture(1100.)),
        ("Markdown", markdown_app(1100.)),
        ("Photo", photo_app(1100.)),
        ("SVG", svg_app(1100.)),
    ]
}

fn near(a: Rectangle, b: [f32; 4]) -> bool {
    [a.x - b[0], a.y - b[1], a.width - b[2], a.height - b[3]]
        .iter()
        .all(|off| off.abs() <= 0.5)
}

/// What the cards, their hint and the spots say now.
fn words(app: &mut App) -> Vec<String> {
    laid_out_labels(app)
        .into_iter()
        .map(|(text, _)| text)
        .filter(|text| {
            NAMES.contains(&text.as_str())
                || text == READY
                || text.starts_with("Add to")
                || text.starts_with("Open in New")
                || text.contains("Esc")
        })
        .collect()
}

#[test]
fn ui_invariant_split_spots_rest_where_the_design_puts_them() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    for (format, mut app) in formats() {
        let area = prepare(&mut app, SIZE);
        assert_eq!(
            area,
            Rectangle::new(iced::Point::new(0., 54.), Size::new(1100., 646.))
        );
        for (edge, (rest, half)) in edges(&app).into_iter().zip([
            ([8., 317., 104., 120.], [8., 62., 530., 630.]),
            ([988., 317., 104., 120.], [562., 62., 530., 630.]),
            ([450., 62., 200., 46.], [8., 62., 1084., 307.]),
            ([450., 646., 200., 46.], [8., 385., 1084., 307.]),
        ]) {
            assert!(near(edge.rest(), rest), "{format}: {:?}", edge.rest());
            assert!(near(edge.half(), half), "{format}: {:?}", edge.half());
            // At least as much room to hold on it as the old rails had.
            let hit = edge.bounds();
            let old = if rest[3] > rest[2] {
                [104., 264.]
            } else {
                [296., 58.]
            };
            assert!(
                hit.width >= old[0] && hit.height >= old[1],
                "{format}: {hit:?}"
            );
        }
    }
}

/// In windows down to the smallest, the spots keep clear of the cards and of
/// each other, and say their name whole or not at all.
#[test]
fn ui_invariant_split_spots_fit_every_window_whole() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    for (format, mut app) in formats() {
        app.prev.settings.edge_split_delay = Immediate;
        for size in [
            Size::new(420., 320.),
            Size::new(420., 700.),
            Size::new(520., 420.),
            Size::new(640., 480.),
            Size::new(760., 360.),
            Size::new(900., 620.),
            Size::new(1440., 900.),
        ] {
            let scene = format!("{format} {size:?}");
            let area = prepare(&mut app, size);
            let spots = edges(&app);
            let cards = if format == "PDF" {
                let (add, open) = pdf_window::drop_card_bounds(area);
                vec![add, open]
            } else {
                vec![app.prev.windows[&app.id].card_bounds()]
            };
            enter(&mut app, cards[0].center());
            for (i, (edge, name)) in spots.iter().zip(NAMES).enumerate() {
                let rest = edge.rest();
                assert!(within(rest, area), "{scene}: {name} {rest:?}");
                for card in &cards {
                    assert!(
                        rest.intersection(card).is_none(),
                        "{scene}: {name} on {card:?}"
                    );
                }
                for other in &spots[..i] {
                    assert!(
                        rest.intersection(&other.rest()).is_none(),
                        "{scene}: {name}"
                    );
                }
                if let Some(label) = label_bounds(&mut app, name) {
                    assert!(within(label, rest), "{scene}: {name} {label:?} in {rest:?}");
                }
            }
            // Either both of a pair say their name or neither does.
            let named = NAMES.map(|name| label_bounds(&mut app, name).is_some());
            assert!(
                named[0] == named[1] && named[2] == named[3],
                "{scene}: {named:?}"
            );
            assert!(
                named[2] && (size.width < 600. || named[0]),
                "{scene}: {named:?}"
            );
            for edge in spots {
                hover(&mut app, edge.bounds().center());
                assert!(app.prev.chosen_edge(app.id).is_some(), "{scene}");
                assert_eq!(words(&mut app), [READY], "{scene}");
                let label = label_bounds(&mut app, READY).unwrap();
                let half = edge.half();
                assert!(within(label, half), "{scene}: {label:?} in {half:?}");
                assert!(
                    (label.center_x() - half.center_x()).abs() <= 1.
                        && (label.center_y() - half.center_y()).abs() <= 1.,
                    "{scene}: {label:?} in the middle of {half:?}"
                );
            }
            send(&mut app, DragEvent::Left { surface: SURFACE });
        }
    }
}

/// Wish #270, and "the rest step aside": outside the chosen half there is
/// the page under its veil and nothing else, whichever half it is.
#[test]
fn ui_invariant_a_chosen_half_leaves_nothing_else_over_the_page() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    for (format, mut app) in formats() {
        app.prev.settings.edge_split_delay = Immediate;
        let area = prepare(&mut app, SIZE);
        for dark in [false, true] {
            let theme = cove(dark);
            let plain = image_of(&mut app, &theme);
            let (veil, share) = if dark {
                ([0x14, 0x15, 0x18], 0.86)
            } else {
                ([0xF2, 0xF3, 0xF5], 0.78)
            };
            let centre = area.center();
            enter(&mut app, centre);
            let resting = image_of(&mut app, &theme);
            let mut cards = 0;
            for edge in edges(&app) {
                hover(&mut app, edge.bounds().center());
                assert!(app.prev.chosen_edge(app.id).is_some());
                let chosen = image_of(&mut app, &theme);
                let half = edge.half();
                let fill = premium_a::rgb(if dark {
                    Color::from_rgb8(62, 47, 43)
                } else {
                    Color::from_rgb8(253, 243, 240)
                });
                for y in (area.y * 2.) as u32 + 2..((area.y + area.height) * 2.) as u32 - 2 {
                    for x in (4..(area.width * 2.) as u32 - 4).step_by(3) {
                        let at = iced::Point::new(x as f32 / 2., y as f32 / 2.);
                        let seen = chosen.get_pixel(x, y).0;
                        if half.shrink(16.).contains(at) {
                            // Solid: the page never reads through it.
                            let words = Rectangle::new(
                                iced::Point::new(half.center_x() - 100., half.center_y() - 45.),
                                Size::new(200., 90.),
                            );
                            assert!(
                                words.contains(at)
                                    || (0..3).all(|c| seen[c].abs_diff(fill[c]) <= 2),
                                "{format} dark {dark} {edge:?}: {seen:?} at {at:?}"
                            );
                        } else if !half.expand(2.).contains(at) {
                            let page = plain.get_pixel(x, y).0;
                            assert!(
                                (0..3).all(|c| {
                                    let under = f32::from(page[c]) * (1. - share)
                                        + f32::from(veil[c] as u8) * share;
                                    (f32::from(seen[c]) - under).abs() <= 3.
                                }),
                                "{format} dark {dark} {edge:?}: {seen:?} over {page:?} at {at:?}"
                            );
                            cards += u32::from(resting.get_pixel(x, y).0 != seen);
                        }
                    }
                }
                // And away from the edge it is as it was before.
                hover(&mut app, centre);
                assert!(
                    image_of(&mut app, &theme) == resting,
                    "{format} dark {dark} {edge:?}: something stayed lit"
                );
            }
            assert!(cards > 1000, "{format}: the cards were there at rest");
            send(&mut app, DragEvent::Left { surface: SURFACE });
        }
    }
}

/// Feeds a drag event without settling the window: its frames come from the
/// stage, one at a time.
fn drag_to(stage: &mut Stage, at: iced::Point) {
    let info = prev::dnd::DragPayloadInfo {
        file_count: 1,
        is_single_image: false,
    };
    let event = DragEvent::Moved {
        surface: SURFACE,
        x: at.x.into(),
        y: at.y.into(),
    };
    let task = stage.app.prev.handle_surface_drag(event, SURFACE, info);
    stage.app.absorb(task);
}

fn pixel(picture: &[u8], at: iced::Point) -> [u8; 3] {
    let i = (at.y as usize * SIZE.width as usize + at.x as usize) * 4;
    [picture[i], picture[i + 1], picture[i + 2]]
}

/// The chosen box is the one that was held on: it grows from there to its
/// half within a quarter of a second, and goes back the same way.
#[test]
fn ui_invariant_the_held_spot_itself_grows_into_its_half_and_back() {
    load_ui_fonts();
    for (format, mut app) in formats() {
        let area = prepare(&mut app, SIZE);
        app.prev.settings.edge_split_delay = Immediate;
        enter(&mut app, area.center());
        let spots = edges(&app);
        let mut stage = Stage::new(app, true);
        let resting = stage.picture();
        for (edge, name) in spots.into_iter().zip(NAMES) {
            drag_to(&mut stage, edge.bounds().center());
            let (rest, half) = (edge.rest(), edge.half());
            // Looks along the box from the spot to the far end of its half.
            let far = match name {
                "Split Left" => iced::Point::new(half.x + half.width - 4., rest.y + 12.),
                "Split Right" => iced::Point::new(half.x + 4., rest.y + 12.),
                "Split Top" => iced::Point::new(rest.x + 12., half.y + half.height - 4.),
                _ => iced::Point::new(rest.x + 12., half.y + 4.),
            };
            let near = match name {
                "Split Left" => iced::Point::new(rest.x + rest.width - 4., far.y),
                "Split Right" => iced::Point::new(rest.x + 4., far.y),
                "Split Top" => iced::Point::new(far.x, rest.y + rest.height - 4.),
                _ => iced::Point::new(far.x, rest.y + 4.),
            };
            let fill = [253_u8, 243, 240];
            let reach = |picture: &[u8]| {
                (0..=100)
                    .rev()
                    .find(|step| {
                        let t = *step as f32 / 100.;
                        let at = iced::Point::new(
                            near.x + (far.x - near.x) * t,
                            near.y + (far.y - near.y) * t,
                        );
                        let seen = pixel(picture, at);
                        (0..3).all(|c| seen[c].abs_diff(fill[c]) <= 2)
                    })
                    .unwrap_or(0)
            };
            let mut reached = Vec::new();
            let mut frames = 0;
            while stage.frame(vec![]).1 {
                frames += 1;
                assert!(frames < 100, "{format} {name}: never came to rest");
                let picture = stage.picture();
                if frames % 3 == 0 {
                    reached.push(reach(&picture));
                }
                // Its words never come out over its edge.
                for y in 70..690 {
                    for x in [1., 3., 5., 1095., 1097., 1099.] {
                        let [r, _, b] = pixel(&picture, iced::Point::new(x, y as f32));
                        assert!(r < b.saturating_add(30), "{format} {name}: {x}, {y}");
                    }
                }
            }
            assert!(
                (24..=LONGEST).contains(&frames),
                "{format} {name}: {frames} frames"
            );
            assert!(
                reached.windows(2).all(|pair| pair[0] <= pair[1]),
                "{format} {name}: it only ever grows: {reached:?}"
            );
            assert!(
                reached
                    .iter()
                    .filter(|step| (5..95).contains(*step))
                    .count()
                    >= 3,
                "{format} {name}: it is seen on its way: {reached:?}"
            );
            assert_eq!(reach(&stage.picture()), 100, "{format} {name}");

            // Off it again, with nothing left behind.
            drag_to(&mut stage, area.center());
            let frames = stage.frames_to_rest();
            assert!(
                (20..=LONGEST).contains(&frames),
                "{format} {name}: {frames}"
            );
            assert!(stage.picture() == resting, "{format} {name}: it went back");

            // Off it while it still grows, too.
            drag_to(&mut stage, edge.bounds().center());
            for _ in 0..8 {
                stage.frame(vec![]);
            }
            drag_to(&mut stage, area.center());
            stage.frames_to_rest();
            assert!(
                stage.picture() == resting,
                "{format} {name}: it turned back"
            );
        }
    }
}

/// While the pointer holds on it, a spot warms toward the accent and grows a
/// little, and still says its name.
#[test]
fn ui_invariant_a_held_spot_warms_up_and_keeps_its_name() {
    load_ui_fonts();
    let mut app = fixture(1100.);
    let area = prepare(&mut app, SIZE);
    app.prev.settings.edge_split_delay = BriefHold;
    enter(&mut app, area.center());
    let spots = edges(&app);
    let mut stage = Stage::new(app, true);
    let resting = stage.picture();
    for (edge, name) in spots.into_iter().zip(NAMES) {
        paired::TEST_EDGE_TIME.set(Some(Instant::now()));
        drag_to(&mut stage, edge.bounds().center());
        let rest = edge.rest();
        let inside = iced::Point::new(rest.x + 12., rest.y + 12.);
        let mut fills = vec![pixel(&stage.picture(), inside)[2]];
        for _ in 0..4 {
            for _ in 0..10 {
                stage.frame(vec![]);
            }
            fills.push(pixel(&stage.picture(), inside)[2]);
        }
        assert!(
            fills.windows(2).all(|pair| pair[0] >= pair[1]) && fills[0] > fills[4] + 4,
            "{name}: {fills:?}"
        );
        // Just outside where it rests, it has come out a little.
        let outside = iced::Point::new(rest.center_x(), rest.y - 1.);
        assert_ne!(
            pixel(&stage.picture(), outside),
            pixel(&resting, outside),
            "{name}"
        );
        assert!(stage.app.prev.chosen_edge(stage.app.id).is_none());
        let said = words(&mut stage.app);
        assert!(
            NAMES
                .iter()
                .all(|name| said.iter().any(|said| said == name)),
            "{said:?}"
        );
        assert!(!said.iter().any(|said| said == READY));

        drag_to(&mut stage, area.center());
        stage.rest();
        assert!(stage.picture() == resting, "{name}: it cooled down");
    }
    paired::TEST_EDGE_TIME.set(None);
}

/// With Animations off, or the Mac asking for less motion, each state is
/// there in the very next frame.
#[test]
fn ui_invariant_split_spots_switch_at_once_without_motion() {
    load_ui_fonts();
    for mac_asks in [false, true] {
        let mut app = fixture(1100.);
        let area = prepare(&mut app, SIZE);
        enter(&mut app, area.center());
        let spots = edges(&app);
        let mut stage = Stage::new(app, mac_asks);
        if mac_asks {
            stage.app.prev.system_animations = false;
            stage.app.prev.apply_motion();
        }
        for delay in [Immediate, BriefHold] {
            stage.app.prev.settings.edge_split_delay = delay;
            paired::TEST_EDGE_TIME.set(Some(Instant::now()));
            for edge in spots {
                for at in [edge.bounds().center(), area.center()] {
                    drag_to(&mut stage, at);
                    let (_, again) = stage.frame(vec![]);
                    assert!(!again, "{delay:?} {edge:?}: it moves");
                    let first = stage.picture();
                    for _ in 0..5 {
                        stage.frame(vec![]);
                    }
                    assert!(stage.picture() == first, "{delay:?} {edge:?}");
                }
            }
        }
        paired::TEST_EDGE_TIME.set(None);
    }
}

/// The file opens on the side that was chosen as soon as it is chosen, also
/// while its box is still growing, at the document's very edge too. The open
/// document stays as it was.
#[test]
fn ui_invariant_a_drop_counts_while_the_spot_still_grows() {
    load_ui_fonts();
    for index in 0..4 {
        for at_the_edge in [false, true] {
            let mut app = fixture(1100.);
            let area = prepare(&mut app, SIZE);
            let (owner, path) = (app.doc(), app.pdf().path().to_owned());
            let before = std::fs::read(&path).unwrap();
            app.prev.settings.edge_split_delay = BriefHold;
            let mut stage = Stage::new(app, true);
            let start = Instant::now();
            paired::TEST_EDGE_TIME.set(Some(start));
            enter(&mut stage.app, area.center());
            let edge = edges(&stage.app)[index];
            let at = match (at_the_edge, index) {
                (false, _) => edge.bounds().center(),
                (true, 0) => iced::Point::new(0., area.center_y()),
                (true, 1) => iced::Point::new(area.width, area.center_y()),
                (true, 2) => iced::Point::new(area.center_x(), area.y),
                (true, _) => iced::Point::new(area.center_x(), area.y + area.height),
            };
            drag_to(&mut stage, at);
            for _ in 0..10 {
                stage.frame(vec![]);
            }
            let id = stage.app.id;
            assert!(stage.app.prev.chosen_edge(id).is_none());
            let generation = stage.app.prev.windows[&id].file_split.unwrap().generation;
            paired::TEST_EDGE_TIME.set(Some(start + BriefHold.duration().unwrap()));
            stage.app.deliver(vec![Message::EdgeWake(id, generation)]);
            for _ in 0..3 {
                assert!(stage.frame(vec![]).1, "it is growing");
            }
            let app = &mut stage.app;
            drop_file(app, at);
            paired::TEST_EDGE_TIME.set(None);

            assert_eq!(app.doc(), owner);
            let split = app.prev.windows[&id].comparison(id).expect("it split");
            let (orientation, first) = [
                (Vertical, true),
                (Vertical, false),
                (Horizontal, true),
                (Horizontal, false),
            ][index];
            assert_eq!(split.orientation, orientation);
            assert_eq!(split.left_active, !first, "on the side chosen");
            drop(split);
            let peer = app.prev.windows[&id].pair().unwrap().other(owner).unwrap();
            let incoming = app._dir.path().join("Incoming.pdf");
            assert_eq!(app.prev.tab_showing(&incoming), Some(peer));
            assert_eq!(std::fs::read(&path).unwrap(), before);
            let open = app.prev.pdf_mut(owner).unwrap();
            assert!(!open.has_unsaved_in_flight_edits());
            assert_eq!(open.can_undo(), (false, false));
        }
    }
}

fn pointer(app: &mut App, at: iced::Point, event: mouse::Event) {
    app.pointer = mouse::Cursor::Available(at);
    let messages = app.pass(&[Event::Mouse(event)]);
    app.deliver(messages);
    app.settle(vec![]);
}

fn carry(app: &mut App, at: iced::Point) {
    pointer(app, at, mouse::Event::CursorMoved { position: at });
}

/// Takes the second tab by its name and pulls it out to `at`.
fn pull_tab(app: &mut App, at: iced::Point) {
    let _ = image_of(app, &cove(false));
    let from = tab_drag_out::tab_name_at(app, 1);
    pointer(app, from, mouse::Event::ButtonPressed(mouse::Button::Left));
    for step in 1..=6 {
        let t = step as f32 / 6.;
        carry(
            app,
            iced::Point::new(from.x + (at.x - from.x) * t, from.y + (at.y - from.y) * t),
        );
    }
    assert!(app.prev.windows[&app.id].strip.dragging().is_some());
}

/// A tab pulled out over its own window's page meets the same spots beside
/// its one card, for as long as it is carried there.
#[test]
fn ui_invariant_a_tab_pulled_out_meets_the_same_spots() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    for index in 0..4 {
        let mut app = tab_drag_out::two_tabs(1100.);
        let area = prepare(&mut app, SIZE);
        app.prev.settings.edge_split_delay = Immediate;
        let (id, carried) = (app.id, app.doc());
        let other = app.prev.windows[&id].tabs[0].id;
        let aside = iced::Point::new(area.x + 250., area.y + 150.);
        pull_tab(&mut app, aside);
        let resting = words(&mut app);
        assert!(
            resting.contains(&"Open in New Window".to_owned()),
            "{resting:?}"
        );
        assert!(
            NAMES
                .iter()
                .all(|name| resting.contains(&(*name).to_owned())),
            "{resting:?}"
        );
        for edge in edges(&app) {
            carry(&mut app, edge.bounds().center());
            assert!(app.prev.chosen_edge(id).is_some());
            assert_eq!(words(&mut app), [READY]);
            carry(&mut app, aside);
            assert!(app.prev.chosen_edge(id).is_none());
            assert_eq!(words(&mut app), resting);
        }
        let edge = edges(&app)[index];
        let at = edge.bounds().center();
        carry(&mut app, at);
        pointer(
            &mut app,
            at,
            mouse::Event::ButtonReleased(mouse::Button::Left),
        );
        finish(&mut app);
        assert_eq!(app.prev.windows.len(), 1);
        assert_eq!(app.doc(), carried);
        let window = &app.prev.windows[&id];
        assert_eq!(
            window.pair().and_then(|pair| pair.other(carried)),
            Some(other)
        );
        let split = window.comparison(id).expect("it split");
        assert_eq!(
            split.orientation,
            if index < 2 { Vertical } else { Horizontal }
        );
        assert_eq!(
            split.left_active,
            index % 2 == 0,
            "the tab is where it was let go"
        );
        drop(split);
        assert_eq!(words(&mut app), Vec::<String>::new());
    }
}

/// Writes 2x pictures of every state into `COVE_RESTYLE_PROOFS`.
#[test]
fn split_spot_pictures() {
    let Some(out) = std::env::var_os("COVE_RESTYLE_PROOFS") else {
        return;
    };
    let out = Path::new(&out);
    load_ui_fonts();
    ui::motion::set_reduced(true);
    let both = |app: &mut App, name: &str| {
        for (dark, shade) in [(false, "light"), (true, "dark")] {
            render_with_theme(app, cove(dark), out, &format!("{name}-{shade}.png"));
        }
    };
    let sides = ["left", "right", "top", "bottom"];
    let states = |app: &mut App, name: &str, size: Size| {
        let area = prepare(app, size);
        paired::TEST_EDGE_TIME.set(Some(Instant::now()));
        app.prev.settings.edge_split_delay = BriefHold;
        enter(app, area.center());
        both(app, &format!("split-{name}-1-resting"));
        for (edge, side) in edges(app).into_iter().zip(sides) {
            app.prev.settings.edge_split_delay = BriefHold;
            hover(app, edge.bounds().center());
            both(app, &format!("split-{name}-2-holding-{side}"));
            hover(app, area.center());
            app.prev.settings.edge_split_delay = Immediate;
            hover(app, edge.bounds().center());
            both(app, &format!("split-{name}-3-chosen-{side}"));
            hover(app, area.center());
        }
        paired::TEST_EDGE_TIME.set(None);
        send(app, DragEvent::Left { surface: SURFACE });
    };
    states(&mut search_results::guide(1100.), "pdf", SIZE);
    states(
        &mut search_results::guide(420.),
        "pdf-smallest",
        Size::new(420., 320.),
    );
    states(
        &mut search_results::guide(640.),
        "pdf-small",
        Size::new(640., 480.),
    );
    states(&mut markdown_app(1100.), "markdown", SIZE);
    states(&mut photo_app(1100.), "photo", SIZE);
    states(&mut svg_app(1100.), "svg", SIZE);

    // A tab pulled out over its own window's page: the one card.
    let mut tab = search_results::guide(1100.);
    let second = tab._dir.path().join("Student B.pdf");
    std::fs::copy(tab.pdf().path(), &second).unwrap();
    tab.prev.settings.open_in_tabs = true;
    let open = tab.prev.open_paths(vec![second.clone()]);
    tab.absorb(open);
    finish(&mut tab);
    let area = prepare(&mut tab, SIZE);
    let beside = iced::Point::new(area.x + 250., area.y + 150.);
    tab.prev.settings.edge_split_delay = Immediate;
    pull_tab(&mut tab, beside);
    both(&mut tab, "split-tab-1-resting");
    for (edge, side) in edges(&tab).into_iter().zip(sides) {
        carry(&mut tab, edge.bounds().center());
        both(&mut tab, &format!("split-tab-3-chosen-{side}"));
        carry(&mut tab, beside);
    }

    // Another window dragged over notes by its top bar: the one card.
    let mut notes = markdown_app(1100.);
    prepare(&mut notes, SIZE);
    notes.prev.settings.open_in_tabs = false;
    let open = notes.prev.open_paths(vec![second]);
    notes.absorb(open);
    finish(&mut notes);
    let id = notes.id;
    let (&source, window) = notes
        .prev
        .windows
        .iter()
        .find(|(other, _)| **other != id)
        .unwrap();
    let doc = window.active_tab().id;
    notes.prev.join_card = Some(window_drop::JoinCard {
        window: id,
        tabs: 1,
        look: pdf_window::CardLook {
            lit: false,
            fill: 0.,
            fade: pdf_window::Fade::shown(),
        },
    });
    let drag = |over: Option<window_drop::Over>| {
        let spot = match over {
            Some(window_drop::Over::Edge(id, edge)) => {
                Some((window_drop::Spot::Edge(id, edge), Instant::now()))
            }
            _ => None,
        };
        window_drop::WindowDrop {
            source,
            doc,
            docs: vec![doc],
            origin: window_drop::Origin::Tab,
            pointer: iced::Point::ORIGIN,
            over,
            armed: Some(id),
            spot,
            rest: iced::Point::ORIGIN,
            chosen: spot.is_some(),
            cancelled: false,
            shown: 1.,
            shown_since: Instant::now(),
            pictured: false,
            serial: 0,
            touched: Default::default(),
            up_frames: 0,
        }
    };
    notes.prev.window_drop = Some(drag(None));
    let said = words(&mut notes);
    assert!(
        NAMES.iter().all(|name| said.contains(&(*name).to_owned())),
        "{said:?}"
    );
    assert!(said.contains(&"Open in New Tab".to_owned()), "{said:?}");
    both(&mut notes, "split-window-1-resting");
    for (edge, side) in edges(&notes).into_iter().zip(sides) {
        notes.prev.window_drop = Some(drag(Some(window_drop::Over::Edge(id, edge))));
        assert_eq!(words(&mut notes), [READY]);
        both(&mut notes, &format!("split-window-3-chosen-{side}"));
    }

    // The box on its way, frame by frame.
    for (dark, shade) in [(false, "light"), (true, "dark")] {
        let mut app = search_results::guide(1100.);
        let area = prepare(&mut app, SIZE);
        app.prev.settings.edge_split_delay = Immediate;
        enter(&mut app, area.center());
        let left = edges(&app)[0].bounds().center();
        let mut stage = Stage::new(app, true);
        drag_to(&mut stage, left);
        let mut strip = ::image::RgbaImage::new(1100, 700 * 6);
        for (row, frames) in [1, 4, 4, 5, 6, 10].into_iter().enumerate() {
            for _ in 0..frames {
                stage.frame(vec![]);
            }
            let picture = stage.picture_in(&cove(dark));
            let picture = ::image::RgbaImage::from_raw(1100, 700, picture).unwrap();
            ::image::imageops::replace(&mut strip, &picture, 0, row as i64 * 700);
        }
        strip
            .save(out.join(format!("split-pdf-growing-frames-{shade}.png")))
            .unwrap();
    }
}
