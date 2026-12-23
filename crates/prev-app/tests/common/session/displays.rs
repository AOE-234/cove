use super::*;
use iced::{Point, Rectangle};
pub(crate) use prev_app::app::session::displays::*;

#[test]
fn frames_stay_in_the_visible_area_when_displays_change() {
    let left = Rectangle {
        x: -1400.,
        y: -60.,
        width: 1400.,
        height: 850.,
    };
    let main = Rectangle {
        x: 10.,
        y: 31.,
        width: 1450.,
        height: 860.,
    };
    let frame = Frame {
        width: 800.,
        height: 550.,
        origin: Some([-1320., -350.]),
    };
    assert_eq!(
        within(frame, &[main, left]),
        (Size::new(800., 550.), Some(Point::new(-1320., -60.)))
    );
    assert_eq!(
        within(frame, &[main]),
        (Size::new(800., 550.), Some(Point::new(335., 186.)))
    );
    let huge = Frame {
        width: 7000.,
        height: 4000.,
        origin: Some([30., 62.]),
    };
    assert_eq!(within(huge, &[main]), (main.size(), Some(main.position())));
    assert_eq!(within(frame, &[]).1, None);
}
