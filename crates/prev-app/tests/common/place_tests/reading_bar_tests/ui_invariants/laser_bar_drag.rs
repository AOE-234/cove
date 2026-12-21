//! Dragging a scroll bar with the Laser on must scroll with
//! the plain arrow and never draw a Laser dot or trail, across PDF, Markdown,
//! Photo and SVG, and in split/paired PDF views.

use super::*;
use mouse::Event::{ButtonPressed, ButtonReleased, CursorMoved};

pub(super) fn batch(app: &mut App, last: iced::Point, events: Vec<mouse::Event>) {
    app.pointer = mouse::Cursor::Available(last);
    let events: Vec<Event> = events.into_iter().map(Event::Mouse).collect();
    let messages = app.pass(&events);
    app.deliver(messages);
    app.settle(vec![]);
}

/// Laser red (#EA3323), not the coral Folder Bar handle (#EE6A4D).
fn laser_red(app: &mut App) -> usize {
    let (_, _, rgba) = render_app_rgba(app, cove_theme(false));
    rgba.as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[0] > 220 && p[1] < 100 && p[2] < 100)
        .count()
}

fn arrow(interaction: mouse::Interaction) -> bool {
    matches!(
        interaction,
        mouse::Interaction::Idle | mouse::Interaction::None
    )
}

pub(super) fn scroller_at(app: &mut App, x: f32) -> (Rectangle, Rectangle, Vector) {
    app.scrollers()
        .into_iter()
        .filter(|(b, c, _)| c.height > b.height || c.width > b.width)
        .min_by(|a, b| (a.0.x - x).abs().total_cmp(&(b.0.x - x).abs()))
        .expect("a scroller that scrolls")
}

pub(super) fn long_markdown() -> App {
    let mut app = App::open("Survey notes.md", |path| {
        std::fs::write(
            path,
            "A paragraph long enough to fill the line.\n\n".repeat(80),
        )
        .unwrap()
    });
    app.frame(TITLE_BAR, Size::new(1100., 700.), false);
    app
}

pub(super) fn large_picture(name: &str) -> App {
    let mut app = App::open(name, |p| {
        if p.extension().unwrap() == "svg" {
            std::fs::write(
                p,
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="3000" height="3000"><rect width="3000" height="3000" fill="#e8e0d0"/><circle cx="1500" cy="1500" r="1200" fill="#88aacc"/></svg>"##,
            )
            .unwrap();
        } else {
            ImageFixture::rgba(p, 3000, 3000, [200, 180, 160, 255]);
        }
    });
    app.frame(TITLE_BAR, Size::new(1100., 700.), false);
    app.shortcut(Action::ActualSize);
    app
}

pub(super) fn drag_from_bar(
    app: &mut App,
    name: &str,
    x: f32,
    page: iced::Point,
    press: iced::Point,
    step: Vector,
    steps: usize,
) -> f32 {
    app.shortcut(Action::LaserPointer);
    app.shortcut(Action::LaserPointer);
    batch(app, page, vec![CursorMoved { position: page }]);
    assert!(
        laser_red(app) > 100,
        "{name}: Laser dot shows on page first"
    );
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
    let mut check = |app: &mut App, at: iced::Point, label: &str, held: bool| {
        let pointer = reading_cursor(app);
        let red = laser_red(app);
        seen.push(format!(
            "{label} at {at:?}: pointer {pointer:?}, {red} red px"
        ));
        assert!(
            (arrow(pointer) || !held) && red == 0,
            "{name}: scroll-bar drag drew Laser or hid arrow:\n  {}",
            seen.join("\n  ")
        );
    };
    check(app, press, "pressed", true);
    let mut at = press;
    for n in 1..=steps {
        let a = at + step * 0.5;
        at += step;
        batch(
            app,
            at,
            vec![CursorMoved { position: a }, CursorMoved { position: at }],
        );
        check(app, at, &format!("drag step {n}"), true);
    }
    batch(app, at, vec![ButtonReleased(mouse::Button::Left)]);
    check(app, at, "released", false);
    let end = scroller_at(app, x).2;
    let moved = if step.y.abs() >= step.x.abs() {
        end.y - start.y
    } else {
        end.x - start.x
    };

    batch(app, page, vec![CursorMoved { position: page }]);
    assert_eq!(
        reading_cursor(app),
        mouse::Interaction::Hidden,
        "{name}: Laser back on page"
    );
    assert!(laser_red(app) > 100, "{name}: Laser dot back on page");
    let before = scroller_at(app, x).2;
    let to = iced::Point::new(page.x + 60., page.y + 40.);
    batch(app, page, vec![ButtonPressed(mouse::Button::Left)]);
    batch(app, to, vec![CursorMoved { position: to }]);
    assert!(
        laser_red(app) > 300,
        "{name}: Laser stroke draws after drag"
    );
    batch(app, to, vec![ButtonReleased(mouse::Button::Left)]);
    assert_eq!(
        scroller_at(app, x).2,
        before,
        "{name}: Laser stroke did not scroll"
    );
    moved
}

fn down_then_off(app: &mut App, name: &str, x: f32, page: iced::Point, press: iced::Point) -> f32 {
    drag_from_bar(app, name, x, page, press, Vector::new(-4., 30.), 8)
}

#[test]
fn ui_invariant_a_drag_from_the_pdf_or_markdown_scroll_bar_never_draws_with_the_laser() {
    ui::motion::set_reduced(false);
    load_ui_fonts();
    for (format, make) in [
        ("PDF", (|| fixture(1100.)) as fn() -> App),
        ("Markdown", long_markdown as fn() -> App),
    ] {
        for (press_in, holds) in [(18., false), (8., true)] {
            let mut app = make();
            app.shortcut(Action::LaserPointer);
            let (b, _, _) = scroller_at(&mut app, 0.);
            let name = format!("{format}, pressed {press_in} points in");
            let moved = down_then_off(
                &mut app,
                &name,
                b.x,
                iced::Point::new(b.center_x(), b.y + 200.),
                iced::Point::new(b.x + b.width - press_in, b.y + 20.),
            );
            if holds {
                assert!(moved > 200., "{name}: scrolled {moved} points");
            }
        }
    }
}

#[test]
fn ui_invariant_a_drag_from_the_photo_and_svg_scroll_bars_never_draws_with_the_laser() {
    ui::motion::set_reduced(false);
    load_ui_fonts();
    for name in ["Large photo.png", "Large diagram.svg"] {
        let mut app = large_picture(name);
        app.shortcut(Action::LaserPointer);
        let (b, c, offset) = scroller_at(&mut app, 0.);
        assert!(
            c.height > b.height && c.width > b.width,
            "{name} scrolls both ways"
        );
        let center = Vector::new((c.width - b.width) / 2., (c.height - b.height) / 2.);
        assert!(
            (offset.x - center.x).abs() < 2. && (offset.y - center.y).abs() < 2.,
            "{name}: {offset:?}"
        );
        let (right, bottom) = (b.x + b.width, b.y + b.height);
        let page = b.center();
        let moved = down_then_off(
            &mut app,
            &format!("{name}, right bar"),
            b.x,
            page,
            iced::Point::new(right - 5., b.center_y()),
        );
        assert!(moved > 100., "{name}: right bar scrolled {moved} points");
        let moved = drag_from_bar(
            &mut app,
            &format!("{name}, bottom bar"),
            b.x,
            page,
            iced::Point::new(b.center_x(), bottom - 5.),
            Vector::new(40., -4.),
            8,
        );
        assert!(moved > 100., "{name}: bottom bar moved {moved} points");
    }

    // PDF widened scroll thumb, no page press on Laser stroke, split panes & zoomed bottom bar.
    use prev::pdf::viewer::Zoom;
    use prev::ui::reading::reading_scroll::{Kind, rail, thumb_alpha};
    ui::motion::set_reduced(true);

    let mut pdf = fixture(1100.);
    pdf.shortcut(Action::LaserPointer);
    let (b, _, _) = pdf.scroller();
    let on_bar = iced::Point::new(b.x + b.width - 11., b.y + 22.);
    move_pointer(&mut pdf, on_bar);
    assert_ne!(reading_cursor(&mut pdf), mouse::Interaction::Hidden);
    let theme = cove_theme(false);
    let _ = render_app_rgba(&mut pdf, theme.clone());
    let (w, h, rgba) = render_app_rgba(&mut pdf, theme.clone());
    let wide = rgb(ui::blend(
        rail(&theme, Kind::Page, 1., false),
        ui::reading::accent(&theme),
        thumb_alpha(&theme, Kind::Page, 1., false),
    ));
    assert!(rgb_near(
        rgba_rgb(&rgba, w, h, b.x + b.width - 12.5, b.y + 22.),
        wide,
        3
    ));
    let page = iced::Point::new(b.center_x(), b.y + 200.);
    let msgs = {
        pdf.pointer = mouse::Cursor::Available(page);
        let mut all = pdf.mouse(ButtonPressed(mouse::Button::Left));
        let to = iced::Point::new(page.x + 80., page.y + 160.);
        pdf.pointer = mouse::Cursor::Available(to);
        all.extend(pdf.mouse(CursorMoved { position: to }));
        all.extend(pdf.mouse(ButtonReleased(mouse::Button::Left)));
        all
    };
    assert!(!msgs.iter().any(|m| matches!(
        m,
        Message::Pdf(
            _,
            P::Viewer(PdfMessage::Press { .. } | PdfMessage::Drag { .. })
        )
    )));

    // Split PDF left and right pane scroll bars.
    let mut split = fixture(1100.);
    show_again(&mut split);
    finish(&mut split);
    split.shortcut(Action::LaserPointer);
    let _ = reading_image(&mut split, false);
    let left = scroller_at(&mut split, 0.).0;
    let right_pane = scroller_at(&mut split, 560.).0;
    for (label, pane, edge) in [
        ("split left", left, left.x + left.width - 6.),
        ("split right", right_pane, right_pane.x + 6.),
    ] {
        let moved = down_then_off(
            &mut split,
            label,
            pane.x,
            iced::Point::new(pane.center_x(), pane.y + 200.),
            iced::Point::new(edge, pane.y + 20.),
        );
        assert!(moved > 40., "{label}: scrolled {moved}");
    }

    // Zoomed PDF bottom scroll bar.
    let mut zoomed = fixture(1100.);
    zoomed.tell_pdf(PdfMessage::Zoom(Zoom::To(2.5)));
    finish(&mut zoomed);
    zoomed.shortcut(Action::LaserPointer);
    let (zb, zc, _) = scroller_at(&mut zoomed, 0.);
    assert!(zc.width > zb.width);
    let moved = drag_from_bar(
        &mut zoomed,
        "zoomed PDF bottom bar",
        zb.x,
        iced::Point::new(zb.center_x(), zb.y + 200.),
        iced::Point::new(zb.x + 60., zb.y + zb.height - 5.),
        Vector::new(40., -4.),
        8,
    );
    assert!(moved.abs() > 40., "zoomed PDF bottom bar moved {moved}");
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
        pdf.set_laser_prefs(
            pdf.laser_color(),
            false,
            true,
            pdf.laser_duration(),
            pdf.laser_size(),
        );
        let left = scroller_at(&mut app, 0.).0;
        let right = scroller_at(&mut app, 560.).0;
        assert!(left.x + left.width < right.x);
        let divider = Point::new((left.x + left.width + right.x) / 2., left.center_y());
        let point = |a: &mut App, position| {
            batch(a, position, vec![CursorMoved { position }]);
            reading_cursor(a)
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
            batch(
                &mut app,
                bar,
                vec![
                    ButtonPressed(mouse::Button::Left),
                    ButtonReleased(mouse::Button::Left),
                ],
            );
            assert_eq!(point(&mut app, page), Hidden);
            batch(
                &mut app,
                page,
                vec![
                    ButtonPressed(mouse::Button::Left),
                    ButtonReleased(mouse::Button::Left),
                    mouse::Event::WheelScrolled {
                        delta: mouse::ScrollDelta::Pixels { x: 0., y: -60. },
                    },
                ],
            );
            assert_eq!(app.doc(), doc);
            assert_eq!(reading_cursor(&mut app), Hidden);
            app.send_pdf(P::Overflow(Some(pdf_window::Bar::Main)));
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
        batch(
            &mut app,
            moved,
            vec![
                CursorMoved { position: moved },
                ButtonReleased(mouse::Button::Left),
            ],
        );
        assert!(scroller_at(&mut app, 0.).0.width > left.width + 30.);
        assert_eq!(point(&mut app, left.center()), Hidden);
        if !paired {
            let close = Point::new(right.x + right.width - 30., right.y + 23.);
            assert_eq!(point(&mut app, close), Hidden);
            batch(
                &mut app,
                close,
                vec![
                    ButtonPressed(mouse::Button::Left),
                    ButtonReleased(mouse::Button::Left),
                ],
            );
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
    for (position, hidden) in [
        (iced::Point::new(240., 350.), true),
        (plus, false),
        (iced::Point::new(720., 250.), false),
    ] {
        batch(&mut app, position, vec![CursorMoved { position }]);
        assert_eq!(
            reading_cursor(&mut app) == mouse::Interaction::Hidden,
            hidden
        );
        assert_eq!(laser_red(&mut app) > 100, hidden);
    }
}

fn laser_orb(app: &mut App) -> Option<iced::Point> {
    let (w, _, rgba) = render_app_rgba(app, cove_theme(false));
    let (mut x, mut y, mut count) = (0u64, 0u64, 0u64);
    for (i, c) in rgba
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .skip(180 * w as usize)
    {
        if c[0].abs_diff(234) < 4 && c[1].abs_diff(51) < 4 && c[2].abs_diff(35) < 4 {
            x += i as u64 % u64::from(w);
            y += i as u64 / u64::from(w);
            count += 1;
        }
    }
    (count > 35).then(|| {
        iced::Point::new(
            x as f32 / (2. * count as f32),
            y as f32 / (2. * count as f32),
        )
    })
}

fn laser_point(app: &mut App, p: iced::Point) {
    app.pointer = mouse::Cursor::Available(p);
    app.settle(vec![Event::Mouse(CursorMoved { position: p })]);
}

fn laser_leave(app: &mut App) {
    app.pointer = mouse::Cursor::Unavailable;
    app.settle(vec![Event::Mouse(mouse::Event::CursorLeft)]);
}

fn laser_tick(app: &mut App, time: Instant) {
    let replies = app.pass(&[Event::Window(window::Event::RedrawRequested(time))]);
    app.deliver(replies);
}

#[test]
fn ui_invariant_a_laser_stroke_ends_even_if_the_release_goes_to_another_window() {
    for exited in [false, true] {
        let mut app = fixture(980.);
        app.shortcut(Action::LaserPointer);
        laser_point(&mut app, iced::Point::new(240., 340.));
        app.settle(vec![Event::Mouse(ButtonPressed(mouse::Button::Left))]);
        laser_point(&mut app, iced::Point::new(360., 340.));
        if exited {
            laser_leave(&mut app);
        } else {
            app.settle(vec![Event::Window(window::Event::Unfocused)]);
        }
        laser_point(&mut app, iced::Point::new(710., 340.));
        laser_tick(&mut app, Instant::now() + Duration::from_millis(270));
        let (w, _, rgba) = render_app_rgba(&mut app, cove_theme(false));
        let red = |first, last| {
            (652..708)
                .map(|y: usize| {
                    (first..last)
                        .filter(|&x: &usize| {
                            let i = 4 * (y * w as usize + x);
                            rgba[i] > rgba[i + 1].saturating_add(60)
                                && rgba[i] > rgba[i + 2].saturating_add(60)
                        })
                        .count()
                })
                .sum::<usize>()
        };
        assert!(red(500, 700) > 120, "missing first stroke");
        assert_eq!(red(820, 1230), 0, "unwanted line, exited={exited}");
        assert!(red(1380, 1460) > 35, "the pointer should still work");
    }
}

#[test]
fn ui_invariant_laser_bounces_only_after_exit_and_returns_without_a_click() {
    // Isolate reduced-motion mutations in a dedicated child process.
    const CHILD: &str = "COVE_FLIGHT_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let test = format!(
            "{}::ui_invariant_laser_bounces_only_after_exit_and_returns_without_a_click",
            module_path!().split_once("::").unwrap().1
        );
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &test])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let out = String::from_utf8_lossy(&result.stdout);
        assert!(
            result.status.success() && out.contains("1 passed"),
            "{out}\n{}",
            String::from_utf8_lossy(&result.stderr)
        );
        return;
    }
    for (format, mut app) in [
        ("PDF", fixture(980.)),
        ("Markdown", markdown_app(980.)),
        ("Photo", photo_app(980.)),
        ("SVG", svg_app(980.)),
    ] {
        app.prev.settings.animations = false;
        let _ = app.prev.update(Message::AnimationsEnabled(Some(true)));
        assert!(ui::motion::reduced(), "leave window motion off");
        app.shortcut(Action::LaserPointer);
        let position = iced::Point::new(524., 339.);
        laser_point(&mut app, position);
        assert!(
            laser_orb(&mut app).is_some_and(|p| p.distance(position) < 2.),
            "{format} initial dot"
        );
        laser_point(&mut app, iced::Point::new(503., 22.));
        assert!(laser_orb(&mut app).is_none(), "{format} toolbar");
        laser_point(&mut app, position);
        laser_leave(&mut app);
        let base = Instant::now();
        laser_tick(&mut app, base + Duration::from_millis(175));
        let airborne =
            laser_orb(&mut app).unwrap_or_else(|| panic!("{format} lost the ball on exit"));
        assert!(
            airborne.distance(position) > 25.,
            "{format} stationary {airborne:?}"
        );
        app.settle(vec![
            Event::Window(window::Event::Unfocused),
            Event::Mouse(mouse::Event::CursorEntered),
        ]);
        let back = iced::Point::new(211., 439.);
        laser_point(&mut app, back);
        assert!(
            laser_orb(&mut app)
                .expect("visible during return")
                .distance(back)
                > 10.,
            "{format} jumped"
        );
        laser_tick(&mut app, base + Duration::from_millis(700));
        assert!(
            laser_orb(&mut app).is_some_and(|p| p.distance(back) < 2.),
            "{format} did not reconnect"
        );
        // OS reduced-motion setting wins even when window animations are enabled.
        app.prev.settings.animations = true;
        let _ = app.prev.update(Message::AnimationsEnabled(Some(false)));
        assert!(ui::motion::reduced());
        laser_leave(&mut app);
        assert!(laser_orb(&mut app).is_none(), "{format} reduced motion");
        laser_point(&mut app, position);
        assert!(laser_orb(&mut app).is_some_and(|p| p.distance(position) < 2.));
    }
}

/// Option C slim pointer pen shining a short beam onto a dot.
#[test]
fn ui_invariant_laser_icon_is_option_c_as_chosen() {
    let measure = |mask: &[u8]| {
        let (w, h) = (usize::from(mask[0]), usize::from(mask[1]));
        let alpha = &mask[2..2 + w * h];
        let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
        for (i, &a) in alpha.iter().enumerate() {
            if a >= 64 {
                let (x, y) = (i % w, i / w);
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x + 1);
                y1 = y1.max(y + 1);
            }
        }
        let area: f32 = alpha.iter().map(|&a| f32::from(a) / 255.).sum();
        (w, h, x1 - x0, y1 - y0, x0, y0, area)
    };
    let (bar, tile) = ui::reading::laser_pin_masks();
    let (w, h, iw, ih, ix, iy, area) = measure(bar);
    assert_eq!(
        (w, h, iw, ih, ix, iy),
        (37, 70, 37, 37, 0, 18),
        "bar ink box"
    );
    assert!((area - 215.3).abs() < 3.0, "bar ink area {area:.1}");
    let bw = usize::from(bar[0]);
    let beam: f32 = bar[2 + 31 * bw..2 + 32 * bw]
        .iter()
        .map(|&a| f32::from(a) / 255.)
        .sum();
    assert!((beam - 3.63).abs() < 0.15, "beam line weight {beam:.2}");
    let (tw, th, tiw, tih, tix, tiy, tarea) = measure(tile);
    assert_eq!(
        (tw, th, tiw, tih, tix, tiy),
        (36, 36, 31, 31, 1, 4),
        "tile ink box"
    );
    assert!((tarea - 150.1).abs() < 3.0, "tile ink area {tarea:.1}");
}
