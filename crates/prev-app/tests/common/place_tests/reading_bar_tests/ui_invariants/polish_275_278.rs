//! To 278: the plus over a dragged file only where it adds or opens
//! (275), a title dragged into Split View (276), the Start ring following the
//! pointer (277) and warm hover cards everywhere (278). Headless, through the
//! app's real view.

use super::hover_until_tip;
use super::split_drops::{prepare, send_on};
use super::*;
use prev::dnd::{DragEvent, DragPayloadInfo};
use prev_store::settings::StartView;
use prev_test_kit::reading::cove_theme as cove;

/// Dedicated drag surface so no other test's drag shares acceptance state.
const SURFACE: usize = 27_802;

const LONG: &str = "Waterways_and_Wetlands_Lab_Review_Three_Deliverables_Weather_Charts_Comments_and_Final_Evaluation_Section_2_Revised.pdf";

fn send_drag(app: &mut App, event: DragEvent) {
    send_on(app, SURFACE, event);
}

fn enter(app: &mut App, at: iced::Point) {
    app.prev.windows.get_mut(&app.id).unwrap().surface = Some(SURFACE);
    send_drag(
        app,
        DragEvent::Entered {
            surface: SURFACE,
            accepted: true,
            x: at.x.into(),
            y: at.y.into(),
        },
    );
}

fn hover(app: &mut App, at: iced::Point) {
    send_drag(
        app,
        DragEvent::Moved {
            surface: SURFACE,
            x: at.x.into(),
            y: at.y.into(),
        },
    );
}

fn start_with_cards(view: StartView) -> App {
    let mut start = start_app(960., false);
    let files: Vec<PathBuf> = (1..=4)
        .map(|n| {
            let path = start._dir.path().join(format!("Card {n}.md"));
            std::fs::write(&path, format!("# Card {n}\n")).unwrap();
            path
        })
        .collect();
    start.recent(&files);
    start.send(Message::StartView(start.id, view));
    start
}

fn ringed(app: &App) -> Option<String> {
    let Content::Start(start) = &app.window().active_tab().content else {
        panic!("Start is shown");
    };
    let recent = app.prev.recent();
    recent
        .iter()
        .map(|file| &file.path)
        .find(|path| start::still_selected(recent, start, &start.query, start.kind, path))
        .and_then(|path| path.file_name().map(|n| n.to_string_lossy().into_owned()))
}

fn shown_cards(app: &mut App) -> Vec<(String, Rectangle)> {
    let mut cards: Vec<_> = laid_out_labels(app)
        .into_iter()
        .filter(|(text, _)| text.starts_with("Card ") && text.ends_with(".md"))
        .collect();
    cards.sort_by(|a, b| (a.1.y, a.1.x).partial_cmp(&(b.1.y, b.1.x)).unwrap());
    cards.dedup_by(|a, b| a.0 == b.0);
    cards
}

fn badge(app: &mut App) -> Option<Rectangle> {
    inspect_geometry(app)
        .texts
        .into_iter()
        .find(|(text, _)| text == "↩")
        .map(|(_, bounds)| bounds)
}

fn under_badge(cards: &[(String, Rectangle)], at: Rectangle, view: StartView) -> String {
    let found = match view {
        StartView::Grid => cards
            .iter()
            .filter(|(_, name)| {
                name.x <= at.center_x() && (name.center_y() - at.center_y()).abs() < 260.
            })
            .max_by(|a, b| a.1.x.total_cmp(&b.1.x)),
        StartView::List => cards.iter().min_by(|a, b| {
            (a.1.center_y() - at.center_y())
                .abs()
                .total_cmp(&(b.1.center_y() - at.center_y()).abs())
        }),
    };
    found.unwrap().0.clone()
}

/// The ring and Return badge follow the pointer in Grid and List,
/// arrow keys and filter keep precedence, and ⌘-picked files keep their anchor.
#[test]
fn the_ring_follows_the_pointer_over_start_cards_and_rows() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    for view in [StartView::Grid, StartView::List] {
        let mut app = start_with_cards(view);
        let id = app.id;
        let cards = shown_cards(&mut app);
        assert_eq!(cards.len(), 4, "{view:?}: four files shown: {cards:?}");
        assert_eq!(
            ringed(&app).as_deref(),
            Some(cards[0].0.as_str()),
            "{view:?}: first by default"
        );
        for k in [1, 2] {
            move_pointer(&mut app, cards[k].1.center());
            assert_eq!(
                ringed(&app).as_deref(),
                Some(cards[k].0.as_str()),
                "{view:?}: card {}",
                k + 1
            );
            let drawn = badge(&mut app).expect("the Return key shows");
            assert_eq!(
                under_badge(&cards, drawn, view),
                cards[k].0,
                "{view:?}: card {}",
                k + 1
            );
        }
        // Moving within the same card says nothing new.
        let resting = cards[2].1.center() + iced::Vector::new(2., 1.);
        app.pointer = mouse::Cursor::Available(resting);
        let messages = app.pass(&[Event::Mouse(mouse::Event::CursorMoved {
            position: resting,
        })]);
        assert!(
            !messages
                .iter()
                .any(|m| matches!(m, Message::StartPointed(..))),
            "{view:?}: no message for a move within the ringed card"
        );
        app.deliver(messages);
        // Arrow keys move it on; a redraw under the resting pointer leaves it.
        let key = if view == StartView::Grid {
            start::Move::Right
        } else {
            start::Move::Down
        };
        app.send(Message::StartMove(id, key));
        assert_eq!(
            ringed(&app).as_deref(),
            Some(cards[3].0.as_str()),
            "{view:?}: keys move it on"
        );
        app.settle(vec![]);
        assert_eq!(
            ringed(&app).as_deref(),
            Some(cards[3].0.as_str()),
            "{view:?}: resting pointer"
        );
        // Typing a filter rings the first match regardless of pointer position.
        app.send(Message::StartQuery(id, "Card".into()));
        assert_eq!(
            ringed(&app).as_deref(),
            Some(cards[0].0.as_str()),
            "{view:?}: Search rings first"
        );
        app.send(Message::StartQuery(id, String::new()));
        // ⌘-picked files keep their rings; the pointer moves nothing.
        let first = app
            .prev
            .recent()
            .iter()
            .find(|f| {
                f.path
                    .file_name()
                    .is_some_and(|n| n.to_string_lossy() == cards[0].0)
            })
            .unwrap()
            .path
            .clone();
        app.deliver(vec![Message::StartPick(id, first, start::Pick::Toggle)]);
        move_pointer(&mut app, cards[1].1.center());
        assert_eq!(
            ringed(&app).as_deref(),
            Some(cards[0].0.as_str()),
            "{view:?}: picks keep anchor"
        );
    }
}

/// The full name over a shortened PDF title and a toolbar button's
/// hover card both draw in the warm card, light and dark, with no slate card.
/// (Theme-wide token, contrast, hint, outline and shadow checks live in
/// `premium_d::ui_invariant_dark_tooltips_use_the_warm_inverse`.)
#[test]
fn title_and_toolbar_hover_cards_are_warm_light_and_dark() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    for dark in [false, true] {
        let theme = cove(dark);
        let mut app = named_fixture(1100., LONG);
        let title = laid_out_labels(&mut app)
            .into_iter()
            .find(|(name, _)| name.starts_with("Waterways") && name.contains('…'))
            .map(|(_, bounds)| bounds)
            .expect("a shortened title");
        hover_until_tip(&mut app, title.center());
        let full = label_bounds(&mut app, LONG).expect("the full name opens on hover");
        let card = Rectangle::new(
            iced::Point::new(full.x - 10., full.y - 6.),
            Size::new(full.width + 20., full.height + 12.),
        );
        let (warm, slate) = tooltip_pixels(&mut app, &theme, card);
        assert!(
            warm > 400,
            "dark {dark}: the title's card is warm ({warm} pixels)"
        );
        assert!(slate < 20, "dark {dark}: no slate card ({slate} pixels)");

        let mut app = fixture(1100.);
        let at = iced::Point::new(ui::reading::NATIVE_BUTTON_ROOM + 18., 27.);
        hover_until_tip(&mut app, at);
        let below = Rectangle::new(
            iced::Point::new(at.x - 60., at.y + 10.),
            Size::new(200., 60.),
        );
        let (_, slate) = tooltip_pixels(&mut app, &theme, below);
        assert!(
            slate < 20,
            "dark {dark}: no slate card under the toolbar ({slate} pixels)"
        );
    }
}

/// Over Start a Finder file shows the plus inside the drop ring only;
/// over Markdown, Photo or SVG, only on Open in New Tab or a shown split spot.
#[test]
fn plus_only_inside_starts_ring_and_on_other_formats_targets() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    let mut start = start_app(960., false);
    let center = iced::Rectangle::new(iced::Point::ORIGIN, start.size).center();
    enter(&mut start, center);
    assert!(
        prev::dnd::surface_takes_drop(SURFACE),
        "inside Start's ring"
    );
    for (at, what) in [
        (iced::Point::new(5., 300.), "outside Start's ring"),
        (iced::Point::new(480., 20.), "over Start's top bar"),
    ] {
        assert!(!prev::dnd::surface_badge_at(SURFACE, at), "{what}");
        hover(&mut start, at);
        assert!(!prev::dnd::surface_takes_drop(SURFACE), "{what}");
    }

    for (format, mut app) in [
        ("Markdown", markdown_app(1100.)),
        ("Photo", photo_app(1100.)),
        ("SVG", svg_app(1100.)),
    ] {
        prepare(&mut app, Size::new(900., 700.));
        app.prev.windows.get_mut(&app.id).unwrap().surface = Some(SURFACE);
        app.prev.settings.edge_split_delay = prev_store::settings::EdgeSplitDelay::Instant;
        let card = app.window().card_bounds();
        enter(&mut app, card.center());
        // AppKit needs the answer before the queued Moved reaches the app.
        let blank = iced::Point::new(210., 180.);
        let badge = |at| prev::dnd::surface_badge_at(SURFACE, at);
        assert!(!badge(blank), "{format}: jumped off the card");
        hover(&mut app, blank);
        let target = if format == "Markdown" {
            iced::Point::new(450., 330.)
        } else {
            card.center()
        };
        assert!(
            card.contains(target) && badge(target),
            "{format}: jumped onto the card"
        );
        hover(&mut app, card.center());
        assert!(
            prev::dnd::surface_takes_drop(SURFACE),
            "{format}: on Open in New Tab"
        );
        hover(&mut app, iced::Point::new(card.center_x(), 24.));
        assert!(
            !prev::dnd::surface_takes_drop(SURFACE),
            "{format}: over the top bar"
        );
        let edges = app.window().split_targets(false).expect("split spots");
        assert!(badge(edges[0].bounds().center()), "{format}: instant split");
        hover(&mut app, edges[0].bounds().center());
        assert!(
            prev::dnd::surface_takes_drop(SURFACE),
            "{format}: on a split spot that is up"
        );
        send_drag(&mut app, DragEvent::Left { surface: SURFACE });
        assert!(!badge(card.center()), "{format}: drag ended");
        assert!(
            !prev::dnd::surface_takes_drop(SURFACE),
            "{format}: gone with the drag"
        );
    }
}

#[test]
fn ui_invariant_finder_badge_precedes_queued_moves_in_each_window() {
    super::split_drops::hold_finder_drag();
    const VIEW: usize = 27_503;
    let blank = iced::Point::new(210., 180.);
    for (kind, mut app) in [
        ("Markdown", markdown_app(900.)),
        ("Photo", photo_app(900.)),
        ("PDF", fixture(900.)),
        ("Start", start_app(900., false)),
    ] {
        app.prev.windows.get_mut(&app.id).unwrap().surface = Some(VIEW);
        app.frame(TITLE_BAR, Size::new(900., 700.), false);
        let _ = reading_image(&mut app, false);
        let (from, to) = match kind {
            "Start" => (iced::Point::new(5., 300.), blank),
            "PDF" => (
                blank,
                pdf_window::drop_card_bounds(app.pdf().drop_area())
                    .1
                    .center(),
            ),
            _ => (blank, iced::Point::new(450., 330.)),
        };
        let badge = |at| prev::dnd::surface_badge_at(VIEW, at);
        prev::dnd::set_surface_drag(
            VIEW,
            DragPayloadInfo {
                file_count: 1,
                is_single_image: false,
            },
        );
        let send = |app: &mut App, event| {
            let task = app.prev.handle_drag(event);
            app.absorb(task);
            app.settle(vec![]);
        };
        // Both native callbacks can run before Cove processes even Entered.
        assert!(!badge(from) && badge(to), "{kind}: first jump");
        send(
            &mut app,
            DragEvent::Entered {
                surface: VIEW,
                accepted: true,
                x: from.x.into(),
                y: from.y.into(),
            },
        );
        for i in 1..=24 {
            let at = from + (to - from) * (i as f32 / 24.);
            let before = badge(at);
            send(
                &mut app,
                DragEvent::Moved {
                    surface: VIEW,
                    x: at.x.into(),
                    y: at.y.into(),
                },
            );
            assert_eq!(
                before,
                prev::dnd::surface_takes_drop(VIEW),
                "{kind}: move {i}"
            );
        }
        assert!(badge(to) && !badge(from), "{kind}: jump off");
        send(&mut app, DragEvent::Left { surface: VIEW });
        assert!(!badge(to), "{kind}: exited");
        prev::dnd::clear_file_badge(VIEW);
    }
}
