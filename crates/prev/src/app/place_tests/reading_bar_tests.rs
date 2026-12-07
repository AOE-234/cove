//! Pictures and pointer checks in the app's real document view, with a
//! disposable document and no OS window or native actions.
use super::*;
mod other_formats;
use std::time::{Duration, Instant};

fn fixture(width: f32) -> App {
    named_fixture(width, "Coastal survey.pdf")
}

fn named_fixture(width: f32, name: &str) -> App {
    let mut app = App::open_with(
        name,
        |path| {
            if let Some(source) = std::env::var_os("PREV_READING_FIXTURE") {
                std::fs::copy(source, path).unwrap();
            } else {
                numbered_packet(path, &[(612, 792); 12]);
            }
        },
        |app, opening| {
            app.held = Some(Held::new());
            app.absorb(opening);
        },
    );
    app.frame(TITLE_BAR, Size::new(width, 700.), false);
    app.deliver(vec![Message::ScaleFactor(app.id, 2.)]);
    finish(&mut app);
    app
}

fn finish(app: &mut App) {
    use iced::advanced::Renderer as _;
    let start = Instant::now();
    let mut quiet = start;
    loop {
        let held = app.held.as_mut().unwrap();
        held.pool.run_until_stalled();
        while let Ok(action) = held.receiver.try_recv() {
            match action {
                iced_runtime::Action::Image(iced_runtime::image::Action::Allocate(
                    handle,
                    sender,
                )) => {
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
            let batch = std::mem::take(&mut app.ready);
            app.deliver(batch);
            app.settle(vec![]);
            quiet = Instant::now();
        }
        let ready = match &app.prev.windows[&app.id].active_tab().content {
            Content::Document(doc) => {
                doc.pdf.as_ref().is_some_and(|p| p.viewer().is_some())
                    || doc.images.as_ref().is_some_and(|p| {
                        p.shown_image().is_some()
                            && p.save_state() != prev::saving::SaveState::Saving
                    })
                    || doc.markdown.as_ref().is_some_and(|p| p.counts().0 > 0)
            }
            _ => false,
        };
        if quiet.elapsed() > Duration::from_millis(300) && ready {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(40),
            "fixture never settled"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn reading_image(app: &mut App, dark: bool) -> ::image::RgbaImage {
    app.prev.theme = ui::scheme::theme("Reading".into(), Color::from_rgb8(184, 87, 59), dark, true);
    let theme = app.prev.theme.clone();
    let mut view = UserInterface::build(
        app.prev.view(app.id),
        app.size,
        app.cache.take().unwrap_or_default(),
        &mut app.renderer,
    );
    let _ = view.update(
        &[Event::Window(
            window::Event::RedrawRequested(Instant::now()),
        )],
        app.pointer,
        &mut app.renderer,
        &mut clipboard::Null,
        &mut vec![],
    );
    view.draw(
        &mut app.renderer,
        &theme,
        &iced::advanced::renderer::Style {
            text_color: theme.palette().text,
        },
        app.pointer,
    );
    let px = Size::new((app.size.width * 2.) as u32, (2. * app.size.height) as u32);
    let rgba = app.renderer.screenshot(px, 2., theme.palette().background);
    app.cache = Some(view.into_cache());
    ::image::RgbaImage::from_raw(px.width, px.height, rgba).unwrap()
}

fn capture(app: &mut App, dark: bool, out: &Path, name: &str) {
    reading_image(app, dark)
        .save(out.join(format!(
            "{name}-{}-{}.png",
            app.size.width,
            if dark { "dark" } else { "light" }
        )))
        .unwrap();
}

#[test]
#[ignore = "writes Retina pictures to PREV_READING_PICTURES"]
fn reading_bar_pictures() {
    let out = PathBuf::from(std::env::var_os("PREV_READING_PICTURES").unwrap());
    std::fs::create_dir_all(&out).unwrap();
    {
        let mut system = iced::advanced::graphics::text::font_system()
            .write()
            .unwrap();
        for font in ui::reading::fonts() {
            system.load_font(font);
        }
    }
    if let Some(file) = std::env::var_os("PREV_READING_FIXTURE") {
        let inputs = Path::new(&file).parent().unwrap();
        for (name, kind) in [
            ("Coastal ridge.png", "photo"),
            ("Survey notes.md", "markdown"),
        ] {
            let mut app = App::open_with(
                name,
                |path| {
                    std::fs::copy(inputs.join(name), path).unwrap();
                    if kind == "markdown" {
                        std::fs::copy(inputs.join("ridge.png"), path.with_file_name("ridge.png"))
                            .unwrap();
                    }
                },
                |app, opening| {
                    app.held = Some(Held::new());
                    app.absorb(opening);
                },
            );
            for width in [900., 1500.] {
                app.frame(TITLE_BAR, Size::new(width, 700.), false);
                app.deliver(vec![Message::ScaleFactor(app.id, 2.)]);
                finish(&mut app);
                for dark in [false, true] {
                    capture(&mut app, dark, &out, kind);
                }
            }
        }
    }
    for width in [900., 1500.] {
        let mut app = fixture(width);
        app.shortcut(Action::Thumbnails);
        app.tell_pdf(PdfMessage::Zoom(prev::pdf::viewer::Zoom::FitWidth));
        finish(&mut app);
        for dark in [false, true] {
            capture(&mut app, dark, &out, "reader");
        }
        let gap = if width == 900. { 17. } else { 24. };
        use ui::reading::Glyph::*;
        let w: f32 = [Assistant, Width, Page, Rotate, Pen, Info, Share, More]
            .iter()
            .map(|g| g.width())
            .sum();
        let right = width - 8. - gap / 2.;
        let assistant = right - 7. * gap - w + Assistant.width() / 2.;
        app.pointer = mouse::Cursor::Available(iced::Point::new(assistant, 23.));
        app.settle(vec![Event::Mouse(mouse::Event::CursorMoved {
            position: app.pointer.position().unwrap(),
        })]);
        std::thread::sleep(Duration::from_millis(500));
        capture(&mut app, false, &out, "hover");
        app.pointer = mouse::Cursor::Unavailable;
        app.deliver(vec![Message::Pdf(
            app.doc(),
            pdf_window::Message::Overflow(Some(pdf_window::Bar::Main)),
        )]);
        app.settle(vec![]);
        capture(&mut app, false, &out, "more");
        app.deliver(vec![
            Message::Pdf(app.doc(), pdf_window::Message::Overflow(None)),
            Message::Pdf(app.doc(), pdf_window::Message::ToggleMarkupBar),
        ]);
        app.settle(vec![]);
        capture(&mut app, false, &out, "marking");
        if width == 900. {
            app.prev.windows.get_mut(&app.id).unwrap().settings_open = true;
            app.prev.settings_tab = settings_view::SettingsTab::Assistant;
            capture(&mut app, false, &out, "choose-app-settings");
        }
    }
}

fn click_at(app: &mut App, x: f32, y: f32) -> Vec<pdf_window::Message> {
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
#[test]
fn pen_tile_follows_the_markup_row_in_windowed_and_full_screen_bars() {
    use pdf_window::Message::ToggleMarkupBar;
    let mut app = App::open_pdf("Coastal survey.pdf", five_pages);
    for (fullscreen, width, pen_x) in [(false, 900., 739_u32), (true, 1512., 1342)] {
        app.frame(
            if fullscreen { 0. } else { TITLE_BAR },
            Size::new(width, 700.),
            fullscreen,
        );
        for (step, open) in [false, true, false].into_iter().enumerate() {
            if step > 0 {
                let hits = click_at(&mut app, pen_x as f32, 27.);
                assert!(matches!(hits.as_slice(), [ToggleMarkupBar]), "{hits:?}");
                app.deliver(
                    hits.into_iter()
                        .map(|m| Message::Pdf(app.doc(), m))
                        .collect(),
                );
                app.settle(vec![]);
            }
            app.pointer = mouse::Cursor::Unavailable;
            assert_eq!(app.pdf().markup_bar_shown(), open);
            let image = reading_image(&mut app, false);
            // Look for the active warm-stone tile inside the Pen hit area at 2×.
            let coral = (2 * pen_x - 12..2 * pen_x + 12)
                .any(|x| (34..58).any(|y| image.get_pixel(x, y).0 == [232, 227, 220, 255]));
            assert_eq!(coral, open, "Pen at {width} points after {step} clicks");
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
    let y = 27.;
    macro_rules! check {
        ($x:expr, $m:pat) => {{
            let got = click_at(&mut app, $x, y);
            assert!(matches!(got.as_slice(), [$m]), "{:?} at {}", got, $x);
        }};
    }
    check!(98., P::ShowSidebar(Some(pdf_window::Sidebar::Thumbnails)));
    check!(142., P::Viewer(PdfMessage::Back));
    assert!(click_at(&mut app, 174., y).is_empty());
    app.tell_pdf(PdfMessage::Back);
    check!(174., P::Viewer(PdfMessage::Forward));
    check!(576., P::OpenReadingAssistant);
    check!(618., P::Viewer(PdfMessage::Zoom(Zoom::FitWidth)));
    check!(658., P::Viewer(PdfMessage::Zoom(Zoom::FitPage)));
    check!(698., P::PageAction(pdf_window::PageAction::RotateRight));
    check!(739., P::ToggleMarkupBar);
    check!(780., P::ToggleInspector);
    check!(821., P::ShowShareMenu);
    check!(868., P::Overflow(Some(pdf_window::Bar::Main)));
    // A press on Rotate cannot turn into a choice from More after narrowing.
    app.pointer = mouse::Cursor::Available(iced::Point::new(698., y));
    app.pass(&[Event::Mouse(mouse::Event::ButtonPressed(
        mouse::Button::Left,
    ))]);
    app.frame(TITLE_BAR, Size::new(420., 600.), false);
    app.pointer = mouse::Cursor::Available(iced::Point::new(390., y));
    assert!(
        app.pass(&[Event::Mouse(mouse::Event::ButtonReleased(
            mouse::Button::Left
        ))])
        .is_empty()
    );
}

/// Locate the labels as iced actually laid them out, including menu overlays.
fn laid_out_labels(app: &mut App) -> Vec<(String, Rectangle)> {
    struct Labels(Vec<(String, Rectangle)>);
    impl Operation for Labels {
        fn traverse(&mut self, f: &mut dyn FnMut(&mut dyn Operation)) {
            f(self)
        }
        fn text(&mut self, _: Option<&iced::widget::Id>, bounds: Rectangle, text: &str) {
            self.0.push((text.into(), bounds));
        }
    }
    let mut view = UserInterface::build(
        app.prev.view(app.id),
        app.size,
        app.cache.take().unwrap_or_default(),
        &mut app.renderer,
    );
    let mut labels = Labels(Vec::new());
    view.operate(&app.renderer, &mut labels);
    app.cache = Some(view.into_cache());
    labels.0
}

fn label_bounds(app: &mut App, name: &str) -> Option<Rectangle> {
    laid_out_labels(app)
        .into_iter()
        .rev()
        .find(|(text, _)| text == name)
        .map(|(_, bounds)| bounds)
}

fn click_label(app: &mut App, name: &str) -> Vec<pdf_window::Message> {
    let bounds = label_bounds(app, name).unwrap_or_else(|| panic!("Missing {name}"));
    click_at(app, bounds.center_x(), bounds.center_y())
}
#[test]
fn reading_menu_and_marking_strip_deliver_their_named_commands() {
    use pdf_window::{Bar, Menu, Message as P, PageAction};
    use prev::pdf::{markup::Tool, viewer::editing::EditMessage as E};
    let mut app = App::open_pdf("Review.pdf", five_pages);
    app.page_action(PageAction::RotateRight); // one undoable command
    let more = P::Overflow(Some(Bar::Main));
    app.deliver(vec![Message::Pdf(app.doc(), more.clone())]);
    app.settle(vec![]);
    macro_rules! pick {
        ($label:expr,$pattern:pat) => {{
            let mut got = click_label(&mut app, &$label);
            got.retain(|m| !matches!(m, P::Overflow(None)));
            assert!(
                matches!(got.as_slice(), [$pattern]),
                "{} sent {:?}",
                $label,
                got
            );
        }};
    }
    pick!(
        prev::fl!("reading-one-page"),
        P::ModeSelected(pdf_window::ModeChoice(ViewMode::Continuous))
    );
    pick!(
        prev::fl!("pdf-view-two-pages"),
        P::ModeSelected(pdf_window::ModeChoice(ViewMode::TwoPages))
    );
    assert!(
        label_bounds(&mut app, &prev::fl!("reading-one")).is_none(),
        "non-scrolling One page mode must not appear in More menu"
    );
    assert!(
        label_bounds(&mut app, &prev::fl!("reading-scrolling")).is_none(),
        "redundant Scrolling label must not appear in More menu"
    );
    assert!(label_bounds(&mut app, &prev::fl!("reading-built-in-assistant")).is_none());
    assert!(label_bounds(&mut app, &prev::fl!("reading-other-toolbars")).is_none());
    pick!(prev::fl!("reading-tips"), P::Tips(true));
    pick!(prev::fl!("pdf-undo"), P::ReadingShortcut(Action::Undo));
    pick!(
        prev::fl!("pdf-rotate-left"),
        P::PageAction(PageAction::RotateLeft)
    );
    pick!(
        prev::fl!("reading-bookmark"),
        P::ReadingShortcut(Action::ToggleBookmark)
    );
    pick!(prev::fl!("menu-print"), P::Print);
    pick!(prev::fl!("menu-export"), P::PageAction(PageAction::Export));
    app.deliver(vec![Message::Pdf(app.doc(), P::Overflow(None))]);
    app.shortcut(Action::Undo);
    app.deliver(vec![Message::Pdf(app.doc(), more)]);
    app.settle(vec![]);
    pick!(prev::fl!("pdf-redo"), P::ReadingShortcut(Action::Redo));
    app.deliver(vec![
        Message::Pdf(app.doc(), P::Overflow(None)),
        Message::Pdf(app.doc(), P::ToggleMarkupBar),
    ]);
    app.settle(vec![]);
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
        prev::fl!("markup-tool-note"),
        P::Edit(E::SetTool(Tool::Note))
    );
    pick!(
        prev::fl!("markup-tool-sign"),
        P::Menu(Some(Menu::Signatures))
    );
    pick!(
        prev::fl!("markup-tool-redact"),
        P::Edit(E::SetTool(Tool::Redact))
    );
}

#[test]
fn reading_bar_preserves_the_original_pages_menu_at_ordinary_and_minimum_width() {
    use pdf_window::{Bar, Message as P, PageAction};
    for width in [420., 900.] {
        let mut app = App::open_pdf("Page commands.pdf", five_pages);
        app.frame(TITLE_BAR, Size::new(width, 700.), false);
        app.deliver(vec![Message::Pdf(app.doc(), P::Overflow(Some(Bar::Main)))]);
        app.settle(vec![]);
        // Open the nested dropdown by its rendered anchor, then click its entries.
        let got = click_label(&mut app, &prev::fl!("reading-page-tools"));
        assert!(
            matches!(got.as_slice(), [P::PinPageTools]),
            "Pages did not open: {got:?}"
        );
        app.deliver(
            got.into_iter()
                .map(|m| Message::Pdf(app.doc(), m))
                .collect(),
        );
        app.settle(vec![]);
        for (label, expected) in [
            (prev::fl!("pages-insert-blank"), PageAction::InsertBlank),
            (prev::fl!("pages-insert-file"), PageAction::InsertFile),
            (prev::fl!("pages-copy", count = 1), PageAction::Copy),
            (prev::fl!("pages-select-all"), PageAction::SelectAll),
            (prev::fl!("pages-delete", count = 1), PageAction::Delete),
        ] {
            let got = click_label(&mut app, &label);
            assert!(
                got.iter()
                    .any(|m| matches!(m,P::PageAction(action) if *action==expected)),
                "{width} {label}: {got:?}"
            );
        }
    }
}

#[test]
fn shared_document_buttons_keep_their_mac_actions_and_photo_identity() {
    use image_window::Message as I;
    use markdown::Message as M;
    fn write_photo(path: &Path) {
        ::image::RgbImage::from_pixel(80, 60, ::image::Rgb([92, 140, 168]))
            .save(path)
            .unwrap();
    }
    fn click(app: &mut App, x: f32) -> Vec<Message> {
        app.pointer = mouse::Cursor::Available(iced::Point::new(x, 27.));
        app.pass(&[
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ])
    }
    let mut app = App::open_with("First.png", write_photo, |app, work| {
        app.held = Some(Held::new());
        app.absorb(work);
    });
    let second = app._dir.path().join("Second.png");
    write_photo(&second);
    let files = [app._dir.path().join("First.png"), second]
        .into_iter()
        .map(|p| {
            let Some(FileKind::Image(format)) = filetype::detect_path(&p).unwrap() else {
                panic!("image")
            };
            (p, Source::Raster(format))
        })
        .collect();
    let (images, loading) = ImageWindow::open(files);
    let Content::Document(doc) = &mut app
        .prev
        .windows
        .get_mut(&app.id)
        .unwrap()
        .active_tab_mut()
        .content
    else {
        panic!("document")
    };
    doc.images = Some(Box::new(images));
    let id = app.doc();
    app.absorb(loading.map(move |m| Message::Image(id, m)));
    app.frame(TITLE_BAR, Size::new(1700., 640.), false);
    finish(&mut app);
    let mut rotate = None;
    let mut seen = [false; 5];
    for x in (12..1700).step_by(14) {
        for msg in click(&mut app, x as f32) {
            match msg {
                Message::Image(id, command) if id == app.doc() => match command {
                    I::Share => seen[0] = true,
                    I::ToggleOverflow => seen[1] = true,
                    I::ToggleMarkup => seen[2] = true,
                    I::ActualSize => seen[3] = true,
                    I::ToggleSidebar => seen[4] = true,
                    I::Edit(image_window::Edit::RotateLeft) => rotate = Some(x as f32),
                    _ => {}
                },
                _ => {}
            }
        }
    }
    assert_eq!(seen, [true; 5], "Missing photo controls");
    let x = rotate.expect("Rotate was not reachable");
    app.pointer = mouse::Cursor::Available(iced::Point::new(x, 27.));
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
        .any(|m| matches!(m, Message::Image(_, I::Edit(_)))),
        "A photo accepted its neighbour's press"
    );
    let mut app = App::open("Notes.md", |p| {
        std::fs::write(p, "# Field notes\n\nA quiet day.").unwrap()
    });
    app.frame(TITLE_BAR, Size::new(1500., 640.), false);
    let mut seen = [false; 2];
    for x in (12..1500).step_by(14) {
        for msg in click(&mut app, x as f32) {
            match msg {
                Message::Markdown(id, M::OpenReadingAssistant) if id == app.doc() => seen[0] = true,
                Message::Markdown(id, M::Share) if id == app.doc() => seen[1] = true,
                _ => {}
            }
        }
    }
    assert_eq!(seen, [true; 2], "Missing Markdown controls");
    app.deliver(vec![Message::Markdown(app.doc(), M::More(true))]);
    app.settle(vec![]);
    let inspector = label_bounds(&mut app, "Inspector").expect("Inspector in More");
    app.pointer = mouse::Cursor::Available(inspector.center());
    let messages = app.pass(&[
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    ]);
    assert!(
        messages
            .iter()
            .any(|message| matches!(message, Message::Markdown(_, M::ToggleInspector)))
    );
}

#[test]
fn empty_reading_bar_space_moves_the_window_and_leaves_its_top_edge_free() {
    use pdf_window::Message::ReadingBarPressed;
    let mut app = App::open_pdf("Coastal survey.pdf", five_pages);
    assert!(click_at(&mut app, 340., 1.).is_empty());
    assert!(matches!(
        click_at(&mut app, 340., 8.).as_slice(),
        [ReadingBarPressed]
    ));
    assert!(matches!(
        click_at(&mut app, 576., 27.).as_slice(),
        [pdf_window::Message::OpenReadingAssistant]
    ));
    assert!(click_at(&mut app, 164., 27.).is_empty()); // disabled Forward
    app.frame(0., Size::new(900., 700.), true);
    assert!(click_at(&mut app, 340., 8.).is_empty());
}

#[test]
#[ignore = "writes windowed and full-screen Retina pictures to PREV_READING_PICTURES"]
fn reading_polish_pictures() {
    let out = PathBuf::from(std::env::var_os("PREV_READING_PICTURES").unwrap());
    std::fs::create_dir_all(&out).unwrap();
    for font in ui::reading::fonts() {
        iced::advanced::graphics::text::font_system()
            .write()
            .unwrap()
            .load_font(font);
    }
    let wide_only = std::env::var_os("PREV_PICTURE_WIDE_ONLY").is_some();
    if !wide_only {
        // The tabs use the Material Symbols fonts registered above, just as
        // in main. A standalone renderer otherwise paints missing-glyph boxes.
        capture_scrollbars(&out);
    }
    let mut threshold = fixture(712.);
    let first = (712..820)
        .find(|width| {
            threshold.frame(TITLE_BAR, Size::new(*width as f32, 700.), false);
            click_at(&mut threshold, *width as f32 - 324., 27.)
                .iter()
                .any(|m| matches!(m, pdf_window::Message::OpenReadingAssistant))
        })
        .expect("full reading row");
    println!(
        "First full row {first}; preceding compact row {}",
        first - 1
    );
    let settle_sidebar = |app: &mut App| {
        let start = Instant::now();
        for frame in 0..60 {
            app.settle(vec![Event::Window(window::Event::RedrawRequested(
                start + Duration::from_millis(16 * frame),
            ))]);
        }
        finish(app);
    };
    for width in [
        420.,
        613.,
        719.,
        720.,
        (first - 1) as f32,
        first as f32,
        712.,
        900.,
        1512.,
        1728.,
    ] {
        if wide_only && width < 1500. {
            continue;
        }
        let mut app = fixture(width);
        app.shortcut(Action::Thumbnails);
        settle_sidebar(&mut app);
        app.tell_pdf(PdfMessage::Zoom(prev::pdf::viewer::Zoom::FitWidth));
        let height = if width == 420. { 320. } else { 700. };
        for fullscreen in [false, true] {
            if fullscreen && width < 712. {
                continue;
            }
            app.frame(
                if fullscreen { 0. } else { TITLE_BAR },
                Size::new(width, height),
                fullscreen,
            );
            finish(&mut app);
            let mode = if fullscreen { "fullscreen" } else { "window" };
            capture(&mut app, false, &out, mode);
            if !fullscreen || width >= 1512. {
                capture(&mut app, true, &out, mode);
            }
            if (!fullscreen && width == 900.) || (fullscreen && width == 1512.) {
                app.deliver(vec![Message::Pdf(
                    app.doc(),
                    pdf_window::Message::ToggleMarkupBar,
                )]);
                app.settle(vec![]);
                capture(&mut app, false, &out, &format!("markup-{mode}"));
                app.deliver(vec![Message::Pdf(
                    app.doc(),
                    pdf_window::Message::ToggleMarkupBar,
                )]);
                app.settle(vec![]);
            }
        }
        if width == 420. || width == 900. {
            app.frame(TITLE_BAR, Size::new(width, height), false);
            app.deliver(vec![Message::Pdf(
                app.doc(),
                pdf_window::Message::Overflow(Some(pdf_window::Bar::Main)),
            )]);
            app.settle(vec![]);
            for dark in [false, true] {
                capture(&mut app, dark, &out, "menu");
            }
            if width == 420. {
                let (bounds, _, _) = menu_scroll(&mut app);
                move_pointer(
                    &mut app,
                    iced::Point::new(bounds.x + bounds.width - 7., bounds.y + 12.),
                );
                std::thread::sleep(Duration::from_millis(170));
                for dark in [false, true] {
                    capture(&mut app, dark, &out, "menu-thumb-hover");
                }
                app.mouse(mouse::Event::WheelScrolled {
                    delta: mouse::ScrollDelta::Pixels { x: 0., y: -1500. },
                });
                capture(&mut app, false, &out, "menu-scrolled");
                app.pointer = mouse::Cursor::Unavailable;
                app.deliver(vec![
                    Message::Pdf(app.doc(), pdf_window::Message::Overflow(None)),
                    Message::Pdf(app.doc(), pdf_window::Message::ToggleInspector),
                ]);
                app.settle(vec![]);
                finish(&mut app);
                capture(&mut app, false, &out, "inspector");
                let open = click_at(&mut app, 92., 23.);
                assert!(matches!(
                    open.as_slice(),
                    [pdf_window::Message::Overflow(Some(pdf_window::Bar::Main))]
                ));
                app.deliver(
                    open.into_iter()
                        .map(|m| Message::Pdf(app.doc(), m))
                        .collect(),
                );
                app.settle(vec![]);
                capture(&mut app, false, &out, "inspector-menu");
            }
            if width == 900. {
                let got = click_label(&mut app, &prev::fl!("reading-page-tools"));
                app.deliver(
                    got.into_iter()
                        .map(|m| Message::Pdf(app.doc(), m))
                        .collect(),
                );
                app.settle(vec![]);
                capture(&mut app, false, &out, "page-tools");
            }
        }
    }
    // The actual click at each sample must still select the pictured tool.
    for width in [613., 712., 900., 1512., 1728.] {
        if wide_only && width < 1500. {
            continue;
        }
        let mut feedback = fixture(width);
        feedback.tell_pdf(PdfMessage::Zoom(prev::pdf::viewer::Zoom::FitWidth));
        // The middle of each button's click area.
        let mut centre = |wanted: &dyn Fn(&pdf_window::Message) -> bool| {
            let hits: Vec<f32> = (0..width as u32)
                .map(|x| x as f32)
                .filter(|&x| click_at(&mut feedback, x, 27.).iter().any(wanted))
                .collect();
            (hits[0] + hits[hits.len() - 1]) / 2.
        };
        let rotate = centre(&|m| {
            matches!(
                m,
                pdf_window::Message::PageAction(pdf_window::PageAction::RotateRight)
            )
        });
        let fit_width = centre(&|m| {
            matches!(
                m,
                pdf_window::Message::Viewer(PdfMessage::Zoom(prev::pdf::viewer::Zoom::FitWidth))
            )
        });
        println!("{width}: Rotate at {rotate}, Fit width at {fit_width}");
        for (name, x) in [("rotate", rotate), ("fit-width", fit_width)] {
            let hits = click_at(&mut feedback, x, 27.);
            assert!(
                matches!(
                    (name, hits.as_slice()),
                    (
                        "rotate",
                        [pdf_window::Message::PageAction(
                            pdf_window::PageAction::RotateRight
                        )]
                    ) | (
                        "fit-width",
                        [pdf_window::Message::Viewer(PdfMessage::Zoom(
                            prev::pdf::viewer::Zoom::FitWidth
                        ))]
                    )
                ),
                "{width} {name} {hits:?}"
            );
            move_pointer(&mut feedback, iced::Point::new(x, 27.));
            for state in ["hover", "pressed"] {
                if state == "pressed" {
                    feedback.pass(&[Event::Mouse(mouse::Event::ButtonPressed(
                        mouse::Button::Left,
                    ))]);
                }
                for dark in [false, true] {
                    capture(&mut feedback, dark, &out, &format!("{name}-{state}"));
                }
            }
            // Capturing the pressed state must not apply the example page command.
            feedback.pass(&[Event::Mouse(mouse::Event::ButtonReleased(
                mouse::Button::Left,
            ))]);
        }
    }
    let long_name = "David L. Nelson, Michael M. Cox, Aaron A. Hoskins - Lehninger Principles of Biochemistry, Eighth Edition.pdf";
    let mut long = named_fixture(900., long_name);
    long.shortcut(Action::Thumbnails);
    settle_sidebar(&mut long);
    long.tell_pdf(PdfMessage::Zoom(prev::pdf::viewer::Zoom::FitWidth));
    for width in [420., 613., 712., 900., 1512., 1728.] {
        if wide_only && width < 1500. {
            continue;
        }
        long.frame(
            TITLE_BAR,
            Size::new(width, if width == 420. { 320. } else { 700. }),
            false,
        );
        finish(&mut long);
        for fullscreen in [false, true] {
            if fullscreen {
                if width < 1500. {
                    continue;
                }
                long.frame(0., Size::new(width, 700.), true);
                finish(&mut long);
            }
            let name = if fullscreen {
                "lehninger-fullscreen"
            } else {
                "lehninger"
            };
            if width >= 613. {
                let labels = laid_out_labels(&mut long);
                let (title, _) = labels
                    .iter()
                    .find(|(s, _)| s.ends_with(".pdf") && s.contains('…'))
                    .expect("middle-truncated filename");
                println!("{name} at {width} points displays {title}");
            }
            for dark in [false, true] {
                capture(&mut long, dark, &out, name);
            }
        }
    }
    if wide_only {
        return;
    }
    let mut app = fixture(900.);
    let theme = ui::scheme::theme("Reading".into(), Color::from_rgb8(184, 87, 59), false, true);
    app.prev.theme = theme.clone();
    let mut view = UserInterface::build(
        app.prev.view(app.id),
        app.size,
        app.cache.take().unwrap_or_default(),
        &mut app.renderer,
    );
    let pos = iced::Point::new(576., 27.);
    let cursor = mouse::Cursor::Available(pos);
    let _ = view.update(
        &[Event::Mouse(mouse::Event::CursorMoved { position: pos })],
        cursor,
        &mut app.renderer,
        &mut clipboard::Null,
        &mut vec![],
    );
    for i in 0..5 {
        if i == 1 {
            std::thread::sleep(Duration::from_millis(510));
        }
        let _ = view.update(
            &[Event::Window(
                window::Event::RedrawRequested(Instant::now()),
            )],
            cursor,
            &mut app.renderer,
            &mut clipboard::Null,
            &mut vec![],
        );
        view.draw(
            &mut app.renderer,
            &theme,
            &iced::advanced::renderer::Style {
                text_color: theme.palette().text,
            },
            cursor,
        );
        let px = Size::new(1800, 1400);
        let rgba = app.renderer.screenshot(px, 2., theme.palette().background);
        ::image::save_buffer(
            out.join(format!("assistant-frame-{i}-900-light.png")),
            &rgba,
            px.width,
            px.height,
            ::image::ColorType::Rgba8,
        )
        .unwrap();
    }
}

#[test]
fn more_has_fifty_four_contiguous_click_positions_with_a_panel_open() {
    use pdf_window::{Bar, Message as P};
    let mut app = App::open_pdf("Coastal survey.pdf", five_pages);
    for (width, inspector) in [(420, true), (420, false), (712, false), (1512, false)] {
        app.frame(TITLE_BAR, Size::new(width as f32, 320.), false);
        if app.pdf().has_side_panel() != inspector {
            app.deliver(vec![Message::Pdf(app.doc(), P::ToggleInspector)]);
            app.settle(vec![]);
        }
        assert_eq!(app.pdf().has_side_panel(), inspector);
        let hits: Vec<_> = (0..width)
            .filter(|&x| {
                click_at(&mut app, x as f32, 23.)
                    .iter()
                    .any(|m| matches!(m, P::Overflow(Some(Bar::Main))))
            })
            .collect();
        println!(
            "{width} points, Inspector {inspector}: {} More hits, {:?} through {:?}",
            hits.len(),
            hits.first(),
            hits.last()
        );
        assert!(hits.len() >= 54 && hits.windows(2).all(|p| p[1] == p[0] + 1));
        assert!(hits[0] >= 72, "window buttons must remain clear");
    }
}

#[test]
fn the_empty_search_label_fits_at_minimum_windowed_field_width() {
    use iced::advanced::{layout::Limits, widget::Tree};
    struct Fields(Vec<Rectangle>);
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
    for font in ui::reading::fonts() {
        iced::advanced::graphics::text::font_system()
            .write()
            .unwrap()
            .load_font(font);
    }
    let mut app = App::open_pdf("Coastal survey.pdf", five_pages);
    app.frame(TITLE_BAR, Size::new(613., 680.), false);
    let mut view = UserInterface::build(
        app.prev.view(app.id),
        app.size,
        app.cache.take().unwrap_or_default(),
        &mut app.renderer,
    );
    let mut fields = Fields(vec![]);
    view.operate(&app.renderer, &mut fields);
    let search = fields
        .0
        .iter()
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
    assert!(
        search.width >= measured,
        "Search label {measured} points, field text room {} points",
        search.width
    );
}

#[test]
fn the_bar_and_its_hit_areas_keep_their_size_entering_and_leaving_full_screen() {
    use pdf_window::{Bar, Message as P};
    let mut app = App::open_pdf("Bar height.pdf", five_pages);
    for (fullscreen, height) in [(false, 54.), (true, 54.), (false, 54.)] {
        app.frame(
            if fullscreen { 0. } else { TITLE_BAR },
            Size::new(900., 680.),
            fullscreen,
        );
        assert_eq!(app.scroller().0.y, height);
        let hits: Vec<_> = (0..height as i32)
            .filter(|&y| {
                click_at(&mut app, 870., y as f32)
                    .iter()
                    .any(|m| matches!(m, P::Overflow(Some(Bar::Main))))
            })
            .collect();
        assert_eq!((hits[0], *hits.last().unwrap()), (10, 44));
        assert!(hits.windows(2).all(|pair| pair[1] == pair[0] + 1));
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

    // Model iced_winit's Run dispatch: get_mut(id) invokes the callback
    // only while that runtime window is owned. No AppKit address is forged.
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
    assert_eq!(dispatch(app.prev.update(mode()), id, Some(&probe)), 1);
    assert_eq!(probe.0.replace(0), 1); // live positive control
    let resize = app.prev.update(Message::Resized(id, Size::new(800., 620.)));
    let mut resize = iced_runtime::task::into_stream(resize).unwrap();
    let reply = loop {
        match block_on(resize.next()).expect("mode reply") {
            Runtime::Window(W::GetMode(target, sender)) => {
                assert_eq!(target, id);
                sender.send(window::Mode::Windowed).unwrap();
            }
            Runtime::Output(m @ Message::ModeKnown(..)) => break m,
            _ => {}
        }
    };
    let close = app.prev.update(Message::CloseRequested(id));
    let mut streams = iced::futures::stream::SelectAll::new();
    streams.push(iced_runtime::task::into_stream(close).unwrap());
    loop {
        match block_on(streams.next()).expect("runtime Close action") {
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
    assert_eq!(dispatch(app.prev.update(reply), id, None), 1);
    assert_eq!(probe.0.get(), 0);
    println!(
        "After runtime Close and before Closed: one guarded request, zero native handle borrows."
    );
    let _ = app.prev.update(Message::WindowClosed(id));
    assert_eq!(dispatch(app.prev.update(mode()), id, None), 0);
    assert_eq!(probe.0.get(), 0);
    println!("After Closed: zero requests and zero native handle borrows.");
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
        if let Some(message) = message {
            app.deliver(vec![Message::Pdf(app.doc(), message)]);
            app.settle(vec![]);
        }
        assert!(
            matches!(
                click_at(&mut app, 210., 23.).as_slice(),
                [P::ReadingBarPressed]
            ),
            "{name}"
        );
        assert!(
            click_at(&mut app, 210., 1.).is_empty(),
            "{name} resize edge"
        );
    }
}

fn reading_pointer_app(write: impl FnOnce(&Path)) -> App {
    for font in ui::reading::fonts() {
        iced::advanced::graphics::text::font_system()
            .write()
            .unwrap()
            .load_font(font);
    }
    let mut app = App::open_with("Coastal survey.pdf", write, |app, opening| {
        app.held = Some(Held::new());
        app.absorb(opening);
    });
    app.frame(0., Size::new(1512., 700.), true);
    finish(&mut app);
    app
}

/// Whether the full-screen row, with Move the page, is showing.
fn hand_shown(app: &mut App) -> bool {
    (440..620).step_by(4).any(|x| {
        matches!(
            click_at(app, x as f32, 27.).as_slice(),
            [pdf_window::Message::ChooseReadingHand]
        )
    })
}

fn press_hand(app: &mut App) {
    // Move the page sits at 497–527 on the MacBook screen; wider screens
    // move it right with the larger gap.
    let x = (440..620)
        .step_by(4)
        .map(|x| x as f32)
        .find(|&x| {
            matches!(
                click_at(app, x, 27.).as_slice(),
                [pdf_window::Message::ChooseReadingHand]
            )
        })
        .unwrap_or(512.);
    let hits = click_at(app, x, 27.);
    assert!(
        matches!(hits.as_slice(), [pdf_window::Message::ChooseReadingHand]),
        "{hits:?}"
    );
    app.deliver(vec![Message::Pdf(
        app.doc(),
        hits.into_iter().next().unwrap(),
    )]);
    app.settle(vec![]);
    assert!(app.pdf().viewer().unwrap().hand_active());
}

fn reading_point(app: &mut App, x: f32, y: f32) -> iced::Point {
    let (bounds, _, offset) = app.scroller();
    let (x, y) = app
        .pdf()
        .viewer()
        .unwrap()
        .layout
        .to_document(0, prev_pdf::geometry::Point::new(x, y))
        .unwrap();
    let point = iced::Point::new(x + bounds.x - offset.x, y + bounds.y - offset.y);
    assert!(bounds.contains(point), "{point:?} outside {bounds:?}");
    point
}

fn move_pointer(app: &mut App, position: iced::Point) -> Vec<Message> {
    app.pointer = mouse::Cursor::Available(position);
    app.mouse(mouse::Event::CursorMoved { position })
}

fn reading_cursor(app: &mut App) -> mouse::Interaction {
    let mut view = UserInterface::build(
        app.prev.view(app.id),
        app.size,
        app.cache.take().unwrap_or_default(),
        &mut app.renderer,
    );
    let (state, _) = view.update(
        &[],
        app.pointer,
        &mut app.renderer,
        &mut clipboard::Null,
        &mut vec![],
    );
    app.cache = Some(view.into_cache());
    match state {
        iced_runtime::user_interface::State::Updated {
            mouse_interaction, ..
        } => mouse_interaction,
        _ => panic!("expected a settled canvas"),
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
    let links = iced::futures::executor::block_on(app.pdf().viewer().unwrap().handle.links(0))
        .unwrap()
        .unwrap();
    app.tell_pdf(PdfMessage::LinksReady(0, links));
    let start = reading_point(&mut app, 74., 87.);
    let end = reading_point(&mut app, 187., 87.);
    let (x, y) = app.in_view(start);
    assert!(matches!(
        app.pdf().viewer().unwrap().link_at(x, y),
        Some(prev_pdf::engine::LinkTarget::Page { index: 1, .. })
    ));
    press_hand(&mut app);
    move_pointer(&mut app, start);
    let check_pan = |messages: &[Message], expected| {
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
                matches!(page.as_slice(),[PdfMessage::Pan{dx,dy}] if *dx<0. && *dy==0.),
                "{page:?}"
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
    assert!(
        app.pdf()
            .viewer()
            .unwrap()
            .peek
            .as_ref()
            .unwrap()
            .image
            .is_some()
    );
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
    assert_eq!(app.pdf().viewer().unwrap().current, 0);
    move_pointer(&mut app, start);
    check_pan(&app.mouse(ButtonPressed(Left)), 0);
    assert_eq!(reading_cursor(&mut app), mouse::Interaction::Grabbing);
    check_pan(&app.mouse(ButtonReleased(Left)), 2);
    assert_eq!(
        app.pdf().viewer().unwrap().current,
        0,
        "clicking an internal link with Hand must stay here"
    );
    check_pan(&app.mouse(ButtonPressed(Left)), 0);
    check_pan(&move_pointer(&mut app, end), 1);
    check_pan(&app.mouse(ButtonReleased(Left)), 2);
    assert!(app.pdf().viewer().unwrap().selection.is_none());
    // A resize while the mouse is down must not retain an invisible hand drag.
    app.mouse(ButtonPressed(Left));
    assert!(app.pdf().viewer().unwrap().panning());
    app.frame(0., Size::new(1200., 700.), true);
    let moved = move_pointer(&mut app, end);
    assert!(
        !moved
            .iter()
            .any(|m| matches!(m, Message::Pdf(_, P::Viewer(PdfMessage::Pan { .. }))))
    );
    assert!(!app.pdf().viewer().unwrap().panning());
    app.mouse(ButtonReleased(Left));
    app.frame(0., Size::new(1512., 700.), true);
    press_hand(&mut app);
    let select = click_at(&mut app, 470., 27.);
    assert!(matches!(
        select.as_slice(),
        [P::Edit(prev::pdf::viewer::editing::EditMessage::SetTool(
            prev::pdf::markup::Tool::Select
        ))]
    ));
    app.deliver(vec![Message::Pdf(
        app.doc(),
        select.into_iter().next().unwrap(),
    )]);
    app.settle(vec![]);
    assert!(!app.pdf().viewer().unwrap().hand_active());
    let start = reading_point(&mut app, 74., 87.);
    let end = reading_point(&mut app, 187., 87.);
    move_pointer(&mut app, start);
    app.mouse(ButtonPressed(Left));
    move_pointer(&mut app, end);
    app.mouse(ButtonReleased(Left));
    let text = app.pdf().viewer().unwrap().selected_text().unwrap();
    assert!(text.contains("Hello"), "{text}");
}

#[test]
fn fullscreen_hand_clears_at_every_exit_and_zoom_matches_the_shortcuts() {
    use pdf_window::Message as P;
    use prev::pdf::{markup::Tool, viewer::editing::EditMessage as E};
    let mut app = reading_pointer_app(five_pages);
    assert!(!app.pdf().viewer().unwrap().hand_active());
    for exit in [
        "Escape",
        "captured Escape",
        "mark",
        "window",
        "narrow",
        "Inspector",
    ] {
        press_hand(&mut app);
        match exit {
            "Escape" => app.shortcut(Action::Escape),
            "captured Escape" => app.deliver(vec![Message::EscapeCaptured(app.id)]),
            "mark" => app.deliver(vec![Message::Pdf(
                app.doc(),
                P::Edit(E::SetTool(Tool::Draw)),
            )]),
            "window" => app.frame(TITLE_BAR, Size::new(1512., 700.), false),
            "narrow" => app.frame(0., Size::new(1200., 700.), true),
            _ => app.deliver(vec![Message::Pdf(app.doc(), P::ToggleInspector)]),
        }
        app.settle(vec![]);
        assert!(!app.pdf().viewer().unwrap().hand_active(), "{exit}");
        if matches!(exit, "window" | "narrow" | "Inspector") {
            app.deliver(vec![Message::Pdf(app.doc(), P::ChooseReadingHand)]);
            assert!(
                !app.pdf().viewer().unwrap().hand_active(),
                "stale Hand after {exit}"
            );
        }
        if exit == "Inspector" {
            app.deliver(vec![Message::Pdf(app.doc(), P::ToggleInspector)]);
        }
        app.frame(0., Size::new(1512., 700.), true);
        assert!(
            !app.pdf().viewer().unwrap().hand_active(),
            "return from {exit}"
        );
    }
    for (pos, action) in [(560., Action::ZoomOut), (605., Action::ZoomIn)] {
        app.shortcut(Action::ActualSize);
        let messages = click_at(&mut app, pos, 27.);
        assert!(matches!(messages.as_slice(),[P::ReadingShortcut(sent)] if *sent==action));
        app.deliver(vec![Message::Pdf(
            app.doc(),
            messages.into_iter().next().unwrap(),
        )]);
        app.settle(vec![]);
        let actual = app.pdf().viewer().unwrap().layout.zoom;
        app.shortcut(Action::ActualSize);
        let initial = app.pdf().viewer().unwrap().layout.zoom;
        app.shortcut(action);
        assert_ne!(actual, initial);
        assert_eq!(actual, app.pdf().viewer().unwrap().layout.zoom);
    }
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
    let markup = iced::futures::executor::block_on(app.pdf().viewer().unwrap().handle.markup(0))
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
    assert!(app.pdf().viewer().unwrap().edit.field.is_none());
    app.deliver(vec![Message::Pdf(
        app.doc(),
        P::Edit(prev::pdf::viewer::editing::EditMessage::SetTool(
            prev::pdf::markup::Tool::Select,
        )),
    )]);
    app.settle(vec![]);
    app.mouse(ButtonPressed(Left));
    app.mouse(ButtonReleased(Left));
    assert!(app.pdf().viewer().unwrap().edit.field.is_some());
    app.settle(vec![typed("A")]);
    let value = |app: &App| {
        app.pdf()
            .viewer()
            .unwrap()
            .edit
            .field
            .as_ref()
            .unwrap()
            .value
            .clone()
    };
    assert_eq!(value(&app), "A");
    // Keep the live editor focused while the same button command reaches the window.
    app.deliver(vec![Message::Pdf(app.doc(), P::ChooseReadingHand)]);
    app.settle(vec![]);
    assert!(app.pdf().viewer().unwrap().hand_active());
    let down = app.mouse(ButtonPressed(Left));
    assert!(
        down.iter()
            .any(|m| matches!(m, Message::Pdf(_, P::Viewer(PdfMessage::Panning(true))))),
        "{down:?}"
    );
    app.mouse(ButtonReleased(Left));
    assert_eq!(value(&app), "A");
    app.settle(vec![typed("B")]);
    assert_eq!(value(&app), "AB");
}

#[test]
#[ignore = "writes pointer states and adjacent full-screen layouts to PREV_READING_PICTURES"]
fn fullscreen_pointer_pictures() {
    use pdf_window::Message as P;
    use prev::pdf::{markup::Tool, viewer::editing::EditMessage as E};
    let out = PathBuf::from(std::env::var_os("PREV_READING_PICTURES").unwrap());
    std::fs::create_dir_all(&out).unwrap();
    for font in ui::reading::fonts() {
        iced::advanced::graphics::text::font_system()
            .write()
            .unwrap()
            .load_font(font);
    }
    let mut app = fixture(1512.);
    app.shortcut(Action::Thumbnails);
    app.tell_pdf(PdfMessage::Zoom(prev::pdf::viewer::Zoom::FitWidth));
    let mut low = 1200;
    let mut high = 1512;
    while high - low > 1 {
        let width = low + (high - low) / 2;
        app.frame(0., Size::new(width as f32, 700.), true);
        if hand_shown(&mut app) {
            high = width;
        } else {
            low = width;
        }
    }
    println!("Last ordinary row {low}, first expanded row {high}");
    for width in [low, high, 1468, 1469] {
        app.frame(0., Size::new(width as f32, 700.), true);
        assert_eq!(hand_shown(&mut app), width >= high);
        app.pointer = mouse::Cursor::Unavailable;
        finish(&mut app);
        capture(&mut app, false, &out, "fullscreen");
    }
    // Both sides of the earlier 1467/1468 switch, the new switch, the
    // MacBook screen and the wide display, with Move the page chosen
    // where the full row shows and the markup row open.
    for width in [1467, 1468, 1469, low, high, 1512, 1728] {
        app.frame(0., Size::new(width as f32, 700.), true);
        finish(&mut app);
        let expanded = width >= high;
        if expanded {
            press_hand(&mut app);
        }
        app.deliver(vec![Message::Pdf(app.doc(), P::ToggleMarkupBar)]);
        app.settle(vec![]);
        app.pointer = mouse::Cursor::Unavailable;
        for dark in [false, true] {
            capture(&mut app, dark, &out, "fullscreen-hand-markup");
        }
        app.deliver(vec![
            Message::Pdf(app.doc(), P::ToggleMarkupBar),
            Message::Pdf(app.doc(), P::Edit(E::SetTool(Tool::Select))),
        ]);
        app.settle(vec![]);
        assert!(!app.pdf().viewer().unwrap().hand_active());
    }
    app.frame(0., Size::new(1512., 700.), true);
    press_hand(&mut app);
    app.pointer = mouse::Cursor::Unavailable;
    capture(&mut app, false, &out, "hand");
    app.deliver(vec![Message::Pdf(
        app.doc(),
        P::Edit(E::SetTool(Tool::Draw)),
    )]);
    app.settle(vec![]);
    capture(&mut app, false, &out, "marking");
    app.deliver(vec![
        Message::Pdf(app.doc(), P::Edit(E::SetTool(Tool::Select))),
        Message::Pdf(
            app.doc(),
            P::ModeSelected(pdf_window::ModeChoice(ViewMode::TwoPages)),
        ),
    ]);
    app.settle(vec![]);
    finish(&mut app);
    capture(&mut app, false, &out, "two-pages");
}

#[test]
fn fullscreen_bar_commands_reach_the_same_document_as_the_menu() {
    use pdf_window::{Message as P, ModeChoice, PageAction, Sidebar};
    let mut app = reading_pointer_app(five_pages);
    macro_rules! check {
        ($x:expr,$pattern:pat) => {{
            let messages = click_at(&mut app, $x, 27.);
            assert!(
                matches!(messages.as_slice(), [$pattern]),
                "at {}: {messages:?}",
                $x
            );
        }};
    }
    check!(336., P::ModeSelected(ModeChoice(ViewMode::Continuous)));
    check!(388., P::ModeSelected(ModeChoice(ViewMode::TwoPages)));
    check!(650., P::ReadingShortcut(Action::ToggleBookmark));
    app.shortcut(Action::ToggleBookmark);
    check!(650., P::ReadingShortcut(Action::ToggleBookmark));
    check!(696., P::ShowSidebar(Some(Sidebar::Notes)));
    app.deliver(vec![Message::Pdf(
        app.doc(),
        P::ShowSidebar(Some(Sidebar::Notes)),
    )]);
    app.settle(vec![]);
    check!(696., P::ShowSidebar(None));
    assert!(click_at(&mut app, 745., 27.).is_empty());
    assert!(click_at(&mut app, 793., 27.).is_empty());
    app.page_action(PageAction::RotateRight);
    check!(745., P::ReadingShortcut(Action::Undo));
    app.shortcut(Action::Undo);
    check!(793., P::ReadingShortcut(Action::Redo));
    check!(1249., P::PageAction(PageAction::RotateLeft));
    check!(1295., P::PageAction(PageAction::RotateRight));
    check!(1485., P::Overflow(Some(pdf_window::Bar::Main)));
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
                let mut annotation =
                    Annotation::new(id, Kind::Note, Rect::new(x, 120., x + 24., 145.));
                annotation.contents = contents.into();
                app.deliver(vec![Message::Pdf(
                    app.doc(),
                    P::Edit(EditMessage::Agent(Box::new(AgentEdit::Add {
                        page: 0,
                        annotation,
                    }))),
                )]);
                finish(&mut app);
            }
            app.shortcut(Action::Undo);
            finish(&mut app);
            let viewer = app.pdf().viewer().unwrap();
            let markup = iced::futures::executor::block_on(viewer.handle.markup(0))
                .unwrap()
                .unwrap();
            let at = if field {
                let rect = markup
                    .fields
                    .iter()
                    .find(|f| f.name == "name")
                    .unwrap()
                    .rect;
                Point::new((rect.x0 + rect.x1) / 2., (rect.y0 + rect.y1) / 2.)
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
            for (label, x) in [(prev::fl!("pdf-undo"), 745.), (prev::fl!("pdf-redo"), 793.)] {
                let hits = if menu {
                    app.deliver(vec![Message::Pdf(
                        app.doc(),
                        P::Overflow(Some(pdf_window::Bar::Main)),
                    )]);
                    app.settle(vec![]);
                    click_label(&mut app, &label)
                } else {
                    click_at(&mut app, x, 27.)
                };
                assert!(
                    hits.iter().any(|m| !matches!(m, P::Overflow(None))),
                    "{label}: {hits:?}"
                );
                app.deliver(
                    hits.into_iter()
                        .map(|m| Message::Pdf(app.doc(), m))
                        .collect(),
                );
                finish(&mut app);
                let edit = &app.pdf().viewer().unwrap().edit;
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
        assert!(app.pdf().viewer().unwrap().panning());
        let offset = app.scroller().2;
        match interruption {
            0 => app.settle(vec![Event::Window(window::Event::Unfocused)]),
            1 => app.settle(vec![Event::Mouse(mouse::Event::CursorLeft)]),
            2 => app.deliver(vec![Message::WindowFocused(other)]),
            _ => app.deliver(vec![Message::MouseReleased(other)]),
        };
        app.deliver(vec![Message::WindowFocused(app.id)]);
        let movement = move_pointer(&mut app, iced::Point::new(start.x, start.y - 120.));
        assert!(!movement.iter().any(|m| matches!(
            m,
            Message::Pdf(_, pdf_window::Message::Viewer(PdfMessage::Pan { .. }))
        )));
        assert_eq!(app.scroller().2, offset);
        assert_eq!(reading_cursor(&mut app), mouse::Interaction::Grab);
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
        assert!(app.pdf().viewer().unwrap().selection.is_some());
        if hand {
            press_hand(&mut app);
        }
        let key = Key::Named(keyboard::key::Named::Escape);
        let event = Event::Keyboard(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key.clone(),
            physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Escape),
            modifiers: Modifiers::empty(),
            location: keyboard::Location::Standard,
            text: None,
            repeat: false,
        });
        let mut view = UserInterface::build(
            app.prev.view(app.id),
            app.size,
            app.cache.take().unwrap_or_default(),
            &mut app.renderer,
        );
        let mut messages = vec![];
        let (_, status) = view.update(
            &[event],
            app.pointer,
            &mut app.renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        app.cache = Some(view.into_cache());
        assert_eq!(status, [iced::event::Status::Ignored]);
        messages.push(Message::Key(app.id, key, Modifiers::empty()));
        app.deliver(messages);
        let viewer = app.pdf().viewer().unwrap();
        assert!(viewer.selection.is_none());
        assert!(!viewer.hand_active());
        assert!(app.prev.windows[&app.id].fullscreen);
    }
}

#[test]
fn reading_button_feedback_has_the_selected_tile_size_and_theme_colours() {
    use ui::reading::{self, Glyph};
    let mut app = App::open_pdf("Tile.pdf", five_pages);
    // Each hit area is wider than its painted tile. The last button is disabled.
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
                let event = if pressed {
                    mouse::Event::ButtonPressed(mouse::Button::Left)
                } else {
                    mouse::Event::CursorMoved { position: pos }
                };
                let _ = view.update(
                    &[Event::Mouse(event)],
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
                let pixel = |x: u32, y: u32| &bytes[(4 * (y * width + x)) as usize..][..3];
                let paper = base.into_rgba8();
                let off = (hit * i as f32 * 2.) as u32;
                let end = (hit * (i + 1) as f32 * 2.) as u32;
                let painted: Vec<_> = (off..end)
                    .filter(|x| pixel(*x, 26) != &paper[..3])
                    .collect();
                if i == 2 {
                    assert_eq!(pixel((2. * x) as u32, 3), &paper[..3]);
                } else {
                    let w = painted.last().unwrap() - painted.first().unwrap() + 1;
                    assert!(
                        (w as f32 - 2. * (glyph.width() + 7.)).abs() <= 2.,
                        "width {w}"
                    );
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
                        for ((v, a), b) in pixel((2. * x) as u32, y).iter().zip(from).zip(to) {
                            let expected =
                                (a as f32 * (1. - alpha) + b as f32 * alpha).round() as u8;
                            assert!(
                                v.abs_diff(expected) <= 2,
                                "{dark} {pressed} {active} {v} != {expected}"
                            );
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

fn capture_scrollbars(out: &Path) {
    let mut app = fixture(900.);
    app.shortcut(Action::Thumbnails);
    app.frame(TITLE_BAR, Size::new(900., 420.), false);
    finish(&mut app);
    let mut panes = app.scrollers();
    panes.retain(|(bounds, content, _)| content.height > bounds.height);
    panes.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
    assert_eq!(panes.len(), 2);
    for dark in [false, true] {
        let neutral = iced::Point::new(300., 30.);
        move_pointer(&mut app, neutral);
        std::thread::sleep(Duration::from_millis(620));
        app.settle(vec![]);
        std::thread::sleep(Duration::from_millis(170));
        capture(&mut app, dark, out, "scroll-rest");
        let initial = offsets(&app.scrollers());
        for (kind, (bounds, _, _)) in ["sidebar", "page"].into_iter().zip(&panes) {
            move_pointer(
                &mut app,
                iced::Point::new(bounds.x + bounds.width - 9., bounds.y + 14.),
            );
            app.settle(vec![]);
            std::thread::sleep(Duration::from_millis(170));
            capture(&mut app, dark, out, &format!("scroll-hover-{kind}"));
            assert_eq!(offsets(&app.scrollers()), initial);
            move_pointer(&mut app, neutral);
            std::thread::sleep(Duration::from_millis(620));
            app.settle(vec![]);
            std::thread::sleep(Duration::from_millis(170));
        }
    }
}

fn menu_scroll(app: &mut App) -> (Rectangle, Rectangle, Vector) {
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

#[test]
fn the_short_more_menu_scrolls_below_the_bar_and_its_button_stays_reachable() {
    use pdf_window::{Bar, Message as P};
    let mut app = App::open_pdf("Menu.pdf", five_pages);
    app.frame(TITLE_BAR, Size::new(420., 320.), false);
    app.deliver(vec![Message::Pdf(app.doc(), P::Overflow(Some(Bar::Main)))]);
    app.settle(vec![]);
    let (bounds, _, before) = menu_scroll(&mut app);
    assert_eq!(
        bounds.y, 69.,
        "54-point bar, 6-point gap and 9-point menu padding"
    );
    assert!(bounds.y + bounds.height <= 311.);
    let heading = label_bounds(&mut app, &prev::fl!("reading-pages")).unwrap();
    assert!(heading.y >= bounds.y);
    let thumb_pixels = |app: &mut App| {
        let picture = reading_image(app, false);
        let end = ((bounds.x + bounds.width) * 2.) as u32;
        (end - 28..end - 2)
            .filter(|x| {
                let p = picture.get_pixel(*x, ((bounds.y + 14.) * 2.) as u32).0;
                p[0] < 245 && p[1] < 245 && p[2] < 245
            })
            .count()
    };
    assert_eq!(thumb_pixels(&mut app), 6);
    move_pointer(
        &mut app,
        iced::Point::new(bounds.x + bounds.width - 7., bounds.y + 12.),
    );
    std::thread::sleep(Duration::from_millis(170));
    assert_eq!(thumb_pixels(&mut app), 18);
    let document_offset = app.offset();
    app.pointer = mouse::Cursor::Available(iced::Point::new(bounds.center_x(), bounds.center_y()));
    app.mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x: 0., y: -1500. },
    });
    let (_, _, after) = menu_scroll(&mut app);
    assert!(after.y > before.y);
    assert_eq!(app.offset(), document_offset);
    // A real bottom-row click is now reachable (Settings… sits at the bottom of ⋯); leave the menu open for the anchor check.
    let commands = click_at(&mut app, bounds.center_x(), bounds.y + bounds.height - 12.);
    assert!(
        commands.iter().any(|m| matches!(m, P::OpenSettings)),
        "{commands:?}"
    );
    assert!(
        click_at(&mut app, 394., 23.)
            .iter()
            .any(|m| matches!(m, P::Overflow(None)))
    );
}

#[test]
fn standard_and_overflow_menu_commands_share_the_same_row_pitch() {
    use pdf_window::{Bar, Message as P};
    let mut app = App::open_pdf("Menu.pdf", five_pages);
    app.frame(TITLE_BAR, Size::new(420., 700.), false);
    app.deliver(vec![Message::Pdf(app.doc(), P::Overflow(Some(Bar::Main)))]);
    app.settle(vec![]);
    let tools = prev::fl!("reading-page-tools");
    let export = prev::fl!("menu-export");
    let customize = prev::fl!("toolbar-customize");
    let undo = label_bounds(&mut app, &prev::fl!("pdf-undo")).unwrap();
    let mut rows = laid_out_labels(&mut app);
    rows.retain(|(_, b)| (b.x - undo.x).abs() < 0.01 && b.y >= undo.y);
    rows.sort_by(|a, b| a.1.y.total_cmp(&b.1.y));
    let settings_label = prev::fl!("menu-settings");
    assert!(label_bounds(&mut app, &prev::fl!("reading-tools")).is_some());
    assert_eq!(rows.last().unwrap().0, settings_label);
    for pair in rows.windows(2) {
        let divider = pair[1].0 == tools
            || pair[1].0 == export
            || pair[1].0 == customize
            || pair[1].0 == settings_label;
        let pitch = pair[1].1.center_y() - pair[0].1.center_y();
        let expected = if divider { 33. } else { 26. };
        assert!(
            (pitch - expected).abs() < 0.001,
            "{} to {} measured {pitch}",
            pair[0].0,
            pair[1].0
        );
    }
}

const LEHNINGER: &str = "David L. Nelson, Michael M. Cox, Aaron A. Hoskins - Lehninger Principles of Biochemistry, Eighth Edition.pdf";

fn bar_paper(dark: bool) -> [u8; 3] {
    if dark {
        [0x25, 0x22, 0x20]
    } else {
        [0xf9, 0xf7, 0xf4]
    }
}

/// Retina columns between `x0` and `x1` points with drawn ink in the rows
/// between `y0` and `y1` points. Hover tiles and fields are too faint to count.
fn ink_columns(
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
fn ink_runs(columns: &[u32], join: f32) -> Vec<(f32, f32)> {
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

fn text_inputs(app: &mut App) -> Vec<Rectangle> {
    struct Fields(Vec<Rectangle>);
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
    let mut view = UserInterface::build(
        app.prev.view(app.id),
        app.size,
        app.cache.take().unwrap_or_default(),
        &mut app.renderer,
    );
    let mut fields = Fields(vec![]);
    view.operate(&app.renderer, &mut fields);
    app.cache = Some(view.into_cache());
    fields.0
}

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
    let page_right = ink_columns(&image, dark, (page.x, page.x + page.width), band)
        .last()
        .copied()
        .unwrap();
    let number_band = (number.x - 1., of.x);
    // While focused, the crisp coral focus ring surrounds the digits without
    // shifting them. Exclude ring pixels (strongly warmer than neutral text ink)
    // and the taller insertion caret when measuring digit-to-label gaps.
    let digit_columns = |y_band: (f32, f32)| -> Vec<u32> {
        let paper = bar_paper(dark);
        let (x0, x1) = number_band;
        let (y0, y1) = y_band;
        ((2. * x0).max(0.) as u32..(2. * x1) as u32)
            .filter(|&x| {
                ((2. * y0) as u32..(2. * y1) as u32).any(|y| {
                    let p = image.get_pixel(x, y).0;
                    let warm_ring = (p[0] as i32 - p[2] as i32) > 25;
                    !warm_ring && (0..3).map(|c| p[c].abs_diff(paper[c]) as u32).sum::<u32>() > 120
                })
            })
            .collect()
    };
    let mut digits = digit_columns(band);
    let caret = digit_columns((number.y, number.y + 1.5));
    digits.retain(|x| !caret.contains(x));
    let of_columns = ink_columns(&image, dark, (of.x, of.x + of.width), band);
    let of_left = of_columns[0];
    let word = of_columns
        .windows(2)
        .map(|p| p[1] - p[0] - 1)
        .max()
        .unwrap();
    let (left, right) = (digits[0], *digits.last().unwrap());
    (
        (left - page_right - 1) as f32 / 2.,
        (of_left - right - 1) as f32 / 2.,
        word as f32 / 2.,
    )
}

#[test]
fn polished_reading_bar_measures_right_in_its_own_pixels() {
    for font in ui::reading::fonts() {
        iced::advanced::graphics::text::font_system()
            .write()
            .unwrap()
            .load_font(font);
    }
    let find = prev::shortcuts::label(Action::Find).unwrap();
    for name in ["Coastal survey.pdf", LEHNINGER] {
        let mut app = named_fixture(900., name);
        for width in [613., 900., 1512.] {
            app.frame(TITLE_BAR, Size::new(width, 700.), false);
            finish(&mut app);
            app.pointer = mouse::Cursor::Unavailable;
            let gap = if width < 1000. { 23. } else { 43. };
            for dark in [false, true] {
                let image = reading_image(&mut app, dark);
                // Sidebar's ink is one icon gap from the unified green button's
                // edge at x = 79, and Back is one gap beyond it.
                let runs = ink_runs(&ink_columns(&image, dark, (80., 210.), (12., 42.)), 4.);
                let (sidebar, back) = (runs[0], runs[1]);
                assert!(
                    (sidebar.0 - 79. - gap).abs() <= 0.5,
                    "{width} {dark}: Sidebar ink at {}",
                    sidebar.0
                );
                assert!(
                    (back.0 - sidebar.1 - gap).abs() <= 0.5,
                    "{width} {dark}: Back {back:?} Sidebar {sidebar:?}"
                );
                let (before, after, word) = page_line_gaps(&mut app, dark);
                println!(
                    "{width} {dark} page line: {before} before, {after} after, {word} between of and 12"
                );
                assert_eq!(
                    (before, after),
                    (5., 5.),
                    "page line at {width}, dark={dark}"
                );
            }
            let labels = laid_out_labels(&mut app);
            let has_hint = labels.iter().any(|(text, b)| text == &find && b.y < 54.);
            assert_eq!(has_hint, width >= 900., "⌘F at {width}");
            let (shown, bounds) = labels
                .iter()
                .find(|(s, b)| s.ends_with(".pdf") && b.y < 54.)
                .unwrap()
                .clone();
            // The 15-point name and 12.5-point page line sit centred together on 27.
            let page = labels
                .iter()
                .find(|(s, b)| s == &prev::fl!("reading-page") && b.y < 54.)
                .unwrap()
                .1;
            let middle = (bounds.y + page.y + page.height) / 2.;
            assert!(
                (middle - 27.).abs() <= 0.5,
                "{width}: name and page line centred on {middle}"
            );
            assert!(
                bounds.height < 21. && page.height < 18.,
                "{bounds:?} {page:?}"
            );
            // The name is never squeezed below 100 points while Search is wider than 90.
            println!("{width} {}: {shown} in {}", &name[..5], bounds.width);
            if name.starts_with("Coastal") && width >= 900. {
                assert_eq!(shown, name);
            } else if let Some((prefix, suffix)) = shown.split_once('…') {
                assert!(!prefix.is_empty() && suffix.trim_end_matches(".pdf").chars().count() >= 3);
            }
        }
        // While typing, and for numbers of every length, the paper stays even.
        app.frame(TITLE_BAR, Size::new(900., 700.), false);
        for number in ["1", "7", "12", "123", "4381"] {
            type_page(&mut app, number);
            let (before, after, word) = page_line_gaps(&mut app, false);
            println!("typed {number}: {before} before, {after} after, {word} between of and 12");
            assert!(
                (before - 5.).abs() <= 0.5 && (after - 5.).abs() <= 0.5,
                "typed {number}: ({before}, {after})"
            );
        }
        for width in [1512., 1728.] {
            app.frame(0., Size::new(width, 700.), true);
            assert!(
                hand_shown(&mut app),
                "expanded controls for {name} at {width}"
            );
        }
    }
}

#[test]
fn the_window_title_keeps_the_last_glyphs_full_ink() {
    for font in ui::reading::fonts() {
        iced::advanced::graphics::text::font_system()
            .write()
            .unwrap()
            .load_font(font);
    }
    let name = "Coastal survey.pdf";
    let mut app = named_fixture(900., name);
    let actual = reading_image(&mut app, false);
    let bounds = label_bounds(&mut app, name).unwrap();
    let theme = &app.prev.theme;
    // Give the same semibold title ample space at its actual screen position.
    // Compare the final glyph against that reference, including its faint edge.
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
    let color = ui::reading::title(theme);
    view.draw(
        &mut app.renderer,
        theme,
        &iced::advanced::renderer::Style { text_color: color },
        mouse::Cursor::Unavailable,
    );
    let bytes = app
        .renderer
        .screenshot(Size::new(1800, 1400), 2., ui::Scheme::of(theme).chrome);
    let end = (2. * bounds.x + 2. * bounds.width).round() as u32;
    let mut ink = 0;
    for y in (2. * bounds.y).ceil() as u32..(2. * (bounds.y + bounds.height)).floor() as u32 {
        for x in end - 11..end + 6 {
            let i = (y * 1800 + x) as usize * 4;
            let reference = &bytes[i..i + 3];
            ink += usize::from(reference != bar_paper(false));
            assert_eq!(
                &actual.get_pixel(x, y).0[..3],
                reference,
                "title at ({x}, {y})"
            );
        }
    }
    assert!(ink > 20, "sample must contain the f");
}

#[test]
fn full_screen_keeps_the_larger_controls_and_spaces_them_evenly() {
    for font in ui::reading::fonts() {
        iced::advanced::graphics::text::font_system()
            .write()
            .unwrap()
            .load_font(font);
    }
    let mut app = fixture(1512.);
    let windowed = reading_image(&mut app, false);
    let sidebar_width = |runs: &[(f32, f32)]| runs[0].1 - runs[0].0;
    let window_sidebar = sidebar_width(&ink_runs(
        &ink_columns(&windowed, false, (70., 200.), (12., 42.)),
        4.,
    ));
    for (width, gap) in [(1512., 30.), (1728., 34.)] {
        app.frame(0., Size::new(width, 700.), true);
        finish(&mut app);
        app.pointer = mouse::Cursor::Unavailable;
        assert_eq!(app.scroller().0.y, 54.);
        for dark in [false, true] {
            let image = reading_image(&mut app, dark);
            let runs = ink_runs(&ink_columns(&image, dark, (0., width), (10., 44.)), 12.);
            assert_eq!(sidebar_width(&runs), window_sidebar);
            // Assistant to More: eight even gaps, ink to ink. Faint outer
            // pixels of the dashed rotate arrows read up to a point wider,
            // as in the window bar.
            let right = &runs[runs.len() - 9..];
            for pair in right.windows(2) {
                let measured = pair[1].0 - pair[0].1;
                println!("{width} {dark}: gap {measured}");
                assert!(
                    (0. ..=1.).contains(&(measured - gap)),
                    "{width} {dark}: {pair:?}"
                );
            }
            // Search: the widest run of field colour through the bar's middle.
            let field = if dark {
                [0x35, 0x31, 0x2e]
            } else {
                [0xed, 0xe9, 0xe3]
            };
            let row: Vec<u32> = (0..image.width())
                .filter(|&x| (28..80).any(|y| image.get_pixel(x, y).0[..3] == field))
                .collect();
            let search = ink_runs(&row, 0.5)
                .into_iter()
                .max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)))
                .unwrap();
            // Its faint outline is the box's outer edge.
            let paper = bar_paper(dark);
            let differs = |x: u32| {
                let p = image.get_pixel(x, 54).0;
                (0..3).map(|c| p[c].abs_diff(paper[c]) as u32).sum::<u32>() > 12
            };
            let outer_left = (0..(2. * search.0) as u32)
                .rev()
                .find(|&x| !differs(x))
                .unwrap()
                + 1;
            let outer_right = ((2. * search.1) as u32..image.width())
                .find(|&x| !differs(x))
                .unwrap();
            let search = (outer_left as f32 / 2., outer_right as f32 / 2.);
            let expected_search = if width == 1728. { 308.2 } else { 172.5 };
            assert!(
                (search.1 - search.0 - expected_search).abs() <= 1.0,
                "{width}: Search {search:?} width {} (expected ~{expected_search})",
                search.1 - search.0
            );
            let before = runs.iter().rfind(|r| r.1 <= search.0).unwrap();
            let assistant = right[0];
            let clear_before = search.0 - before.1;
            let clear_after = assistant.0 - search.1;
            assert!(
                clear_before >= 64.5,
                "{width}: {clear_before} clear before Search"
            );
            assert!(
                clear_after >= 64.5,
                "{width}: {clear_after} clear after Search"
            );
            assert!(
                (clear_before - clear_after).abs() <= 1.0,
                "{width}: asymmetric clear space before={clear_before} after={clear_after}"
            );
        }
    }
}

fn named_key(key: keyboard::key::Named) -> Event {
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

fn press_at(app: &mut App, x: f32, y: f32) {
    app.pointer = mouse::Cursor::Available(iced::Point::new(x, y));
    app.settle(vec![
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    ]);
}

fn fifty_two_pages() -> App {
    let mut app = App::open_pdf("Fifty-two pages.pdf", |path| {
        numbered_packet(path, &[(612, 792); 52])
    });
    app.frame(TITLE_BAR, Size::new(900., 700.), false);
    app.mode(ViewMode::Continuous);
    app.shortcut(Action::ActualSize);
    app
}

/// Click into the page field and replace its number with `number`.
fn type_page(app: &mut App, number: &str) {
    let field = text_inputs(app)
        .into_iter()
        .find(|b| b.y > 20. && b.y < 54. && b.width < 80.)
        .expect("page field");
    press_at(app, field.center_x(), field.center_y());
    app.settle(
        (0..4)
            .map(|_| named_key(keyboard::key::Named::Backspace))
            .collect(),
    );
    app.settle(
        (0..4)
            .map(|_| named_key(keyboard::key::Named::Delete))
            .collect(),
    );
    for digit in number.chars() {
        app.settle(vec![typed(&digit.to_string())]);
    }
    assert_eq!(app.pdf().page_field_text().unwrap(), number, "typed");
}

fn scroll_pages(app: &mut App, pages: usize) {
    app.pointer = mouse::Cursor::Available(iced::Point::new(600., 400.));
    for _ in 0..pages {
        app.mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0., y: -800. },
        });
    }
}

#[test]
fn an_abandoned_page_number_gives_way_to_the_current_page() {
    let current = |app: &App| app.pdf().viewer().unwrap().current;
    // The control: the same clicks and scrolling with no page number typed.
    let mut plain = fifty_two_pages();
    press_at(&mut plain, 600., 400.);
    scroll_pages(&mut plain, 3);
    let expected = current(&plain);
    assert!(
        expected >= 2,
        "three pages of scrolling reached page {}",
        expected + 1
    );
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
                // Leaving alone goes nowhere and shows the page again.
                assert_eq!(current(&app), 0, "{number:?} {leave}");
                assert_eq!(
                    app.pdf().page_field_text().unwrap(),
                    "1",
                    "{number:?} {leave}"
                );
                press_at(&mut app, 600., 400.);
            }
            scroll_pages(&mut app, 3);
            let shown = app.pdf().page_field_text().unwrap();
            assert_eq!(current(&app), expected, "{number:?} {leave}");
            assert_eq!(shown, (expected + 1).to_string(), "{number:?} {leave}");
            // The page commands still act on the page they would have.
            assert_eq!(
                printed_numbers(&app.copied()),
                expected_copy,
                "{number:?} {leave}"
            );
        }
    }
    // Return still goes to a typed page, and ignores one out of range.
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
    use iced::advanced::widget::operation::TextInput;

    #[derive(Default)]
    struct Fields(Vec<Rectangle>);
    impl Operation for Fields {
        fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
            visit(self);
        }
        fn text_input(
            &mut self,
            _: Option<&iced::widget::Id>,
            bounds: Rectangle,
            _: &mut dyn TextInput,
        ) {
            self.0.push(bounds);
        }
    }

    let search_bounds = |app: &mut App| {
        let mut view = UserInterface::build(
            app.prev.view(app.id),
            app.size,
            app.cache.take().unwrap_or_default(),
            &mut app.renderer,
        );
        let mut fields = Fields::default();
        view.operate(&app.renderer, &mut fields);
        app.cache = Some(view.into_cache());
        fields
            .0
            .into_iter()
            .filter(|f| f.y < 54. && f.width > 60.)
            .max_by(|a, b| a.width.total_cmp(&b.width))
            .unwrap()
    };

    let press_backspace_with_fallback = |app: &mut App| -> bool {
        let key = Key::Named(keyboard::key::Named::Backspace);
        let event = Event::Keyboard(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key.clone(),
            physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Backspace),
            modifiers: Modifiers::empty(),
            location: keyboard::Location::Standard,
            text: None,
            repeat: false,
        });
        let mut ui = UserInterface::build(
            app.prev.view(app.id),
            app.size,
            app.cache.take().unwrap_or_default(),
            &mut app.renderer,
        );
        let mut messages = Vec::new();
        let (_, status) = ui.update(
            &[event],
            app.pointer,
            &mut app.renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        app.cache = Some(ui.into_cache());
        let captured = status.as_slice() != [iced::event::Status::Ignored];
        if !captured {
            messages.push(Message::Key(app.id, key, Modifiers::empty()));
        }
        app.deliver(messages);
        app.settle(vec![]);
        captured
    };

    // Case 1: thumbnails open — clicking Search either before or after the
    // abandoned page-edit cleanup runs (and even after switching away from the
    // window and back) must keep Search focused, let Search consume Backspace,
    // and save all six sheets intact on Close.
    for click_before_cleanup in [false, true] {
        for switch_away_and_back in [false, true] {
            let mut app = App::open_with(
                "Six sheets.pdf",
                |path| numbered_packet(path, &[(612, 792); 6]),
                |a, t| {
                    a.held = Some(Held::new());
                    a.absorb(t);
                },
            );
            app.frame(TITLE_BAR, Size::new(900., 700.), false);
            finish(&mut app);
            app.shortcut(Action::Thumbnails);
            app.settle(vec![]);
            let y = (65..700)
                .step_by(6)
                .find(|y| {
                    click_at(&mut app, 80., *y as f32)
                        .iter()
                        .any(|m| matches!(m, pdf_window::Message::ThumbnailPressed(1)))
                })
                .unwrap();
            app.pointer = mouse::Cursor::Available(iced::Point::new(80., y as f32));
            app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
            app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
            app.deliver(vec![Message::MouseReleased(app.id)]);
            app.settle(vec![]);

            app.shortcut(Action::GoToPage);
            finish(&mut app);
            let ms = app.pass(&[typed("2")]);
            assert!(
                ms.iter().any(|m| matches!(
                    m,
                    Message::Pdf(_, pdf_window::Message::PageInputChanged(_))
                ))
            );
            app.deliver(ms);
            app.settle(vec![]);
            app.wheel(-800.);
            if !click_before_cleanup {
                finish(&mut app);
            }

            let search = search_bounds(&mut app);
            let hits = click_at(&mut app, search.center_x(), search.center_y());
            let id = app.doc();
            app.deliver(hits.into_iter().map(|m| Message::Pdf(id, m)).collect());
            finish(&mut app);

            let ms = app.pass(&[typed("x")]);
            app.deliver(ms);
            assert_eq!(
                app.pdf().viewer().unwrap().search.query,
                "x",
                "click_before_cleanup={click_before_cleanup} switch={switch_away_and_back}: Search lost typed character"
            );
            if switch_away_and_back {
                app.settle(vec![Event::Window(window::Event::Unfocused)]);
                assert!(
                    !app.pdf().search_focused(),
                    "click_before_cleanup={click_before_cleanup}: focus ring should hide while window is unfocused"
                );
                app.settle(vec![Event::Window(window::Event::Focused)]);
                assert!(
                    app.pdf().search_focused(),
                    "click_before_cleanup={click_before_cleanup}: focus ring should return when window regains focus"
                );
            }
            let captured = press_backspace_with_fallback(&mut app);
            finish(&mut app);
            assert!(
                captured,
                "click_before_cleanup={click_before_cleanup} switch={switch_away_and_back}: Backspace escaped Search"
            );
            assert_eq!(
                app.pdf().viewer().unwrap().search.query,
                "",
                "click_before_cleanup={click_before_cleanup} switch={switch_away_and_back}: Search did not erase character"
            );

            let source = app.pdf().path().to_owned();
            app.deliver(vec![Message::CloseRequested(app.id)]);
            for _ in 0..8 {
                finish(&mut app);
                if !app.prev.closing.contains_key(&app.doc()) {
                    break;
                }
            }
            assert!(!app.prev.closing.contains_key(&app.doc()));
            assert!(matches!(app.prev.save_state(app.doc()), SaveState::Saved));
            let mut reopened = App::open_with(
                "Reopened.pdf",
                |path| {
                    std::fs::copy(&source, path).unwrap();
                },
                |a, t| {
                    a.held = Some(Held::new());
                    a.absorb(t);
                },
            );
            reopened.frame(TITLE_BAR, Size::new(900., 700.), false);
            finish(&mut reopened);
            assert_eq!(
                printed_numbers(&reopened),
                vec![1, 2, 3, 4, 5, 6],
                "click_before_cleanup={click_before_cleanup} switch={switch_away_and_back}: Close-saved PDF lost a sheet"
            );
        }
    }

    // Case 2: thumbnails closed — typing in Search across the delayed cleanup
    // must keep every character.
    let mut app = App::open_with(
        "Six sheets.pdf",
        |path| numbered_packet(path, &[(612, 792); 6]),
        |a, t| {
            a.held = Some(Held::new());
            a.absorb(t);
        },
    );
    app.frame(TITLE_BAR, Size::new(900., 700.), false);
    finish(&mut app);
    app.shortcut(Action::GoToPage);
    finish(&mut app);
    let ms = app.pass(&[typed("2")]);
    app.deliver(ms);
    app.settle(vec![]);
    app.wheel(-800.);
    let search = search_bounds(&mut app);
    let hits = click_at(&mut app, search.center_x(), search.center_y());
    let id = app.doc();
    app.deliver(hits.into_iter().map(|m| Message::Pdf(id, m)).collect());
    let ms = app.pass(&[typed("x")]);
    app.deliver(ms);
    finish(&mut app);
    let ms = app.pass(&[typed("y")]);
    app.deliver(ms);
    finish(&mut app);
    assert_eq!(app.pdf().viewer().unwrap().search.query, "xy");

    // Case 3: narrowing a window until Search temporarily leaves the bar and
    // widening back must restore Search as the active keyboard target so
    // Backspace edits the query instead of deleting a thumbnail page.
    for narrow_width in [762., 420.] {
        let mut app = App::open_with(
            "Six sheets.pdf",
            |path| numbered_packet(path, &[(612, 792); 6]),
            |a, t| {
                a.held = Some(Held::new());
                a.absorb(t);
            },
        );
        app.frame(TITLE_BAR, Size::new(1512., 700.), false);
        finish(&mut app);
        app.shortcut(Action::Thumbnails);
        app.shortcut(Action::Inspector);
        app.settle(vec![]);
        let y = (65..700)
            .step_by(6)
            .find(|y| {
                click_at(&mut app, 80., *y as f32)
                    .iter()
                    .any(|m| matches!(m, pdf_window::Message::ThumbnailPressed(1)))
            })
            .unwrap();
        app.pointer = mouse::Cursor::Available(iced::Point::new(80., y as f32));
        app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        app.deliver(vec![Message::MouseReleased(app.id)]);
        app.settle(vec![]);

        let search = search_bounds(&mut app);
        let hits = click_at(&mut app, search.center_x(), search.center_y());
        let id = app.doc();
        app.deliver(hits.into_iter().map(|m| Message::Pdf(id, m)).collect());
        finish(&mut app);
        let ms = app.pass(&[typed("q")]);
        app.deliver(ms);
        assert_eq!(app.pdf().viewer().unwrap().search.query, "q");

        app.frame(TITLE_BAR, Size::new(narrow_width, 700.), false);
        finish(&mut app);
        app.frame(TITLE_BAR, Size::new(1512., 700.), false);
        finish(&mut app);

        let ms = app.pass(&[typed("x")]);
        app.deliver(ms);
        assert_eq!(
            app.pdf().viewer().unwrap().search.query,
            "qx",
            "narrow_width={narrow_width}: Search lost focus after widening back"
        );
        let captured = press_backspace_with_fallback(&mut app);
        finish(&mut app);
        assert!(
            captured,
            "narrow_width={narrow_width}: Backspace escaped Search"
        );
        assert_eq!(app.pdf().viewer().unwrap().search.query, "q");

        let source = app.pdf().path().to_owned();
        app.deliver(vec![Message::CloseRequested(app.id)]);
        for _ in 0..8 {
            finish(&mut app);
            if !app.prev.closing.contains_key(&app.doc()) {
                break;
            }
        }
        assert!(!app.prev.closing.contains_key(&app.doc()));
        let mut reopened = App::open_with(
            "Reopened.pdf",
            |path| {
                std::fs::copy(&source, path).unwrap();
            },
            |a, t| {
                a.held = Some(Held::new());
                a.absorb(t);
            },
        );
        reopened.frame(TITLE_BAR, Size::new(900., 700.), false);
        finish(&mut reopened);
        assert_eq!(
            printed_numbers(&reopened),
            vec![1, 2, 3, 4, 5, 6],
            "narrow_width={narrow_width}: Close-saved PDF lost a sheet"
        );
    }
}

/// How far the first device-pixel row below the bar has moved away from
/// plain paper over the side margins (where no page lies beneath the bar).
fn margin_edge_ratio(app: &mut App, dark: bool) -> f32 {
    let image = reading_image(app, dark);
    // The bottom two points of the bar are uninterrupted paper across the
    // whole window, including above the page's shadow and at zero scroll.
    for y in 104..108 {
        assert!(
            (0..image.width()).all(|x| image.get_pixel(x, y).0[..3] == bar_paper(dark)),
            "document or shadow above the hairline at Retina row {y}"
        );
    }
    let paper = bar_paper(dark).map(|c| c as f32);
    let columns: Vec<u32> = (0..image.width())
        .filter(|&x| {
            [110, 112]
                .iter()
                .all(|&y| image.get_pixel(x, y).0[..3] == bar_paper(dark))
        })
        .collect();
    assert!(columns.len() >= 16, "{} paper columns", columns.len());
    let edge: f32 = columns
        .iter()
        .flat_map(|&x| image.get_pixel(x, 108).0[..3].to_vec())
        .map(|c| c as f32)
        .sum();
    let below: f32 = paper.iter().sum::<f32>() * columns.len() as f32;
    let white = 255. * (3 * columns.len()) as f32;
    if dark {
        (edge - below) / (white - below)
    } else {
        1. - edge / below
    }
}

/// The strength of the hairline over the scrolled page itself (light mode,
/// measured across columns where white page paper sits beneath the bar).
fn page_edge_ratio(app: &mut App) -> f32 {
    let image = reading_image(app, false);
    let columns: Vec<u32> = (0..image.width())
        .filter(|&x| {
            [110, 112]
                .iter()
                .all(|&y| image.get_pixel(x, y).0[..3] == [255, 255, 255])
        })
        .collect();
    assert!(columns.len() >= 16, "{} white page columns", columns.len());
    let edge: f32 = columns
        .iter()
        .flat_map(|&x| image.get_pixel(x, 108).0[..3].to_vec())
        .map(|c| c as f32)
        .sum();
    let below = 255. * (3 * columns.len()) as f32;
    1. - edge / below
}

#[test]
fn a_hairline_appears_under_the_bar_once_the_page_scrolls_beneath_it() {
    for font in ui::reading::fonts() {
        iced::advanced::graphics::text::font_system()
            .write()
            .unwrap()
            .load_font(font);
    }
    for fullscreen in [false, true] {
        let mut app = fixture(900.);
        if fullscreen {
            app.frame(0., Size::new(1512., 700.), true);
            finish(&mut app);
        }
        // Zoom slightly out so plain side paper margins are always visible on
        // both sides of the page at 900 pt and in full screen.
        app.tell_pdf(PdfMessage::Zoom(prev::pdf::viewer::Zoom::To(0.8)));
        finish(&mut app);
        app.pointer = mouse::Cursor::Unavailable;
        let canvas = app.scroller().0;
        assert_eq!(canvas.y, 54.);
        let at_top_margin = (
            margin_edge_ratio(&mut app, false),
            margin_edge_ratio(&mut app, true),
        );
        let at_top_page = page_edge_ratio(&mut app);
        // A document opens with its first page's top edge under the bar.
        let top = app.pdf().viewer().unwrap().view.y;
        assert_eq!(top, app.pdf().viewer().unwrap().layout.pages[0].unwrap().y);
        assert!(
            at_top_margin.0.abs() < 0.01
                && at_top_margin.1.abs() < 0.01
                && at_top_page.abs() < 0.01,
            "top margin {at_top_margin:?}, page {at_top_page}"
        );
        let mut shown = vec![];
        for points in [4., 16., 400.] {
            app.pointer =
                mouse::Cursor::Available(iced::Point::new(canvas.center_x(), canvas.center_y()));
            let before = app.pdf().viewer().unwrap().view.y;
            app.mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels {
                    x: 0.,
                    y: -(top + points - before),
                },
            });
            app.pointer = mouse::Cursor::Unavailable;
            assert_eq!(app.pdf().viewer().unwrap().view.y, top + points);
            // No room taken: the document view is where it was, the same size.
            assert_eq!(app.scroller().0, canvas);
            // Side paper margins stay completely clear of the hairline.
            let margin_light = margin_edge_ratio(&mut app, false);
            let margin_dark = margin_edge_ratio(&mut app, true);
            assert!(
                margin_light.abs() < 0.01 && margin_dark.abs() < 0.01,
                "hairline bled onto side paper margin at {points} pt (fullscreen {fullscreen}): light {margin_light}, dark {margin_dark}"
            );
            shown.push(page_edge_ratio(&mut app));
        }
        println!(
            "full screen {fullscreen}: top {at_top_page}, 4 points {}, 16 points {}, 400 points {}",
            shown[0], shown[1], shown[2]
        );
        // Black at 12% in light over the scrolled page: half after 4 points.
        assert!(
            (shown[0] - 0.06).abs() < 0.015 && (shown[1] - 0.12).abs() < 0.015,
            "{shown:?}"
        );
        assert!((shown[2] - 0.12).abs() < 0.015, "{shown:?}");
    }
}

#[test]
fn the_hairline_stays_hidden_in_the_margin_above_the_first_page() {
    let mut app = fixture(900.);
    app.tell_pdf(PdfMessage::Zoom(prev::pdf::viewer::Zoom::To(0.8)));
    finish(&mut app);
    app.pointer = mouse::Cursor::Unavailable;
    let top = app.pdf().viewer().unwrap().view.y;
    let canvas = app.scroller().0;
    app.pointer = mouse::Cursor::Available(iced::Point::new(canvas.center_x(), canvas.center_y()));
    app.mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x: 0., y: top },
    });
    app.pointer = mouse::Cursor::Unavailable;
    assert_eq!(app.pdf().viewer().unwrap().view.y, 0.);
    assert!(margin_edge_ratio(&mut app, false).abs() < 0.01);
    assert!(page_edge_ratio(&mut app).abs() < 0.01);
}

#[test]
#[ignore = "writes round 6 pictures of the hairline, page field and name width to PREV_READING_PICTURES"]
fn round_six_pictures() {
    let out = PathBuf::from(std::env::var_os("PREV_READING_PICTURES").unwrap());
    std::fs::create_dir_all(&out).unwrap();
    for font in ui::reading::fonts() {
        iced::advanced::graphics::text::font_system()
            .write()
            .unwrap()
            .load_font(font);
    }
    for fullscreen in [false, true] {
        let mut app = fixture(900.);
        if fullscreen {
            app.frame(0., Size::new(1512., 700.), true);
            finish(&mut app);
        }
        let mode = if fullscreen {
            "scrolled-fullscreen"
        } else {
            "scrolled"
        };
        let top = app.pdf().viewer().unwrap().view.y;
        let canvas = app.scroller().0;
        for points in [0., 4., 16., 400.] {
            app.pointer =
                mouse::Cursor::Available(iced::Point::new(canvas.center_x(), canvas.center_y()));
            let now = app.pdf().viewer().unwrap().view.y;
            app.mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels {
                    x: 0.,
                    y: -(top + points - now),
                },
            });
            app.pointer = mouse::Cursor::Unavailable;
            finish(&mut app);
            for dark in [false, true] {
                capture(&mut app, dark, &out, &format!("{mode}-{points}"));
            }
        }
    }
    let mut app = fixture(900.);
    type_page(&mut app, "7");
    app.pointer = mouse::Cursor::Unavailable;
    // The sidebar spring advances on redraw. A single frame can catch its
    // first tab offscreen even after all document-loading work has finished.
    let start = Instant::now();
    for frame in 0..60 {
        app.settle(vec![Event::Window(window::Event::RedrawRequested(
            start + Duration::from_millis(16 * frame),
        ))]);
    }
    capture(&mut app, false, &out, "page-field-typing");
    for digits in ["1", "12", "123", "4381"] {
        type_page(&mut app, digits);
        app.pointer = mouse::Cursor::Unavailable;
        capture(
            &mut app,
            false,
            &out,
            &format!("page-field-typing-{digits}"),
        );
    }
    press_at(&mut app, 600., 400.);
    scroll_pages(&mut app, 3);
    app.pointer = mouse::Cursor::Unavailable;
    finish(&mut app);
    for dark in [false, true] {
        capture(&mut app, dark, &out, "page-field-after-leaving");
    }
    let mut sample_doc = named_fixture(
        889.,
        "Field Survey Guide - Coastal Hydrology, Spring Season.pdf",
    );
    for width in [613., 712., 889., 1200.] {
        sample_doc.frame(TITLE_BAR, Size::new(width, 700.), false);
        finish(&mut sample_doc);
        let shown = laid_out_labels(&mut sample_doc)
            .into_iter()
            .find(|(s, b)| s.ends_with(".pdf") && b.y < 54.)
            .unwrap();
        println!("survey name at {width}: {} in {}", shown.0, shown.1.width);
        for dark in [false, true] {
            capture(&mut sample_doc, dark, &out, "survey-name");
        }
    }
}

#[test]
fn search_focus_ring_tracks_click_shortcut_escape_outside_and_window_unfocus() {
    use iced::advanced::widget::operation::TextInput;

    #[derive(Default)]
    struct Fields(Vec<Rectangle>);
    impl Operation for Fields {
        fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
            visit(self);
        }
        fn text_input(
            &mut self,
            _: Option<&iced::widget::Id>,
            bounds: Rectangle,
            _: &mut dyn TextInput,
        ) {
            self.0.push(bounds);
        }
    }

    let search_bounds = |app: &mut App| {
        let mut view = UserInterface::build(
            app.prev.view(app.id),
            app.size,
            app.cache.take().unwrap_or_default(),
            &mut app.renderer,
        );
        let mut fields = Fields::default();
        view.operate(&app.renderer, &mut fields);
        app.cache = Some(view.into_cache());
        fields
            .0
            .into_iter()
            .filter(|f| f.y < 54. && f.width > 60.)
            .max_by(|a, b| a.width.total_cmp(&b.width))
            .unwrap()
    };

    let coral_border_pixels = |app: &mut App, dark: bool, bounds: Rectangle| -> usize {
        let image = reading_image(app, dark);
        let x0 = ((bounds.x - 24.).max(0.) * 2.) as u32;
        let x1 = (((bounds.x + bounds.width + 24.).min(app.size.width)) * 2.) as u32;
        let y0 = 12_u32;
        let y1 = 96_u32;
        let mut count = 0;
        for y in y0..y1 {
            for x in x0..x1 {
                let [r, g, b, _] = image.get_pixel(x, y).0;
                // Coral accent has noticeably stronger red than green/blue.
                if r > g.saturating_add(35) && r > b.saturating_add(45) {
                    count += 1;
                }
            }
        }
        count
    };

    let mut app = fixture(900.);
    app.pointer = mouse::Cursor::Unavailable;
    assert!(!app.pdf().search_focused());
    let search = search_bounds(&mut app);
    for dark in [false, true] {
        assert_eq!(
            coral_border_pixels(&mut app, dark, search),
            0,
            "unfocused search should have no coral focus ring (dark={dark})"
        );
    }

    // Clicking Search focuses it and renders the coral focus ring.
    let hits = click_at(&mut app, search.center_x(), search.center_y());
    let id = app.doc();
    app.deliver(hits.into_iter().map(|m| Message::Pdf(id, m)).collect());
    finish(&mut app);
    assert!(app.pdf().search_focused());
    for dark in [false, true] {
        assert!(
            coral_border_pixels(&mut app, dark, search) > 100,
            "focused search should render coral focus ring (dark={dark})"
        );
    }

    // Escape clears focus and the ring.
    app.settle(vec![named_key(keyboard::key::Named::Escape)]);
    assert!(!app.pdf().search_focused());

    // ⌘F focuses Search and allows immediate typing.
    app.shortcut(Action::Find);
    finish(&mut app);
    assert!(app.pdf().search_focused());
    let ms = app.pass(&[typed("q")]);
    app.deliver(ms);
    assert_eq!(app.pdf().viewer().unwrap().search.query, "q");

    // Clicking outside clears focus and the ring.
    press_at(&mut app, 450., 400.);
    finish(&mut app);
    assert!(!app.pdf().search_focused());

    // Window losing focus hides the ring without dropping Search as the
    // returning keyboard target.
    app.shortcut(Action::Find);
    finish(&mut app);
    assert!(app.pdf().search_focused());
    let ms = app.pass(&[typed("z")]);
    app.deliver(ms);
    assert_eq!(app.pdf().viewer().unwrap().search.query, "z");
    app.settle(vec![Event::Window(window::Event::Unfocused)]);
    assert!(!app.pdf().search_focused());
    app.settle(vec![Event::Window(window::Event::Focused)]);
    assert!(app.pdf().search_focused());
    app.settle(vec![named_key(keyboard::key::Named::Backspace)]);
    assert_eq!(app.pdf().viewer().unwrap().search.query, "");

    // At minimum width with Inspector open, More clears AppKit's unified
    // green zoom button (x = 65..=78, edge 79).
    let mut narrow = fixture(420.);
    narrow.frame(TITLE_BAR, Size::new(420., 320.), false);
    narrow.shortcut(Action::Inspector);
    finish(&mut narrow);
    for x in 65..=80 {
        let hits = click_at(&mut narrow, x as f32, 23.);
        assert!(
            !hits
                .iter()
                .any(|m| matches!(m, pdf_window::Message::Overflow(_))),
            "More hit area overlapped unified window buttons at x={x}"
        );
    }
    let more_x = (82..=140).find(|&x| {
        click_at(&mut narrow, x as f32, 23.)
            .iter()
            .any(|m| matches!(m, pdf_window::Message::Overflow(_)))
    });
    assert!(
        more_x.is_some(),
        "More button should remain clickable past unified window button reserve"
    );
}

#[test]
#[ignore = "writes UI polish bar renders to PREV_UI_POLISH_RENDERS"]
fn ui_polish_pictures() {
    let out = PathBuf::from(std::env::var_os("PREV_UI_POLISH_RENDERS").unwrap());
    std::fs::create_dir_all(&out).unwrap();
    for font in ui::reading::fonts() {
        iced::advanced::graphics::text::font_system()
            .write()
            .unwrap()
            .load_font(font);
    }

    let save_bar = |app: &mut App, dark: bool, name: &str| {
        let full = reading_image(app, dark);
        let strip_height = full.height().min(180);
        let strip = ::image::imageops::crop_imm(&full, 0, 0, full.width(), strip_height).to_image();
        let mode = if dark { "dark" } else { "light" };
        strip.save(out.join(format!("{name}-{mode}.png"))).unwrap();
    };

    // 1. Ordinary 900 pt bar: Search unfocused vs focused (coral focus ring).
    let mut app = fixture(900.);
    app.pointer = mouse::Cursor::Unavailable;
    for dark in [false, true] {
        save_bar(&mut app, dark, "ordinary-search-unfocused-900");
    }
    app.shortcut(Action::Find);
    finish(&mut app);
    assert!(app.pdf().search_focused());
    for dark in [false, true] {
        save_bar(&mut app, dark, "ordinary-search-focused-900");
    }

    // 2. Full-screen bar at 1512 and 1728 pt: wider centered Search bar.
    for width in [1512., 1728.] {
        let mut fs = fixture(width);
        fs.frame(0., Size::new(width, 700.), true);
        finish(&mut fs);
        fs.pointer = mouse::Cursor::Unavailable;
        for dark in [false, true] {
            save_bar(&mut fs, dark, &format!("fullscreen-{}", width as u32));
        }
        if width == 1728. {
            fs.shortcut(Action::Find);
            finish(&mut fs);
            let ms = fs.pass(&[typed("P"), typed("a"), typed("g"), typed("e")]);
            fs.deliver(ms);
            finish(&mut fs);
            for dark in [false, true] {
                save_bar(&mut fs, dark, "fullscreen-1728-search-focused");
            }
        }
    }
}

#[test]
fn name_popover_opens_on_filename_only_selects_stem_and_handles_keys() {
    use iced::keyboard::{self, Key, Modifiers, key::Named};

    let mut app = App::open_pdf("Coastal survey.pdf", five_pages);
    for (fullscreen, width) in [(false, 900.), (true, 1512.)] {
        app.frame(
            if fullscreen { 0. } else { TITLE_BAR },
            Size::new(width, 700.),
            fullscreen,
        );
        // Clicking the page line must not open the name popover.
        let page_bounds = label_bounds(&mut app, &prev::fl!("reading-page")).unwrap();
        let got = click_at(&mut app, page_bounds.center_x(), page_bounds.center_y());
        assert!(
            !got.iter()
                .any(|m| matches!(m, pdf_window::Message::ToggleNamePopover)),
            "clicking page line opened name popover at {width} fullscreen={fullscreen}"
        );

        // Clicking the filename opens the popover with the stem selected.
        let title_bounds = label_bounds(&mut app, "Coastal survey.pdf").unwrap();
        let got = click_at(&mut app, title_bounds.center_x(), title_bounds.center_y());
        assert!(
            matches!(got.as_slice(), [pdf_window::Message::ToggleNamePopover]),
            "expected ToggleNamePopover, got {got:?}"
        );
        app.deliver(
            got.into_iter()
                .map(|m| Message::Pdf(app.doc(), m))
                .collect(),
        );
        app.settle(vec![]);
        assert!(app.pdf().name_popover_open());
        assert_eq!(
            app.pdf().name_popover_text().as_deref(),
            Some("Coastal survey.pdf")
        );
        assert_eq!(
            app.pdf().name_popover_selection().as_deref(),
            Some("Coastal survey")
        );

        // Tab does nothing special: keeps popover open and does not insert a tab.
        let tab = Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(Named::Tab),
            modified_key: Key::Named(Named::Tab),
            physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Tab),
            location: keyboard::Location::Standard,
            modifiers: Modifiers::empty(),
            text: None,
            repeat: false,
        });
        let tab_msgs = app.pass(&[tab]);
        app.deliver(tab_msgs);
        assert!(app.pdf().name_popover_open());
        assert_eq!(
            app.pdf().name_popover_text().as_deref(),
            Some("Coastal survey.pdf")
        );

        // Esc closes the popover.
        let esc = Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(Named::Escape),
            modified_key: Key::Named(Named::Escape),
            physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Escape),
            location: keyboard::Location::Standard,
            modifiers: Modifiers::empty(),
            text: None,
            repeat: false,
        });
        let esc_msgs = app.pass(&[esc]);
        app.deliver(esc_msgs);
        app.settle(vec![]);
        assert!(!app.pdf().name_popover_open());

        // Clicking the filename opens again; clicking outside closes it.
        let got = click_at(&mut app, title_bounds.center_x(), title_bounds.center_y());
        app.deliver(
            got.into_iter()
                .map(|m| Message::Pdf(app.doc(), m))
                .collect(),
        );
        app.settle(vec![]);
        assert!(app.pdf().name_popover_open());

        let outside = click_at(&mut app, width - 80., 500.);
        app.deliver(
            outside
                .into_iter()
                .map(|m| Message::Pdf(app.doc(), m))
                .collect(),
        );
        app.settle(vec![]);
        assert!(!app.pdf().name_popover_open());

        // Clicking the filename again toggles it closed.
        let got = click_at(&mut app, title_bounds.center_x(), title_bounds.center_y());
        app.deliver(
            got.into_iter()
                .map(|m| Message::Pdf(app.doc(), m))
                .collect(),
        );
        app.settle(vec![]);
        assert!(app.pdf().name_popover_open());
        let got = click_at(&mut app, title_bounds.center_x(), title_bounds.center_y());
        app.deliver(
            got.into_iter()
                .map(|m| Message::Pdf(app.doc(), m))
                .collect(),
        );
        app.settle(vec![]);
        assert!(!app.pdf().name_popover_open());
    }
}

#[test]
fn shortened_filename_shows_hover_tooltip_only_when_truncated_and_popover_closed() {
    check_filename_hover_tooltip(None);
}

fn check_filename_hover_tooltip(pictures: Option<&Path>) {
    let tooltip_pill_below = |app: &mut App, title: Rectangle, label: &str| -> bool {
        let pos = iced::Point::new(title.center_x(), title.center_y());
        app.pointer = mouse::Cursor::Available(pos);
        app.settle(vec![Event::Mouse(mouse::Event::CursorMoved {
            position: pos,
        })]);
        std::thread::sleep(Duration::from_millis(500));
        let image = reading_image(app, false);
        if let Some(pictures) = pictures {
            ::image::imageops::crop_imm(&image, 0, 0, image.width(), 400.min(image.height()))
                .to_image()
                .save(pictures.join(format!("tooltip-{label}.png")))
                .unwrap();
        }
        // `bar::hover` renders a dark charcoal pill (#1c1e21) below the title at 2x Retina.
        let y0 = ((title.y + title.height) * 2.) as u32;
        let y1 = ((title.y + title.height + 40.) * 2.).min(image.height() as f32) as u32;
        let x0 = (title.x * 2.).max(0.) as u32;
        let x1 = ((title.x + title.width + 120.) * 2.).min(image.width() as f32) as u32;
        (y0..y1).any(|y| (x0..x1).any(|x| image.get_pixel(x, y).0 == [0x1c, 0x1e, 0x21, 255]))
    };

    // 1. Long filename that truncates in the reading bar: tooltip appears on hover
    // while popover is closed, and disappears once the rename popover is open.
    let long_name = "David L. Nelson, Michael M. Cox, Aaron A. Hoskins - Lehninger Principles of Biochemistry, Eighth Edition.pdf";
    let mut long = named_fixture(900., long_name);
    let (shown, title_bounds) = laid_out_labels(&mut long)
        .into_iter()
        .find(|(s, b)| s.ends_with(".pdf") && s.contains('…') && b.y < 54.)
        .expect("shortened filename in reading bar");
    assert_ne!(shown, long_name);
    assert!(
        tooltip_pill_below(&mut long, title_bounds, "shortened"),
        "expected full-filename hover tooltip below shortened title"
    );

    // Opening the rename popover must suppress the filename hover tooltip.
    long.deliver(vec![Message::Pdf(
        long.doc(),
        pdf_window::Message::ToggleNamePopover,
    )]);
    long.settle(vec![]);
    assert!(long.pdf().name_popover_open());
    assert!(
        !tooltip_pill_below(&mut long, title_bounds, "popover-open"),
        "filename hover tooltip must not show while name popover is open"
    );

    // 2. Short filename that fits completely: no filename hover tooltip on hover.
    let short_name = "Coastal survey.pdf";
    let mut short = named_fixture(900., short_name);
    let title_bounds = label_bounds(&mut short, short_name).expect("full short filename");
    assert!(
        !tooltip_pill_below(&mut short, title_bounds, "full-name-fits"),
        "full filename that already fits must not show a hover tooltip"
    );
}

#[test]
#[ignore = "writes name popover Retina pictures to PREV_RENAME_PICTURES"]
fn name_popover_pictures() {
    let out = PathBuf::from(std::env::var_os("PREV_RENAME_PICTURES").unwrap());
    std::fs::create_dir_all(&out).unwrap();
    for font in ui::reading::fonts() {
        iced::advanced::graphics::text::font_system()
            .write()
            .unwrap()
            .load_font(font);
    }

    check_filename_hover_tooltip(Some(&out));

    let save_crop = |app: &mut App, dark: bool, name: &str| {
        let full = reading_image(app, dark);
        let theme = if dark { "dark" } else { "light" };
        // Crop top region around the reading bar and popover at 2x Retina.
        let crop_w = full.width().min(1280);
        let crop_h = full.height().min(520);
        let cropped = ::image::imageops::crop_imm(&full, 0, 0, crop_w, crop_h).to_image();
        cropped
            .save(out.join(format!("{name}-{theme}.png")))
            .unwrap();
    };

    let folder_fixture = |width: f32, relative: &str| {
        let mut app = App::open_with(
            relative,
            |path| {
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent).unwrap();
                }
                numbered_packet(path, &[(612, 792); 12]);
            },
            |app, opening| {
                app.held = Some(Held::new());
                app.absorb(opening);
            },
        );
        app.frame(TITLE_BAR, Size::new(width, 700.), false);
        app.deliver(vec![Message::ScaleFactor(app.id, 2.)]);
        finish(&mut app);
        app
    };

    // 1. Short name (light & dark): stem selected, .pdf unselected, folder below.
    let mut short = folder_fixture(900., "Field notes/Coastal survey.pdf");
    let short_id = short.doc();
    let open = short
        .prev
        .pdf_mut(short_id)
        .unwrap()
        .open_name_popover_with_text("Coastal survey.pdf");
    short.absorb(open.map(move |m| Message::Pdf(short_id, m)));
    short.settle(vec![]);
    short.pointer = mouse::Cursor::Unavailable;
    for dark in [false, true] {
        save_crop(&mut short, dark, "short-name");
    }

    // 2. Lehninger long name (light & dark): wraps across lines, stem selected.
    let lehninger = "David L. Nelson, Michael M. Cox, Aaron A. Hoskins - Lehninger Principles of Biochemistry, Eighth Edition.pdf";
    let lehninger_rel = format!("Biochemistry/{lehninger}");
    let mut long = folder_fixture(900., &lehninger_rel);
    let long_id = long.doc();
    let open = long
        .prev
        .pdf_mut(long_id)
        .unwrap()
        .open_name_popover_with_text(lehninger);
    long.absorb(open.map(move |m| Message::Pdf(long_id, m)));
    long.settle(vec![]);
    long.pointer = mouse::Cursor::Unavailable;
    for dark in [false, true] {
        save_crop(&mut long, dark, "lehninger-name");
    }

    // 3. "Saving…" state (light & dark): read-only field, "Saving…" on line 2.
    let target = long.pdf().path().with_file_name("Lehninger_Graded.pdf");
    let _ = long
        .prev
        .pdf_mut(long_id)
        .unwrap()
        .wait_for_rename_settle(target);
    long.settle(vec![]);
    for dark in [false, true] {
        save_crop(&mut long, dark, "saving-state");
    }

    // 4. Error message state (light & dark): coral ink replaces line 2.
    short
        .prev
        .pdf_mut(short_id)
        .unwrap()
        .set_name_popover_error(prev::fl!("rename-taken"));
    short.settle(vec![]);
    for dark in [false, true] {
        save_crop(&mut short, dark, "message-taken");
    }

    // 5. Full screen Lehninger (light): left edge aligned with full-screen name.
    let mut fs = folder_fixture(1512., &lehninger_rel);
    let fs_id = fs.doc();
    fs.frame(0., Size::new(1512., 700.), true);
    finish(&mut fs);
    let open = fs
        .prev
        .pdf_mut(fs_id)
        .unwrap()
        .open_name_popover_with_text(lehninger);
    fs.absorb(open.map(move |m| Message::Pdf(fs_id, m)));
    fs.settle(vec![]);
    fs.pointer = mouse::Cursor::Unavailable;
    save_crop(&mut fs, false, "fullscreen-lehninger");
}

fn load_toolbar_picture_fonts() {
    let mut fonts = iced::advanced::graphics::text::font_system()
        .write()
        .unwrap();
    for font in ui::reading::fonts() {
        fonts.load_font(font);
    }
}

fn toolbar_click(app: &mut App, point: iced::Point) {
    move_pointer(app, point);
    app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
}

fn toolbar_click_label(app: &mut App, name: &str) {
    let point = label_bounds(app, name)
        .unwrap_or_else(|| panic!("Missing {name}"))
        .center();
    toolbar_click(app, point);
}

fn open_customizing(app: &mut App) {
    toolbar_click(app, iced::Point::new(app.size.width - 21., 27.));
    toolbar_click_label(app, "Customize Toolbar…");
    assert!(app.pdf().is_customizing());
    app.pointer = mouse::Cursor::Unavailable;
    app.settle(vec![]);
}

fn begin_toolbar_drag(app: &mut App, start: iced::Point, end: iced::Point) {
    move_pointer(app, start);
    app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    for i in 1..=3 {
        move_pointer(app, start + (end - start) * (i as f32 / 3.));
    }
    assert_eq!(reading_cursor(app), mouse::Interaction::Grabbing);
}

fn set_toolbar_layout(app: &mut App, left: &[&str], right: &[&str]) {
    let saved = prev_store::settings::ReadingBar {
        left: left.iter().map(|name| (*name).to_owned()).collect(),
        right: right.iter().map(|name| (*name).to_owned()).collect(),
    };
    let layout = pdf_window::ReadingBarLayout::from_settings(Some(&saved));
    app.deliver(vec![Message::Pdf(
        app.doc(),
        pdf_window::Message::ReadingBarChanged(layout),
    )]);
    app.settle(vec![]);
}

const TOOLS_LEFT: &[&str] = &["sidebar", "back", "forward", "bookmark"];
const TOOLS_RIGHT: &[&str] = &["fit-width", "fit-page", "mark-up", "undo", "redo", "share"];
const BOOKMARK_DROP: iced::Point = iced::Point::new(678., 27.);

#[test]
fn drag_through_the_real_bar() {
    let mut app = fixture(889.);
    let path = app._dir.path().join("toolbar-settings.toml");
    app.prev.settings_path = Some(path.clone());
    open_customizing(&mut app);
    let start = label_bounds(&mut app, "Bookmark").unwrap().center();
    begin_toolbar_drag(&mut app, start, BOOKMARK_DROP);
    app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    finish(&mut app);
    let saved = Settings::load_from(&path).unwrap().reading_bar.unwrap();
    assert_eq!(
        saved.right,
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
    assert!(matches!(
        click_at(&mut app, 657., 27.).as_slice(),
        [pdf_window::Message::ReadingShortcut(Action::ToggleBookmark)]
    ));
}

#[test]
fn scroll_position_survives_customizing() {
    let mut app = fixture(889.);
    app.mode(ViewMode::Continuous);
    app.tell_pdf(PdfMessage::GoTo {
        page: 4,
        point: None,
    });
    app.wheel(-35.);
    assert_eq!(app.pdf().viewer().unwrap().current, 4);
    let before = app.offset();
    open_customizing(&mut app);
    toolbar_click_label(&mut app, "Done");
    assert_eq!(app.pdf().viewer().unwrap().current, 4);
    assert_eq!(app.offset(), before);
}

#[test]
fn other_windows_follow() {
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
    let first = app.pdf().reading_bar_layout().clone();
    assert_eq!(
        first.to_settings().unwrap().right.last().unwrap(),
        "bookmark"
    );
    assert_eq!(
        app.prev
            .pdf_mut(app.prev.doc(other))
            .unwrap()
            .reading_bar_layout(),
        &first
    );
    let open = pdf_window::Message::Customize(pdf_window::Customize::Open);
    // Let the second PDF finish opening before switching its mode.
    let first_id = app.id;
    app.id = other;
    finish(&mut app);
    app.deliver(vec![Message::Pdf(app.prev.doc(other), open)]);
    assert!(app.pdf().is_customizing());
    assert!(
        !app.prev
            .pdf_mut(app.prev.doc(first_id))
            .unwrap()
            .is_customizing()
    );
}

#[test]
#[ignore = "writes Retina pictures to PREV_READING_PICTURES"]
fn customize_toolbar_pictures() {
    load_toolbar_picture_fonts();
    let out = PathBuf::from(std::env::var_os("PREV_READING_PICTURES").unwrap());
    std::fs::create_dir_all(&out).unwrap();

    let mut app = fixture(889.);
    open_customizing(&mut app);
    for dark in [false, true] {
        capture(&mut app, dark, &out, "customize-open");
    }
    let bookmark = label_bounds(&mut app, "Bookmark").unwrap();
    // An off-center grab keeps the ghost beside the coral line.
    let start = iced::Point::new(bookmark.center_x() - 22., 126.);
    begin_toolbar_drag(&mut app, start, BOOKMARK_DROP);
    for dark in [false, true] {
        capture(&mut app, dark, &out, "customize-drag-in");
    }
    app.shortcut(Action::Escape);
    begin_toolbar_drag(
        &mut app,
        iced::Point::new(821., 27.),
        iced::Point::new(702., 127.),
    );
    capture(&mut app, false, &out, "customize-drag-out");
    app.shortcut(Action::Escape);
    begin_toolbar_drag(
        &mut app,
        iced::Point::new(142., 27.),
        iced::Point::new(843., 27.),
    );
    capture(&mut app, false, &out, "customize-reorder");
    app.shortcut(Action::Escape);
    toolbar_click_label(&mut app, "Done");

    set_toolbar_layout(&mut app, TOOLS_LEFT, TOOLS_RIGHT);
    app.pointer = mouse::Cursor::Unavailable;
    capture(&mut app, false, &out, "customized-bar");
    toolbar_click(&mut app, iced::Point::new(868., 27.));
    assert!(label_bounds(&mut app, "Customize Toolbar…").is_some());
    app.pointer = mouse::Cursor::Unavailable;
    capture(&mut app, false, &out, "customized-more");
    app.shortcut(Action::Escape);

    open_customizing(&mut app);
    // Fit Page is the second of six right-hand items in this arrangement.
    toolbar_click(&mut app, iced::Point::new(657., 27.));
    app.pointer = mouse::Cursor::Unavailable;
    capture(&mut app, false, &out, "customize-selected");
    toolbar_click_label(&mut app, "Reset to Default");
    toolbar_click_label(&mut app, "Done");
    finish(&mut app);
    app.pointer = mouse::Cursor::Unavailable;
    capture(&mut app, false, &out, "after-reset");

    app.frame(TITLE_BAR, Size::new(613., 700.), false);
    set_toolbar_layout(&mut app, TOOLS_LEFT, TOOLS_RIGHT);
    finish(&mut app);
    capture(&mut app, false, &out, "customized-bar");

    let mut wide = fixture(1512.);
    open_customizing(&mut wide);
    capture(&mut wide, false, &out, "customize-open");
    set_toolbar_layout(
        &mut wide,
        TOOLS_LEFT,
        &[
            "assistant",
            "fit-width",
            "fit-page",
            "rotate-right",
            "mark-up",
            "info",
            "share",
            "notes",
            "undo",
            "redo",
            "rotate-left",
            "zoom-out",
            "zoom-in",
            "one-page",
            "two-pages",
        ],
    );
    assert!(
        label_bounds(
            &mut wide,
            "Every tool is on the bar. Drag one here to take it off."
        )
        .is_some()
    );
    capture(&mut wide, false, &out, "customize-all-placed");
}

#[test]
#[ignore = "writes default and post-Reset Retina crops to PREV_READING_PICTURES"]
fn standard_toolbar_pixels() {
    let out = PathBuf::from(std::env::var_os("PREV_READING_PICTURES").unwrap());
    load_toolbar_picture_fonts();
    for width in [613., 712., 889., 1200., 1512., 1728.] {
        let mut app = fixture(width);
        for state in ["standard", "reset"] {
            if state == "reset" {
                set_toolbar_layout(&mut app, TOOLS_LEFT, TOOLS_RIGHT);
                open_customizing(&mut app);
                toolbar_click_label(&mut app, "Reset to Default");
                toolbar_click_label(&mut app, "Done");
                finish(&mut app);
                assert!(app.prev.settings.reading_bar.is_none());
                assert_eq!(
                    app.pdf().reading_bar_layout(),
                    &pdf_window::ReadingBarLayout::standard()
                );
                app.pointer = mouse::Cursor::Unavailable;
                app.settle(vec![]);
            }
            for dark in [false, true] {
                let frame = reading_image(&mut app, dark);
                ::image::imageops::crop_imm(&frame, 0, 0, frame.width(), 108)
                    .to_image()
                    .save(out.join(format!(
                        "{state}-{width}-{}.png",
                        if dark { "dark" } else { "light" }
                    )))
                    .unwrap();
            }
        }
    }
}

#[test]
fn expanded_fullscreen_leaves_customizing_and_the_narrow_bar_keeps_it_available() {
    let mut app = fixture(889.);
    open_customizing(&mut app);
    app.frame(0., Size::new(1512., 700.), true);
    assert!(!app.pdf().is_customizing());
    toolbar_click(&mut app, iced::Point::new(1492., 27.));
    assert!(label_bounds(&mut app, "Page layout").is_some());
    assert!(label_bounds(&mut app, "Customize Toolbar…").is_none());
    app.shortcut(Action::Escape);
    app.frame(0., Size::new(889., 700.), true);
    open_customizing(&mut app);
}

#[path = "tips_tests.rs"]
mod tips_tests;

fn search_fixture(width: f32, height: f32) -> App {
    let mut app = App::open_with(
        "Exam 4 Study Guide.pdf",
        |path| {
            let mut objects = vec![
                b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
                format!("<< /Type /Pages /Count 52 /Kids [3 0 R {}] >>",
                    (7..58).map(|id| format!("{id} 0 R")).collect::<Vec<_>>().join(" ")
                ).into_bytes(),
                b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_vec(),
            ];
            let mut body = String::from(
                "BT /F1 30 Tf 72 722 Td (Exam 4 Study Guide) Tj /F1 17 Tf 0 -33 Td (Carbohydrate metabolism) Tj ET\n",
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
        },
        |app, opening| {
            app.held = Some(Held::new());
            app.absorb(opening);
        },
    );
    app.frame(TITLE_BAR, Size::new(width, height), false);
    app.deliver(vec![Message::ScaleFactor(app.id, 2.)]);
    finish(&mut app);
    app
}

const COMPACT_SEARCH: iced::Point = iced::Point::new(340., 27.);
const NARROW_MORE: iced::Point = iced::Point::new(383., 27.);

fn type_text_in_app(app: &mut App, value: &str) {
    for char in value.chars() {
        app.settle(vec![typed(char.encode_utf8(&mut [0; 4]))]);
    }
}

fn query(app: &App) -> &str {
    &app.pdf().viewer().unwrap().search.query
}

#[test]
fn compact_search_opens_on_click_and_cmd_f() {
    let mut app = search_fixture(420., 320.);
    toolbar_click(&mut app, COMPACT_SEARCH);
    assert!(app.pdf().search_focused());
    type_text_in_app(&mut app, "glucose");
    finish(&mut app);
    assert_eq!(query(&app), "glucose");
    assert!(label_bounds(&mut app, "1 of 12").is_some());
    app.settle(vec![named_key(keyboard::key::Named::Escape)]);
    assert!(!app.pdf().search_focused());
    assert!(label_bounds(&mut app, "1 of 12").is_none());
    app.pointer = mouse::Cursor::Unavailable;
    let active = reading_image(&mut app, false);
    assert_eq!(active.get_pixel(674, 34).0, [232, 227, 220, 255]);
    assert_eq!(query(&app), "glucose");
    app.shortcut(Action::Find);
    assert!(app.pdf().search_focused());
    type_text_in_app(&mut app, "q");
    assert_eq!(query(&app), "q");
}

#[test]
fn escape_closes_only_the_dropdown() {
    let mut app = search_fixture(420., 320.);
    app.shortcut(Action::SelectAll);
    let selection = app.pdf().viewer().unwrap().selection;
    assert!(selection.is_some());
    app.shortcut(Action::Find);
    app.settle(vec![named_key(keyboard::key::Named::Escape)]);
    assert!(!app.pdf().search_focused());
    assert_eq!(app.pdf().viewer().unwrap().selection, selection);
    app.shortcut(Action::Escape);
    assert!(app.pdf().viewer().unwrap().selection.is_none());
}

#[test]
fn cmd_g_moves_with_the_dropdown_closed() {
    let mut app = search_fixture(420., 320.);
    app.shortcut(Action::Find);
    type_text_in_app(&mut app, "glucose");
    finish(&mut app);
    let current = |app: &App| app.pdf().viewer().unwrap().search.current;
    assert_eq!(current(&app), Some(0));
    app.shortcut(Action::Escape);
    app.shortcut(Action::FindNext);
    assert_eq!(current(&app), Some(1));
    app.shortcut(Action::FindPrevious);
    assert_eq!(current(&app), Some(0));
    assert!(!app.pdf().search_focused());
}

#[test]
fn popovers_are_exclusive() {
    let mut app = search_fixture(420., 320.);
    app.shortcut(Action::Find);
    toolbar_click(&mut app, NARROW_MORE);
    assert!(!app.pdf().search_focused());
    assert!(label_bounds(&mut app, "Tools").is_some());
    app.shortcut(Action::Find);
    assert!(app.pdf().search_focused());
    assert!(label_bounds(&mut app, "Tools").is_none());
    toolbar_click(&mut app, iced::Point::new(233., 19.));
    assert!(app.pdf().name_popover_phase().is_some());
    assert!(!app.pdf().search_focused());
    app.shortcut(Action::Find);
    assert!(app.pdf().name_popover_phase().is_none());
    assert!(app.pdf().search_focused());

    toolbar_click(&mut app, iced::Point::new(233., 19.));
    let target = app.pdf().path().with_file_name("Renamed fixture.pdf");
    let _rename = app.prev.pdf_mut(app.doc()).unwrap().begin_rename(target);
    assert!(app.pdf().rename_in_progress());
    toolbar_click(&mut app, COMPACT_SEARCH);
    app.shortcut(Action::Find);
    assert!(!app.pdf().search_focused());
    assert!(app.pdf().rename_in_progress());
}

#[test]
fn clear_keeps_the_dropdown_and_focus() {
    let mut app = search_fixture(420., 320.);
    app.shortcut(Action::Find);
    type_text_in_app(&mut app, "glucose");
    finish(&mut app);
    let status = label_bounds(&mut app, "1 of 12").unwrap();
    let cleared = (385..405)
        .find(|&x| {
            click_at(&mut app, x as f32, status.center_y())
                .iter()
                .any(|m| matches!(m, pdf_window::Message::ClearSearch))
        })
        .expect("clear control at the end of the search field");
    toolbar_click(
        &mut app,
        iced::Point::new(cleared as f32, status.center_y()),
    );
    assert_eq!(query(&app), "");
    assert!(app.pdf().search_focused());
    type_text_in_app(&mut app, "g");
    assert_eq!(query(&app), "g");
}

#[test]
fn resizing_keeps_every_typed_character() {
    let mut app = search_fixture(420., 320.);
    app.shortcut(Action::Find);
    type_text_in_app(&mut app, "glu");
    app.frame(TITLE_BAR, Size::new(600., 320.), false);
    assert!(app.pdf().search_focused());
    type_text_in_app(&mut app, "cose");
    app.frame(TITLE_BAR, Size::new(420., 320.), false);
    finish(&mut app);
    assert_eq!(query(&app), "glucose");
    assert!(label_bounds(&mut app, "1 of 12").is_some());
    assert!(app.pdf().search_focused());
    app.shortcut(Action::Escape);
    for width in [600., 420.] {
        app.frame(TITLE_BAR, Size::new(width, 320.), false);
        assert_eq!(query(&app), "glucose");
        assert!(!app.pdf().search_focused());
    }
}

fn strip_points(app: &mut App) -> [iced::Point; 7] {
    let label = label_bounds(app, "Tools").unwrap();
    let width = (236. - 4. - 12.) / 7.;
    std::array::from_fn(|i| {
        iced::Point::new(
            label.x + 2. + width / 2. + i as f32 * (width + 2.),
            label.y + label.height + 2. + 2. + 13.,
        )
    })
}

#[test]
fn more_at_the_smallest_window_shows_every_hidden_tool() {
    use pdf_window::Message as P;
    use prev::pdf::viewer::{PdfMessage, Zoom};
    let mut app = search_fixture(420., 320.);
    toolbar_click(&mut app, NARROW_MORE);
    let (scroll, _, _) = menu_scroll(&mut app);
    let picture = reading_image(&mut app, false);
    let (x, y) = (
        (scroll.center_x() * 2.) as u32,
        ((scroll.y + scroll.height) * 2.) as u32,
    );
    assert!(
        (x - 10..=x + 10).any(|x| (y - 23..y - 5).any(|y| {
            let [r, g, b, _] = picture.get_pixel(x, y).0;
            r < 180 && g < 160 && b < 145
        })),
        "bottom chevron visible in the center of the fade"
    );
    let points = strip_points(&mut app);
    for point in points {
        assert!(scroll.contains(point + iced::Vector::new(15., 13.)));
        assert!(scroll.contains(point - iced::Vector::new(15., 13.)));
    }
    let commands = points.map(|point| click_at(&mut app, point.x, point.y));
    assert!(
        commands[0]
            .iter()
            .any(|m| matches!(m, P::OpenReadingAssistant))
    );
    assert!(
        commands[1]
            .iter()
            .any(|m| matches!(m, P::Viewer(PdfMessage::Zoom(Zoom::FitWidth))))
    );
    assert!(commands[4].iter().any(|m| matches!(m, P::ToggleMarkupBar)));
    assert!(commands[6].iter().any(|m| matches!(m, P::ShowShareMenu)));
    toolbar_click(&mut app, points[1]);
    assert_eq!(
        app.pdf().viewer().unwrap().fit,
        prev::pdf::layout::Fit::Width
    );
    // Toggling Fit Width inside the More strip keeps More open, so Markup can
    // be toggled right away without reopening More.
    assert!(label_bounds(&mut app, &prev::fl!("reading-tools")).is_some());
    toolbar_click(&mut app, points[4]);
    assert!(app.pdf().markup_bar_shown());
}

#[test]
fn narrow_more_keeps_daily_commands_only_once() {
    let mut app = fixture(889.);
    set_toolbar_layout(&mut app, TOOLS_LEFT, TOOLS_RIGHT);
    app.frame(TITLE_BAR, Size::new(420., 700.), false);
    toolbar_click(&mut app, NARROW_MORE);
    let rows = laid_out_labels(&mut app);
    for title in [
        "Undo",
        "Redo",
        "Rotate Left",
        "Bookmark this page",
        "One page",
        "Two pages",
    ] {
        assert_eq!(
            rows.iter().filter(|(label, _)| label == title).count(),
            1,
            "{title}: {rows:?}"
        );
    }
}

fn menu_color(app: &mut App, dark: bool, at: iced::Point) -> [u8; 3] {
    let image = reading_image(app, dark);
    let [r, g, b, _] = image.get_pixel((at.x * 2.) as u32, (at.y * 2.) as u32).0;
    [r, g, b]
}

#[test]
fn more_hover_press_and_open_anchor_have_distinct_pixels() {
    let mut app = fixture(889.);
    let anchor = iced::Point::new(865., 27.);
    toolbar_click(&mut app, anchor);
    let rotate = label_bounds(&mut app, &prev::fl!("pdf-rotate-left")).unwrap();
    let sample = iced::Point::new(rotate.x - 26., rotate.center_y());
    for (dark, resting, hover, pressed, active_tile) in [
        (
            false,
            [255, 255, 255],
            [238, 234, 228],
            [228, 222, 214],
            [232, 227, 220],
        ),
        (true, [46, 43, 40], [53, 49, 45], [64, 59, 55], [60, 56, 52]),
    ] {
        move_pointer(&mut app, iced::Point::new(460., 360.));
        assert_eq!(menu_color(&mut app, dark, sample), resting);
        let tile_spot = iced::Point::new(851., 18.);
        let open_anchor = menu_color(&mut app, dark, tile_spot);
        assert_eq!(open_anchor, active_tile);
        move_pointer(&mut app, rotate.center());
        assert_eq!(menu_color(&mut app, dark, sample), hover);
        app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        assert_eq!(menu_color(&mut app, dark, sample), pressed);
        move_pointer(&mut app, anchor);
        assert_ne!(menu_color(&mut app, dark, tile_spot), open_anchor);
        move_pointer(&mut app, iced::Point::new(460., 360.));
        // Release outside without sending Rotate left or changing the document.
        app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    }
    let two = label_bounds(&mut app, &prev::fl!("pdf-view-two-pages")).unwrap();
    let sample = iced::Point::new(two.x - 24., two.center_y());
    move_pointer(&mut app, two.center());
    assert_eq!(menu_color(&mut app, false, sample), [238, 234, 228]);
    app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    assert_eq!(menu_color(&mut app, false, sample), [228, 222, 214]);
}

#[test]
fn more_rows_do_not_leave_a_gap_in_the_hover_highlight() {
    let mut app = fixture(889.);
    for _ in 0..2 {
        app.deliver(vec![Message::Pdf(
            app.doc(),
            pdf_window::Message::PageAction(pdf_window::PageAction::RotateRight),
        )]);
        finish(&mut app);
    }
    app.shortcut(Action::Undo);
    finish(&mut app);
    assert_eq!(app.pdf().can_undo(), (true, true));
    toolbar_click(&mut app, iced::Point::new(868., 27.));
    let rows = ["Undo", "Redo", "Rotate Left", "Bookmark this page"]
        .map(|name| label_bounds(&mut app, name).unwrap());
    let x = rows[0].x - 26.;
    // Probe each row center plus the exact seam pixels between consecutive rows
    // (10 targeted probes instead of 78 redundant full-window CPU screenshots).
    let mut probe_ys: Vec<f32> = rows.iter().map(|r| r.center_y()).collect();
    for pair in rows.windows(2) {
        let seam = ((pair[0].y + pair[0].height) + pair[1].y) * 0.5;
        probe_ys.push(seam - 1.0);
        probe_ys.push(seam);
        probe_ys.push(seam + 1.0);
    }
    for y in probe_ys {
        move_pointer(&mut app, iced::Point::new(x + 20., y));
        let frame = reading_image(&mut app, false);
        let highlighted = rows
            .iter()
            .filter(|row| {
                frame
                    .get_pixel((x * 2.) as u32, (row.center_y() * 2.) as u32)
                    .0[..3]
                    == [238, 234, 228]
            })
            .count();
        assert_eq!(highlighted, 1, "menu hover crossing y={y:.1}");
    }
}

#[test]
fn scrolling_more_menu_keeps_right_end_of_rows_hoverable() {
    let mut app = search_fixture(420., 320.);
    toolbar_click(&mut app, NARROW_MORE);
    let rotate = label_bounds(&mut app, &prev::fl!("pdf-rotate-left")).unwrap();
    // The popover sits flush right inside the 420-pt window with an 8-pt inset
    // and 9-pt inner horizontal padding, so the shortcut label sits near x=388.
    let right_end = iced::Point::new(388., rotate.center_y());
    move_pointer(&mut app, right_end);
    let frame = reading_image(&mut app, false);
    let probe_x = ((rotate.x - 24.) * 2.) as u32;
    let probe_y = (rotate.center_y() * 2.) as u32;
    assert_eq!(
        frame.get_pixel(probe_x, probe_y).0[..3],
        [238, 234, 228],
        "hovering the right shortcut end of Rotate Left in the scrolling 420×320 menu should show hover fill"
    );
}

#[test]
fn default_fit_width_scales_on_resize_and_manual_zoom_stays_intact() {
    use prev::pdf::layout::Fit;
    use prev::pdf::viewer::Zoom;
    let mut app = fixture(900.);
    // Cove opens PDFs in Fit Width (matching macOS Preview's Automatically
    // Resize), so shrinking and widening the window scales the page to fit.
    assert_eq!(app.pdf().viewer().unwrap().fit, Fit::Width);
    let wide_page = app.pdf().viewer().unwrap().layout.pages[0].unwrap().width;
    app.frame(TITLE_BAR, Size::new(500., 700.), false);
    finish(&mut app);
    let narrow_page = app.pdf().viewer().unwrap().layout.pages[0].unwrap().width;
    assert_eq!(app.pdf().viewer().unwrap().fit, Fit::Width);
    assert!(narrow_page < wide_page && narrow_page <= 500.);

    // Once zoomed manually, narrowing or widening preserves the custom zoom.
    app.frame(TITLE_BAR, Size::new(950., 700.), false);
    finish(&mut app);
    app.tell_pdf(PdfMessage::Zoom(Zoom::To(0.8)));
    finish(&mut app);
    for width in [1100., 920., 500.] {
        app.frame(TITLE_BAR, Size::new(width, 700.), false);
        finish(&mut app);
        assert!(
            matches!(app.pdf().viewer().unwrap().fit, Fit::Zoom(z) if (z - 0.8).abs() < 0.01),
            "manual 80% zoom should stay intact at width {width}"
        );
    }
}

#[test]
fn more_menu_stays_open_for_mode_rotate_and_undo_and_closes_on_outside_click() {
    use prev::pdf::layout::ViewMode;
    let mut app = fixture(889.);
    toolbar_click(&mut app, iced::Point::new(868., 27.));
    assert!(label_bounds(&mut app, &prev::fl!("pdf-view-two-pages")).is_some());

    // Switching One page <-> Two pages keeps the More menu open.
    toolbar_click_label(&mut app, &prev::fl!("pdf-view-two-pages"));
    assert_eq!(app.pdf().viewer().unwrap().mode, ViewMode::TwoPages);
    assert!(
        label_bounds(&mut app, &prev::fl!("reading-one-page")).is_some(),
        "More menu should stay open after clicking Two pages"
    );

    // Rotate left, Undo, and Redo also keep the More menu open.
    toolbar_click_label(&mut app, &prev::fl!("pdf-rotate-left"));
    finish(&mut app);
    assert!(
        label_bounds(&mut app, &prev::fl!("pdf-undo")).is_some(),
        "More menu should stay open after clicking Rotate left"
    );
    toolbar_click_label(&mut app, &prev::fl!("pdf-undo"));
    finish(&mut app);
    assert!(
        label_bounds(&mut app, &prev::fl!("pdf-redo")).is_some(),
        "More menu should stay open after clicking Undo"
    );
    toolbar_click_label(&mut app, &prev::fl!("pdf-redo"));
    finish(&mut app);
    assert!(
        label_bounds(&mut app, &prev::fl!("pdf-view-two-pages")).is_some(),
        "More menu should stay open after clicking Redo"
    );

    // Clicking outside the menu dismisses it.
    toolbar_click(&mut app, iced::Point::new(120., 240.));
    assert!(
        label_bounds(&mut app, &prev::fl!("pdf-view-two-pages")).is_none(),
        "Clicking outside should close the More menu"
    );
}

#[test]
fn sidebar_inspector_and_more_show_coral_active_tile_when_open() {
    let mut app = fixture(1200.);
    app.pointer = mouse::Cursor::Unavailable;
    let coral_in = |app: &mut App, (left, right): (u32, u32)| {
        let image = reading_image(app, false);
        (2 * left..=2 * right)
            .any(|px| (34..58).any(|py| image.get_pixel(px, py).0 == [232, 227, 220, 255]))
    };
    let button_span =
        |app: &mut App, range: std::ops::Range<u32>, check: fn(&pdf_window::Message) -> bool| {
            let hits: Vec<u32> = range
                .step_by(4)
                .filter(|&x| click_at(app, x as f32, 27.).iter().any(check))
                .collect();
            app.pointer = mouse::Cursor::Unavailable;
            assert!(!hits.is_empty(), "button not found in range");
            (hits[0], *hits.last().unwrap())
        };
    let sidebar_span = button_span(&mut app, 70..160, |m| {
        matches!(m, pdf_window::Message::ShowSidebar(Some(_)))
    });
    let initial_more_span = button_span(&mut app, 1100..1200, |m| {
        matches!(m, pdf_window::Message::Overflow(Some(_)))
    });
    assert!(!coral_in(&mut app, sidebar_span));
    assert!(!coral_in(&mut app, initial_more_span));

    app.deliver(vec![Message::Pdf(
        app.doc(),
        pdf_window::Message::ShowSidebar(Some(pdf_window::Sidebar::Thumbnails)),
    )]);
    app.settle(vec![]);
    assert!(
        coral_in(&mut app, sidebar_span),
        "Sidebar in {sidebar_span:?} should show coral tile when open"
    );

    app.deliver(vec![Message::Pdf(
        app.doc(),
        pdf_window::Message::ToggleInspector,
    )]);
    app.settle(vec![]);
    let info_span = button_span(&mut app, 120..1200, |m| {
        matches!(m, pdf_window::Message::ToggleInspector)
    });
    assert!(
        coral_in(&mut app, info_span),
        "Inspector in {info_span:?} should show coral tile when open"
    );

    let more_span = button_span(&mut app, 600..1200, |m| {
        matches!(m, pdf_window::Message::Overflow(Some(_)))
    });
    app.deliver(vec![Message::Pdf(
        app.doc(),
        pdf_window::Message::Overflow(Some(pdf_window::Bar::Main)),
    )]);
    app.settle(vec![]);
    assert!(
        coral_in(&mut app, more_span),
        "More in {more_span:?} should show coral tile when open"
    );
}

#[test]
#[ignore = "writes the narrow bar, Search, More and Tips Retina preview PNGs"]
fn narrow_bar_pictures() {
    let out = PathBuf::from(std::env::var_os("PREV_READING_PICTURES").unwrap());
    load_toolbar_picture_fonts();
    let save = |app: &mut App, dark: bool, name: &str| {
        reading_image(app, dark)
            .save(out.join(format!("{name}.png")))
            .unwrap();
    };
    let mut narrow = search_fixture(420., 320.);
    save(&mut narrow, false, "bar-420-light");
    save(&mut narrow, true, "bar-420-dark");
    narrow.shortcut(Action::Find);
    save(&mut narrow, false, "search-dropdown-420-empty-light");
    type_text_in_app(&mut narrow, "glucose");
    finish(&mut narrow);
    narrow.shortcut(Action::FindNext);
    narrow.shortcut(Action::FindNext);
    finish(&mut narrow);
    save(&mut narrow, false, "search-dropdown-420-query-light");
    save(&mut narrow, true, "search-dropdown-420-query-dark");
    narrow.shortcut(Action::Escape);
    save(&mut narrow, false, "bar-420-search-active-light");
    let mut narrow = search_fixture(420., 320.);
    toolbar_click(&mut narrow, NARROW_MORE);
    move_pointer(&mut narrow, iced::Point::new(90., 85.));
    save(&mut narrow, false, "more-420-light");
    save(&mut narrow, true, "more-420-dark");
    narrow.shortcut(Action::Escape);
    narrow.deliver(vec![Message::Pdf(
        narrow.doc(),
        pdf_window::Message::Tips(true),
    )]);
    narrow.settle(vec![]);
    std::thread::sleep(Duration::from_millis(300));
    save(&mut narrow, false, "tips-420-light");

    let mut wide = search_fixture(889., 700.);
    toolbar_click(&mut wide, iced::Point::new(868., 27.));
    let rotate = label_bounds(&mut wide, &prev::fl!("pdf-rotate-left")).unwrap();
    move_pointer(&mut wide, rotate.center());
    save(&mut wide, false, "more-889-hover-light");
    save(&mut wide, true, "more-889-hover-dark");
    wide.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    save(&mut wide, false, "more-889-pressed-light");
    // Cancel the held row by moving outside the menu before releasing.
    move_pointer(&mut wide, iced::Point::new(460., 360.));
    wide.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    toolbar_click_label(&mut wide, "Cove Tips");
    move_pointer(&mut wide, iced::Point::new(32., 80.));
    std::thread::sleep(Duration::from_millis(300));
    save(&mut wide, false, "tips-889-light");
    save(&mut wide, true, "tips-889-dark");
}

#[test]
fn package_a_customization_routes_drags_and_restores_the_title_area() {
    use pdf_window::{Customize, Message as P};
    let mut app = fixture(889.);
    set_toolbar_layout(&mut app, &[], &["bookmark"]);
    open_customizing(&mut app);
    let task = app
        .prev
        .update_inner(Message::Pdf(app.doc(), P::ReadingBarPressed));
    assert!(
        iced_runtime::task::into_stream(task).is_none(),
        "a stale title-bar press must not start a native drag"
    );
    let start = iced::Point::new(820., 27.);
    let end = iced::Point::new(820., 57.);
    begin_toolbar_drag(&mut app, start, end);
    let released = app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    assert!(
        released
            .iter()
            .all(|message| !matches!(message, Message::Pdf(_, P::ReadingBarPressed)))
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
    assert!(!app.pdf().is_customizing());
    let press = click_at(&mut app, 88., 27.);
    assert!(
        press
            .iter()
            .any(|message| matches!(message, P::ReadingBarPressed))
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
        app.deliver(vec![Message::Pdf(app.doc(), P::Customize(Customize::Open))]);
        assert!(app.pdf().is_customizing());
        app.deliver(vec![ending]);
        assert!(!app.pdf().is_customizing());
    }
}

#[test]
fn package_a_page_tools_opens_on_hover_and_stays_open_across_the_seam() {
    for width in [420., 889.] {
        let mut app = fixture(width);
        toolbar_click(&mut app, iced::Point::new(width - 21., 27.));
        let page_tools = label_bounds(&mut app, "Page Tools").unwrap();
        move_pointer(&mut app, page_tools.center());
        let first = label_bounds(&mut app, &prev::fl!("pages-insert-blank")).unwrap();
        let row = label_bounds(&mut app, "Page Tools").unwrap();
        assert_eq!(first.x < row.x, width >= 480.);
        assert!((first.center_y() - row.center_y()).abs() < 14.);
        // Enter the child in one-point steps across the overlapping surfaces.
        let mut x = row.center_x();
        let step = (first.center_x() - x).signum();
        while (first.center_x() - x).abs() > 1. {
            x += step;
            move_pointer(&mut app, iced::Point::new(x, row.center_y()));
        }
        assert!(label_bounds(&mut app, &prev::fl!("pages-insert-blank")).is_some());
        let export = label_bounds(&mut app, &prev::fl!("menu-export")).unwrap();
        move_pointer(&mut app, export.center());
        assert!(label_bounds(&mut app, &prev::fl!("pages-insert-blank")).is_none());
        assert!(label_bounds(&mut app, "Page Tools").is_some());
        // Clicking Page tools pins it open across other menu rows until clicked again.
        let row = label_bounds(&mut app, "Page Tools").unwrap();
        move_pointer(&mut app, row.center());
        let row = label_bounds(&mut app, "Page Tools").unwrap();
        toolbar_click(&mut app, row.center());
        assert!(
            label_bounds(&mut app, &prev::fl!("pages-insert-blank")).is_some(),
            "width {width} after pin"
        );
        let export = label_bounds(&mut app, &prev::fl!("menu-export")).unwrap();
        move_pointer(&mut app, export.center());
        assert!(
            label_bounds(&mut app, &prev::fl!("pages-insert-blank")).is_some(),
            "width {width} stayed pinned"
        );
        let row = label_bounds(&mut app, "Page Tools").unwrap();
        toolbar_click(&mut app, row.center());
        assert!(
            label_bounds(&mut app, &prev::fl!("pages-insert-blank")).is_none(),
            "width {width} after unpin"
        );
    }
}

fn bookmark_fixture() -> App {
    let mut app = App::open_with(
        "Coastal survey.pdf",
        |path| std::fs::write(path, pdf_fixtures::navigation_fixture()).unwrap(),
        |app, opening| {
            app.held = Some(Held::new());
            app.absorb(opening);
        },
    );
    app.frame(TITLE_BAR, Size::new(889., 700.), false);
    app.deliver(vec![Message::ScaleFactor(app.id, 2.)]);
    finish(&mut app);
    app
}

#[test]
fn package_a_bookmark_toggle_and_inline_rename_through_the_app() {
    use pdf_window::{Bar, Message as P, Sidebar};
    let mut app = bookmark_fixture();
    let path = app.pdf().path().to_path_buf();
    let read = || {
        prev_store::bookmarks::BookmarkStore::load_from(
            &prev_store::bookmarks::default_path().unwrap(),
        )
        .get(&path)
        .to_vec()
    };
    let send = |app: &mut App, event| {
        app.deliver(vec![Message::Pdf(app.doc(), event)]);
        app.settle(vec![]);
    };
    send(&mut app, P::Overflow(Some(Bar::Main)));
    toolbar_click_label(&mut app, "Bookmark this page");
    assert_eq!(read()[0].title, "Chapter One");
    assert!(label_bounds(&mut app, "Remove Bookmark").is_some());
    toolbar_click_label(&mut app, "Remove Bookmark");
    assert!(read().is_empty());
    assert!(label_bounds(&mut app, "Bookmark this page").is_some());
    send(&mut app, P::Overflow(None));
    send(&mut app, P::ToggleBookmark(1));
    send(&mut app, P::ShowSidebar(Some(Sidebar::Bookmarks)));
    assert!(label_bounds(&mut app, "Chapter Two").is_some());
    assert!(label_bounds(&mut app, &prev::fl!("pdf-bookmark-page-badge", page = "ii")).is_some());
    send(&mut app, P::RenameBookmark(1));
    assert!(app.pdf().is_typing());
    app.shortcut(Action::ToggleBookmark);
    assert_eq!(read().len(), 1);
    app.settle(vec![Event::Keyboard(keyboard::Event::KeyPressed {
        key: Key::Character("A".into()),
        modified_key: Key::Character("A".into()),
        physical_key: keyboard::key::Physical::Code(keyboard::key::Code::KeyA),
        modifiers: Modifiers::empty(),
        location: keyboard::Location::Standard,
        text: Some("A".into()),
        repeat: false,
    })]);
    app.settle(vec![named_key(keyboard::key::Named::Enter)]);
    assert!(!app.pdf().is_typing());
    assert_eq!(
        read()[0].title,
        "A",
        "opening the editor selects the old title"
    );
    send(&mut app, P::RenameBookmark(1));
    send(&mut app, P::BookmarkTitleChanged("discarded".into()));
    app.deliver(vec![Message::EscapeCaptured(app.id)]);
    assert!(!app.pdf().is_typing());
    assert_eq!(read()[0].title, "A");
    send(&mut app, P::RenameBookmark(1));
    send(&mut app, P::BookmarkTitleChanged("  ".into()));
    send(&mut app, P::SaveBookmarkTitle);
    assert_eq!(read()[0].title, "");
    assert!(label_bounds(&mut app, &prev::fl!("pdf-bookmark-page", page = "ii")).is_some());
    assert!(label_bounds(&mut app, &prev::fl!("pdf-bookmark-page-badge", page = "ii")).is_none());
    send(&mut app, P::RenameBookmark(1));
    send(&mut app, P::ShowSidebar(Some(Sidebar::Contents)));
    assert!(!app.pdf().is_typing());
}

#[test]
fn package_a_unfocused_canvas_resolves_its_pdf_link_cursor() {
    let mut app = bookmark_fixture();
    app.tell_pdf(PdfMessage::GoTo {
        page: 0,
        point: None,
    });
    finish(&mut app);
    app.deliver(vec![Message::WindowUnfocused(app.id)]);
    let canvas = app.scroller().0;
    let (x, y) = {
        let viewer = app.pdf().viewer().unwrap();
        let page = viewer.layout.pages[0].unwrap();
        let scale = page.width / viewer.info.page_sizes[0].width;
        (
            canvas.x + page.x + 120. * scale - viewer.view.x,
            canvas.y + page.y + 85. * scale - viewer.view.y,
        )
    };
    move_pointer(&mut app, iced::Point::new(x, y));
    assert_eq!(reading_cursor(&mut app), mouse::Interaction::Alias);
}

#[test]
#[ignore = "writes Retina Package A previews into COVE_PACKAGE_A_PREVIEWS"]
fn package_a_retina_previews() {
    use pdf_window::{Bar, Message as P, Sidebar};
    load_toolbar_picture_fonts();
    let out = PathBuf::from(std::env::var_os("COVE_PACKAGE_A_PREVIEWS").unwrap());
    std::fs::create_dir_all(&out).unwrap();
    let save = |app: &mut App, name: &str, modes: &[bool]| {
        for &dark in modes {
            let appearance = if dark { "dark" } else { "light" };
            reading_image(app, dark)
                .save(out.join(format!("{name}-{appearance}.png")))
                .unwrap();
        }
    };
    let send = |app: &mut App, event| {
        app.deliver(vec![Message::Pdf(app.doc(), event)]);
        app.settle(vec![]);
    };
    let settle_sidebar = |app: &mut App| {
        let start = Instant::now();
        for frame in 0..60 {
            app.settle(vec![Event::Window(window::Event::RedrawRequested(
                start + Duration::from_millis(16 * frame),
            ))]);
        }
        finish(app);
    };
    let mut app = bookmark_fixture();
    send(&mut app, P::ShowSidebar(None));
    settle_sidebar(&mut app);
    let name = label_bounds(&mut app, "Coastal survey.pdf").unwrap();
    move_pointer(&mut app, name.center());
    save(&mut app, "title-hover", &[false, true]);

    send(&mut app, P::Overflow(Some(Bar::Main)));
    let page_tools = label_bounds(&mut app, "Page Tools").unwrap();
    move_pointer(&mut app, page_tools.center());
    assert!(label_bounds(&mut app, &prev::fl!("pages-insert-blank")).is_some());
    save(&mut app, "page-tools-hover", &[false, true]);
    move_pointer(&mut app, iced::Point::new(500., 520.));
    send(&mut app, P::Menu(None));
    send(&mut app, P::ToggleBookmark(0));
    finish(&mut app);
    assert!(label_bounds(&mut app, "Remove Bookmark").is_some());
    save(&mut app, "more-bookmarked", &[false, true]);

    send(&mut app, P::Overflow(None));
    send(&mut app, P::ToggleBookmark(1));
    send(&mut app, P::ToggleBookmark(2));
    send(&mut app, P::ShowSidebar(Some(Sidebar::Bookmarks)));
    settle_sidebar(&mut app);
    send(&mut app, P::RenameBookmark(1));
    assert!(app.pdf().is_typing());
    save(&mut app, "bookmarks-sidebar", &[false, true]);

    let mut app = bookmark_fixture();
    app.frame(TITLE_BAR, Size::new(889., 800.), false);
    app.prev.theme =
        ui::scheme::theme("Reading".into(), Color::from_rgb8(184, 87, 59), false, true);
    send(&mut app, P::ShowSidebar(Some(Sidebar::Thumbnails)));
    settle_sidebar(&mut app);
    move_pointer(&mut app, iced::Point::new(81., 525.));
    for event in [
        P::ThumbnailsViewportMoved(iced::Point::new(80., 85.)),
        P::ThumbnailsMoved(iced::Point::new(80., 85.)),
        P::ThumbnailPressed(0),
        P::ThumbnailsViewportMoved(iced::Point::new(81., 430.)),
        P::ThumbnailsMoved(iced::Point::new(81., 430.)),
    ] {
        send(&mut app, event);
    }
    assert_eq!(reading_cursor(&mut app), mouse::Interaction::Grabbing);
    save(&mut app, "reorder-dragging", &[false]);
    app.prev
        .pdf_mut(app.doc())
        .unwrap()
        .thumbnail_drag_moved_in_window(889.);
    send(&mut app, P::ThumbnailsReleased);

    send(&mut app, P::ShowSidebar(None));
    settle_sidebar(&mut app);
    send(&mut app, P::Tips(true));
    assert!(label_bounds(&mut app, &prev::fl!("tips-zoom")).is_some());
    save(&mut app, "tips-zoom", &[false]);
}

#[test]
fn package_a_filename_tile_has_hover_press_and_active_colors_without_moving_text() {
    for (dark, hover, pressed, active) in [
        (false, [236, 234, 230], [224, 220, 215], [232, 227, 220]),
        (true, [54, 51, 48], [69, 65, 62], [60, 56, 52]),
    ] {
        let mut app = fixture(889.);
        let label = label_bounds(&mut app, "Coastal survey.pdf").unwrap();
        let sample = iced::Point::new(label.x + label.width + 3., label.center_y());
        let rest = menu_color(&mut app, dark, sample);
        move_pointer(&mut app, label.center());
        assert_eq!(reading_cursor(&mut app), mouse::Interaction::Pointer);
        let is_color = |pixel: [u8; 3], expected: [u8; 3]| {
            pixel.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 1)
        };
        let hovered = menu_color(&mut app, dark, sample);
        assert_ne!(hovered, rest);
        assert!(is_color(hovered, hover), "{hovered:?}");
        app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        let down = menu_color(&mut app, dark, sample);
        assert!(is_color(down, pressed), "{down:?}");
        app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        assert!(app.pdf().name_popover_open());
        assert_eq!(menu_color(&mut app, dark, sample), active);
        assert_eq!(label_bounds(&mut app, "Coastal survey.pdf"), Some(label));
    }
}

mod package_b;

#[path = "tab_previews.rs"]
mod tab_previews;
#[path = "tab_reference.rs"]
mod tab_reference;

mod cove_05_pkg_a;

mod cove_05_pkg_b;

mod cove_07_markup;

mod ui_invariants;
