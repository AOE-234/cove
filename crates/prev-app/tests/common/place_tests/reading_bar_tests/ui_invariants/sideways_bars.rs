//! "every scroll bar in Cove is the warm coral on a faint warm
//! rail, never darkens to grey, and can be dragged with Laser on" -- here
//! the sideways bars (a zoomed PDF, photo or SVG, a wide Markdown code
//! block) and the bars of each Split View pane, which the divider draws.

use super::laser_bar_drag::{drag_from_bar, large_picture, scroller_at};
use super::*;
use prev::pdf::viewer::Zoom;

/// The scrollers that scroll sideways, widest first.
fn sideways(app: &mut App) -> Vec<Rectangle> {
    let mut found: Vec<_> = app
        .scrollers()
        .into_iter()
        .filter(|(b, c, _)| c.width > b.width + 1.)
        .map(|(b, _, _)| b)
        .collect();
    found.sort_by(|a, b| b.width.total_cmp(&a.width));
    found
}

/// Along the bottom 12 points of `bar`, the row with the most pixels of
/// the warm thumb, as (pixels of thumb, pixels of rail, x of the thumb's
/// middle in points). The right 16 points are the up-and-down bar's.
fn bottom_bar(app: &mut App, bar: Rectangle, dark: bool) -> (usize, usize, f32) {
    let (thumb, rail) = scroll_rgb(dark);
    let (w, h, rgba) = render_app_rgba(app, cove_theme(dark));
    let x0 = (bar.x * 2.) as u32;
    let x1 = ((bar.x + bar.width - 16.) * 2.) as u32;
    let bottom = ((bar.y + bar.height) * 2.) as u32;
    (bottom.saturating_sub(24)..bottom.min(h))
        .map(|y| {
            let at = |x: u32| {
                let i = ((y * w + x) * 4) as usize;
                [rgba[i], rgba[i + 1], rgba[i + 2]]
            };
            let on: Vec<u32> = (x0..x1).filter(|&x| rgb_near(at(x), thumb, 4)).collect();
            let under = (x0..x1).filter(|&x| rgb_near(at(x), rail, 4)).count();
            let middle = on.iter().sum::<u32>() as f32 / on.len().max(1) as f32 / 2.;
            (on.len(), under, middle, y)
        })
        .max_by_key(|(on, ..)| *on)
        .map(|(on, under, middle, _)| (on, under, middle))
        .unwrap_or_default()
}

fn zoomed_pdf() -> App {
    let mut app = fixture(1100.);
    app.tell_pdf(PdfMessage::Zoom(Zoom::To(2.5)));
    finish(&mut app);
    app
}

#[test]
fn ui_invariant_377_sideways_bars_are_warm_and_stay_warm_when_pointed_at() {
    load_ui_fonts();
    for dark in [false, true] {
        for (name, mut app) in [
            ("PDF", zoomed_pdf()),
            ("Photo", large_picture("Large photo.png")),
            ("SVG", large_picture("Large diagram.svg")),
            ("Markdown code block", notes_app(900.)),
        ] {
            let bar = *sideways(&mut app)
                .first()
                .unwrap_or_else(|| panic!("{name}: nothing scrolls sideways"));
            app.pointer = mouse::Cursor::Unavailable;
            let (thumb, rail, middle) = bottom_bar(&mut app, bar, dark);
            assert!(
                thumb > 40 && rail > 40,
                "{name}, dark={dark}: {thumb} px of warm thumb, {rail} px of warm rail along {bar:?}"
            );
            // Pointing at it, and holding it, keeps the same colours.
            let on = iced::Point::new(middle, bar.y + bar.height - 5.);
            move_pointer(&mut app, on);
            let pointed = bottom_bar(&mut app, bar, dark).0;
            assert!(
                pointed + 4 >= thumb,
                "{name}, dark={dark}: pointing at the bar left {pointed} of {thumb} px warm"
            );
            app.pointer = mouse::Cursor::Available(on);
            app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
            let held = bottom_bar(&mut app, bar, dark).0;
            app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
            assert!(
                held + 4 >= thumb,
                "{name}, dark={dark}: holding the bar left {held} of {thumb} px warm"
            );
        }
    }
}

/// With the Laser on in Split View, either pane's scroll bar (drawn beside
/// the divider) drags and scrolls its page in every reader, with the arrow
/// and no Laser, as one pane's does.
#[test]
fn ui_invariant_377_split_view_bars_drag_with_the_laser_in_every_reader() {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    for (name, make) in [
        (
            "Markdown",
            super::laser_bar_drag::long_markdown as fn() -> App,
        ),
        ("Photo", || large_picture("Large photo.png")),
        ("SVG", || large_picture("Large diagram.svg")),
    ] {
        let mut app = make();
        show_again(&mut app);
        app.settle(vec![]);
        if name != "Markdown" {
            // The second pane opens fitted; zoom it in too.
            app.send_image(I::SplitCanvas(prev::image::canvas::CanvasEvent::ZoomBy {
                factor: 8.,
                anchor: (100., 100.),
            }));
            app.settle(vec![]);
        }
        app.shortcut(Action::LaserPointer);
        let left = scroller_at(&mut app, 0.).0;
        let right = scroller_at(&mut app, 600.).0;
        assert!(left.x + left.width < right.x, "{name}: {left:?} {right:?}");
        for (label, pane, edge) in [
            ("left", left, left.x + left.width - 6.),
            ("right", right, right.x + 6.),
        ] {
            let label = format!("{name} split {label}");
            let moved = drag_from_bar(
                &mut app,
                &label,
                pane.x,
                iced::Point::new(pane.center_x(), pane.y + 200.),
                iced::Point::new(edge, pane.y + 20.),
                Vector::new(-4., 30.),
                8,
            );
            assert!(moved.abs() > 40., "{label}: scrolled {moved}");
        }
    }
}

#[test]
fn bars_inside_a_markdown_page_drag_with_the_laser() {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let code = format!("```\nwide = {}\n```", "0123456789".repeat(30));
    let row = |cell: &str| format!("|{}", format!("{cell}|").repeat(20));
    let table = [row("Name"), row("---"), row("93")].join("\n");
    for (name, block) in [("code", code), ("table", table)] {
        for split in [false, true] {
            let write = |path: &Path| {
                let text = "Some words.\n\n".repeat(20);
                std::fs::write(path, format!("{text}{block}\n\n{text}{text}")).unwrap();
            };
            let mut app = App::open_with("Guide.md", write, held);
            app.frame(TITLE_BAR, Size::new(1100., 760.), false);
            if split {
                show_again(&mut app);
            }
            finish(&mut app);
            app.shortcut(Action::LaserPointer);
            let pages: Vec<_> = (app.scrollers().into_iter())
                .filter(|(at, content, _)| content.height > at.height + 400.)
                .map(|(at, ..)| at)
                .collect();
            assert_eq!(pages.len(), 1 + usize::from(split), "{name}");
            for page in pages {
                app.pointer = mouse::Cursor::Available(page.center());
                app.shortcut(Action::LaserPointer);
                app.settle(vec![Event::Mouse(mouse::Event::WheelScrolled {
                    delta: mouse::ScrollDelta::Pixels { x: 0., y: -300. },
                })]);
                app.shortcut(Action::LaserPointer);
                let scrollers = app.scrollers();
                let down = scrollers.iter().find(|(at, ..)| *at == page).unwrap().2.y;
                assert!(down > 200., "{name}: the page scrolled {down}");
                let bar = (sideways(&mut app).into_iter())
                    .find(|bar| page.contains(iced::Point::new(bar.center_x(), page.center_y())))
                    .unwrap();
                let bottom = bar.y + bar.height - down;
                let label = format!("{name} in {page:?}");
                let moved = drag_from_bar(
                    &mut app,
                    &label,
                    bar.x,
                    iced::Point::new(bar.center_x(), bottom + 60.),
                    iced::Point::new(bar.x + 40., bottom - 5.),
                    Vector::new(20., 0.),
                    8,
                );
                assert!(moved > 100., "{label}: scrolled {moved}");
            }
        }
    }
}
