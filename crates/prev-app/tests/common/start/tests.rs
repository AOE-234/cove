use super::*;
use iced::widget::image;

fn files(paths: &[&str]) -> Vec<RecentFile> {
    paths
        .iter()
        .map(|path| RecentFile::at(PathBuf::from(path)))
        .collect()
}

fn leading_ellipsis_one_by_one(path: &str, width: f32, style: Type) -> String {
    if fits(path, width, style) {
        return path.to_owned();
    }
    let parts: Vec<&str> = path.split('\\').collect();
    for start in 1..parts.len() {
        let shortened = format!("{ELLIPSIS}\\{}", parts[start..].join("\\"));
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
    kept(most_that_fit(graphemes.len(), |c| fits(&kept(c), width, style)).unwrap_or(0))
}

#[test]
fn name_and_folder_shortening_and_extensions() {
    prev_test_kit::load_test_fonts();
    for name in ["Week 4.pdf", "notes", "Café crème.md"] {
        assert_eq!(middle_ellipsis(name, 400.0, Type::TitleSmall), name);
        assert_eq!(leading_ellipsis(name, 400.0, Type::BodySmall), name);
    }

    let long = "Biological, Geological, and Hydrological Aspects of Coastal Sedimentation.pdf";
    for width in [360.0, 240.0, 120.0] {
        let short = middle_ellipsis(long, width, Type::TitleSmall);
        assert!(
            ui::font::measure(&short, Type::TitleSmall) <= width,
            "{short}"
        );
        assert!(
            short.starts_with("Bio") && short.ends_with("tion.pdf"),
            "{short}"
        );
        assert_eq!(short.matches(ELLIPSIS).count(), 1, "{short}");
        assert!(!short.contains(" …") && !short.contains("… "), "{short}");
    }
    let tiny = middle_ellipsis(long, 30.0, Type::TitleSmall);
    assert!(
        tiny.ends_with(ELLIPSIS) && ui::font::measure(&tiny, Type::TitleSmall) <= 30.0,
        "{tiny}"
    );

    let folder = r"~\Desktop\Shared Teaching Docs\GEOG 210 - Coastal Geography and Tides\Station Survey Data Files\Week 4";
    let short = leading_ellipsis(folder, 260.0, Type::BodySmall);
    assert!(
        ui::font::measure(&short, Type::BodySmall) <= 260.0,
        "{short}"
    );
    assert!(
        short.starts_with(r"…\") && short.ends_with(r"\Station Survey Data Files\Week 4"),
        "{short}"
    );
    let narrow = leading_ellipsis(r"~\A very long folder name indeed", 80.0, Type::BodySmall);
    assert!(
        narrow.starts_with(ELLIPSIS) && narrow.ends_with("indeed"),
        "{narrow}"
    );
    assert!(
        ui::font::measure(&narrow, Type::BodySmall) <= 80.0,
        "{narrow}"
    );

    // Grapheme-safe shortening across combining marks, flags and CJK
    let intl = "Re\u{301}sume\u{301} 🇨🇦 日本語のファイル名がとても長い.pdf";
    let graphemes: Vec<&str> = intl.graphemes(true).collect();
    for width in (20..200).step_by(7) {
        let w = width as f32;
        for piece in middle_ellipsis(intl, w, Type::TitleSmall).split(ELLIPSIS) {
            assert!(piece.graphemes(true).all(|g| graphemes.contains(&g)));
        }
        let dir_short = leading_ellipsis(&format!(r"~\{intl}"), w, Type::BodySmall);
        assert!(
            dir_short
                .trim_start_matches(ELLIPSIS)
                .graphemes(true)
                .all(|g| ["\\", "~"].contains(&g) || graphemes.contains(&g))
        );
    }

    for (input, stem, ext) in [
        ("paper.pdf", "paper", ".pdf"),
        ("archive.tar.gz", "archive.tar", ".gz"),
        (".profile", ".profile", ""),
        ("Notes v2. Final draft", "Notes v2. Final draft", ""),
        ("untitled", "untitled", ""),
    ] {
        assert_eq!(split_extension(input), (stem, ext));
    }

    // Binary-search folder shortening matches one-by-one and scales to 400 depth
    let last = "… › Classwork";
    assert_eq!(
        leading_ellipsis(
            "A long outer teaching folder › Classwork",
            ui::font::measure(last, Type::BodySmall) + 1.,
            Type::BodySmall
        ),
        last
    );
    for path in [
        folder,
        r"\\Files\Shared\Teaching\2026\Fall\Section 3\Grades",
        r"~\a\b\c\d\e\f\g\h\i\j\k\l\m\n\o\p",
        r"~\Documents",
        r"~\A very long folder name indeed",
    ] {
        for width in (20..400).step_by(13) {
            assert_eq!(
                leading_ellipsis(path, width as f32, Type::BodySmall),
                leading_ellipsis_one_by_one(path, width as f32, Type::BodySmall),
                "{path} at {width}"
            );
        }
    }
    let deep = format!(r"{}\Final folder", vec!["a"; 400].join("\\"));
    let _ = leading_ellipsis(r"~\x\y", 10.0, Type::BodySmall);
    let started = std::time::Instant::now();
    let short_deep = leading_ellipsis(&deep, 260.0, Type::BodySmall);
    assert!(short_deep.starts_with(r"…\a\") && short_deep.ends_with(r"\a\Final folder"));
    assert!(ui::font::measure(&short_deep, Type::BodySmall) <= 260.0);
    assert_eq!(
        short_deep,
        leading_ellipsis_one_by_one(&deep, 260.0, Type::BodySmall)
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
}

#[test]
fn search_matching_accents_and_svg_photo_filtering() {
    let (name, folder) = ("Week 4 Field Guide.pdf", "~/Desktop/Coastal Geography");
    for (q, n, f, ok) in [
        ("", name, folder, true),
        ("field", name, folder, true),
        ("FIELD guide", name, folder, true),
        ("  week   coast ", name, folder, true),
        ("week geology", name, folder, false),
        ("ÉTÉ", "été.png", "~", true),
        ("R\u{e9}sum\u{e9}", "Re\u{301}sume\u{301}.pdf", "~", true),
        ("Re\u{301}sume\u{301}", "R\u{e9}sum\u{e9}.pdf", "~", true),
        ("caf\u{e9}", "notes.md", "~/Cafe\u{301} cr\u{e8}me", true),
        ("R\u{c9}SUM\u{c9}", "Re\u{301}sume\u{301}.pdf", "~", true),
        ("resume", "R\u{e9}sum\u{e9}.pdf", "~", false),
    ] {
        let recent = [RecentFile::at(PathBuf::from(f).join(n))];
        assert_eq!(
            found(&recent, q, Kind::All).next().is_some(),
            ok,
            "query={q:?} name={n:?} folder={f:?}"
        );
    }
    let recent = files(&["/a/Survey.pdf", "/b/Notes.md", "/survey/photo.png"]);
    let names = |q| {
        found(&recent, q, Kind::All)
            .map(|f| f.name())
            .collect::<Vec<_>>()
    };
    assert_eq!(names("survey"), ["Survey.pdf", "photo.png"]);
    assert_eq!(names("md"), ["Notes.md"]);
    assert!(names("zebra").is_empty());

    let media = files(&[
        "/class/Coastal Transect Diagram.svg",
        "/class/Badge.SVGZ",
        "/class/Bench photo.jpg",
        "/class/Week 4.pdf",
    ]);
    for file in &media[..2] {
        assert_eq!(Kind::of(&file.path), Kind::Photo);
        assert_eq!(Kind::of(&file.path).name_of(&file.path), "SVG");
        assert!(is_svg(&file.path) && preview::worth_trying(&file.path, 40_000));
    }
    assert_eq!(Kind::Photo.name_of(&media[2].path), "Photo");
    assert!(!preview::worth_trying(
        &media[0].path,
        preview::MOST_SVG_BYTES + 1
    ));
    let photos: Vec<_> = found(&media, "", Kind::Photo)
        .map(|f| f.path.clone())
        .collect();
    assert_eq!(
        photos,
        media[..3]
            .iter()
            .map(|f| f.path.clone())
            .collect::<Vec<_>>()
    );
}

#[test]
fn start_layout_visible_previews_selection_and_arrow_movement() {
    assert_eq!(WINDOW_SIZE, Size::new(1100.0, 760.0));
    assert_eq!(
        (min_size(0), min_size(9)),
        (Size::new(540.0, 460.0), Size::new(600.0, 500.0))
    );
    for (width, columns, tile) in [(600.0, 2, 252.0), (780.0, 3, 220.0), (1100.0, 4, 239.0)] {
        let layout = Layout::new(StartView::Grid, width);
        assert_eq!((layout.columns, layout.width), (columns, tile));
    }

    // Enter targets same path after refresh or does nothing
    let start = Start {
        query: "grade".into(),
        kind: Kind::Pdf,
        selected: Some("/work/B grade.pdf".into()),
        ..Start::default()
    };
    let b = Path::new("/work/B grade.pdf");
    let graded = files(&[
        "/work/New grade.pdf",
        "/work/A grade.pdf",
        "/work/B grade.pdf",
    ]);
    assert!(still_selected(&graded, &start, "grade", Kind::Pdf, b));
    assert!(!still_selected(&graded[..2], &start, "grade", Kind::Pdf, b));
    assert!(!still_selected(&graded, &start, "new", Kind::Pdf, b));
    assert!(!still_selected(&graded, &start, "grade", Kind::All, b));
    assert!(!still_selected(
        &graded,
        &Start::default(),
        "grade",
        Kind::Pdf,
        b
    ));

    // Previews requested only for visible rows
    let recent: Vec<_> = (0..24)
        .map(|i| {
            let path = PathBuf::from(format!("/{i}.pdf"));
            RecentFile {
                preview: Some(preview::Key::at(&path)),
                ..RecentFile::at(path)
            }
        })
        .collect();
    let id = window::Id::unique();
    let mut s = Start::default();
    let wanted = |s: &Start, v| -> Vec<_> {
        wanted_previews(&recent, &rows_of(id, s, 780.0, v), &Default::default())
            .into_iter()
            .map(|k| k.path)
            .collect()
    };
    let paths =
        |r: std::ops::Range<usize>| recent[r].iter().map(|f| f.path.clone()).collect::<Vec<_>>();
    assert!(wanted(&s, StartView::Grid).is_empty());
    s.viewport = 300.0;
    assert_eq!(wanted(&s, StartView::Grid), paths(0..6));
    s.scrolled = 240.0;
    assert_eq!(wanted(&s, StartView::Grid), paths(3..9));
    s.scrolled = 40_000.0;
    assert_eq!(wanted(&s, StartView::Grid), paths(18..24));
    s.scrolled = 0.0;
    s.viewport = 120.0;
    assert_eq!(wanted(&s, StartView::List), paths(0..2));
    s.query = "13.pdf".into();
    assert_eq!(wanted(&s, StartView::Grid), paths(13..14));

    // Arrow movement reveals selected path & clamps short row
    let five = files(&["/1.pdf", "/2.pdf", "/3.pdf", "/4.pdf", "/5.pdf"]);
    let moving = Start {
        selected: Some("/3.pdf".into()),
        viewport: 300.0,
        ..Start::default()
    };
    let (next, offset) = moving
        .movement(&five, StartView::Grid, 780.0, Move::Down)
        .unwrap();
    assert!(next == Path::new("/5.pdf") && offset > 0.0);
    assert_eq!(
        moving
            .movement(&five, StartView::List, 780.0, Move::Down)
            .unwrap()
            .0,
        Path::new("/4.pdf")
    );

    // Unpicking with Ctrl keeps Enter on a ringed file
    let four = files(&["/a/One.pdf", "/a/Two.pdf", "/a/Three.pdf", "/a/Four.pdf"]);
    let mut picked = Start::default();
    for name in ["/a/One.pdf", "/a/Two.pdf", "/a/Three.pdf", "/a/Two.pdf"] {
        picked.pick(&four, Path::new(name), Pick::Toggle);
    }
    assert_eq!(
        picked.picked,
        [PathBuf::from("/a/One.pdf"), PathBuf::from("/a/Three.pdf")]
    );
    assert_eq!(picked.selected, Some(PathBuf::from("/a/Three.pdf")));
    for name in ["/a/One.pdf", "/a/Three.pdf"] {
        picked.pick(&four, Path::new(name), Pick::Toggle);
    }
    assert!(picked.picked.is_empty() && picked.selected == Some(PathBuf::from("/a/Three.pdf")));
}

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
        preview: Some(key.clone()),
        ..RecentFile::at(path)
    }];
    let mut previews = Previews::default();
    previews.insert(
        key,
        Some(preview::Picture {
            handle: image::Handle::from_rgba(1, 1, vec![11, 0, 0, 255]),
            pages: 1,
        }),
    );
    let (start, open) = (Start::default(), Default::default());
    let left = iced::mouse::Button::Left;
    let cursor = iced::mouse::Cursor::Available(iced::Point::new(160.0, 170.0));
    for (press_on, release_on, opens) in [
        (true, false, false),
        (true, true, true),
        (false, false, true),
    ] {
        let (mut cache, mut messages) = (Cache::default(), Vec::new());
        for (on, ev) in [
            (press_on, iced::mouse::Event::ButtonPressed(left)),
            (release_on, iced::mouse::Event::ButtonReleased(left)),
        ] {
            let view = visuals::page(
                id,
                &recent,
                Pictures::new(&previews, &open, on),
                &start,
                StartView::Grid,
                false,
                keyboard::Modifiers::empty(),
            );
            let mut ui = UserInterface::build(view, WINDOW_SIZE, cache, &mut renderer);
            ui.draw(&mut renderer, &Theme::Light, &Default::default(), cursor);
            let _ = ui.update(
                &[iced::Event::Mouse(ev)],
                cursor,
                &mut renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
            cache = ui.into_cache();
        }
        let opened: Vec<_> = messages
            .into_iter()
            .filter(|m| matches!(m, Message::StartOpen(..)))
            .collect();
        assert_eq!(opened.len(), usize::from(opens), "{opened:?}");
        if opens {
            assert!(
                matches!(&opened[0], Message::StartOpen(origin, p) if *origin == id && p == &recent[0].path)
            );
        }
    }
}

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
                let drawn = over(picked_outline(&theme), page);
                for (beside, against) in [("the page", page), ("the picked fill", fill)] {
                    let ratio = ui::scheme::contrast_ratio(drawn, against);
                    assert!(
                        ratio >= 3.0,
                        "seed {seed:?} dark={dark} cove={cove} on {beside}: {ratio:.2}:1"
                    );
                }
            }
        }
    }
}

#[test]
fn a_recent_file_shows_its_drive_when_that_is_all_that_tells_it_apart() {
    let shown = |path: &str| RecentFile::at(PathBuf::from(path)).folder();
    assert_eq!(shown(r"E:\essay.pdf"), "E:");
    assert_eq!(shown(r"E:\Grades\essay.pdf"), "E: › Grades");
    assert_eq!(shown(r"F:\Grades\essay.pdf"), "F: › Grades");
    assert_eq!(shown(r"E:\2026\Grades\Week 1\essay.pdf"), "Grades › Week 1");
    let shared = shown(r"\\server\class\Grades\essay.pdf");
    assert_eq!(shared, r"server\class › Grades");
}
