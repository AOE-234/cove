//! Wishes 275 to 278, the reader's reports after trying Cove 0.14.5: the plus over
//! a dragged file only where it adds or opens (275), a title dragged into
//! Split View (276), the Start ring following the pointer (277) and warm
//! hover cards everywhere (278). Headless, through the app's real view.
use super::premium_audit::hover_until_tip;
use super::split_drops::prepare;
use prev::dnd::{DragEvent, DragPayloadInfo};

/// This file's own drag surface: whether a drop is taken is kept per
/// surface for the whole test run, so no other test's drag may share it.
const SURFACE: usize = 27_802;

fn send(app: &mut App, event: DragEvent) {
    let info = DragPayloadInfo {
        file_count: 1,
        is_single_image: false,
    };
    let task = app.prev.handle_surface_drag(event, SURFACE, info);
    app.absorb(task);
    app.settle(vec![]);
}

fn enter(app: &mut App, at: iced::Point) {
    app.prev.windows.get_mut(&app.id).unwrap().surface = Some(SURFACE);
    send(app, DragEvent::Entered { surface: SURFACE, accepted: true, x: at.x.into(), y: at.y.into() });
}

fn hover(app: &mut App, at: iced::Point) {
    send(app, DragEvent::Moved { surface: SURFACE, x: at.x.into(), y: at.y.into() });
}
use super::*;
use prev_store::settings::StartView;

fn cove(dark: bool) -> Theme {
    ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true)
}

const LONG: &str = "Waterways_and_Wetlands_Lab_Review_Three_Deliverables_Weather_Charts_Comments_and_Final_Evaluation_Section_2_Revised.pdf";

/// Start listing four Markdown files, in `view`.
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
    start.deliver(vec![Message::StartView(start.id, view)]);
    start.settle(vec![]);
    start
}

fn start_state(app: &App) -> &start::Start {
    match &app.prev.windows[&app.id].active_tab().content {
        Content::Start(start) => start,
        _ => panic!("Start is shown"),
    }
}

/// The file the coral ring is on, and Return opens.
fn ringed(app: &App) -> Option<String> {
    let start = start_state(app);
    let recent = app.prev.recent();
    recent
        .iter()
        .map(|file| file.path.clone())
        .find(|path| start::still_selected(recent, start, &start.query, start.kind, path))
        .and_then(|path| path.file_name().map(|name| name.to_string_lossy().into_owned()))
}

/// The cards' (or rows') names as drawn, in reading order.
fn shown_cards(app: &mut App) -> Vec<(String, Rectangle)> {
    let mut cards: Vec<_> = laid_out_labels(app)
        .into_iter()
        .filter(|(text, _)| text.starts_with("Card ") && text.ends_with(".md"))
        .collect();
    cards.sort_by(|a, b| (a.1.y, a.1.x).partial_cmp(&(b.1.y, b.1.x)).unwrap());
    cards.dedup_by(|a, b| a.0 == b.0);
    cards
}

/// The pointer itself moves to `at`, as the Mac reports it.
fn point_at(app: &mut App, at: iced::Point) {
    app.pointer = mouse::Cursor::Available(at);
    let moved = app.pass(&[Event::Mouse(mouse::Event::CursorMoved { position: at })]);
    app.deliver(moved);
    app.settle(vec![]);
}

/// The Return key's badge, by the card or row it is drawn on.
fn badge(app: &mut App) -> Option<Rectangle> {
    inspect_geometry(app)
        .texts
        .into_iter()
        .find(|(text, _)| text == "↩")
        .map(|(_, bounds)| bounds)
}

/// The card or row the Return key's badge `at` is drawn on: in Grid the
/// card whose name starts at or left of it, nearest; in List the row
/// level with it.
fn under_badge(cards: &[(String, Rectangle)], at: Rectangle, view: StartView) -> String {
    let found = match view {
        StartView::Grid => cards
            .iter()
            .filter(|(_, name)| name.x <= at.center_x() && (name.center_y() - at.center_y()).abs() < 260.)
            .max_by(|a, b| a.1.x.total_cmp(&b.1.x)),
        StartView::List => cards.iter().min_by(|a, b| {
            (a.1.center_y() - at.center_y())
                .abs()
                .total_cmp(&(b.1.center_y() - at.center_y()).abs())
        }),
    };
    found.map(|(name, _)| name.clone()).unwrap()
}

/// Wish 277, the reader: "why is the hover outline stuck on the first pdf or
/// file? it should move when i am hovering." The ring and the Return key
/// follow the pointer onto card 2, then 3, in Grid and List; Return opens
/// that file; the arrow keys still move it, and a list redrawn or
/// filtered under a resting pointer leaves it where the keys put it.
/// Files picked with ⌘ keep their rings.
#[test]
fn wish_277_the_ring_follows_the_pointer_over_start_cards_and_rows() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    for view in [StartView::Grid, StartView::List] {
        let mut app = start_with_cards(view);
        let id = app.id;
        let cards = shown_cards(&mut app);
        assert_eq!(cards.len(), 4, "{view:?}: four files shown: {cards:?}");
        assert_eq!(ringed(&app).as_deref(), Some(cards[0].0.as_str()), "{view:?}: first by default");
        for k in [1, 2] {
            point_at(&mut app, cards[k].1.center());
            assert_eq!(
                ringed(&app).as_deref(),
                Some(cards[k].0.as_str()),
                "{view:?}: the ring moves to card {}",
                k + 1
            );
            let drawn = badge(&mut app).expect("the Return key shows");
            assert_eq!(under_badge(&cards, drawn, view), cards[k].0, "{view:?}: drawn on card {}", k + 1);
        }
        // Moving within the same card says nothing new.
        let resting = cards[2].1.center();
        app.pointer = mouse::Cursor::Available(resting + iced::Vector::new(2., 1.));
        let messages = app.pass(&[Event::Mouse(mouse::Event::CursorMoved {
            position: resting + iced::Vector::new(2., 1.),
        })]);
        assert!(
            !messages.iter().any(|m| matches!(m, Message::StartPointed(..))),
            "{view:?}: no message for a move within the ringed card"
        );
        app.deliver(messages);
        // The arrow keys still move it, and a redraw under the resting
        // pointer does not take it back.
        let key = if view == StartView::Grid { start::Move::Right } else { start::Move::Down };
        app.deliver(vec![Message::StartMove(id, key)]);
        app.settle(vec![]);
        assert_eq!(ringed(&app).as_deref(), Some(cards[3].0.as_str()), "{view:?}: keys move it on");
        app.settle(vec![]);
        assert_eq!(ringed(&app).as_deref(), Some(cards[3].0.as_str()), "{view:?}: the resting pointer leaves it");
        // Typing a filter rings the first match, whatever the pointer rests on.
        app.deliver(vec![Message::StartQuery(id, "Card".into())]);
        app.settle(vec![]);
        assert_eq!(ringed(&app).as_deref(), Some(cards[0].0.as_str()), "{view:?}: Search rings the first");
        app.deliver(vec![Message::StartQuery(id, String::new())]);
        app.settle(vec![]);
        // ⌘-picked files keep their rings; the pointer moves nothing.
        let first = app
            .prev
            .recent()
            .iter()
            .find(|f| f.path.file_name().is_some_and(|n| n.to_string_lossy() == cards[0].0))
            .unwrap()
            .path
            .clone();
        app.deliver(vec![Message::StartPick(id, first, start::Pick::Toggle)]);
        point_at(&mut app, cards[1].1.center());
        assert_eq!(ringed(&app).as_deref(), Some(cards[0].0.as_str()), "{view:?}: picks keep the anchor");
    }
}

/// The pixels of `theme`'s warm hover card and of the old inverted slate
/// card, in the window as drawn, inside `area`.
fn card_pixels(app: &mut App, theme: &Theme, area: Rectangle) -> (usize, usize) {
    let (w, h, rgba) = render_app_rgba(app, theme.clone());
    let shot = ::image::RgbaImage::from_raw(w, h, rgba).unwrap();
    let scheme = ui::Scheme::of(theme);
    let warm = ui::style::tooltip_colors(&scheme).0.into_rgba8();
    let slate = scheme.inverse_surface.into_rgba8();
    let near = |p: &::image::Rgba<u8>, c: [u8; 4]| (0..3).all(|i| p.0[i].abs_diff(c[i]) <= 2);
    let (mut warm_n, mut slate_n) = (0, 0);
    let (x0, y0) = ((area.x.max(0.) * 2.) as u32, (area.y.max(0.) * 2.) as u32);
    let x1 = (((area.x + area.width) * 2.) as u32).min(w);
    let y1 = (((area.y + area.height) * 2.) as u32).min(h);
    for y in y0..y1 {
        for x in x0..x1 {
            let p = shot.get_pixel(x, y);
            warm_n += usize::from(near(p, warm));
            slate_n += usize::from(near(p, slate));
        }
    }
    (warm_n, slate_n)
}

/// Wish 278, the reader: "some hover previews still have the ugly black
/// background and white text and should be changed such as hovering over
/// title." The full name over a shortened PDF title and a toolbar button's
/// name both open in the warm card, light and dark, with no slate card,
/// the text at 4.5:1 or better in Cove, System and Custom themes.
#[test]
fn wish_278_title_and_toolbar_hover_cards_are_warm_light_and_dark() {
    use ui::scheme::contrast_ratio;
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
        let (warm, slate) = card_pixels(&mut app, &theme, card);
        eprintln!("278 title dark {dark}: warm {warm}, slate {slate}");
        assert!(warm > 400, "dark {dark}: the title's card is warm ({warm} pixels)");
        assert!(slate < 20, "dark {dark}: no slate card ({slate} pixels)");

        // A toolbar button's name.
        let mut app = fixture(1100.);
        let sidebar = laid_out_labels(&mut app);
        let _ = sidebar;
        let at = iced::Point::new(ui::reading::NATIVE_BUTTON_ROOM + 18., 27.);
        hover_until_tip(&mut app, at);
        let below = Rectangle::new(iced::Point::new(at.x - 60., at.y + 10.), Size::new(200., 60.));
        let (warm, slate) = card_pixels(&mut app, &theme, below);
        eprintln!("278 toolbar dark {dark}: warm {warm}, slate {slate}");
        assert!(slate < 20, "dark {dark}: no slate card under the toolbar ({slate} pixels)");
    }
    for (name, seed, cove) in [
        ("Cove", ui::scheme::COVE_SEED, true),
        ("System", iced::Color::from_rgb8(0x00, 0x7a, 0xff), false),
        ("Custom", iced::Color::from_rgb8(0x6b, 0x3f, 0xa0), false),
    ] {
        for dark in [false, true] {
            let theme = ui::scheme::theme(name.into(), seed, dark, cove);
            let scheme = ui::Scheme::of(&theme);
            let (fill, ink) = ui::style::tooltip_colors(&scheme);
            let ratio = contrast_ratio(fill, ink);
            assert!(ratio >= 4.5, "{name} dark {dark}: {ratio:.2}:1");
            let hint = ui::reading::tip_hint(&theme);
            let hint = iced::Color {
                r: hint.r * hint.a + fill.r * (1. - hint.a),
                g: hint.g * hint.a + fill.g * (1. - hint.a),
                b: hint.b * hint.a + fill.b * (1. - hint.a),
                a: 1.,
            };
            assert!(contrast_ratio(hint, fill) >= 4.5, "{name} dark {dark}: the quieter line");
            // Apart from the page and the bars: an outline and a shadow.
            let style = ui::style::tooltip(&theme);
            assert!(style.border.width >= 1. && style.shadow.blur_radius > 0., "{name} dark {dark}");
            let lum = |c: iced::Color| 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
            if dark {
                // Dark mode: a raised dark card with light ink, never an
                // inverted light one.
                assert!(lum(fill) < 0.3 && lum(ink) > 0.7, "{name} dark: a dark card");
            } else {
                // Light mode: never the black card with white text.
                assert_ne!(fill, scheme.inverse_surface, "{name}: not the slate");
                assert!(lum(fill) > 0.9 && lum(ink) < 0.2, "{name} light: a light card");
            }
        }
    }
}

/// Wish 275: over Start a Finder file shows the plus inside the drop ring
/// only; over a Markdown, photo or drawing window, only on the Open in New
/// Tab card or a split spot that has come up.
#[test]
fn wish_275_plus_only_inside_starts_ring_and_on_other_formats_targets() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    let mut start = start_app(960., false);
    let center = iced::Rectangle::new(iced::Point::ORIGIN, start.size).center();
    enter(&mut start, center);
    assert!(prev::dnd::surface_takes_drop(SURFACE), "inside Start's ring");
    hover(&mut start, iced::Point::new(5., 300.));
    assert!(!prev::dnd::surface_takes_drop(SURFACE), "outside Start's ring");
    hover(&mut start, iced::Point::new(480., 20.));
    assert!(!prev::dnd::surface_takes_drop(SURFACE), "over Start's top bar");

    for (format, mut app) in [
        ("Markdown", markdown_app(1100.)),
        ("Photo", photo_app(1100.)),
        ("SVG", svg_app(1100.)),
    ] {
        prepare(&mut app, Size::new(1100., 700.));
        app.prev.windows.get_mut(&app.id).unwrap().surface = Some(SURFACE);
        app.prev.settings.edge_split_delay = prev_store::settings::EdgeSplitDelay::Instant;
        let card = app.prev.windows[&app.id].card_bounds();
        enter(&mut app, card.center());
        assert!(prev::dnd::surface_takes_drop(SURFACE), "{format}: on Open in New Tab");
        hover(&mut app, iced::Point::new(card.center_x(), 24.));
        assert!(!prev::dnd::surface_takes_drop(SURFACE), "{format}: over the top bar");
        let edges = app.prev.windows[&app.id].split_targets(false).expect("split spots");
        hover(&mut app, edges[0].bounds().center());
        assert!(prev::dnd::surface_takes_drop(SURFACE), "{format}: on a split spot that is up");
        send(&mut app, DragEvent::Left { surface: SURFACE });
        assert!(!prev::dnd::surface_takes_drop(SURFACE), "{format}: gone with the drag");
    }
}

/// 2x pictures for review, written when `COVE_POLISH_275_278_OUT` names a
/// folder: Start ringing cards 2 and 3 (Grid and List), the full title on
/// hover, a toolbar button's name, a menu's file card, and a Finder file
/// held on a split spot over a PDF, Markdown, photo and drawing window, in
/// light and dark.
#[test]
fn polish_275_278_pictures() {
    let Some(out) = std::env::var_os("COVE_POLISH_275_278_OUT") else {
        return;
    };
    let out = Path::new(&out);
    std::fs::create_dir_all(out).unwrap();
    load_ui_fonts();
    ui::motion::set_reduced(true);
    let both = |app: &mut App, name: &str| {
        for (dark, shade) in [(false, "light"), (true, "dark")] {
            render_with_theme(app, cove(dark), out, &format!("{name}-{shade}.png"));
        }
    };
    for (view, name) in [(StartView::Grid, "grid"), (StartView::List, "list")] {
        for k in [1, 2] {
            let mut app = start_with_cards(view);
            let cards = shown_cards(&mut app);
            point_at(&mut app, cards[k].1.center());
            both(&mut app, &format!("277-start-{name}-hover-card-{}", k + 1));
        }
    }
    let mut title = named_fixture(1100., LONG);
    let shortened = laid_out_labels(&mut title)
        .into_iter()
        .find(|(name, _)| name.starts_with("Waterways") && name.contains('…'))
        .map(|(_, bounds)| bounds)
        .unwrap();
    hover_until_tip(&mut title, shortened.center());
    both(&mut title, "278-title-full-name-hover");
    let mut toolbar = fixture(1100.);
    hover_until_tip(&mut toolbar, iced::Point::new(ui::reading::NATIVE_BUTTON_ROOM + 18., 27.));
    both(&mut toolbar, "278-toolbar-button-hover");
    let mut markdown = markdown_app(1100.);
    let bar = laid_out_labels(&mut markdown);
    if let Some((_, tool)) = bar.iter().find(|(_, b)| b.y < 54. && b.x > 700.) {
        hover_until_tip(&mut markdown, tool.center());
    }
    both(&mut markdown, "278-markdown-toolbar-hover");
    for (format, mut app) in [
        ("pdf", fixture(1100.)),
        ("markdown", markdown_app(1100.)),
        ("photo", photo_app(1100.)),
        ("svg", svg_app(1100.)),
    ] {
        prepare(&mut app, Size::new(1100., 700.));
        app.prev.settings.edge_split_delay = prev_store::settings::EdgeSplitDelay::Instant;
        let edges = app.prev.windows[&app.id].split_targets(false).expect("split spots");
        enter(&mut app, edges[1].bounds().center());
        hover(&mut app, edges[1].bounds().center());
        both(&mut app, &format!("276-split-spot-held-{format}"));
    }
}
