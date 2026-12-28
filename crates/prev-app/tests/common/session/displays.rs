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

#[test]
fn a_centered_window_finds_its_screen_whatever_the_density_of_the_others() {
    use winit::dpi::{LogicalPosition, PhysicalPosition};
    for (start, scale) in [
        ((0., 0.), 2.),
        ((1512., -98.), 1.),
        ((-1512., 60.), 2.),
        ((0., 0.), 1.),
    ] {
        let start = LogicalPosition::<f64>::from(start);
        let place = LogicalPosition::new(356., 191.);
        let pixels: PhysicalPosition<i32> = start.to_physical(scale);
        let found = iced_winit::conversion::place_on_monitor(pixels, scale, place);
        let wanted = LogicalPosition::new(start.x + place.x, start.y + place.y);
        for made_on in [1., 2.] {
            assert_eq!(
                found.to_logical::<f64>(made_on),
                wanted,
                "{scale} {made_on}"
            );
        }
        // As before where the new window is made on a screen of the same density.
        let shift: PhysicalPosition<i32> = place.to_physical(scale);
        let before = PhysicalPosition::new(pixels.x + shift.x, pixels.y + shift.y);
        assert_eq!(before.to_logical::<f64>(scale), wanted);
    }
}
