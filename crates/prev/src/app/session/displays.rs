//! Iced uses logical points from the upper left of the primary display.
//! AppKit supplies the actual work areas, excluding the menu bar and Dock.
use super::*;
use iced::{Point, Rectangle};

pub(super) fn fit(frame: Frame) -> (Size, Option<Point>) {
    within(frame, &areas())
}

fn within(frame: Frame, areas: &[Rectangle]) -> (Size, Option<Point>) {
    let origin = frame.origin.map(|[x, y]| Point::new(x, y));
    let min = pdf_window::MIN_WINDOW;
    let mut size = Size::new(frame.width.max(min.width), frame.height.max(min.height));
    let Some(mut screen) = areas.first().copied() else {
        // The system places new windows when display information isn't
        // available. Never send a remembered offscreen origin to it.
        size.width = size.width.min(1920.0);
        size.height = size.height.min(1080.0);
        return (size, None);
    };
    let mut overlap = 0.0;
    if let Some(at) = origin {
        let window = Rectangle::new(at, size);
        for area in areas {
            if let Some(cross) = window.intersection(area)
                && cross.width * cross.height > overlap
            {
                overlap = cross.width * cross.height;
                screen = *area;
            }
        }
    }
    size.width = size.width.min(screen.width);
    size.height = size.height.min(screen.height);
    let right = screen.x + (screen.width - size.width);
    let bottom = screen.y + (screen.height - size.height);
    let at = match origin {
        Some(at) if overlap > 0.0 => {
            Point::new(at.x.clamp(screen.x, right), at.y.clamp(screen.y, bottom))
        }
        _ => Point::new((screen.x + right) / 2.0, (screen.y + bottom) / 2.0),
    };
    (size, Some(at))
}

#[cfg(all(target_os = "macos", not(test)))]
#[expect(unsafe_code, reason = "Read macOS display work areas through AppKit")]
fn areas() -> Vec<Rectangle> {
    use objc2::{MainThreadMarker, class, msg_send, runtime::AnyObject};
    use objc2_foundation::NSRect;
    if MainThreadMarker::new().is_none() {
        return vec![];
    }
    // SAFETY: main-thread access, no references leave this scope; the array
    // is the ordered list of NSScreens. Its first screen defines the origin.
    unsafe {
        let screens: *mut AnyObject = msg_send![class!(NSScreen), screens];
        if screens.is_null() {
            return vec![];
        }
        let count: usize = msg_send![screens, count];
        if count == 0 {
            return vec![];
        }
        let main: *mut AnyObject = msg_send![screens, firstObject];
        let frame: NSRect = msg_send![main, frame];
        (0..count)
            .filter_map(|index| {
                let screen: *mut AnyObject = msg_send![screens, objectAtIndex: index];
                let area: NSRect = msg_send![screen, visibleFrame];
                (area.size.width > 0.0 && area.size.height > 0.0).then_some(Rectangle {
                    x: area.origin.x as f32,
                    y: (frame.size.height - area.origin.y - area.size.height) as f32,
                    width: area.size.width as f32,
                    height: area.size.height as f32,
                })
            })
            .collect()
    }
}

#[cfg(any(not(target_os = "macos"), test))]
fn areas() -> Vec<Rectangle> {
    vec![]
}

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
