//! Exercise the app's real scrolling widget and Finder event path. A
//! thumbnail can be only partly visible above or below the viewport.
use super::*;
use prev::dnd::DragEvent;

const SURFACE: usize = 23377;
fn sidebar() -> App {
    let mut app = pdf_fixture_with(1000., "Field notes.pdf", |p| {
        numbered_packet(p, &[(612, 792); 16])
    });
    let id = app.id;
    app.prev.windows.get_mut(&id).unwrap().surface = Some(SURFACE);
    if app.pdf().sidebar() != Some(pdf_window::Sidebar::Thumbnails) {
        app.shortcut(Action::Thumbnails);
    }
    app.settle(vec![]);
    finish(&mut app);
    let theme = app.prev.theme.clone();
    let _ = render_app_rgba(&mut app, theme);
    app
}

fn hover(app: &mut App, y: f64) {
    app.deliver(vec![Message::External(External::Drag(
        DragEvent::Entered {
            surface: SURFACE,
            x: 111.,
            y,
            accepted: true,
        },
    ))]);
    app.settle(vec![]);
    assert!(app.pdf().sidebar_drop_gap().is_some());
    assert!(!app.pdf().has_canvas_drop_overlay());
}

fn scroll_to_next_gap(app: &mut App) {
    let first = app.pdf().sidebar_drop_gap().unwrap();
    assert!(app.pdf().wants_thumb_drag_scroll());
    for _ in 0..400 {
        app.deliver(vec![Message::ThumbDragScrollTick]);
        app.settle(vec![]);
        let gap = app.pdf().sidebar_drop_gap().unwrap();
        if gap > first {
            return;
        }
    }
    panic!("holding at the bottom never advanced the rendered list");
}

pub(super) fn picture(out: &Path) {
    let mut app = sidebar();
    hover(&mut app, 695.);
    scroll_to_next_gap(&mut app);
    let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, true, true);
    render_with_theme(&mut app, theme, out, "38-pages-scrolling-dark.png");
}

#[test]
fn pages_sidebar_visible_line_follows_a_real_scroll_and_the_file_lands_there() {
    let mut app = sidebar();
    let original = printed_numbers(&app);
    let donor = app._dir.path().join("Extra page.pdf");
    numbered_packet(&donor, &[(300, 390)]);
    let before = std::fs::read(&donor).unwrap();
    let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);
    let accent = ui::reading::accent(&theme).into_rgba8();
    hover(&mut app, 695.);
    scroll_to_next_gap(&mut app);
    let gap = app.pdf().sidebar_drop_gap().unwrap();
    let (width, height, rgba) = render_app_rgba(&mut app, theme);
    // The paper-sized line must remain visible even as a partly visible
    // sheet brings its chosen gap below the clipped scrollable.
    let brightest = (180..height as usize)
        .map(|y| {
            (24..420)
                .filter(|&x| {
                    let i = 4 * (y * width as usize + x);
                    (0..3).all(|k| rgba[i + k].abs_diff(accent[k]) < 5)
                })
                .count()
        })
        .max()
        .unwrap_or(0);
    assert!(
        brightest >= 300,
        "only {brightest} pixels in the insertion line"
    );
    assert_eq!(app.pdf().sidebar_drop_gap(), Some(gap));
    app.deliver(vec![Message::External(External::Drag(
        DragEvent::Dropped {
            surface: SURFACE,
            x: 111.,
            y: 695.,
            mime: prev::dnd::URI_LIST_MIME.into(),
            data: prev::drag::uri_list(&donor),
            action: prev::drag::Action::Copy,
        },
    ))]);
    app.settle(vec![]);
    finish(&mut app);
    let mut order = original.clone();
    order.insert(gap, 1);
    assert_eq!(printed_numbers(&app), order);
    let sizes = &app.pdf().viewer().unwrap().info.page_sizes;
    assert_eq!(sizes[gap].width, 300.);
    assert_eq!(std::fs::read(&donor).unwrap(), before);
    assert!(!app.pdf().wants_thumb_drag_scroll());
    app.shortcut(Action::Undo);
    finish(&mut app);
    assert_eq!(printed_numbers(&app), original);
}
