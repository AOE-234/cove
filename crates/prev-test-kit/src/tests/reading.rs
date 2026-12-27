// Pictures and pointer checks in the app's real document view, with a
// disposable document and no OS window or native actions.
use super::place::*;
use super::*;
use iced::advanced::widget::operation::Operation;
use iced::keyboard::{self, Key, Modifiers};
use iced::{Color, Event, Rectangle, Size, Theme, Vector, mouse};
use prev::pdf::layout::ViewMode;
use prev::ui;
use std::time::{Duration, Instant};

pub fn fixture(width: f32) -> App {
    named_fixture(width, "Coastal survey.pdf")
}

pub fn named_fixture(width: f32, name: &str) -> App {
    pdf_fixture_with(width, name, |path| {
        if let Some(source) = std::env::var_os("PREV_READING_FIXTURE") {
            std::fs::copy(source, path).unwrap();
        } else {
            numbered_packet(path, &[(612, 792); 12]);
        }
    })
}

pub fn pdf_fixture_with(width: f32, name: &str, write: impl FnOnce(&Path)) -> App {
    pdf_fixture_sized(width, 700., name, write)
}

fn pdf_fixture_sized(width: f32, height: f32, name: &str, write: impl FnOnce(&Path)) -> App {
    let mut app = App::open_with(name, write, held);
    app.frame(TITLE_BAR, Size::new(width, height), false);
    app.deliver(vec![Message::ScaleFactor(app.id, 2.)]);
    finish(&mut app);
    app
}

pub fn pump(app: &mut App) -> bool {
    use iced::advanced::Renderer as _;
    let held = app.held.as_mut().unwrap();
    held.pool.run_until_stalled();
    while let Ok(action) = held.receiver.try_recv() {
        match action {
            iced_runtime::Action::Image(iced_runtime::image::Action::Allocate(handle, sender)) => {
                app.renderer.allocate_image(&handle, move |allocation| {
                    let _ = sender.send(allocation);
                });
            }
            iced_runtime::Action::Widget(op) => app.pending.push(op),
            iced_runtime::Action::Output(msg) => app.ready.push(msg),
            _ => {}
        }
    }
    if !app.ready.is_empty() || !app.pending.is_empty() {
        app.drain();
        app.settle(vec![]);
        return true;
    }
    false
}

pub fn finish(app: &mut App) {
    let start = Instant::now();
    let mut quiet = start;
    loop {
        if pump(app) {
            quiet = Instant::now();
        }
        // Either pane may be saving. Only the active tab needs to be drawn.
        let ready = app.prev.share_wait.is_none()
            && app.prev.folder_hold(app.id).is_none()
            && app
                .prev
                .windows
                .values()
                .flat_map(|window| &window.tabs)
                .all(|tab| app.prev.save_state(tab.id) != prev::saving::SaveState::Saving)
            && match &app.window().active_tab().content {
                Content::Document(doc) => {
                    doc.pdf.as_ref().is_some_and(|p| {
                        p.viewer().is_some_and(|v| {
                            v.search.query.is_empty()
                                || (v.search.finished && v.search.ocr_scanning.is_none())
                        })
                    }) || doc.images.as_ref().is_some_and(|p| {
                        p.shown_image().is_some() && p.markup_shown() == p.markup_ready_shown()
                    }) || doc.markdown.as_ref().is_some_and(|p| p.counts().0 > 0)
                }
                _ => false,
            };
        let quiet_limit = if std::env::var_os("CI").is_some() {
            Duration::from_millis(250)
        } else {
            Duration::from_millis(100)
        };
        // With the queue drained and no stream left to send another
        // message, the ready window cannot change while we sleep. An open
        // Markdown file keeps one stream, which watches for outside changes.
        let watching = app
            .prev
            .windows
            .values()
            .flat_map(|window| &window.tabs)
            .filter(|tab| match &tab.content {
                Content::Document(doc) => doc.markdown.as_ref().is_some_and(|m| m.counts().0 > 0),
                _ => false,
            })
            .count();
        let idle = std::rc::Rc::strong_count(&app.held.as_ref().unwrap().sender) <= 1 + watching
            && app.ready.is_empty()
            && app.pending.is_empty();
        if ready && (idle || quiet.elapsed() > quiet_limit) {
            return;
        }
        // Only a true hang fails here: under a full suite's load a
        // document has taken over 40 s to finish drawing and searching
        // (under heavy CI load), and passed alone in about 13 s.
        assert!(
            start.elapsed() < Duration::from_secs(120),
            "fixture never settled within 120 s"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Runs a test that changes shared state again in its own process. True there,
/// where it goes on; false in the first, where it has passed and is done.
pub fn in_own_process(module: &str, test: &str) -> bool {
    const ALONE: &str = "COVE_TEST_ALONE";
    if std::env::var_os(ALONE).is_some() {
        return true;
    }
    let test = format!("{}::{test}", module.split_once("::").unwrap().1);
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &test])
        .env(ALONE, "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && stdout.contains("1 passed"),
        "{stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    false
}

pub fn reading_theme(dark: bool) -> Theme {
    ui::scheme::theme("Reading".into(), Color::from_rgb8(184, 87, 59), dark, true)
}

pub fn reading_image(app: &mut App, dark: bool) -> ::image::RgbaImage {
    let (width, height, rgba) = render_app_rgba(app, reading_theme(dark));
    ::image::RgbaImage::from_raw(width, height, rgba).unwrap()
}

pub fn cove_theme(dark: bool) -> Theme {
    ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true)
}

/// Leave the window first, clearing any hover help over the target.
pub fn fresh_click(app: &mut App, x: f32, y: f32) -> Vec<pdf_window::Message> {
    app.pointer = mouse::Cursor::Unavailable;
    let _ = app.pass(&[Event::Mouse(mouse::Event::CursorLeft)]);
    click_at(app, x, y)
}

pub fn click_at(app: &mut App, x: f32, y: f32) -> Vec<pdf_window::Message> {
    app.pointer = mouse::Cursor::Available(iced::Point::new(x, y));
    app.pass(&[
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    ])
    .into_iter()
    .filter_map(|m| match m {
        Message::Pdf(id, msg) => {
            assert_eq!(id, app.doc());
            Some(msg)
        }
        _ => None,
    })
    .collect()
}

/// Locate the labels as iced actually laid them out, including menu overlays.
pub fn laid_out_labels(app: &mut App) -> Vec<(String, Rectangle)> {
    struct Labels(Vec<(String, Rectangle)>);
    impl Operation for Labels {
        fn traverse(&mut self, f: &mut dyn FnMut(&mut dyn Operation)) {
            f(self)
        }
        fn text(&mut self, _: Option<&iced::widget::Id>, bounds: Rectangle, text: &str) {
            self.0.push((text.into(), bounds));
        }
    }
    let mut labels = Labels(Vec::new());
    app.operate(&mut labels);
    labels.0
}

pub fn search_bounds(app: &mut App) -> Rectangle {
    text_inputs(app)
        .into_iter()
        .filter(|f| f.y < 54. && f.width > 60.)
        .max_by(|a, b| a.width.total_cmp(&b.width))
        .unwrap()
}

pub fn label_bounds(app: &mut App, name: &str) -> Option<Rectangle> {
    laid_out_labels(app)
        .into_iter()
        .rev()
        .find(|(text, _)| text == name)
        .map(|(_, bounds)| bounds)
}

pub fn click_label(app: &mut App, name: &str) -> Vec<pdf_window::Message> {
    let bounds = label_bounds(app, name).unwrap_or_else(|| panic!("Missing {name}"));
    click_at(app, bounds.center_x(), bounds.center_y())
}

pub fn reading_pointer_app(write: impl FnOnce(&Path)) -> App {
    load_test_fonts();
    let mut app = App::open_with("Coastal survey.pdf", write, held);
    app.frame(0., Size::new(1512., 700.), true);
    finish(&mut app);
    app
}

fn find_hand_x(app: &mut App) -> Option<f32> {
    (200..620).step_by(4).map(|x| x as f32).find(|&x| {
        matches!(
            click_at(app, x, 27.).as_slice(),
            [pdf_window::Message::ChooseReadingHand]
        )
    })
}

/// Whether the full-screen row, with Move the page, is showing.
pub fn hand_shown(app: &mut App) -> bool {
    find_hand_x(app).is_some()
}

pub fn press_hand(app: &mut App) {
    // Move the page follows Sidebar, Back, Forward and the page layout box;
    // wider screens move it right with the larger gap.
    let x = find_hand_x(app).unwrap_or(512.);
    let hits = click_at(app, x, 27.);
    assert!(
        matches!(hits.as_slice(), [pdf_window::Message::ChooseReadingHand]),
        "{hits:?}"
    );
    app.send_pdf(hits.into_iter().next().unwrap());
    assert!(app.viewer().hand_active());
}

pub fn reading_point(app: &mut App, x: f32, y: f32) -> iced::Point {
    page_point(app, 0, x, y)
}

pub fn page_point(app: &mut App, page: usize, x: f32, y: f32) -> iced::Point {
    let (bounds, _, offset) = app.scroller();
    let (x, y) = app
        .viewer()
        .layout
        .to_document(page, prev_pdf::geometry::Point::new(x, y))
        .unwrap();
    let point = iced::Point::new(x + bounds.x - offset.x, y + bounds.y - offset.y);
    assert!(bounds.contains(point), "{point:?} outside {bounds:?}");
    point
}

pub fn move_pointer(app: &mut App, position: iced::Point) -> Vec<Message> {
    app.pointer = mouse::Cursor::Available(position);
    app.mouse(mouse::Event::CursorMoved { position })
}

pub fn reading_cursor(app: &mut App) -> mouse::Interaction {
    let at = app.pointer;
    app.probe(|probe| probe.cursor(at))
}

pub fn wide_toolbar_runs(app: &mut App) -> Vec<(f32, f32)> {
    app.pointer = mouse::Cursor::Unavailable;
    let image = reading_image(app, false);
    ink_runs(
        &ink_columns(&image, false, (0., app.size.width), (10., 44.)),
        12.,
    )
}

pub fn menu_scroll(app: &mut App) -> (Rectangle, Rectangle, Vector) {
    let menu_right = app.size.width - 8.;
    let scrollers = app.scrollers();
    scrollers
        .iter()
        .copied()
        .find(|(bounds, content, _)| {
            bounds.y >= 46.
                && (bounds.x + bounds.width - menu_right).abs() < 0.01
                && bounds.width >= 236.
                && bounds.width < 270.
                && content.height > bounds.height
        })
        .unwrap_or_else(|| panic!("the open menu's scrollable viewport (menu_right={menu_right}, scrollers={scrollers:?})"))
}

pub const LONG_TITLE: &str = "Daniel P. Whitby, Marion T. Ashe, Harold A. Quill - Thorne Principles of Coastal Geology, Eighth Edition.pdf";

pub fn bar_paper(dark: bool) -> [u8; 3] {
    if dark {
        [0x25, 0x22, 0x20]
    } else {
        [0xf6, 0xf2, 0xec]
    }
}

/// Retina columns between `x0` and `x1` points with drawn ink in the rows
/// between `y0` and `y1` points. Hover tiles and fields are too faint to count.
pub fn ink_columns(
    image: &::image::RgbaImage,
    dark: bool,
    (x0, x1): (f32, f32),
    (y0, y1): (f32, f32),
) -> Vec<u32> {
    let paper = bar_paper(dark);
    let (x0, x1) = (
        (2. * x0).max(0.) as u32,
        ((2. * x1) as u32).min(image.width()),
    );
    (x0..x1)
        .filter(|&x| {
            ((2. * y0) as u32..(2. * y1) as u32).any(|y| {
                let p = image.get_pixel(x, y).0;
                (0..3).map(|c| p[c].abs_diff(paper[c]) as u32).sum::<u32>() > 120
            })
        })
        .collect()
}

/// Contiguous ink, joining parts of one glyph closer than `join` points,
/// as (left, right) edges in points.
pub fn ink_runs(columns: &[u32], join: f32) -> Vec<(f32, f32)> {
    let mut runs: Vec<(u32, u32)> = vec![];
    for &x in columns {
        match runs.last_mut() {
            Some(run) if (x - run.1) as f32 <= 2. * join => run.1 = x,
            _ => runs.push((x, x)),
        }
    }
    runs.into_iter()
        .map(|(a, b)| (a as f32 / 2., (b + 1) as f32 / 2.))
        .collect()
}

#[derive(Default)]
pub struct Fields(pub Vec<Rectangle>);
impl Operation for Fields {
    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
        visit(self);
    }
    fn text_input(
        &mut self,
        _: Option<&iced::widget::Id>,
        bounds: Rectangle,
        _: &mut dyn iced::advanced::widget::operation::TextInput,
    ) {
        self.0.push(bounds);
    }
}

pub fn text_inputs(app: &mut App) -> Vec<Rectangle> {
    let mut fields = Fields(vec![]);
    app.operate(&mut fields);
    fields.0
}

pub fn named_key(key: keyboard::key::Named) -> Event {
    Event::Keyboard(keyboard::Event::KeyPressed {
        key: Key::Named(key),
        modified_key: Key::Named(key),
        physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Escape),
        modifiers: Modifiers::empty(),
        location: keyboard::Location::Standard,
        text: None,
        repeat: false,
    })
}

pub fn press_at(app: &mut App, x: f32, y: f32) {
    app.pointer = mouse::Cursor::Available(iced::Point::new(x, y));
    app.settle(vec![
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    ]);
}

pub fn fifty_two_pages() -> App {
    let mut app = App::open_pdf("Fifty-two pages.pdf", |path| {
        numbered_packet(path, &[(612, 792); 52])
    });
    app.frame(TITLE_BAR, Size::new(900., 700.), false);
    app.mode(ViewMode::Continuous);
    app.shortcut(Action::ActualSize);
    app
}

/// Click into the page field and replace its number with `number`.
pub fn type_page(app: &mut App, number: &str) {
    let field = text_inputs(app)
        .into_iter()
        .find(|b| b.y > 20. && b.y < 54. && b.width < 80.)
        .expect("page field");
    press_at(app, field.center_x(), field.center_y());
    for key in [
        keyboard::key::Named::Backspace,
        keyboard::key::Named::Delete,
    ] {
        app.settle((0..4).map(|_| named_key(key)).collect());
    }
    type_text_in_app(app, number);
    assert_eq!(app.pdf().page_field_text().unwrap(), number, "typed");
}

pub fn scroll_pages(app: &mut App, pages: usize) {
    app.pointer = mouse::Cursor::Available(iced::Point::new(600., 400.));
    for _ in 0..pages {
        app.mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0., y: -800. },
        });
    }
}

fn hairline_edge_ratio(image: &::image::RgbaImage, below_rgb: [u8; 3], dark: bool) -> f32 {
    let columns: Vec<u32> = (0..image.width())
        .filter(|&x| {
            [110, 112]
                .iter()
                .all(|&y| image.get_pixel(x, y).0[..3] == below_rgb)
        })
        .collect();
    assert!(columns.len() >= 16, "{} matching columns", columns.len());
    let edge: f32 = columns
        .iter()
        .flat_map(|&x| image.get_pixel(x, 108).0[..3].iter().copied())
        .map(f32::from)
        .sum();
    let below = below_rgb.into_iter().map(f32::from).sum::<f32>() * columns.len() as f32;
    if dark {
        let white = 255. * (3 * columns.len()) as f32;
        (edge - below) / (white - below)
    } else {
        1. - edge / below
    }
}

/// How far the first device-pixel row below the bar has moved away from
/// plain paper over the side margins (where no page lies beneath the bar).
pub fn margin_edge_ratio(app: &mut App, dark: bool) -> f32 {
    let image = reading_image(app, dark);
    let paper = bar_paper(dark);
    // The bottom two points of the bar are uninterrupted paper across the
    // whole window, including above the page's shadow and at zero scroll.
    for y in 104..108 {
        assert!(
            (0..image.width()).all(|x| image.get_pixel(x, y).0[..3] == paper),
            "document or shadow above the hairline at Retina row {y}"
        );
    }
    hairline_edge_ratio(&image, paper, dark)
}

/// The strength of the hairline over the scrolled page itself (light mode,
/// measured across columns where white page paper sits beneath the bar).
pub fn page_edge_ratio(app: &mut App) -> f32 {
    let image = reading_image(app, false);
    hairline_edge_ratio(&image, [255, 255, 255], false)
}

/// `finish` stops after a short quiet spell; on a busy machine the pages in
/// view may not be drawn at the current zoom by then, so a pixel check would
/// read a page still on its way. This waits on the drawing itself; the limit
/// only reports pages that never finish.
pub fn finish_sharp(app: &mut App) {
    let started = Instant::now();
    loop {
        finish(app);
        let viewer = app.viewer();
        if viewer
            .layout
            .visible_pages(&viewer.view)
            .into_iter()
            .all(|page| viewer.page_tiles_ready(page))
        {
            return;
        }
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "the pages in view were never drawn"
        );
    }
}

pub fn load_toolbar_picture_fonts() {
    load_test_fonts();
}

pub fn toolbar_click(app: &mut App, point: iced::Point) {
    move_pointer(app, point);
    app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
}

pub fn toolbar_click_label(app: &mut App, name: &str) {
    let point = label_bounds(app, name)
        .unwrap_or_else(|| panic!("Missing {name}"))
        .center();
    toolbar_click(app, point);
}

pub fn open_customizing(app: &mut App) {
    toolbar_click(app, iced::Point::new(app.size.width - 21., 27.));
    toolbar_click_label(app, "Customize Toolbar…");
    assert!(app.pdf().is_customizing());
    app.pointer = mouse::Cursor::Unavailable;
    app.settle(vec![]);
}

pub fn begin_toolbar_drag(app: &mut App, start: iced::Point, end: iced::Point) {
    move_pointer(app, start);
    app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    for i in 1..=3 {
        move_pointer(app, start + (end - start) * (i as f32 / 3.));
    }
    assert_eq!(reading_cursor(app), mouse::Interaction::Grabbing);
}

pub fn set_toolbar_layout(app: &mut App, left: &[&str], right: &[&str]) {
    let saved = prev_store::settings::ReadingBar {
        left: left.iter().map(|name| (*name).to_owned()).collect(),
        right: right.iter().map(|name| (*name).to_owned()).collect(),
    };
    let layout = pdf_window::ReadingBarLayout::from_settings(Some(&saved));
    app.send_pdf(pdf_window::Message::ReadingBarChanged(layout));
}

pub const TOOLS_LEFT: &[&str] = &["sidebar", "back", "forward", "bookmark"];
pub const TOOLS_RIGHT: &[&str] = &["fit-width", "fit-page", "mark-up", "undo", "redo", "share"];
pub const BOOKMARK_DROP: iced::Point = iced::Point::new(678., 27.);

pub fn search_fixture(width: f32, height: f32) -> App {
    pdf_fixture_sized(width, height, "Week 4 Field Guide.pdf", |path| {
        let kids = (7..58)
            .map(|id| format!("{id} 0 R"))
            .collect::<Vec<_>>()
            .join(" ");
        let mut objects = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            format!("<< /Type /Pages /Count 52 /Kids [3 0 R {kids}] >>").into_bytes(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_vec(),
        ];
        let mut body = String::from(
            "BT /F1 30 Tf 72 722 Td (Week 4 Field Guide) Tj /F1 17 Tf 0 -33 Td (Tide pools and estuaries) Tj ET\n",
        );
        for (line, heading) in [
            "What does glucose supply to a cell?",
            "How do cells take in glucose?",
            "Where is glucose stored after a meal?",
            "How does exercise change glucose use?",
            "Describe glucose transport.",
            "Compare glucose and glycogen.",
            "Explain how insulin affects glucose.",
            "Sketch a glucose response curve.",
            "Name two sources of glucose.",
            "Trace glucose through glycolysis.",
            "What happens when glucose is scarce?",
            "Summarize blood glucose regulation.",
        ]
        .into_iter()
        .enumerate()
        {
            use std::fmt::Write;
            writeln!(
                body,
                "BT /F1 14 Tf 72 {} Td ({heading}) Tj ET",
                643 - 36 * line
            )
            .unwrap();
        }
        objects.push(pdf_fixtures::stream_object("", body.as_bytes()));
        objects.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec());
        objects.push(pdf_fixtures::stream_object("", b""));
        objects.extend((7..58).map(|_| {
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 6 0 R >>".to_vec()
        }));
        std::fs::write(path, pdf_fixtures::assemble_pdf(&objects)).unwrap();
    })
}

pub const COMPACT_SEARCH: iced::Point = iced::Point::new(321., 27.);
pub const NARROW_MORE: iced::Point = iced::Point::new(383., 27.);

pub fn type_text_in_app(app: &mut App, value: &str) {
    for char in value.chars() {
        app.settle(vec![typed(char.encode_utf8(&mut [0; 4]))]);
    }
}

pub fn query(app: &App) -> &str {
    &app.viewer().search.query
}

/// The nine tools of the narrowest PDF bar's ⋯ menu, seven to a row.
pub fn strip_points(app: &mut App) -> [iced::Point; 9] {
    let label = label_bounds(app, "Tools").unwrap();
    let width = (236. - 4. - 12.) / 7.;
    std::array::from_fn(|i| {
        iced::Point::new(
            label.x + 2. + width / 2. + (i % 7) as f32 * (width + 2.),
            label.y + label.height + 2. + 2. + 13. + (i / 7) as f32 * 28.,
        )
    })
}

pub fn menu_color(app: &mut App, dark: bool, at: iced::Point) -> [u8; 3] {
    let image = reading_image(app, dark);
    let [r, g, b, _] = image.get_pixel((at.x * 2.) as u32, (at.y * 2.) as u32).0;
    [r, g, b]
}

pub fn bookmark_fixture() -> App {
    pdf_fixture_with(889., "Coastal survey.pdf", |path| {
        std::fs::write(path, pdf_fixtures::navigation_fixture()).unwrap()
    })
}

pub fn held(app: &mut App, opening: Task<Message>) {
    app.hold(opening);
}

/// Rests the pointer on `at` in `app` until its hover help opens.
pub fn hover_until_tip(app: &mut App, at: iced::Point) {
    app.pointer = mouse::Cursor::Available(at);
    let moved = app.pass(&[Event::Mouse(mouse::Event::CursorMoved { position: at })]);
    app.deliver(moved);
    let now = Instant::now() + Duration::from_millis(650);
    let opened = app.pass(&[Event::Window(window::Event::RedrawRequested(now))]);
    app.deliver(opened);
}

pub fn render_app_rgba(app: &mut App, theme: Theme) -> (u32, u32, Vec<u8>) {
    render_top_rgba(app, theme, app.size.height)
}

/// Draws without painting pixels, for what drawing records, such as tab places.
pub fn draw_only(app: &mut App, theme: &Theme) {
    let _ = render_top_rgba(app, theme.clone(), 1.);
}

// Lay out the whole window, but rasterize only the rows under test.
pub fn render_top_rgba(app: &mut App, theme: Theme, height: f32) -> (u32, u32, Vec<u8>) {
    app.prev.theme = theme.clone();
    app.probe(|probe| {
        probe.redraw(Instant::now(), &theme, theme.palette().text);
        probe.render_rgba(&theme, height)
    })
}

/// Shared by the offscreen reader checks and the main-thread AppKit menu walk.
pub const FOLDER_MODES: [&str; 3] = ["Always", "Auto-Hide", "Off"];
pub const FOLDER_POSITIONS: [&str; 4] = ["Bottom", "Top", "Left", "Right"];
pub const FOLDER_SWITCHES: [&str; 3] = [
    "Show Folder Sidebar",
    "Show Checkmarks",
    "Skip Checked Files",
];
