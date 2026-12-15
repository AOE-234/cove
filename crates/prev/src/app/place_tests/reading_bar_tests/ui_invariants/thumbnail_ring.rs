//! The selection ring around the current page's thumbnail keeps one even
//! gap on all four sides, for tall and wide pages, at every sidebar width.
use super::*;
use ui::resize::Drag;

/// The Pages sidebar's width before anyone drags its edge.
const SIDEBAR: f32 = 232.;

/// The Pages sidebar of a three-page document whose first page is `page`,
/// with its previews drawn and the sidebar's entrance finished.
fn sidebar(page: (u32, u32)) -> App {
    let mut app = pdf_fixture_with(1000., "Ring.pdf", |p| {
        numbered_packet(p, &[page, (612, 792), (612, 792)])
    });
    if app.pdf().sidebar() != Some(pdf_window::Sidebar::Thumbnails) {
        app.shortcut(Action::Thumbnails);
    }
    app.settle(vec![]);
    finish(&mut app);
    let now = Instant::now();
    let frames = (1..=30)
        .map(|i| {
            Event::Window(window::Event::RedrawRequested(
                now + Duration::from_millis(i * 20),
            ))
        })
        .collect();
    app.settle(frames);
    finish(&mut app);
    app
}

/// Walks one line through the ring in order: ring, gap, picture, gap and
/// ring again. Returns the two gaps in device pixels, or what it found
/// instead.
fn gaps(line: &[[u8; 3]], accent: [u8; 3]) -> Result<(usize, usize), String> {
    let near = |a: [u8; 3], b: [u8; 3], by: u8| (0..3).all(|k| a[k].abs_diff(b[k]) <= by);
    let ring = |p: [u8; 3]| near(p, accent, 24);
    let mut i = line.iter().position(|&p| ring(p)).ok_or("no ring")?;
    let run = |i: &mut usize, keep: &dyn Fn([u8; 3]) -> bool| {
        let from = *i;
        while *i < line.len() && keep(line[*i]) {
            *i += 1;
        }
        *i - from
    };
    run(&mut i, &ring);
    let inside = *line.get(i).ok_or("the line ends in the ring")?;
    let gap = |p: [u8; 3]| near(p, inside, 4);
    let before = run(&mut i, &gap);
    let picture = run(&mut i, &|p| !gap(p) && !ring(p));
    let after = run(&mut i, &gap);
    // An edge that falls between device pixels blends one of them.
    let closed = line[i.min(line.len())..(i + 2).min(line.len())]
        .iter()
        .any(|&p| ring(p));
    if picture == 0 || !closed {
        return Err(format!(
            "no picture framed by the ring (gap {before} px, picture {picture} px, gap {after} px)"
        ));
    }
    Ok((before, after))
}

fn widen(app: &mut App, by: f32) {
    for drag in [Drag::Started, Drag::Moved(by), Drag::Ended] {
        app.deliver(vec![Message::Pdf(
            app.doc(),
            pdf_window::Message::SidebarResized(drag),
        )]);
    }
    finish(app);
}

fn measure(app: &mut App, theme: &Theme, sidebar: f32) -> Result<[usize; 4], String> {
    let accent = ui::Scheme::of(theme).primary.into_rgba8();
    let accent = [accent[0], accent[1], accent[2]];
    let (width, height, rgba) = render_app_rgba(app, theme.clone());
    let pixel = |x: usize, y: usize| {
        let i = 4 * (y * width as usize + x);
        [rgba[i], rgba[i + 1], rgba[i + 2]]
    };
    // The sidebar's own edge: the list sits inside it.
    let side = (2. * sidebar) as usize;
    let column = side / 2;
    // Below the tabs, whose chosen one is underlined in the accent too.
    let top = 2 * 112;
    let down: Vec<_> = (top..height as usize).map(|y| pixel(column, y)).collect();
    let (above, below) = gaps(&down, accent).map_err(|e| format!("down the middle: {e}"))?;
    let ring_top = top
        + down
            .iter()
            .position(|&p| (0..3).all(|k| p[k].abs_diff(accent[k]) <= 24))
            .unwrap();
    // Across the picture's middle, a little below the ring's top.
    let row = ring_top + 60;
    let across: Vec<_> = (0..side).map(|x| pixel(x, row)).collect();
    let (left, right) = gaps(&across, accent).map_err(|e| format!("across: {e}"))?;
    Ok([above, below, left, right])
}

#[test]
fn ui_invariant_the_selected_thumbnail_ring_keeps_one_even_gap_all_round() {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    for (name, page) in [("tall", (612, 792)), ("wide", (792, 612))] {
        let mut app = sidebar(page);
        // Its first width, then one an odd number of points wider.
        for (widened, dark) in [(0., false), (0., true), (51., false)] {
            if widened > 0. {
                widen(&mut app, widened);
            }
            let width = SIDEBAR + widened;
            let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true);
            let [above, below, left, right] = measure(&mut app, &theme, width)
                .unwrap_or_else(|e| panic!("{name} page, {width} pt sidebar, dark {dark}: {e}"));
            // The ring sits 5 pt out with a 3 pt stroke: a 2 pt (4 px) gap
            // each side, 8 px across. A preview's pixel size is rounded up,
            // so one axis may keep up to a picture pixel (about 1.5 px) more.
            // The offscreen renderer also rounds a picture's position down
            // to a whole picture pixel, which shifts it without resizing it.
            // A squeezed thumbnail left 7 px more, top and bottom.
            let report = format!(
                "{name} page, {width} pt sidebar, dark {dark}: above {above}, below {below}, \
                 left {left}, right {right} px"
            );
            assert!(
                (above + below).abs_diff(8) <= 2,
                "uneven top and bottom: {report}"
            );
            assert!((left + right).abs_diff(8) <= 2, "uneven sides: {report}");
            for gap in [above, below, left, right] {
                assert!(gap.abs_diff(4) <= 2, "{report}");
            }
        }
    }
}
