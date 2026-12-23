use super::*;
use prev_test_kit::reading::*;
use std::time::{Duration, Instant};

mod cove_05_pkg_a;
mod cove_05_pkg_b;
mod cove_07_markup;
mod other_formats;
mod package_b;
#[path = "tab_previews.rs"]
mod tab_previews;
#[path = "tips_tests.rs"]
mod tips_tests;

/// The visible paper before and after the page number, and between "of"
/// and the page count, in points.
fn page_line_gaps(app: &mut App, dark: bool) -> (f32, f32, f32) {
    let page = label_bounds(app, &prev::fl!("reading-page")).expect("Page");
    let of = label_bounds(app, &prev::fl!("pdf-page-of", count = 12)).expect("of 12");
    let number = text_inputs(app)
        .into_iter()
        .find(|b| b.y > 20. && b.y < 54. && b.x > page.x && b.x < of.x + of.width)
        .expect("page number field");
    let image = reading_image(app, dark);
    let band = (page.y + 2., page.y + page.height - 2.);
    let page_right = *ink_columns(&image, dark, (page.x, page.x + page.width), band)
        .last()
        .unwrap();
    let paper = bar_paper(dark);
    let digit_cols = |(y0, y1): (f32, f32)| -> Vec<u32> {
        ((2. * (number.x - 1.)).max(0.) as u32..(2. * of.x) as u32)
            .filter(|&x| {
                ((2. * y0) as u32..(2. * y1) as u32).any(|y| {
                    let p = image.get_pixel(x, y).0;
                    (p[0] as i32 - p[2] as i32) <= 25
                        && (0..3).map(|c| p[c].abs_diff(paper[c]) as u32).sum::<u32>() > 120
                })
            })
            .collect()
    };
    let mut digits = digit_cols(band);
    let caret = digit_cols((number.y, number.y + 1.5));
    digits.retain(|x| !caret.contains(x));
    let of_cols = ink_columns(&image, dark, (of.x, of.x + of.width), band);
    let word = of_cols.windows(2).map(|p| p[1] - p[0] - 1).max().unwrap();
    (
        (digits[0] - page_right - 1) as f32 / 2.,
        (of_cols[0] - *digits.last().unwrap() - 1) as f32 / 2.,
        word as f32 / 2.,
    )
}

fn has_active_tile(app: &mut App, mut x_range: std::ops::RangeInclusive<u32>) -> bool {
    let image = reading_image(app, false);
    x_range.any(|px| (34..58).any(|py| image.get_pixel(px, py).0 == [230, 223, 213, 255]))
}

#[test]
fn a_finished_search_in_a_check_never_waits_for_picture_reading() {
    let mut app = fixture(1000.);
    app.send_pdf(pdf_window::Message::Viewer(PdfMessage::SearchChanged(
        "1".into(),
    )));
    let start = Instant::now();
    loop {
        let _ = pump(&mut app);
        let search = &app.viewer().search;
        if search.finished {
            assert!(search.ocr_scanning.is_none() && !search.matches.is_empty());
            return;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "search finished");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn pen_tile_follows_the_markup_row_in_windowed_and_full_screen_bars() {
    use pdf_window::Message::ToggleMarkupBar;
    let mut app = App::open_pdf("Coastal survey.pdf", five_pages);
    for (fullscreen, width) in [(false, 900.), (true, 1512.)] {
        app.frame(
            if fullscreen { 0. } else { TITLE_BAR },
            Size::new(width, 700.),
            fullscreen,
        );
        let pen = bar_spot(&mut app, |m| matches!(m, ToggleMarkupBar));
        let pen_x = pen.x as u32;
        for (step, open) in [false, true, false].into_iter().enumerate() {
            if step > 0 {
                let hits = click_at(&mut app, pen.x, pen.y);
                assert!(matches!(hits.as_slice(), [ToggleMarkupBar]), "{hits:?}");
                app.send_pdf_batch(hits);
            }
            app.pointer = mouse::Cursor::Unavailable;
            assert_eq!(app.pdf().markup_bar_shown(), open);
            assert_eq!(
                has_active_tile(&mut app, (2 * pen_x - 12)..=(2 * pen_x + 11)),
                open
            );
        }
    }
}

#[test]
fn reading_bar_clicks_send_the_installed_commands_to_the_clicked_document() {
    use pdf_window::Message as P;
    use prev::pdf::viewer::Zoom;
    let mut app = App::open_pdf("Coastal survey.pdf", five_pages);
    app.tell_pdf(PdfMessage::GoTo {
        page: 2,
        point: None,
    });
    // What a click sends at every other point of the bar, each once.
    let sent = |app: &mut App| {
        let mut sent = Vec::new();
        for x in (0..900).step_by(2) {
            for message in click_at(app, x as f32, 27.) {
                let message = format!("{message:?}");
                if sent.last() != Some(&message) {
                    sent.push(message);
                }
            }
        }
        sent.retain(|m| m != "ReadingBarPressed" && !m.starts_with("SearchFocusChanged"));
        sent
    };
    let right = [
        P::ToggleNamePopover,
        P::OpenReadingAssistant,
        P::Viewer(PdfMessage::Zoom(Zoom::FitWidth)),
        P::Viewer(PdfMessage::Zoom(Zoom::FitPage)),
        P::PageAction(pdf_window::PageAction::RotateRight),
        P::ToggleMarkupBar,
        P::ToggleInspector,
        P::ShowShareMenu,
        P::Overflow(Some(pdf_window::Bar::Main)),
    ];
    let sidebar = P::ShowSidebar(Some(pdf_window::Sidebar::Thumbnails));
    let (back, forward) = (P::Viewer(PdfMessage::Back), P::Viewer(PdfMessage::Forward));
    for step in [back, forward] {
        let wanted: Vec<_> = [&sidebar, &step].into_iter().chain(&right).collect();
        let wanted: Vec<_> = wanted.iter().map(|m| format!("{m:?}")).collect();
        assert_eq!(sent(&mut app), wanted);
        app.tell_pdf(PdfMessage::Back);
    }
    // A press on Rotate cannot turn into a choice from More after narrowing.
    let rotate = bar_spot(&mut app, |m| matches!(m, P::PageAction(_)));
    app.pointer = mouse::Cursor::Available(rotate);
    app.pass(&[Event::Mouse(mouse::Event::ButtonPressed(
        mouse::Button::Left,
    ))]);
    app.frame(TITLE_BAR, Size::new(SMALLEST, 600.), false);
    app.pointer = mouse::Cursor::Available(NARROW_MORE);
    assert!(
        app.pass(&[Event::Mouse(mouse::Event::ButtonReleased(
            mouse::Button::Left
        ))])
        .is_empty()
    );
}

#[test]
fn reading_menu_and_marking_strip_deliver_their_named_commands() {
    use pdf_window::{Bar, Menu, Message as P, PageAction};
    use prev::pdf::{markup::Tool, viewer::editing::EditMessage as E};
    let mut app = App::open_pdf("Review.pdf", five_pages);
    app.page_action(PageAction::RotateRight);
    let more = P::Overflow(Some(Bar::Main));
    app.send_pdf(more.clone());
    macro_rules! pick {
        ($label:expr, $pattern:pat) => {{
            let mut got = click_label(&mut app, &$label);
            got.retain(|m| !matches!(m, P::Overflow(None)));
            assert!(
                matches!(got.as_slice(), [$pattern]),
                "{} sent {got:?}",
                $label
            );
        }};
    }
    toolbar_click_label(&mut app, "Page Layout");
    pick!(
        prev::fl!("reading-one-page"),
        P::ModeSelected(pdf_window::ModeChoice(ViewMode::Continuous))
    );
    pick!(
        prev::fl!("pdf-view-two-pages"),
        P::ModeSelected(pdf_window::ModeChoice(ViewMode::TwoPages))
    );
    for absent in [
        prev::fl!("reading-one"),
        prev::fl!("reading-scrolling"),
        prev::fl!("reading-built-in-assistant"),
        prev::fl!("reading-other-toolbars"),
    ] {
        assert!(
            label_bounds(&mut app, &absent).is_none(),
            "unexpected {absent}"
        );
    }
    toolbar_click_label(&mut app, "Page Layout");
    pick!(prev::fl!("reading-tips"), P::Tips(true));
    pick!(prev::fl!("pdf-undo"), P::ReadingShortcut(Action::Undo));
    toolbar_click_label(&mut app, "Page Tools");
    pick!(
        prev::fl!("pdf-rotate-left"),
        P::PageAction(PageAction::RotateLeft)
    );
    toolbar_click_label(&mut app, "Page Tools");
    pick!(
        prev::fl!("reading-bookmark"),
        P::ReadingShortcut(Action::ToggleBookmark)
    );
    pick!(prev::fl!("menu-print"), P::Print);
    pick!(prev::fl!("menu-export"), P::PageAction(PageAction::Export));
    app.send_pdf(P::Overflow(None));
    let undo = app.prev.shortcut(app.doc(), Action::Undo);
    app.load(undo);
    assert!(!app.viewer().page_change_pending());
    app.send_pdf(more);
    pick!(prev::fl!("pdf-redo"), P::ReadingShortcut(Action::Redo));
    app.send_pdf_batch(vec![P::Overflow(None), P::ToggleMarkupBar]);
    pick!(prev::fl!("reading-pen"), P::Edit(E::SetTool(Tool::Draw)));
    pick!(
        prev::fl!("markup-tool-highlight"),
        P::Edit(E::SetTool(Tool::Highlight(
            prev_pdf::annotation::TextMarkup::Highlight
        )))
    );
    pick!(
        prev::fl!("reading-text"),
        P::Edit(E::SetTool(Tool::TextBox))
    );
    pick!(prev::fl!("reading-shape"), P::Menu(Some(Menu::Shapes)));
    pick!(
        prev::fl!("markup-tool-sign"),
        P::Menu(Some(Menu::Signatures))
    );
    pick!(
        prev::fl!("markup-tool-redact"),
        P::Edit(E::SetTool(Tool::Redact))
    );
    app.send_pdf(P::Menu(Some(Menu::Signatures)));
    use prev::pdf::markup::QuickStamp;
    pick!(
        prev::fl!("stamp-check"),
        P::Edit(E::SetTool(Tool::Stamp(QuickStamp::Check)))
    );
    pick!(
        prev::fl!("stamp-cross"),
        P::Edit(E::SetTool(Tool::Stamp(QuickStamp::Cross)))
    );
    pick!(
        prev::fl!("stamp-date"),
        P::Edit(E::SetTool(Tool::Stamp(QuickStamp::Date)))
    );
    app.send_pdf(P::Menu(None));
    app.send_pdf(P::ReadingAddNoteButton);
    assert_eq!(app.viewer().edit.tool, Tool::Note);
}

#[test]
fn reading_bar_preserves_the_original_pages_menu_at_ordinary_and_minimum_width() {
    use pdf_window::{Bar, Message as P, PageAction};
    for width in [SMALLEST, 900.] {
        let mut app = App::open_pdf("Page commands.pdf", five_pages);
        app.frame(TITLE_BAR, Size::new(width, 700.), false);
        app.send_pdf(P::Overflow(Some(Bar::Main)));
        let got = click_label(&mut app, &prev::fl!("reading-page-tools"));
        assert!(matches!(got.as_slice(), [P::PinPageTools]), "{got:?}");
        app.send_pdf_batch(got);
        for (label, expected) in [
            (prev::fl!("pages-insert-blank"), PageAction::InsertBlank),
            (prev::fl!("pages-insert-file"), PageAction::InsertFile),
            (prev::fl!("pages-copy", count = 1), PageAction::Copy),
            (prev::fl!("pages-select-all"), PageAction::SelectAll),
            (prev::fl!("pages-delete", count = 1), PageAction::Delete),
            (
                prev::fl!("pages-export-flattened"),
                PageAction::ExportFlattened,
            ),
        ] {
            let got = click_label(&mut app, &label);
            assert!(
                got.iter()
                    .any(|m| matches!(m, P::PageAction(a) if *a == expected)),
                "{width} {label}: {got:?}"
            );
        }
    }
}

#[test]
fn shared_document_buttons_keep_their_actions_and_photo_identity() {
    use image_window::Message as I;
    use markdown::Message as M;
    let write_photo = |path: &Path| ImageFixture::rgb(path, 80, 60, [92, 140, 168]);
    let click = |app: &mut App, x: f32| {
        app.pointer = mouse::Cursor::Available(iced::Point::new(x, 27.));
        app.pass(&[
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ])
    };
    let mut app = App::open_with("First.png", write_photo, held);
    let second = app._dir.path().join("Second.png");
    write_photo(&second);
    let files = [app._dir.path().join("First.png"), second]
        .into_iter()
        .map(|p| {
            let Some(FileKind::Image(fmt)) = filetype::detect_path(&p).unwrap() else {
                panic!("image")
            };
            (p, Source::Raster(fmt))
        })
        .collect();
    let (images, loading) = ImageWindow::open(files);
    let Content::Document(doc) = &mut app.window_mut().active_tab_mut().content else {
        panic!("document")
    };
    doc.images = Some(Box::new(images));
    let id = app.doc();
    app.absorb(loading.map(move |m| Message::Image(id, m)));
    app.frame(TITLE_BAR, Size::new(1700., 640.), false);
    finish(&mut app);
    let (mut rotate, mut seen) = (None, [false; 6]);
    for x in (12..1700).step_by(14) {
        for msg in click(&mut app, x as f32) {
            if let Message::Image(mid, cmd) = msg
                && mid == app.doc()
            {
                match cmd {
                    I::Share => seen[0] = true,
                    I::ToggleOverflow => seen[1] = true,
                    I::ToggleMarkup => seen[2] = true,
                    I::ActualSize => seen[3] = true,
                    I::ToggleSidebar => seen[4] = true,
                    // the Assistant is on the photo bar too, and the
                    // bar's one rotate button turns right.
                    I::OpenReadingAssistant => seen[5] = true,
                    I::Edit(image_window::Edit::RotateRight) => rotate = Some(x as f32),
                    _ => {}
                }
            }
        }
    }
    assert_eq!(seen, [true; 6]);
    app.pointer = mouse::Cursor::Available(iced::Point::new(rotate.unwrap(), 27.));
    app.pass(&[Event::Mouse(mouse::Event::ButtonPressed(
        mouse::Button::Left,
    ))]);
    app.deliver(vec![Message::Image(app.doc(), I::Select(1))]);
    finish(&mut app);
    assert!(
        !app.pass(&[Event::Mouse(mouse::Event::ButtonReleased(
            mouse::Button::Left
        ))])
        .iter()
        .any(|m| matches!(m, Message::Image(_, I::Edit(_))))
    );

    let mut md = App::open("Notes.md", |p| {
        std::fs::write(p, "# Field notes\n\nA quiet day.").unwrap()
    });
    md.frame(TITLE_BAR, Size::new(1500., 640.), false);
    let mut md_seen = [false; 2];
    for x in (12..1500).step_by(14) {
        for msg in click(&mut md, x as f32) {
            match msg {
                Message::Markdown(mid, M::OpenReadingAssistant) if mid == md.doc() => {
                    md_seen[0] = true
                }
                Message::Markdown(mid, M::Share) if mid == md.doc() => md_seen[1] = true,
                _ => {}
            }
        }
    }
    assert_eq!(md_seen, [true; 2]);
    md.send_markdown(M::More(true));
    let inspector = label_bounds(&mut md, "Inspector").unwrap();
    md.pointer = mouse::Cursor::Available(inspector.center());
    let msgs = md.pass(&[
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    ]);
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Message::Markdown(_, M::ToggleInspector)))
    );
}

#[test]
fn reading_bar_hit_areas_minimum_search_width_and_fullscreen_bar_height() {
    use iced::advanced::{layout::Limits, widget::Tree};
    use pdf_window::{Bar, Message as P};
    load_test_fonts();
    let mut app = App::open_pdf("Coastal survey.pdf", five_pages);

    // 1. More keeps >=54 contiguous hits between the Menu button and Windows'
    // own three, with or without Inspector.
    for (width, inspector) in [(522, true), (522, false), (850, false), (1512, false)] {
        app.frame(TITLE_BAR, Size::new(width as f32, 320.), false);
        if app.pdf().has_side_panel() != inspector {
            app.send_pdf(P::ToggleInspector);
        }
        assert_eq!(app.pdf().has_side_panel(), inspector);
        let hits: Vec<_> = (0..width)
            .filter(|&x| {
                click_at(&mut app, x as f32, 23.)
                    .iter()
                    .any(|m| matches!(m, P::Overflow(Some(Bar::Main))))
            })
            .collect();
        assert!(hits.len() >= 54 && hits.windows(2).all(|p| p[1] == p[0] + 1));
        assert!(hits[0] >= 46 && *hits.last().unwrap() < width - 138);
    }

    // 2. Empty search label fits at minimum windowed field width (613 pt).
    app.frame(TITLE_BAR, Size::new(613., 680.), false);
    let search = text_inputs(&mut app)
        .into_iter()
        .find(|b| b.y < 54. && b.width > 30.)
        .unwrap();
    let mut hint: Element<'_, Message> = text(prev::fl!("pdf-search")).size(11.5 * 1.35).into();
    let mut tree = Tree::new(&hint);
    let measured = hint
        .as_widget_mut()
        .layout(
            &mut tree,
            &app.renderer,
            &Limits::new(Size::ZERO, Size::INFINITE),
        )
        .size()
        .width;
    assert!(search.width >= measured);

    // 3. Bar and hit areas keep 54 pt height entering and leaving full screen.
    for fullscreen in [false, true, false] {
        app.frame(
            if fullscreen { 0. } else { TITLE_BAR },
            Size::new(900., 680.),
            fullscreen,
        );
        assert_eq!(app.scroller().0.y, 54.);
        let more = more_spot(&mut app).x;
        let hits: Vec<_> = (0..54)
            .filter(|&y| {
                click_at(&mut app, more, y as f32)
                    .iter()
                    .any(|m| matches!(m, P::Overflow(Some(Bar::Main))))
            })
            .collect();
        assert_eq!((hits[0], *hits.last().unwrap()), (10, 44));
        assert!(hits.windows(2).all(|p| p[1] == p[0] + 1));
    }
}

#[test]
fn a_delayed_mode_reply_cannot_borrow_a_closed_native_window() {
    use iced::futures::{StreamExt, executor::block_on};
    use iced_runtime::{Action as Runtime, window::Action as W};
    use raw_window_handle::{
        DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
    };
    use std::cell::Cell;

    struct Probe(Cell<usize>);
    impl HasWindowHandle for Probe {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            self.0.set(self.0.get() + 1);
            Err(HandleError::Unavailable)
        }
    }
    impl HasDisplayHandle for Probe {
        fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
            Ok(DisplayHandle::web())
        }
    }
    fn dispatch(task: Task<Message>, id: window::Id, owner: Option<&Probe>) -> usize {
        let mut queued = 0;
        if let Some(mut stream) = iced_runtime::task::into_stream(task) {
            while let Some(action) = block_on(stream.next()) {
                if let Runtime::Window(W::Run(target, callback)) = action {
                    assert_eq!(target, id);
                    queued += 1;
                    if let Some(owner) = owner {
                        callback(owner);
                    }
                }
            }
        }
        queued
    }

    let mut app = App::open_pdf("close.pdf", five_pages);
    let id = app.id;
    let probe = Probe(Cell::new(0));
    let mode = || Message::ModeKnown(id, window::Mode::Windowed);
    assert_eq!(
        (
            dispatch(app.prev.update(mode()), id, Some(&probe)),
            probe.0.replace(0)
        ),
        (1, 1)
    );
    let mut resize = iced_runtime::task::into_stream(
        app.prev.update(Message::Resized(id, Size::new(800., 620.))),
    )
    .unwrap();
    let reply = loop {
        match block_on(resize.next()).unwrap() {
            Runtime::Window(W::GetMode(target, sender)) => {
                assert_eq!(target, id);
                sender.send(window::Mode::Windowed).unwrap();
            }
            Runtime::Output(m @ Message::ModeKnown(..)) => break m,
            _ => {}
        }
    };
    let mut streams = iced::futures::stream::SelectAll::new();
    streams.push(
        iced_runtime::task::into_stream(app.prev.update(Message::CloseRequested(id))).unwrap(),
    );
    loop {
        match block_on(streams.next()).unwrap() {
            Runtime::Window(W::Close(target)) => {
                assert_eq!(target, id);
                break;
            }
            Runtime::Output(m) => {
                if let Some(s) = iced_runtime::task::into_stream(app.prev.update(m)) {
                    streams.push(s);
                }
            }
            _ => {}
        }
    }
    assert!(app.prev.windows.contains_key(&id));
    assert_eq!(
        (dispatch(app.prev.update(reply), id, None), probe.0.get()),
        (1, 0)
    );
    let _ = app.prev.update(Message::WindowClosed(id));
    assert_eq!(
        (dispatch(app.prev.update(mode()), id, None), probe.0.get()),
        (0, 0)
    );
}

#[test]
fn nonready_pdfs_keep_the_window_title_gestures() {
    use pdf_window::Message as P;
    let mut app = App::open_with("waiting.pdf", five_pages, |_, _| {});
    for (name, message) in [
        ("opening", None),
        (
            "locked",
            Some(P::Opened(Ok(prev_pdf::worker::Opened::NeedsPassword))),
        ),
        ("failed", Some(P::Opened(Err("fixture".into())))),
    ] {
        if let Some(m) = message {
            app.send_pdf(m);
        }
        assert!(
            matches!(
                click_at(&mut app, 210., 23.).as_slice(),
                [P::ReadingBarPressed]
            ),
            "{name}"
        );
        assert!(click_at(&mut app, 210., 1.).is_empty(), "{name}");
    }
}

#[test]
fn fullscreen_hand_drags_the_page_and_select_restores_text_and_links() {
    use mouse::{
        Button::Left,
        Event::{ButtonPressed, ButtonReleased},
    };
    use pdf_window::Message as P;
    let mut app = reading_pointer_app(|path| {
        std::fs::write(path, pdf_fixtures::navigation_fixture()).unwrap()
    });
    app.shortcut(Action::ActualSize);
    finish(&mut app);
    let links = iced::futures::executor::block_on(app.viewer().handle.links(0))
        .unwrap()
        .unwrap();
    app.tell_pdf(PdfMessage::LinksReady(0, links));
    let (start, end) = (
        reading_point(&mut app, 74., 87.),
        reading_point(&mut app, 187., 87.),
    );
    let (x, y) = app.in_view(start);
    assert!(matches!(
        app.viewer().link_at(x, y),
        Some(prev_pdf::engine::LinkTarget::Page { index: 1, .. })
    ));
    press_hand(&mut app);
    move_pointer(&mut app, start);
    let check_pan = |messages: &[Message], expected: u8| {
        let page: Vec<_> = messages
            .iter()
            .filter_map(|m| match m {
                Message::Pdf(
                    _,
                    P::Viewer(
                        p @ (PdfMessage::Panning(_)
                        | PdfMessage::Pan { .. }
                        | PdfMessage::Press { .. }
                        | PdfMessage::Drag { .. }
                        | PdfMessage::Release { .. }),
                    ),
                ) => Some(p),
                _ => None,
            })
            .collect();
        match expected {
            0 => assert!(
                matches!(page.as_slice(), [PdfMessage::Panning(true)]),
                "{page:?}"
            ),
            1 => assert!(
                page.is_empty(),
                "the hand must not queue a second scroll: {page:?}"
            ),
            _ => assert!(
                matches!(page.as_slice(), [PdfMessage::Panning(false)]),
                "{page:?}"
            ),
        }
    };
    assert_eq!(reading_cursor(&mut app), mouse::Interaction::Grab);
    app.tell_pdf(PdfMessage::Peek { x, y });
    finish(&mut app);
    assert!(app.viewer().peek.as_ref().unwrap().image.is_some());
    move_pointer(&mut app, iced::Point::new(start.x, start.y + 36.));
    let preview_press = app.mouse(ButtonPressed(Left));
    check_pan(&preview_press, 0);
    assert!(
        preview_press
            .iter()
            .any(|m| matches!(m, Message::Pdf(_, P::Viewer(PdfMessage::Unpeek))))
    );
    assert!(
        !preview_press
            .iter()
            .any(|m| matches!(m, Message::Pdf(_, P::Viewer(PdfMessage::OpenPeek))))
    );
    check_pan(&app.mouse(ButtonReleased(Left)), 2);
    assert_eq!(app.viewer().current, 0);

    move_pointer(&mut app, start);
    check_pan(&app.mouse(ButtonPressed(Left)), 0);
    assert_eq!(reading_cursor(&mut app), mouse::Interaction::Grabbing);
    check_pan(&app.mouse(ButtonReleased(Left)), 2);
    assert_eq!(app.viewer().current, 0);
    check_pan(&app.mouse(ButtonPressed(Left)), 0);
    let before = app.offset();
    let target = iced::Point::new(end.x, end.y - 3.);
    check_pan(&move_pointer(&mut app, target), 1);
    assert_eq!(app.offset().y, before.y + 3.);
    std::thread::sleep(Duration::from_millis(40));
    check_pan(&app.mouse(ButtonReleased(Left)), 2);
    assert!(app.viewer().selection().is_none());

    app.mouse(ButtonPressed(Left));
    assert!(app.viewer().panning());
    app.frame(0., Size::new(960., 700.), true);
    let moved = move_pointer(&mut app, end);
    assert!(
        !moved
            .iter()
            .any(|m| matches!(m, Message::Pdf(_, P::Viewer(PdfMessage::Pan { .. }))))
            && !app.viewer().panning()
    );
    app.mouse(ButtonReleased(Left));
    app.frame(0., Size::new(1512., 700.), true);
    press_hand(&mut app);
    use prev::pdf::{markup::Tool, viewer::editing::EditMessage::SetTool};
    let select = bar_spot(&mut app, |m| matches!(m, P::Edit(SetTool(Tool::Select))));
    let sent = click_at(&mut app, select.x, select.y);
    app.send_pdf_batch(sent);
    assert!(!app.viewer().hand_active());
    let started = Instant::now();
    while !app.viewer().texts.contains_key(&0) {
        assert!(started.elapsed() < Duration::from_secs(30));
        finish(&mut app);
    }
    let (start, end) = (
        reading_point(&mut app, 74., 87.),
        reading_point(&mut app, 187., 87.),
    );
    move_pointer(&mut app, start);
    app.mouse(ButtonPressed(Left));
    move_pointer(&mut app, end);
    app.mouse(ButtonReleased(Left));
    assert!(app.viewer().selected_text().unwrap().contains("Hello"));
}

#[test]
fn wide_hand_survives_full_screen_changes_and_clears_when_the_control_goes_away() {
    use pdf_window::Message as P;
    use prev::pdf::{markup::Tool, viewer::editing::EditMessage as E};
    let mut app = reading_pointer_app(five_pages);
    assert!(!app.viewer().hand_active());
    for exit in ["Escape", "captured Escape", "mark", "window", "narrow"] {
        press_hand(&mut app);
        match exit {
            "Escape" => app.shortcut(Action::Escape),
            "captured Escape" => app.deliver(vec![Message::EscapeCaptured(app.id)]),
            "mark" => app.send_pdf(P::Edit(E::SetTool(Tool::Draw))),
            "window" => app.frame(TITLE_BAR, Size::new(1512., 700.), false),
            _ => app.frame(0., Size::new(960., 700.), true),
        }
        app.settle(vec![]);
        if exit == "window" {
            assert!(hand_shown(&mut app) && app.viewer().hand_active());
            app.shortcut(Action::Escape);
            press_hand(&mut app);
            assert!(app.viewer().hand_active());
            app.shortcut(Action::Escape);
        }
        assert!(!app.viewer().hand_active(), "{exit}");
        if exit == "narrow" {
            app.send_pdf(P::ChooseReadingHand);
            assert!(!app.viewer().hand_active());
        }
        app.frame(0., Size::new(1512., 700.), true);
        assert!(!app.viewer().hand_active());
    }
    app.frame(0., Size::new(1312., 700.), true);
    press_hand(&mut app);
    app.send_pdf(P::ToggleInspector);
    assert!(app.pdf().has_side_panel() && app.viewer().hand_active());
    app.send_pdf(P::ToggleInspector);
    app.shortcut(Action::Escape);
    app.frame(0., Size::new(1512., 700.), true);
    assert!(!app.viewer().hand_active());
    let runs = wide_toolbar_runs(&mut app);
    for (pos, action) in [
        (runs[7].0 + 8., Action::ZoomOut),
        (runs[8].0 + 8., Action::ZoomIn),
    ] {
        app.shortcut(Action::ActualSize);
        let msgs = click_at(&mut app, pos, 27.);
        assert!(matches!(msgs.as_slice(), [P::ReadingShortcut(sent)] if *sent == action));
        app.send_pdf(msgs.into_iter().next().unwrap());
        let actual = app.viewer().layout.zoom;
        app.shortcut(Action::ActualSize);
        let initial = app.viewer().layout.zoom;
        app.shortcut(action);
        assert!(actual != initial && actual == app.viewer().layout.zoom);
    }
}

/// Presses the marking strip button that sends `wanted`.
fn press_on_strip(app: &mut App, wanted: &str) {
    let x = (8..app.size.width as u32 - 8)
        .map(|x| x as f32)
        .find(|&x| {
            app.pointer = mouse::Cursor::Available(iced::Point::new(x, 74.));
            app.pass(&[
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            ])
            .iter()
            .any(|m| format!("{m:?}").contains(wanted))
        })
        .unwrap_or_else(|| panic!("{wanted} is not on the strip"));
    let messages = app.mouse_click(iced::Point::new(x, 74.));
    app.deliver(messages);
    finish(app);
}

/// In a small window, after the Pen, Cursor selects text again
/// and Hand moves the page without marking or selecting anything.
#[test]
fn cursor_and_hand_on_the_marking_strip_work_in_a_small_window() {
    use mouse::{
        Button::Left,
        Event::{ButtonPressed, ButtonReleased},
    };
    load_test_fonts();
    let mut app = App::open_with(
        "Coastal survey.pdf",
        |path| std::fs::write(path, pdf_fixtures::navigation_fixture()).unwrap(),
        held,
    );
    app.frame(TITLE_BAR, Size::new(SMALLEST, 500.), false);
    finish(&mut app);
    app.send_pdf(pdf_window::Message::ToggleMarkupBar);
    let started = Instant::now();
    while !app.viewer().texts.contains_key(&0) {
        assert!(started.elapsed() < Duration::from_secs(30));
        finish(&mut app);
    }
    let drag = |app: &mut App| {
        let (_, _, before) = app.scroller();
        let from = reading_point(app, 74., 87.);
        move_pointer(app, from);
        app.mouse(ButtonPressed(Left));
        move_pointer(app, iced::Point::new(from.x + 60., from.y));
        move_pointer(app, iced::Point::new(from.x + 60., from.y - 40.));
        // A held hand must stop at the release point without drifting.
        std::thread::sleep(Duration::from_millis(40));
        app.mouse(ButtonReleased(Left));
        finish(app);
        let (_, _, after) = app.scroller();
        (after.x - before.x, after.y - before.y)
    };

    press_on_strip(&mut app, "SetTool(Draw)");
    press_on_strip(&mut app, "ChooseReadingHand");
    assert!(app.viewer().hand_active());
    let moved = drag(&mut app);
    assert!(
        (moved.1 - 40.).abs() < 1.,
        "the page follows the hand: {moved:?}"
    );
    assert!(app.viewer().selected_text().is_none());
    assert!(
        !app.prev.menu_state().enabled_for("undo"),
        "nothing was drawn"
    );

    press_on_strip(&mut app, "SetTool(Draw)");
    assert!(!app.viewer().hand_active(), "the Pen replaces the hand");
    press_on_strip(&mut app, "SetTool(Select)");
    let moved = drag(&mut app);
    assert_eq!(moved, (0., 0.), "Cursor leaves the page where it is");
    assert!(app.viewer().selected_text().is_some_and(|t| !t.is_empty()));
    assert!(
        !app.prev.menu_state().enabled_for("undo"),
        "nothing was drawn"
    );

    press_on_strip(&mut app, "ChooseReadingHand");
    app.send_pdf(pdf_window::Message::ToggleMarkupBar);
    assert!(
        !app.viewer().hand_active(),
        "closing the strip leaves no hand without a button"
    );
}

#[test]
fn fullscreen_hand_pans_over_a_form_without_editing_it_or_stealing_its_keyboard() {
    use mouse::{
        Button::Left,
        Event::{ButtonPressed, ButtonReleased},
    };
    use pdf_window::Message as P;
    let mut app =
        reading_pointer_app(|path| std::fs::write(path, pdf_fixtures::form_fixture()).unwrap());
    app.shortcut(Action::ActualSize);
    let markup = iced::futures::executor::block_on(app.viewer().handle.markup(0))
        .unwrap()
        .unwrap();
    let field = markup
        .fields
        .iter()
        .find(|f| f.name == "name")
        .unwrap()
        .rect;
    app.tell_pdf(PdfMessage::MarkupReady(0, Some(markup)));
    let at = reading_point(
        &mut app,
        (field.x0 + field.x1) / 2.,
        (field.y0 + field.y1) / 2.,
    );
    press_hand(&mut app);
    move_pointer(&mut app, at);
    app.mouse(ButtonPressed(Left));
    app.mouse(ButtonReleased(Left));
    assert!(app.viewer().edit.field.is_none());
    app.send_pdf(P::Edit(prev::pdf::viewer::editing::EditMessage::SetTool(
        prev::pdf::markup::Tool::Select,
    )));
    app.mouse(ButtonPressed(Left));
    app.mouse(ButtonReleased(Left));
    assert!(app.viewer().edit.field.is_some());
    app.settle(vec![typed("A")]);
    let value = |app: &App| app.viewer().edit.field.as_ref().unwrap().value.clone();
    assert_eq!(value(&app), "A");
    app.send_pdf(P::ChooseReadingHand);
    assert!(app.viewer().hand_active());
    let down = app.mouse(ButtonPressed(Left));
    assert!(
        down.iter()
            .any(|m| matches!(m, Message::Pdf(_, P::Viewer(PdfMessage::Panning(true)))))
    );
    app.mouse(ButtonReleased(Left));
    assert_eq!(value(&app), "A");
    app.settle(vec![typed("B")]);
    assert_eq!(value(&app), "AB");
}

#[test]
fn wide_bar_commands_reach_the_same_document_as_the_menu() {
    use pdf_window::{Message as P, ModeChoice, PageAction};
    for full in [true, false] {
        let mut app = reading_pointer_app(five_pages);
        app.frame(
            if full { 0. } else { TITLE_BAR },
            Size::new(1512., 700.),
            full,
        );
        finish(&mut app);
        let runs = wide_toolbar_runs(&mut app);
        let mid = |i: usize| (runs[i].0 + runs[i].1) / 2.;
        macro_rules! check {
            ($x:expr, $pattern:pat) => {{
                let msgs = click_at(&mut app, $x, 27.);
                assert!(matches!(msgs.as_slice(), [$pattern]), "at {}: {msgs:?}", $x);
            }};
        }
        check!(mid(3), P::ModeSelected(ModeChoice(ViewMode::Continuous)));
        check!(mid(4), P::ModeSelected(ModeChoice(ViewMode::TwoPages)));
        check!(
            mid(5),
            P::Edit(prev::pdf::viewer::editing::EditMessage::SetTool(
                prev::pdf::markup::Tool::Select
            ))
        );
        check!(mid(6), P::ChooseReadingHand);
        check!(mid(9), P::ReadingShortcut(Action::ToggleBookmark));
        app.shortcut(Action::ToggleBookmark);
        check!(mid(9), P::ReadingShortcut(Action::ToggleBookmark));
        check!(mid(10), P::ReadingAddNoteButton);
        app.send_pdf(P::ReadingAddNoteButton);
        assert_eq!(app.viewer().edit.tool, prev::pdf::markup::Tool::Note);
        check!(mid(10), P::ReadingAddNoteButton);
        app.send_pdf(P::StopReadingNote);
        assert!(
            click_at(&mut app, mid(11), 27.).is_empty()
                && click_at(&mut app, mid(12), 27.).is_empty()
        );
        app.page_action(PageAction::RotateRight);
        check!(mid(11), P::ReadingShortcut(Action::Undo));
        app.shortcut(Action::Undo);
        if app.viewer().page_change_pending() {
            assert!(!app.prev.menu_state().enabled_for("redo"));
            assert!(click_at(&mut app, mid(12), 27.).is_empty());
        }
        finish(&mut app);
        check!(mid(12), P::ReadingShortcut(Action::Redo));
        check!(mid(runs.len() - 6), P::PageAction(PageAction::RotateLeft));
        check!(mid(runs.len() - 5), P::PageAction(PageAction::RotateRight));
        check!(
            mid(runs.len() - 1),
            P::Overflow(Some(pdf_window::Bar::Main))
        );
    }
}

#[test]
fn history_from_the_bar_and_more_preserves_live_notes_and_fields_in_the_shared_pdf() {
    use pdf_window::Message as P;
    use prev::pdf::viewer::editing::{AgentEdit, EditMessage};
    use prev_pdf::{
        annotation::{Annotation, Kind},
        engine::Engine,
        mupdf_engine::MupdfEngine,
    };

    for menu in [false, true] {
        for field in [false, true] {
            let mut app = reading_pointer_app(|path| {
                std::fs::write(path, pdf_fixtures::form_fixture()).unwrap()
            });
            app.shortcut(Action::ActualSize);
            for (id, x, contents) in [
                ("first", 180., "Original"),
                ("second", 240., "Earlier separate mark"),
                ("undone", 300., "Undone mark"),
            ] {
                let mut a = Annotation::new(id, Kind::Note, Rect::new(x, 120., x + 24., 145.));
                a.contents = contents.into();
                app.send_pdf(P::Edit(EditMessage::Agent(Box::new(AgentEdit::Add {
                    page: 0,
                    annotation: a,
                }))));
                finish(&mut app);
            }
            app.shortcut(Action::Undo);
            finish(&mut app);
            let viewer = app.viewer();
            let markup = iced::futures::executor::block_on(viewer.handle.markup(0))
                .unwrap()
                .unwrap();
            let at = if field {
                let r = markup
                    .fields
                    .iter()
                    .find(|f| f.name == "name")
                    .unwrap()
                    .rect;
                Point::new((r.x0 + r.x1) / 2., (r.y0 + r.y1) / 2.)
            } else {
                Point::new(190., 130.)
            };
            let (x, y) = viewer.layout.to_document(0, at).unwrap();
            app.tell_pdf(PdfMessage::MarkupReady(0, Some(markup)));
            app.tell_pdf(PdfMessage::Press {
                x,
                y,
                clicks: 1,
                link: None,
            });
            app.tell_pdf(PdfMessage::Release { x, y });
            finish(&mut app);
            for ch in "GRADE".chars() {
                app.settle(vec![typed(&ch.to_string())]);
            }
            assert!(!app.prev.menu_state().enabled_for("undo"));
            assert!(!app.prev.menu_state().enabled_for("redo"));
            for (label, x) in [(prev::fl!("pdf-undo"), 745.), (prev::fl!("pdf-redo"), 793.)] {
                let hits = if menu {
                    app.send_pdf(P::Overflow(Some(pdf_window::Bar::Main)));
                    click_label(&mut app, &label)
                } else {
                    click_at(&mut app, x, 27.)
                };
                assert!(
                    !hits
                        .iter()
                        .any(|m| matches!(m, P::ReadingShortcut(Action::Undo | Action::Redo))),
                    "{label}: {hits:?}"
                );
                app.send_pdf_batch(hits);
                finish(&mut app);
                let edit = &app.viewer().edit;
                if field {
                    assert_eq!(edit.field.as_ref().unwrap().value, "GRADE");
                } else {
                    assert_eq!(edit.text.as_ref().unwrap().content.text(), "GRADEOriginal");
                }
            }
            app.deliver(vec![
                Message::WindowFocused(app.id),
                Message::External(crate::External::SaveForShare),
            ]);
            finish(&mut app);
            assert!(app.prev.share_wait.is_none());
            let file = MupdfEngine.open(app.pdf().path()).unwrap();
            let notes: Vec<_> = file
                .annotations(0)
                .unwrap()
                .into_iter()
                .map(|a| a.contents)
                .collect();
            assert_eq!(
                notes,
                [
                    if field { "Original" } else { "GRADEOriginal" },
                    "Earlier separate mark"
                ]
            );
            if field {
                assert_eq!(
                    file.fields(0)
                        .unwrap()
                        .into_iter()
                        .find(|f| f.name == "name")
                        .unwrap()
                        .value,
                    "GRADE"
                );
            }
        }
    }
}

#[test]
fn hand_pan_ends_on_focus_loss_window_change_or_an_outside_release() {
    use mouse::{
        Button::Left,
        Event::{ButtonPressed, ButtonReleased},
    };
    let mut app = reading_pointer_app(five_pages);
    let other = app._dir.path().join("Other.pdf");
    five_pages(&other);
    let open = app.prev.open_document(other);
    app.load(open);
    let other = *app.prev.windows.keys().find(|id| **id != app.id).unwrap();
    press_hand(&mut app);
    for interruption in 0..4 {
        app.deliver(vec![Message::WindowFocused(app.id)]);
        let start = iced::Point::new(580., 370.);
        move_pointer(&mut app, start);
        app.mouse(ButtonPressed(Left));
        assert!(app.viewer().panning());
        let offset = app.scroller().2;
        match interruption {
            0 => app.settle(vec![Event::Window(window::Event::Unfocused)]),
            1 => app.settle(vec![Event::Mouse(mouse::Event::CursorLeft)]),
            2 => app.deliver(vec![Message::WindowFocused(other)]),
            _ => app.deliver(vec![Message::MouseReleased(other)]),
        };
        app.deliver(vec![Message::WindowFocused(app.id)]);
        let moved = move_pointer(&mut app, iced::Point::new(start.x, start.y - 120.));
        assert!(!moved.iter().any(|m| matches!(
            m,
            Message::Pdf(_, pdf_window::Message::Viewer(PdfMessage::Pan { .. }))
        )));
        assert_eq!(
            (app.scroller().2, reading_cursor(&mut app)),
            (offset, mouse::Interaction::Grab)
        );
        app.mouse(ButtonReleased(Left));
    }
}

#[test]
fn escape_clears_selected_text_and_releases_hand_in_one_press() {
    let mut app =
        reading_pointer_app(|p| std::fs::write(p, pdf_fixtures::navigation_fixture()).unwrap());
    for hand in [false, true] {
        app.shortcut(Action::SelectAll);
        finish(&mut app);
        assert!(app.viewer().selection().is_some());
        if hand {
            press_hand(&mut app);
        }
        let mut messages = Vec::new();
        let (_, status) = app
            .probe(|probe| probe.update(&[named_key(keyboard::key::Named::Escape)], &mut messages));
        assert_eq!(status, [iced::event::Status::Ignored]);
        messages.push(Message::Key(
            app.id,
            Key::Named(keyboard::key::Named::Escape),
            Modifiers::empty(),
        ));
        app.deliver(messages);
        assert!(
            app.viewer().selection().is_none()
                && !app.viewer().hand_active()
                && app.window().fullscreen
        );
    }
}

#[test]
fn reading_button_feedback_has_the_selected_tile_size_and_theme_colours() {
    use ui::reading::{self, Glyph};
    let mut app = App::open_pdf("Tile.pdf", five_pages);
    let glyph = Glyph::Pen;
    let hit = glyph.width() + 32.;
    let size = Size::new(hit * 3., 26.);
    for dark in [false, true] {
        let theme = ui::scheme::theme("Reading".into(), Color::from_rgb8(184, 87, 59), dark, true);
        let base = reading::tone(&theme, 0xf7f8f9, 0x222326);
        let row = iced::widget::Row::with_children(
            [(Some(()), false), (Some(()), true), (None, false)]
                .map(|(message, on)| reading::glyph_button(glyph, "Pen".into(), message, on, 32.)),
        );
        let mut view = UserInterface::build(row, size, Cache::default(), &mut app.renderer);
        for (i, active) in [false, true, false].into_iter().enumerate() {
            let x = hit * (i as f32 + 0.5);
            for pressed in [false, true] {
                let pos = iced::Point::new(x, 13.);
                let cursor = mouse::Cursor::Available(pos);
                let ev = if pressed {
                    mouse::Event::ButtonPressed(mouse::Button::Left)
                } else {
                    mouse::Event::CursorMoved { position: pos }
                };
                let _ = view.update(
                    &[Event::Mouse(ev)],
                    cursor,
                    &mut app.renderer,
                    &mut clipboard::Null,
                    &mut vec![],
                );
                view.draw(
                    &mut app.renderer,
                    &theme,
                    &iced::advanced::renderer::Style {
                        text_color: reading::ink(&theme),
                    },
                    cursor,
                );
                let width = (size.width * 2.) as u32;
                let bytes = app.renderer.screenshot(Size::new(width, 52), 2., base);
                let px = |x: u32, y: u32| &bytes[(4 * (y * width + x)) as usize..][..3];
                let paper = base.into_rgba8();
                let painted: Vec<_> = ((hit * i as f32 * 2.) as u32
                    ..(hit * (i + 1) as f32 * 2.) as u32)
                    .filter(|&x| px(x, 26) != &paper[..3])
                    .collect();
                if i == 2 {
                    assert_eq!(px((2. * x) as u32, 3), &paper[..3]);
                } else {
                    let w = painted.last().unwrap() - painted.first().unwrap() + 1;
                    assert!((w as f32 - 2. * (glyph.width() + 7.)).abs() <= 2.);
                    let alpha = match (dark, pressed) {
                        (false, false) => 0.08,
                        (false, true) => 0.16,
                        (true, false) => 0.12,
                        (true, true) => 0.22,
                    };
                    let from = if active {
                        reading::tool_sel_fill(&theme)
                    } else {
                        base
                    }
                    .into_rgba8();
                    let to = if active {
                        Color::BLACK
                    } else {
                        reading::ink(&theme)
                    }
                    .into_rgba8();
                    for y in [1, 3, 50] {
                        for ((v, a), b) in px((2. * x) as u32, y).iter().zip(from).zip(to) {
                            let want = (a as f32 * (1. - alpha) + b as f32 * alpha).round() as u8;
                            assert!(v.abs_diff(want) <= 2);
                        }
                    }
                }
            }
            let _ = view.update(
                &[Event::Mouse(mouse::Event::ButtonReleased(
                    mouse::Button::Left,
                ))],
                mouse::Cursor::Unavailable,
                &mut app.renderer,
                &mut clipboard::Null,
                &mut vec![],
            );
        }
    }
}

#[test]
fn more_menu_scrolling_row_pitch_hover_press_seams_and_hidden_tools() {
    use pdf_window::{Bar, Message as P};
    use prev::pdf::viewer::Zoom;

    // 1. In the smallest window the More menu scrolls below bar, widens thumb on hover, reaches bottom Settings….
    let mut app = App::open_pdf("Menu.pdf", five_pages);
    app.frame(TITLE_BAR, Size::new(SMALLEST, 320.), false);
    app.send_pdf(P::Overflow(Some(Bar::Main)));
    let (bounds, _, before) = menu_scroll(&mut app);
    assert!(
        bounds.y == 69.
            && bounds.y + bounds.height <= 311.
            && label_bounds(&mut app, "Page Layout").unwrap().y >= bounds.y
    );
    let thumb_pixels = |app: &mut App| {
        let pic = reading_image(app, false);
        let end = ((bounds.x + bounds.width) * 2.) as u32;
        (end - 28..end - 2)
            .filter(|&x| {
                let p = pic.get_pixel(x, ((bounds.y + 14.) * 2.) as u32).0;
                p[0] < 245 && p[1] < 245 && p[2] < 245
            })
            .count()
    };
    assert_eq!(thumb_pixels(&mut app), 6);
    let edge_pt = iced::Point::new(bounds.x + bounds.width - 7., bounds.y + 12.);
    move_pointer(&mut app, edge_pt);
    std::thread::sleep(Duration::from_millis(65));
    move_pointer(&mut app, edge_pt);
    std::thread::sleep(Duration::from_millis(135));
    assert_eq!(thumb_pixels(&mut app), 12);
    let doc_off = app.offset();
    app.pointer = mouse::Cursor::Available(iced::Point::new(bounds.center_x(), bounds.y + 18.));
    app.mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x: 0., y: -1500. },
    });
    assert!(menu_scroll(&mut app).2.y > before.y && app.offset() == doc_off);
    assert!(
        click_at(&mut app, bounds.center_x(), bounds.y + bounds.height - 12.)
            .iter()
            .any(|m| matches!(m, P::OpenSettings))
    );
    assert!(
        click_at(&mut app, NARROW_MORE.x, NARROW_MORE.y)
            .iter()
            .any(|m| matches!(m, P::Overflow(None)))
    );

    // 2. Standard and overflow rows share exact 26 pt / 33 pt divider pitch.
    app.frame(TITLE_BAR, Size::new(SMALLEST, 700.), false);
    app.send_pdf(P::Overflow(Some(Bar::Main)));
    let (customize, tips) = (prev::fl!("toolbar-customize"), prev::fl!("reading-tips"));
    let undo = label_bounds(&mut app, &prev::fl!("pdf-undo")).unwrap();
    let mut rows = laid_out_labels(&mut app);
    rows.retain(|(_, b)| (b.x - undo.x).abs() < 0.01 && b.y >= undo.y);
    rows.sort_by(|a, b| a.1.y.total_cmp(&b.1.y));
    assert!(
        label_bounds(&mut app, &prev::fl!("reading-tools")).is_some()
            && rows.last().unwrap().0 == tips
    );
    for pair in rows.windows(2) {
        let div = ["Open File", "Page Layout", "Laser Pointer"].contains(&pair[1].0.as_str())
            || pair[1].0 == customize
            || pair[1].0 == tips;
        assert!(
            ((pair[1].1.center_y() - pair[0].1.center_y()) - if div { 33. } else { 26. }).abs()
                < 0.001
        );
    }

    // 3. Hover, press, active anchor, seamless hover across rows, and right-end hover in scrolling More.
    let mut wide = fixture(889.);
    for _ in 0..2 {
        wide.page_action(pdf_window::PageAction::RotateRight);
    }
    wide.shortcut(Action::Undo);
    finish(&mut wide);
    let state = wide.pdf().undo_state();
    assert!(state.undo.is_some() && state.redo.is_some());
    let anchor = more_spot(&mut wide);
    toolbar_click(&mut wide, anchor);
    let bookmark = label_bounds(&mut wide, &prev::fl!("reading-bookmark")).unwrap();
    let sample = iced::Point::new(bookmark.x - 26., bookmark.center_y());
    for (dark, resting, hover, pressed, active_tile) in [
        (
            false,
            [255, 255, 255],
            [237, 231, 223],
            [226, 219, 208],
            [230, 223, 213],
        ),
        (true, [46, 43, 40], [53, 49, 45], [64, 59, 55], [60, 56, 52]),
    ] {
        move_pointer(&mut wide, iced::Point::new(460., 360.));
        assert_eq!(menu_color(&mut wide, dark, sample), resting);
        let tile_spot = anchor - iced::Vector::new(5., 9.);
        let open_anchor = menu_color(&mut wide, dark, tile_spot);
        assert_eq!(open_anchor, active_tile);
        move_pointer(&mut wide, bookmark.center());
        assert_eq!(menu_color(&mut wide, dark, sample), hover);
        wide.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        assert_eq!(menu_color(&mut wide, dark, sample), pressed);
        move_pointer(&mut wide, anchor);
        assert_ne!(menu_color(&mut wide, dark, tile_spot), open_anchor);
        move_pointer(&mut wide, iced::Point::new(460., 360.));
        wide.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    }
    let seam_rows = [
        "Page Layout",
        "Paper",
        "Split View",
        "Reading Locks",
        "Page Tools",
    ]
    .map(|n| label_bounds(&mut wide, n).unwrap());
    let sx = seam_rows[0].x - 6.;
    let mut ys: Vec<f32> = seam_rows.iter().map(|r| r.center_y()).collect();
    for pair in seam_rows.windows(2) {
        let seam = ((pair[0].y + pair[0].height) + pair[1].y) * 0.5;
        ys.extend([seam - 1.0, seam, seam + 1.0]);
    }
    for y in ys {
        move_pointer(&mut wide, iced::Point::new(sx, y));
        let frame = reading_image(&mut wide, false);
        let highlighted = seam_rows
            .iter()
            .filter(|row| {
                [sx - 1., sx, sx + 1.].iter().all(|s| {
                    frame
                        .get_pixel((s * 2.) as u32, (row.center_y() * 2.) as u32)
                        .0[..3]
                        == [237, 231, 223]
                })
            })
            .count();
        assert_eq!(highlighted, 1, "menu hover crossing y={y:.1}");
    }
    toolbar_click_label(&mut wide, "Page Layout");
    let two = label_bounds(&mut wide, &prev::fl!("pdf-view-two-pages")).unwrap();
    let sample = iced::Point::new(two.x - 24., two.center_y());
    move_pointer(&mut wide, two.center());
    assert_eq!(menu_color(&mut wide, false, sample), [237, 231, 223]);
    wide.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    assert_eq!(menu_color(&mut wide, false, sample), [226, 219, 208]);

    // 4. Smallest window More shows every hidden tool, keeps right edge hoverable, and avoids duplicates.
    let mut narrow = search_fixture(SMALLEST, 320.);
    toolbar_click(&mut narrow, NARROW_MORE);
    let (scroll, _, _) = menu_scroll(&mut narrow);
    let pic = reading_image(&mut narrow, false);
    let (cx, cy) = (
        (scroll.center_x() * 2.) as u32,
        ((scroll.y + scroll.height) * 2.) as u32,
    );
    assert!((cx - 10..=cx + 10).any(|x| (cy - 23..cy - 5).any(|y| {
        let [r, g, b, _] = pic.get_pixel(x, y).0;
        r < 180 && g < 160 && b < 145
    })));
    let bmk = label_bounds(&mut narrow, &prev::fl!("reading-bookmark")).unwrap();
    move_pointer(
        &mut narrow,
        iced::Point::new(scroll.x + scroll.width - 24., bmk.center_y()),
    );
    assert_eq!(
        reading_image(&mut narrow, false)
            .get_pixel(((bmk.x - 24.) * 2.) as u32, (bmk.center_y() * 2.) as u32)
            .0[..3],
        [237, 231, 223]
    );
    let points = strip_points(&mut narrow);
    for p in points {
        assert!(
            scroll.contains(p + iced::Vector::new(15., 13.))
                && scroll.contains(p - iced::Vector::new(15., 13.))
        );
    }
    let cmds = points.map(|p| click_at(&mut narrow, p.x, p.y));
    // In the order they have in the bar.
    assert!(
        matches!(
            cmds.each_ref().map(Vec::as_slice),
            [
                [P::OpenReadingAssistant],
                [P::Viewer(PdfMessage::Zoom(Zoom::FitWidth))],
                [P::Viewer(PdfMessage::Zoom(Zoom::FitPage))],
                [P::PageAction(pdf_window::PageAction::RotateRight)],
                [P::ToggleMarkupBar],
                [P::ToggleInspector],
                [P::ShowShareMenu],
            ]
        ),
        "{cmds:?}"
    );
    toolbar_click(&mut narrow, points[1]);
    assert!(
        narrow.viewer().fit == prev::pdf::layout::Fit::Width
            && label_bounds(&mut narrow, &prev::fl!("reading-tools")).is_some()
    );
    toolbar_click(&mut narrow, points[4]);
    assert!(narrow.pdf().markup_bar_shown());

    let mut daily = fixture(889.);
    set_toolbar_layout(&mut daily, TOOLS_LEFT, TOOLS_RIGHT);
    daily.frame(TITLE_BAR, Size::new(SMALLEST, 700.), false);
    toolbar_click(&mut daily, NARROW_MORE);
    let labels = laid_out_labels(&mut daily);
    for title in [
        "Undo",
        "Redo",
        "Add Bookmark",
        "Page Layout",
        "Page Tools",
        "Split View",
    ] {
        assert_eq!(
            labels.iter().filter(|(l, _)| l == title).count(),
            1,
            "{title}"
        );
    }
}

#[test]
fn polished_reading_bar_measures_right_and_keeps_last_title_glyph_ink() {
    load_test_fonts();
    let find = prev::shortcuts::label(Action::Find).unwrap();
    for name in ["Coastal survey.pdf", LONG_TITLE] {
        let mut app = named_fixture(900., name);
        for width in [613., 900., 1512.] {
            app.frame(TITLE_BAR, Size::new(width, 700.), false);
            finish(&mut app);
            app.pointer = mouse::Cursor::Unavailable;
            let expanded = app.pdf().wide_full_screen_bar();
            assert_eq!(expanded, width >= 1280.);
            for dark in [false, true] {
                let img = reading_image(&mut app, dark);
                let runs = ink_runs(&ink_columns(&img, dark, (46., 160.), (12., 42.)), 4.);
                let (sidebar, back) = (runs[0], runs[1]);
                let gap = if expanded {
                    let g = back.0 - sidebar.1;
                    assert!((15.5..=35.).contains(&g));
                    g
                } else {
                    23.
                };
                let menu = prev::title_bar::buttons_ink();
                let off = if expanded { 1. } else { 0.5 };
                assert!((sidebar.0 - menu - gap).abs() <= off);
                assert!((back.0 - sidebar.1 - gap).abs() <= 0.5);
                let (before, after, _) = page_line_gaps(&mut app, dark);
                assert!((before - 5.).abs() <= 0.5 && (after - 5.).abs() <= 0.5);
            }
            let labels = laid_out_labels(&mut app);
            // At 900 it has room beside a short title only.
            if width != 900. {
                assert_eq!(
                    labels.iter().any(|(t, b)| t == &find && b.y < 54.),
                    width >= 900.
                );
            }
            let (shown, bounds) = labels
                .iter()
                .find(|(s, b)| s.ends_with(".pdf") && b.y < 54.)
                .unwrap()
                .clone();
            let page = labels
                .iter()
                .find(|(s, b)| s == &prev::fl!("reading-page") && b.y < 54.)
                .unwrap()
                .1;
            assert!(
                (((bounds.y + page.y + page.height) / 2.) - 27.).abs() <= 0.5
                    && bounds.height < 21.
                    && page.height < 18.
            );
            if name.starts_with("Coastal") && width > 900. {
                assert_eq!(shown, name);
            } else if let Some((prefix, suffix)) = shown.split_once('…') {
                assert!(!prefix.is_empty() && suffix.trim_end_matches(".pdf").chars().count() >= 3);
            }
        }
        app.frame(TITLE_BAR, Size::new(900., 700.), false);
        for number in ["1", "7", "12", "123", "4381"] {
            type_page(&mut app, number);
            let (before, after, _) = page_line_gaps(&mut app, false);
            assert!((before - 5.).abs() <= 0.5 && (after - 5.).abs() <= 0.5);
        }
        for width in [1512., 1728.] {
            app.frame(0., Size::new(width, 700.), true);
            assert!(hand_shown(&mut app));
        }
    }

    // Final glyph of the title keeps its full ink against an unconstrained reference render.
    let name = "Coastal survey.pdf";
    let mut app = named_fixture(1000., name);
    let actual = reading_image(&mut app, false);
    let bounds = label_bounds(&mut app, name).unwrap();
    let theme = &app.prev.theme;
    let label = iced::widget::text(name)
        .font(iced::Font {
            weight: iced::font::Weight::Semibold,
            ..ui::font::TEXT
        })
        .size(15.)
        .shaping(iced::advanced::text::Shaping::Advanced);
    let reference: Element<'_, ()> = iced::widget::container(label)
        .padding(iced::Padding::default().top(bounds.y).left(bounds.x))
        .into();
    let mut view = UserInterface::build(reference, app.size, Cache::default(), &mut app.renderer);
    view.draw(
        &mut app.renderer,
        theme,
        &iced::advanced::renderer::Style {
            text_color: ui::reading::title(theme),
        },
        mouse::Cursor::Unavailable,
    );
    let bytes = app
        .renderer
        .screenshot(Size::new(2000, 1400), 2., ui::Scheme::of(theme).chrome);
    let end = (2. * bounds.x + 2. * bounds.width).round() as u32;
    let mut ink = 0;
    for y in (2. * bounds.y).ceil() as u32..(2. * (bounds.y + bounds.height)).floor() as u32 {
        for x in end - 11..end + 6 {
            let reference = &bytes[(y * 2000 + x) as usize * 4..][..3];
            ink += usize::from(reference != bar_paper(false));
            assert_eq!(&actual.get_pixel(x, y).0[..3], reference);
        }
    }
    assert!(ink > 20);
}

#[test]
fn an_abandoned_page_number_gives_way_to_the_current_page() {
    let current = |app: &App| app.viewer().current;
    let mut plain = fifty_two_pages();
    press_at(&mut plain, 600., 400.);
    scroll_pages(&mut plain, 3);
    let expected = current(&plain);
    assert!(expected >= 2);
    let expected_copy = printed_numbers(&plain.copied());
    for number in ["7", "", "999"] {
        for leave in ["click", "escape", "window", "scroll"] {
            let mut app = fifty_two_pages();
            type_page(&mut app, number);
            match leave {
                "click" => press_at(&mut app, 600., 400.),
                "escape" => app.settle(vec![named_key(keyboard::key::Named::Escape)]),
                "window" => app.settle(vec![Event::Window(window::Event::Unfocused)]),
                _ => {}
            }
            if leave != "scroll" {
                assert_eq!(
                    (current(&app), app.pdf().page_field_text().unwrap()),
                    (0, "1".into())
                );
                press_at(&mut app, 600., 400.);
            }
            scroll_pages(&mut app, 3);
            assert_eq!(
                (current(&app), app.pdf().page_field_text().unwrap()),
                (expected, (expected + 1).to_string())
            );
            assert_eq!(printed_numbers(&app.copied()), expected_copy);
        }
    }
    let mut app = fifty_two_pages();
    type_page(&mut app, "7");
    app.settle(vec![named_key(keyboard::key::Named::Enter)]);
    assert_eq!(
        (current(&app), app.pdf().page_field_text().unwrap()),
        (6, "7".into())
    );
    type_page(&mut app, "999");
    app.settle(vec![named_key(keyboard::key::Named::Enter)]);
    assert_eq!(
        (current(&app), app.pdf().page_field_text().unwrap()),
        (6, "7".into())
    );
}

#[test]
fn abandoned_page_edit_cleanup_does_not_steal_search_focus_or_delete_a_page() {
    let six_sheets = |width: f32| {
        pdf_fixture_with(width, "Six sheets.pdf", |p| {
            numbered_packet(p, &[(612, 792); 6])
        })
    };
    let close_and_verify_six = |app: &mut App, label: &str| {
        let source = app.pdf().path().to_owned();
        app.deliver(vec![Message::CloseRequested(app.id)]);
        for _ in 0..8 {
            finish(app);
            if !app.prev.closing.contains_key(&app.doc()) {
                break;
            }
        }
        assert!(
            !app.prev.closing.contains_key(&app.doc())
                && matches!(app.prev.save_state(app.doc()), SaveState::Saved)
        );
        let reopened = pdf_fixture_with(900., "Reopened.pdf", |p| {
            std::fs::copy(&source, p).unwrap();
        });
        assert_eq!(printed_numbers(&reopened), [1, 2, 3, 4, 5, 6], "{label}");
    };
    let select_second_thumb = |app: &mut App| {
        let y = (65..700)
            .step_by(6)
            .find(|&y| {
                click_at(app, 80., y as f32)
                    .iter()
                    .any(|m| matches!(m, pdf_window::Message::ThumbnailPressed(1)))
            })
            .unwrap();
        press_at(app, 80., y as f32);
        app.send(Message::MouseReleased(app.id));
    };
    let click_search = |app: &mut App| {
        let s = search_bounds(app);
        let hits = click_at(app, s.center_x(), s.center_y());
        app.send_pdf_batch(hits);
        finish(app);
    };
    let type_char = |app: &mut App, ch: &str| {
        let ms = app.pass(&[typed(ch)]);
        app.deliver(ms.clone());
        ms
    };
    let press_backspace = |app: &mut App| -> bool {
        let mut messages = Vec::new();
        let (_, status) =
            app.probe(|p| p.update(&[named_key(keyboard::key::Named::Backspace)], &mut messages));
        let captured = status.as_slice() != [iced::event::Status::Ignored];
        if !captured {
            messages.push(Message::Key(
                app.id,
                Key::Named(keyboard::key::Named::Backspace),
                Modifiers::empty(),
            ));
        }
        app.deliver(messages);
        app.settle(vec![]);
        captured
    };

    for click_before in [false, true] {
        for switch in [false, true] {
            let label = format!("before={click_before} switch={switch}");
            let mut app = six_sheets(900.);
            app.shortcut(Action::Thumbnails);
            app.settle(vec![]);
            select_second_thumb(&mut app);
            app.shortcut(Action::GoToPage);
            finish(&mut app);
            assert!(
                type_char(&mut app, "2").iter().any(|m| matches!(
                    m,
                    Message::Pdf(_, pdf_window::Message::PageInputChanged(_))
                ))
            );
            app.settle(vec![]);
            app.wheel(-800.);
            if !click_before {
                finish(&mut app);
            }
            click_search(&mut app);
            type_char(&mut app, "x");
            assert_eq!(app.viewer().search.query, "x");
            if switch {
                app.settle(vec![Event::Window(window::Event::Unfocused)]);
                assert!(!app.pdf().search_focused());
                app.settle(vec![Event::Window(window::Event::Focused)]);
                assert!(app.pdf().search_focused());
            }
            assert!(press_backspace(&mut app));
            finish(&mut app);
            assert_eq!(app.viewer().search.query, "");
            close_and_verify_six(&mut app, &label);
        }
    }

    let mut app = six_sheets(900.);
    app.shortcut(Action::GoToPage);
    finish(&mut app);
    type_char(&mut app, "2");
    app.settle(vec![]);
    app.wheel(-800.);
    let s = search_bounds(&mut app);
    let hits = click_at(&mut app, s.center_x(), s.center_y());
    app.send_pdf_batch(hits);
    for ch in ["x", "y"] {
        type_char(&mut app, ch);
        finish(&mut app);
    }
    assert_eq!(app.viewer().search.query, "xy");

    for narrow in [762., SMALLEST] {
        let mut app = six_sheets(1512.);
        app.shortcut(Action::Thumbnails);
        app.shortcut(Action::Inspector);
        app.settle(vec![]);
        select_second_thumb(&mut app);
        click_search(&mut app);
        type_char(&mut app, "q");
        assert_eq!(app.viewer().search.query, "q");
        for w in [narrow, 1512.] {
            app.frame(TITLE_BAR, Size::new(w, 700.), false);
            finish(&mut app);
        }
        type_char(&mut app, "x");
        assert!(app.viewer().search.query == "qx" && press_backspace(&mut app));
        finish(&mut app);
        assert_eq!(app.viewer().search.query, "q");
        close_and_verify_six(&mut app, &format!("narrow={narrow}"));
    }
}

#[test]
fn a_hairline_appears_only_when_page_scrolls_under_bar_not_in_top_or_side_margins() {
    load_test_fonts();
    for fullscreen in [false, true] {
        let mut app = fixture(900.);
        if fullscreen {
            app.frame(0., Size::new(1512., 700.), true);
            finish(&mut app);
        }
        app.tell_pdf(PdfMessage::Zoom(prev::pdf::viewer::Zoom::To(0.8)));
        finish_sharp(&mut app);
        app.pointer = mouse::Cursor::Unavailable;
        let canvas = app.scroller().0;
        let top = app.viewer().layout.pages[0].unwrap().y;
        assert_eq!((canvas.y, app.viewer().view.y, top), (54., 0., 16.));
        app.wheel_to(top);
        app.pointer = mouse::Cursor::Unavailable;
        assert!(
            margin_edge_ratio(&mut app, false).abs() < 0.01
                && margin_edge_ratio(&mut app, true).abs() < 0.01
                && page_edge_ratio(&mut app).abs() < 0.01
        );
        let mut shown = vec![];
        for points in [4., 16., 400.] {
            app.pointer = mouse::Cursor::Available(canvas.center());
            let before = app.viewer().view.y;
            app.mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels {
                    x: 0.,
                    y: -(top + points - before),
                },
            });
            app.pointer = mouse::Cursor::Unavailable;
            assert_eq!(
                (app.viewer().view.y, app.scroller().0),
                (top + points, canvas)
            );
            assert!(
                margin_edge_ratio(&mut app, false).abs() < 0.01
                    && margin_edge_ratio(&mut app, true).abs() < 0.01
            );
            shown.push(page_edge_ratio(&mut app));
        }
        assert!(
            (shown[0] - 0.06).abs() < 0.015
                && (shown[1] - 0.12).abs() < 0.015
                && (shown[2] - 0.12).abs() < 0.015
        );
    }

    // Scrolling up into the margin above page 1 keeps the hairline hidden.
    let mut app = fixture(900.);
    app.tell_pdf(PdfMessage::Zoom(prev::pdf::viewer::Zoom::To(0.8)));
    finish_sharp(&mut app);
    let (top, canvas) = (app.viewer().layout.pages[0].unwrap().y, app.scroller().0);
    app.wheel_to(top);
    app.pointer = mouse::Cursor::Available(canvas.center());
    app.mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x: 0., y: top },
    });
    app.pointer = mouse::Cursor::Unavailable;
    assert_eq!(app.viewer().view.y, 0.);
    finish_sharp(&mut app);
    assert!(
        app.viewer().view.y == 0.
            && margin_edge_ratio(&mut app, false).abs() < 0.01
            && margin_edge_ratio(&mut app, true).abs() < 0.01
    );
}

#[test]
fn search_focus_ring_tracks_click_shortcut_escape_outside_and_window_unfocus() {
    let coral_border_pixels = |app: &mut App, dark: bool, bounds: Rectangle| -> usize {
        let img = reading_image(app, dark);
        let x0 = ((bounds.x - 24.).max(0.) * 2.) as u32;
        let x1 = ((bounds.x + bounds.width + 24.).min(app.size.width) * 2.) as u32;
        (12..96u32)
            .flat_map(|y| (x0..x1).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let [r, g, b, _] = img.get_pixel(x, y).0;
                r > g.saturating_add(35) && r > b.saturating_add(45)
            })
            .count()
    };

    let mut app = fixture(900.);
    app.pointer = mouse::Cursor::Unavailable;
    assert!(!app.pdf().search_focused());
    let search = search_bounds(&mut app);
    for dark in [false, true] {
        assert_eq!(coral_border_pixels(&mut app, dark, search), 0);
    }

    let hits = click_at(&mut app, search.center_x(), search.center_y());
    app.send_pdf_batch(hits);
    finish(&mut app);
    assert!(app.pdf().search_focused());
    for dark in [false, true] {
        assert!(coral_border_pixels(&mut app, dark, search) > 100);
    }

    app.settle(vec![named_key(keyboard::key::Named::Escape)]);
    assert!(!app.pdf().search_focused());
    app.shortcut(Action::Find);
    finish(&mut app);
    let ms = app.pass(&[typed("q")]);
    app.deliver(ms);
    assert!(app.pdf().search_focused() && app.viewer().search.query == "q");
    press_at(&mut app, 450., 400.);
    finish(&mut app);
    assert!(!app.pdf().search_focused());

    app.shortcut(Action::Find);
    finish(&mut app);
    let ms = app.pass(&[typed("z")]);
    app.deliver(ms);
    app.settle(vec![Event::Window(window::Event::Unfocused)]);
    assert!(!app.pdf().search_focused());
    app.settle(vec![Event::Window(window::Event::Focused)]);
    assert!(app.pdf().search_focused());
    app.settle(vec![named_key(keyboard::key::Named::Backspace)]);
    assert_eq!(app.viewer().search.query, "");

    let mut narrow = fixture(SMALLEST);
    narrow.frame(TITLE_BAR, Size::new(SMALLEST, 320.), false);
    narrow.shortcut(Action::Inspector);
    finish(&mut narrow);
    let more: Vec<_> = (0..522)
        .filter(|&x| {
            click_at(&mut narrow, x as f32, 23.)
                .iter()
                .any(|m| matches!(m, pdf_window::Message::Overflow(_)))
        })
        .collect();
    // Between the Menu button and Windows' own three.
    assert!(!more.is_empty() && more.iter().all(|x| (46..384).contains(x)));
}

#[test]
fn name_popover_opens_on_filename_only_and_handles_keys() {
    use iced::keyboard::key::Named;
    let mut app = App::open_pdf("Coastal survey.pdf", five_pages);
    for (fullscreen, width) in [(false, 1000.), (true, 1512.)] {
        app.frame(
            if fullscreen { 0. } else { TITLE_BAR },
            Size::new(width, 700.),
            fullscreen,
        );
        let page = label_bounds(&mut app, &prev::fl!("reading-page")).unwrap();
        assert!(
            !click_at(&mut app, page.center_x(), page.center_y())
                .iter()
                .any(|m| matches!(m, pdf_window::Message::ToggleNamePopover))
        );
        let title = label_bounds(&mut app, "Coastal survey.pdf").unwrap();
        let click_title = |app: &mut App| click_at(app, title.center_x(), title.center_y());
        let got = click_title(&mut app);
        assert!(matches!(
            got.as_slice(),
            [pdf_window::Message::ToggleNamePopover]
        ));
        app.send_pdf_batch(got);
        assert!(app.pdf().name_popover_open());
        assert_eq!(
            app.pdf().name_popover_text().as_deref(),
            Some("Coastal survey.pdf")
        );

        let tab = app.pass(&[named_key(Named::Tab)]);
        app.deliver(tab);
        assert!(
            app.pdf().name_popover_open()
                && app.pdf().name_popover_text().as_deref() == Some("Coastal survey.pdf")
        );
        let esc = app.pass(&[named_key(Named::Escape)]);
        app.deliver(esc);
        app.settle(vec![]);
        assert!(!app.pdf().name_popover_open());

        for dismiss in [iced::Point::new(width - 80., 500.), title.center()] {
            let got = click_title(&mut app);
            app.send_pdf_batch(got);
            assert!(app.pdf().name_popover_open());
            let close = click_at(&mut app, dismiss.x, dismiss.y);
            app.send_pdf_batch(close);
            assert!(!app.pdf().name_popover_open());
        }
    }
}

#[test]
fn toolbar_customization_drag_scroll_sync_resize_and_fullscreen_isolation() {
    use pdf_window::{Customize, Message as P};

    // 1. Drag through the real bar saves to settings and updates click target; scroll position survives.
    let mut app = fixture(1000.);
    let path = app._dir.path().join("toolbar-settings.toml");
    app.prev.settings_path = Some(path.clone());
    app.mode(ViewMode::Continuous);
    app.tell_pdf(PdfMessage::GoTo {
        page: 4,
        point: None,
    });
    app.wheel(-35.);
    let before_off = app.offset();
    let rotate = bar_spot(&mut app, |m| matches!(m, P::PageAction(_)));
    let after_fit_page = rotate - iced::Vector::new(20., 0.);
    open_customizing(&mut app);
    let start = label_bounds(&mut app, "Bookmark").unwrap().center();
    begin_toolbar_drag(&mut app, start, after_fit_page);
    app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    finish(&mut app);
    app.prev.drain_preferences();
    assert_eq!(
        Settings::load_from(&path)
            .unwrap()
            .reading_bar
            .unwrap()
            .right,
        [
            "assistant",
            "fit-width",
            "fit-page",
            "bookmark",
            "rotate-right",
            "mark-up",
            "info",
            "share"
        ]
    );
    toolbar_click_label(&mut app, "Done");
    assert_eq!((app.viewer().current, app.offset()), (4, before_off));
    let is_bookmark = |m: &P| matches!(m, P::ReadingShortcut(Action::ToggleBookmark));
    let bookmark = bar_spot(&mut app, is_bookmark);
    assert!((bookmark.x - after_fit_page.x).abs() < 24., "{bookmark:?}");

    // 2. Other windows follow layout edits, and customizing in one window ends customizing in the first.
    let mut app = fixture(889.);
    let other_path = app._dir.path().join("Second PDF.pdf");
    five_pages(&other_path);
    let task = app.prev.open_document(other_path);
    app.absorb(task);
    let other = *app.prev.windows.keys().find(|&&id| id != app.id).unwrap();
    open_customizing(&mut app);
    let tile = label_bounds(&mut app, "Bookmark").unwrap().center();
    toolbar_click(&mut app, tile);
    finish(&mut app);
    let first_layout = app.pdf().reading_bar_layout().clone();
    assert_eq!(
        first_layout.to_settings().unwrap().right.last().unwrap(),
        "bookmark"
    );
    assert_eq!(
        app.prev
            .pdf_mut(app.prev.doc(other))
            .unwrap()
            .reading_bar_layout(),
        &first_layout
    );
    let first_id = app.id;
    app.id = other;
    finish(&mut app);
    app.deliver(vec![Message::Pdf(
        app.prev.doc(other),
        P::Customize(Customize::Open),
    )]);
    assert!(
        app.pdf().is_customizing()
            && !app
                .prev
                .pdf_mut(app.prev.doc(first_id))
                .unwrap()
                .is_customizing()
    );

    // 3. Widening during customize edits only the wide/full-screen bar, never the hidden compact bar.
    let mut app = fixture(889.);
    app.prev.settings_path = Some(app._dir.path().join("resize-toolbar.toml"));
    let compact = app.pdf().reading_bar_layout().clone();
    open_customizing(&mut app);
    let wide = Size::new(1440., 800.);
    app.deliver(vec![Message::Resized(app.id, wide)]);
    app.frame(TITLE_BAR, wide, false);
    finish(&mut app);
    assert!(
        app.pdf().wide_full_screen_bar()
            && label_bounds(&mut app, &prev::fl!("toolbar-customize-title-full-screen")).is_some()
    );
    toolbar_click_label(&mut app, "Laser Pointer");
    finish(&mut app);
    assert_eq!(app.pdf().reading_bar_layout(), &compact);
    assert!(
        app.pdf()
            .full_screen_bar_layout()
            .to_settings()
            .unwrap()
            .right
            .iter()
            .any(|s| s == "laser")
    );
    toolbar_click_label(&mut app, "Done");
    app.frame(0., wide, true);
    finish(&mut app);
    assert!(
        app.pdf()
            .full_screen_bar_layout()
            .to_settings()
            .unwrap()
            .right
            .iter()
            .any(|s| s == "laser")
    );

    // 4. Expanded fullscreen leaves windowed customizing and offers isolated fullscreen customize.
    let mut app = fixture(889.);
    let before_win = app.pdf().reading_bar_layout().clone();
    open_customizing(&mut app);
    app.frame(0., Size::new(1512., 700.), true);
    assert!(!app.pdf().is_customizing());
    let more = more_spot(&mut app);
    toolbar_click(&mut app, more);
    assert!(
        label_bounds(&mut app, "Page Layout").is_some()
            && label_bounds(&mut app, "Customize Toolbar…").is_some()
    );
    toolbar_click_label(&mut app, "Customize Toolbar…");
    assert!(
        app.pdf().is_customizing()
            && label_bounds(&mut app, &prev::fl!("toolbar-customize-title-full-screen")).is_some()
    );
    let tile = label_bounds(&mut app, "Laser Pointer").unwrap().center();
    toolbar_click(&mut app, tile);
    finish(&mut app);
    assert_eq!(
        app.pdf()
            .full_screen_bar_layout()
            .to_settings()
            .unwrap()
            .right
            .last()
            .map(String::as_str),
        Some("laser")
    );
    assert!(
        app.pdf().reading_bar_layout() == &before_win
            && app.prev.settings.reading_bar.is_none()
            && app.prev.settings.reading_bar_full_screen.is_some()
    );
    app.frame(TITLE_BAR, Size::new(889., 700.), false);
    assert!(!app.pdf().is_customizing() && app.pdf().reading_bar_layout() == &before_win);
    app.frame(0., Size::new(889., 700.), true);
    open_customizing(&mut app);
    assert!(label_bounds(&mut app, &prev::fl!("toolbar-customize-title")).is_some());
}

#[test]
fn compact_search_dropdown_shortcuts_exclusivity_clear_and_resize() {
    let mut app = search_fixture(SMALLEST, 320.);
    // A corner of the Search button.
    let (x, y) = (2 * COMPACT_SEARCH.x as u32 + 22, 34);
    let idle = reading_image(&mut app, false).get_pixel(x, y).0;
    toolbar_click(&mut app, COMPACT_SEARCH);
    assert!(app.pdf().search_focused());
    type_text_in_app(&mut app, "glucose");
    finish(&mut app);
    assert!(query(&app) == "glucose" && label_bounds(&mut app, "1 of 12").is_some());
    app.settle(vec![named_key(keyboard::key::Named::Escape)]);
    assert!(
        !app.pdf().search_focused()
            && label_bounds(&mut app, "1 of 12").is_none()
            && query(&app).is_empty()
    );
    app.pointer = mouse::Cursor::Unavailable;
    assert_eq!(reading_image(&mut app, false).get_pixel(x, y).0, idle);
    assert!(app.viewer().search.matches.is_empty());
    app.shortcut(Action::Find);
    type_text_in_app(&mut app, "glucose");
    finish(&mut app);
    toolbar_click(&mut app, COMPACT_SEARCH);
    app.shortcut(Action::FindNext);
    assert_eq!(app.viewer().search.current, Some(1));
    app.shortcut(Action::FindPrevious);
    assert!(app.viewer().search.current == Some(0) && !app.pdf().search_focused());
    app.shortcut(Action::Find);
    assert!(app.pdf().search_focused());
    type_text_in_app(&mut app, "q");
    assert_eq!(query(&app), "q");

    // Escape closes dropdown while leaving active text selection intact.
    let mut sel = search_fixture(SMALLEST, 320.);
    sel.shortcut(Action::SelectAll);
    let selection = sel.viewer().selection();
    assert!(selection.is_some());
    sel.shortcut(Action::Find);
    sel.settle(vec![named_key(keyboard::key::Named::Escape)]);
    assert!(!sel.pdf().search_focused() && sel.viewer().selection() == selection);
    sel.shortcut(Action::Escape);
    assert!(sel.viewer().selection().is_none());

    // Search, More, Name, and in-progress Rename stay mutually exclusive.
    let mut exc = search_fixture(SMALLEST, 320.);
    let name = bar_spot(&mut exc, |m| {
        matches!(m, pdf_window::Message::ToggleNamePopover)
    });
    let name = name - iced::Vector::new(0., 8.);
    exc.shortcut(Action::Find);
    toolbar_click(&mut exc, NARROW_MORE);
    assert!(!exc.pdf().search_focused() && label_bounds(&mut exc, "Tools").is_some());
    exc.shortcut(Action::Find);
    assert!(exc.pdf().search_focused() && label_bounds(&mut exc, "Tools").is_none());
    toolbar_click(&mut exc, name);
    assert!(exc.pdf().name_popover_phase().is_some() && !exc.pdf().search_focused());
    exc.shortcut(Action::Find);
    assert!(exc.pdf().name_popover_phase().is_none() && exc.pdf().search_focused());
    toolbar_click(&mut exc, name);
    let target = exc.pdf().path().with_file_name("Renamed fixture.pdf");
    let _rename = exc.prev.pdf_mut(exc.doc()).unwrap().begin_rename(target);
    assert!(exc.pdf().rename_in_progress());
    toolbar_click(&mut exc, COMPACT_SEARCH);
    exc.shortcut(Action::Find);
    assert!(!exc.pdf().search_focused() && exc.pdf().rename_in_progress());

    // Clear keeps dropdown open & focused; resize preserves query and focus state.
    let mut app = search_fixture(SMALLEST, 320.);
    app.shortcut(Action::Find);
    type_text_in_app(&mut app, "glu");
    app.frame(TITLE_BAR, Size::new(600., 320.), false);
    assert!(app.pdf().search_focused());
    type_text_in_app(&mut app, "cose");
    app.frame(TITLE_BAR, Size::new(SMALLEST, 320.), false);
    finish(&mut app);
    assert!(query(&app) == "glucose" && app.pdf().search_focused());
    let status = label_bounds(&mut app, "1 of 12").unwrap();
    let cleared = (0..522)
        .find(|&x| {
            click_at(&mut app, x as f32, status.center_y())
                .iter()
                .any(|m| matches!(m, pdf_window::Message::ClearSearch))
        })
        .unwrap();
    toolbar_click(
        &mut app,
        iced::Point::new(cleared as f32, status.center_y()),
    );
    assert!(query(&app).is_empty() && app.pdf().search_focused());
    type_text_in_app(&mut app, "glucose");
    app.shortcut(Action::Escape);
    for w in [600., SMALLEST] {
        app.frame(TITLE_BAR, Size::new(w, 320.), false);
        assert!(query(&app).is_empty() && !app.pdf().search_focused());
    }
}

#[test]
fn default_fit_width_scales_on_resize_and_manual_zoom_stays_intact() {
    use prev::pdf::{layout::Fit, viewer::Zoom};
    let mut app = fixture(900.);
    assert_eq!(app.viewer().fit, Fit::Width);
    let wide_page = app.viewer().layout.pages[0].unwrap().width;
    app.frame(TITLE_BAR, Size::new(500., 700.), false);
    finish(&mut app);
    let narrow_page = app.viewer().layout.pages[0].unwrap().width;
    assert!(app.viewer().fit == Fit::Width && narrow_page < wide_page && narrow_page <= 500.);
    app.frame(TITLE_BAR, Size::new(950., 700.), false);
    finish(&mut app);
    app.tell_pdf(PdfMessage::Zoom(Zoom::To(0.8)));
    finish(&mut app);
    for w in [1100., 920., 500.] {
        app.frame(TITLE_BAR, Size::new(w, 700.), false);
        finish(&mut app);
        assert!(matches!(app.viewer().fit, Fit::Zoom(z) if (z - 0.8).abs() < 0.01));
    }
}

#[test]
fn sidebar_inspector_and_more_show_coral_active_tile_when_open() {
    use pdf_window::{Bar, Message as P, Sidebar};
    let mut app = fixture(1200.);
    app.pointer = mouse::Cursor::Unavailable;
    let span = |app: &mut App, range: std::ops::Range<u32>, check: fn(&P) -> bool| {
        let hits: Vec<u32> = range
            .step_by(4)
            .filter(|&x| click_at(app, x as f32, 27.).iter().any(check))
            .collect();
        app.pointer = mouse::Cursor::Unavailable;
        (hits[0] * 2)..=(*hits.last().unwrap() * 2)
    };
    let sidebar = span(&mut app, 0..1200, |m| matches!(m, P::ShowSidebar(Some(_))));
    let init_more = span(&mut app, 0..1200, |m| matches!(m, P::Overflow(Some(_))));
    assert!(!has_active_tile(&mut app, sidebar.clone()) && !has_active_tile(&mut app, init_more));

    app.send_pdf(P::ShowSidebar(Some(Sidebar::Thumbnails)));
    assert!(has_active_tile(&mut app, sidebar));
    app.send_pdf(P::ToggleInspector);
    let info = span(&mut app, 0..1200, |m| matches!(m, P::ToggleInspector));
    assert!(has_active_tile(&mut app, info));
    let more = span(&mut app, 0..1200, |m| matches!(m, P::Overflow(Some(_))));
    app.send_pdf(P::Overflow(Some(Bar::Main)));
    assert!(has_active_tile(&mut app, more));
}

#[test]
fn package_a_customization_bookmarks_link_cursor_and_filename_tile() {
    use pdf_window::{Bar, Customize, Message as P, Sidebar};

    // 1. Customization routes drags, suppresses title-bar drag, restores title area, and ends on focus/Esc/resize/fullscreen.
    let mut app = fixture(889.);
    set_toolbar_layout(&mut app, &[], &["bookmark"]);
    let bookmark = bar_spot(&mut app, |m| {
        matches!(m, P::ReadingShortcut(Action::ToggleBookmark))
    });
    open_customizing(&mut app);
    assert!(
        iced_runtime::task::into_stream(
            app.prev
                .update_inner(Message::Pdf(app.doc(), P::ReadingBarPressed))
        )
        .is_none()
    );
    begin_toolbar_drag(&mut app, bookmark, bookmark + iced::Vector::new(0., 30.));
    assert!(
        app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            .iter()
            .all(|m| !matches!(m, Message::Pdf(_, P::ReadingBarPressed)))
    );
    finish(&mut app);
    assert!(
        app.pdf()
            .reading_bar_layout()
            .to_settings()
            .unwrap()
            .right
            .is_empty()
    );
    toolbar_click_label(&mut app, "Done");
    assert!(
        !app.pdf().is_customizing()
            && click_at(&mut app, 60., 27.)
                .iter()
                .any(|m| matches!(m, P::ReadingBarPressed))
    );
    for ending in [
        Message::WindowUnfocused(app.id),
        Message::Key(
            app.id,
            Key::Named(keyboard::key::Named::Escape),
            Modifiers::empty(),
        ),
        Message::Resized(app.id, Size::new(800., 700.)),
        Message::ModeKnown(app.id, window::Mode::Fullscreen),
    ] {
        app.send_pdf(P::Customize(Customize::Open));
        assert!(app.pdf().is_customizing());
        app.deliver(vec![ending]);
        assert!(!app.pdf().is_customizing());
    }

    // 2. Bookmark toggle, inline rename, Esc discard, blank fallback, and sidebar switch.
    {
        let _file = bookmark_file_lock();
        let mut bmk = bookmark_fixture();
        let path = bmk.pdf().path().to_path_buf();
        let read = || {
            prev_store::bookmarks::BookmarkStore::load_from(
                &prev_store::bookmarks::default_path().unwrap(),
            )
            .get(&path)
            .to_vec()
        };
        bmk.send_pdf(P::Overflow(Some(Bar::Main)));
        toolbar_click_label(&mut bmk, "Add Bookmark");
        assert!(
            read()[0].title == "Chapter One" && label_bounds(&mut bmk, "Remove Bookmark").is_some()
        );
        toolbar_click_label(&mut bmk, "Remove Bookmark");
        assert!(read().is_empty() && label_bounds(&mut bmk, "Add Bookmark").is_some());
        bmk.send_pdf_batch(vec![
            P::Overflow(None),
            P::ToggleBookmark(1),
            P::ShowSidebar(Some(Sidebar::Bookmarks)),
        ]);
        assert!(label_bounds(&mut bmk, "Chapter Two").is_some());
        assert!(
            label_bounds(&mut bmk, &prev::fl!("pdf-bookmark-page-badge", page = "ii")).is_some()
        );
        bmk.send_pdf(P::RenameBookmark(1));
        assert!(bmk.pdf().is_typing());
        bmk.shortcut(Action::ToggleBookmark);
        assert_eq!(read().len(), 1);
        bmk.settle(vec![typed("A"), named_key(keyboard::key::Named::Enter)]);
        assert!(!bmk.pdf().is_typing() && read()[0].title == "A");
        bmk.send_pdf_batch(vec![
            P::RenameBookmark(1),
            P::BookmarkTitleChanged("discarded".into()),
        ]);
        bmk.deliver(vec![Message::EscapeCaptured(bmk.id)]);
        assert!(!bmk.pdf().is_typing() && read()[0].title == "A");
        bmk.send_pdf_batch(vec![
            P::RenameBookmark(1),
            P::BookmarkTitleChanged("  ".into()),
            P::SaveBookmarkTitle,
        ]);
        assert!(read()[0].title.is_empty());
        assert!(label_bounds(&mut bmk, &prev::fl!("pdf-bookmark-page", page = "ii")).is_some());
        assert!(
            label_bounds(&mut bmk, &prev::fl!("pdf-bookmark-page-badge", page = "ii")).is_none()
        );
        bmk.send_pdf_batch(vec![
            P::RenameBookmark(1),
            P::ShowSidebar(Some(Sidebar::Contents)),
        ]);
        assert!(!bmk.pdf().is_typing());

        // 3. Unfocused canvas resolves PDF link cursor.
        bmk.tell_pdf(PdfMessage::GoTo {
            page: 0,
            point: None,
        });
        finish(&mut bmk);
        bmk.deliver(vec![Message::WindowUnfocused(bmk.id)]);
        let canvas = bmk.scroller().0;
        let (x, y) = {
            let v = bmk.viewer();
            let page = v.layout.pages[0].unwrap();
            let scale = page.width / v.info.page_sizes[0].width;
            (
                canvas.x + page.x + 120. * scale - v.view.x,
                canvas.y + page.y + 85. * scale - v.view.y,
            )
        };
        move_pointer(&mut bmk, iced::Point::new(x, y));
        assert_eq!(reading_cursor(&mut bmk), mouse::Interaction::Alias);
    }

    // 4. Filename tile shows hover, press, and active colors without shifting text.
    for (dark, hover, pressed, active) in [
        (false, [233, 229, 223], [221, 216, 210], [230, 223, 213]),
        (true, [54, 51, 48], [69, 65, 62], [60, 56, 52]),
    ] {
        let mut f = fixture(1000.);
        let label = label_bounds(&mut f, "Coastal survey.pdf").unwrap();
        let sample = iced::Point::new(label.x + label.width + 3., label.center_y());
        let rest = menu_color(&mut f, dark, sample);
        let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 1);
        move_pointer(&mut f, label.center());
        assert_eq!(reading_cursor(&mut f), mouse::Interaction::Pointer);
        let hovered = menu_color(&mut f, dark, sample);
        assert!(hovered != rest && near(hovered, hover));
        f.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        assert!(near(menu_color(&mut f, dark, sample), pressed));
        f.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        assert!(
            f.pdf().name_popover_open()
                && menu_color(&mut f, dark, sample) == active
                && label_bounds(&mut f, "Coastal survey.pdf") == Some(label)
        );
    }
}
