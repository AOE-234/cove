use super::*;
use iced::widget::image;

fn load_fonts() {
    use std::sync::Once;
    static FONTS: Once = Once::new();
    FONTS.call_once(|| {
        let mut system = iced::advanced::graphics::text::font_system()
            .write()
            .unwrap();
        for font in ui::reading::fonts() {
            system.load_font(font);
        }
    });
}

#[test]
fn names_that_fit_stay_whole() {
    load_fonts();
    for name in ["Exam 4.pdf", "notes", "Café crème.md"] {
        assert_eq!(middle_ellipsis(name, 400.0, Type::TitleSmall), name);
        assert_eq!(leading_ellipsis(name, 400.0, Type::BodySmall), name);
    }
}

#[test]
fn long_names_lose_their_middle_and_keep_their_extension() {
    load_fonts();
    let name = "Biochemical, Physiological, and Molecular Aspects of Human Nutrition.pdf";
    for width in [360.0, 240.0, 120.0] {
        let short = middle_ellipsis(name, width, Type::TitleSmall);
        assert!(
            ui::font::measure(&short, Type::TitleSmall) <= width,
            "{short}"
        );
        assert!(short.starts_with("Bio"), "{short}");
        assert!(short.ends_with("tion.pdf"), "{short}");
        assert_eq!(short.matches(ELLIPSIS).count(), 1, "{short}");
        // Spaces next to the ellipsis go.
        assert!(!short.contains(" …") && !short.contains("… "), "{short}");
    }
    // With no room for the extension, the name's start is kept.
    let short = middle_ellipsis(name, 30.0, Type::TitleSmall);
    assert!(short.ends_with(ELLIPSIS), "{short}");
    assert!(
        ui::font::measure(&short, Type::TitleSmall) <= 30.0,
        "{short}"
    );
}

#[test]
fn long_folders_keep_their_last_folders() {
    load_fonts();
    let folder = "~/Desktop/Claude & Codex Projects/Coastal Ecology - Nutritional Biochemistry/Course Field Packet/Survey 4";
    let short = leading_ellipsis(folder, 260.0, Type::BodySmall);
    assert!(
        ui::font::measure(&short, Type::BodySmall) <= 260.0,
        "{short}"
    );
    assert!(short.starts_with("…/"), "{short}");
    assert!(short.ends_with("/Course Field Packet/Survey 4"), "{short}");
    // A last folder too wide alone keeps its end.
    let short = leading_ellipsis("~/A very long folder name indeed", 80.0, Type::BodySmall);
    assert!(
        short.starts_with(ELLIPSIS) && short.ends_with("indeed"),
        "{short}"
    );
    assert!(
        ui::font::measure(&short, Type::BodySmall) <= 80.0,
        "{short}"
    );
}

#[test]
fn shortening_keeps_characters_whole() {
    load_fonts();
    // "é" as e and a combining accent, a flag of two code points, and
    // CJK, cut at every width.
    let name = "Re\u{301}sume\u{301} 🇨🇦 日本語のファイル名がとても長い.pdf";
    let graphemes: Vec<&str> = name.graphemes(true).collect();
    for width in (20..200).step_by(7) {
        let width = width as f32;
        let short = middle_ellipsis(name, width, Type::TitleSmall);
        for piece in short.split(ELLIPSIS) {
            for grapheme in piece.graphemes(true) {
                assert!(graphemes.contains(&grapheme), "{short}: {grapheme:?}");
            }
        }
        let folder = leading_ellipsis(&format!("~/{name}"), width, Type::BodySmall);
        for grapheme in folder.trim_start_matches(ELLIPSIS).graphemes(true) {
            assert!(
                grapheme == "/" || grapheme == "~" || graphemes.contains(&grapheme),
                "{folder}: {grapheme:?}"
            );
        }
    }
}

#[test]
fn extensions_are_short_and_after_a_name() {
    assert_eq!(split_extension("paper.pdf"), ("paper", ".pdf"));
    assert_eq!(split_extension("archive.tar.gz"), ("archive.tar", ".gz"));
    assert_eq!(split_extension(".profile"), (".profile", ""));
    assert_eq!(
        split_extension("Notes v2. Final draft"),
        ("Notes v2. Final draft", "")
    );
    assert_eq!(split_extension("untitled"), ("untitled", ""));
}

#[test]
fn search_needs_every_word_in_the_name_or_folder() {
    let (name, folder) = (
        "Exam 4 Study Guide.pdf",
        "~/Desktop/Nutritional Biochemistry",
    );
    assert!(matches("", name, folder));
    assert!(matches("study", name, folder));
    assert!(matches("STUDY guide", name, folder));
    assert!(matches("  exam   biochem ", name, folder));
    assert!(!matches("exam physiology", name, folder));
    assert!(matches("ÉTÉ", "été.png", "~"));
    let recent: Vec<RecentFile> = ["/a/Exam.pdf", "/b/Notes.md", "/exam/photo.png"]
        .into_iter()
        .map(|path| RecentFile {
            modified: None,
            path: PathBuf::from(path),
            preview: None,
        })
        .collect();
    let names = |query| {
        found(&recent, query, Kind::All)
            .map(|file| file.name())
            .collect::<Vec<_>>()
    };
    assert_eq!(names("exam"), ["Exam.pdf", "photo.png"]);
    assert_eq!(names("md"), ["Notes.md"]);
    assert!(names("zebra").is_empty());
}

fn sample_picture(width: u32, height: u32, band: [u8; 3]) -> ::image::RgbaImage {
    let mut picture = ::image::RgbaImage::from_pixel(width, height, ::image::Rgba([255; 4]));
    let margin = width / 10;
    let step = (height / 40).max(1);
    for (x, y, pixel) in picture.enumerate_pixels_mut() {
        let row = y / step;
        if y < height / 6 {
            *pixel = ::image::Rgba([band[0], band[1], band[2], 255]);
        } else if y > height / 4 && y < height - margin && row.is_multiple_of(2) {
            // Lines of differing length, as paragraphs end.
            let end = width - margin - (row * 37 % 5) * (width / 12);
            if x >= margin && x < end {
                *pixel = ::image::Rgba([150, 150, 150, 255]);
            }
        }
    }
    picture
}

#[test]
fn search_finds_accents_however_they_are_stored() {
    // "Résumé" with é as one character, and as e and a combining mark.
    let composed = "R\u{e9}sum\u{e9}";
    let decomposed = "Re\u{301}sume\u{301}";
    assert!(matches(composed, &format!("{decomposed}.pdf"), "~"));
    assert!(matches(decomposed, &format!("{composed}.pdf"), "~"));
    assert!(matches("caf\u{e9}", "notes.md", "~/Cafe\u{301} cr\u{e8}me"));
    assert!(matches(
        "R\u{c9}SUM\u{c9}",
        &format!("{decomposed}.pdf"),
        "~"
    ));
    assert!(!matches("resume", &format!("{composed}.pdf"), "~"));
}

/// The folder shortening as it was, one more folder at a time, to
/// check that the faster one gives the same.
fn leading_ellipsis_one_by_one(path: &str, width: f32, style: Type) -> String {
    if fits(path, width, style) {
        return path.to_owned();
    }
    let separator = std::path::MAIN_SEPARATOR_STR;
    let parts: Vec<&str> = path.split(separator).collect();
    for start in 1..parts.len() {
        let shortened = format!("{ELLIPSIS}{separator}{}", parts[start..].join(separator));
        if fits(&shortened, width, style) {
            return shortened;
        }
    }
    let graphemes: Vec<&str> = parts
        .last()
        .copied()
        .unwrap_or(path)
        .graphemes(true)
        .collect();
    let kept = |count: usize| {
        format!(
            "{ELLIPSIS}{}",
            graphemes[graphemes.len() - count..].concat().trim_start()
        )
    };
    kept(most_that_fit(graphemes.len(), |count| fits(&kept(count), width, style)).unwrap_or(0))
}

#[test]
fn folder_shortening_matches_one_folder_at_a_time() {
    load_fonts();
    let home = "~/Desktop/Claude & Codex Projects/Coastal Ecology - Nutritional Biochemistry/Course Field Packet/Survey 4";
    for path in [
        home,
        "/Volumes/Files/Shared/Teaching/2026/Fall/Section 3/Grades",
        "~/a/b/c/d/e/f/g/h/i/j/k/l/m/n/o/p",
        "~/Documents",
        "~/A very long folder name indeed",
    ] {
        for width in (20..400).step_by(13) {
            let width = width as f32;
            assert_eq!(
                leading_ellipsis(path, width, Type::BodySmall),
                leading_ellipsis_one_by_one(path, width, Type::BodySmall),
                "{path} at {width}"
            );
        }
    }
}

/// A folder 400 deep, which took work growing with the square of its
/// depth, shortens quickly to its last folders that fit.
#[test]
fn deep_folders_shorten_quickly() {
    load_fonts();
    let mut path = vec!["a"; 400].join("/");
    path.push_str("/Final folder");
    // Warm the font system.
    let _ = leading_ellipsis("~/x/y", 10.0, Type::BodySmall);
    let started = std::time::Instant::now();
    let short = leading_ellipsis(&path, 260.0, Type::BodySmall);
    let took = started.elapsed();
    assert!(
        short.starts_with("…/a/") && short.ends_with("/a/Final folder"),
        "{short}"
    );
    assert!(
        ui::font::measure(&short, Type::BodySmall) <= 260.0,
        "{short}"
    );
    assert_eq!(
        short,
        leading_ellipsis_one_by_one(&path, 260.0, Type::BodySmall)
    );
    assert!(took < std::time::Duration::from_secs(2), "{took:?}");
}
fn files(paths: &[&str]) -> Vec<RecentFile> {
    paths
        .iter()
        .map(|path| RecentFile {
            path: PathBuf::from(path),
            preview: None,
            modified: None,
        })
        .collect()
}

#[test]
fn window_sizes_and_grid_follow_the_available_width() {
    assert_eq!(window_size(0), Size::new(700.0, 520.0));
    assert_eq!(window_size(9), Size::new(780.0, 660.0));
    assert_eq!(min_size(0), Some(Size::new(540.0, 460.0)));
    assert_eq!(min_size(9), Some(Size::new(600.0, 500.0)));
    for (width, columns, tile) in [(600.0, 2, 252.0), (780.0, 3, 220.0), (1100.0, 4, 239.0)] {
        let layout = Layout::new(StartView::Grid, width);
        assert_eq!((layout.columns, layout.width), (columns, tile));
    }
}

#[test]
fn return_targets_the_same_path_after_refresh_or_does_nothing() {
    let start = Start {
        query: "grade".into(),
        kind: Kind::Pdf,
        selected: Some("/work/B grade.pdf".into()),
        ..Start::default()
    };
    let b = Path::new("/work/B grade.pdf");
    let recent = files(&[
        "/work/New grade.pdf",
        "/work/A grade.pdf",
        "/work/B grade.pdf",
    ]);
    assert!(still_selected(&recent, &start, "grade", Kind::Pdf, b));
    assert!(!still_selected(&recent[..2], &start, "grade", Kind::Pdf, b));
    assert!(!still_selected(&recent, &start, "new", Kind::Pdf, b));
    assert!(!still_selected(&recent, &start, "grade", Kind::All, b));
    assert!(!still_selected(
        &recent,
        &Start::default(),
        "grade",
        Kind::Pdf,
        b
    ));
}

#[test]
fn pictures_are_requested_only_for_visible_rows() {
    let recent: Vec<_> = (0..24)
        .map(|i| {
            let path = PathBuf::from(format!("/{i}.pdf"));
            RecentFile {
                preview: Some(preview::Key::at(&path)),
                path,
                modified: None,
            }
        })
        .collect();
    let id = window::Id::unique();
    let mut start = Start::default();
    let wanted = |start: &Start, view| {
        wanted_previews(&recent, &rows_of(id, start, 780.0, view))
            .into_iter()
            .map(|key| key.path)
            .collect::<Vec<_>>()
    };
    let paths = |range: std::ops::Range<usize>| {
        recent[range]
            .iter()
            .map(|f| f.path.clone())
            .collect::<Vec<_>>()
    };
    assert!(wanted(&start, StartView::Grid).is_empty());
    start.viewport = 300.0;
    assert_eq!(wanted(&start, StartView::Grid), paths(0..6));
    start.scrolled = 240.0;
    assert_eq!(wanted(&start, StartView::Grid), paths(3..9));
    start.scrolled = 40_000.0;
    assert_eq!(wanted(&start, StartView::Grid), paths(18..24));
    start.scrolled = 0.0;
    start.viewport = 120.0;
    assert_eq!(wanted(&start, StartView::List), paths(0..2));
    start.query = "13.pdf".into();
    assert_eq!(wanted(&start, StartView::Grid), paths(13..14));
}

#[test]
fn arrow_movement_reveals_the_selected_path_and_clamps_a_short_row() {
    let recent = files(&["/1.pdf", "/2.pdf", "/3.pdf", "/4.pdf", "/5.pdf"]);
    let start = Start {
        selected: Some("/3.pdf".into()),
        viewport: 300.0,
        ..Start::default()
    };
    let (next, offset) = start
        .movement(&recent, StartView::Grid, 780.0, Move::Down)
        .unwrap();
    assert_eq!(next, Path::new("/5.pdf"));
    assert!(offset > 0.0);
    let (next, _) = start
        .movement(&recent, StartView::List, 780.0, Move::Down)
        .unwrap();
    assert_eq!(next, Path::new("/4.pdf"));
}

#[cfg(target_os = "macos")]
#[test]
fn releasing_a_picture_press_after_it_becomes_a_sheet_never_opens_the_sheet() {
    use iced::advanced::renderer::Headless;
    use iced_runtime::user_interface::{Cache, UserInterface};
    let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
        ui::font::TEXT,
        iced::Pixels(16.0),
        Some("tiny-skia"),
    ))
    .unwrap();
    let id = window::Id::unique();
    let path = PathBuf::from("/fixture/student.pdf");
    let key = preview::Key::at(&path);
    let recent = [RecentFile {
        path,
        preview: Some(key.clone()),
        modified: None,
    }];
    let mut previews = Previews::default();
    let _ = previews.want([key.clone()]);
    let _ = previews.made(
        key.clone(),
        Some(key),
        preview::Made::Picture(image::Handle::from_rgba(1, 1, vec![11, 0, 0, 255]), None, 1),
        true,
    );
    let start = Start::default();
    let windows = BTreeMap::new();
    let left = iced::mouse::Button::Left;
    let cursor = iced::mouse::Cursor::Available(iced::Point::new(160.0, 170.0));
    for (press_on, release_on, opens) in [
        (true, false, false),
        (true, true, true),
        (false, false, true),
    ] {
        let mut cache = Cache::default();
        let mut messages = Vec::new();
        for (on, event) in [
            (press_on, iced::mouse::Event::ButtonPressed(left)),
            (release_on, iced::mouse::Event::ButtonReleased(left)),
        ] {
            let view = visuals::page(
                id,
                &recent,
                Pictures::new(&previews, &windows, on),
                &start,
                StartView::Grid,
                0.0,
                false,
            );
            let mut ui = UserInterface::build(view, window_size(1), cache, &mut renderer);
            ui.draw(&mut renderer, &Theme::Light, &Default::default(), cursor);
            let _ = ui.update(
                &[iced::Event::Mouse(event)],
                cursor,
                &mut renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
            cache = ui.into_cache();
        }
        let opened = messages
            .into_iter()
            .filter(|message| {
                matches!(
                    message,
                    Message::StartOpenPicture(..) | Message::StartOpen(..)
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(opened.len(), usize::from(opens), "{opened:?}");
        if opens {
            assert_eq!(matches!(opened[0], Message::StartOpenPicture(..)), press_on);
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "writes nine Retina PNGs to PREV_START_RENDERS"]
fn draw_start_windows() {
    use iced::advanced::renderer::Headless;
    use iced_runtime::user_interface::{Cache, UserInterface};
    let out = PathBuf::from(std::env::var_os("PREV_START_RENDERS").expect("preview directory"));
    std::fs::create_dir_all(&out).unwrap();
    load_fonts();
    let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
        ui::font::TEXT,
        iced::Pixels(ui::font::DEFAULT_SIZE),
        Some("tiny-skia"),
    ))
    .unwrap();
    let now = SystemTime::now();
    let samples = [
        (
            "/Classes/Anatomy Lab/Lab notes — cranial nerves.pdf",
            2,
            Some((188, 244, [151, 87, 63])),
        ),
        (
            "/Pictures/Fieldwork/Coastal survey.png",
            0,
            Some((344, 230, [50, 102, 130])),
        ),
        ("/Documents/Research/Observations from the lab.md", 0, None),
        (
            "/Classes/Biology/Cell structure assignment.pdf",
            1,
            Some((188, 244, [42, 99, 86])),
        ),
        (
            "/Pictures/Lab photos/Lab bench setup.png",
            0,
            Some((320, 244, [117, 125, 77])),
        ),
        ("/Documents/Reference/Field notebook.md", 0, None),
        (
            "/Classes/Physics/Lab reference.pdf",
            1,
            Some((188, 244, [54, 87, 132])),
        ),
    ];
    let mut previews = Previews::default();
    let recent: Vec<_> = samples
        .into_iter()
        .enumerate()
        .map(|(index, (path, pages, art))| {
            let path = PathBuf::from(path);
            let preview = art.map(|(width, height, band)| {
                let key = preview::Key::at(&path);
                let art = if pages == 0 {
                    ::image::RgbaImage::from_fn(width, height, |x, y| {
                        let hill = ((x as f64 / 51.0).sin() * 28.0 + 135.0) as u32;
                        let wave = ((x as f64 / 39.0).cos() * 18.0 + 177.0) as u32;
                        let [r, g, b] = if y > wave {
                            [39, 94, 108]
                        } else if y > hill {
                            band
                        } else {
                            [204, 217, 222]
                        };
                        ::image::Rgba([r, g, b, 255])
                    })
                } else {
                    sample_picture(width, height, band)
                };
                let _ = previews.want([key.clone()]);
                let _ = previews.made(
                    key.clone(),
                    Some(key.clone()),
                    preview::Made::Picture(
                        image::Handle::from_rgba(width, height, art.into_raw()),
                        None,
                        pages,
                    ),
                    true,
                );
                key
            });
            RecentFile {
                path,
                preview,
                modified: Some(now - std::time::Duration::from_secs(index as u64 * 86_400)),
            }
        })
        .collect();
    let windows = BTreeMap::new();
    let id = window::Id::unique();
    for (name, dark, empty, view, on, cleared, drop) in [
        (
            "start-recents-grid-light",
            false,
            false,
            StartView::Grid,
            true,
            false,
            false,
        ),
        (
            "start-recents-grid-dark",
            true,
            false,
            StartView::Grid,
            true,
            false,
            false,
        ),
        (
            "start-recents-list-light",
            false,
            false,
            StartView::List,
            true,
            false,
            false,
        ),
        (
            "start-recents-list-dark",
            true,
            false,
            StartView::List,
            true,
            false,
            false,
        ),
        (
            "start-recents-previews-off-light",
            false,
            false,
            StartView::Grid,
            false,
            false,
            false,
        ),
        (
            "start-empty-light",
            false,
            true,
            StartView::Grid,
            true,
            false,
            false,
        ),
        (
            "start-empty-dark",
            true,
            true,
            StartView::Grid,
            true,
            false,
            false,
        ),
        (
            "start-cleared-light",
            false,
            true,
            StartView::Grid,
            true,
            true,
            false,
        ),
        (
            "start-drop-ring-dark",
            true,
            true,
            StartView::Grid,
            true,
            false,
            true,
        ),
    ] {
        let size = window_size(usize::from(!empty || cleared));
        let start = Start {
            query: if view == StartView::List {
                "lab".into()
            } else {
                String::new()
            },
            cleared_here: cleared,
            ..Start::default()
        };
        let body = iced::widget::column![
            container(space())
                .width(Fill)
                .height(32)
                .style(ui::reading::paper),
            visuals::page(
                id,
                if empty { &[] } else { &recent },
                Pictures::new(&previews, &windows, on),
                &start,
                view,
                32.0,
                false
            ),
        ];
        let view: Element<'_, Message> = if drop {
            stack![body, drop_ring(true)].into()
        } else {
            body.into()
        };
        let mut ui = UserInterface::build(view, size, Cache::default(), &mut renderer);
        if !empty {
            let mut op = iced::advanced::widget::operation::focusable::focus(start.search.clone());
            ui.operate(&renderer, &mut op);
        }
        let theme = ui::scheme::theme(
            "Cove Start".into(),
            Color::from_rgb8(184, 87, 59),
            dark,
            true,
        );
        ui.draw(
            &mut renderer,
            &theme,
            &Default::default(),
            iced::mouse::Cursor::Unavailable,
        );
        let px = Size::new((size.width * 2.0) as u32, (size.height * 2.0) as u32);
        let rgba = renderer.screenshot(px, 2.0, theme.palette().background);
        ::image::RgbaImage::from_raw(px.width, px.height, rgba)
            .unwrap()
            .save(out.join(format!("{name}.png")))
            .unwrap();
    }
}
