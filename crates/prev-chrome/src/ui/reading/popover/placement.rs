use super::*;

/// How near a right-click menu comes to the window's edges.
pub(super) const CONTEXT_MARGIN: f32 = 4.;

/// A right-click menu's corner: at the click, opening down and to the right
/// as macOS menus do, or up or to the left of the click where the window
/// has no room, and kept inside the window's edges.
/// Also reports whether its rows open upward from the click.
pub(crate) fn context_place(click: Point, size: Size, bounds: Size) -> (Point, bool) {
    let axis = |at: f32, extent: f32, room: f32| {
        let low = CONTEXT_MARGIN.min((room - extent).max(0.) / 2.);
        let high = (room - extent - low).max(low);
        let back = !(at + extent + low <= room || at - extent < low);
        let start = if back { at - extent } else { at };
        (start.clamp(low, high), back)
    };
    let (x, _) = axis(click.x, size.width, bounds.width);
    let (y, upward) = axis(click.y, size.height, bounds.height);
    (Point::new(x, y), upward)
}

/// Keep the first command level with its parent, in the same direction
/// as the parent menu. If neither side fits, keep both submenu rows
/// exposed so hovering or clicking them cannot trigger a command.
pub(super) fn context_submenu_place(
    anchor: Rectangle,
    size: Size,
    bounds: Size,
    upward: bool,
    position: SubmenuPosition,
) -> (Rectangle, bool) {
    let inset = super::super::document::MENU_INSET;
    let right = anchor.x + anchor.width + inset - OVERLAP;
    let left = anchor.x - inset + OVERLAP - size.width;
    let fits_right = right + size.width + CONTEXT_MARGIN <= bounds.width;
    let fits_left = left >= CONTEXT_MARGIN;
    let clamp = |at: f32, room: f32| {
        let margin = CONTEXT_MARGIN.min(room.max(0.) / 2.);
        at.clamp(margin, (room - margin).max(margin))
    };
    let below = anchor.y + anchor.height;
    if fits_right || fits_left {
        let x = if fits_right { right } else { left };
        let y = if upward {
            below + inset - size.height
        } else {
            anchor.y - inset
        };
        let corner = Point::new(x, clamp(y, bounds.height - size.height));
        return (Rectangle::new(corner, size), upward);
    }

    // Small windows still get a scrollable surface, offset toward the
    // roomier side.
    let x = if anchor.center_x() <= bounds.width / 2. {
        right
    } else {
        left
    };
    let x = clamp(x, bounds.width - size.width);
    // Stack away from the adjacent submenu row so it remains a live hover
    // target. At a window edge with less than one command of room, leave
    // that row clear on the other side too.
    let sibling_above = match position {
        SubmenuPosition::First => Some(upward),
        SubmenuPosition::Last => Some(!upward),
        SubmenuPosition::Single => None,
    };
    let top = if sibling_above == Some(true) {
        anchor.y - anchor.height
    } else {
        anchor.y
    };
    let bottom = if sibling_above == Some(false) {
        below + anchor.height
    } else {
        below
    };
    let above = (top - CONTEXT_MARGIN).max(0.);
    let under = (bounds.height - bottom - CONTEXT_MARGIN).max(0.);
    let one_row = anchor.height + 2. * inset;
    let upward = match sibling_above {
        Some(true) if under >= one_row => false,
        Some(false) if above >= one_row => true,
        None if above.min(under) >= size.height => upward,
        _ => above > under,
    };
    let height = size.height.min(if upward { above } else { under });
    let y = if upward { top - height } else { bottom };
    (
        Rectangle {
            x,
            y,
            width: size.width,
            height,
        },
        upward,
    )
}

/// At a window edge the stacked flyout may have to clear a second row.
/// Leave a path around that row, never through its hover or click target.
pub(super) fn stacked_bridge(anchor: Rectangle, child: Rectangle) -> Option<Rectangle> {
    let top = anchor.y.min(child.y + child.height);
    let bottom = (anchor.y + anchor.height).max(child.y);
    if bottom - top <= anchor.height
        || child.x >= anchor.x + anchor.width
        || child.x + child.width <= anchor.x
    {
        return None;
    }
    let (left, right) = if child.center_x() < anchor.center_x() {
        (child.x, anchor.x)
    } else {
        (anchor.x + anchor.width, child.x + child.width)
    };
    Some(Rectangle {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    })
}

pub(super) fn below_or_above(anchor: Rectangle, height: &mut f32, window: f32) -> f32 {
    let top = super::super::document::HEIGHT;
    let below = (anchor.y + anchor.height + POPOVER_BAR_GAP).max(top);
    let above = anchor.y - POPOVER_BAR_GAP;
    let room_below = (window - below).max(0.);
    let room_above = (above - top).max(0.);
    if *height <= room_below || room_below >= room_above {
        *height = height.min(room_below);
        below
    } else {
        *height = height.min(room_above);
        above - *height
    }
}

#[test]
fn folder_context_clears_the_reading_bar_and_keeps_fitting_menus_in_place() {
    let anchor = |y| Rectangle {
        x: 8.,
        y,
        width: 30.,
        height: 120.,
    };
    for window in [700., 320.] {
        let mut height = 300.;
        let y = below_or_above(anchor(window / 2. - 60.), &mut height, window);
        assert!(height > 0. && y + height <= window);
        assert!(y >= 54., "{window}: {y}");
    }
    let mut height = 200.;
    assert_eq!(below_or_above(anchor(80.), &mut height, 700.), 206.);
    assert_eq!(below_or_above(anchor(530.), &mut height, 700.), 324.);
    assert_eq!(height, 200.);
}
