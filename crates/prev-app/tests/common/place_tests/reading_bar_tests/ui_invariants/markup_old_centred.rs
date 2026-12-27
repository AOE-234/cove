//! The labelled markup row, with its tools centred in the window and More
//! (⋯) alone at the right edge. The markup row is
//! the earlier one (40 pt, icon-and-name tools, the same overflow rule);
//! only the tools are centred in the window, and More (⋯) stays alone at the
//! right edge. Synthetic files only.

use super::premium_a::{color_box, image_of, rgb};
use super::*;

/// The 40 pt markup row runs from the bottom of the 54 pt reading bar.
const ROW_TOP: f32 = 54.;
const ROW_MIDDLE: f32 = ROW_TOP + 20.;
/// The row's side padding, and the room the earlier overflow rule keeps for
/// More (`arranging::START` and `arranging::MORE_WIDTH`).
const PAD: f32 = 8.;
const MORE_ROOM: f32 = 35.;

fn themes() -> Vec<(&'static str, Theme)> {
    let theme = |name: &str, seed, dark, cove| ui::scheme::theme(name.into(), seed, dark, cove);
    let blue = Color::from_rgb8(0x00, 0x7a, 0xff);
    let yellow = Color::from_rgb8(0xf9, 0xa8, 0x25);
    vec![
        (
            "Cove light",
            theme("Cove", ui::scheme::COVE_SEED, false, true),
        ),
        (
            "Cove dark",
            theme("Cove", ui::scheme::COVE_SEED, true, true),
        ),
        (
            "System Blue light",
            theme("System Blue", blue, false, false),
        ),
        ("System Blue dark", theme("System Blue", blue, true, false)),
        (
            "Custom Yellow light",
            theme("Custom Yellow", yellow, false, false),
        ),
        (
            "Custom Yellow dark",
            theme("Custom Yellow", yellow, true, false),
        ),
    ]
}

/// A PDF window `width` wide with the markup row open, the Pen chosen and
/// the pointer away.
fn marking(width: f32) -> App {
    let mut app = fixture(width);
    app.send_pdf(P::ToggleMarkupBar);
    app.send_pdf(P::Edit(prev::pdf::viewer::editing::EditMessage::SetTool(
        prev::pdf::markup::Tool::Draw,
    )));
    finish(&mut app);
    app.pointer = mouse::Cursor::Unavailable;
    app
}

/// What a click at (x, y) asks for, with the pointer first gone from the
/// window so no hover help stands in the way. Nothing is delivered.
fn probe(app: &mut App, x: f32, y: f32) -> Option<String> {
    app.pointer = mouse::Cursor::Unavailable;
    let _ = app.pass(&[Event::Mouse(mouse::Event::CursorLeft)]);
    click_at(app, x, y).first().map(|m| format!("{m:?}"))
}

fn is_tool(m: &str) -> bool {
    m.contains("SetTool")
        || m == "ChooseReadingHand"
        || m.starts_with("MarkupOption(")
        || m.starts_with("Menu(Some(Shapes")
        || m.starts_with("Menu(Some(Signatures")
}

fn is_more(m: &str) -> bool {
    m.starts_with("Overflow(Some(Markup")
}

/// The runs along the row's middle, to the half point, where a click gives the
/// same message: (first x, last x + 0.5, message). Equal clicks 4 pt apart count as one run.
fn runs(app: &mut App) -> Vec<(f32, f32, String)> {
    let mut out: Vec<(f32, f32, String)> = Vec::new();
    let mut add = |x: f32, message: Option<String>| match (message, out.last_mut()) {
        (Some(m), Some(last)) if last.2 == m && x - last.1 <= 0.5 => last.1 = x + 0.5,
        (Some(m), _) => out.push((x, x + 0.5, m)),
        (None, _) => {}
    };
    let mut x = 0.25;
    let mut here = probe(app, x, ROW_MIDDLE);
    while x < app.size.width {
        let next = probe(app, x + 4., ROW_MIDDLE);
        add(x, here.clone());
        for step in 1..8 {
            let x = x + step as f32 * 0.5;
            if x >= app.size.width {
                break;
            }
            let message = if next == here {
                here.clone()
            } else {
                probe(app, x, ROW_MIDDLE)
            };
            add(x, message);
        }
        (x, here) = (x + 4., next);
    }
    out.into_iter()
        .filter(|(_, _, m)| is_tool(m) || is_more(m))
        .map(|(a, b, m)| (a - 0.25, b - 0.25, m))
        .collect()
}

struct Extent {
    /// The row's extent, from Cursor's left edge to the last tool's right
    /// edge.
    tools: (f32, f32),
    /// Where the first tool after Cursor and Hand starts.
    pen: f32,
    count: usize,
    more: (f32, f32),
}

fn row(app: &mut App) -> Extent {
    let runs = runs(app);
    let tools: Vec<_> = runs.iter().filter(|r| is_tool(&r.2)).collect();
    let more: Vec<_> = runs.iter().filter(|r| is_more(&r.2)).collect();
    assert_eq!(more.len(), 1, "one More button: {runs:?}");
    assert!(
        tools.len() > 2
            && tools[0].2.contains("SetTool(Select)")
            && tools[1].2 == "ChooseReadingHand",
        "Cursor and Hand come first at every width: {runs:?}"
    );
    assert!(
        tools[..2].iter().all(|r| (r.1 - r.0 - 28.).abs() <= 0.5),
        "Cursor and Hand are 28 pt wide: {runs:?}"
    );
    Extent {
        tools: (tools[0].0, tools[tools.len() - 1].1),
        pen: tools[2].0,
        count: tools.len(),
        more: (more[0].0, more[0].1),
    }
}

/// The smallest gap the earlier overflow rule leaves between the last tool and
/// More: the room it keeps (35 pt) less More's own width. Centring never
/// makes it smaller, because the tools slide left before they reach it.
fn min_clear_gap(more: (f32, f32)) -> f32 {
    MORE_ROOM - (more.1 - more.0)
}

/// At 1,000 and 800 pt the tools are centred in the window within half a
/// point, every tool keeps its name, and More sits alone at the right edge,
/// 8 pt in, exactly where the earlier build put it. The selected Pen's tile is drawn
/// at its tool's place in Cove, System and Custom colours, light and dark.
#[test]
fn ui_invariant_markup_row_old_tools_centred_with_more_at_the_edge() {
    load_ui_fonts();
    for width in [1000., 800.] {
        let mut app = marking(width);
        let r = row(&mut app);
        let centre = (r.tools.0 + r.tools.1) / 2.;
        eprintln!(
            "{width}: {} tools {:.1}..{:.1} (centre {centre:.2}), More {:.1}..{:.1}, gap {:.1}",
            r.count,
            r.tools.0,
            r.tools.1,
            r.more.0,
            r.more.1,
            r.more.0 - r.tools.1
        );
        assert!(
            (centre - width / 2.).abs() <= 0.5,
            "{width}: the tools' centre {centre} is not the window's {}",
            width / 2.
        );
        assert!(
            (r.more.1 - (width - PAD)).abs() <= 0.5,
            "{width}: More ends at {} instead of the right edge {}",
            r.more.1,
            width - PAD
        );
        assert!(
            r.more.0 - r.tools.1 > 40.,
            "{width}: More stands alone at the edge"
        );
        assert_eq!(
            r.count, 10,
            "{width}: Cursor, Hand and all eight tools show"
        );
        // The old row: each tool shows its name.
        let names = laid_out_labels(&mut app)
            .into_iter()
            .filter(|(t, b)| {
                (b.center_y() - ROW_MIDDLE).abs() < 8.
                    && [
                        prev::fl!("reading-pen"),
                        prev::fl!("markup-tool-highlight"),
                        prev::fl!("markup-tool-note"),
                    ]
                    .contains(t)
            })
            .count();
        assert_eq!(names, 3, "{width}: the tools keep their names");

        for (name, theme) in themes() {
            let img = image_of(&mut app, &theme);
            let pen = color_box(
                &img,
                rgb(ui::reading::tool_sel_fill(&theme)),
                Rectangle::new(
                    iced::Point::new(r.pen - 2., ROW_TOP + 2.),
                    Size::new(r.tools.1 - r.pen + 4., 36.),
                ),
                8,
            )
            .unwrap_or_else(|| panic!("{name} {width}: the selected Pen's tile"));
            assert!(
                (pen.x - r.pen).abs() <= 1.,
                "{name} {width}: the Pen tile at {} is not its tool at {}",
                pen.x,
                r.pen
            );
        }
    }
}

/// Narrow windows keep the earlier overflow rule: tools move into More in the
/// same order and at the same widths. While there is room the tools stay
/// centred; when centring would reach into the room the rule keeps for More,
/// they slide left just enough and never cover it. The clear gap before More
/// is never under 35 pt less More's width (the same minimum as before).
#[test]
fn ui_invariant_markup_row_old_centred_never_meets_more_when_narrow() {
    load_ui_fonts();
    let mut last_count = usize::MAX;
    for width in [
        760., 700., 660., 620., 600., 560., 520., 480., 420., 360., 300., 240.,
    ] {
        let mut app = marking(width);
        let r = row(&mut app);
        let gap = r.more.0 - r.tools.1;
        let floor = min_clear_gap(r.more);
        let centre = (r.tools.0 + r.tools.1) / 2.;
        eprintln!(
            "{width}: {} tools {:.1}..{:.1} (centre {centre:.2}), More {:.1}..{:.1}, gap {gap:.1} (floor {floor:.1})",
            r.count, r.tools.0, r.tools.1, r.more.0, r.more.1
        );
        assert!(
            r.count <= last_count,
            "{width}: tools come back as the window narrows"
        );
        last_count = r.count;
        assert!(
            (r.more.1 - (width - PAD)).abs() <= 0.5,
            "{width}: More ends at {} instead of {}",
            r.more.1,
            width - PAD
        );
        assert!(
            r.tools.0 >= PAD - 0.5,
            "{width}: the tools start at {}",
            r.tools.0
        );
        assert!(
            gap >= floor - 0.5 && gap > 0.,
            "{width}: the tools end {gap} pt before More (at least {floor} pt)"
        );
        // Centred, unless centring would cross into More's room.
        let centred_end = (width + (r.tools.1 - r.tools.0)) / 2.;
        if centred_end <= width - PAD - MORE_ROOM {
            assert!(
                (centre - width / 2.).abs() <= 0.5,
                "{width}: room to centre, but the centre is {centre}"
            );
        } else {
            assert!(
                (r.tools.1 - (width - PAD - MORE_ROOM)).abs() <= 0.75,
                "{width}: the tools slide only as far as needed, ending at {}",
                r.tools.1
            );
        }
    }
}
