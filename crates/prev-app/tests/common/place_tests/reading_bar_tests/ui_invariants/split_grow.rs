//! Edge split spots rest cleanly, warm while held, grow into
//! their chosen half leaving only the veiled page outside, accept drops while
//! growing, and work identically for pulled tabs and dragged windows.

mod title;

use super::motion::{LONGEST, Stage};
use super::premium_a::image_of;
use super::split_drops::{drop_file, enter, finder_surface, hover, prepare, send, within};
use super::*;
use prev::dnd::DragEvent;
use prev_store::settings::EdgeSplitDelay::{BriefHold, Instant as Immediate};
use prev_test_kit::reading::cove_theme as cove;
use settings::SplitOrientation::{Horizontal, Vertical};

const NAMES: [&str; 4] = ["Split Left", "Split Right", "Split Top", "Split Bottom"];
const READY: &str = "Release to open here";
const SIZE: Size = Size::new(1100., 700.);

fn edges(app: &App) -> [paired::Edge; 4] {
    app.window().split_targets(false).unwrap()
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
        .all(|d| d.abs() <= 0.5)
}

fn words(app: &mut App) -> Vec<String> {
    laid_out_labels(app)
        .into_iter()
        .map(|(t, _)| t)
        .filter(|t| {
            NAMES.contains(&t.as_str())
                || t == READY
                || t.starts_with("Add to")
                || t.starts_with("Open in New")
                || t.contains("Esc")
        })
        .collect()
}

fn drag_to(stage: &mut Stage, at: iced::Point) {
    let info = prev::dnd::DragPayloadInfo {
        file_count: 1,
        is_single_image: false,
    };
    let ev = DragEvent::Moved {
        surface: finder_surface(),
        x: at.x.into(),
        y: at.y.into(),
    };
    let task = stage
        .app
        .prev
        .handle_surface_drag(ev, finder_surface(), info);
    stage.app.absorb(task);
}

fn pixel(picture: &[u8], at: iced::Point) -> [u8; 3] {
    let i = (at.y as usize * SIZE.width as usize + at.x as usize) * 4;
    [picture[i], picture[i + 1], picture[i + 2]]
}

fn pointer(app: &mut App, at: iced::Point, event: mouse::Event) {
    app.pointer = mouse::Cursor::Available(at);
    let msgs = app.pass(&[Event::Mouse(event)]);
    app.deliver(msgs);
    app.settle(vec![]);
}

fn carry(app: &mut App, at: iced::Point) {
    pointer(app, at, mouse::Event::CursorMoved { position: at });
}

fn pull_tab(app: &mut App, at: iced::Point) {
    draw_only(app, &cove(false));
    let from = tab_drag_out::tab_name_at(app, 1);
    pointer(app, from, mouse::Event::ButtonPressed(mouse::Button::Left));
    for step in 1..=6 {
        let t = step as f32 / 6.;
        carry(
            app,
            iced::Point::new(from.x + (at.x - from.x) * t, from.y + (at.y - from.y) * t),
        );
    }
    assert!(app.window().strip.dragging().is_some());
}

#[test]
fn ui_invariant_split_spots_rest_positions_and_fit_every_window() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    let rest_expected = [
        ([8., 317., 104., 120.], [8., 62., 530., 630.]),
        ([988., 317., 104., 120.], [562., 62., 530., 630.]),
        ([450., 62., 200., 46.], [8., 62., 1084., 307.]),
        ([450., 646., 200., 46.], [8., 385., 1084., 307.]),
    ];
    for (format, mut app) in formats() {
        let area = prepare(&mut app, SIZE);
        assert_eq!(
            area,
            Rectangle::new(iced::Point::new(0., 54.), Size::new(1100., 646.))
        );
        for (edge, (rest, half)) in edges(&app).into_iter().zip(rest_expected) {
            assert!(
                near(edge.rest(), rest) && near(edge.half(), half),
                "{format}: {edge:?}"
            );
            let (hit, old) = (
                edge.bounds(),
                if rest[3] > rest[2] {
                    [104., 264.]
                } else {
                    [296., 58.]
                },
            );
            assert!(
                hit.width >= old[0] && hit.height >= old[1],
                "{format}: {hit:?}"
            );
        }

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
                vec![app.window().card_bounds()]
            };
            enter(&mut app, cards[0].center());
            for (i, (edge, name)) in spots.iter().zip(NAMES).enumerate() {
                let rest = edge.rest();
                assert!(within(rest, area), "{scene}: {name}");
                assert!(
                    cards.iter().all(|c| rest.intersection(c).is_none()),
                    "{scene}: {name}"
                );
                assert!(
                    spots[..i]
                        .iter()
                        .all(|o| rest.intersection(&o.rest()).is_none()),
                    "{scene}: {name}"
                );
                if let Some(label) = label_bounds(&mut app, name) {
                    assert!(within(label, rest), "{scene}: {name} {label:?}");
                }
            }
            let named = NAMES.map(|n| label_bounds(&mut app, n).is_some());
            assert!(
                named[0] == named[1]
                    && named[2] == named[3]
                    && named[2]
                    && (size.width < 600. || named[0])
            );
            for edge in spots {
                hover(&mut app, edge.bounds().center());
                assert!(app.prev.chosen_edge(app.id).is_some() && words(&mut app) == [READY]);
                let (label, half) = (label_bounds(&mut app, READY).unwrap(), edge.half());
                assert!(
                    within(label, half)
                        && (label.center_x() - half.center_x()).abs() <= 1.
                        && (label.center_y() - half.center_y()).abs() <= 1.
                );
            }
            send(
                &mut app,
                DragEvent::Left {
                    surface: finder_surface(),
                },
            );
        }
    }
}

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
            let (veil, share, fill) = if dark {
                ([0x14_u8, 0x15, 0x18], 0.86_f32, [62_u8, 47, 43])
            } else {
                ([0xF2_u8, 0xF3, 0xF5], 0.78_f32, [253_u8, 243, 240])
            };
            let centre = area.center();
            enter(&mut app, centre);
            let resting = image_of(&mut app, &theme);
            let mut cards = 0_u32;
            for edge in edges(&app) {
                hover(&mut app, edge.bounds().center());
                assert!(app.prev.chosen_edge(app.id).is_some());
                let chosen = image_of(&mut app, &theme);
                let half = edge.half();
                let words_box = Rectangle::new(
                    iced::Point::new(half.center_x() - 100., half.center_y() - 45.),
                    Size::new(200., 90.),
                );
                for y in (area.y * 2.) as u32 + 2..((area.y + area.height) * 2.) as u32 - 2 {
                    for x in (4..(area.width * 2.) as u32 - 4).step_by(3) {
                        let at = iced::Point::new(x as f32 / 2., y as f32 / 2.);
                        let seen = chosen.get_pixel(x, y).0;
                        if half.shrink(16.).contains(at) {
                            assert!(
                                words_box.contains(at)
                                    || (0..3).all(|c| seen[c].abs_diff(fill[c]) <= 2),
                                "{format} dark {dark}"
                            );
                        } else if !half.expand(2.).contains(at) {
                            let page = plain.get_pixel(x, y).0;
                            assert!((0..3).all(|c| {
                                (f32::from(seen[c])
                                    - (f32::from(page[c]) * (1. - share)
                                        + f32::from(veil[c]) * share))
                                    .abs()
                                    <= 3.
                            }));
                            cards += u32::from(resting.get_pixel(x, y).0 != seen);
                        }
                    }
                }
                hover(&mut app, centre);
                assert!(
                    image_of(&mut app, &theme) == resting,
                    "{format} dark {dark}"
                );
            }
            assert!(cards > 1000);
            send(
                &mut app,
                DragEvent::Left {
                    surface: finder_surface(),
                },
            );
        }
    }
}

#[test]
fn ui_invariant_the_held_spot_grows_into_its_half_pdf() {
    grows_and_returns("PDF", fixture(1100.));
}

#[test]
fn ui_invariant_the_held_spot_grows_into_its_half_markdown() {
    grows_and_returns("Markdown", markdown_app(1100.));
}

#[test]
fn ui_invariant_the_held_spot_grows_into_its_half_photo() {
    grows_and_returns("Photo", photo_app(1100.));
}

#[test]
fn ui_invariant_the_held_spot_grows_into_its_half_svg() {
    grows_and_returns("SVG", svg_app(1100.));
}

/// The chosen box only ever grows into its half, and goes back cleanly.
fn grows_and_returns(format: &str, mut app: App) {
    load_ui_fonts();
    let area = prepare(&mut app, SIZE);
    app.prev.settings.edge_split_delay = Immediate;
    enter(&mut app, area.center());
    let spots = edges(&app);
    let mut stage = Stage::new(app, true);
    let resting = stage.picture();
    for (edge, name) in spots.into_iter().zip(NAMES) {
        drag_to(&mut stage, edge.bounds().center());
        let (rest, half) = (edge.rest(), edge.half());
        let (near, far) = match name {
            "Split Left" => (
                iced::Point::new(rest.x + rest.width - 4., rest.y + 12.),
                iced::Point::new(half.x + half.width - 4., rest.y + 12.),
            ),
            "Split Right" => (
                iced::Point::new(rest.x + 4., rest.y + 12.),
                iced::Point::new(half.x + 4., rest.y + 12.),
            ),
            "Split Top" => (
                iced::Point::new(rest.x + 12., rest.y + rest.height - 4.),
                iced::Point::new(rest.x + 12., half.y + half.height - 4.),
            ),
            _ => (
                iced::Point::new(rest.x + 12., rest.y + 4.),
                iced::Point::new(rest.x + 12., half.y + 4.),
            ),
        };
        let reach = |pic: &[u8]| {
            (0..=100)
                .rev()
                .find(|s| {
                    let t = *s as f32 / 100.;
                    let p = iced::Point::new(
                        near.x + (far.x - near.x) * t,
                        near.y + (far.y - near.y) * t,
                    );
                    (0..3).all(|c| pixel(pic, p)[c].abs_diff([253_u8, 243, 240][c]) <= 2)
                })
                .unwrap_or(0)
        };
        let (mut reached, mut frames) = (Vec::new(), 0);
        while stage.frame(vec![]).1 {
            frames += 1;
            assert!(frames < 100, "{format} {name}");
            let pic = stage.picture();
            if frames % 3 == 0 {
                reached.push(reach(&pic));
            }
            for y in 70..690 {
                for x in [1., 3., 5., 1095., 1097., 1099.] {
                    let [r, _, b] = pixel(&pic, iced::Point::new(x, y as f32));
                    assert!(r < b.saturating_add(30));
                }
            }
        }
        assert!((24..=LONGEST).contains(&frames) && reached.windows(2).all(|p| p[0] <= p[1]));
        assert!(
            reached.iter().filter(|s| (5..95).contains(*s)).count() >= 3
                && reach(&stage.picture()) == 100
        );
        drag_to(&mut stage, area.center());
        assert!((20..=LONGEST).contains(&stage.frames_to_rest()) && stage.picture() == resting);
        drag_to(&mut stage, edge.bounds().center());
        for _ in 0..8 {
            stage.frame(vec![]);
        }
        drag_to(&mut stage, area.center());
        stage.frames_to_rest();
        assert!(stage.picture() == resting);
    }
}

#[test]
fn ui_invariant_the_held_spot_warms_switches_without_motion_and_accepts_mid_growth_drops() {
    load_ui_fonts();

    // 1. BriefHold warms toward accent while keeping all 4 spot names, then cools on exit.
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
            fills.windows(2).all(|p| p[0] >= p[1]) && fills[0] > fills[4] + 4,
            "{name}: {fills:?}"
        );
        let outside = iced::Point::new(rest.center_x(), rest.y - 1.);
        assert_ne!(pixel(&stage.picture(), outside), pixel(&resting, outside));
        assert!(stage.app.prev.chosen_edge(stage.app.id).is_none());
        let said = words(&mut stage.app);
        assert!(
            NAMES.iter().all(|n| said.iter().any(|s| s == n)) && !said.iter().any(|s| s == READY)
        );
        drag_to(&mut stage, area.center());
        stage.rest();
        assert!(stage.picture() == resting);
    }
    paired::TEST_EDGE_TIME.set(None);

    // 2. With animations off or reduced system motion, spots switch in one frame.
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
                    assert!(!stage.frame(vec![]).1);
                    let first = stage.picture();
                    for _ in 0..5 {
                        stage.frame(vec![]);
                    }
                    assert!(stage.picture() == first);
                }
            }
        }
        paired::TEST_EDGE_TIME.set(None);
    }

    // 3. Drops mid-growth (center & document edge) split onto chosen side leaving owner bytes untouched.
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
                assert!(stage.frame(vec![]).1);
            }
            drop_file(&mut stage.app, at);
            paired::TEST_EDGE_TIME.set(None);
            let app = &mut stage.app;
            assert_eq!(app.doc(), owner);
            let split = app.prev.windows[&id].comparison(id).expect("split");
            let (orientation, first) = [
                (Vertical, true),
                (Vertical, false),
                (Horizontal, true),
                (Horizontal, false),
            ][index];
            assert!(split.orientation == orientation && split.left_active == !first);
            drop(split);
            let peer = app.prev.windows[&id].pair().unwrap().other(owner).unwrap();
            assert_eq!(
                app.prev.tab_showing(&app._dir.path().join("Incoming.pdf")),
                Some(peer)
            );
            assert_eq!(std::fs::read(&path).unwrap(), before);
            let open = app.prev.pdf_mut(owner).unwrap();
            assert!(!open.has_unsaved_in_flight_edits() && open.undo_state() == Default::default());
        }
    }
}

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
            resting.contains(&"Open in New Window".to_owned())
                && NAMES.iter().all(|n| resting.contains(&(*n).to_owned()))
        );
        for edge in edges(&app) {
            carry(&mut app, edge.bounds().center());
            assert!(app.prev.chosen_edge(id).is_some() && words(&mut app) == [READY]);
            carry(&mut app, aside);
            assert!(app.prev.chosen_edge(id).is_none() && words(&mut app) == resting);
        }
        let at = edges(&app)[index].bounds().center();
        carry(&mut app, at);
        pointer(
            &mut app,
            at,
            mouse::Event::ButtonReleased(mouse::Button::Left),
        );
        finish(&mut app);
        assert!(app.prev.windows.len() == 1 && app.doc() == carried);
        let window = &app.prev.windows[&id];
        assert_eq!(window.pair().and_then(|p| p.other(carried)), Some(other));
        let split = window.comparison(id).expect("split");
        assert!(
            split.orientation == if index < 2 { Vertical } else { Horizontal }
                && split.left_active == (index % 2 == 0)
        );
        drop(split);
        assert!(words(&mut app).is_empty());
    }

    // Drag a PDF window over Markdown and check every split destination.
    let mut notes = markdown_app(1100.);
    let second = notes._dir.path().join("Student B.pdf");
    twelve_pages(&second);
    prepare(&mut notes, SIZE);
    notes.prev.settings.open_in_tabs = false;
    let open = notes.prev.open_paths(vec![second]);
    notes.absorb(open);
    finish(&mut notes);
    let id = notes.id;
    let (&source, window) = notes.prev.windows.iter().find(|(o, _)| **o != id).unwrap();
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
            Some(window_drop::Over::Edge(w, e)) => {
                Some((window_drop::Spot::Edge(w, e), Instant::now()))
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
        NAMES.iter().all(|n| said.contains(&(*n).to_owned()))
            && said.contains(&"Open in New Tab".to_owned())
    );
    for edge in edges(&notes) {
        notes.prev.window_drop = Some(drag(Some(window_drop::Over::Edge(id, edge))));
        assert_eq!(words(&mut notes), [READY]);
    }
}
