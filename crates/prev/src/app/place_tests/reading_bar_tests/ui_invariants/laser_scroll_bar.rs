//! Wish #151, the reader: "i cant use the laser point and then scroll using the
//! scroll bar".
//!
//! The Laser draws on a see-through layer stacked over the page. That layer
//! took every press and move over its whole area, the scroll bar's strip at
//! the right edge included, so the bar never felt the press and could not be
//! dragged; the pointer stayed hidden over it too. These checks drive the
//! real window with the Laser chosen: pointing at the bar shows the pointer
//! and widens the bar, dragging it scrolls the PDF, and on the page itself
//! the Laser still hides the pointer and a drag there scrolls nothing.

use super::*;
use mouse::Event::{ButtonPressed, ButtonReleased, CursorMoved};
use prev::pdf::window::reading_scroll::{Kind, rail, thumb_alpha};

fn at(app: &mut App, point: iced::Point, event: mouse::Event) -> Vec<Message> {
    app.pointer = mouse::Cursor::Available(point);
    app.mouse(event)
}

fn drag(app: &mut App, from: iced::Point, to: iced::Point) -> Vec<Message> {
    let mut all = at(app, from, CursorMoved { position: from });
    all.extend(at(app, from, ButtonPressed(mouse::Button::Left)));
    for step in 1..=6 {
        let t = step as f32 / 6.;
        let p = iced::Point::new(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
        all.extend(at(app, p, CursorMoved { position: p }));
    }
    all.extend(at(app, to, ButtonReleased(mouse::Button::Left)));
    all
}

#[test]
fn ui_invariant_wish_151_the_laser_leaves_the_scroll_bar_to_the_pointer() {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let mut app = fixture(1100.);
    app.shortcut(Action::LaserPointer);
    assert!(app.pdf().laser_active(), "the Laser is chosen");
    let (bounds, _, start) = app.scroller();
    assert_eq!(start.y, 0., "the PDF starts at its top");
    let right = bounds.x + bounds.width;
    let top = bounds.y + 6.;
    let page = iced::Point::new(bounds.center_x(), bounds.y + 200.);

    // On the page the Laser works as before: no pointer, and a drag draws
    // with the Laser instead of scrolling or selecting.
    app.pointer = mouse::Cursor::Available(page);
    assert_eq!(reading_cursor(&mut app), mouse::Interaction::Hidden, "Laser on the page");
    let messages = drag(&mut app, page, iced::Point::new(page.x + 80., page.y + 160.));
    assert_eq!(app.offset().y, 0., "a Laser stroke on the page scrolled it");
    assert!(
        !messages.iter().any(|m| matches!(
            m,
            Message::Pdf(_, P::Viewer(PdfMessage::Press { .. } | PdfMessage::Drag { .. }))
        )),
        "a Laser stroke reached the page: {messages:?}"
    );

    // Pointing at the bar: the pointer shows and the bar grows to 9 points.
    // 11 points in: on the widened bar, off the slim native one.
    let on_bar = iced::Point::new(right - 11., top + 16.);
    at(&mut app, on_bar, CursorMoved { position: on_bar });
    assert_ne!(
        reading_cursor(&mut app),
        mouse::Interaction::Hidden,
        "the pointer is hidden over the scroll bar"
    );
    let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);
    let _ = render_app_rgba(&mut app, theme.clone());
    let (w, _, rgba) = render_app_rgba(&mut app, theme.clone());
    // 12.5 points in from the edge: inside the 9-point bar, outside the 3.5.
    let (px, py) = (((right - 12.5) * 2.) as u32, ((top + 16.) * 2.) as u32);
    let i = ((py * w + px) * 4) as usize;
    let seen = [rgba[i], rgba[i + 1], rgba[i + 2]];
    let accent = ui::reading::accent(&theme);
    let wide = ui::blend(
        rail(&theme, Kind::Page, 1., false),
        accent,
        thumb_alpha(&theme, Kind::Page, 1., false),
    )
    .into_rgba8();
    assert!(
        (0..3).all(|c| seen[c].abs_diff(wide[c]) <= 3),
        "the bar did not grow under the Laser: {seen:?}, not the wide thumb {wide:?}"
    );

    // Dragging the bar scrolls the PDF, even once the pointer leaves the
    // bar's strip on the way down.
    let messages = drag(&mut app, on_bar, iced::Point::new(right - 60., top + 320.));
    let scrolled = app.offset().y;
    assert!(
        scrolled > 1000.,
        "dragging the bar with the Laser chosen scrolled {scrolled} points: {messages:?}"
    );
    assert!(app.pdf().laser_active(), "dragging the bar kept the Laser chosen");

    // Back on the page, the Laser has it again.
    let back = iced::Point::new(page.x, page.y + 40.);
    at(&mut app, back, CursorMoved { position: back });
    assert_eq!(reading_cursor(&mut app), mouse::Interaction::Hidden, "Laser back on the page");
    let messages = drag(&mut app, back, iced::Point::new(back.x - 60., back.y + 120.));
    assert_eq!(app.offset().y, scrolled, "a Laser stroke after the drag scrolled the page");
    assert!(
        !messages.iter().any(|m| matches!(
            m,
            Message::Pdf(_, P::Viewer(PdfMessage::Press { .. } | PdfMessage::Drag { .. }))
        )),
        "a Laser stroke after the drag reached the page: {messages:?}"
    );
}

/// The scroller whose bounds start at `x`, nearest first: one pane of a
/// split, or the only page.
fn scroller_at(app: &mut App, x: f32) -> (Rectangle, Rectangle, Vector) {
    app.scrollers()
        .into_iter()
        .filter(|(b, c, _)| c.height > b.height || c.width > b.width)
        .min_by(|a, b| (a.0.x - x).abs().total_cmp(&(b.0.x - x).abs()))
        .expect("a scroller that scrolls")
}

/// With the Laser on, over the scroller starting at `x`: the pointer shows
/// on its bar (`on_bar`, a point on it), a drag of that bar moves
/// it by more than `at_least` points, and a Laser stroke on the page beside
/// it (`page`) moves nothing and, where `hides` says the Laser hides the
/// pointer there, hides it. Returns how far the drag moved it.
fn laser_leaves_bar(
    app: &mut App,
    name: &str,
    x: f32,
    [on_bar, to]: [iced::Point; 2],
    page: iced::Point,
    vertical: bool,
    hides: bool,
) -> f32 {
    let moved = |app: &mut App, start: Vector| {
        let now = scroller_at(app, x).2;
        if vertical { now.y - start.y } else { now.x - start.x }
    };
    app.pointer = mouse::Cursor::Available(page);
    let _ = at(app, page, CursorMoved { position: page });
    if hides {
        assert_eq!(reading_cursor(app), mouse::Interaction::Hidden, "{name}: Laser on the page");
    }
    let start = scroller_at(app, x).2;
    drag(app, page, iced::Point::new(page.x + 60., page.y + 90.));
    assert_eq!(moved(app, start), 0., "{name}: a Laser stroke on the page scrolled it");

    at(app, on_bar, CursorMoved { position: on_bar });
    assert_ne!(
        reading_cursor(app),
        mouse::Interaction::Hidden,
        "{name}: the pointer is hidden over the scroll bar"
    );
    let start = scroller_at(app, x).2;
    let messages = drag(app, on_bar, to);
    let by = moved(app, start);
    // Either way: a zoomed page starts centred, so a press on the bottom
    // bar left of its thumb moves the view left.
    assert!(by.abs() > 40., "{name}: dragging the bar with the Laser chosen moved it {by} points: {messages:?}");

    let start = scroller_at(app, x).2;
    at(app, page, CursorMoved { position: page });
    if hides {
        assert_eq!(reading_cursor(app), mouse::Interaction::Hidden, "{name}: Laser back on the page");
    }
    drag(app, page, iced::Point::new(page.x - 50., page.y + 80.));
    assert_eq!(moved(app, start), 0., "{name}: a Laser stroke after the drag scrolled it");
    by
}

#[test]
fn ui_invariant_wish_151_the_laser_leaves_the_markdown_scroll_bar_to_the_pointer() {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let mut app = App::open("Survey notes.md", |path| {
        std::fs::write(path, "A paragraph long enough to fill the line.\n\n".repeat(80)).unwrap()
    });
    app.frame(TITLE_BAR, Size::new(1100., 700.), false);
    app.shortcut(Action::LaserPointer);
    let (bounds, _, start) = scroller_at(&mut app, 0.);
    assert_eq!(start.y, 0.);
    let right = bounds.x + bounds.width;
    let on_bar = iced::Point::new(right - 6., bounds.y + 20.);
    let page = iced::Point::new(bounds.center_x(), bounds.y + 200.);
    laser_leaves_bar(
        &mut app,
        "Markdown",
        bounds.x,
        [on_bar, iced::Point::new(right - 60., bounds.y + 320.)],
        page,
        true,
        true,
    );
}

#[test]
fn ui_invariant_wish_151_the_laser_leaves_both_split_pdf_scroll_bars_to_the_pointer() {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let mut app = fixture(1100.);
    show_again(&mut app);
    finish(&mut app);
    app.shortcut(Action::LaserPointer);
    assert!(app.pdf().laser_active(), "the Laser is chosen");
    let _ = reading_image(&mut app, false);
    let panes: Vec<_> = app
        .scrollers()
        .into_iter()
        .filter(|(b, c, _)| c.height > b.height && b.width > 200.)
        .map(|(b, _, _)| b)
        .collect();
    assert!(panes.len() >= 2, "two side-by-side panes: {panes:?}");
    let left = panes.iter().copied().min_by(|a, b| a.x.total_cmp(&b.x)).unwrap();
    let right_pane = panes.iter().copied().max_by(|a, b| a.x.total_cmp(&b.x)).unwrap();
    assert!(left.x + left.width <= right_pane.x, "side by side: {left:?} {right_pane:?}");
    // The left pane's bar runs down the middle of the window, where the
    // Laser used to keep the pointer for itself.
    for (name, pane, hides) in [
        ("split, left pane", left, true),
        ("split, right pane", right_pane, true),
    ] {
        let edge = if pane == left {
            pane.x + pane.width
        } else {
            pane.x + 12.
        };
        laser_leaves_bar(
            &mut app,
            name,
            pane.x,
            [
                iced::Point::new(edge - 6., pane.y + 20.),
                iced::Point::new(edge - 6., pane.y + 320.),
            ],
            iced::Point::new(pane.center_x(), pane.y + 200.),
            true,
            hides,
        );
    }
}

#[test]
fn ui_invariant_wish_151_the_laser_leaves_photo_and_svg_scroll_bars_to_the_pointer() {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    for name in ["Large diagram.svg", "Large photo.png"] {
        let mut app = App::open(name, |p| {
            if p.extension().unwrap() == "svg" {
                std::fs::write(p, r##"<svg xmlns="http://www.w3.org/2000/svg" width="3000" height="3000"><rect width="3000" height="3000" fill="#e8e0d0"/><circle cx="1500" cy="1500" r="1200"/></svg>"##).unwrap();
            } else {
                ::image::RgbaImage::from_pixel(3000, 3000, ::image::Rgba([200, 180, 160, 255]))
                    .save(p)
                    .unwrap();
            }
        });
        app.frame(TITLE_BAR, Size::new(1100., 700.), false);
        app.shortcut(Action::ActualSize);
        app.shortcut(Action::LaserPointer);
        let (bounds, content, _) = scroller_at(&mut app, 0.);
        assert!(
            content.height > bounds.height && content.width > bounds.width,
            "{name} at actual size scrolls both ways: {bounds:?} {content:?}"
        );
        let (right, bottom) = (bounds.x + bounds.width, bounds.y + bounds.height);
        let page = iced::Point::new(bounds.center_x(), bounds.center_y());
        laser_leaves_bar(
            &mut app,
            &format!("{name}, right bar"),
            bounds.x,
            [
                iced::Point::new(right - 5., bounds.y + 60.),
                iced::Point::new(right - 5., bounds.y + 300.),
            ],
            page,
            true,
            true,
        );
        laser_leaves_bar(
            &mut app,
            &format!("{name}, bottom bar"),
            bounds.x,
            [
                iced::Point::new(bounds.x + 60., bottom - 5.),
                iced::Point::new(bounds.x + 400., bottom - 5.),
            ],
            page,
            false,
            true,
        );
    }
}

#[test]
fn ui_invariant_wish_151_the_laser_leaves_a_zoomed_pdf_bottom_scroll_bar_to_the_pointer() {
    use prev::pdf::viewer::Zoom;
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let mut app = fixture(1100.);
    app.tell_pdf(PdfMessage::Zoom(Zoom::To(2.5)));
    finish(&mut app);
    app.shortcut(Action::LaserPointer);
    let (bounds, content, _) = scroller_at(&mut app, 0.);
    assert!(content.width > bounds.width, "zoomed wider than the window: {bounds:?} {content:?}");
    let bottom = bounds.y + bounds.height;
    laser_leaves_bar(
        &mut app,
        "zoomed PDF, bottom bar",
        bounds.x,
        [
            iced::Point::new(bounds.x + 60., bottom - 5.),
            iced::Point::new(bounds.x + 400., bottom - 5.),
        ],
        iced::Point::new(bounds.center_x(), bounds.y + 200.),
        false,
        true,
    );
}
