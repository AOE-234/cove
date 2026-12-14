use super::*;
use iced::widget::image;

fn load_fonts() {
    super::super::place_tests::load_test_fonts();
}

#[test]
fn names_that_fit_stay_whole() {
    load_fonts();
    for name in ["Week 4.pdf", "notes", "Café crème.md"] {
        assert_eq!(middle_ellipsis(name, 400.0, Type::TitleSmall), name);
        assert_eq!(leading_ellipsis(name, 400.0, Type::BodySmall), name);
    }
}

#[test]
fn long_names_lose_their_middle_and_keep_their_extension() {
    load_fonts();
    let name = "Biological, Geological, and Hydrological Aspects of Coastal Sedimentation.pdf";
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
    let folder = "~/Desktop/Shared Teaching Docs/GEOG 210 - Coastal Geography and Tides/Station Survey Data Files/Week 4";
    let short = leading_ellipsis(folder, 260.0, Type::BodySmall);
    assert!(
        ui::font::measure(&short, Type::BodySmall) <= 260.0,
        "{short}"
    );
    assert!(short.starts_with("…/"), "{short}");
    assert!(
        short.ends_with("/Station Survey Data Files/Week 4"),
        "{short}"
    );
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
        "Week 4 Field Guide.pdf",
        "~/Desktop/Coastal Geography",
    );
    assert!(matches("", name, folder));
    assert!(matches("field", name, folder));
    assert!(matches("FIELD guide", name, folder));
    assert!(matches("  week   coast ", name, folder));
    assert!(!matches("week geology", name, folder));
    assert!(matches("ÉTÉ", "été.png", "~"));
    let recent: Vec<RecentFile> = ["/a/Survey.pdf", "/b/Notes.md", "/survey/photo.png"]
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
    assert_eq!(names("survey"), ["Survey.pdf", "photo.png"]);
    assert_eq!(names("md"), ["Notes.md"]);
    assert!(names("zebra").is_empty());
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
    let last = "… › Classwork";
    assert_eq!(
        leading_ellipsis(
            "A long outer teaching folder › Classwork",
            ui::font::measure(last, Type::BodySmall) + 1.,
            Type::BodySmall,
        ),
        last
    );
    let home = "~/Desktop/Shared Teaching Docs/GEOG 210 - Coastal Geography and Tides/Station Survey Data Files/Week 4";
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
    // Premium pass C (C5): Start opens at 1100 by 760 points, at most 80%
    // of the screen, whatever the count of recent files.
    assert_eq!(window_size(0), Size::new(1100.0, 760.0));
    assert_eq!(window_size(9), Size::new(1100.0, 760.0));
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
                keyboard::Modifiers::empty(),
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

/// Start names an SVG "SVG" (not "Photo") in Grid and List, still lists it
/// under the Photos filter, and asks the helper for its picture.
#[test]
fn svgs_are_named_svg_listed_with_photos_and_previewed() {
    let recent = files(&[
        "/class/Metabolic Pathway Diagram.svg",
        "/class/Badge.SVGZ",
        "/class/Bench photo.jpg",
        "/class/Week 4.pdf",
    ]);
    for file in &recent[..2] {
        assert_eq!(Kind::of(&file.path), Kind::Photo);
        assert_eq!(Kind::of(&file.path).name_of(&file.path), "SVG");
        assert!(is_svg(&file.path));
        assert!(preview::worth_trying(&file.path, 40_000));
    }
    assert_eq!(Kind::Photo.name_of(&recent[2].path), "Photo");
    assert!(!preview::worth_trying(
        &recent[0].path,
        prev::preview_helper::MOST_SVG_BYTES + 1
    ));
    let photos: Vec<_> = found(&recent, "", Kind::Photo)
        .map(|file| file.path.clone())
        .collect();
    assert_eq!(
        photos,
        [
            recent[0].path.clone(),
            recent[1].path.clone(),
            recent[2].path.clone()
        ]
    );
}

/// Wish 177: the List view's outline on a picked or chosen row stands out
/// at 3:1 or better from both colours it borders, the page and the row's
/// picked fill, in Cove's colours light and dark, the
/// system colours and custom accents, including pale ones.
#[test]
fn the_list_outline_on_picked_rows_reaches_three_to_one() {
    use super::visuals::{over, picked_outline};
    let seeds = [
        ui::scheme::COVE_SEED,
        iced::Color::from_rgb8(0xff, 0xcc, 0x00),
        iced::Color::from_rgb8(0x34, 0xc7, 0x59),
        iced::Color::from_rgb8(0x00, 0x7a, 0xff),
        iced::Color::from_rgb8(0xff, 0x2d, 0x55),
        iced::Color::from_rgb8(0x8e, 0x8e, 0x93),
        iced::Color::from_rgb8(0xff, 0x95, 0x00),
        iced::Color::from_rgb8(0xf2, 0xf2, 0xf2),
    ];
    for seed in seeds {
        for dark in [false, true] {
            for cove in [true, false] {
                let theme = ui::scheme::theme("Test".into(), seed, dark, cove);
                let page = ui::Scheme::of(&theme).surface;
                let fill = over(prev::ui::reading::tool_sel_fill(&theme), page);
                // The row's border is drawn outside its fill, over the
                // page, so on screen it is the outline laid over the page
                // (the 23e33922 check measured exactly that: 178, 106, 84
                // beside the fill's 60, 56, 52 in dark Cove colours).
                let drawn = over(picked_outline(&theme), page);
                for (beside, against) in [("the page", page), ("the picked fill", fill)] {
                    let ratio = ui::scheme::contrast_ratio(drawn, against);
                    assert!(
                        ratio >= 3.0,
                        "seed {seed:?} dark {dark} cove {cove}: outline on {beside} {ratio:.2}:1"
                    );
                }
            }
        }
    }
}

/// Wish 177: ⌘-clicking a picked file to unpick it, with others still
/// picked, moves the cursor to the last file still picked, so Return opens
/// a file that shows the ring; with nothing left picked, the file stays
/// the cursor and shows the ring as the one Return opens.
#[test]
fn unpicking_one_of_several_leaves_return_on_a_ringed_file() {
    let recent = files(&["/a/One.pdf", "/a/Two.pdf", "/a/Three.pdf", "/a/Four.pdf"]);
    let mut start = Start::default();
    for name in ["/a/One.pdf", "/a/Two.pdf", "/a/Three.pdf"] {
        start.pick(&recent, Path::new(name), Pick::Toggle);
    }
    start.pick(&recent, Path::new("/a/Two.pdf"), Pick::Toggle);
    assert_eq!(
        start.picked,
        [PathBuf::from("/a/One.pdf"), PathBuf::from("/a/Three.pdf")]
    );
    let selected = start.selected.clone().expect("a file Return opens");
    assert!(
        start.picked.contains(&selected),
        "Return opens {selected:?}, which shows no ring"
    );
    assert_eq!(selected, PathBuf::from("/a/Three.pdf"));

    // Unpicking the rest: the last one unpicked is what Return opens, and
    // with nothing picked the file Return opens shows the ring.
    start.pick(&recent, Path::new("/a/One.pdf"), Pick::Toggle);
    start.pick(&recent, Path::new("/a/Three.pdf"), Pick::Toggle);
    assert!(start.picked.is_empty());
    assert_eq!(start.selected, Some(PathBuf::from("/a/Three.pdf")));
}
