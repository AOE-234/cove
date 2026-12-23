use super::*;

fn visible(hover: &mut Hover, at: Instant, pinned: bool) -> bool {
    let pill = Rectangle {
        x: 300.,
        y: 648.,
        width: 200.,
        height: 38.,
    };
    hover.update(at, pinned, pill, Size::new(800., 700.));
    hover.visible
}

#[test]
fn the_bar_comes_in_from_the_edge_it_is_docked_on() {
    let page = Rectangle::with_size(Size::new(800., 700.));
    for edge in Edge::ALL {
        let from = page.center() + look(edge).slide.1;
        assert_eq!(
            nearest(page, page.center() + (from - page.center()) * 40.),
            edge
        );
    }
}

#[test]
fn rest_reveals_but_a_pass_to_the_edge_or_click_wobble_does_not() {
    let mut h = Hover::default();
    let now = Instant::now();
    let at = |ms| now + Duration::from_millis(ms);
    h.moved(Point::new(400., 643.), now);
    assert!(!visible(&mut h, now, false));
    h.moved(Point::new(400., 650.), at(100));
    assert!(!visible(&mut h, at(100), false));
    assert!(!visible(&mut h, at(130), false));
    h.moved(Point::new(425., 650.), at(150));
    assert!(!visible(&mut h, at(150), false));
    assert!(!visible(&mut h, at(250), false));
    h.moved(Point::new(425., 701.), at(260));
    assert!(!visible(&mut h, at(500), false));
    h.held = true;
    h.moved(Point::new(400., 664.), at(501));
    assert!(!visible(&mut h, at(800), false));
    h.held = false;
    h.moved(Point::new(400., 664.), at(810));
    assert!(!visible(&mut h, at(810), false));
    assert!(visible(&mut h, at(930), false));
    h.moved(Point::new(600., 600.), at(950));
    assert!(visible(&mut h, at(1500), false));
    h.moved(Point::new(630., 600.), at(1510));
    assert!(visible(&mut h, at(1510), false));
    assert!(visible(&mut h, at(1959), false));
    assert!(!visible(&mut h, at(1960), false));
}

#[test]
fn scrolling_cancels_the_peek_until_deliberate_motion_and_locks_hold() {
    let mut h = Hover::default();
    let now = Instant::now();
    let at = |ms| now + Duration::from_millis(ms);
    h.arrive(Some(now));
    assert!(visible(&mut h, now, false));
    assert!(visible(&mut h, at(1599), false));
    assert!(!visible(&mut h, at(1600), false));
    h.arrive(Some(at(1700)));
    assert!(visible(&mut h, at(1700), false));
    h.scroll(Point::new(400., 665.));
    h.moved(Point::new(403., 665.), at(1800));
    assert!(!visible(&mut h, at(1800), false));
    assert!(!visible(&mut h, at(2000), false));
    h.moved(Point::new(404., 665.), at(2010));
    assert!(!visible(&mut h, at(2010), false));
    assert!(visible(&mut h, at(2130), false));
    h.last = None;
    assert!(visible(&mut h, at(2200), true));
    assert!(visible(&mut h, at(5200), true));
    assert!(visible(&mut h, at(5200), false));
    assert!(!visible(&mut h, at(5650), false));
}
