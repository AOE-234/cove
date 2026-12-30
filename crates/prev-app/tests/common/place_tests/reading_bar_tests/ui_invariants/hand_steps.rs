//! A note moved by the Hand keeps to the pointer by the display's own pixels,
//! and ends its glide without creeping.
use super::stage::{FRAME, Stage};
use super::*;

#[test]
fn a_note_in_the_hand_moves_by_the_displays_pixels() {
    let mut app = continuity::tall_reader("md");
    app.deliver(vec![Message::ScaleFactor(app.id, 2.)]);
    app.shortcut(Action::Pointer(true));
    let mut stage = Stage::new(app, true);
    let view = stage.app.scroller().0;
    let mut at = iced::Point::new(view.center_x(), view.y + view.height - 40.);
    stage.app.pointer = mouse::Cursor::Available(at);
    stage.frame(vec![Event::Mouse(mouse::Event::ButtonPressed(
        mouse::Button::Left,
    ))]);
    let (down, from) = (at.y, stage.app.offset().y);
    for _ in 0..20 {
        // waits: the Hand reads its speed off the real clock.
        std::thread::sleep(FRAME);
        at.y -= 8.3;
        stage.app.pointer = mouse::Cursor::Available(at);
        stage.frame(vec![Event::Mouse(mouse::Event::CursorMoved {
            position: at,
        })]);
        let behind = stage.app.offset().y - from - (down - at.y);
        assert!(behind.abs() < 0.26, "{behind} from the pointer");
    }
    stage.frame(vec![Event::Mouse(mouse::Event::ButtonReleased(
        mouse::Button::Left,
    ))]);
    let (let_go, mut last, mut still) = (stage.app.offset().y, stage.app.offset().y, 0);
    while stage.frame(vec![]).1 {
        let now = stage.app.offset().y;
        still = if now == last { still + 1 } else { 0 };
        assert!(still < 4, "creeps at {now}");
        last = now;
    }
    assert!(last > let_go, "{let_go} to {last}");
}
