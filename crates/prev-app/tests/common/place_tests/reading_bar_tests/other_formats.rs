use super::*;
use image_window::Message as I;
use markdown::Message as M;
use prev_test_kit::formats::press_at;
use prev_test_kit::formats::*;

fn open_svg_app(filename: &str, bytes: &[u8]) -> (App, PathBuf) {
    let mut app = App::open_with("temporary.png", ImageFixture::lake, held);
    let path = app._dir.path().join(filename);
    std::fs::write(&path, bytes).unwrap();
    let (images, opening) = ImageWindow::open(vec![(path.clone(), Source::Svg)]);
    let id = app.doc();
    let Content::Document(document) = &mut app.prev.tab_mut(id).unwrap().content else {
        panic!("image document");
    };
    document.images = Some(Box::new(images));
    app.absorb(opening.map(move |message| Message::Image(id, message)));
    app.frame(TITLE_BAR, Size::new(1040., 440.), false);
    finish(&mut app);
    (app, path)
}

macro_rules! await_share_prepared {
    ($task:expr) => {{
        use iced::futures::{StreamExt, executor::block_on};
        let mut stream = iced_runtime::task::into_stream($task).unwrap();
        loop {
            let action = block_on(stream.next()).expect("rendered Share payload");
            if let iced_runtime::Action::Output(I::SharePrepared(origin, result)) = action {
                break (origin, result.unwrap());
            }
        }
    }};
}

#[test]
fn photo_menu_accepts_only_rotate_and_flip_before_the_pixels_arrive() {
    let mut app = App::open_with("loading.png", ImageFixture::lake, |app, opening| {
        let menu = app.prev.menu_state();
        for command in [
            "rotate-left",
            "rotate-right",
            "flip-horizontal",
            "flip-vertical",
        ] {
            assert!(menu.enabled_for(command), "{command}");
        }
        for command in ["adjust-color", "resize-image", "crop", "markup"] {
            assert!(!menu.enabled_for(command), "{command}");
        }
        held(app, opening);
    });
    finish(&mut app);
    let menu = app.prev.menu_state();
    assert!(menu.enabled_for("adjust-color"));
    assert!(menu.enabled_for("flip-vertical"));
}

#[test]
#[ignore = "writes 10 real application Retina previews to PREV_OTHER_FORMATS_PREVIEWS"]
fn other_formats_retina_previews() {
    let out = PathBuf::from(std::env::var_os("PREV_OTHER_FORMATS_PREVIEWS").unwrap());
    std::fs::create_dir_all(&out).unwrap();
    for font in ui::reading::fonts() {
        iced::advanced::graphics::text::font_system()
            .write()
            .unwrap()
            .load_font(font);
    }
    let mut notes = App::open_with(
        "unit-3-essay-grading-notes.md",
        |path| std::fs::write(path, NOTES).unwrap(),
        held,
    );
    notes.frame(TITLE_BAR, Size::new(1040., 780.), false);
    finish(&mut notes);
    send_md(&mut notes, M::Outline);
    send_md(&mut notes, M::FocusSearch);
    send_md(&mut notes, M::SearchChanged("evidence".into()));
    send_md(&mut notes, M::NextMatch);
    send_md(&mut notes, M::NextMatch);
    finish(&mut notes);
    send_md(&mut notes, M::HoverCode(Some(0)));
    retina(&mut notes, false, &out, "markdown-light.png");
    send_md(&mut notes, M::HoverCode(None));
    send_md(&mut notes, M::More(true));
    retina(&mut notes, true, &out, "markdown-dark.png");

    let mut narrow = App::open_with(
        "Week 11 discussion feedback revised final.md",
        |path| std::fs::write(path, NARROW).unwrap(),
        held,
    );
    narrow.frame(TITLE_BAR, Size::new(600., 450.), false);
    finish(&mut narrow);
    companion_tab(&mut narrow);
    send_md(&mut narrow, M::TextSizeBegin);
    finish(&mut narrow);
    retina(&mut narrow, false, &out, "markdown-narrow-600-light.png");
    send_md(&mut narrow, M::TextSizeCancel);
    narrow.frame(TITLE_BAR, Size::new(420., 450.), false);
    send_md(&mut narrow, M::More(true));
    retina(&mut narrow, false, &out, "markdown-narrow-420-light.png");

    let mut photos = photo_fixture(true);
    send_image(
        &mut photos,
        I::Edit(image_window::Edit::Color(prev_image::edit::ColorAdjust {
            exposure: 0.1,
            ..Default::default()
        })),
    );
    retina(&mut photos, false, &out, "photo-filmstrip-light.png");
    send_image(&mut photos, I::ToggleOverflow);
    retina(&mut photos, true, &out, "photo-dark-menu.png");
    send_image(&mut photos, I::CloseOverflow);
    companion_tab(&mut photos);
    photos.frame(TITLE_BAR, Size::new(420., 470.), false);
    retina(
        &mut photos,
        false,
        &out,
        "photo-narrow-420-edited-light.png",
    );
    photos.frame(TITLE_BAR, Size::new(600., 570.), false);
    send_image(&mut photos, I::StartCrop);
    let (bounds, _, _) = photos.scroller();
    drag(
        &mut photos,
        iced::Point::new(bounds.x + 112., bounds.y + 122.),
        iced::Point::new(bounds.x + 430., bounds.y + 340.),
    );
    retina(&mut photos, false, &out, "photo-crop-step2-light.png");

    for (white, filename, target) in [
        (false, "cove-mark.svg", "svg-check-light.png"),
        (true, "logo-white.svg", "svg-dark-backdrop-dark.png"),
    ] {
        let (mut app, _) = open_svg_app(filename, ImageFixture::svg(white).as_bytes());
        if white {
            // Dark is the third swatch of the four-segment bar control.
            press_at(&mut app, 894., 27.);
            finish(&mut app);
        }
        retina(&mut app, white, &out, target);
    }
}

#[test]
fn markdown_stepper_edits_with_the_keyboard_and_moves_into_more() {
    use iced::keyboard::key::Named;
    let mut app = App::open_with(
        "Week 11 notes final.md",
        |path| std::fs::write(path, NARROW).unwrap(),
        held,
    );
    // The stepper sits on the bar, before the name, once its
    // spaces keep their room; 1200 pt is wide enough for this name.
    app.frame(TITLE_BAR, Size::new(1200., 520.), false);
    finish(&mut app);

    // A pointer press on the inline value selects both digits. Typing
    // should replace "16", not append to it.
    let digits = label_bounds(&mut app, "16").expect("inline size digits at 1200 pt");
    press_at(&mut app, digits.center_x(), digits.center_y());
    finish(&mut app);
    type_character(&mut app, "2");
    type_character(&mut app, "2");
    app.settle(vec![named_key(Named::Enter)]);
    finish(&mut app);
    assert_eq!(app.prev.settings.markdown_text_size, 22);

    send_md(&mut app, M::ZoomIn);
    assert_eq!(app.prev.settings.markdown_text_size, 24);
    send_md(&mut app, M::ZoomOut);
    assert_eq!(app.prev.settings.markdown_text_size, 20);
    send_md(&mut app, M::TextSizeBegin);
    send_md(&mut app, M::TextSizeInput("99".into()));
    send_md(&mut app, M::TextSizeCommit);
    assert_eq!(app.prev.settings.markdown_text_size, 40);
    send_md(&mut app, M::TextSizeBegin);
    send_md(&mut app, M::TextSizeInput("ab".into()));
    send_md(&mut app, M::TextSizeCommit);
    assert_eq!(app.prev.settings.markdown_text_size, 40);
    send_md(&mut app, M::TextSizeBegin);
    send_md(&mut app, M::TextSizeInput("12".into()));
    send_md(&mut app, M::TextSizeCancel);
    assert_eq!(app.prev.settings.markdown_text_size, 40);

    app.frame(TITLE_BAR, Size::new(420., 520.), false);
    send_md(&mut app, M::More(true));
    toolbar_click_label(&mut app, "Page Layout");
    send_md(&mut app, M::TextSizeBegin);
    finish(&mut app);
    type_character(&mut app, "1");
    type_character(&mut app, "7");
    app.settle(vec![named_key(Named::Enter)]);
    finish(&mut app);
    assert_eq!(app.prev.settings.markdown_text_size, 17);
    send_md(&mut app, M::ZoomIn);
    assert_eq!(app.prev.settings.markdown_text_size, 18);
}

#[test]
fn markdown_scroll_keys_and_outline_work_in_the_real_window() {
    use iced::keyboard::key::Named;
    let document = (1..16)
        .map(|section| {
            format!(
                "## Section {section}\n\n{}\n\n",
                "Evidence, reasoning and examples are part of the rubric. ".repeat(20)
            )
        })
        .collect::<String>();
    let mut app = App::open_with(
        "Long notes.md",
        |path| std::fs::write(path, &document).unwrap(),
        held,
    );
    app.frame(TITLE_BAR, Size::new(1040., 610.), false);
    finish(&mut app);
    let key = |app: &mut App, key: Named| {
        app.send(Message::Key(app.id, Key::Named(key), Modifiers::empty()));
    };
    key(&mut app, Named::ArrowDown);
    assert!(app.offset().y > 25.);
    let after_line = app.offset().y;
    key(&mut app, Named::ArrowUp);
    assert!(app.offset().y < after_line);
    key(&mut app, Named::Space);
    let after_page = app.offset().y;
    assert!(after_page > 200.);
    key(&mut app, Named::PageDown);
    assert!(app.offset().y > after_page);
    key(&mut app, Named::PageUp);
    assert!((app.offset().y - after_page).abs() < 2.);
    key(&mut app, Named::End);
    assert!(app.offset().y > after_page * 2.);
    key(&mut app, Named::Home);
    assert_eq!(app.offset().y, 0.);
    finish(&mut app);
    send_md(&mut app, M::Outline);
    finish(&mut app);
    // The Outline renders the first three heading levels and buttons jump
    // to items. Choose Section 7, whose document block is #12.
    send_md(&mut app, M::JumpTo(12));
    finish(&mut app);
    let at_seven = app.offset().y;
    assert!(at_seven > 1000.);

    send_md(&mut app, M::TextSizeBegin);
    send_md(&mut app, M::TextSizeInput("22".into()));
    send_md(&mut app, M::TextSizeCommit);
    finish(&mut app);
    let large = app.offset().y;
    assert!(large > at_seven);
    send_md(&mut app, M::ToggleFullWidth);
    finish(&mut app);
    assert!(app.offset().y > 750.);

    let file = app._dir.path().join("Long notes.md");
    let replacement = app._dir.path().join("replacement.md");
    std::fs::write(
        &replacement,
        document.replacen("## Section 2", "New note.\n\n## Section 2", 1),
    )
    .unwrap();
    std::fs::rename(replacement, &file).unwrap();
    send_md(&mut app, M::FileChanged);
    finish(&mut app);
    assert!(app.offset().y > 750.);
}

#[test]
fn crop_applies_and_undo_saves_only_the_selected_photo() {
    let mut app = photo_fixture(false);
    let paths: Vec<_> = app
        .prev
        .images_mut(app.doc())
        .unwrap()
        .paths()
        .map(Path::to_path_buf)
        .collect();
    let a_before = std::fs::read(&paths[0]).unwrap();
    let c_before = std::fs::read(&paths[4]).unwrap();
    send_image(&mut app, I::StartCrop);
    send_image(&mut app, I::ApplyCrop);
    assert_eq!(
        app.prev.images_mut(app.doc()).unwrap().edited_size(),
        Some((1600, 1200))
    );
    let bounds = app.scroller().0;
    drag(
        &mut app,
        iced::Point::new(bounds.x + 210., bounds.y + 125.),
        iced::Point::new(bounds.x + 530., bounds.y + 365.),
    );
    send_image(&mut app, I::ApplyCrop);
    let expected = app
        .prev
        .images_mut(app.doc())
        .unwrap()
        .edited_size()
        .unwrap();
    assert!(expected.0 < 1600 && expected.1 < 1200, "{expected:?}");
    send_image(&mut app, I::Save);
    finish(&mut app);
    assert_eq!(::image::image_dimensions(&paths[1]).unwrap(), expected);
    send_image(&mut app, I::Edit(image_window::Edit::Undo));
    send_image(&mut app, I::Save);
    finish(&mut app);
    assert_eq!(::image::image_dimensions(&paths[1]).unwrap(), (1600, 1200));
    send_image(&mut app, I::Select(4));
    finish(&mut app);
    assert!(!app.prev.images_mut(app.doc()).unwrap().can_edit_current());
    send_image(&mut app, I::StartCrop);
    assert_eq!(std::fs::read(&paths[4]).unwrap(), c_before);
    assert_eq!(std::fs::read(&paths[0]).unwrap(), a_before);
}

#[test]
fn an_external_photo_replacement_survives_pixel_and_metadata_writes() {
    let mut app = App::open_with(
        "Photo.png",
        |path| {
            ImageFixture::rgb(path, 64, 48, [50, 90, 120]);
        },
        held,
    );
    finish(&mut app);
    let path = app._dir.path().join("Photo.png");
    let replacement = app._dir.path().join("replacement.png");
    ImageFixture::rgb(&replacement, 35, 25, [190, 30, 70]);
    let bytes = std::fs::read(&replacement).unwrap();
    std::fs::rename(&replacement, &path).unwrap();
    send_image(&mut app, I::Edit(image_window::Edit::RotateLeft));
    send_image(&mut app, I::Save);
    send_image(&mut app, I::RemoveLocation);
    finish(&mut app);
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    assert_eq!(::image::image_dimensions(&path).unwrap(), (35, 25));
    assert_eq!(
        app.prev.images_mut(app.doc()).unwrap().save_state(),
        prev::saving::SaveState::Failed
    );
}

#[test]
fn photo_inspector_removes_gps_writes_xmp_and_reverts() {
    let mut app = App::open_with(
        "Camera.jpg",
        |path| {
            ImageFixture::rgb(path, 64, 48, [50, 90, 120]);
            let jpeg = std::fs::read(path).unwrap();
            let little_endian_exif = [
                73u8, 73, 42, 0, 8, 0, 0, 0, 1, 0, 37, 136, 4, 0, 1, 0, 0, 0, 26, 0, 0, 0, 0, 0, 0,
                0, 2, 0, 2, 0, 5, 0, 3, 0, 0, 0, 56, 0, 0, 0, 4, 0, 5, 0, 3, 0, 0, 0, 80, 0, 0, 0,
                0, 0, 0, 0,
            ];
            let rationals = [52u32, 1, 30, 1, 0, 1, 13, 1, 24, 1, 0, 1];
            let length = (little_endian_exif.len() + rationals.len() * 4 + 8) as u16;
            let bytes: Vec<_> = jpeg[..2]
                .iter()
                .copied()
                .chain([0xff, 0xe1])
                .chain(length.to_be_bytes())
                .chain(*b"Exif\0\0")
                .chain(little_endian_exif)
                .chain(rationals.into_iter().flat_map(u32::to_le_bytes))
                .chain(jpeg[2..].iter().copied())
                .collect();
            assert!(prev_image::metadata::read(&bytes).location.is_some());
            std::fs::write(path, bytes).unwrap();
        },
        held,
    );
    finish(&mut app);
    let path = app._dir.path().join("Camera.jpg");
    let before = std::fs::read(&path).unwrap();
    send_image(&mut app, I::TogglePanel(image_window::Panel::Inspector));
    finish(&mut app);
    send_image(&mut app, I::KeywordsChanged("fieldwork, grading".into()));
    send_image(&mut app, I::DescriptionChanged("Camera test".into()));
    send_image(&mut app, I::SaveMetadata);
    finish(&mut app);
    send_image(&mut app, I::RemoveLocation);
    finish(&mut app);
    let bytes = std::fs::read(&path).unwrap();
    let details = prev_image::metadata::read(&bytes);
    assert_eq!(details.location, None);
    assert_eq!(details.keywords, ["fieldwork", "grading"]);
    assert_eq!(details.description.as_deref(), Some("Camera test"));
    assert!(::image::load_from_memory(&bytes).is_ok());

    let store = prev_store::versions::VersionStore::default_location().unwrap();
    let version = store
        .list(&path)
        .into_iter()
        .find(|version| store.contents(&path, version).unwrap() == before)
        .unwrap();
    send_image(&mut app, I::AskRevert(version.clone()));
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    send_image(&mut app, I::Revert(version));
    finish(&mut app);
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

fn mark_photo(app: &mut App, grade: &str) {
    use prev::pdf::viewer::editing::{AgentEdit, EditMessage};
    use prev_pdf::annotation::{Annotation, Kind, new_id};
    use prev_pdf::geometry::Rect;

    send_image(app, I::ToggleMarkup);
    finish(app);
    let mut annotation = Annotation::new(new_id(), Kind::FreeText, Rect::new(25., 34., 140., 73.));
    annotation.contents = grade.into();
    send_image(
        app,
        I::Markup(
            1,
            pdf_window::Message::Edit(EditMessage::Agent(Box::new(AgentEdit::Add {
                page: 0,
                annotation,
            }))),
        ),
    );
    finish(app);
}

#[test]
fn a_marked_photo_shares_the_same_pixels_as_export_and_never_its_neighbour() {
    let mut app = photo_fixture(false);
    let a = app
        .prev
        .images_mut(app.doc())
        .unwrap()
        .current_path()
        .to_path_buf();
    let original = std::fs::read(&a).unwrap();
    mark_photo(&mut app, "Grade B");
    let task = app
        .prev
        .images_mut(app.doc())
        .unwrap()
        .prepare_share()
        .expect("marked photo staged");
    let (origin, copy) = await_share_prepared!(task);
    let rendered = ::image::open(&copy.path).unwrap().to_rgba8();
    let unchanged = ::image::load_from_memory(&original).unwrap().to_rgba8();
    assert_eq!(rendered.dimensions(), unchanged.dimensions());
    assert_ne!(rendered, unchanged, "the Share copy includes markup");
    assert_eq!(std::fs::read(&a).unwrap(), original);
    assert!(
        app.prev
            .images_mut(app.doc())
            .unwrap()
            .still_showing_share(origin)
    );
    send_image(&mut app, I::Select(0));
    finish(&mut app);
    let b = app.prev.images_mut(app.doc()).unwrap();
    assert!(!b.still_showing_share(origin));
    assert!(
        b.prepare_share().is_none(),
        "unmarked neighbour shares directly"
    );
    assert_ne!(b.current_path(), a);
}

#[test]
fn opening_a_new_photo_after_rename_shows_the_new_photo() {
    let dir = crate::app::test_folder();
    let scan = dir.path().join("scan.png");
    let graded = dir.path().join("graded.png");
    let first = ::image::RgbaImage::from_pixel(140, 100, ::image::Rgba([20, 80, 200, 255]));
    first.save(&scan).unwrap();

    let mut app = App::open_with(
        "scan.png",
        |path| {
            std::fs::copy(&scan, path).unwrap();
        },
        held,
    );
    let scan_path = app
        .prev
        .images_mut(app.doc())
        .unwrap()
        .current_path()
        .to_path_buf();
    let graded_path = scan_path.with_file_name("graded.png");
    finish(&mut app);
    assert_eq!(
        app.prev
            .images_mut(app.doc())
            .unwrap()
            .shown_image()
            .unwrap()
            .width,
        140
    );

    send_image(&mut app, I::Named(true));
    send_image(&mut app, I::ImageNamed("graded.png".into()));
    send_image(&mut app, I::ImageRename);
    finish(&mut app);
    assert!(graded_path.exists());
    assert!(!scan_path.exists());
    assert_eq!(
        app.prev.images_mut(app.doc()).unwrap().current_path(),
        graded_path
    );

    let second = ::image::RgbaImage::from_pixel(35, 26, ::image::Rgba([220, 40, 40, 255]));
    second.save(&scan_path).unwrap();
    let task = app.prev.update(Message::External(External::OpenPaths(vec![
        scan_path.clone(),
    ])));
    app.absorb(task);
    finish(&mut app);

    let active = app.window().active_tab().id;
    let shown = app
        .prev
        .images_mut(active)
        .unwrap()
        .shown_image()
        .expect("new scan loaded");
    assert_eq!(
        prev_store::paths::canonical(app.prev.images_mut(active).unwrap().current_path()),
        prev_store::paths::canonical(&scan_path)
    );
    assert_eq!((shown.width, shown.height), (35, 26));
    let _ = graded;
}

#[test]
fn renaming_an_svg_refuses_an_external_replacement() {
    let (mut app, path) = open_svg_app(
        "diagram.svg",
        b"<svg xmlns='http://www.w3.org/2000/svg' width='100' height='33'><rect width='100' height='33' fill='#b8573b'/></svg>",
    );

    let reviewed = path.with_file_name("reviewed.svg");
    let replacement = b"<svg xmlns='http://www.w3.org/2000/svg' width='71' height='14'><rect width='71' height='14' fill='#2f5fbf'/></svg>";
    std::fs::write(&path, replacement).unwrap();

    send_image(&mut app, I::Named(true));
    send_image(&mut app, I::ImageNamed("reviewed.svg".into()));
    send_image(&mut app, I::ImageRename);
    finish(&mut app);

    assert!(!reviewed.exists(), "replacement must not be moved");
    assert_eq!(std::fs::read(&path).unwrap(), replacement);
    assert!(!app.prev.images_mut(app.doc()).unwrap().notices().is_empty());
}

#[test]
fn zooming_markdown_preserves_an_unreadable_settings_file() {
    let dir = crate::app::test_folder();
    let settings_path = dir.path().join("prev-dev.toml");
    let broken = b"open-in-tabs = false\n[broken\n[markup-tools]\neraser-mode = 'circle'\nnote-color = '#2F5FBF'\n";
    std::fs::write(&settings_path, broken).unwrap();
    let error = Settings::load_or_create(&settings_path, None)
        .unwrap_err()
        .to_string();

    let md = dir.path().join("notes.md");
    std::fs::write(&md, NOTES).unwrap();

    let mut prev = Prev::with_settings(
        Settings::default(),
        Some(settings_path.clone()),
        Some(error),
    );
    let probes = prev.open_paths(vec![md]);
    let _ = crate::app::tab_open::finish_probes(&mut prev, probes);
    let window = *prev.windows.keys().next().unwrap();
    let doc = prev.windows[&window].active_tab().id;
    let _ = prev.update(Message::Markdown(doc, M::ZoomIn));

    assert_eq!(
        std::fs::read(&settings_path).unwrap(),
        broken,
        "unreadable settings file must not be overwritten during zoom"
    );
    assert!(prev.settings_error.is_some());
}

#[test]
fn inspector_changes_while_marked_share_prepares_reject_stale_copy() {
    for save_and_visit in [false, true] {
        let mut app = photo_fixture(false);
        send_image(&mut app, I::TogglePanel(image_window::Panel::Inspector));
        finish(&mut app);
        mark_photo(&mut app, "Grade A");
        let task = app
            .prev
            .images_mut(app.doc())
            .unwrap()
            .prepare_share()
            .expect("marked photo staged");
        send_image(
            &mut app,
            I::DescriptionChanged("Unsaved grading description".into()),
        );
        if save_and_visit {
            // Start saving metadata, switch to neighbour before completion arrives, then return.
            let doc = app.doc();
            let save_task = app.prev.update(Message::Image(doc, I::SaveMetadata));
            send_image(&mut app, I::Select(0));
            app.absorb(save_task);
            finish(&mut app);
            send_image(&mut app, I::Select(1));
            finish(&mut app);
        }
        let (origin, _copy) = await_share_prepared!(task);
        let images = app.prev.images_mut(app.doc()).unwrap();
        assert!(
            !images.still_showing_share(origin),
            "older Share copy must be rejected (save_and_visit={save_and_visit})"
        );
        if !save_and_visit {
            assert!(images.has_unsaved_metadata());
        }
    }
}

#[test]
fn filmstrip_right_and_control_click_rotate_only_the_clicked_photo_even_after_unload() {
    use iced::{Event, keyboard::Modifiers, mouse};

    for unload_first in [false, true] {
        for use_control in [false, true] {
            let mut app = App::open_with(
                "a.png",
                |path| {
                    ImageFixture::rgb(path, 61, 23, [20, 60, 120]);
                },
                held,
            );
            let folder = app._dir.path();
            let path_a = folder.join("a.png");
            let path_b = folder.join("b.png");
            let path_c = folder.join("c.png");
            ImageFixture::rgb(&path_b, 89, 31, [140, 50, 40]);
            ImageFixture::rgb(&path_c, 45, 19, [40, 130, 60]);
            let a_before = std::fs::read(&path_a).unwrap();
            let c_before = std::fs::read(&path_c).unwrap();
            let (images, opening) = ImageWindow::open(vec![
                (path_a.clone(), Source::Raster(prev_image::ImageFormat::Png)),
                (path_b.clone(), Source::Raster(prev_image::ImageFormat::Png)),
            ]);
            let doc = app.doc();
            let Content::Document(document) = &mut app.prev.tab_mut(doc).unwrap().content else {
                panic!("image window");
            };
            document.images = Some(Box::new(images));
            app.absorb(opening.map(move |m| Message::Image(doc, m)));
            app.frame(TITLE_BAR, Size::new(1040., 780.), false);
            finish(&mut app);
            send_image(&mut app, I::Select(1));
            finish(&mut app);
            send_image(&mut app, I::Select(0));
            finish(&mut app);
            // Insert a third photo before index 0 in display order so display order
            // differs from stable item indices.
            let add_task = app.prev.images_mut(app.doc()).unwrap().add_photo(
                0,
                path_c.clone(),
                Source::Raster(prev_image::ImageFormat::Png),
            );
            app.absorb(add_task.map(move |m| Message::Image(doc, m)));
            finish(&mut app);

            let b_label = label_bounds(&mut app, "b").expect("photo b thumbnail in filmstrip");
            let target_point = iced::Point::new(b_label.center_x(), b_label.y - 24.0);
            move_pointer(&mut app, target_point);
            let msgs = if use_control {
                app.pass(&[
                    Event::Keyboard(iced::keyboard::Event::ModifiersChanged(Modifiers::CTRL)),
                    Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                    Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
                    Event::Keyboard(iced::keyboard::Event::ModifiersChanged(Modifiers::empty())),
                ])
            } else {
                app.pass(&[
                    Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)),
                    Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Right)),
                ])
            };
            app.deliver(msgs);
            app.settle(vec![]);
            let rotate_bounds = label_bounds(&mut app, &prev::fl!("reading-rotate-right"))
                .expect("filmstrip context menu Rotate Right row");
            let at = rotate_bounds.center();
            if unload_first {
                move_pointer(&mut app, at);
                // Capture the bound Rotate Right message emitted by the widget, then
                // switch selection to distant C (pos 0) so B (pos 2) unloads before
                // the bound command executes.
                let rotate_msgs = app.pass(&[
                    Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                    Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
                ]);
                assert!(
                    !rotate_msgs.is_empty(),
                    "Rotate Right row must emit its bound command"
                );
                send_image(&mut app, I::Select(2));
                finish(&mut app);
                app.deliver(rotate_msgs);
                app.settle(vec![]);
                assert!(
                    app.prev.images_mut(app.doc()).unwrap().can_save_current(),
                    "Save must stay enabled while bound filmstrip rotation reloads B"
                );
            } else {
                toolbar_click(&mut app, at);
            }
            send_image(&mut app, I::Save);
            finish(&mut app);

            for (path, expected, photo) in [
                (&path_a, (61, 23), "selected A"),
                (&path_b, (31, 89), "rotated B"),
                (&path_c, (45, 19), "out-of-order C"),
            ] {
                assert_eq!(
                    ::image::image_dimensions(path).unwrap(),
                    expected,
                    "unload_first={unload_first} use_control={use_control}: {photo}"
                );
            }
            assert_eq!(std::fs::read(&path_a).unwrap(), a_before);
            assert_eq!(std::fs::read(&path_c).unwrap(), c_before);
        }
    }
}

fn photo_ink(app: &mut App, id: &str, y: f32) {
    use prev::pdf::viewer::editing::{AgentEdit, EditMessage};
    use prev_pdf::annotation::{Annotation, Kind};
    let kind = Kind::Ink(vec![vec![Point::new(40., y), Point::new(260., y)]]);
    let mut annotation = Annotation::new(id, kind, Rect::new(38., y - 2., 262., y + 2.));
    annotation.style.line_width = 4.;
    annotation.style.color = Some(prev_pdf::annotation::Rgb::from_rgb8(47, 95, 191));
    send_image(
        app,
        I::Markup(
            1,
            pdf_window::Message::Edit(EditMessage::Agent(Box::new(AgentEdit::Add {
                page: 0,
                annotation,
            }))),
        ),
    );
    finish(app);
}

fn strokes(app: &mut App) -> Vec<prev_pdf::annotation::Kind> {
    let (_, viewer, _) = app
        .prev
        .images_mut(app.doc())
        .unwrap()
        .agent_markup()
        .unwrap();
    iced::futures::executor::block_on(viewer.unwrap().handle.markup(0))
        .unwrap()
        .unwrap()
        .annotations
        .into_iter()
        .map(|a| a.kind)
        .collect()
}

#[test]
fn photo_more_menu_undo_follows_markup_like_command_z() {
    use prev_image::edit::{CropRect, Operation};
    let mut app = photo_fixture(false);
    let path = app
        .prev
        .images_mut(app.doc())
        .unwrap()
        .current_path()
        .to_owned();
    let expected = ::image::open(&path)
        .unwrap()
        .crop_imm(40, 20, 600, 440)
        .to_rgba8();
    let crop = CropRect {
        x: 40,
        y: 20,
        width: 600,
        height: 440,
    };
    send_image(
        &mut app,
        I::Edit(image_window::Edit::Apply(Operation::Crop(crop))),
    );
    finish(&mut app);
    send_image(&mut app, I::ToggleMarkup);
    finish(&mut app);
    assert!(
        !app.prev.menu_state().enabled_for("undo"),
        "empty markup owns history"
    );
    photo_ink(&mut app, "one", 100.);
    assert!(app.prev.menu_state().enabled_for("undo"));
    assert_eq!(strokes(&mut app).len(), 1);
    assert_eq!(app.prev.menu_state().edits.title(false), "Undo Add Drawing");
    send_image(&mut app, I::ToggleOverflow);
    let bounds = label_bounds(&mut app, &prev::fl!("image-undo")).unwrap();
    press_at(&mut app, bounds.center_x(), bounds.center_y());
    finish(&mut app);
    assert!(strokes(&mut app).is_empty(), "More must undo the stroke");
    assert!(app.prev.menu_state().enabled_for("redo"));
    assert_eq!(app.prev.menu_state().edits.title(true), "Redo Add Drawing");
    app.deliver(vec![Message::External(crate::External::Menu(Action::Redo))]);
    finish(&mut app);
    assert_eq!(strokes(&mut app).len(), 1);
    app.deliver(vec![Message::Key(
        app.id,
        Key::Character("z".into()),
        Modifiers::LOGO,
    )]);
    finish(&mut app);
    assert!(strokes(&mut app).is_empty());
    send_image(&mut app, I::ToggleMarkup);
    send_image(&mut app, I::Save);
    finish(&mut app);
    assert!(::image::open(path).unwrap().to_rgba8() == expected);
}

#[test]
fn photo_markup_eraser_sweep_undoes_in_one_step() {
    for (width, full, stride) in [(1040., false, 8.), (420., false, -2.), (1440., true, -9.)] {
        check_photo_sweep(width, full, stride);
    }
}

fn check_photo_sweep(width: f32, full: bool, stride: f32) {
    use prev::pdf::markup::Tool;
    use prev::pdf::viewer::editing::{EditMessage, ToolSetting};
    use prev_store::settings::EraserMode;
    let mut app = photo_fixture(false);
    app.frame(
        if full { 0. } else { TITLE_BAR },
        Size::new(width, 780.),
        full,
    );
    let path = app
        .prev
        .images_mut(app.doc())
        .unwrap()
        .current_path()
        .to_owned();
    let original_file = std::fs::read(&path).unwrap();
    send_image(&mut app, I::ToggleMarkup);
    finish(&mut app);
    photo_ink(&mut app, "one", 100.);
    photo_ink(&mut app, "two", 180.);
    let original = strokes(&mut app);
    assert_eq!(original.len(), 2);
    let pixels = |app: &mut App| {
        let task = app
            .prev
            .images_mut(app.doc())
            .unwrap()
            .prepare_share()
            .unwrap();
        let (_, copy) = await_share_prepared!(task);
        ::image::open(&copy.path).unwrap().to_rgba8()
    };
    let before = pixels(&mut app);
    let send = |app: &mut App, m| send_image(app, I::Markup(1, pdf_window::Message::Viewer(m)));
    send(
        &mut app,
        PdfMessage::ViewChanged(prev::pdf::layout::Area {
            x: 0.,
            y: 0.,
            width: width - 140.,
            height: 700.,
        }),
    );
    for edit in [
        EditMessage::SetTool(Tool::Eraser),
        EditMessage::ToolSetting(ToolSetting::EraserMode(EraserMode::Circle), false),
    ] {
        send(&mut app, PdfMessage::Editing(edit));
    }
    finish(&mut app);
    let (_, viewer, _) = app
        .prev
        .images_mut(app.doc())
        .unwrap()
        .agent_markup()
        .unwrap();
    let ends = if stride > 0. {
        [60., 220.]
    } else {
        [220., 60.]
    };
    let [(x, y), (x2, y2)] = ends.map(|y| {
        viewer
            .unwrap()
            .layout
            .to_document(0, Point::new(150., y))
            .unwrap()
    });
    send(
        &mut app,
        PdfMessage::Press {
            x,
            y,
            clicks: 1,
            link: None,
        },
    );
    let samples = ((y2 - y).abs() / stride.abs()).ceil();
    for i in 1..=samples as usize {
        let y = y + (y2 - y) * i as f32 / samples;
        send(&mut app, PdfMessage::Drag { x: x2, y });
    }
    send(&mut app, PdfMessage::Release { x: x2, y: y2 });
    send(
        &mut app,
        PdfMessage::Editing(EditMessage::FinishCircleErase),
    );
    finish(&mut app);
    let erased = strokes(&mut app);
    assert_eq!(erased.len(), 2);
    assert!(
        erased.iter().zip(&original).all(|(a, b)| a != b),
        "{erased:?}"
    );
    let after = pixels(&mut app);
    assert!(after != before);
    assert_eq!(app.prev.menu_state().edits.title(false), "Undo Erase");
    app.shortcut(Action::Undo);
    finish(&mut app);
    assert_eq!(strokes(&mut app), original);
    assert!(pixels(&mut app) == before);
    assert_eq!(app.prev.menu_state().edits.title(true), "Redo Erase");
    app.shortcut(Action::Redo);
    finish(&mut app);
    assert_eq!(strokes(&mut app), erased);
    assert!(pixels(&mut app) == after);
    assert_eq!(std::fs::read(path).unwrap(), original_file);
}

/// In a photo's marking strip: Hand moves an enlarged photo and
/// draws nothing, and the Pen then draws again.
#[test]
fn cursor_and_hand_lead_the_photo_marking_strip() {
    use iced::Vector;
    use mouse::{
        Button::Left,
        Event::{ButtonPressed, ButtonReleased},
    };
    use prev::pdf::viewer::Zoom;
    let mut app = photo_fixture(false);
    app.frame(TITLE_BAR, Size::new(520., 500.), false);
    send_image(&mut app, I::ToggleMarkup);
    finish(&mut app);
    send_image(
        &mut app,
        I::Markup(
            1,
            pdf_window::Message::Viewer(PdfMessage::Zoom(Zoom::By {
                factor: 4.,
                anchor: (0., 0.),
            })),
        ),
    );
    finish(&mut app);
    let drag = |app: &mut App| {
        let (bounds, _, before) = app.scroller();
        move_pointer(app, bounds.center());
        app.mouse(ButtonPressed(Left));
        for step in [20., 40.] {
            move_pointer(app, bounds.center() - Vector::new(step, step));
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
        app.mouse(ButtonReleased(Left));
        finish(app);
        app.offset() - before
    };
    press_on_strip(&mut app, "SetTool(Draw)");
    press_on_strip(&mut app, "ChooseReadingHand");
    let moved = drag(&mut app);
    assert!(
        (moved.x - 40.).abs() < 1. && (moved.y - 40.).abs() < 1.,
        "the photo follows the hand: {moved:?}"
    );
    assert!(strokes(&mut app).is_empty());
    press_on_strip(&mut app, "SetTool(Draw)");
    assert_eq!(drag(&mut app), Vector::ZERO);
    assert_eq!(strokes(&mut app).len(), 1);
    press_on_strip(&mut app, "SetTool(Select)");
    assert_eq!(drag(&mut app), Vector::ZERO);
    assert_eq!(strokes(&mut app).len(), 1, "Cursor draws nothing");
}
