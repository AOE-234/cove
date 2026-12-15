//! Exercise the app's real scrolling widget and Finder event path. A
//! thumbnail can be only partly visible above or below the viewport.
use super::*;
use prev::dnd::DragEvent;

const SURFACE: usize = 23377;
fn sidebar() -> App {
    let mut app = pdf_fixture_with(1000., "Field notes.pdf", |p| {
        numbered_packet(p, &[(612, 792); 16])
    });
    let id = app.id;
    app.prev.windows.get_mut(&id).unwrap().surface = Some(SURFACE);
    if app.pdf().sidebar() != Some(pdf_window::Sidebar::Thumbnails) {
        app.shortcut(Action::Thumbnails);
    }
    app.settle(vec![]);
    finish(&mut app);
    // Finish the sidebar's entrance before measuring the full line. Each
    // animation step caps elapsed time, so one late frame is insufficient.
    let now = Instant::now();
    let frames = (1..=30)
        .map(|i| {
            Event::Window(window::Event::RedrawRequested(
                now + Duration::from_millis(i * 20),
            ))
        })
        .collect();
    app.settle(frames);
    let theme = app.prev.theme.clone();
    let _ = render_app_rgba(&mut app, theme);
    app
}

fn hover(app: &mut App, y: f64) {
    app.deliver(vec![Message::External(External::Drag(
        DragEvent::Entered {
            surface: SURFACE,
            x: 111.,
            y,
            accepted: true,
        },
    ))]);
    app.settle(vec![]);
    assert!(app.pdf().sidebar_drop_gap().is_some());
    assert!(!app.pdf().has_canvas_drop_overlay());
}

fn scroll_to_next_gap(app: &mut App) {
    let first = app.pdf().sidebar_drop_gap().unwrap();
    assert!(app.pdf().wants_thumb_drag_scroll());
    for _ in 0..400 {
        app.deliver(vec![Message::ThumbDragScrollTick]);
        app.settle(vec![]);
        let gap = app.pdf().sidebar_drop_gap().unwrap();
        if gap > first {
            return;
        }
    }
    panic!("holding at the bottom never advanced the rendered list");
}

pub(super) fn picture(out: &Path) {
    let mut app = sidebar();
    hover(&mut app, 695.);
    scroll_to_next_gap(&mut app);
    let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, true, true);
    render_with_theme(&mut app, theme, out, "38-pages-scrolling-dark.png");
}

#[test]
fn pages_sidebar_visible_line_follows_a_real_scroll_and_the_file_lands_there() {
    let mut app = sidebar();
    let original = printed_numbers(&app);
    let donor = app._dir.path().join("Extra page.pdf");
    numbered_packet(&donor, &[(300, 390)]);
    let before = std::fs::read(&donor).unwrap();
    let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);
    let accent = ui::reading::accent(&theme).into_rgba8();
    hover(&mut app, 695.);
    scroll_to_next_gap(&mut app);
    let gap = app.pdf().sidebar_drop_gap().unwrap();
    let (width, height, rgba) = render_app_rgba(&mut app, theme);
    // The paper-sized line must remain visible even as a partly visible
    // sheet brings its chosen gap below the clipped scrollable.
    let brightest = (180..height as usize)
        .map(|y| {
            (24..420)
                .filter(|&x| {
                    let i = 4 * (y * width as usize + x);
                    (0..3).all(|k| rgba[i + k].abs_diff(accent[k]) < 5)
                })
                .count()
        })
        .max()
        .unwrap_or(0);
    assert!(
        brightest >= 300,
        "only {brightest} pixels in the insertion line"
    );
    assert_eq!(app.pdf().sidebar_drop_gap(), Some(gap));
    app.deliver(vec![Message::External(External::Drag(
        DragEvent::Dropped {
            surface: SURFACE,
            x: 111.,
            y: 695.,
            mime: prev::dnd::URI_LIST_MIME.into(),
            data: prev::drag::uri_list(&donor),
            action: prev::drag::Action::Copy,
        },
    ))]);
    app.settle(vec![]);
    finish(&mut app);
    let mut order = original.clone();
    order.insert(gap, 1);
    assert_eq!(printed_numbers(&app), order);
    let sizes = &app.pdf().viewer().unwrap().info.page_sizes;
    assert_eq!(sizes[gap].width, 300.);
    assert_eq!(std::fs::read(&donor).unwrap(), before);
    assert!(!app.pdf().wants_thumb_drag_scroll());
    app.shortcut(Action::Undo);
    finish(&mut app);
    assert_eq!(printed_numbers(&app), original);
}

fn rail(app: &mut App) -> (Rectangle, Rectangle, Vector) {
    app.scrollers()
        .into_iter()
        .find(|(area, _, _)| area.contains(iced::Point::new(111., 400.)))
        .unwrap()
}

fn stationary_drop(internal: bool, up: bool) {
    let mut app = sidebar();
    let (area, content, _) = rail(&mut app);
    let row = (content.height - 3.) / 16.;
    let mut order: Vec<_> = (1..=16).collect();
    let donor = app._dir.path().join("Inserted.pdf");
    numbered_packet(&donor, &[(300, 390)]);
    if up {
        let start = 6. * row;
        app.pending.push(Box::new(ScrollEach::new(start, -start)));
        app.settle(vec![]);
        assert!((rail(&mut app).2.y - start).abs() < 1.);
    }
    let source = if up { 7 } else { 0 };
    let y = if up {
        area.y - 6.
    } else {
        area.y + area.height - 3.
    };
    let edge_start = Instant::now();
    let mut previous_tick = edge_start;
    if internal {
        let start = iced::Point::new(111., area.y + 110. + if up { row } else { 0. });
        move_pointer(&mut app, start);
        app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        assert!(app.pdf().wants_release());
        move_pointer(&mut app, iced::Point::new(111., area.y + 250.));
        let to = iced::Point::new(111., y);
        move_pointer(&mut app, to);
        app.deliver(vec![Message::PointerMoved(app.id, to)]);
        app.settle(vec![]);
    } else {
        hover(&mut app, f64::from(y));
    }
    // No further pointer events. Read the actual widget translation, not
    // the requested scroll target. The nearest gap must move with the list.
    let first = app.pdf().sidebar_drop_gap().unwrap();
    let mut previous = rail(&mut app).2.y;
    let mut changes = 0;
    for _ in 0..500 {
        assert!(app.pdf().wants_thumb_drag_scroll());
        let tick = Instant::now();
        app.deliver(vec![Message::ThumbDragScrollTick]);
        let observed = Instant::now();
        app.settle(vec![]);
        let offset = rail(&mut app).2.y;
        let step = if up {
            previous - offset
        } else {
            offset - previous
        };
        // The outer edge starts at 14 pt/16 ms, rises to 64 over 1.2 s
        // and accounts for at most 24 ms per callback. The original 22 pt
        // bound describes only a fresh hold. Bound the actual interval
        // between calls, including scheduler delays and one point of pixel
        // rounding. At ordinary frame rates this is stricter than 22 pt.
        let held = observed.duration_since(edge_start).as_secs_f32();
        let interval = observed.duration_since(previous_tick).as_secs_f32();
        let t = (held / 1.2).min(1.);
        let peak = 14. + 50. * t * t * (3. - 2. * t);
        let limit = peak * (interval.clamp(0.001, 0.024) / 0.016) + 1.;
        assert!(
            (0.0..=limit).contains(&step),
            "{step} pt exceeds {limit} after {held} s, interval {interval} s"
        );
        previous_tick = tick;
        changes += usize::from(step > 0.);
        previous = offset;
        if app.pdf().sidebar_drop_gap() != Some(first) && changes >= 3 {
            break;
        }
    }
    let gap = app.pdf().sidebar_drop_gap().unwrap();
    assert!(
        changes >= 3
            && if up {
                gap + 1 == first
            } else {
                gap == first + 1
            }
    );
    // The row centre at the crossing is independently determined by the
    // fixture's paper height, label spacing and the observed translation.
    let center = gap.min(first) as f32 * row + 7. + (row - 41.) / 2.;
    assert!((previous + (y - area.y).clamp(0., area.height) - center).abs() < 28.);
    if internal {
        app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        app.deliver(vec![Message::MouseReleased(app.id)]);
        let moved = order.remove(source);
        order.insert(gap - usize::from(source < gap), moved);
    } else {
        app.deliver(vec![Message::External(External::Drag(
            DragEvent::Dropped {
                surface: SURFACE,
                x: 111.,
                y: f64::from(y),
                mime: prev::dnd::URI_LIST_MIME.into(),
                data: prev::drag::uri_list(&donor),
                action: prev::drag::Action::Copy,
            },
        ))]);
        order.insert(gap, 1);
    }
    app.settle(vec![]);
    assert!(!app.pdf().wants_thumb_drag_scroll());
    assert_eq!(app.pdf().sidebar_drop_gap(), None);
    finish(&mut app);
    let reopened = app.saved_and_reopened();
    assert_eq!(printed_numbers(&reopened), order);
    if !internal {
        assert_eq!(
            reopened.pdf().viewer().unwrap().info.page_sizes[gap].width,
            300.
        );
    }
}

#[test]
fn ui_invariant_pages_sidebar_stationary_thumbnail_reorders_in_both_directions() {
    for up in [false, true] {
        stationary_drop(true, up);
    }
}

#[test]
fn ui_invariant_pages_sidebar_stationary_file_inserts_in_both_directions() {
    for up in [false, true] {
        stationary_drop(false, up);
    }
}
