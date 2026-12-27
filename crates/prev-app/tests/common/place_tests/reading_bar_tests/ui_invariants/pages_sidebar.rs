//! Exercise the app's real scrolling widget and Finder event path. A
//! thumbnail can be only partly visible above or below the viewport.
use super::*;
use prev::dnd::DragEvent;

const SURFACE: usize = 23377;

fn sidebar() -> App {
    sidebar_of(|p| numbered_packet(p, &[(612, 792); 16]))
}

fn sidebar_of(write: impl FnOnce(&Path)) -> App {
    let mut app = pdf_fixture_with(1000., "Field notes.pdf", write);
    let id = app.id;
    app.prev.windows.get_mut(&id).unwrap().surface = Some(SURFACE);
    if app.pdf().sidebar() != Some(pdf_window::Sidebar::Thumbnails) {
        app.shortcut(Action::Thumbnails);
    }
    app.settle(vec![]);
    finish(&mut app);
    // Finish the sidebar's entrance before measuring the full line.
    let now = Instant::now();
    app.settle(
        (1..=30)
            .map(|i| {
                Event::Window(window::Event::RedrawRequested(
                    now + Duration::from_millis(i * 20),
                ))
            })
            .collect(),
    );
    let theme = app.prev.theme.clone();
    draw_only(&mut app, &theme);
    app
}

fn hover(app: &mut App, y: f64) {
    app.send(Message::External(External::Drag(DragEvent::Entered {
        surface: SURFACE,
        x: 111.,
        y,
        accepted: true,
    })));
    assert!(app.pdf().sidebar_drop_gap().is_some());
    assert!(!app.pdf().has_canvas_drop_overlay());
}

fn dropped_event(y: f64, donor: &Path) -> Message {
    Message::External(External::Drag(DragEvent::Dropped {
        surface: SURFACE,
        x: 111.,
        y,
        mime: prev::dnd::URI_LIST_MIME.into(),
        data: prev::drag::uri_list(donor),
        action: prev::drag::Action::Copy,
    }))
}

fn scroll_to_next_gap(app: &mut App) {
    let first = app.pdf().sidebar_drop_gap().unwrap();
    assert!(app.pdf().wants_thumb_drag_scroll());
    for _ in 0..400 {
        app.deliver(vec![Message::ThumbDragScrollTick]);
        app.settle(vec![]);
        if app.pdf().sidebar_drop_gap().unwrap() > first {
            return;
        }
    }
    panic!("holding at the bottom never advanced the rendered list");
}

fn rail(app: &mut App) -> (Rectangle, Rectangle, Vector) {
    app.scrollers()
        .into_iter()
        .find(|(area, _, _)| area.contains(iced::Point::new(111., 400.)))
        .unwrap()
}

#[test]
fn pages_sidebar_visible_line_follows_a_real_scroll_and_the_file_lands_there() {
    let mut app = sidebar();
    let original = printed_numbers(&app);
    let donor = app._dir.path().join("Extra page.pdf");
    numbered_packet(&donor, &[(300, 390)]);
    let before = std::fs::read(&donor).unwrap();
    let theme = cove_theme(false);
    let accent = ui::reading::accent(&theme).into_rgba8();
    hover(&mut app, 695.);
    scroll_to_next_gap(&mut app);
    let gap = app.pdf().sidebar_drop_gap().unwrap();
    let (width, height, rgba) = render_app_rgba(&mut app, theme);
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
    app.send(dropped_event(695., &donor));
    finish(&mut app);
    let mut order = original.clone();
    order.insert(gap, 1);
    assert_eq!(printed_numbers(&app), order);
    assert_eq!(app.viewer().info.page_sizes[gap].width, 300.);
    assert_eq!(std::fs::read(&donor).unwrap(), before);
    assert!(!app.pdf().wants_thumb_drag_scroll());
    app.shortcut(Action::Undo);
    finish(&mut app);
    assert_eq!(printed_numbers(&app), original);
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
        move_pointer(
            &mut app,
            iced::Point::new(111., area.y + 110. + if up { row } else { 0. }),
        );
        app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        assert!(app.pdf().wants_release());
        move_pointer(&mut app, iced::Point::new(111., area.y + 250.));
        let to = iced::Point::new(111., y);
        move_pointer(&mut app, to);
        app.send(Message::PointerMoved(app.id, to));
    } else {
        hover(&mut app, f64::from(y));
    }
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
    let center = gap.min(first) as f32 * row + 7. + (row - 41.) / 2.;
    assert!((previous + (y - area.y).clamp(0., area.height) - center).abs() < 28.);
    if internal {
        app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        app.deliver(vec![Message::MouseReleased(app.id)]);
        let moved = order.remove(source);
        order.insert(gap - usize::from(source < gap), moved);
    } else {
        app.deliver(vec![dropped_event(f64::from(y), &donor)]);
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
fn ui_invariant_pages_sidebar_stationary_drag_reorders_and_inserts() {
    for internal in [true, false] {
        for up in [false, true] {
            stationary_drop(internal, up);
        }
    }
}

#[test]
fn ui_invariant_the_selected_thumbnail_ring_keeps_one_even_gap_all_round() {
    use ui::resize::Drag;
    const SIDEBAR: f32 = 232.;

    let gaps = |line: &[[u8; 3]], accent: [u8; 3]| -> Result<(usize, usize), String> {
        let near = |a: [u8; 3], b: [u8; 3], by: u8| (0..3).all(|k| a[k].abs_diff(b[k]) <= by);
        let ring = |p: [u8; 3]| near(p, accent, 24);
        let mut i = line.iter().position(|&p| ring(p)).ok_or("no ring")?;
        let run = |i: &mut usize, keep: &dyn Fn([u8; 3]) -> bool| {
            let from = *i;
            while *i < line.len() && keep(line[*i]) {
                *i += 1;
            }
            *i - from
        };
        run(&mut i, &ring);
        let inside = *line.get(i).ok_or("line ends in ring")?;
        let gap = |p: [u8; 3]| near(p, inside, 4);
        let before = run(&mut i, &gap);
        let picture = run(&mut i, &|p| !gap(p) && !ring(p));
        let after = run(&mut i, &gap);
        let closed = line[i.min(line.len())..(i + 2).min(line.len())]
            .iter()
            .any(|&p| ring(p));
        if picture == 0 || !closed {
            return Err(format!(
                "no picture framed (gap {before}, picture {picture}, gap {after})"
            ));
        }
        Ok((before, after))
    };

    ui::motion::set_reduced(true);
    load_ui_fonts();
    for (name, page) in [("tall", (612, 792)), ("wide", (792, 612))] {
        let mut app = pdf_fixture_with(1000., "Ring.pdf", |p| {
            numbered_packet(p, &[page, (612, 792), (612, 792)])
        });
        if app.pdf().sidebar() != Some(pdf_window::Sidebar::Thumbnails) {
            app.shortcut(Action::Thumbnails);
        }
        app.settle(vec![]);
        finish(&mut app);
        let now = Instant::now();
        app.settle(
            (1..=30)
                .map(|i| {
                    Event::Window(window::Event::RedrawRequested(
                        now + Duration::from_millis(i * 20),
                    ))
                })
                .collect(),
        );
        finish(&mut app);

        for (widened, dark) in [(0., false), (0., true), (51., false)] {
            if widened > 0. {
                let doc = app.doc();
                for drag in [Drag::Started, Drag::Moved(widened), Drag::Ended] {
                    app.deliver(vec![Message::Pdf(
                        doc,
                        pdf_window::Message::SidebarResized(drag),
                    )]);
                }
                finish(&mut app);
            }
            let width = SIDEBAR + widened;
            let theme = cove_theme(dark);
            let [r, g, b, _] = ui::Scheme::of(&theme).primary.into_rgba8();
            let accent = [r, g, b];
            let (rw, rh, rgba) = render_app_rgba(&mut app, theme);
            let pixel = |x: usize, y: usize| {
                let i = 4 * (y * rw as usize + x);
                [rgba[i], rgba[i + 1], rgba[i + 2]]
            };
            let side = (2. * width) as usize;
            let top = 2 * 112;
            let down: Vec<_> = (top..rh as usize).map(|y| pixel(side / 2, y)).collect();
            let (above, below) = gaps(&down, accent)
                .unwrap_or_else(|e| panic!("{name}, {width} pt, dark {dark}: vertical: {e}"));
            let ring_top = top
                + down
                    .iter()
                    .position(|&p| (0..3).all(|k| p[k].abs_diff(accent[k]) <= 24))
                    .unwrap();
            let across: Vec<_> = (0..side).map(|x| pixel(x, ring_top + 60)).collect();
            let (left, right) = gaps(&across, accent)
                .unwrap_or_else(|e| panic!("{name}, {width} pt, dark {dark}: horizontal: {e}"));
            let report =
                format!("{name}, {width} pt, dark {dark}: [{above}, {below}, {left}, {right}] px");
            assert!(
                (above + below).abs_diff(8) <= 2 && (left + right).abs_diff(8) <= 2,
                "uneven: {report}"
            );
            assert!(
                above.abs_diff(below) <= 1 && left.abs_diff(right) <= 1,
                "shifted: {report}"
            );
            for gap in [above, below, left, right] {
                assert!(gap.abs_diff(4) <= 2, "{report}");
            }
        }
    }
}

#[test]
fn the_drop_cue_names_the_first_and_last_pages_as_their_thumbnails_do() {
    let mut app = sidebar_of(|path| {
        let mut objects = vec![
            b"<< /Type /Catalog /Pages 2 0 R /PageLabels << /Nums [0 << /S /r >>] >> >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>".to_vec(),
        ];
        objects.extend(
            [b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 200] >>"; 3]
                .map(|page| page.to_vec()),
        );
        std::fs::write(path, prev_test_kit::PdfBuilder::V1_7.assemble(&objects)).unwrap();
    });
    let area = rail(&mut app).0;
    for (y, gap, cue) in [
        (area.y + 4., 0, "Before page i"),
        (area.y + area.height - 4., 3, "After page iii"),
    ] {
        hover(&mut app, f64::from(y));
        app.settle(vec![]);
        assert_eq!(app.pdf().sidebar_drop_gap(), Some(gap));
        assert!(label_bounds(&mut app, cue).is_some(), "{cue}");
    }
}
