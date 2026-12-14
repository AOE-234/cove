//! Wish #151, reopened. The reader: "there is a bug when grabbing the scroll bar
//! with the laser on the cursor for some reason joins the laser as well".
//!
//! What happened on d5089da: a page bar (PDF, Markdown) widens when the
//! pointer comes within 22 points of the window's edge, but takes hold only
//! within 14. A press in the 8 points between, just left of the widened
//! thumb, went to the Laser layer. It drew nothing for the press itself, but
//! as the pointer left the bar's strip with the button still down the Laser
//! dot came back and followed the drag while the pointer was hidden: the
//! pointer turned into the Laser. And in Markdown, Photo and SVG, a drag that
//! did hold the bar hid the pointer as soon as it drifted off the bar's
//! strip (10 points wide in Photo and SVG).
//!
//! Done when: with the Laser on, a drag that starts on the bar, in a PDF,
//! Markdown, Photo or SVG, scrolls the page with only the plain arrow moving.
//! No Laser dot or trail is drawn while pointing at or dragging the bar, even
//! if the drag wanders off the bar onto the page before release. After the
//! release, back on the page, the Laser draws as before.
//!
//! These checks drive the real window headless (drawn in memory, no window
//! on screen), events grouped the way the window delivers them, and look at
//! the drawn picture and the pointer after every step.

use super::*;
use mouse::Event::{ButtonPressed, ButtonReleased, CursorMoved};

/// Several events in one pass, with the pointer where the last one left it,
/// as the real window hands them over; then what they asked for is done.
fn batch(app: &mut App, last: iced::Point, events: Vec<mouse::Event>) {
    app.pointer = mouse::Cursor::Available(last);
    let events: Vec<Event> = events.into_iter().map(Event::Mouse).collect();
    let messages = app.pass(&events);
    app.deliver(messages);
    app.settle(vec![]);
}

/// How many pixels of the drawn window are the Laser's red (default colour,
/// #FF3B30-like): strongly red, which neither the warm coral scroll bar
/// (#B77762) nor any of these documents is.
fn laser_red(app: &mut App) -> usize {
    let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);
    let (_, _, rgba) = render_app_rgba(app, theme);
    rgba.as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[0] > 220 && p[1] < 120 && p[2] < 120)
        .count()
}

/// The plain arrow: what the window shows for `Idle` and for `None`.
fn arrow(interaction: mouse::Interaction) -> bool {
    matches!(interaction, mouse::Interaction::Idle | mouse::Interaction::None)
}

fn scroller_at(app: &mut App, x: f32) -> (Rectangle, Rectangle, Vector) {
    app.scrollers()
        .into_iter()
        .filter(|(b, c, _)| c.height > b.height || c.width > b.width)
        .min_by(|a, b| (a.0.x - x).abs().total_cmp(&(b.0.x - x).abs()))
        .expect("a scroller that scrolls")
}

/// With the Laser on: the pointer goes from `page` to `press` on a bar and
/// presses there, drags `steps` times by `step`, ending away from the bar on
/// the page, and lets go. At every step the Laser draws nothing, and while
/// the button is down the pointer is the arrow. A press 18 points in, on a
/// page bar's widened strip but left of where it takes hold, holds nothing
/// and scrolls nothing, as without the Laser (wish #136), but is the bar's
/// all the same: the Laser stays out of it. Then the Laser draws on the page again. Returns how
/// far the scroller starting at `x` moved, along `step`'s main direction.
fn drag_from_bar(
    app: &mut App,
    name: &str,
    x: f32,
    page: iced::Point,
    press: iced::Point,
    step: Vector,
    steps: usize,
) -> f32 {
    // A fresh Laser: an earlier check's last stroke may still be fading,
    // for as long as a slow machine takes.
    app.shortcut(Action::LaserPointer);
    app.shortcut(Action::LaserPointer);
    batch(app, page, vec![CursorMoved { position: page }]);
    assert!(laser_red(app) > 100, "{name}: the Laser dot shows on the page first");
    let start = scroller_at(app, x).2;

    let mid = iced::Point::new((page.x + press.x) / 2., (page.y + press.y) / 2.);
    batch(
        app,
        press,
        vec![
            CursorMoved { position: mid },
            CursorMoved { position: press },
            ButtonPressed(mouse::Button::Left),
        ],
    );
    let mut seen = vec![format!("pressed at {press:?}")];
    // While the button is down, the arrow; once it is let go on the page,
    // the Laser has the pointer again, but the drag leaves no trail.
    let mut check = |app: &mut App, at: iced::Point, step: &str, held: bool| {
        let pointer = reading_cursor(app);
        let red = laser_red(app);
        seen.push(format!("{step} at {at:?}: pointer {pointer:?}, {red} red pixels"));
        assert!(
            (arrow(pointer) || !held) && red == 0,
            "{name}: with the Laser on, a drag from the scroll bar must move only the \
             arrow and draw no Laser dot or trail:\n  {}",
            seen.join("\n  ")
        );
    };
    check(app, press, "pressed", true);
    let mut at = press;
    for n in 1..=steps {
        // Two moves to a pass, as a 120 Hz drag gives them.
        let a = at + step * 0.5;
        at += step;
        batch(app, at, vec![CursorMoved { position: a }, CursorMoved { position: at }]);
        check(app, at, &format!("drag step {n}"), true);
    }
    batch(app, at, vec![ButtonReleased(mouse::Button::Left)]);
    check(app, at, "released", false);
    let end = scroller_at(app, x).2;
    let moved = if step.y.abs() >= step.x.abs() { end.y - start.y } else { end.x - start.x };

    // Back on the page the Laser has it again: no pointer, the dot, and a
    // stroke draws.
    batch(app, page, vec![CursorMoved { position: page }]);
    assert_eq!(reading_cursor(app), mouse::Interaction::Hidden, "{name}: Laser back on the page");
    assert!(laser_red(app) > 100, "{name}: the Laser dot is back on the page");
    let before = scroller_at(app, x).2;
    let to = iced::Point::new(page.x + 60., page.y + 40.);
    batch(app, page, vec![ButtonPressed(mouse::Button::Left)]);
    batch(app, to, vec![CursorMoved { position: to }]);
    assert!(laser_red(app) > 300, "{name}: a Laser stroke draws on the page after the drag");
    batch(app, to, vec![ButtonReleased(mouse::Button::Left)]);
    assert_eq!(scroller_at(app, x).2, before, "{name}: a Laser stroke on the page scrolled it");
    moved
}

/// Down the bar for a while, then off it to the left onto the page.
fn down_then_off(app: &mut App, name: &str, x: f32, page: iced::Point, press: iced::Point) -> f32 {
    // 8 steps of 4 points left and 30 down: 32 points off the bar's edge.
    drag_from_bar(app, name, x, page, press, Vector::new(-4., 30.), 8)
}

#[test]
fn ui_invariant_wish_151_a_drag_from_the_pdf_scroll_bar_never_draws_with_the_laser() {
    ui::motion::set_reduced(false);
    load_ui_fonts();
    for (press_in, holds) in [(18., false), (8., true)] {
        let mut app = fixture(1100.);
        app.shortcut(Action::LaserPointer);
        let (b, _, _) = scroller_at(&mut app, 0.);
        let right = b.x + b.width;
        let name = format!("PDF, pressed {press_in} points in");
        let moved = down_then_off(
            &mut app,
            &name,
            b.x,
            iced::Point::new(b.center_x(), b.y + 200.),
            iced::Point::new(right - press_in, b.y + 20.),
        );
        if holds {
            assert!(moved > 200., "{name}: dragging the bar scrolled {moved} points");
        }
    }
}

#[test]
fn ui_invariant_wish_151_a_drag_from_the_markdown_scroll_bar_never_draws_with_the_laser() {
    ui::motion::set_reduced(false);
    load_ui_fonts();
    for (press_in, holds) in [(18., false), (8., true)] {
        let mut app = App::open("Survey notes.md", |path| {
            std::fs::write(path, "A paragraph long enough to fill the line.\n\n".repeat(80)).unwrap()
        });
        app.frame(TITLE_BAR, Size::new(1100., 700.), false);
        app.shortcut(Action::LaserPointer);
        let (b, _, _) = scroller_at(&mut app, 0.);
        let right = b.x + b.width;
        let name = format!("Markdown, pressed {press_in} points in");
        let moved = down_then_off(
            &mut app,
            &name,
            b.x,
            iced::Point::new(b.center_x(), b.y + 200.),
            iced::Point::new(right - press_in, b.y + 20.),
        );
        if holds {
            assert!(moved > 200., "{name}: dragging the bar scrolled {moved} points");
        }
    }
}

#[test]
fn ui_invariant_wish_151_a_drag_from_the_photo_and_svg_scroll_bars_never_draws_with_the_laser() {
    ui::motion::set_reduced(false);
    load_ui_fonts();
    for name in ["Large photo.png", "Large diagram.svg"] {
        let mut app = App::open(name, |p| {
            if p.extension().unwrap() == "svg" {
                std::fs::write(p, r##"<svg xmlns="http://www.w3.org/2000/svg" width="3000" height="3000"><rect width="3000" height="3000" fill="#e8e0d0"/><circle cx="1500" cy="1500" r="1200" fill="#88aacc"/></svg>"##).unwrap();
            } else {
                ::image::RgbaImage::from_pixel(3000, 3000, ::image::Rgba([200, 180, 160, 255]))
                    .save(p)
                    .unwrap();
            }
        });
        app.frame(TITLE_BAR, Size::new(1100., 700.), false);
        app.shortcut(Action::ActualSize);
        app.shortcut(Action::LaserPointer);
        let (b, c, offset) = scroller_at(&mut app, 0.);
        assert!(
            c.height > b.height && c.width > b.width,
            "{name} scrolls both ways"
        );
        // Actual Size keeps the image center in view, so both thumbs
        // start halfway along their tracks. Grab each thumb at its center.
        let center = Vector::new((c.width - b.width) / 2., (c.height - b.height) / 2.);
        assert!(
            (offset.x - center.x).abs() < 2. && (offset.y - center.y).abs() < 2.,
            "{name} Actual Size moved the picture: {offset:?} vs {center:?}"
        );
        let (right, bottom) = (b.x + b.width, b.y + b.height);
        let page = iced::Point::new(b.center_x(), b.center_y());
        // The right bar: down it, then off to the left.
        let moved = down_then_off(
            &mut app,
            &format!("{name}, right bar"),
            b.x,
            page,
            iced::Point::new(right - 5., b.center_y()),
        );
        assert!(moved > 100., "{name}: dragging the right bar scrolled {moved} points");
        // The bottom bar: along it, then up off it.
        let moved = drag_from_bar(
            &mut app,
            &format!("{name}, bottom bar"),
            b.x,
            page,
            iced::Point::new(b.center_x(), bottom - 5.),
            Vector::new(40., -4.),
            8,
        );
        assert!(
            moved > 100.,
            "{name}: dragging the bottom bar moved it {moved} points"
        );
    }
}

#[test]
fn ui_invariant_225_laser_follows_both_pdf_pages_and_leaves_split_controls_alone() {
    use iced::Point;
    use mouse::Interaction::{Grab, Hidden, ResizingHorizontally};
    ui::motion::set_reduced(true);
    load_ui_fonts();
    for paired in [true, false] {
        let mut app = fixture(1100.);
        if paired {
            super::paired_pdfs::add(&mut app, "Other.pdf", &[(530, 690); 8]);
            app.shortcut(Action::CompareTabs);
        } else {
            show_again(&mut app);
        }
        finish(&mut app);
        app.shortcut(Action::LaserPointer);
        let doc = app.doc();
        let pdf = app.prev.pdf_mut(doc).unwrap();
        pdf.set_laser_prefs(pdf.laser_color(), false, true, pdf.laser_duration(), pdf.laser_size());
        let left = scroller_at(&mut app, 0.).0;
        let right = scroller_at(&mut app, 560.).0;
        assert!(left.x + left.width < right.x);
        let divider = Point::new((left.x + left.width + right.x) / 2., left.center_y());
        let point = |app: &mut App, position| {
            batch(app, position, vec![CursorMoved { position }]);
            reading_cursor(app)
        };
        assert_eq!(laser_red(&mut app), 0);
        for pane in [left, right] {
            let page = pane.center();
            assert_eq!(point(&mut app, page), Hidden, "paired={paired} {pane:?}");
            assert!(laser_red(&mut app) > 100);
            assert_eq!(point(&mut app, divider), ResizingHorizontally);
            assert_eq!(laser_red(&mut app), 0);
            let bar = Point::new(
                divider.x + if pane == left { -11. } else { 11. },
                pane.y + 20.,
            );
            assert_eq!(point(&mut app, bar), Grab);
            batch(&mut app, bar, vec![ButtonPressed(mouse::Button::Left)]);
            batch(&mut app, bar, vec![ButtonReleased(mouse::Button::Left)]);
            assert_eq!(point(&mut app, page), Hidden);
            batch(&mut app, page, vec![ButtonPressed(mouse::Button::Left), ButtonReleased(mouse::Button::Left)]);
            batch(&mut app, page, vec![mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels { x: 0., y: -60. },
            }]);
            assert_eq!(app.doc(), doc);
            assert_eq!(reading_cursor(&mut app), Hidden);
            app.deliver(vec![Message::Pdf(doc, P::Overflow(Some(pdf_window::Bar::Main)))]);
            app.settle(vec![]);
            assert_ne!(reading_cursor(&mut app), Hidden);
            app.shortcut(Action::Escape);
            assert_eq!(point(&mut app, page), Hidden);
            assert_ne!(point(&mut app, Point::new(100., 22.)), Hidden);
            if paired {
                assert_ne!(point(&mut app, Point::new(page.x, pane.y - 15.)), Hidden);
            }
        }
        batch(&mut app, divider, vec![ButtonPressed(mouse::Button::Left)]);
        let moved = divider + Vector::new(50., 0.);
        batch(&mut app, moved, vec![CursorMoved { position: moved }]);
        batch(&mut app, moved, vec![ButtonReleased(mouse::Button::Left)]);
        assert!(scroller_at(&mut app, 0.).0.width > left.width + 30.);
        assert_eq!(point(&mut app, left.center()), Hidden);
        if !paired {
            let close = Point::new(right.x + right.width - 30., right.y + 23.);
            assert_eq!(point(&mut app, close), Hidden);
            batch(&mut app, close, vec![ButtonPressed(mouse::Button::Left), ButtonReleased(mouse::Button::Left)]);
            assert!(app.pdf().split_view_active());
        }
    }
}

#[test]
fn ui_invariant_225_empty_split_has_no_laser() {
    load_ui_fonts();
    let mut app = fixture(1100.);
    app.shortcut(Action::ToggleSplitView);
    app.shortcut(Action::LaserPointer);
    let plus = label_bounds(&mut app, "+").unwrap().center();
    for (position, hidden) in [(iced::Point::new(240., 350.), true), (plus, false), (iced::Point::new(720., 250.), false)] {
        batch(&mut app, position, vec![CursorMoved { position }]);
        assert_eq!(reading_cursor(&mut app) == mouse::Interaction::Hidden, hidden);
        assert_eq!(laser_red(&mut app) > 100, hidden);
    }
}
