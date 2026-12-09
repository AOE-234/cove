//! Premium pass E: the last reviewer notes. Each test checks one item of
//! `work/Premium pass E - last reviewer notes (spec).md` on the real laid-out
//! or drawn window. Synthetic files only. (E4 is the preview snapshot test
//! itself, in `preview_tests.rs`.)

use super::premium_audit::hover_until_tip;
use super::*;

pub(super) fn cove(dark: bool) -> Theme {
    ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true)
}

/// A click at (x, y) after the pointer has left the window, so no hover
/// help opened by earlier clicks can stand in the way.
fn fresh_click(app: &mut App, x: f32, y: f32) -> Vec<P> {
    app.pointer = mouse::Cursor::Unavailable;
    let _ = app.pass(&[Event::Mouse(mouse::Event::CursorLeft)]);
    click_at(app, x, y)
}

fn send(app: &mut App, message: P) {
    app.deliver(vec![Message::Pdf(app.doc(), message)]);
    app.settle(vec![]);
}

/// The middle of each of the PDF sidebar's four tabs, in order (Pages,
/// Contents, Highlights and notes, Bookmarks), found by where a click
/// chooses each one.
pub(super) fn sidebar_tab_centres(app: &mut App) -> Vec<iced::Point> {
    use pdf_window::Sidebar;
    let width = 400;
    let row = (54..140)
        .step_by(2)
        .find(|&y| {
            (0..width).step_by(8).any(|x| {
                fresh_click(app, x as f32, y as f32)
                    .iter()
                    .any(|m| matches!(m, P::ShowSidebar(Some(Sidebar::Contents))))
            })
        })
        .expect("the sidebar's tab row") as f32
        + 12.;
    [
        Sidebar::Thumbnails,
        Sidebar::Contents,
        Sidebar::Notes,
        Sidebar::Bookmarks,
    ]
    .into_iter()
    .map(|which| {
        let hits: Vec<u32> = (0..width)
            .step_by(2)
            .filter(|&x| {
                fresh_click(app, x as f32, row)
                    .iter()
                    .any(|m| matches!(m, P::ShowSidebar(Some(s)) if *s == which))
            })
            .collect();
        let (first, last) = (hits.first().expect("each tab"), hits.last().unwrap());
        iced::Point::new((first + last) as f32 / 2., row)
    })
    .collect()
}

/// A PDF window with the Assistant side panel open (the Mac's side-panel
/// setting), its pointer away.
pub(super) fn with_assistant(width: f32) -> App {
    let mut app = fixture(width);
    app.prev.settings.assistant_mode = prev_store::settings::AssistantMode::SidePanel;
    let doc = app.doc();
    app.deliver(vec![Message::ToggleAssistant(doc)]);
    app.settle(vec![]);
    finish(&mut app);
    app.pointer = mouse::Cursor::Unavailable;
    app
}

/// Where the Assistant panel's close button is: the first control from
/// the window's right edge along the title's row (New chat stays disabled
/// until there is a chat).
pub(super) fn assistant_close(app: &mut App) -> iced::Point {
    let title = label_bounds(app, "Assistant").expect("the Assistant's title");
    let y = title.center_y();
    let hits: Vec<u32> = (title.x as u32..app.size.width as u32)
        .filter(|&x| {
            fresh_click(app, x as f32, y)
                .iter()
                .any(|m| format!("{m:?}").starts_with("Side("))
        })
        .collect();
    let (first, last) = (hits.first().expect("a close button"), hits.last().unwrap());
    iced::Point::new((first + last) as f32 / 2., y)
}

/// Counts, in the drawn window, the pixels of Cove's tooltip card and of the
/// library's slate card within `area` (in points).
fn tooltip_pixels(app: &mut App, theme: &Theme, area: Rectangle) -> (usize, usize) {
    let (w, h, rgba) = render_app_rgba(app, theme.clone());
    let shot = ::image::RgbaImage::from_raw(w, h, rgba).unwrap();
    let scheme = ui::Scheme::of(theme);
    let warm = ui::style::tooltip_colors(&scheme).0.into_rgba8();
    let slate = match scramble_ui::style::tooltip(theme).background {
        Some(iced::Background::Color(color)) => color.into_rgba8(),
        _ => panic!("the library's card has a colour"),
    };
    let near = |p: &::image::Rgba<u8>, c: [u8; 4]| (0..3).all(|i| p.0[i].abs_diff(c[i]) <= 2);
    let (mut warm_n, mut slate_n) = (0, 0);
    let x0 = (area.x.max(0.) * 2.) as u32;
    let y0 = (area.y.max(0.) * 2.) as u32;
    let x1 = (((area.x + area.width) * 2.) as u32).min(w);
    let y1 = (((area.y + area.height) * 2.) as u32).min(h);
    for y in y0..y1 {
        for x in x0..x1 {
            let p = shot.get_pixel(x, y);
            warm_n += usize::from(near(p, warm));
            slate_n += usize::from(near(p, slate));
        }
    }
    (warm_n, slate_n)
}

/// The area below a control where its tooltip opens.
fn below(at: iced::Point) -> Rectangle {
    Rectangle::new(iced::Point::new(at.x - 120., at.y), Size::new(240., 70.))
}

/// E1: in dark mode the PDF sidebar's four tabs and the Assistant panel's
/// close button name themselves in Cove's warm card, the same colour as
/// every other tooltip, never the library's slate one; light mode is
/// unchanged. Checked on the drawn window.
#[test]
fn ui_invariant_sidebar_tabs_and_assistant_close_use_coves_tooltip() {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    for dark in [true, false] {
        let theme = cove(dark);
        let mut app = fixture(1100.);
        send(&mut app, P::ShowSidebar(Some(pdf_window::Sidebar::Bookmarks)));
        finish(&mut app);
        let tabs = sidebar_tab_centres(&mut app);
        assert_eq!(tabs.len(), 4);
        for (at, name) in tabs.into_iter().zip(["Pages", "Contents", "Highlights and notes", "Bookmarks"]) {
            app.pointer = mouse::Cursor::Unavailable;
            let _ = app.pass(&[Event::Mouse(mouse::Event::CursorLeft)]);
            hover_until_tip(&mut app, at);
            assert!(label_bounds(&mut app, name).is_some(), "{name}'s tooltip opens");
            let (warm, slate) = tooltip_pixels(&mut app, &theme, below(at));
            eprintln!("E1 tab {name} dark {dark}: warm {warm}, slate {slate}");
            assert!(warm > 400, "{name} (dark {dark}): Cove's card is drawn ({warm} pixels)");
            if dark {
                assert!(slate < 40, "{name}: no slate card ({slate} pixels)");
            }
        }

        let mut app = with_assistant(1100.);
        let close = assistant_close(&mut app);
        hover_until_tip(&mut app, close);
        assert!(label_bounds(&mut app, "Close").is_some(), "Close's tooltip opens");
        let (warm, slate) = tooltip_pixels(&mut app, &theme, below(close));
        eprintln!("E1 Assistant close dark {dark}: warm {warm}, slate {slate}");
        assert!(warm > 300, "Close (dark {dark}): Cove's card is drawn ({warm} pixels)");
        if dark {
            assert!(slate < 40, "Close: no slate card ({slate} pixels)");
        }
    }
}

/// E1: the PDF sidebar's tabs keep the library's size and look: four equal
/// 45-point tabs across the sidebar, the selected one underlined.
#[test]
fn ui_invariant_sidebar_tabs_keep_their_size() {
    load_ui_fonts();
    let mut app = fixture(1100.);
    send(&mut app, P::ShowSidebar(Some(pdf_window::Sidebar::Thumbnails)));
    finish(&mut app);
    let tabs = sidebar_tab_centres(&mut app);
    let gaps: Vec<f32> = tabs.windows(2).map(|w| w[1].x - w[0].x).collect();
    for gap in &gaps {
        assert!((gap - gaps[0]).abs() <= 2., "equal tabs: {gaps:?}");
    }
    let x = tabs[1].x;
    let tall = (54..160)
        .filter(|&y| {
            fresh_click(&mut app, x, y as f32)
                .iter()
                .any(|m| matches!(m, P::ShowSidebar(Some(pdf_window::Sidebar::Contents))))
        })
        .count();
    assert!((44..=46).contains(&tall), "45-point tabs: {tall}");
}

/// E2: with the page on screen bookmarked, the Bookmark Actions menu says
/// "Remove Bookmark from This Page" and choosing it still acts on the page
/// on screen; the More menu says "Bookmark This Page" in title case.
#[test]
fn ui_invariant_bookmark_rows_say_what_they_act_on() {
    load_ui_fonts();
    let _file = super::super::bookmark_file_lock();
    let mut app = super::super::bookmark_fixture();
    send(&mut app, P::ToggleBookmark(0));
    send(&mut app, P::ToggleBookmark(1));
    send(&mut app, P::ShowSidebar(Some(pdf_window::Sidebar::Bookmarks)));
    send(&mut app, P::BookmarkActions(true));
    assert!(label_bounds(&mut app, "Remove Bookmark").is_none(), "not the short label");
    let row = label_bounds(&mut app, "Remove Bookmark from This Page").expect("the full label");
    // The row's ends, found by where a click still chooses it: the label
    // keeps at least as much room on its right as on its left.
    let hits: Vec<u32> = (0..400)
        .filter(|&x| {
            click_at(&mut app, x as f32, row.center_y())
                .iter()
                .any(|m| matches!(m, P::BookmarkThisPage))
        })
        .collect();
    let (left, right) = (*hits.first().expect("the row") as f32, *hits.last().unwrap() as f32 + 1.);
    let (before, after) = (row.x - left, right - (row.x + row.width));
    eprintln!("E2 row {left}..{right}, label {row:?}: {before:.1} left, {after:.1} right");
    assert!(after >= before, "the label is not crowded on the right: {before:.1} left, {after:.1} right");
    let chose = click_at(&mut app, row.center_x(), row.center_y());
    assert!(
        chose.iter().any(|m| matches!(m, P::BookmarkThisPage)),
        "it acts on the page on screen: {chose:?}"
    );
    let path = app.pdf().path().to_path_buf();
    let stored = || {
        prev_store::bookmarks::BookmarkStore::load_from(
            &prev_store::bookmarks::default_path().unwrap(),
        )
        .get(&path)
        .len()
    };
    assert_eq!(stored(), 2);
    send(&mut app, P::BookmarkThisPage);
    assert_eq!(stored(), 1, "only the page on screen lost its bookmark");
    send(&mut app, P::BookmarkActions(true));
    assert!(label_bounds(&mut app, "Bookmark This Page").is_some());
    assert_eq!(prev::fl!("reading-bookmark"), "Bookmark This Page");
}

/// E3: the Assistant side panel opens below the 54-point reading bar, as
/// the Inspector does, and leaves the bar its full width; it still reaches
/// the window's right edge.
#[test]
fn ui_invariant_assistant_sits_under_the_reading_bar() {
    load_ui_fonts();
    let mut app = fixture(1100.);
    let bar_before: Vec<String> = (0..1100)
        .step_by(4)
        .flat_map(|x| fresh_click(&mut app, x as f32, 27.))
        .map(|m| format!("{m:?}"))
        .collect();
    let mut app = with_assistant(1100.);
    let bar_after: Vec<String> = (0..1100)
        .step_by(4)
        .flat_map(|x| fresh_click(&mut app, x as f32, 27.))
        .map(|m| format!("{m:?}"))
        .collect();
    assert_eq!(bar_before, bar_after, "the reading bar keeps its width and buttons");
    let title = label_bounds(&mut app, "Assistant").expect("the Assistant's title");
    assert!(title.y >= 54., "the Assistant starts below the bar: {title:?}");
    let close = assistant_close(&mut app);
    assert!(close.x > 1100. - 60., "the panel reaches the right edge: {close:?}");
    // Closing it still works from its own button.
    let sent = fresh_click(&mut app, close.x, close.y);
    let doc = app.doc();
    app.deliver(sent.into_iter().map(|m| Message::Pdf(doc, m)).collect());
    app.settle(vec![]);
    assert!(label_bounds(&mut app, "Assistant").is_none(), "Close closes the panel");
}
