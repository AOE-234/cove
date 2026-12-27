use super::*;
use iced::advanced::graphics::text::cosmic_text;

const SHORT: &str = "Coastal survey.pdf";
const LONG: &str = "Daniel P. Whitby, Marion T. Ashe, Harold A. Quill - Thorne Principles of Coastal Geology, Eighth Edition.pdf";

use customize::FullLayout;

const HIDE_FIRST: [Glyph; 11] = [
    Glyph::Split,
    Glyph::Assistant,
    Glyph::Share,
    Glyph::Info,
    Glyph::Page,
    Glyph::Rotate,
    Glyph::Width,
    Glyph::Pen,
    Glyph::Back,
    Glyph::Forward,
    Glyph::Sidebar,
];

impl OrdinaryBar {
    /// The bar as drawn for a name whose ink fills its box.
    pub(super) fn fit(
        width: f32,
        fullscreen: bool,
        scale: BarScale,
        natural: f32,
        title_floor: f32,
        layout: &Layout,
    ) -> Self {
        Self::fit_zoom(
            width,
            fullscreen,
            scale,
            natural,
            title_floor,
            layout,
            false,
        )
    }

    /// As [`Self::fit`], with the zoom pair allowed.
    pub(super) fn fit_zoom(
        width: f32,
        fullscreen: bool,
        scale: BarScale,
        natural: f32,
        title_floor: f32,
        layout: &Layout,
        zoom: bool,
    ) -> Self {
        Self::fit_search(
            width,
            fullscreen,
            scale,
            natural,
            title_floor,
            layout,
            zoom,
            None,
        )
    }

    /// As [`Self::fit_zoom`], with a search typed in the field.
    #[expect(
        clippy::too_many_arguments,
        reason = "Compare search fit with the title and visible control widths"
    )]
    pub(super) fn fit_search(
        width: f32,
        fullscreen: bool,
        scale: BarScale,
        natural: f32,
        title_floor: f32,
        layout: &Layout,
        zoom: bool,
        searching: Option<SearchSizes>,
    ) -> Self {
        let fit = Self::fit_with_priority(
            BarRoom::new(width, fullscreen, scale, natural, title_floor),
            layout,
            &[],
            zoom,
            searching,
        );
        let start = fit.name_start(layout, scale);
        let ink = (0., fit.title_width);
        fit.even(ink, start)
    }
}

pub(super) fn fit_layout(
    width: f32,
    name: &str,
    natural: f32,
    scale: BarScale,
    layout: &FullLayout,
    keep: &[Item],
) -> Option<OrdinaryBar> {
    let room = BarRoom::new(width, true, scale, natural, 0.);
    if !room.can_expand() {
        return None;
    }
    OrdinaryBar::expanded(room, layout, keep, None, |title| {
        let size = name_size(scale);
        let right = if natural > title && !name.is_empty() {
            name_width(&fit_text(name, size, title), size).min(title)
        } else {
            title
        };
        (0., right)
    })
}

fn spacing(width: f32, natural: f32, scale: BarScale) -> Option<fullscreen::Spacing> {
    fullscreen::spacing_with_search(
        width,
        natural,
        scale,
        &FullLayout::standard(),
        &[],
        SEARCH_CAP,
    )
}

fn load_fonts() {
    for file in ui::reading::fonts() {
        iced::advanced::graphics::text::font_system()
            .write()
            .unwrap()
            .load_font(file);
    }
}

fn floor(scale: BarScale) -> f32 {
    PageLine::new("Page", "1", "of 12", scale).width.ceil()
}

fn windowed_row(width: f32, natural: f32, floor: f32) -> OrdinaryBar {
    OrdinaryBar::fit(
        width,
        false,
        BarScale::Windowed,
        natural,
        floor,
        &Layout::standard(),
    )
}

fn assert_even(row: &OrdinaryBar, at: &str) {
    let half = row.gap / 2.;
    let icon = if row.compact { half } else { 0. };
    let spaces = [
        half + row.left_to_title,
        row.between + icon,
        icon + row.remaining - row.between + half,
    ];
    let (low, high) = spaces
        .iter()
        .fold((f32::INFINITY, 0_f32), |(l, h), &s| (l.min(s), h.max(s)));
    assert!(high - low <= 0.75, "{at}: spaces {spaces:?}");
}

fn full_screen_row(
    width: f32,
    name: &str,
    natural: f32,
    scale: BarScale,
    laser: bool,
) -> (OrdinaryBar, customize::Zones) {
    let mut layout = customize::FullLayout::standard();
    let keep: &[Item] = if laser { &[Item::Laser] } else { &[] };
    if laser {
        fullscreen::insert_right_before_mark_up(&mut layout, Item::Laser);
    }
    let fit = fit_layout(width, name, natural, scale, &layout, keep).unwrap();
    let zones = place_zones(&fit, &layout, scale);
    (fit, zones)
}

#[test]
fn scanned_search_status_and_file_name_elision_and_font() {
    use iced::advanced::text::{self, Paragraph as _};

    // D1: scanned-page status names the page being read before matches exist.
    let mut search = crate::pdf::viewer::SearchState::default();
    search.query = "enzyme".into();
    search.ocr_scanning = Some((3, 12));
    let status = search_status(&search);
    assert_eq!(status, "Searching page 3 of 12…");
    assert!(!status.contains("pages") && status.matches('…').count() == 1);
    search.matches = [(0, Default::default()), (1, Default::default())].into();
    search.current = Some(0);
    assert_eq!(search_status(&search), "1 of 2+");
    search.ocr_scanning = None;
    search.finished = true;
    assert_eq!(search_status(&search), "1 of 2");

    // Long names keep first/last graphemes, PDF extension, and Roboto Flex Semibold ellipsis.
    load_fonts();
    let font = semibold();
    for room in [59., 84., 100., 200., 240., 320.] {
        let shown = fit_text(LONG, 12.5, room);
        let (start, end) = shown.split_once('…').unwrap();
        assert!(LONG.starts_with(start) && LONG.ends_with(end));
        assert!(!start.is_empty() || name_width("D…n.pdf", 12.5) > room);
        assert!(end.ends_with("n.pdf") && measure(&shown, 12.5, font) <= room);
        if name_width("D…ion.pdf", 12.5) <= room {
            assert!(end.ends_with("ion.pdf"));
        }
        if room >= 200. {
            assert!(end.ends_with("Edition.pdf"));
        }
    }
    let emoji = "👩‍🏫é assignments from the spring semester.PDF";
    assert!(
        fit_text(emoji, 12.5, 100.).starts_with("👩‍🏫")
            && fit_text(emoji, 12.5, 100.).ends_with(".PDF")
    );
    assert!(fit_text(emoji, 12.5, 112.).starts_with("👩‍🏫é"));
    assert_eq!(fit_text(emoji, 12.5, 950.), emoji);
    assert_eq!(fit_text(emoji, 12.5, 0.), "");

    // Semibold face + ordinary ellipsis from Roboto Flex 600.
    let size = name_size(BarScale::Windowed);
    {
        let mut system = iced::advanced::graphics::text::font_system()
            .write()
            .unwrap();
        let db = system.raw().db();
        let query = cosmic_text::fontdb::Query {
            families: &[cosmic_text::fontdb::Family::Name("Roboto Flex")],
            weight: cosmic_text::fontdb::Weight(600),
            ..Default::default()
        };
        assert_eq!(
            db.face(db.query(&query).expect("semibold face"))
                .unwrap()
                .weight,
            cosmic_text::fontdb::Weight(600)
        );
    }
    assert!(measure(SHORT, size, font) > measure(SHORT, size, ui::font::TEXT) + 3.);
    let fl = floor(BarScale::Windowed);
    for name in [SHORT, LONG] {
        let natural = name_width(name, size).ceil().max(fl);
        for width in [613., 712., 900., 1512., 1728.] {
            let row = windowed_row(width, natural, fl);
            let shown = fit_text(name, size, row.title_width);
            assert!(
                measure(&shown, size, font) <= row.title_width && shown.ends_with(".pdf"),
                "{name} at {width}"
            );
            assert_eq!(shown == name, natural <= row.title_width);
            if natural > row.title_width {
                assert!(shown.contains('…'));
            }
        }
    }
    let shown = fit_text("Week 4 Field Guide for the Spring Semester.pdf", size, 110.);
    assert!(
        shown.contains('\u{2026}') && !shown.contains("..."),
        "{shown}"
    );
    let paragraph = iced::advanced::graphics::text::Paragraph::with_text(text::Text {
        content: shown.as_str(),
        bounds: iced::Size::INFINITE,
        size: iced::Pixels(size),
        line_height: Default::default(),
        font,
        align_x: Default::default(),
        align_y: iced::alignment::Vertical::Top,
        shaping: text::Shaping::Advanced,
        wrapping: text::Wrapping::None,
    });
    let mut system = iced::advanced::graphics::text::font_system()
        .write()
        .unwrap();
    let db = system.raw().db();
    for glyph in paragraph.buffer().layout_runs().flat_map(|r| r.glyphs) {
        let face = db.face(glyph.font_id).unwrap();
        assert_eq!(face.weight, cosmic_text::fontdb::Weight(600), "{shown}");
        assert!(face.families.iter().any(|(n, _)| n == "Roboto Flex"));
    }
}

#[test]
fn rendered_buttons_match_drop_geometry() {
    use crate::pdf::window::tests::open_test_pdf;
    use iced::{Rectangle, Size, advanced::renderer::Headless, advanced::widget::Operation};
    use iced_runtime::user_interface::UserInterface;

    struct Bounds(Vec<(Id, Rectangle)>);
    impl Operation for Bounds {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
            operate(self);
        }
        fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
            if let Some(id) = id {
                self.0.push((id.clone(), bounds));
            }
        }
    }

    load_fonts();
    let (_dir, mut pdf) = open_test_pdf();
    let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
        ui::font::TEXT,
        iced::Pixels(16.),
        Some("tiny-skia"),
    ))
    .unwrap();
    for layout in customize::tests::custom_layouts() {
        pdf.reading_bar = layout;
        for (width, full) in [
            (613., false),
            (889., false),
            (1150., false),
            (1280., false),
            (1512., false),
            (1728., false),
            (1312., true),
            (1512., true),
        ] {
            pdf.set_fullscreen(full);
            let expanded = width >= 1280.;
            pdf.customizing = Some(Customizing::for_target(if expanded {
                customize::TargetBar::FullScreen
            } else {
                customize::TargetBar::Window
            }));
            let viewer = pdf.viewer().unwrap();
            let height = pdf.reading_bar_height();
            let geometry = if expanded {
                assert!(pdf.arrangement_fit(viewer, width).is_none());
                let fit = pdf.arrangement_full_fit(viewer, width).unwrap();
                customize::geometry(width, &fit, &pdf.full_screen_bar, pdf.bar_scale(), height)
            } else {
                assert!(pdf.arrangement_full_fit(viewer, width).is_none());
                let fit = pdf.arrangement_fit(viewer, width).unwrap();
                customize::geometry(width, &fit, &pdf.reading_bar, pdf.bar_scale(), height)
            };
            let mut view = UserInterface::build(
                pdf.toolbar(viewer),
                Size::new(width, height),
                Default::default(),
                &mut renderer,
            );
            let mut measured = Bounds(Vec::new());
            view.operate(&renderer, &mut measured);
            assert_eq!(measured.0.len(), geometry.tools.len());
            for (item, expected) in geometry.tools {
                let id = bar::arranged_tool_id(pdf.ordinary_glyph(viewer, item));
                let actual = measured.0.iter().find(|(key, _)| *key == id).unwrap().1;
                for (a, e) in [
                    (actual.x, expected.x),
                    (actual.y, expected.y),
                    (actual.width, expected.width),
                    (actual.height, expected.height),
                ] {
                    assert!((a - e).abs() <= 0.001, "{width}, {item:?}: {a} vs {e}");
                }
            }
        }
    }
}

#[test]
fn narrowing_and_zoom_pair_and_progressive_tools_are_monotonic() {
    let standard = Layout::standard();
    // 1. Narrowing never widens the name or restores a hidden tool.
    for scale in [BarScale::Windowed, BarScale::Standard] {
        let floors: &[f32] = if scale == BarScale::Windowed {
            &[58., 69., 78., 99.]
        } else {
            &[60., 67., 85.]
        };
        for fullscreen in [false, true] {
            for &fl in floors {
                for natural in [fl, 129., 166., 747.] {
                    let fit = |w| OrdinaryBar::fit(w, fullscreen, scale, natural, fl, &standard);
                    let mut last = fit(320.);
                    for quarter in (1281..=8800).step_by(if natural == 166. { 1 } else { 4 }) {
                        let width = quarter as f32 / 4.;
                        let row = fit(width);
                        assert!(
                            row.title_width + 0.001 >= last.title_width
                                && row.search_width + 0.001 >= last.search_width,
                            "{width}"
                        );
                        assert!(
                            row.hidden.len() <= last.hidden.len()
                                && (last.search_width == 0. || !row.compact)
                        );
                        assert!(!row.hidden.iter().any(|i| i.glyph() == Glyph::More));
                        assert!((0. ..=row.remaining).contains(&row.between));
                        let gaps = place_zones(&row, &standard, scale);
                        let right = gaps
                            .right
                            .last()
                            .map_or(gaps.right_start, |p| p.start + p.width);
                        let end =
                            right + Glyph::More.width_at(scale) + row.gap + row.tail + row.trailing;
                        assert!((end - width).abs() < 0.01, "{end} vs {width}");
                        if width >= 420. && scale == BarScale::Windowed {
                            assert!(
                                row.title_width >= fl && (row.compact || row.search_width >= 90.)
                            );
                        }
                        last = row;
                    }
                }
            }
        }
    }

    // 2. Zoom pair appears once with four equal generous spaces and leaves narrower bars unchanged.
    for (scale_name, scale) in [
        ("windowed", BarScale::Windowed),
        ("standard", BarScale::Standard),
    ] {
        for fullscreen in [false, true] {
            for natural in [69., 129., 166., 240., 747.] {
                let mut first = None;
                for w in 380..=2400 {
                    let width = w as f32;
                    let plain = OrdinaryBar::fit(width, fullscreen, scale, natural, 69., &standard);
                    let row = OrdinaryBar::fit_zoom(
                        width, fullscreen, scale, natural, 69., &standard, true,
                    );
                    let at = format!("{scale_name} full={fullscreen} {natural} at {width}");
                    if row.zoom == 0. {
                        assert!(first.is_none(), "{at}: disappeared after {first:?}");
                        for (a, b) in [
                            (row.title_width, plain.title_width),
                            (row.search_width, plain.search_width),
                            (row.left_to_title, plain.left_to_title),
                            (row.between, plain.between),
                            (row.remaining, plain.remaining),
                        ] {
                            assert!((a - b).abs() < 0.001, "{at}: {a} vs {b}");
                        }
                        assert_eq!(row.hidden, plain.hidden, "{at}");
                        continue;
                    }
                    first.get_or_insert(width);
                    assert!(row.hidden.is_empty() && !row.compact, "{at}");
                    let pair = Glyph::ZoomOut.width_at(scale)
                        + Glyph::ZoomIn.width_at(scale)
                        + 2. * row.gap;
                    assert!(
                        (row.zoom - pair).abs() < 0.001
                            && row.title_width >= plain.title_width.min(NAME_CAP) - 0.01
                            && row.search_width >= SEARCH_CAP - 0.01,
                        "{at}"
                    );
                    let half = row.gap / 2.;
                    let spaces = [
                        half + row.before_zoom + half,
                        half + row.left_to_title,
                        row.between,
                        row.remaining - row.between + half,
                    ];
                    let (low, high) = spaces
                        .iter()
                        .fold((f32::INFINITY, 0_f32), |(l, h), &s| (l.min(s), h.max(s)));
                    assert!(
                        high - low <= 0.75 && low >= ZOOM_SPACE - 0.75,
                        "{at}: {spaces:?}"
                    );
                    let tools: f32 = standard.tools().map(|i| i.width_at(scale) + row.gap).sum();
                    let more = (Glyph::More.width_at(scale) + row.gap)
                        .max(scale.points(component::TOOL_WIDTH));
                    let sum = row.leading
                        + tools
                        + row.before_zoom
                        + row.zoom
                        + row.left_to_title
                        + row.title_width
                        + row.search_width
                        + row.remaining
                        + more
                        + row.trailing;
                    assert!((sum - width).abs() < 0.01, "{at}: {sum}");
                }
                assert!(first.is_some(), "{scale_name} {natural}: never shown");
            }
        }
    }

    // 3. Progressive tools reveal monotonically and never mutate custom layouts.
    for fullscreen in [false, true] {
        for natural in [130., 720.] {
            let scale = BarScale::Windowed;
            let (mut last, mut reveals) = (0, 0);
            for w in 760..=1650 {
                let width = w as f32;
                let mut layout = Layout::standard();
                let fit = progressive_fit(&mut layout, true, |l| {
                    OrdinaryBar::fit_zoom(width, fullscreen, scale, natural, 69., l, true)
                });
                let count =
                    layout.tools().count() - fit.hidden.len() + 2 * usize::from(fit.zoom > 0.);
                assert!(count >= last, "{w}: {last} -> {count}");
                if count > last && last > 0 {
                    reveals += 1;
                    assert!(count - last <= 2);
                }
                last = count;
                assert!(fit.gap <= 29. && fit.title_width >= 69. && fit.search_width >= 90.);
                assert_eq!(
                    layout.location(Item::Undo).is_some(),
                    layout.location(Item::Redo).is_some()
                );
                let zones = place_zones(&fit, &layout, scale);
                let end = zones.right.last().unwrap();
                assert!(
                    (end.start
                        + end.width
                        + Glyph::More.width_at(scale)
                        + fit.gap
                        + fit.tail
                        + fit.trailing
                        - width)
                        .abs()
                        < 0.01
                );
                assert_even(&fit, &format!("{width}"));
            }
            assert!(reveals >= 4);
            let mut wide = Layout::standard();
            progressive_fit(&mut wide, true, |l| {
                OrdinaryBar::fit_zoom(1900., fullscreen, scale, natural, 69., l, true)
            });
            assert_eq!(&wide.left[3..], &customize::FullLayout::DEFAULT_MIDDLE[2..]);
            assert_eq!(wide.right, customize::FullLayout::DEFAULT_RIGHT);
        }
    }
    let mut custom = Layout::standard();
    custom.right.retain(|&i| i != Item::Share);
    let saved = custom.clone();
    progressive_fit(&mut custom, false, |l| {
        OrdinaryBar::fit_zoom(1600., false, BarScale::Windowed, 160., 69., l, true)
    });
    assert_eq!(custom, saved);
}

#[test]
fn smallest_window_split_priority_thresholds_and_green_button_spacing() {
    let scale = BarScale::Windowed;
    let layout = Layout::standard();
    for natural in [129., 166., 747., 69.] {
        let row = OrdinaryBar::fit(420., false, scale, natural, 69., &layout);
        let zones = place_zones(&row, &layout, scale);
        assert!(row.compact && (row.leading, row.trailing, row.gap) == (90.5, 5., 23.));
        // Back and Forward give their room to a name that would otherwise
        // show one letter before the dots. A short name leaves them in place.
        let (hidden, left) = if natural > 89. { (9, 134.) } else { (7, 198.) };
        assert_eq!(
            row.hidden.iter().map(|i| i.glyph()).collect::<Vec<_>>(),
            HIDE_FIRST[1..1 + hidden]
        );
        assert_eq!(row.title_width, NAME_READS.min(natural));
        let left_end = zones.left.last().map(|p| p.start + p.width).unwrap();
        assert!(
            (left_end - left).abs() <= 2.
                && zones.right.is_empty()
                && (zones.right_start - 361.).abs() <= 2.
        );
        assert_even(&row, &format!("420 {natural}"));
    }

    assert_eq!(
        (customize::HIDE_ORDER[0], HIDE_FIRST[0]),
        (Item::Split, Glyph::Split)
    );
    assert_eq!(layout.location(Item::Split), None);
    assert_eq!(
        customize::FullLayout::standard().location(Item::Split),
        None
    );
    let mut with_split = layout.clone();
    with_split.right.push(Item::Split);
    for width in [420., 612., 712.] {
        let fit = |keep: &[Item]| {
            OrdinaryBar::fit_with_priority(
                BarRoom::new(width, false, scale, 150., 69.),
                &with_split,
                keep,
                true,
                None,
            )
        };
        assert_eq!(fit(&[]).hidden.first(), Some(&Item::Split));
        assert!(!fit(&[Item::Split]).hidden.contains(&Item::Split));
    }

    let first_uncompact = (460..=500)
        .find(|&w| !windowed_row(w as f32, 166., 69.).compact)
        .expect("compact search expands near 492 pt");
    assert!(
        (490..=494).contains(&first_uncompact),
        "first_uncompact={first_uncompact}"
    );
    for (width, compact, hidden) in [
        (420., true, 9),
        (430., true, 7),
        (496., false, 7),
        (536., false, 6),
        (576., false, 5),
        (615., false, 4),
        (655., false, 3),
        (697., false, 2),
        (737., false, 1),
        (780., false, 0),
    ] {
        let row = windowed_row(width, 166., 69.);
        assert_eq!(
            (row.compact, row.hidden.len()),
            (compact, hidden),
            "{width}"
        );
        if hidden > 0 {
            assert!(
                row.title_width == NAME_READS && row.search_width == if compact { 0. } else { 90. },
                "{width}"
            );
        } else {
            assert!(
                row.title_width >= NAME_READS && row.search_width >= 90.,
                "{width}"
            );
        }
    }

    for (width, gap) in [
        (613., 23.),
        (712., 23.),
        (900., 23.),
        (1200., 23.),
        (1500., 27.),
        (1512., 27.),
        (1728., 29.),
    ] {
        let row = windowed_row(width, 144., 73.);
        assert_eq!(
            (row.gap, row.leading + row.gap / 2. - GREEN_BUTTON_EDGE),
            (gap, gap),
            "{width}"
        );
    }
    assert_eq!(
        OrdinaryBar::fit(900., true, scale, 144., 73., &layout).leading,
        doc::END
    );
}

#[test]
fn search_name_priority_last_word_elision_and_page_number_spacing() {
    load_fonts();
    let fl = floor(BarScale::Windowed);
    for name in [SHORT, LONG, "a.pdf"] {
        let natural = name_width(name, name_size(BarScale::Windowed))
            .ceil()
            .max(fl);
        let first = natural.min(NAME_READS);
        for w in 420..=1728 {
            let row = windowed_row(w as f32, natural, fl);
            if row.search_width == 0. {
                continue;
            }
            assert!(row.search_width >= SEARCH_MIN, "{w}");
            if row.title_width < first {
                assert!(
                    row.search_width == SEARCH_MIN && row.title_width >= fl,
                    "{name} at {w}"
                );
            }
            if row.search_width < SEARCH_BASIS && row.search_width > SEARCH_MIN {
                assert_eq!(row.title_width, first, "{name} at {w}");
            }
            if row.search_width > SEARCH_BASIS {
                assert!(row.title_width >= natural.min(NAME_CAP), "{name} at {w}");
            }
            if row.title_width < natural.min(NAME_CAP) {
                assert!(row.search_width <= SEARCH_BASIS, "{name} at {w}");
            }
        }
    }

    for (name, tail) in [
        ("Week 4 Field Guide.pdf", "Guide.pdf"),
        (SHORT, "survey.pdf"),
        (LONG, "Edition.pdf"),
        ("Scan_20261204_0001.pdf", "0001.pdf"),
        (
            "👩‍🏫é assignments from the spring semester.PDF",
            "semester.PDF",
        ),
    ] {
        for size in [12.5, 15.] {
            let mut previous = String::new();
            let mut widths = std::collections::HashMap::new();
            for width in 20..=340 {
                let shown = bar::fit_name(name, |c| {
                    *widths
                        .entry(c.to_owned())
                        .or_insert_with(|| name_width(c, size))
                        <= width as f32
                });
                assert!(
                    widths.get(&shown).is_none_or(|&ink| ink <= width as f32),
                    "{shown}"
                );
                if let (Some((head, end)), Some((old_head, old_end))) =
                    (shown.split_once('…'), previous.split_once('…'))
                {
                    assert!(
                        head.starts_with(old_head) && end.ends_with(old_end),
                        "{previous} → {shown}"
                    );
                    if unicode_segmentation::UnicodeSegmentation::graphemes(head, true).count() >= 2
                    {
                        assert_eq!(end, tail);
                    }
                    if !old_head.is_empty() && end != old_end {
                        assert_eq!(old_head, head);
                    }
                }
                previous = shown;
            }
        }
    }
    assert_eq!(fit_text("Week 4 Field Guide.pdf", 15., 89.), "W…uide.pdf");
    assert_eq!(fit_text("Week 4 Field Guide.pdf", 15., 98.), "W…Guide.pdf");

    for scale in [BarScale::Standard, BarScale::Windowed] {
        let (size, font) = (page_size(scale), ui::font::TEXT);
        for number in ["1", "7", "12", "123", "4381", "iv", ""] {
            for after in ["of 12", "of 4381"] {
                let line = PageLine::new("Page", number, after, scale);
                let page_right = ink("Page", size, font).unwrap().1;
                let number_x = measure("Page", size, font) + line.gap_before;
                let (left, right) = ink(number, size, font).unwrap_or((0., 0.));
                let of_left = line.after_x + ink(after, size, font).unwrap().0;
                assert!((number_x + left - page_right - 5.).abs() < 0.01);
                assert!((of_left - (number_x + right) - 5.).abs() < 0.01);
                assert!(line.width >= line.after_x + measure(after, size, font) - 0.01);
            }
        }
    }
}

#[test]
fn full_screen_spacing_evenness_and_width_allocation_tables() {
    load_fonts();
    let scale = BarScale::Windowed;
    let first = (900..1512)
        .find(|&w| spacing(w as f32, NAME_FIRST, scale).is_some())
        .unwrap();
    assert!(first <= 1168, "first={first}");
    assert!(spacing(960., NAME_FIRST, scale).is_none());
    let guide_natural = name_width("Week 4 Field Guide.pdf", name_size(scale)).ceil();
    let at_1312 = spacing(1312., guide_natural, scale).expect("1312 pt");
    assert!(
        at_1312.title_width == guide_natural
            && at_1312.search_width >= SEARCH_CAP
            && at_1312.gap >= 18.
    );

    let textbook = "Coastal Atlas (North Atlantic, Eastern Pacific Shores).pdf";
    for name in [SHORT, LONG, textbook] {
        let natural = name_width(name, name_size(scale)).ceil();
        assert!(spacing((first - 1) as f32, natural, scale).is_none());
        let mut last = spacing(first as f32, natural, scale).unwrap();
        assert!((100. ..101.).contains(&last.title_width));
        for width in first + 1..=2200 {
            let row = spacing(width as f32, natural, scale).unwrap();
            assert!(
                row.title_width >= last.title_width - 0.001
                    && row.title_width <= natural.min(WIDE_NAME_CAP)
            );
            assert!(
                row.search_width >= last.search_width - 0.001
                    && row.search_width <= last.search_width + 1.001
            );
            assert!((16. ..=34.).contains(&row.gap) && row.side + row.gap / 2. >= 22.);
            assert!((SEARCH_CAP..=fullscreen::FULLSCREEN_SEARCH_MAX).contains(&row.search_width));
            if row.title_width < natural.min(WIDE_NAME_CAP) - 0.01 {
                assert!(
                    (row.search_width - SEARCH_CAP).abs() < 0.001 && (row.gap - 16.).abs() < 0.01
                );
            }
            if width >= 1600 && name == textbook {
                for full in [false, true] {
                    let fit = spacing(
                        width as f32 - fullscreen::native_inset(full),
                        natural,
                        scale,
                    )
                    .unwrap();
                    assert!(fit.title_width == natural && fit.search_width > SEARCH_CAP);
                }
            }
            last = row;
        }
        assert_eq!(
            (last.title_width, last.search_width),
            (
                natural.min(WIDE_NAME_CAP),
                fullscreen::FULLSCREEN_SEARCH_MAX
            )
        );
    }
    let short_nat = name_width(SHORT, name_size(scale)).ceil();
    let [at_1512, at_1728, at_2100] =
        [1512., 1728., 2100.].map(|w| spacing(w, short_nat, scale).unwrap());
    assert!(
        at_1512.search_width > SEARCH_CAP
            && at_1728.search_width >= at_1512.search_width
            && at_1728.search_width <= fullscreen::FULLSCREEN_SEARCH_MAX
    );
    assert!(
        at_2100.search_width == fullscreen::FULLSCREEN_SEARCH_MAX
            && at_2100.side + at_2100.gap / 2. > 65.
    );

    // Full-screen equal ink-to-ink spaces and Laser placement on the right.
    for width in [1312., 1512., 1728., 1920., 2560.] {
        for name in [SHORT, "Week 4 Field Guide.pdf", LONG] {
            let natural = name_width(name, name_size(scale)).ceil().max(floor(scale));
            for laser in [false, true] {
                let (fit, zones) = full_screen_row(width, name, natural, scale, laser);
                let at = format!("{width} {name} laser {laser}");
                let middle_end = zones.middle.last().map(|p| p.start + p.width).unwrap();
                let left = zones.name_start - (middle_end - fit.gap / 2.);
                let size = name_size(scale);
                let ink = if natural > fit.title_width {
                    name_width(&fit_text(name, size, fit.title_width), size)
                } else {
                    fit.title_width
                };
                let between = zones.search_start - zones.name_start - ink;
                let right =
                    zones.right_start + fit.gap / 2. - (zones.search_start + fit.search_width);
                assert!(
                    (left - between).abs() < 0.01
                        && (right - between).abs() < 0.01
                        && between >= NAME_SPACE,
                    "{at}"
                );
                if width <= 1728. {
                    assert!(
                        (zones.search_start - zones.name_start - fit.title_width - fit.between)
                            .abs()
                            < 0.01,
                        "{at}"
                    );
                    assert!(zones.name_start - middle_end >= 14., "{at}");
                    assert!(
                        (zones.search_start + fit.search_width + fit.after_search
                            - zones.right_start)
                            .abs()
                            < 0.01,
                        "{at}"
                    );
                    let end = zones.right.last().map(|p| p.start + p.width).unwrap()
                        + Glyph::More.width_at(scale)
                        + fit.gap;
                    assert!(
                        end <= width - 4. + 0.01 && end >= width - 40.,
                        "{at}: {end}"
                    );
                    if laser {
                        assert!(zones.middle.iter().all(|p| p.item != Item::Laser), "{at}");
                        let items: Vec<_> = zones.right.iter().map(|p| p.item).collect();
                        let pen = items.iter().position(|&i| i == Item::MarkUp).unwrap();
                        assert_eq!(items[pen - 1], Item::Laser, "{at}");
                    } else {
                        assert!(fit.hidden.is_empty(), "{at}");
                    }
                }
            }
        }
    }

    // Standard and Windowed allocation tables.
    let std_short = name_width(SHORT, name_size(BarScale::Standard)).ceil();
    let std_long = name_width(LONG, name_size(BarScale::Standard)).ceil();
    let std_floor = floor(BarScale::Standard);
    for (width, gap, st, ss, lt, ls) in [
        (613., 17., std_short, 90., NAME_READS, 90.),
        (712., 17., std_short, 119., 117., 110.),
        (800., 17., std_short, 160., 205., 110.),
        (900., 17., std_short, 160., 255., 160.),
        (1200., 17., std_short, 160., 520., 160.),
        (1512., 21., std_short, 160., 520., 160.),
        (1728., 23., std_short, 160., 520., 160.),
    ] {
        for (natural, title, search) in [(std_short, st, ss), (std_long, lt, ls)] {
            let row = OrdinaryBar::fit(
                width,
                false,
                BarScale::Standard,
                natural,
                std_floor,
                &Layout::standard(),
            );
            assert_eq!(row.gap, gap);
            assert!(
                (row.title_width - title).abs() <= 5. && (row.search_width - search).abs() <= 5.,
                "{width}"
            );
            assert_even(&row, &format!("{width}"));
        }
    }

    assert_eq!((name_size(scale), page_size(scale)), (15., 12.5));
    let win_floor = floor(scale);
    let win_short = name_width(SHORT, name_size(scale)).ceil();
    for (width, gap, st, ss, lt, ls, hidden) in [
        (613., 23., NAME_READS, 90., NAME_READS, 90., 4),
        (712., 23., NAME_READS, 90., NAME_READS, 90., 2),
        (800., 23., NAME_READS, 110., NAME_READS, 110., 0),
        (889., 23., win_short, 160., 181., 110., 0),
        (900., 23., win_short, 160., 192., 110., 0),
        (1200., 23., win_short, 160., 442., 160., 0),
        (1512., 27., win_short, 160., 520., 160., 0),
        (1728., 29., win_short, 160., 520., 160., 0),
    ] {
        for (name, title, search) in [(SHORT, st, ss), (LONG, lt, ls)] {
            let natural = name_width(name, name_size(scale)).ceil().max(win_floor);
            let row = windowed_row(width, natural, win_floor);
            assert_eq!(row.gap, gap, "{width} {name}");
            assert!(
                (row.title_width - title).abs() <= 5. && (row.search_width - search).abs() <= 5.,
                "{width} {name}"
            );
            assert_eq!(
                row.hidden.iter().map(|i| i.glyph()).collect::<Vec<_>>(),
                &HIDE_FIRST[1..1 + hidden]
            );
            assert_even(&row, &format!("{width} {name}"));
        }
    }
}
