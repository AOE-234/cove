use super::*;
use iced::advanced::clipboard;
use iced::advanced::renderer::Headless;
use iced::{Rectangle, Vector, mouse};
use iced_runtime::user_interface::UserInterface;
use prev::pdf::layout::{MARGIN, ViewMode};
use prev::pdf::viewer::{PdfMessage, Zoom};
use prev_pdf::geometry::{Point, Rect, Size as PageSize};
use prev_store::{atomic::FileIdentity, versions::VersionStore};
use prev_test_kit::load_test_fonts;
use prev_test_kit::place::*;
mod frames;
mod wishlist_tests;

fn go_to(app: &mut App, page: usize, point: Option<Point>) {
    app.tell_pdf(PdfMessage::GoTo { page, point });
}

fn open_numbered(sizes: &[(u32, u32)]) -> App {
    App::open_pdf("numbered.pdf", |p| numbered_packet(p, sizes))
}

fn copied(app: &mut App) -> Vec<usize> {
    printed_numbers(&app.copied())
}

fn saved(app: &mut App) -> Vec<usize> {
    printed_numbers(&app.saved_and_reopened())
}

fn zoom(app: &mut App, z: Zoom) {
    app.tell_pdf(PdfMessage::Zoom(z));
}

fn delete_page(app: &mut App) {
    app.page_action(pdf_window::PageAction::Delete);
}

fn run_undo(app: &mut App) {
    let task = app.prev.shortcut(app.doc(), Action::Undo);
    app.load(task);
    app.settle(vec![]);
}

fn setup_page3(
    open: fn(&str, fn(&Path)) -> App,
    into: bool,
    sidebar: bool,
    z: Zoom,
    in_gap: bool,
) -> App {
    let mut app = open("lesson.pdf", even_pages);
    if !into {
        app.full_screen(true);
    }
    if sidebar {
        app.shortcut(Action::Thumbnails);
    }
    zoom(&mut app, z);
    go_to(&mut app, 2, Some(Point::new(0.0, 300.0)));
    let x = app.viewer().view.x;
    if x != 0.0 {
        app.tell_pdf(PdfMessage::ScrollBy { dx: -x, dy: 0.0 });
    }
    if in_gap {
        let v = app.viewer();
        let dy = v.layout.page_area(2).unwrap().y - 3.0 - v.view.y;
        app.tell_pdf(PdfMessage::ScrollBy { dx: 0.0, dy });
    }
    app
}

fn open_links_pdf() -> App {
    let mut app = App::open("links.pdf", |p| {
        std::fs::write(p, pdf_fixtures::navigation_fixture()).unwrap()
    });
    let links = iced::futures::executor::block_on(app.viewer().handle.links(0))
        .unwrap()
        .unwrap();
    app.tell_pdf(PdfMessage::LinksReady(0, links));
    app.shortcut(Action::ActualSize);
    app
}

#[test]
fn a_recent_file_pressed_before_full_screen_opens_nothing_after() {
    for change in [false, true] {
        let mut app = App::open("seed.md", |p| std::fs::write(p, "seed").unwrap());
        let files = ["student A.md", "student B.md"].map(|n| app._dir.path().join(n));
        std::fs::write(&files[0], "Alpha").unwrap();
        std::fs::write(&files[1], "Bravo wrote this one").unwrap();
        app.window_mut().active_tab_mut().content = Content::Start(start::Start::default());
        app.prev.settings.start_view = prev_store::settings::StartView::List;
        app.recent(&files);
        let list = app.scroller().0;
        let at = iced::Point::new(list.x + list.width - 50.0, list.y + 12.0);
        app.pointer = mouse::Cursor::Available(at);
        app.mouse(mouse::Event::CursorMoved { position: at });
        let pressed = app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        if change {
            app.full_screen(true);
            app.recent(&[files[1].clone(), files[0].clone()]);
            let list = app.scroller().0;
            assert!(
                list.contains(at) && at.y < list.y + 56.0,
                "over the first row"
            );
        }
        let released = app.pass(&[Event::Mouse(mouse::Event::ButtonReleased(
            mouse::Button::Left,
        ))]);
        let opened: Vec<_> = released
            .iter()
            .filter_map(|m| match m {
                Message::StartOpen(origin, path) => Some((*origin, path)),
                _ => None,
            })
            .collect();
        assert_eq!(kinds(&pressed), ["StartSearchFocus Id"]);
        if change {
            assert!(opened.is_empty() && released.is_empty(), "{released:?}");
        } else {
            assert_eq!(opened, [(app.id, &files[0])]);
            assert!(matches!(released.as_slice(), [Message::StartOpen(..)]));
        }
    }
}

#[test]
fn a_press_on_a_pdf_before_full_screen_follows_no_link_after() {
    let mut app = open_links_pdf();
    go_to(&mut app, 0, None);
    let at = iced::Point::new(500.6667, 170.66667);
    let link = |app: &mut App| {
        let (x, y) = app.in_view(at);
        app.viewer().link_at(x, y)
    };
    assert!(link(&mut app).is_none(), "blank where pressed");
    app.pointer = mouse::Cursor::Available(at);
    app.mouse(mouse::Event::CursorMoved { position: at });
    let pressed = app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    app.shortcut(Action::ToggleFullscreen);
    app.full_screen(true);
    assert!(
        matches!(
            link(&mut app),
            Some(prev_pdf::engine::LinkTarget::Page { index: 1, .. })
        ),
        "a link under the pointer now"
    );
    let page = app.viewer().current;
    let released = app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    assert_eq!(app.viewer().current, page, "{released:?}");
    assert_eq!(kinds(&pressed), ["Pdf DocId Viewer Press None"]);
    assert!(released.is_empty());
    assert_eq!(page, 0);
}

#[test]
fn input_started_before_full_screen_does_nothing_after() {
    for case in ["selection", "pan", "go to page"] {
        does_nothing_after_full_screen(case);
    }
}

#[test]
fn two_pages_targets_visible_paper_across_full_screen() {
    use pdf_window::PageAction;
    for phase in ["into full screen", "out of full screen"] {
        for action in ["rotate", "delete"] {
            let mut app = App::open("spread.pdf", twelve_pages);
            let leaving = phase == "out of full screen";
            if leaving {
                app.full_screen(true);
            }
            app.mode(ViewMode::TwoPages);
            zoom(&mut app, Zoom::ActualSize);
            go_to(&mut app, 0, None);
            app.wheel_points(800.0 * 2.0 + 60.0);
            let (shown, on_screen) = app.shown();
            let what = format!("{phase}, {action}");
            assert!(
                shown.contains(&4) && !shown.contains(&0),
                "{what}: {shown:?}"
            );
            assert!(on_screen && app.viewer().current == 4, "{what}");
            app.full_screen(!leaving);
            // Check the pair's left edge before the edit changes its width
            // and scaled margin. The scroller lands on a whole pixel.
            let offsets = offsets(&app.scrollers());
            let edge = app.viewer().layout.page_area(0).unwrap().x;
            assert!(
                offsets.len() == 1 && offsets[0].y == 0.0 && (offsets[0].x - edge).abs() <= 1.0,
                "{what}: {offsets:?} vs {edge}"
            );
            let (shown, on_screen) = app.shown();
            assert_eq!(shown, [0, 1], "{what}");
            assert!(on_screen, "{what}: target not in {shown:?}");
            assert_eq!(app.viewer().target_pages(), [0], "{what}");
            let mut wanted = app.page_sizes();
            if action == "rotate" {
                wanted[0] = (wanted[0].1, wanted[0].0);
                app.page_action(PageAction::RotateRight);
            } else {
                wanted.remove(0);
                delete_page(&mut app);
            }
            assert_eq!(app.page_sizes(), wanted, "{what}");
            assert!(app.shown().1, "{what}: target off screen after edit");
            assert_eq!(
                app.saved_and_reopened().page_sizes(),
                wanted,
                "{what}: saved"
            );
        }
    }
}

#[test]
fn tables_swapped_on_disk_start_at_their_edge_after_full_screen() {
    let block = |label: &str, columns| {
        let row = |cell: &str| format!("|{}\n", format!("{cell}|").repeat(columns));
        format!("# {label}\n\n{}{}{}\n", row(label), row("---"), row("93"))
    };
    let (a, b) = (block("A", 80), block("B", 30));
    for order in ["full screen first", "read again first", "both at once"] {
        let mut app = App::open("student.md", |p| {
            std::fs::write(p, format!("{a}{b}")).unwrap()
        });
        let blocks = |app: &mut App| -> Vec<_> {
            app.scrollers()
                .into_iter()
                .filter(|(bounds, content, _)| content.width > bounds.width + 50.0)
                .map(|(_, content, offset)| (content.width, offset.x))
                .collect()
        };
        let wide = app
            .scrollers()
            .into_iter()
            .find(|s| s.1.width > 5000.0)
            .unwrap()
            .0;
        app.pointer = mouse::Cursor::Available(iced::Point::new(wide.x + 50.0, wide.y + 5.0));
        app.settle(vec![Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: -480.0, y: 0.0 },
        })]);
        let before = blocks(&mut app);
        assert_eq!(before.len(), 2);
        assert!(before[0].0 > before[1].0 && (before[0].1, before[1].1) == (480.0, 0.0));
        if order == "full screen first" {
            app.full_screen(true);
        }
        std::fs::write(app._dir.path().join("student.md"), format!("{b}{a}")).unwrap();
        let read = app
            .prev
            .update(Message::Markdown(app.doc(), markdown::Message::FileChanged));
        app.load(read);
        if order == "read again first" {
            app.settle(vec![]);
        }
        if order != "full screen first" {
            app.full_screen(true);
        }
        let after = blocks(&mut app);
        assert_eq!(after.len(), 2);
        assert_eq!(after[0], (before[1].0, 0.0), "{order}: B first");
        assert_eq!(after[1], (before[0].0, 0.0), "{order}: A second");
    }
}

#[test]
fn full_screen_round_trip_keeps_or_resets_each_scroller() {
    for case in [
        "slideshow",
        "two pages",
        "single page",
        "a page picked in the sidebar",
        "the bottom of the document",
        "image",
        "image being marked up",
        "markdown",
        "start window",
    ] {
        check_full_screen_round_trip(case);
    }
}

#[test]
fn zoomed_and_mixed_width_pdfs_keep_their_place() {
    for (case, open_fn) in [
        ("scrolled sideways at 300%", even_pages as fn(&Path)),
        (
            "pages of different widths at 300%",
            twelve_pages as fn(&Path),
        ),
    ] {
        let mut app = App::open("packet.pdf", open_fn);
        zoom(&mut app, Zoom::To(3.0));
        go_to(&mut app, 4, Some(Point::new(120.0, 300.0)));
        assert!(app.offset().x > 0.0, "{case}: not scrolled sideways");
        let place = app.place();
        assert_eq!(place.0, 4, "{case}");
        for on in [true, false] {
            app.full_screen(on);
            let shown = app.place();
            assert_eq!(shown.0, place.0, "{case}, full screen {on}: {shown:?}");
            assert!((shown.1.y - place.1.y).abs() <= 1.0, "{case}, {on}");
            assert!(counter_in_view(&mut app), "{case}, full screen {on}");
        }
    }
}

#[test]
fn page_commands_on_mixed_widths_act_on_the_page_kept_in_view() {
    for six in [true, false] {
        for into in [true, false] {
            for action in ["rotate", "delete", "copy", "export"] {
                let what = format!("six={six}, into={into}, {action}");
                let mut app = if six {
                    App::open("packet.pdf", six_sizes)
                } else {
                    App::open("mixed-width.pdf", wide_and_narrow)
                };
                if !into {
                    app.full_screen(true);
                }
                if six {
                    zoom(&mut app, Zoom::To(3.0));
                    go_to(&mut app, 4, Some(Point::new(0.0, 300.0)));
                } else {
                    zoom(&mut app, Zoom::ActualSize);
                    go_to(&mut app, 1, Some(Point::new(1.0, 100.0)));
                    let v = app.viewer();
                    let dy = v.layout.page_area(1).unwrap().y + 240.0 - v.view.y;
                    app.tell_pdf(PdfMessage::ScrollBy { dx: 0.0, dy });
                }
                assert!(
                    offsets(&app.scrollers()).iter().any(|o| o.y > 100.0),
                    "{what}"
                );
                let place = app.place();
                let read = app.viewer().target_pages();
                assert_eq!(read, [if six { 4 } else { 1 }], "{what}");
                let kept = app.pdf().place_to_keep().is_some();
                assert_eq!(kept, six, "{what}");
                app.full_screen(into);
                assert!(counter_in_view(&mut app), "{what}: counter not in view");
                if kept {
                    let shown = app.place();
                    assert_eq!(shown.0, place.0, "{what}");
                    assert!((shown.1.y - place.1.y).abs() <= 1.0, "{what}");
                    assert_eq!(app.viewer().target_pages(), read, "{what}");
                } else {
                    assert_eq!(app.offset().y, 0.0, "{what}");
                    assert_eq!(app.viewer().target_pages(), [0], "{what}");
                }
                let target = app.viewer().target_pages().to_vec();
                let mut wanted = app.page_sizes();
                let written = match action {
                    "rotate" => {
                        let p = &mut wanted[target[0]];
                        *p = (p.1, p.0);
                        app.page_action(pdf_window::PageAction::RotateRight);
                        app.saved_and_reopened().page_sizes()
                    }
                    "delete" => {
                        wanted.remove(target[0]);
                        delete_page(&mut app);
                        app.saved_and_reopened().page_sizes()
                    }
                    "copy" => {
                        wanted = target.iter().map(|p| wanted[*p]).collect();
                        app.copied().page_sizes()
                    }
                    _ => {
                        wanted = target.iter().map(|p| wanted[*p]).collect();
                        app.exported().page_sizes()
                    }
                };
                assert_eq!(written, wanted, "{what}");
            }
        }
    }
}

#[test]
fn the_start_window_opens_the_first_listed_file_after_full_screen() {
    for case in ["filtered", "refreshed in another order", "55 points down"] {
        let mut app = App::open("seed.md", |p| std::fs::write(p, "seed").unwrap());
        app.window_mut().active_tab_mut().content = Content::Start(start::Start::default());
        app.prev.settings.start_view = prev_store::settings::StartView::List;
        app.full_screen(true);
        let mut paths: Vec<_> = (0..44)
            .map(|i| app._dir.path().join(format!("student-{i:02}.md")))
            .collect();
        for p in &paths {
            std::fs::write(p, p.file_stem().unwrap().to_string_lossy().as_bytes()).unwrap();
        }
        app.recent(&paths);
        let n = ((app.scroller().0.height + 1.0) / 57.0).ceil() as usize;
        for (i, path) in paths.iter_mut().enumerate().take(n) {
            let renamed = path.with_file_name(format!("quiz-{i:02}.md"));
            std::fs::rename(&*path, &renamed).unwrap();
            *path = renamed;
        }
        app.recent(&paths);
        if case == "55 points down" {
            app.wheel(-55.0);
        } else {
            for _ in 0..8 {
                app.wheel(-50.0);
            }
        }
        let down = app.offset().y;
        assert_eq!(
            down,
            if case == "55 points down" {
                55.0
            } else {
                400.0
            }
        );
        match case {
            "filtered" => app.send(Message::StartQuery(app.id, "quiz".into())),
            "refreshed in another order" => {
                let mut again = paths[..n].to_vec();
                again.reverse();
                app.recent(&again);
            }
            _ => {}
        }
        app.full_screen(false);
        let after = offsets(&app.scrollers());
        let focus = app.prev.focus_start(app.id, true);
        app.absorb(focus);
        app.settle(vec![]);
        let key = Key::Named(keyboard::key::Named::Enter);
        let messages = app.pass(&[Event::Keyboard(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Enter),
            location: keyboard::Location::Standard,
            repeat: false,
            text: Some("\r".into()),
            modifiers: Modifiers::empty(),
        })]);
        let opened = messages
            .iter()
            .find_map(|m| match m {
                Message::StartOpenSelected(_, _, _, start::Target { path, .. }) => {
                    Some(path.file_name().unwrap().to_owned())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("{case}: Return opened nothing"));
        assert_eq!(app.offset().y, 0.0, "{case}");
        let first = if case == "refreshed in another order" {
            n - 1
        } else {
            0
        };
        assert_eq!(opened, paths[first].file_name().unwrap(), "{case}");
        assert_eq!(after, [Vector::ZERO], "{case}");
    }
}

#[test]
fn an_image_read_again_keeps_its_scroll_position_across_full_screen() {
    fn write(path: &Path, band: u32) {
        image::RgbaImage::from_fn(540, 2600, |_, y| {
            image::Rgba(if (band..band + 75).contains(&y) {
                [13, 235, 69, 255]
            } else {
                [66, 48, 46, 255]
            })
        })
        .save(path)
        .unwrap();
    }
    fn green(app: &mut App) -> usize {
        let mut ui = UserInterface::build(
            app.prev.view(app.id),
            app.size,
            app.cache.take().unwrap_or_default(),
            &mut app.renderer,
        );
        ui.draw(
            &mut app.renderer,
            &iced::Theme::Light,
            &iced::advanced::renderer::Style::default(),
            mouse::Cursor::Unavailable,
        );
        let size = Size::new(app.size.width as u32, app.size.height as u32);
        let pixels = app.renderer.screenshot(size, 1.0, iced::Color::WHITE);
        app.cache = Some(ui.into_cache());
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|[r, g, b, _]| *g > 190 && *r < 105 && *b < 105)
            .count()
    }
    for order in ["in the same frame", "read again first", "full screen first"] {
        let store = VersionStore::default_location().unwrap();
        let mut app = App::open("scan.png", |p| {
            write(p, 130);
            store.keep(p).unwrap();
            let kept = FileIdentity::of_path(p).unwrap();
            write(p, 1510);
            let now = FileIdentity::of_path(p).unwrap();
            store.wrote(p, &kept, &now).unwrap();
        });
        let path = app._dir.path().join("scan.png");
        app.send_image(image_window::Message::ZoomTo(1.0));
        app.wheel(-350.0);
        let before = offsets(&app.scrollers());
        assert!(green(&mut app) > 1000, "{order}: band not in view");
        if order == "full screen first" {
            app.full_screen(true);
        }
        let version = store.offered(&path).pop().unwrap();
        let task = app.prev.update(Message::Image(
            app.doc(),
            image_window::Message::Revert(version),
        ));
        app.load(task);
        if order == "read again first" || order == "full screen first" {
            app.settle(vec![]);
        }
        if order != "full screen first" {
            app.full_screen(true);
        }
        assert_eq!(offsets(&app.scrollers()), before, "{order}");
        assert_eq!(green(&mut app), 0, "{order}: new band is above the view");
    }
}

#[test]
fn a_pdf_made_shorter_keeps_its_counter_in_view_after_full_screen() {
    for (shorter, page, z) in [
        ("pages deleted near the end", 10, 0.0),
        ("pages deleted partway", 5, 0.0),
        ("zoomed right out", 10, 0.25),
        ("zoomed out partway", 6, 0.5),
    ] {
        for into in [true, false] {
            let what = format!("{shorter}, into={into}");
            let mut app = App::open("lesson.pdf", even_pages);
            if !into {
                app.full_screen(true);
            }
            go_to(&mut app, page, Some(Point::new(0.0, 300.0)));
            if shorter.starts_with("pages deleted") {
                for _ in 0..4 {
                    delete_page(&mut app);
                }
                assert_eq!(app.page_sizes().len(), 8, "{what}");
            } else {
                zoom(&mut app, Zoom::To(z));
            }
            for step in ["before", "after"] {
                if step == "after" {
                    app.full_screen(into);
                }
                let (bounds, content, offset) = app.scroller();
                assert!(
                    offset.y <= (content.height - bounds.height).max(0.0) + 0.5,
                    "{what} ({step}): {offset:?} past end"
                );
            }
            let counter = app.viewer().current;
            assert!(
                counter_in_view(&mut app),
                "{what}: page {counter} outside view"
            );
            let kept = !matches!(
                (shorter, into),
                ("pages deleted near the end", _) | ("zoomed right out", false)
            );
            assert_eq!(counter, if kept { page } else { 0 }, "{what}");
            if kept {
                assert!(app.offset().y > 0.0, "{what}");
            } else {
                assert_eq!(offsets(&app.scrollers()), [Vector::ZERO], "{what}");
            }
        }
    }
}

#[test]
fn only_the_pages_keep_their_place_with_the_sidebar_open() {
    for into in [true, false] {
        let what = format!("into full screen {into}");
        let mut app = App::open("lesson.pdf", even_pages);
        if !into {
            app.full_screen(true);
        }
        app.shortcut(Action::Thumbnails);
        go_to(&mut app, 6, Some(Point::new(0.0, 300.0)));
        let pages = |scrollers: &[(Rectangle, Rectangle, Vector)]| {
            (0..scrollers.len())
                .max_by(|a, b| scrollers[*a].1.area().total_cmp(&scrollers[*b].1.area()))
                .unwrap()
        };
        let scrollers = app.scrollers();
        let (index, sidebar) = scrollers
            .iter()
            .enumerate()
            .filter(|(i, s)| *i != pages(&scrollers) && s.1.height > s.0.height + 400.0)
            .min_by(|a, b| a.1.0.x.total_cmp(&b.1.0.x))
            .map(|(i, s)| (i, s.0))
            .expect("the page sidebar");
        let before_sidebar = scrollers[index].2.y;
        app.pointer = mouse::Cursor::Available(sidebar.center());
        app.settle(vec![Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0.0, y: -250.0 },
        })]);
        app.pointer = mouse::Cursor::Unavailable;
        let before = app.scrollers();
        assert!((before[index].2.y - before_sidebar).abs() > 100.0, "{what}");
        assert!(before[pages(&before)].2.y > 100.0, "{what}");
        let place = app.place();
        app.full_screen(into);
        let after = app.scrollers();
        let main = pages(&after);
        assert_eq!(
            (main, after.len()),
            (pages(&before), before.len()),
            "{what}"
        );
        let others: Vec<_> = after
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != main)
            .map(|(_, s)| s.2)
            .collect();
        assert_eq!(others, [Vector::ZERO], "{what}");
        let shown = app.place();
        assert_eq!(shown.0, place.0, "{what}");
        assert!((shown.1.y - place.1.y).abs() <= 1.0, "{what}");
        assert!(counter_in_view(&mut app), "{what}");
    }
}

#[test]
fn reading_place_across_title_and_size_events() {
    for z in [
        Zoom::FitWidth,
        Zoom::FitPage,
        Zoom::ActualSize,
        Zoom::To(3.0),
    ] {
        for into in [true, false] {
            for in_gap in [false, true] {
                for sidebar in [false, true] {
                    let what = format!("{z:?}, into={into}, gap={in_gap}, sidebar={sidebar}");
                    for order in ["together", "strip first", "size first"] {
                        let mut app = setup_page3(App::open_pdf, into, sidebar, z, in_gap);
                        assert!(app.offset().y > 100.0, "{what}");
                        let size = if into { FULL_SCREEN } else { WINDOW };
                        app.transition_preserving_place(into, size, order);
                        assert!(counter_in_view(&mut app), "{what}, {order}");
                    }
                }
            }
        }
    }
}

#[test]
fn only_the_reading_pdf_may_keep_its_place() {
    let picture = |p: &Path| ImageFixture::rgba(p, 3000, 4000, [200, 120, 40, 255]);
    let mut owners = App::open("lesson.pdf", even_pages);
    go_to(&mut owners, 2, Some(Point::new(0.0, 300.0)));
    assert!(
        keep_scrolling(owners.window()).is_some(),
        "the owner's case"
    );
    let mut marked = App::open("scan.png", picture);
    let task = marked.prev.update(Message::Image(
        marked.doc(),
        image_window::Message::ToggleMarkup,
    ));
    marked.load(task);
    marked.settle(vec![]);
    let mut start = App::open("seed.md", |p| std::fs::write(p, "seed").unwrap());
    start_with_forty(&mut start);
    let with_mode = |m| {
        let mut a = App::open("lesson.pdf", even_pages);
        a.mode(m);
        a
    };
    for (kind, app) in [
        ("two pages", with_mode(ViewMode::TwoPages)),
        ("single page", with_mode(ViewMode::SinglePage)),
        ("image", App::open("scan.png", picture)),
        ("image being marked up", marked),
        ("markdown", App::open("essay.md", essay_with_code)),
        ("start window", start),
    ] {
        for window in app.prev.windows.values() {
            assert_eq!(keep_scrolling(window), None, "{kind}");
        }
    }
}

#[test]
fn reading_place_commands_after_resize_even_pages() {
    check_resize_commands(705, &[(612, 792); 10], 2);
}

#[test]
fn reading_place_commands_after_resize_tall_page() {
    check_resize_commands(900, &TALL_THIRD, 2);
}

#[test]
fn reading_place_commands_after_resize_mixed_pages() {
    check_resize_commands(
        520,
        &[1200, 600, 600, 600, 600, 540, 580, 600, 600, 600, 600, 600].map(|h| (600, h)),
        5,
    );
}

macro_rules! sliver_commands {
    ($($name:ident: $enter:expr, $order:expr;)*) => {$(
        #[test]
        fn $name() {
            check_sliver_commands($enter, $order);
        }
    )*};
}
sliver_commands! {
    reading_place_commands_entering_together: true, "together";
    reading_place_commands_entering_strip_first: true, "strip first";
    reading_place_commands_entering_size_first: true, "size first";
    reading_place_commands_leaving_together: false, "together";
    reading_place_commands_leaving_strip_first: false, "strip first";
    reading_place_commands_leaving_size_first: false, "size first";
}

#[test]
fn reading_place_commands_after_scrolling_off_a_sliver() {
    let mut app = sliver_transition(true, "together");
    app.wheel(-4.0);
    assert_eq!(app.offset().y, MARGIN + 1493.0);
    delete_page(&mut app);
    assert_eq!(saved(&mut app), [2, 3]);
}

#[test]
fn reading_place_navigation_zoom_and_clamping() {
    // 1. Horizontal offset actually shown across fullscreen
    let mut app = App::open_pdf("lesson.pdf", even_pages);
    app.full_screen(true);
    zoom(&mut app, Zoom::To(1.5));
    app.pending.push(Box::new(ScrollEach::new(2300.0, 0.0)));
    app.settle(vec![]);
    let before = app.place();
    assert_eq!(app.offset(), Vector::new(0.0, 2300.0));
    app.full_screen(false);
    let after = app.place();
    assert_eq!(after.0, before.0);
    assert!((after.1.y - before.1.y).abs() <= 1.0 && app.offset().x == 0.0);

    // 2. Explicit navigation through short pages
    let mut app = App::open_pdf("short.pdf", |p| pages_of(p, &[(600.0, 25.0); 8]));
    go_to(&mut app, 2, None);
    let offset = app.offset();
    for page in 2..5 {
        app.tell_pdf(PdfMessage::ScrollBy { dx: 0.0, dy: 100.0 });
        assert_eq!(app.offset(), offset);
        assert_eq!(app.viewer().current, page);
        app.tell_pdf(PdfMessage::NextPage);
        assert_eq!(app.viewer().current, page + 1);
    }

    // 3. Zoom/mode change at the end
    let mut app = open_numbered(&[(600, 800); 5]);
    go_to(&mut app, 4, None);
    zoom(&mut app, Zoom::To(0.1));
    assert!(app.shown().0.contains(&4) && copied(&mut app) == [5]);
    app.mode(ViewMode::SinglePage);
    go_to(&mut app, 4, None);
    app.mode(ViewMode::Continuous);
    assert!(app.shown().0.contains(&4) && copied(&mut app) == [5]);

    // 4. Repeated ActualSize on short tail pages
    let mut app = open_numbered(&[(600, 810), (600, 180), (600, 180)]);
    app.shortcut(Action::ActualSize);
    app.enter_page_number(3);
    let before = app.scroller();
    app.shortcut(Action::ActualSize);
    assert_eq!(app.scroller(), before);
    assert_eq!(copied(&mut app), [3]);
    app.shortcut(Action::PreviousPage);
    assert_eq!(copied(&mut app), [2]);
    app.enter_page_number(3);
    app.shortcut(Action::ActualSize);
    delete_page(&mut app);
    assert_eq!(saved(&mut app), [1, 2]);

    // 5. ZoomIn/ZoomOut at last letter page
    let mut app = open_numbered(&[(612, 792); 10]);
    for action in [Action::ZoomIn, Action::ZoomOut] {
        zoom(&mut app, Zoom::To(0.25));
        app.enter_page_number(10);
        app.shortcut(action);
        assert_eq!(copied(&mut app), [10], "{action:?}");
    }

    // 6. Visit each short page with viewport reports
    let mut app = open_numbered(&[(600, 85); 8]);
    app.shortcut(Action::ActualSize);
    app.enter_page_number(1);
    for (action, page) in (2..=8)
        .map(|p| (Action::NextPage, p))
        .chain((1..8).rev().map(|p| (Action::PreviousPage, p)))
    {
        app.shortcut(action);
        app.report_viewport();
        assert_eq!(copied(&mut app), [page], "{action:?}");
    }
}

#[test]
fn reading_place_chosen_among_five_visible_and_short_before_tall() {
    for change in ["zoom out", "mode", "apply redactions", "undo"] {
        let mut app = open_numbered(&[(600, 800); 5]);
        zoom(&mut app, Zoom::To(0.1));
        if change == "undo" {
            app.page_action(pdf_window::PageAction::RotateRight);
        }
        app.enter_page_number(1);
        for _ in 1..5 {
            app.shortcut(Action::NextPage);
        }
        assert_eq!(app.shown(), ((0..5).collect(), true));
        match change {
            "zoom out" => app.shortcut(Action::ZoomOut),
            "mode" => {
                app.mode(ViewMode::SinglePage);
                app.mode(ViewMode::Continuous);
            }
            "apply redactions" => {
                let task = app.prev.update(Message::Pdf(
                    app.doc(),
                    pdf_window::Message::ApplyRedactions,
                ));
                app.load(task);
                app.settle(vec![]);
            }
            _ => {
                run_undo(&mut app);
                assert_eq!(app.page_sizes()[0], (600, 800));
            }
        }
        assert_eq!(copied(&mut app), [5], "{change}");
    }

    for command in ["go to", "link", "back", "forward", "search"] {
        let mut app = open_numbered(&MIXED_HEIGHTS);
        app.frame(TITLE_BAR, Size::new(900.0, 982.0), false);
        app.shortcut(Action::ActualSize);
        match command {
            "go to" => app.enter_page_number(2),
            "link" => app.tell_pdf(PdfMessage::FollowLink(prev_pdf::engine::LinkTarget::Page {
                index: 1,
                point: None,
            })),
            "back" => {
                app.enter_page_number(2);
                app.enter_page_number(4);
                app.shortcut(Action::Back);
            }
            "forward" => {
                app.enter_page_number(2);
                app.shortcut(Action::Back);
                app.shortcut(Action::Forward);
            }
            _ => {
                app.enter_page_number(4);
                find_text(&mut app, "2");
                app.assert_active_match(1);
            }
        }
        assert_eq!(copied(&mut app), [2], "{command}");
        app.wheel(-4.0);
        let expected = if matches!(command, "link" | "search") {
            2
        } else {
            3
        };
        assert_eq!(copied(&mut app), [expected], "{command} then wheel");
    }
}

#[test]
fn reading_place_delete_undo_and_exact_zoom_anchors() {
    // Clamps after deleting the last anchor
    let mut app = open_numbered(&[(600, 600), (600, 600), (600, 1600)]);
    app.shortcut(Action::ActualSize);
    app.wheel(-30000.0);
    assert_eq!(app.place().0, 2);
    let before = app.offset().y;
    let task = app.prev.update(Message::Pdf(
        app.doc(),
        pdf_window::Message::PageAction(pdf_window::PageAction::Delete),
    ));
    app.load(task);
    let model_y = app.viewer().view.y;
    app.settle(vec![]);
    let (bounds, content, at) = app.scroller();
    assert!(at.y < before && (model_y - at.y).abs() <= 0.5);
    assert_eq!(at.y, (content.height - bounds.height).round());
    assert!((app.viewer().view.y - at.y).abs() <= 0.5);
    assert_eq!(copied(&mut app), [2]);
    assert_eq!(saved(&mut app), [1, 2]);

    // Zoom over a wheel position
    let mut app = open_numbered(&[(612, 792); 4]);
    app.shortcut(Action::ActualSize);
    app.original_window_canvas();
    app.wheel_to(MARGIN + 774.0);
    assert_eq!(copied(&mut app), [2]);
    zoom(
        &mut app,
        Zoom::By {
            factor: 2.11,
            anchor: (450.0, 2.0),
        },
    );
    let (bounds, _, at) = app.scroller();
    let overlap = at.y + bounds.height - app.viewer().layout.page_area(1).unwrap().y;
    let top_gap = |width: f32| MARGIN * width / (892. * 0.95);
    // The offset rounds to a whole point. The scaled paper edge does not.
    let top = top_gap(816. * 2.11);
    let expected = (top + 776. * 2.11 - 2.).round() + bounds.height - (top + 1056. * 2.11 + 12.);
    assert!((overlap - expected).abs() < 0.01, "{overlap} vs {expected}");
    assert_eq!(copied(&mut app), [1]);

    // Undo renumbers the chosen page
    let mut app = open_numbered(&[(600, 600); 5]);
    zoom(&mut app, Zoom::To(0.1));
    app.enter_page_number(1);
    app.page_action(pdf_window::PageAction::InsertBlank);
    app.enter_page_number(4);
    assert_eq!(copied(&mut app), [3]);
    run_undo(&mut app);
    assert_eq!(printed_numbers(&app), [1, 2, 3, 4, 5]);
    app.report_viewport();
    assert_eq!(copied(&mut app), [3]);

    // Zoom with no rounding report
    let mut app = open_numbered(&[(600, 1500), (600, 240), (600, 800)]);
    app.shortcut(Action::ActualSize);
    app.wheel_to(MARGIN + 1664.0);
    assert_eq!(copied(&mut app), [1]);
    let bounds = app.scroller().0;
    app.pointer = mouse::Cursor::Available(iced::Point::new(bounds.x + 450.0, bounds.y + 600.0));
    app.settle(vec![
        Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::LOGO)),
        Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Lines {
                x: 0.0,
                y: 2.0_f32.log(1.1),
            },
        }),
    ]);
    assert_eq!(app.viewer().layout.zoom, 2.0);
    // The pointer starts tracking at fit width. With the scaled margins,
    // the whole column grows from the 892 px pane (900 less the 8 px rail)
    // to the zoomed paper width divided by the default 95% fill.
    let anchored_x = |paper_width: f32| (450.0 * (paper_width / 0.95) / 892.0 - 450.0).round();
    assert_eq!(
        app.offset(),
        Vector::new(anchored_x(1600.0), (top_gap(1600.) + 3916.).round())
    );
    assert_eq!(copied(&mut app), [2]);

    // Clamped Page Down keeps choice for zoom
    let mut app = open_numbered(&[(600, 812), (600, 180), (600, 180)]);
    app.original_window_canvas();
    app.shortcut(Action::ActualSize);
    app.enter_page_number(2);
    let before = app.offset();
    app.tell_pdf(PdfMessage::ScrollBy { dx: 0.0, dy: 616.0 });
    assert_eq!(before.y, MARGIN + 987.0);
    assert_eq!(app.offset(), before);
    zoom(
        &mut app,
        Zoom::By {
            factor: 1.5,
            anchor: (450.0, 600.0),
        },
    );
    assert_eq!(
        app.offset(),
        Vector::new(anchored_x(1200.0), (top_gap(1200.) + 1768.).round())
    );
    assert_eq!(copied(&mut app), [2]);
}

#[test]
fn round_three_keyboard_edge_scroll_and_resizes() {
    use keyboard::key::Named::*;
    use prev::pdf::{markup::Tool, viewer::editing::EditMessage};

    // Thumbnail released by keyboard scrolling
    let mut app = open_numbered(&MIXED_HEIGHTS);
    app.shortcut(Action::ActualSize);
    choose_thumbnail(&mut app, 1);
    // Opening the sidebar narrows the pane past fit. Start at page two.
    let page_two = app.viewer().layout.page_area(1).unwrap().y.round();
    assert_eq!(app.offset().y, page_two);
    app.wheel(-4.0);
    assert_eq!(app.offset().y, page_two + 4.);
    assert_eq!(app.viewer().current, 1);
    assert_eq!(
        app.viewer()
            .selected_pages
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        [1]
    );
    assert_eq!(copied(&mut app), [2]);
    for _ in 0..4 {
        press_key(&mut app, ArrowDown);
    }
    assert_eq!(app.offset().y, page_two + 196.);
    assert_eq!(app.shown().0, [2]);
    assert!(app.viewer().selected_pages.is_empty() && copied(&mut app) == [3]);
    app.wheel(-1.0);
    assert!(app.viewer().selected_pages.is_empty() && copied(&mut app) == [3]);

    // Exact keyboard scrolling (ArrowDown, ArrowUp, PageDown)
    let mut app = actual_size_at_two(&[(600, 601), (600, 85), (600, 550), (600, 800), (600, 650)]);
    for _ in 0..4 {
        press_key(&mut app, ArrowDown);
    }
    assert_eq!(app.offset().y, MARGIN + 1005.0);
    assert_eq!(app.shown().0, [2]);
    delete_page(&mut app);
    assert_eq!(saved(&mut app), [1, 2, 4, 5]);

    let mut app = actual_size_at_two(&MIXED_HEIGHTS);
    app.wheel(-4.0);
    for _ in 0..11 {
        press_key(&mut app, ArrowUp);
    }
    assert_eq!(app.offset().y, MARGIN + 289.0);
    assert_eq!(copied(&mut app), [1]);

    let wide = [(800, 601), (800, 85), (800, 420), (800, 800), (800, 650)];
    let mut app = actual_size_at_two(&wide);
    app.resize_canvas(900.0, 684.0);
    let before = app.offset().y;
    press_key(&mut app, PageDown);
    assert_eq!(app.offset().y - before, 540.0);
    assert_eq!(copied(&mut app), [4]);

    // Edge scroll during Area drag
    let mut app = actual_size_at_two(&wide);
    app.send_pdf(pdf_window::Message::Edit(EditMessage::SetTool(Tool::Area)));
    let (top, height) = (app.offset().y, app.scroller().0.height);
    app.tell_pdf(PdfMessage::Press {
        x: 80.0,
        y: top + 35.0,
        clicks: 1,
        link: None,
    });
    app.tell_pdf(PdfMessage::Drag {
        x: 180.0,
        y: top + height + 80.0,
    });
    for _ in 0..16 {
        app.tell_pdf(PdfMessage::EdgeScroll);
    }
    let end = app.offset().y;
    assert_eq!(end - top, 192.0);
    app.tell_pdf(PdfMessage::Release {
        x: 180.0,
        y: end + height + 80.0,
    });
    assert_eq!(copied(&mut app), [3]);

    // FitPage & cosmetic resizes
    let mut app = actual_size_at_two(&MIXED_HEIGHTS);
    app.wheel(-4.0);
    zoom(&mut app, Zoom::FitPage);
    let z = app.viewer().layout.zoom;
    assert!((0.24..0.25).contains(&z));
    for width in [901.0, 910.0, 900.0] {
        app.resize_canvas(width, 700.0);
        assert_eq!(app.viewer().layout.zoom, z);
        assert_eq!(copied(&mut app), [3]);
    }

    let mut app = actual_size_at_two(&MIXED_HEIGHTS);
    for (w, h) in [(901.0, 700.0), (901.0, 701.0)] {
        app.resize_canvas(w, h);
        assert_eq!(copied(&mut app), [2]);
    }
    app.shortcut(Action::Thumbnails);
    assert_eq!(copied(&mut app), [2]);
}

#[test]
fn round_three_search_insert_assistant_and_destinations() {
    // Visible search & wrap
    let mut app = actual_size_at_two(&[(600, 601), (600, 85), (600, 350), (600, 800), (600, 650)]);
    let before = app.offset();
    find_text(&mut app, "3");
    for action in [None, Some(Action::FindNext), Some(Action::FindPrevious)] {
        if let Some(a) = action {
            app.enter_page_number(2);
            app.shortcut(a);
        }
        assert_eq!(app.offset(), before);
        app.assert_active_match(2);
        assert_eq!(copied(&mut app), [3]);
    }

    // Inserted pages highlight result and target landing sheet
    let mut app = open_numbered(&[(612, 792); 3]);
    let path = app._dir.path().join("insert.pdf");
    numbered_packet(&path, &[(600, 900); 3]);
    let task = app.prev.update(Message::Pdf(
        app.doc(),
        pdf_window::Message::InsertChosen(Ok(vec![path])),
    ));
    app.wait_for_load(task, "the pages never came", &|app| {
        app.viewer().page_count() == 6 && app.prev.save_state(app.doc()) == SaveState::Saved
    });
    app.settle(vec![]);
    assert_eq!(
        (app.viewer().page_count(), app.viewer().target_pages()),
        (6, vec![1])
    );
    assert!(app.shown().1);
    app.shortcut(Action::ActualSize);
    app.wheel(-20_000.0);
    assert_eq!(app.viewer().target_pages(), [5]);
    delete_page(&mut app);
    assert_eq!(saved(&mut app), [1, 1, 2, 3, 2]);

    // Search clamped to top
    let mut app = open_numbered(&[(612, 85), (612, 792), (612, 792), (612, 792), (612, 792)]);
    app.enter_page_number(5);
    find_text(&mut app, "1");
    assert_eq!(app.offset().y, 0.0);
    assert_eq!(copied(&mut app), [1]);

    // Assistant reads counter
    let mut app = actual_size_at_two(&MIXED_HEIGHTS);
    for selected in [false, true] {
        if selected {
            choose_thumbnail(&mut app, 1);
        }
        assert_eq!(
            tools::view_note(&app.prev, app.doc()).as_deref(),
            Some("Page 2 of 4 is in view.")
        );
        assert_eq!(read_tool(&mut app, "current_view")["page"], 2);
        let page = read_tool(&mut app, "page_text");
        assert_eq!(
            (&page["page"], &page["lines"][0]["text"]),
            (&serde_json::json!(2), &serde_json::json!("2"))
        );
        assert_eq!(copied(&mut app), [2]);
    }

    // Tab reveals a visible field without moving the document.
    let mut app = open_with_field(&MIXED_HEIGHTS, 2, 25..40);
    app.original_window_canvas();
    app.shortcut(Action::ActualSize);
    app.enter_page_number(2);
    let before = app.offset();
    tab_to_field(&mut app);
    assert_eq!(app.offset(), before);
    assert_eq!(copied(&mut app), [3]);

    let mut app = actual_size_at_two(&MIXED_HEIGHTS);
    app.tell_pdf(PdfMessage::Show {
        page: 1,
        point: Point::new(100.0, 600.0),
        fit: None,
    });
    assert_eq!(app.offset().y, MARGIN + 1305.0);
    assert_eq!(app.shown(), (vec![2], true));
    assert_eq!(copied(&mut app), [3]);

    let mut app = open_numbered(&[(600, 810), (600, 180), (600, 180)]);
    app.original_window_canvas();
    app.shortcut(Action::ActualSize);
    app.enter_page_number(3);
    app.enter_page_number(1);
    app.resize_canvas(900.0, 380.0);
    app.shortcut(Action::Back);
    assert_eq!(app.offset().y, MARGIN + 984.0);
    assert_eq!(app.shown(), (vec![0, 1], true));
    assert_eq!(copied(&mut app), [2]);
}

#[test]
fn round_three_slivers_deselection_deletes_and_ends() {
    // Zoom drops a sliver
    let packet = [(600, 800), (600, 85), (600, 300), (600, 800)];
    let remaining = |app: &mut App| {
        let y = app.offset().y;
        app.viewer().layout.page_area(1).unwrap().bottom() - y
    };
    let mut app = actual_size_at_two(&packet);
    go_to(&mut app, 1, Some(Point::new(0.0, -12.0)));
    zoom(&mut app, Zoom::To(1.771));
    let sliver = remaining(&mut app);
    assert!((0.0..1.0).contains(&sliver), "{sliver}");
    assert_eq!(copied(&mut app), [3]);

    let mut app = actual_size_at_two(&packet);
    go_to(&mut app, 1, Some(Point::new(0.0, -12.0)));
    for (overlap, expected) in [(88.0, 2), (36.0, 3)] {
        app.shortcut(Action::ZoomIn);
        assert!((remaining(&mut app) - overlap).abs() < 1.5);
        assert_eq!(copied(&mut app), [expected]);
    }

    // Deselection settles immediately
    let mut app = open_numbered(&TALL_FIRST);
    app.shortcut(Action::ActualSize);
    choose_thumbnail(&mut app, 2);
    assert_eq!(copied(&mut app), [3]);
    let v = app.viewer();
    let target = (v.layout.page_area(1).unwrap().y - v.view.height + 4.0).round();
    let dist = app.offset().y - target;
    app.wheel(dist);
    assert_eq!(app.offset().y, target);
    let v = app.viewer();
    assert_eq!(v.layout.visible_pages(&v.view).first(), Some(&1));
    assert!(v.selected_pages.is_empty() && copied(&mut app) == [1]);

    // Ordinary zoom out past a sliver
    let mut app = open_numbered(&[(600, 1496), (600, 200), (600, 800)]);
    app.original_window_canvas();
    app.shortcut(Action::ActualSize);
    app.wheel_to(MARGIN + 1317.0);
    app.shortcut(Action::ZoomOut);
    let v = app.viewer();
    let sliver = v.view.bottom() - v.layout.page_area(1).unwrap().y;
    assert!((0.0..1.0).contains(&sliver) && copied(&mut app) == [1]);

    // Visible mark on a sliver
    let mut app = open_with_field(&[(600, 601), (600, 1802)], 0, 550..560);
    app.shortcut(Action::ActualSize);
    let end = app.viewer().layout.page_area(0).unwrap().bottom();
    app.wheel_to((end - 116.0).round());
    let before = app.offset();
    find_text(&mut app, "1");
    assert_eq!(app.offset(), before);
    app.assert_active_match(0);
    assert_eq!(copied(&mut app), [1]);
    app.pointer = mouse::Cursor::Available(iced::Point::new(450.0, 300.0));
    let raw_wheel = |app: &mut App, dy| {
        let msgs = app.pass(&[Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0.0, y: dy },
        })]);
        app.deliver(msgs);
    };
    raw_wheel(&mut app, -16.25);
    assert!((app.viewer().view.y - before.y - 16.25).abs() < 0.01);
    assert_eq!(app.viewer().target_pages(), [0]);
    raw_wheel(&mut app, -160.0);
    assert_eq!(app.shown(), (vec![1], true));
    app.wheel_to(before.y);
    tab_to_field(&mut app);
    assert_eq!(app.offset(), before);
    assert_eq!(copied(&mut app), [2]);

    // Second delete after removing current
    let sizes = [(600, 600), (600, 1800), (600, 180), (600, 1000), (600, 600)];
    for offset in [234.0, 100.0] {
        let mut app = actual_size_at_two(&sizes);
        let start = app.viewer().layout.page_area(1).unwrap().y;
        app.wheel_to((start + offset).round());
        assert_eq!(copied(&mut app), [2]);
        delete_page(&mut app);
        let v = app.viewer();
        let rem = v.layout.page_area(1).unwrap().bottom() - v.view.y;
        assert!((rem - (240.0 - offset)).abs() < 1.0 && copied(&mut app) == [4]);
        delete_page(&mut app);
        assert_eq!(saved(&mut app), [1, 3, 5]);
    }

    // Reading line at document ends and gap
    for (heights, bottom) in [([1800, 200], true), ([200, 1800], false)] {
        let mut app = open_numbered(&heights.map(|h| (600, h)));
        app.shortcut(Action::ActualSize);
        app.wheel(-10000.0);
        if bottom {
            app.enter_page_number(2);
            app.wheel(1.0);
            assert_eq!(copied(&mut app), [2]);
        } else {
            app.wheel(10000.0);
            assert_eq!(copied(&mut app), [1]);
        }
    }
    let mut app = open_numbered(&[(612, 792); 2]);
    app.original_window_canvas();
    app.shortcut(Action::ActualSize);
    app.wheel_to(MARGIN + 754.0);
    assert_eq!(copied(&mut app), [1]);
    app.wheel(-1.0);
    assert_eq!(copied(&mut app), [2]);
}

#[test]
fn sidebar_toggle_saves_post_resize_fit_width_zoom() {
    use pdf_window::Sidebar;
    use prev_store::places::SavedSidebar;
    let mut app = App::open("links.pdf", |p| {
        std::fs::write(p, pdf_fixtures::navigation_fixture()).unwrap()
    });
    app.prev.places = prev_store::places::Places::new(Some(app._dir.path().join("places.toml")));
    let (path, doc) = (app.pdf().path().to_path_buf(), app.doc());
    app.settle(vec![]);

    let mut zooms = Vec::new();
    for (sidebar, expected) in [
        (Some(Sidebar::Thumbnails), Some(SavedSidebar::Thumbnails)),
        (Some(Sidebar::Bookmarks), Some(SavedSidebar::Bookmarks)),
        (None, None),
    ] {
        app.send_pdf(pdf_window::Message::ShowSidebar(sidebar));
        let shown = app.viewer().layout.zoom;
        app.prev.flush_place(doc, &path);
        let saved = app.prev.places.get(&path).expect("saved place");
        assert_eq!(saved.sidebar, expected);
        assert!(
            (shown - saved.zoom).abs() < 0.001,
            "{sidebar:?}: saved stale zoom {:.4} vs {shown:.4}",
            saved.zoom
        );
        zooms.push(shown);
    }
    assert!(
        (zooms[2] - zooms[0]).abs() > 0.05,
        "Fit Width zoom must change across sidebar toggle ({:.4} vs {:.4})",
        zooms[0],
        zooms[2]
    );
}

#[test]
fn background_tab_switch_syncs_window_focus_for_force_click() {
    fn find_link(app: &mut App) -> iced::Point {
        for y in (100..760).step_by(3) {
            for x in (40..1100).step_by(6) {
                let p = iced::Point::new(x as f32, y as f32);
                let (vx, vy) = app.in_view(p);
                if app.viewer().link_at(vx, vy).is_some() {
                    return p;
                }
            }
        }
        panic!("no link on screen");
    }
    fn try_force_peek(app: &mut App) -> bool {
        let force = mouse::Button::Other(winit::platform::force_click::BUTTON);
        go_to(app, 0, None);
        let at = find_link(app);
        app.pointer = mouse::Cursor::Available(at);
        app.mouse(mouse::Event::CursorMoved { position: at });
        let got = app.mouse(mouse::Event::ButtonPressed(force));
        app.mouse(mouse::Event::ButtonReleased(force));
        app.tell_pdf(PdfMessage::Unpeek);
        kinds(&got).iter().any(|k| k.contains("Peek"))
    }

    let mut app = open_links_pdf();
    let first = app.doc();
    assert!(try_force_peek(&mut app), "baseline Force Click must peek");

    app.settle(vec![Event::Window(iced::window::Event::Unfocused)]);
    let other = app._dir.path().join("other.pdf");
    std::fs::write(&other, pdf_fixtures::navigation_fixture()).unwrap();
    let (second, task) = app
        .prev
        .open_file_in(other, Ok(Some(FileKind::Pdf)), Some(app.id));
    app.absorb(task);
    app.send(Message::Strip(app.id, tabs::StripMessage::Select(second)));
    assert_eq!(app.doc(), second);
    app.settle(vec![Event::Window(iced::window::Event::Focused)]);
    app.send(Message::Strip(app.id, tabs::StripMessage::Select(first)));
    assert_eq!(app.doc(), first);
    assert!(try_force_peek(&mut app));

    app.send(Message::Strip(app.id, tabs::StripMessage::Select(second)));
    app.settle(vec![Event::Window(iced::window::Event::Unfocused)]);
    app.send(Message::Strip(app.id, tabs::StripMessage::Select(first)));
    assert!(!try_force_peek(&mut app));
    app.settle(vec![Event::Window(iced::window::Event::Focused)]);
    assert!(try_force_peek(&mut app));
}

mod display_pacing {
    use super::*;
    use std::time::{Duration, Instant};
    use winit::dpi::PhysicalPosition;
    use winit::event::{DeviceId, MacScrollSample, MouseScrollDelta, TouchPhase, WindowEvent};
    use winit::platform::macos::pacing::{ScrollQueue, ordered_groups};

    fn wheel(x: f64, dy: f64, phase: TouchPhase) -> MacScrollSample {
        let device_id = DeviceId::dummy();
        let delta = MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, dy));
        MacScrollSample {
            received: Instant::now(),
            delta,
            magnification: None,
            touch_phase: 4,
            momentum_phase: 0,
            allows_command_zoom: true,
            events: vec![
                WindowEvent::CursorMoved {
                    device_id,
                    position: PhysicalPosition::new(x, 300.0),
                },
                WindowEvent::MouseWheel {
                    device_id,
                    delta,
                    phase,
                },
            ],
        }
    }

    fn convert_group(app: &mut App, group: impl IntoIterator<Item = WindowEvent>) -> Vec<Event> {
        let mut inputs = Vec::new();
        for event in group {
            if let Some(input) = iced_winit::conversion::window_event(
                event,
                1.0,
                winit::keyboard::ModifiersState::empty(),
            ) {
                if let Event::Mouse(mouse::Event::CursorMoved { position }) = input {
                    app.pointer = mouse::Cursor::Available(position);
                }
                inputs.push(input);
            }
        }
        inputs
    }

    #[test]
    fn phases_anchors_and_pinch_twins_keep_native_order() {
        let mut queue = ScrollQueue::default();
        let mut samples = vec![
            wheel(100.0, -1.0, TouchPhase::Started),
            wheel(100.0, 2.0, TouchPhase::Moved),
        ];
        samples[0].touch_phase = 1;
        samples[1].touch_phase = 0;
        samples[1].momentum_phase = 4;
        let mut pinch = wheel(240.0, 3.0, TouchPhase::Moved);
        pinch.magnification = Some(0.1);
        let held = winit::event::Modifiers::default();
        let command = winit::event::Modifiers::from(winit::keyboard::ModifiersState::SUPER);
        pinch.events.splice(
            1..1,
            [
                WindowEvent::PinchGesture {
                    device_id: DeviceId::dummy(),
                    delta: 0.1,
                    phase: TouchPhase::Moved,
                },
                WindowEvent::ModifiersChanged(command),
            ],
        );
        pinch.events.push(WindowEvent::ModifiersChanged(held));
        samples.push(pinch);
        samples.push(wheel(240.0, 0.0, TouchPhase::Ended));
        for s in samples.clone() {
            queue.push(s);
        }
        let pending = queue.drain();
        assert_eq!(pending, samples);
        assert!(queue.drain().is_empty());
        let groups = ordered_groups(pending);
        assert_eq!((groups.len(), groups[0].len(), groups[1].len()), (3, 2, 2));
        assert_eq!(groups[2].iter().filter(|i| !i.broadcast).count(), 2);
        let events: Vec<_> = groups.into_iter().flatten().map(|i| i.event).collect();
        assert_eq!(
            events,
            samples
                .into_iter()
                .flat_map(|s| s.events)
                .collect::<Vec<_>>()
        );
        let wheel_count = events
            .into_iter()
            .filter_map(|e| {
                iced_winit::conversion::window_event(
                    e,
                    1.0,
                    winit::keyboard::ModifiersState::empty(),
                )
            })
            .filter(|e| matches!(e, Event::Mouse(mouse::Event::WheelScrolled { .. })))
            .count();
        assert_eq!(wheel_count, 4);
    }

    #[test]
    fn idle_tail_stops_at_a_second_and_animation_extends_it() {
        let start = Instant::now();
        for hz in [60u32, 80, 120] {
            let mut queue = ScrollQueue::default();
            assert!(!queue.needs_tick(start));
            queue.arm(start);
            let active = (1..=hz * 3)
                .filter(|i| {
                    queue.needs_tick(start + Duration::from_secs_f64(*i as f64 / hz as f64))
                })
                .count();
            assert_eq!(active, (hz - 1) as usize);
            queue.arm(start + Duration::from_millis(800));
            assert!(queue.needs_tick(start + Duration::from_millis(1799)));
            assert!(!queue.needs_tick(start + Duration::from_millis(1800)));
            queue.push(wheel(100.0, 1.0, TouchPhase::Moved));
            assert!(queue.needs_tick(start + Duration::from_secs(4)));
            assert_eq!(queue.drain().len(), 1);
            queue.stop();
            assert!(!queue.needs_tick(start + Duration::from_secs(4)));
        }
    }

    fn gesture_sample(x: f64, y: f64, dy: f64, pinch: Option<f64>) -> MacScrollSample {
        let device_id = DeviceId::dummy();
        let delta = |v| MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, v));
        let mut events = vec![WindowEvent::CursorMoved {
            device_id,
            position: PhysicalPosition::new(x, y),
        }];
        if let Some(mag) = pinch {
            events.push(WindowEvent::PinchGesture {
                device_id,
                delta: mag,
                phase: TouchPhase::Moved,
            });
            events.push(WindowEvent::ModifiersChanged(
                winit::keyboard::ModifiersState::SUPER.into(),
            ));
        }
        let motion = pinch.map_or(dy, |m| 3.0 * m.ln_1p() / 1.1_f64.ln());
        events.push(WindowEvent::MouseWheel {
            device_id,
            delta: delta(motion),
            phase: TouchPhase::Moved,
        });
        if pinch.is_some() {
            events.push(WindowEvent::ModifiersChanged(
                winit::keyboard::ModifiersState::empty().into(),
            ));
        }
        MacScrollSample {
            received: Instant::now(),
            delta: delta(dy),
            magnification: pinch,
            touch_phase: 4,
            momentum_phase: 0,
            allows_command_zoom: true,
            events,
        }
    }

    fn flush_motion(app: &mut App, samples: Vec<MacScrollSample>) {
        assert!(app.pending.is_empty());
        let redraw = Event::Window(iced::window::Event::RedrawRequested(Instant::now()));
        let mut messages = vec![];
        let mut ui = UserInterface::build(
            app.prev.view(app.id),
            app.size,
            app.cache.take().unwrap_or_default(),
            &mut app.renderer,
        );
        let defaults = OnDrop(|| {
            winit::platform::pinch::set_wheel_zoom_allowed(true);
            winit::platform::pinch::set_pinch_active(false);
        });
        for group in ordered_groups(samples) {
            let allows_zoom = group.first().is_none_or(|e| e.allows_command_zoom);
            let is_pinch = group.iter().any(|e| e.is_pinch);
            let mut inputs = Vec::new();
            for event in group {
                if let Some(input) = iced_winit::conversion::window_event(
                    event.event,
                    1.0,
                    winit::keyboard::ModifiersState::empty(),
                ) {
                    if let Event::Mouse(mouse::Event::CursorMoved { position }) = &input {
                        app.pointer = mouse::Cursor::Available(*position);
                    }
                    inputs.push(input);
                }
            }
            winit::platform::pinch::set_wheel_zoom_allowed(allows_zoom);
            winit::platform::pinch::set_pinch_active(is_pinch);
            let _ = ui.update(
                &inputs,
                app.pointer,
                &mut app.renderer,
                &mut clipboard::Null,
                &mut messages,
            );
        }
        drop(defaults);
        let _ = ui.update(
            std::slice::from_ref(&redraw),
            app.pointer,
            &mut app.renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        app.cache = Some(ui.into_cache());
        for _ in 0..2 {
            if messages.is_empty() {
                return;
            }
            app.deliver(messages);
            messages = app.pass(std::slice::from_ref(&redraw));
        }
        assert!(
            messages.is_empty(),
            "motion exceeded the shell's two update passes"
        );
    }

    #[test]
    fn mixed_gestures_keep_each_native_step_in_order() {
        let open = || {
            let mut app = open_numbered(&[(600, 800); 8]);
            app.shortcut(Action::ActualSize);
            app.wheel_to(MARGIN + 1100.0);
            assert_eq!((app.offset().y, app.viewer().current), (MARGIN + 1100.0, 1));
            app
        };
        let wheel = gesture_sample(255., 281., -44., None);
        let pinch = gesture_sample(255., 281., 0., Some(0.05));
        let other = gesture_sample(555., 366., 0., Some(0.04));
        for (label, packets, expected_y, expected_zoom) in [
            (
                "wheel then pinch",
                vec![wheel.clone(), pinch.clone()],
                1212.,
                1.05,
            ),
            // The second pinch passes fit width and grows the top gap.
            ("two pinches", vec![pinch.clone(), other], 1225., 1.092),
            ("pinch then wheel", vec![pinch, wheel], 1210., 1.05),
        ] {
            let (mut batched, mut separate) = (open(), open());
            flush_motion(&mut batched, packets.clone());
            for p in packets {
                flush_motion(&mut separate, vec![p]);
            }
            let sep = separate.offset();
            assert_eq!(batched.offset(), sep, "{label}");
            assert_eq!(sep.y, MARGIN + expected_y, "{label}");
            for app in [&batched, &separate] {
                let v = app.viewer();
                assert!((v.view.x - sep.x).abs() < 1.0 && (v.view.y - sep.y).abs() < 1.0);
                assert_eq!((v.current, v.layout.visible_pages(&v.view)), (1, vec![1]));
                assert!((v.layout.zoom - expected_zoom).abs() < 0.0001);
            }
        }
    }

    #[test]
    fn a_command_uses_the_page_a_delivered_scroll_reached() {
        for command in ["copy", "delete", "number"] {
            let mut app = open_numbered(&[(600, 800); 5]);
            app.shortcut(Action::ActualSize);
            let delta = app.viewer().layout.page_area(2).unwrap().y.round();
            let mut queue = ScrollQueue::default();
            queue.push(wheel(300.0, -f64::from(delta), TouchPhase::Moved));
            assert_eq!(app.viewer().current, 0);
            for group in ordered_groups(queue.drain()) {
                let inputs = convert_group(&mut app, group.into_iter().map(|i| i.event));
                app.settle(inputs);
            }
            let offset = app.offset();
            let v = app.viewer();
            let visible = v.layout.visible_pages(&v.view);
            assert!(
                (v.view.y - offset.y).abs() < 1.0,
                "{command}: stale viewport"
            );
            assert_eq!(v.current, 2, "{command} must start on page three");
            assert!(visible.contains(&v.current));
            let (reopened, expected) = match command {
                "copy" => (app.copied(), vec![3]),
                "delete" => {
                    delete_page(&mut app);
                    (app.saved_and_reopened(), vec![1, 2, 4, 5])
                }
                _ => {
                    app.enter_page_number(5);
                    (app.copied(), vec![5])
                }
            };
            assert_eq!(printed_numbers(&reopened), expected);
            assert!(queue.drain().is_empty());
        }
    }

    /// Only a real window has a scroll waiting, so this reads the source: each
    /// way a command arrives delivers that scroll first.
    #[test]
    fn a_waiting_scroll_is_delivered_before_a_command_acts() {
        let menu = include_str!("../../src/menu_macos.rs");
        let events = include_str!("../../../../vendor/winit/src/platform_impl/macos/app_state.rs");
        let window =
            include_str!("../../../../vendor/winit/src/platform_impl/macos/window_delegate.rs");
        for (source, function, acts) in [
            (menu, "fn set_handler(", "handler(action)"),
            (
                events,
                "fn maybe_queue_window_event(",
                "self.maybe_queue_event(",
            ),
            (events, "fn handle_window_event(", "self.handle_event("),
            (window, "fn drag_hook(", "drag_drop::call("),
        ] {
            let body = source.split_once(function).unwrap().1;
            let before = &body[..body.find(acts).unwrap()];
            assert!(before.contains("flush_document_scroll();"), "{function}");
        }
    }
}

#[test]
fn the_assistant_reads_a_note_as_it_stands_before_it_is_saved() {
    use iced::widget::text_editor::{Action as Typed, Edit};
    let mut app = App::open("essay.md", |p| std::fs::write(p, "Old aim").unwrap());
    app.send_markdown(prev::markdown::Message::ToggleEdit);
    app.send_markdown(prev::markdown::Message::EditAction(Typed::Edit(
        Edit::Paste(std::sync::Arc::new("New method. ".to_owned())),
    )));
    let (tx, rx) = std::sync::mpsc::channel();
    let call = prev::control::Call::local(
        "tools/call",
        serde_json::json!({ "name": "page_text", "arguments": {"window": tools::number(app.id)} }),
        move |result| tx.send(result).unwrap(),
    );
    let task = app.prev.run_tool_for_user(call, "note reader".into());
    app.load(task);
    app.settle(vec![]);
    let answer = rx.recv_timeout(std::time::Duration::from_secs(4)).unwrap();
    assert!(
        answer.as_ref().unwrap().to_string().contains("New method."),
        "{answer:?}"
    );
    assert_eq!(
        std::fs::read_to_string(app._dir.path().join("essay.md")).unwrap(),
        "Old aim"
    );
}

/// The PDF reader does the same (`wide_hand_survives_full_screen_changes_and_a_narrow_window`).
#[test]
fn an_escape_a_field_took_puts_the_photo_hand_away() {
    let mut app = App::open("photo.png", |p| {
        ::image::RgbaImage::new(320, 240).save(p).unwrap()
    });
    app.shortcut(Action::Pointer(true));
    let hand = |app: &mut App| {
        let doc = app.doc();
        app.prev.images_mut(doc).unwrap().hand_active()
    };
    assert!(hand(&mut app));
    app.send(Message::EscapeCaptured(app.id));
    assert!(!hand(&mut app));
}
