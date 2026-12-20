use super::{Tool, doc, layout, photo_save_help};

#[test]
fn photo_save_help_distinguishes_in_place_save_from_export_copy() {
    assert_eq!(photo_save_help(false), "Save your changes to this file.");
    let export = photo_save_help(true);
    assert!(export.contains("separate copy"), "{export}");
    assert!(export.contains("unchanged"), "{export}");
}

/// the photo bar's one rotate button
/// is Rotate Right, full screen adds Rotate Left before it, and the
/// Assistant leads the tool group, on photo and SVG bars.
#[test]
fn photo_and_svg_bars_start_with_the_assistant_and_wide_bars_add_rotate_left() {
    let tools = |width, svg, fullscreen| layout(width, false, svg, false, false, fullscreen);
    let (photo, hidden, ..) = tools(1100., false, false);
    assert_eq!(
        photo,
        [
            Tool::Assistant,
            Tool::Fit,
            Tool::Rotate,
            Tool::Markup,
            Tool::Share
        ]
    );
    assert!(hidden.is_empty());
    // B1: both arrows in full screen at any width, and in a window as wide.
    let both = [
        Tool::Assistant,
        Tool::Fit,
        Tool::RotateLeft,
        Tool::Rotate,
        Tool::Markup,
        Tool::Share,
    ];
    for (width, fullscreen) in [(1100., true), (1280., true), (1280., false)] {
        let (tools, hidden, ..) = tools(width, false, fullscreen);
        assert_eq!(tools, both, "{width} fullscreen={fullscreen}");
        assert!(hidden.is_empty());
    }
    for width in [1100., 1280.] {
        let (svg, hidden, ..) = tools(width, true, false);
        assert_eq!(
            svg,
            [Tool::Assistant, Tool::Fit, Tool::Backdrop, Tool::Share]
        );
        assert!(hidden.is_empty());
    }
}

/// D7: as the window narrows the Assistant is the first tool to step into
/// `…`, before any everyday tool, and Share follows it, as on the PDF bar.
#[test]
fn the_assistant_then_share_leave_a_narrowing_bar_first() {
    for svg in [false, true] {
        let mut left_at = None;
        for width in (300..=1400).rev().step_by(4) {
            let (tools, hidden, ..) = layout(width as f32, false, svg, false, false, false);
            if hidden.is_empty() {
                assert_eq!(tools.first(), Some(&Tool::Assistant), "svg={svg} {width}");
                continue;
            }
            assert_eq!(hidden[0], Tool::Assistant, "svg={svg} {width}: {hidden:?}");
            assert!(
                hidden.get(1).is_none_or(|&tool| tool == Tool::Share),
                "svg={svg} {width}: {hidden:?}"
            );
            assert!(!tools.contains(&Tool::Assistant), "svg={svg} {width}");
            left_at.get_or_insert(width);
        }
        assert!(left_at.is_some(), "svg={svg}: never narrow enough");
    }
}

/// B2: full screen has no window buttons, so the bar gives the name the
/// room they take in a window, keeping only its end room at the left.
#[test]
fn full_screen_gives_the_window_buttons_room_to_the_name() {
    for svg in [false, true] {
        let free = |fullscreen| layout(1400., false, svg, false, false, fullscreen).3;
        assert_eq!(
            free(true) - free(false),
            doc::TRAFFIC_LIGHT_ROOM - doc::END,
            "svg={svg}"
        );
    }
    assert_eq!(doc::leading_room(false), doc::TRAFFIC_LIGHT_ROOM);
    assert_eq!(doc::leading_room(true), doc::END);
}
