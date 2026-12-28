//! Whichever page the pointer is over zooms, with no click
//! first, in every format, on either side, and nothing else moves.
use super::*;
use prev_store::settings::SplitOrientation::{Horizontal, Vertical};

fn pair(name: &'static str, mut app: App) -> (&'static str, App) {
    let first = app.doc();
    paired_pdfs::add(&mut app, "Textbook.pdf", &[(612, 792); 12]);
    app.shortcut(Action::ToggleSplitView);
    let ticket = app.window().choosing().unwrap().ticket;
    app.send(Message::Choose(ticket, paired::Choice::Tab(first)));
    finish(&mut app);
    assert!(app.window().pair().is_some(), "{name}");
    (name, app)
}

fn twice(name: &'static str, mut app: App) -> (&'static str, App) {
    show_again(&mut app);
    finish(&mut app);
    (name, app)
}

fn splits() -> Vec<(&'static str, App)> {
    load_ui_fonts();
    let book = || named_fixture(1240., "Handbook.pdf");
    let sized = |mut app: App| {
        app.frame(TITLE_BAR, Size::new(1240., 900.), false);
        finish(&mut app);
        app
    };
    vec![
        twice("one PDF twice", sized(book())),
        twice("one photo twice", sized(photo_app(1240.))),
        twice("one SVG twice", sized(svg_app(1240.))),
        pair("two PDFs", sized(book())),
        pair("PDF and photo", sized(photo_app(1240.))),
        pair("PDF and SVG", sized(svg_app(1240.))),
        pair("PDF and Markdown", sized(markdown_app(1240.))),
    ]
}

/// The two pages' scrollers, first (left or top) before second.
pub(super) fn panes(app: &mut App) -> [(Rectangle, Rectangle); 2] {
    draw_only(app, &reading_theme(false));
    let mut found: Vec<_> = (app.scrollers().into_iter())
        .filter(|(at, _, _)| at.width > 300. && at.height > 250.)
        .map(|(at, content, _)| (at, content))
        .collect();
    found.sort_by(|a, b| (a.0.x + a.0.y).total_cmp(&(b.0.x + b.0.y)));
    found.dedup_by_key(|pane| (pane.0.x as i32, pane.0.y as i32));
    found.try_into().expect("two pages")
}

fn sizes(app: &mut App) -> [f32; 2] {
    panes(app).map(|(_, content)| content.width + content.height)
}

fn point(app: &mut App, at: iced::Point) {
    mouse_at(app, at, mouse::Event::CursorMoved { position: at });
}

/// Both orientations, with the pointer resting on each page in turn. A
/// trackpad pinch zooms every page but Markdown, which has a text size.
/// Every page that fails is named, not only the first.
fn each_page(mut check: impl FnMut(&mut App, usize, bool) -> Result<(), String>) {
    let mut wrong = Vec::new();
    for (name, mut app) in splits() {
        app.prev.settings_path = Some(app._dir.path().join("settings.toml"));
        for orientation in [Vertical, Horizontal] {
            if app.prev.menu_state().split_active != Some(orientation) {
                app.shortcut(Action::SplitOrientation(orientation));
                finish(&mut app);
            }
            // The page in use is not the one tried first.
            for page in [0, 1, 0] {
                let name = format!("{name} {orientation:?} page {page}");
                let at = panes(&mut app)[page].0.center();
                let doc = app.doc();
                let here = (app.window().pair())
                    .filter(|_| app.window().companion_bounds.get().contains(at))
                    .and_then(|pair| pair.other(doc))
                    .unwrap_or(doc);
                let pinches = app.prev.markdown_mut(here).is_none();
                point(&mut app, at);
                if let Err(what) = check(&mut app, page, pinches) {
                    wrong.push(format!("{name}: {what}"));
                }
                assert_eq!(app.doc(), doc, "{name}: the page in use stays");
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Zooms in, then back out, and only `page` may change size.
fn zoomed(app: &mut App, page: usize, mut zoom: impl FnMut(&mut App, bool)) -> Result<(), String> {
    let mut step = |app: &mut App, closer: bool, times| {
        let before = sizes(app);
        for _ in 0..times {
            zoom(app, closer);
        }
        finish(app);
        let after = sizes(app);
        let moved = after[page] - before[page];
        if after[1 - page] != before[1 - page] {
            Err("the other page zoomed")
        } else if closer && moved < 8. {
            Err("does not zoom in")
        } else if !closer && moved > -8. {
            Err("does not zoom out")
        } else {
            Ok(())
        }
    };
    step(app, true, 7)?;
    step(app, false, 3)?;
    (0..4).for_each(|_| zoom(app, false));
    finish(app);
    Ok(())
}

#[test]
fn split_view_keys_zoom_the_page_under_the_pointer_without_a_click() {
    each_page(|app, page, _| {
        zoomed(app, page, |app, closer| {
            app.shortcut(if closer {
                Action::ZoomIn
            } else {
                Action::ZoomOut
            });
        })
    });
}

/// Clicks the bar's own + or −, looking for it only when it is not at `found`.
fn press_zoom(app: &mut App, closer: bool, found: &mut Option<iced::Point>) {
    let zooms = |message: &Message| match message {
        Message::Pdf(_, P::ReadingShortcut(Action::ZoomIn))
        | Message::Markdown(_, M::ZoomIn)
        | Message::Image(_, I::ZoomIn) => closer,
        Message::Pdf(_, P::ReadingShortcut(Action::ZoomOut))
        | Message::Markdown(_, M::ZoomOut)
        | Message::Image(_, I::ZoomOut) => !closer,
        _ => false,
    };
    let along = (4..app.size.width as usize).step_by(8);
    let places = along.map(|x| iced::Point::new(x as f32, 27.));
    let (at, sent) = (found.take().into_iter().chain(places))
        .find_map(|at| {
            let sent = app.mouse_click(at);
            sent.iter().any(zooms).then_some((at, sent))
        })
        .unwrap_or_else(|| panic!("no zoom button in the bar, closer {closer}"));
    *found = Some(at);
    app.deliver(sent);
    app.settle(vec![]);
}

#[test]
fn split_view_bar_buttons_zoom_the_page_last_scrolled() {
    each_page(|app, page, _| {
        // A narrower bar keeps − in its More menu.
        app.frame(TITLE_BAR, Size::new(1500., 900.), false);
        finish(app);
        let at = panes(app)[page].0.center();
        wheel_at(app, at, -30.);
        // Reaching the bar from the lower page crosses the upper one.
        point(app, iced::Point::new(at.x, 250.));
        point(app, iced::Point::new(at.x, 27.));
        let mut found = [None; 2];
        zoomed(app, page, |app, closer| {
            press_zoom(app, closer, &mut found[usize::from(closer)]);
        })
    });
}

#[test]
fn split_view_pinch_and_command_scroll_zoom_the_page_under_the_pointer() {
    if !in_own_process(
        module_path!(),
        "split_view_pinch_and_command_scroll_zoom_the_page_under_the_pointer",
    ) {
        return;
    }
    each_page(|app, page, pinches| {
        if winit::platform::pinch::zooms() != pinches {
            return Err("a pinch does not reach it".into());
        }
        let held = |m| Event::Keyboard(iced::keyboard::Event::ModifiersChanged(m));
        zoomed(app, page, |app, closer| {
            app.settle(vec![
                held(Modifiers::COMMAND),
                Event::Mouse(mouse::Event::WheelScrolled {
                    delta: mouse::ScrollDelta::Lines {
                        x: 0.,
                        y: if closer { 1. } else { -1. },
                    },
                }),
                held(Modifiers::empty()),
            ]);
        })
    });
}
mod focus;
mod select;
mod text_size;
