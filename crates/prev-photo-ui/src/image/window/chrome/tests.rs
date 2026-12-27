use super::{Tool, doc, layout, photo_save_help};

#[test]
fn photo_save_help_distinguishes_in_place_save_from_export_copy() {
    assert_eq!(photo_save_help(false), "Save your changes to this file.");
    let export = photo_save_help(true);
    assert!(export.contains("separate copy"), "{export}");
    assert!(export.contains("unchanged"), "{export}");
}

/// the photo bar's rotate button is
/// Rotate Right, Rotate Left joins it before it where the PDF bar would show
/// its wide arrangement, and the Assistant leads the tool group,
/// on photo and SVG bars.
#[test]
fn photo_and_svg_bars_start_with_the_assistant_and_wide_bars_add_rotate_left() {
    let tools = |width, svg, wide| layout(width, false, svg, false, false, false, wide);
    let narrow = [
        Tool::Assistant,
        Tool::FitWidth,
        Tool::Fit,
        Tool::Rotate,
        Tool::Markup,
        Tool::Share,
    ];
    let mut both = narrow.to_vec();
    both.insert(3, Tool::RotateLeft);
    for width in [1100., 1280.] {
        let (shown, hidden, ..) = tools(width, false, true);
        assert_eq!(shown, both, "{width}");
        assert!(hidden.is_empty());
        let (shown, hidden, ..) = tools(width, false, false);
        assert_eq!(shown, narrow, "{width}");
        assert!(hidden.is_empty());
        let (svg, hidden, ..) = tools(width, true, true);
        assert_eq!(
            svg,
            [
                Tool::Assistant,
                Tool::FitWidth,
                Tool::Fit,
                Tool::Backdrop,
                Tool::RotateLeft,
                Tool::Rotate,
                Tool::Markup,
                Tool::Share
            ]
        );
        assert!(hidden.is_empty());
    }
    // Squeezed anyway, Rotate Left is the first to make room.
    let squeezed = (300..1100)
        .rev()
        .map(|w| tools(w as f32, false, true))
        .find(|(_, hidden, ..)| !hidden.is_empty())
        .unwrap();
    assert_eq!(squeezed.1, [Tool::RotateLeft]);
    assert_eq!(squeezed.0, narrow);
}

/// Rotate Left appears as the window widens, wherever the PDF
/// bar with the same name turns wide, in full screen too: a pane there can
/// be narrow.
#[test]
fn rotate_left_follows_the_pdf_bars_wide_arrangement() {
    use crate::pdf::window::wide_bar_fits;
    let name = "photo.png";
    let turns = (600..=2000)
        .find(|&w| wide_bar_fits(w as f32, false, name))
        .expect("a wide enough window");
    assert!((800..1600).contains(&turns), "turns wide at {turns}");
    assert!((turns..=2000).all(|w| wide_bar_fits(w as f32, false, name)));
    let long = "a much longer student photo file name.png";
    assert!(!wide_bar_fits(turns as f32, false, long));
    assert!(wide_bar_fits(1512., true, name) && !wide_bar_fits(700., true, name));
}

/// With the Laser on, it is the first tool to step into `…` as
/// the window narrows, as on the PDF bar, on photo and SVG bars alike.
#[test]
fn the_laser_leaves_a_narrowing_bar_first_as_on_the_pdf_bar() {
    for svg in [false, true] {
        let (_, hidden, ..) = (300..=1400)
            .rev()
            .map(|w| layout(w as f32, false, svg, false, true, false, true))
            .find(|(_, hidden, ..)| !hidden.is_empty())
            .unwrap();
        assert_eq!(hidden, [Tool::Laser], "svg={svg}");
    }
}

/// D7: as the window narrows the Assistant is the first everyday tool to
/// step into `…`, and Share follows it, as on the PDF bar.
#[test]
fn the_assistant_then_share_leave_a_narrowing_bar_first() {
    for svg in [false, true] {
        let mut left_at = None;
        for width in (300..=1400).rev().step_by(4) {
            let (tools, hidden, ..) = layout(width as f32, false, svg, false, false, false, true);
            if hidden.is_empty() {
                assert_eq!(tools.first(), Some(&Tool::Assistant), "svg={svg} {width}");
                continue;
            }
            // Rotate Left, which wide bars add, goes before them all.
            let everyday: Vec<_> = hidden.iter().filter(|&&t| t != Tool::RotateLeft).collect();
            if everyday.is_empty() {
                continue;
            }
            assert_eq!(
                *everyday[0],
                Tool::Assistant,
                "svg={svg} {width}: {hidden:?}"
            );
            assert!(
                everyday.get(1).is_none_or(|&&tool| tool == Tool::Share),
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
        let free = |fullscreen| layout(1400., false, svg, false, false, fullscreen, true).3;
        assert_eq!(
            free(true) - free(false),
            doc::leading_room(false) - doc::END,
            "svg={svg}"
        );
    }
    assert!(doc::leading_room(false) >= doc::TRAFFIC_LIGHT_ROOM);
    assert_eq!(doc::leading_room(true), doc::END);
}

#[test]
fn narrow_photos_keep_rotate_and_both_readers_group_hidden_fit_controls() {
    let (shown, hidden, ..) = layout(420., false, false, false, false, false, false);
    assert!(shown.contains(&Tool::Rotate) && hidden.contains(&Tool::FitWidth));
    for svg in [false, true] {
        let (_, hidden, ..) = layout(300., false, svg, false, false, false, false);
        assert!(
            hidden
                .windows(2)
                .any(|pair| pair == [Tool::FitWidth, Tool::Fit])
        );
    }
}
