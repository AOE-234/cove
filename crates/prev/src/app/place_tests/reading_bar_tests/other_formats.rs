//! Widget and Retina checks through the application view with disposable files.

use super::*;
use image_window::Message as I;
use markdown::Message as M;

const NOTES: &str = r#" # Unit 3 Essay — Grading Notes

These notes keep marking consistent across the section. Read each essay once for argument, then once for evidence and style.

## Rubric at a glance

| Criterion | Weight | Look for |
| --- | ---: | --- |
| Thesis | 30% | A clear, arguable claim |
| Evidence | 40% | Cited sources, [explained](https://example.com/rubric) |
| Style | 30% | Clear sentences, few errors |

> Strong thesis, but the evidence in paragraph two needs a citation.

### Checklist

- [x] Read every submission once
- [x] Flag late work in the sheet
- [ ] Return marked essays by Friday

## Score helper

```python
# weights from the rubric above
total = thesis * 0.3 + evidence * 0.4 + style * 0.3
return round(total, 1)
```

Round to one decimal place before entering the grade.

## Common feedback

Name the strength first, then one concrete next step. Keep each comment under three sentences so it is read.

### Evidence

Evidence is strongest when a source and an explanation serve the same claim. Put evidence beside the point it supports. A good citation makes the source easy to check.

### Style and mechanics

Read the introduction for its claim, then check how each paragraph uses evidence. Keep the order of explanations consistent.

## Late work

Use the same evidence standards when grading the late submission. If an extension was granted, record how the evidence was checked. Direct students toward evidence they can use, and give an example of evidence that answers the prompt.
"#;

const NARROW: &str = "# Themes this week\n\nMost posts tied the reading to their own practice. The strongest replies quoted the text and asked a follow-up question.\n\n> Ask one question per reply — it keeps the thread moving.\n";

const LAKE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="1600" height="1200">
<defs><linearGradient id="sky" x2="0" y2="1"><stop stop-color="#efae80"/><stop offset="1" stop-color="#f9e4c5"/></linearGradient>
<linearGradient id="lake" x2="0" y2="1"><stop stop-color="#afbeb9"/><stop offset="1" stop-color="#607e80"/></linearGradient></defs>
<rect width="1600" height="665" fill="url(#sky)"/><circle cx="1050" cy="474" r="88" fill="#fff2d7"/>
<path d="M0 550 210 392 368 478 605 282 865 516 1001 444 1211 548 1412 368 1600 484V690H0Z" fill="#919b80"/>
<path d="M0 630 279 477 519 591 761 443 1039 597 1320 492 1600 584V690H0Z" fill="#61705c"/>
<rect y="664" width="1600" height="536" fill="url(#lake)"/><rect y="656" width="1600" height="20" fill="#cfd0bf"/>
<ellipse cx="1050" cy="730" rx="160" ry="24" fill="#cbd1c2"/><path d="M112 1070q235-62 480 0" fill="none" stroke="#597271" stroke-width="24" stroke-linecap="round"/>
</svg>"##;

fn vector(white: bool) -> String {
    let (coral, brown) = if white {
        ("#fff", "#fff")
    } else {
        ("#b8573b", "#3d342e")
    };
    let attrs = if white {
        "viewBox='0 0 512 512'"
    } else {
        "width='512' height='512'"
    };
    format!(
        "<svg xmlns='http://www.w3.org/2000/svg' {attrs}><circle cx='256' cy='256' r='166' fill='none' stroke='{coral}' stroke-width='28'/><path fill='{coral}' d='M256 116q-82 66 0 136 82-70 0-136Z'/><path d='M143 287q54-53 113 0t113 0' fill='none' stroke='{brown}' stroke-width='23' stroke-linecap='round'/></svg>"
    )
}

fn held(app: &mut App, opening: Task<Message>) {
    app.held = Some(Held::new());
    app.absorb(opening);
}

#[cfg(target_os = "macos")]
#[test]
fn photo_menu_accepts_only_rotate_and_flip_before_the_pixels_arrive() {
    let mut app = App::open_with("loading.png", write_photo, |app, opening| {
        let menu = app.prev.menu_state();
        for command in ["rotate-left", "rotate-right", "flip-horizontal", "flip-vertical"] {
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

fn write_photo(path: &Path) {
    let frame = prev_image::svg::Svg::parse(LAKE, None)
        .unwrap()
        .render(1.)
        .unwrap();
    let rgba = ::image::RgbaImage::from_raw(frame.width, frame.height, frame.pixels).unwrap();
    if path.extension().is_some_and(|ext| ext == "jpg") {
        ::image::DynamicImage::ImageRgba8(rgba)
            .into_rgb8()
            .save(path)
            .unwrap();
    } else {
        rgba.save(path).unwrap();
    }
}

fn photo_fixture(heic: bool) -> App {
    let mut app = App::open_with("IMG_4820.jpg", write_photo, held);
    let folder = app._dir.path();
    let featured = if heic {
        (
            "IMG_4821 – lab bench setup.HEIC",
            Source::Raster(prev_image::ImageFormat::Heif),
        )
    } else {
        (
            "IMG_4821 – lab bench setup.png",
            Source::Raster(prev_image::ImageFormat::Png),
        )
    };
    let sources = [
        (
            "IMG_4820.jpg",
            Source::Raster(prev_image::ImageFormat::Jpeg),
        ),
        featured,
        (
            "IMG_4822.jpg",
            Source::Raster(prev_image::ImageFormat::Jpeg),
        ),
        (
            "Screenshot 3.png",
            Source::Raster(prev_image::ImageFormat::Png),
        ),
        ("cove-mark.svg", Source::Svg),
    ];
    let files = sources
        .into_iter()
        .enumerate()
        .map(|(i, (name, source))| {
            let file = folder.join(name);
            match i {
                1 if heic => {
                    let raster = folder.join("preview-source.png");
                    write_photo(&raster);
                    let converted = std::process::Command::new("/usr/bin/sips")
                        .args(["-s", "format", "heic"])
                        .arg(raster)
                        .arg("--out")
                        .arg(&file)
                        .output()
                        .unwrap();
                    assert!(
                        converted.status.success(),
                        "{}",
                        String::from_utf8_lossy(&converted.stderr)
                    );
                }
                1 => write_photo(&file),
                4 => std::fs::write(&file, vector(false)).unwrap(),
                _ => {
                    let colors: ([u8; 3], [u8; 3]) = match i {
                        0 => ([177, 203, 123], [45, 82, 49]),
                        2 => ([72, 52, 92], [241, 158, 104]),
                        _ => ([251, 250, 247], [210, 213, 222]),
                    };
                    ::image::RgbImage::from_fn(480, 360, |x, y| {
                        let t = if i == 0 {
                            ((x as f32 - 220.).hypot(y as f32 - 175.) / 250.).min(1.)
                        } else if i == 3 {
                            f32::from(
                                (40..370).contains(&x) && (60..190).contains(&y) && y % 35 < 12,
                            )
                        } else {
                            y as f32 / 359.
                        };
                        ::image::Rgb(std::array::from_fn(|i| {
                            (f32::from(colors.0[i]) * (1. - t) + f32::from(colors.1[i]) * t) as u8
                        }))
                    })
                    .save(&file)
                    .unwrap();
                }
            }
            (file, source)
        })
        .collect();
    let (images, opening) = ImageWindow::open(files);
    let id = app.doc();
    let tab = app.prev.tab_mut(id).unwrap();
    let Content::Document(doc) = &mut tab.content else {
        panic!("image window")
    };
    doc.images = Some(Box::new(images));
    app.absorb(opening.map(move |message| Message::Image(id, message)));
    app.frame(TITLE_BAR, Size::new(1040., 780.), false);
    finish(&mut app);
    send_image(&mut app, I::Select(1));
    finish(&mut app);
    app
}

fn send_md(app: &mut App, message: M) {
    app.deliver(vec![Message::Markdown(app.doc(), message)]);
    app.settle(vec![]);
}

fn send_image(app: &mut App, message: I) {
    app.deliver(vec![Message::Image(app.doc(), message)]);
    app.settle(vec![]);
}

fn companion_tab(app: &mut App) {
    let path = app._dir.path().join("Unit 3 notes.md");
    std::fs::write(&path, NARROW).unwrap();
    let kind = filetype::detect_path(&path).map_err(|error| error.to_string());
    let (_, opening) = app.prev.open_file_in(path, kind, Some(app.id));
    app.absorb(opening);
    finish(app);
}

fn retina(app: &mut App, dark: bool, folder: &Path, name: &str) {
    reading_image(app, dark).save(folder.join(name)).unwrap();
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
        let mut app = App::open_with("temporary.png", write_photo, held);
        let path = app._dir.path().join(filename);
        std::fs::write(&path, vector(white)).unwrap();
        let (images, opening) = ImageWindow::open(vec![(path, Source::Svg)]);
        let id = app.doc();
        let Content::Document(document) = &mut app.prev.tab_mut(id).unwrap().content else {
            panic!("image document");
        };
        document.images = Some(Box::new(images));
        app.absorb(opening.map(move |message| Message::Image(id, message)));
        app.frame(TITLE_BAR, Size::new(1040., 440.), false);
        finish(&mut app);
        if white {
            // Dark is the third swatch of the four-segment bar control.
            press_at(&mut app, 894., 27.);
            finish(&mut app);
        }
        retina(&mut app, white, &out, target);
    }
}

fn press_at(app: &mut App, x: f32, y: f32) {
    app.pointer = mouse::Cursor::Available(iced::Point::new(x, y));
    app.settle(vec![Event::Mouse(mouse::Event::ButtonPressed(
        mouse::Button::Left,
    ))]);
    app.settle(vec![Event::Mouse(mouse::Event::ButtonReleased(
        mouse::Button::Left,
    ))]);
}

fn drag(app: &mut App, from: iced::Point, to: iced::Point) {
    app.pointer = mouse::Cursor::Available(from);
    app.settle(vec![Event::Mouse(mouse::Event::ButtonPressed(
        mouse::Button::Left,
    ))]);
    app.pointer = mouse::Cursor::Available(to);
    app.settle(vec![Event::Mouse(mouse::Event::CursorMoved {
        position: to,
    })]);
    app.settle(vec![Event::Mouse(mouse::Event::ButtonReleased(
        mouse::Button::Left,
    ))]);
}

#[test]
fn markdown_stepper_edits_with_the_keyboard_and_moves_into_more() {
    use iced::keyboard::key::Named;
    let mut app = App::open_with(
        "Week 11 notes final.md",
        |path| std::fs::write(path, NARROW).unwrap(),
        held,
    );
    // Wish #187: the stepper sits on the bar, before the name, once its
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

fn type_character(app: &mut App, ch: &str) {
    let key = Key::Character(ch.into());
    app.settle(vec![Event::Keyboard(keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: key,
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        modifiers: Modifiers::empty(),
        location: keyboard::Location::Standard,
        text: Some(ch.into()),
        repeat: false,
    })]);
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
        app.deliver(vec![Message::Key(
            app.id,
            Key::Named(key),
            Modifiers::empty(),
        )]);
        app.settle(vec![]);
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
            ::image::RgbImage::from_pixel(64, 48, ::image::Rgb([50, 90, 120]))
                .save(path)
                .unwrap();
        },
        held,
    );
    finish(&mut app);
    let path = app._dir.path().join("Photo.png");
    let replacement = app._dir.path().join("replacement.png");
    ::image::RgbImage::from_pixel(35, 25, ::image::Rgb([190, 30, 70]))
        .save(&replacement)
        .unwrap();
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
            ::image::RgbImage::from_pixel(64, 48, ::image::Rgb([50, 90, 120]))
                .save(path)
                .unwrap();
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

#[test]
fn a_marked_photo_shares_the_same_pixels_as_export_and_never_its_neighbour() {
    use iced::futures::{StreamExt, executor::block_on};
    use prev::pdf::viewer::editing::{AgentEdit, EditMessage};
    use prev_pdf::annotation::{Annotation, Kind, new_id};
    use prev_pdf::geometry::Rect;

    let mut app = photo_fixture(false);
    let a = app
        .prev
        .images_mut(app.doc())
        .unwrap()
        .current_path()
        .to_path_buf();
    let original = std::fs::read(&a).unwrap();
    send_image(&mut app, I::ToggleMarkup);
    finish(&mut app);
    let mut annotation = Annotation::new(new_id(), Kind::FreeText, Rect::new(25., 34., 140., 73.));
    annotation.contents = "Grade B".into();
    send_image(
        &mut app,
        I::Markup(
            1,
            pdf_window::Message::Edit(EditMessage::Agent(Box::new(AgentEdit::Add {
                page: 0,
                annotation,
            }))),
        ),
    );
    finish(&mut app);
    let task = app
        .prev
        .images_mut(app.doc())
        .unwrap()
        .prepare_share()
        .expect("marked photo staged");
    let mut stream = iced_runtime::task::into_stream(task).unwrap();
    let (origin, copy) = loop {
        let action = block_on(stream.next()).expect("rendered Share payload");
        if let iced_runtime::Action::Output(I::SharePrepared(origin, result)) = action {
            break (origin, result.unwrap());
        }
    };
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

    let active = app.prev.windows[&app.id].active_tab().id;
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
    let mut app = App::open_with("temporary.png", write_photo, held);
    let path = app._dir.path().join("diagram.svg");
    std::fs::write(
        &path,
        "<svg xmlns='http://www.w3.org/2000/svg' width='100' height='33'><rect width='100' height='33' fill='#b8573b'/></svg>",
    )
    .unwrap();
    let (images, opening) = ImageWindow::open(vec![(path.clone(), Source::Svg)]);
    let id = app.doc();
    let Content::Document(document) = &mut app.prev.tab_mut(id).unwrap().content else {
        panic!("image document");
    };
    document.images = Some(Box::new(images));
    app.absorb(opening.map(move |message| Message::Image(id, message)));
    app.frame(TITLE_BAR, Size::new(1040., 440.), false);
    finish(&mut app);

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
        None,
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
fn typing_in_inspector_while_marked_share_prepares_rejects_stale_copy() {
    use iced::futures::{StreamExt, executor::block_on};
    use prev::pdf::viewer::editing::{AgentEdit, EditMessage};
    use prev_pdf::annotation::{Annotation, Kind, new_id};
    use prev_pdf::geometry::Rect;

    let mut app = photo_fixture(false);
    send_image(&mut app, I::TogglePanel(image_window::Panel::Inspector));
    finish(&mut app);
    send_image(&mut app, I::ToggleMarkup);
    finish(&mut app);
    let mut annotation = Annotation::new(new_id(), Kind::FreeText, Rect::new(25., 34., 140., 73.));
    annotation.contents = "Grade A".into();
    send_image(
        &mut app,
        I::Markup(
            1,
            pdf_window::Message::Edit(EditMessage::Agent(Box::new(AgentEdit::Add {
                page: 0,
                annotation,
            }))),
        ),
    );
    finish(&mut app);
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
    let mut stream = iced_runtime::task::into_stream(task).unwrap();
    let (origin, _copy) = loop {
        let action = block_on(stream.next()).expect("rendered Share payload");
        if let iced_runtime::Action::Output(I::SharePrepared(origin, result)) = action {
            break (origin, result.unwrap());
        }
    };
    let images = app.prev.images_mut(app.doc()).unwrap();
    assert!(
        !images.still_showing_share(origin),
        "prepared copy must be rejected after typing an unsaved Inspector description"
    );
    assert!(images.has_unsaved_metadata());
}

#[test]
fn saving_inspector_while_visiting_neighbour_rejects_stale_marked_share() {
    use iced::futures::{StreamExt, executor::block_on};
    use prev::pdf::viewer::editing::{AgentEdit, EditMessage};
    use prev_pdf::annotation::{Annotation, Kind, new_id};
    use prev_pdf::geometry::Rect;

    let mut app = photo_fixture(false);
    send_image(&mut app, I::TogglePanel(image_window::Panel::Inspector));
    finish(&mut app);
    send_image(&mut app, I::ToggleMarkup);
    finish(&mut app);
    let mut annotation = Annotation::new(new_id(), Kind::FreeText, Rect::new(25., 34., 140., 73.));
    annotation.contents = "Grade A".into();
    send_image(
        &mut app,
        I::Markup(
            1,
            pdf_window::Message::Edit(EditMessage::Agent(Box::new(AgentEdit::Add {
                page: 0,
                annotation,
            }))),
        ),
    );
    finish(&mut app);
    let share_task = app
        .prev
        .images_mut(app.doc())
        .unwrap()
        .prepare_share()
        .expect("marked photo staged");
    send_image(
        &mut app,
        I::DescriptionChanged("Grading comment 583".into()),
    );

    // Start saving metadata, switch to neighbour before completion arrives, then return.
    let doc = app.doc();
    let save_task = app.prev.update(Message::Image(doc, I::SaveMetadata));
    send_image(&mut app, I::Select(0));
    app.absorb(save_task);
    finish(&mut app);
    send_image(&mut app, I::Select(1));
    finish(&mut app);

    let mut stream = iced_runtime::task::into_stream(share_task).unwrap();
    let (origin, _copy) = loop {
        let action = block_on(stream.next()).expect("rendered Share payload");
        if let iced_runtime::Action::Output(I::SharePrepared(origin, result)) = action {
            break (origin, result.unwrap());
        }
    };
    let images = app.prev.images_mut(app.doc()).unwrap();
    assert!(
        !images.still_showing_share(origin),
        "older Share copy must be rejected even after visiting a neighbour during Inspector save"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn filmstrip_right_and_control_click_rotate_only_the_clicked_photo() {
    use iced::{Event, keyboard::Modifiers, mouse};

    for use_control in [false, true] {
        let mut app = App::open_with(
            "a.png",
            |path| {
                ::image::RgbImage::from_pixel(61, 23, ::image::Rgb([20, 60, 120]))
                    .save(path)
                    .unwrap();
            },
            held,
        );
        let folder = app._dir.path();
        let path_a = folder.join("a.png");
        let path_b = folder.join("b.png");
        let path_c = folder.join("c.png");
        ::image::RgbImage::from_pixel(89, 31, ::image::Rgb([140, 50, 40]))
            .save(&path_b)
            .unwrap();
        ::image::RgbImage::from_pixel(45, 19, ::image::Rgb([40, 130, 60]))
            .save(&path_c)
            .unwrap();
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
        toolbar_click(&mut app, rotate_bounds.center());
        send_image(&mut app, I::Save);
        finish(&mut app);

        assert_eq!(
            ::image::image_dimensions(&path_a).unwrap(),
            (61, 23),
            "use_control={use_control}: selected photo A must remain untouched"
        );
        assert_eq!(
            ::image::image_dimensions(&path_b).unwrap(),
            (31, 89),
            "use_control={use_control}: clicked photo B must rotate and save"
        );
        assert_eq!(
            ::image::image_dimensions(&path_c).unwrap(),
            (45, 19),
            "use_control={use_control}: out-of-order photo C must remain untouched"
        );
        assert_eq!(std::fs::read(&path_a).unwrap(), a_before);
        assert_eq!(std::fs::read(&path_c).unwrap(), c_before);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn filmstrip_bound_rotate_survives_distant_selection_unload() {
    use iced::{Event, keyboard::Modifiers, mouse};

    for use_control in [false, true] {
        let mut app = App::open_with(
            "a.png",
            |path| {
                ::image::RgbImage::from_pixel(61, 23, ::image::Rgb([20, 60, 120]))
                    .save(path)
                    .unwrap();
            },
            held,
        );
        let folder = app._dir.path();
        let path_a = folder.join("a.png");
        let path_b = folder.join("b.png");
        let path_c = folder.join("c.png");
        ::image::RgbImage::from_pixel(89, 31, ::image::Rgb([140, 50, 40]))
            .save(&path_b)
            .unwrap();
        ::image::RgbImage::from_pixel(45, 19, ::image::Rgb([40, 130, 60]))
            .save(&path_c)
            .unwrap();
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
        // Layout is C (pos 0, idx 2), A (pos 1, idx 0), B (pos 2, idx 1).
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
        move_pointer(&mut app, rotate_bounds.center());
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
        send_image(&mut app, I::Save);
        finish(&mut app);

        assert_eq!(
            ::image::image_dimensions(&path_a).unwrap(),
            (61, 23),
            "use_control={use_control}: A must remain untouched"
        );
        assert_eq!(
            ::image::image_dimensions(&path_b).unwrap(),
            (31, 89),
            "use_control={use_control}: B must reload, rotate, and save"
        );
        assert_eq!(
            ::image::image_dimensions(&path_c).unwrap(),
            (45, 19),
            "use_control={use_control}: C must remain untouched"
        );
        assert_eq!(std::fs::read(&path_a).unwrap(), a_before);
        assert_eq!(std::fs::read(&path_c).unwrap(), c_before);
    }
}
