use super::*;
use iced::advanced::{clipboard, layout, renderer::Headless};
use iced::widget::{mouse_area, scrollable, space};
use iced::{Length, Pixels, mouse::Event as MouseEvent};

struct ScrollHarness<'a, M> {
    renderer: iced::Renderer,
    widget: ReadingScroll<'a, M>,
    tree: Tree,
    node: layout::Node,
}

impl<'a, M: 'a> ScrollHarness<'a, M> {
    fn new(kind: Kind, content: Element<'a, M>) -> Self {
        let renderer = iced::futures::executor::block_on(iced::Renderer::new(
            crate::ui::font::TEXT,
            Pixels(16.),
            Some("tiny-skia"),
        ))
        .unwrap();
        let native = scrollable(content)
            .width(200)
            .height(300)
            .direction(scrollable::Direction::Vertical(kind.native()));
        let mut widget = ReadingScroll {
            child: native.into(),
            kind,
            bar: true,
            fades: None,
            covered: false,
        };
        let mut tree = Tree::new(&widget as &dyn Widget<M, Theme, iced::Renderer>);
        let node = widget.layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, Size::new(200., 300.)),
        );
        Self {
            renderer,
            widget,
            tree,
            node,
        }
    }

    fn layout(&self) -> Layout<'_> {
        Layout::new(&self.node)
    }

    fn send(&mut self, event: Event, cursor: Cursor) -> (f32, f32, Option<Instant>, bool, Vec<M>) {
        let layout = Layout::new(&self.node);
        let bounds = layout.bounds();
        let mut messages = Vec::new();
        self.widget.update(
            &mut self.tree,
            &event,
            layout,
            cursor,
            &self.renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut messages),
            &bounds,
        );
        let s = self.tree.state.downcast_ref::<State>();
        (
            s.offset,
            s.motion.value,
            s.motion.leave,
            s.grabbed.is_some(),
            messages,
        )
    }
}

fn redraw(t: Instant) -> Event {
    Event::Window(window::Event::RedrawRequested(t))
}

#[test]
fn motion_hover_drag_focus_and_brush_geometry() {
    // 1. Shared rail motion fades continuously and collapses to one step when reduced.
    let mut motion = Motion::default();
    let start = Instant::now();
    let mut frame = |ms, over, reduced| {
        motion.advance(
            start + Duration::from_millis(ms),
            over,
            reduced,
            false,
            reduced,
        );
        motion.value
    };
    assert_eq!(frame(0, true, false), 0.);
    let (a, b) = (frame(8, true, false), frame(16, true, false));
    assert!(0. < a && a < b && b < 1.);
    assert_eq!(frame(16, false, false), b);
    assert!(frame(32, false, false) < b);
    assert_eq!(
        (
            frame(160, false, false),
            frame(168, true, true),
            frame(176, false, true)
        ),
        (0., 1., 0.)
    );

    // 2. Native offset stays put on hover; extended thumb drags smoothly; unfocus retracts to 0.
    let press = Event::Mouse(MouseEvent::ButtonPressed(mouse::Button::Left));
    let release = Event::Mouse(MouseEvent::ButtonReleased(mouse::Button::Left));
    for kind in [Kind::Page, Kind::Sidebar] {
        let mut h = ScrollHarness::<()>::new(kind, space().width(180).height(4381. * 792.).into());
        let edge = Cursor::Available(Point::new(187., 27.));
        let outside = Cursor::Available(Point::new(100., 27.));
        let now = Instant::now();

        assert_eq!(h.send(redraw(now), edge).1, 0.);
        let (off, partial, _, _, _) = h.send(redraw(now + Duration::from_millis(60)), edge);
        assert!(
            off == 0. && partial > 0.5 && partial < 1.,
            "partial={partial}"
        );
        let (off, full, _, _, _) = h.send(redraw(now + WIDEN), edge);
        assert_eq!((off, full), (0., 1.));
        assert_eq!(Rail::from_layout(h.layout(), 0., kind).unwrap().thumb, 32.);
        assert_eq!(h.send(press.clone(), edge).0, 0.);
        let moved = h
            .send(
                Event::Mouse(MouseEvent::CursorMoved {
                    position: Point::new(100., 100.),
                }),
                Cursor::Available(Point::new(100., 100.)),
            )
            .0;
        assert!(moved > 0.);
        let (off, v, _, _, _) = h.send(redraw(now + Duration::from_secs(2)), outside);
        assert_eq!((off, v), (moved, 1.));
        h.send(release.clone(), outside);
        let deadline = h.tree.state.downcast_ref::<State>().motion.leave.unwrap();
        assert_eq!(
            h.send(redraw(deadline - Duration::from_millis(1)), outside)
                .1,
            1.
        );
        h.send(redraw(deadline), outside);
        assert_eq!(h.send(redraw(deadline + WIDEN), outside).1, 0.);

        // Unfocused while parked on right rail retracts all the way to 0, then expands on motion.
        let t_hover = deadline + WIDEN + Duration::from_millis(50);
        h.send(redraw(t_hover), edge);
        assert_eq!(h.send(redraw(t_hover + WIDEN), edge).1, 1.);
        let t_unfocus = t_hover + WIDEN + Duration::from_millis(20);
        h.send(Event::Window(window::Event::Unfocused), edge);
        assert!(
            h.send(redraw(t_unfocus + Duration::from_millis(16)), edge)
                .1
                < 1.0
        );
        assert_eq!(
            h.send(redraw(t_unfocus + WIDEN + Duration::from_millis(20)), edge)
                .1,
            0.
        );
        // Moving back over the rail wakes it even while another app is key.
        h.send(
            Event::Mouse(MouseEvent::CursorMoved {
                position: edge.position().unwrap(),
            }),
            edge,
        );
        let t_refocus = t_unfocus + WIDEN + Duration::from_millis(40);
        h.send(redraw(t_refocus), edge);
        assert_eq!(h.send(redraw(t_refocus + WIDEN), edge).1, 1.);
    }

    // 3. 40 ms brush, 80 ms partial leave, CursorLeft bypass HOLD, pure geometry & drag extents.
    let mut h = ScrollHarness::<()>::new(Kind::Page, space().width(180).height(3000.).into());
    let bounds = h.layout().bounds();
    let edge = Cursor::Available(Point::new(193., 80.));
    let outside = Cursor::Available(Point::new(100., 80.));
    let t0 = Instant::now();
    for (dwell, wait_after) in [(40, 1), (80, 0)] {
        let base = t0 + Duration::from_millis(if dwell == 40 { 0 } else { 200 });
        assert_eq!(h.send(redraw(base), edge).1, 0.);
        let partial = h.send(redraw(base + Duration::from_millis(dwell)), edge).1;
        assert!(
            partial > 0. && partial < 1.,
            "dwell={dwell} partial={partial}"
        );
        let leave_at = base + Duration::from_millis(dwell + wait_after);
        assert!(h.send(redraw(leave_at), outside).2.is_none());
        assert_eq!(h.send(redraw(leave_at + WIDEN), outside).1, 0.);
    }
    let t2 = t0 + Duration::from_millis(280) + WIDEN + Duration::from_millis(50);
    h.send(redraw(t2), edge);
    assert_eq!(h.send(redraw(t2 + WIDEN), edge).1, 1.);
    h.send(Event::Mouse(MouseEvent::CursorLeft), edge);
    assert!(h.tree.state.downcast_ref::<State>().motion.leave.is_none());
    assert_eq!(
        h.send(
            redraw(Instant::now() + WIDEN + Duration::from_millis(50)),
            edge
        )
        .1,
        0.
    );

    let (track0, thumb0, rad0) = Rail::from_layout(h.layout(), 0., Kind::Page)
        .unwrap()
        .geometry(0.);
    let (track1, _, rad1) = Rail::from_layout(h.layout(), 0., Kind::Page)
        .unwrap()
        .geometry(1.);
    assert!((track0.y - (bounds.y + 6.)).abs() < 1e-3 && (thumb0.y - (bounds.y + 6.)).abs() < 1e-3);
    assert!((track0.width - 3.5).abs() < 1e-3 && (rad0 - 1.75).abs() < 1e-3);
    assert!((track1.width - 9.).abs() < 1e-3 && (rad1 - 4.5).abs() < 1e-3);
    for t in [track0, track1] {
        assert!((t.x + t.width - (bounds.x + bounds.width - 4.5)).abs() < 1e-3);
    }
    let max_offset = 3000. - 300.;
    let (_, thumb_bot, _) = Rail::from_layout(h.layout(), max_offset, Kind::Page)
        .unwrap()
        .geometry(0.);
    assert!(((thumb_bot.y + thumb_bot.height) - (bounds.y + bounds.height - 12.)).abs() < 1e-3);

    let top_grab = Point::new(193., thumb0.y + thumb0.height * 0.5);
    let bot_pt = Point::new(193., bounds.y + bounds.height - 12. - thumb0.height * 0.5);
    h.send(
        Event::Mouse(MouseEvent::CursorEntered),
        Cursor::Available(top_grab),
    );
    h.send(press.clone(), Cursor::Available(top_grab));
    let at_bot = h
        .send(
            Event::Mouse(MouseEvent::CursorMoved { position: bot_pt }),
            Cursor::Available(bot_pt),
        )
        .0;
    assert!((at_bot - max_offset).abs() < 1.0);
    let at_top = h
        .send(
            Event::Mouse(MouseEvent::CursorMoved { position: top_grab }),
            Cursor::Available(top_grab),
        )
        .0;
    assert!(at_top.abs() < 1.0);
    h.send(release, Cursor::Available(top_grab));
}

#[test]
fn hover_zone_widens_bar_while_only_grab_zone_takes_presses() {
    let press = Event::Mouse(MouseEvent::ButtonPressed(mouse::Button::Left));
    let release = Event::Mouse(MouseEvent::ButtonReleased(mouse::Button::Left));
    for (kind, near, far) in [
        (Kind::Page, 21.5, 23.),
        (Kind::Sidebar, 21.5, 23.),
        (Kind::Menu, 8.5, 10.),
    ] {
        let content = mouse_area(space().width(Length::Fill).height(3000.)).on_press("page");
        let mut h = ScrollHarness::new(kind, content.into());
        let w = h.layout().bounds().width;
        let at = |from_edge| Cursor::Available(Point::new(w - from_edge, 150.));

        let t0 = Instant::now();
        h.send(redraw(t0), at(far));
        assert_eq!(h.send(redraw(t0 + WIDEN), at(far)).1, 0.);
        let t1 = t0 + WIDEN + Duration::from_millis(20);
        h.send(redraw(t1), at(near));
        assert!(h.send(redraw(t1 + Duration::from_millis(8)), at(near)).1 > 0.);
        assert_eq!(h.send(redraw(t1 + WIDEN), at(near)).1, 1.);

        if kind == Kind::Menu {
            continue;
        }
        let rail = Rail::from_layout(h.layout(), 0., kind).unwrap();
        assert!(rail.geometry(1.).0.x >= rail.grab.x);
        for (from_edge, expect_bar) in [
            (21.5, false),
            (18., false),
            (14.5, false),
            (13.5, true),
            (7., true),
            (1., true),
        ] {
            let (off, _, _, grabbed, msgs) = h.send(press.clone(), at(from_edge));
            if expect_bar {
                assert!(grabbed && off > 0. && msgs.is_empty(), "{from_edge}");
            } else {
                assert!(!grabbed && off == 0. && msgs == ["page"], "{from_edge}");
            }
            h.send(release.clone(), at(from_edge));
        }
    }
}

#[test]
fn a_bar_hidden_by_a_menu_does_not_take_the_press_that_closes_it() {
    let press = Event::Mouse(MouseEvent::ButtonPressed(mouse::Button::Left));
    let release = Event::Mouse(MouseEvent::ButtonReleased(mouse::Button::Left));
    let page = mouse_area(space().width(Length::Fill).height(3000.)).on_press("page");
    let mut h = ScrollHarness::new(Kind::Page, page.into());
    let at = Cursor::Available(Point::new(h.layout().bounds().width - 5., 150.));
    h.widget.covered = true;
    let (offset, _, _, grabbed, messages) = h.send(press.clone(), at);
    assert!(offset == 0. && !grabbed && messages.is_empty(), "{offset}");
    h.send(release, at);
    h.widget.covered = false;
    let (offset, _, _, grabbed, _) = h.send(press, at);
    assert!(offset > 0. && grabbed);
}

/// Pins the user's resting (3.5 pt) and hovered (9 pt) bar widths,
/// margin, zones, and warm coral colors (#B77663 thumb on #E3DFD7 rail).
#[test]
fn pins_the_resting_bar_and_the_9_point_hovered_bar() {
    for kind in [Kind::Page, Kind::Sidebar] {
        assert_eq!(
            (
                kind.rest(),
                kind.wide(),
                kind.margin(),
                kind.hover_zone(),
                kind.grab_zone()
            ),
            (3.5, 9., 4.5, 22., 14.)
        );
    }
    assert_eq!((Kind::Menu.rest(), Kind::Menu.wide()), (3., 6.));
    assert!(Kind::Page.margin() + Kind::Page.wide() <= Kind::Page.grab_zone());

    let mut seen = Vec::new();
    for dark in [false, true] {
        let theme =
            crate::ui::scheme::theme("Cove".into(), crate::ui::scheme::COVE_SEED, dark, true);
        let accent = crate::ui::reading::accent(&theme);
        for kind in [Kind::Page, Kind::Sidebar] {
            let rr = rail(&theme, kind, 0., false);
            let wr = rail(&theme, kind, 1., false);
            let rt = crate::ui::blend(rr, accent, thumb_alpha(&theme, kind, 0., false));
            let wt = crate::ui::blend(wr, accent, thumb_alpha(&theme, kind, 1., false));
            seen.push((
                dark,
                rr.into_rgba8(),
                rt.into_rgba8(),
                wr.into_rgba8(),
                wt.into_rgba8(),
            ));
        }
    }
    assert_eq!(seen, PINNED_149);
    let rgb = |hex: u32| [(hex >> 16) as u8, (hex >> 8) as u8, hex as u8];
    for (pinned, measured) in [(seen[0].1, rgb(0xE3DFD7)), (seen[0].2, rgb(0xB77663))] {
        assert!(
            (0..3).all(|c| pinned[c].abs_diff(measured[c]) <= 1),
            "{pinned:?} vs {measured:?}"
        );
    }
    for (_, rr, rt, wr, wt) in seen {
        assert_eq!((rr, rt), (wr, wt));
    }
}

type ThumbSample = (bool, [u8; 4], [u8; 4], [u8; 4], [u8; 4]);
#[rustfmt::skip]
const PINNED_149: [ThumbSample; 4] = [
    (false, [227, 223, 216, 255], [183, 119, 98, 255], [227, 223, 216, 255], [183, 119, 98, 255]),
    (false, [227, 223, 216, 255], [183, 119, 98, 255], [227, 223, 216, 255], [183, 119, 98, 255]),
    (true, [55, 51, 49, 255], [190, 115, 93, 255], [55, 51, 49, 255], [190, 115, 93, 255]),
    (true, [55, 51, 49, 255], [190, 115, 93, 255], [55, 51, 49, 255], [190, 115, 93, 255]),
];
