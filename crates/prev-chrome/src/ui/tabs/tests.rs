use super::*;
use iced::advanced::renderer::Headless as _;
use iced_runtime::user_interface::{Cache, UserInterface};
use std::time::Duration;

const WINDOW: Size = Size::new(800.0, 600.0);
const ON_FIRST: Point = Point::new(100.0, 16.0);
const ON_SECOND: Point = Point::new(487.0, 16.0);

fn pills() -> Vec<Pill> {
    ["First form.pdf", "Second form.pdf"]
        .into_iter()
        .enumerate()
        .map(|(index, name)| Pill {
            doc: DocId(index as u64 + 1),
            name: name.into(),
            folder: None,
            closing: false,
            badge: Badge::None,
            page: None,
        })
        .collect()
}

enum Step {
    Press(Point),
    Move(Point),
    Leave,
    Escape,
    Release,
    Redraw(u64),
}

fn gesture(strip: &Strip, detach: bool, steps: &[Step]) -> (Vec<StripMessage>, Vec<bool>) {
    gesture_over(strip, pills(), 1, detach, steps)
}

fn gesture_over(
    strip: &Strip,
    pills: Vec<Pill>,
    active: usize,
    detach: bool,
    steps: &[Step],
) -> (Vec<StripMessage>, Vec<bool>) {
    let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
        ui::font::TEXT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .unwrap();
    let (mut cache, mut cursor) = (Cache::default(), mouse::Cursor::Unavailable);
    let (mut messages, mut ghosts) = (Vec::new(), Vec::new());
    let began = Instant::now();
    let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);
    for step in steps {
        let event = match *step {
            Step::Press(at) => {
                cursor = mouse::Cursor::Available(at);
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            }
            Step::Move(at) => {
                cursor = mouse::Cursor::Available(at);
                Event::Mouse(mouse::Event::CursorMoved { position: at })
            }
            Step::Leave => {
                cursor = mouse::Cursor::Unavailable;
                Event::Mouse(mouse::Event::CursorLeft)
            }
            Step::Escape => Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(keyboard::key::Named::Escape),
                modified_key: keyboard::Key::Named(keyboard::key::Named::Escape),
                physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Escape),
                location: keyboard::Location::Standard,
                modifiers: keyboard::Modifiers::empty(),
                text: None,
                repeat: false,
            }),
            Step::Release => Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            Step::Redraw(ms) => Event::Window(iced::window::Event::RedrawRequested(
                began + Duration::from_millis(ms),
            )),
        };
        let row = iced::widget::column![
            view(
                strip,
                pills.clone(),
                active,
                Vec::new(),
                detach.then_some(WINDOW),
                true
            ),
            space().height(Fill)
        ];
        let mut ui = UserInterface::build(row, WINDOW, cache, &mut renderer);
        let was_pulled = strip.dragging().is_some_and(|d| d.pulled);
        let (state, _) = ui.update(
            &[event],
            cursor,
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        let is_pulled = strip.dragging().is_some_and(|d| d.pulled);
        if is_pulled != was_pulled {
            assert!(state.has_layout_changed(), "the floating tab changed");
        }
        ui.draw(
            &mut renderer,
            &theme,
            &renderer::Style {
                text_color: Color::BLACK,
            },
            cursor,
        );
        ghosts.push(is_pulled);
        cache = ui.into_cache();
    }
    (messages, ghosts)
}

fn dragged_out(messages: &[StripMessage]) -> Option<(DocId, Point, Point)> {
    messages.iter().find_map(|m| match *m {
        StripMessage::DragOut { doc, from, to } => Some((doc, from, to)),
        _ => None,
    })
}

fn reordered(messages: &[StripMessage]) -> Vec<(DocId, usize)> {
    messages
        .iter()
        .filter_map(|m| match *m {
            StripMessage::Reorder { doc, to } => Some((doc, to)),
            _ => None,
        })
        .collect()
}

fn selected(messages: &[StripMessage]) -> Vec<DocId> {
    messages
        .iter()
        .filter_map(|m| match *m {
            StripMessage::Select(doc) => Some(doc),
            _ => None,
        })
        .collect()
}

#[test]
fn tab_strip_geometry_drop_index_ease_and_tooltip_contrast() {
    // 1. 12 tabs at 420 pt pin plus button and fade only clipped edges.
    let mut strip = Strip::default();
    strip.show_active();
    let (start, mid, end) = (
        Geometry::new(420., 12, 0, &strip),
        Geometry::new(420., 12, 6, &strip),
        Geometry::new(420., 12, 11, &strip),
    );
    assert_eq!(
        (mid.pill, mid.area, mid.plus(Point::ORIGIN).x),
        (112., 376., 388.)
    );
    assert_eq!(mid.plus(Point::ORIGIN), start.plus(Point::ORIGIN));
    assert!(
        !start.faded_left()
            && start.faded_right()
            && mid.faded_left()
            && mid.faded_right()
            && end.faded_left()
            && !end.faded_right()
    );
    let sel = mid.pill(6, Point::ORIGIN);
    assert!(sel.x >= 16. && sel.x + sel.width <= 376.);
    let fit = Geometry::new(420., 2, 0, &strip);
    assert!(fit.pill == 187. && !fit.faded_left() && !fit.faded_right());

    // 2. Drop index snaps to nearest gap inside row bounds only.
    let strip = Strip::default();
    assert_eq!(strip.drop_index(Point::new(100., 70.), 2, 0), None);
    strip.bounds.set(Some(Rectangle::new(
        Point::new(0., 54.),
        Size::new(800., HEIGHT),
    )));
    for (x, idx) in [
        (10., 0),
        (190., 0),
        (200., 1),
        (500., 1),
        (580., 2),
        (790., 2),
    ] {
        assert_eq!(
            strip.drop_index(Point::new(x, 70.), 2, 0),
            Some(idx),
            "x={x}"
        );
    }
    assert_eq!(strip.drop_index(Point::new(500., 20.), 2, 0), None);
    assert_eq!(strip.drop_index(Point::new(500., 200.), 2, 0), None);

    // 3. Slide easing finishes around 150 ms, snaps under Reduce Motion, never overshoots.
    let after = |ms: f32| ease(379., 0., ms / 1000., false);
    assert!(after(0.) == 379. && after(16.) < 379. && after(16.) > 200.);
    assert!(after(150.) < 379. * 0.06 && after(150.) >= 0. && after(400.) == 0.);
    assert_eq!(ease(379., 0., 0., true), 0.);
    let right = ease(-120., 379., 0.016, false);
    assert!(right > -120. && right < 379.);

    // 4. Tooltip hint stays quieter than tab name while keeping >= 4.5:1 AA contrast.
    for dark in [false, true] {
        let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true);
        let (card, ink) = ui::style::tooltip_colors(&ui::Scheme::of(&theme));
        let hint = bar::tip_hint(&theme);
        let shown = Color {
            r: hint.r * hint.a + card.r * (1. - hint.a),
            g: hint.g * hint.a + card.g * (1. - hint.a),
            b: hint.b * hint.a + card.b * (1. - hint.a),
            a: 1.,
        };
        let hc = ui::scheme::contrast_ratio(shown, card);
        assert!(
            hc >= 4.5 && hc < ui::scheme::contrast_ratio(ink, card),
            "dark={dark} {hc:.2}"
        );
    }
}

#[test]
fn tab_drag_select_reorder_slide_and_button_release() {
    // 1. Short/in-row/out-and-back/escaped drags only select the tab.
    let near = |dx, dy| Point::new(ON_SECOND.x + dx, ON_SECOND.y + dy);
    for (what, steps) in [
        ("click", vec![Step::Press(ON_SECOND), Step::Release]),
        (
            "short drag",
            vec![
                Step::Press(ON_SECOND),
                Step::Move(near(3., 2.)),
                Step::Release,
            ],
        ),
        (
            "stay over own place",
            vec![
                Step::Press(ON_SECOND),
                Step::Move(near(-150., 4.)),
                Step::Release,
            ],
        ),
        (
            "22 pt under row",
            vec![
                Step::Press(ON_SECOND),
                Step::Move(Point::new(487., 54.)),
                Step::Release,
            ],
        ),
        (
            "out and back",
            vec![
                Step::Press(ON_SECOND),
                Step::Move(Point::new(487., 300.)),
                Step::Move(Point::new(480., 20.)),
                Step::Release,
            ],
        ),
        (
            "escape ends drag",
            vec![
                Step::Press(ON_SECOND),
                Step::Move(Point::new(487., 300.)),
                Step::Escape,
                Step::Release,
            ],
        ),
    ] {
        let strip = Strip::default();
        let (msgs, _) = gesture(&strip, true, &steps);
        assert_eq!(
            (
                selected(&msgs),
                dragged_out(&msgs),
                reordered(&msgs),
                strip.dragging()
            ),
            (vec![DocId(2)], None, vec![], None),
            "{what}"
        );
    }

    // 2. Carrying across another tab reorders in windowed & fullscreen; Escape cancels.
    for (what, detach, press, to, expect) in [
        (
            "second left",
            true,
            ON_SECOND,
            Point::new(187., 20.),
            (DocId(2), 0),
        ),
        (
            "first right",
            true,
            ON_FIRST,
            Point::new(400., 12.),
            (DocId(1), 1),
        ),
        (
            "second left fullscreen",
            false,
            ON_SECOND,
            Point::new(187., 20.),
            (DocId(2), 0),
        ),
        (
            "first past end",
            true,
            ON_FIRST,
            Point::new(790., 16.),
            (DocId(1), 1),
        ),
    ] {
        let strip = Strip::default();
        let (msgs, ghosts) = gesture(
            &strip,
            detach,
            &[
                Step::Press(press),
                Step::Move(Point::new((press.x + to.x) / 2., to.y)),
                Step::Move(to),
                Step::Release,
            ],
        );
        assert_eq!(
            (
                selected(&msgs),
                reordered(&msgs),
                dragged_out(&msgs),
                strip.dragging()
            ),
            (vec![expect.0], vec![expect], None, None),
            "{what}"
        );
        assert_eq!(ghosts, [false; 4], "{what}");
    }
    let (msgs, ghosts) = gesture(
        &Strip::default(),
        true,
        &[
            Step::Press(ON_SECOND),
            Step::Move(Point::new(300., 300.)),
            Step::Move(Point::new(187., 16.)),
            Step::Release,
        ],
    );
    assert_eq!(
        (reordered(&msgs), ghosts),
        (vec![(DocId(2), 0)], vec![false, true, false, false])
    );
    let (msgs, _) = gesture(
        &Strip::default(),
        true,
        &[
            Step::Press(ON_SECOND),
            Step::Move(Point::new(187., 16.)),
            Step::Escape,
            Step::Release,
        ],
    );
    assert!(reordered(&msgs).is_empty());

    // 3. Tabs slide aside smoothly and settle without jumping on release.
    let strip = Strip::default();
    let frames = |from: u64| (0..40).map(move |f| Step::Redraw(from + f * 16));
    let at = |doc: u64| strip.drawn(DocId(doc)).map(|d| d.x);
    let mut steps = vec![Step::Press(ON_SECOND), Step::Move(Point::new(187., 20.))];
    steps.extend(frames(0));
    let _ = gesture(&strip, true, &steps);
    assert_eq!(
        (at(2), at(1), strip.sliding()),
        (Some(87.), Some(387.), false)
    );
    let (msgs, _) = gesture(&strip, true, &[Step::Release]);
    assert_eq!(reordered(&msgs), [(DocId(2), 0)]);
    let mut swapped = pills();
    swapped.reverse();
    let _ = gesture_over(&strip, swapped.clone(), 0, true, &[Step::Redraw(700)]);
    assert_eq!(at(1), Some(387.));
    assert!((8.0..=87.0).contains(&at(2).unwrap()));
    let _ = gesture_over(&strip, swapped, 0, true, &frames(716).collect::<Vec<_>>());
    assert_eq!(
        (at(2), at(1), strip.sliding()),
        (Some(8.), Some(387.), false)
    );

    // 4. Move accompanying release preserves reorder; lost release cancels on next frame.
    let strip = Strip::default();
    BUTTON_DOWN.set(Some(true));
    let _ = gesture(
        &strip,
        true,
        &[Step::Press(ON_SECOND), Step::Move(Point::new(187., 20.))],
    );
    BUTTON_DOWN.set(Some(false));
    let (msgs, _) = gesture(
        &strip,
        true,
        &[Step::Move(Point::new(187., 20.)), Step::Release],
    );
    assert_eq!(
        (reordered(&msgs), strip.dragging()),
        (vec![(DocId(2), 0)], None)
    );

    let strip = Strip::default();
    BUTTON_DOWN.set(Some(true));
    let _ = gesture(
        &strip,
        true,
        &[Step::Press(ON_SECOND), Step::Move(Point::new(187., 20.))],
    );
    BUTTON_DOWN.set(Some(false));
    let (msgs, ghosts) = gesture(
        &strip,
        true,
        &[
            Step::Move(Point::new(190., 300.)),
            Step::Redraw(0),
            Step::Release,
        ],
    );
    BUTTON_DOWN.set(None);
    assert_eq!(
        (
            reordered(&msgs),
            dragged_out(&msgs),
            strip.dragging(),
            &ghosts[1..]
        ),
        (vec![], None, None, [false, false].as_slice())
    );
}

#[test]
fn tab_drag_out_fullscreen_and_close_button() {
    // 1. Pulling out above/right/below the window asks to detach with start/end points.
    for (what, to) in [
        ("above", Point::new(-40., -60.)),
        ("right", Point::new(900., 16.)),
        ("below", Point::new(430., 640.)),
    ] {
        let strip = Strip::default();
        let (msgs, ghosts) = gesture(
            &strip,
            true,
            &[
                Step::Press(ON_SECOND),
                Step::Move(Point::new(487., 30.)),
                Step::Move(Point::new(487., 300.)),
                Step::Move(to),
                Step::Leave,
                Step::Release,
            ],
        );
        assert_eq!(
            (selected(&msgs), dragged_out(&msgs), strip.dragging()),
            (vec![DocId(2)], Some((DocId(2), ON_SECOND, to)), None),
            "{what}"
        );
        assert_eq!(ghosts[..4], [false, false, true, true], "{what}");
    }

    // 2. Full screen blocks drag-out while close button clicks work in both modes.
    let (msgs, ghosts) = gesture(
        &Strip::default(),
        false,
        &[
            Step::Press(ON_SECOND),
            Step::Move(Point::new(487., 300.)),
            Step::Move(Point::new(-40., -60.)),
            Step::Leave,
            Step::Release,
        ],
    );
    assert_eq!(
        (
            selected(&msgs),
            dragged_out(&msgs),
            reordered(&msgs),
            ghosts
        ),
        (vec![DocId(2)], None, vec![], vec![false; 5])
    );

    let close = Point::new(399., 16.);
    for detach in [true, false] {
        let (msgs, _) = gesture(
            &Strip::default(),
            detach,
            &[Step::Press(close), Step::Release],
        );
        assert!(
            msgs.iter()
                .any(|m| matches!(m, StripMessage::Close(DocId(2)))),
            "detach={detach}"
        );
    }
}

#[test]
fn letting_go_after_escape_does_not_choose_the_tab() {
    let within = Point::new(ON_SECOND.x + 30., ON_SECOND.y);
    for (steps, chosen) in [
        (vec![Step::Press(ON_SECOND), Step::Release], vec![DocId(2)]),
        (
            vec![
                Step::Press(ON_SECOND),
                Step::Move(within),
                Step::Escape,
                Step::Release,
            ],
            vec![],
        ),
    ] {
        let strip = Strip::default();
        strip.defer_selection.set(true);
        let (messages, _) = gesture(&strip, true, &steps);
        assert_eq!(selected(&messages), chosen);
    }
}
