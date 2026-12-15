//! Premium pass A: one system for the small things. Each test below checks
//! one decision of `work/Premium pass A - one system for small things
//! (spec).md` on real rendered frames or the colours that draw them.

use super::*;
use super::premium_audit::{hover_until_tip, hovered_element};
use prev::ui::selection_pill::{self, PillAction, PillGlyph, PlacementInput};

/// The six colour settings a person can choose (Cove, the system accent and
/// a custom colour, each light and dark), plus Cove's Soft Stone paper and a
/// spread of other accents, including the bright yellow that once failed.
fn every_theme() -> Vec<(String, Theme)> {
    let mut themes = Vec::new();
    for dark in [false, true] {
        let mode = if dark { "dark" } else { "light" };
        themes.push((
            format!("Cove {mode}"),
            ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true),
        ));
        for (name, seed) in [
            ("System blue", Color::from_rgb8(0x00, 0x7a, 0xff)),
            ("Custom yellow", Color::from_rgb8(255, 230, 0)),
            ("Custom amber", Color::from_rgb8(0xf9, 0xa8, 0x25)),
            ("Custom green", Color::from_rgb8(0x2e, 0x7d, 0x32)),
            ("Custom pink", Color::from_rgb8(0xff, 0x2d, 0x55)),
            ("Custom graphite", Color::from_rgb8(0x8e, 0x8e, 0x93)),
        ] {
            themes.push((
                format!("{name} {mode}"),
                ui::scheme::theme(name.into(), seed, dark, false),
            ));
        }
    }
    themes.push((
        "Cove Soft Stone light".into(),
        ui::scheme::theme_with_tone(
            "Cove".into(),
            ui::scheme::COVE_SEED,
            false,
            true,
            ui::scheme::CoveTone::SoftStone,
        ),
    ));
    themes
}

pub(super) fn rgb(color: Color) -> [u8; 3] {
    let [r, g, b, _] = color.into_rgba8();
    [r, g, b]
}

fn near(a: [u8; 3], b: [u8; 3], tolerance: u8) -> bool {
    (0..3).all(|c| a[c].abs_diff(b[c]) <= tolerance)
}

fn pixel(img: &::image::RgbaImage, x_pt: f32, y_pt: f32) -> [u8; 3] {
    let p = img
        .get_pixel(
            ((x_pt * 2.).round() as u32).min(img.width() - 1),
            ((y_pt * 2.).round() as u32).min(img.height() - 1),
        )
        .0;
    [p[0], p[1], p[2]]
}

pub(super) fn image_of(app: &mut App, theme: &Theme) -> ::image::RgbaImage {
    let (w, h, rgba) = render_app_rgba(app, theme.clone());
    ::image::RgbaImage::from_raw(w, h, rgba).unwrap()
}

/// The bounding box, in points, of pixels matching `color` inside `region`
/// (rows and columns need at least `min_run` matching pixels to count).
pub(super) fn color_box(
    img: &::image::RgbaImage,
    color: [u8; 3],
    region: Rectangle,
    min_run: usize,
) -> Option<Rectangle> {
    let x0 = (region.x * 2.).max(0.) as u32;
    let y0 = (region.y * 2.).max(0.) as u32;
    let x1 = ((region.x + region.width) * 2.).min(img.width() as f32) as u32;
    let y1 = ((region.y + region.height) * 2.).min(img.height() as f32) as u32;
    let hit = |x: u32, y: u32| {
        let p = img.get_pixel(x, y).0;
        near([p[0], p[1], p[2]], color, 3)
    };
    let rows: Vec<u32> = (y0..y1)
        .filter(|&y| (x0..x1).filter(|&x| hit(x, y)).count() >= min_run)
        .collect();
    let cols: Vec<u32> = (x0..x1)
        .filter(|&x| (y0..y1).filter(|&y| hit(x, y)).count() >= min_run)
        .collect();
    let (top, bottom) = (*rows.first()?, *rows.last()?);
    let (left, right) = (*cols.first()?, *cols.last()?);
    Some(Rectangle::new(
        iced::Point::new(left as f32 / 2., top as f32 / 2.),
        Size::new(
            (right + 1 - left) as f32 / 2.,
            (bottom + 1 - top) as f32 / 2.,
        ),
    ))
}

/// Decision 1: the check on a toolbar-tool badge is drawn in the foreground
/// paired with the badge's own accent fill, at 4.5:1 or more in every theme.
#[test]
fn ui_invariant_markup_badge_check_meets_contrast_in_every_theme() {
    use ui::scheme::contrast_ratio;
    for (name, theme) in every_theme() {
        let scheme = ui::Scheme::of(&theme);
        let (fill, check) = ui::reading::accent_badge(&theme);
        assert_eq!(rgb(fill), rgb(scheme.primary), "{name}: badge fill");
        assert_eq!(rgb(check), rgb(scheme.on_primary), "{name}: badge check");
        let ratio = contrast_ratio(check, fill);
        // The old check used the filled-button foreground on this same fill.
        let old = contrast_ratio(scheme.on_filled, fill);
        println!("badge contrast | {name} | before {old:.2}:1 | after {ratio:.2}:1");
        assert!(
            ratio >= 4.5,
            "{name}: the badge check is {ratio:.2}:1 on its accent fill"
        );
    }
}

/// How many accent-coloured pixels sit on the top edge of a search field
/// whose ink-free top band spans `band` (points).
pub(super) fn ring_pixels(img: &::image::RgbaImage, band: Rectangle) -> usize {
    let mut count = 0;
    for y in (band.y * 2.) as u32..((band.y + band.height) * 2.) as u32 {
        for x in (band.x * 2.) as u32..((band.x + band.width) * 2.) as u32 {
            let p = img.get_pixel(x, y).0;
            // The coral accent: clearly redder than blue, unlike the bar's
            // cream or espresso and the neutral one-point outline.
            if p[0] as i32 - p[2] as i32 > 45 {
                count += 1;
            }
        }
    }
    count
}

/// Decision 2: the 2 pt accent ring means keyboard focus on Start and in
/// Markdown alike. Text in the field does not turn it on; the clear button
/// still shows whenever there is text.
#[test]
fn ui_invariant_search_focus_ring_only_with_keyboard_focus_on_start_and_markdown() {
    ui::motion::set_reduced(true);
    for dark in [false, true] {
        let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true);

        // Start: find the field's well on the bar's middle row.
        let mut start = start_app(960., true);
        let field = rgb(ui::reading::field(&theme));
        let img = image_of(&mut start, &theme);
        let well = color_box(&img, field, Rectangle::new(iced::Point::new(150., 20.), Size::new(660., 14.)), 4)
            .expect("Start's search well on the bar");
        // The field is 30 pt tall around the bar's middle; its top edge band
        // holds no text.
        let band = Rectangle::new(
            iced::Point::new(well.x + 16., 9.),
            Size::new(well.width - 32., 7.),
        );
        let id = start.id;
        start.deliver(vec![Message::StartQuery(id, "Latin".into())]);
        start.settle(vec![]);
        let typed = image_of(&mut start, &theme);
        assert_eq!(
            ring_pixels(&typed, band),
            0,
            "dark {dark}: typing into Start's filter without focus must not draw the ring"
        );
        assert!(
            label_bounds(&mut start, &prev::fl!("app-start-clear-filter")).is_some()
                || !start.prev.windows[&id].settings_open,
            "the clear button stays with text"
        );
        toolbar_click(&mut start, iced::Point::new(well.center_x(), 27.));
        assert!(
            matches!(&start.prev.windows[&id].active_tab().content, Content::Start(s) if s.search_focused),
            "clicking Start's filter gives it keyboard focus"
        );
        let focused = image_of(&mut start, &theme);
        assert!(
            ring_pixels(&focused, band) > 20,
            "dark {dark}: Start's focused filter shows the 2 pt ring"
        );
        toolbar_click(&mut start, iced::Point::new(20., 400.));
        let left = image_of(&mut start, &theme);
        assert!(
            matches!(&start.prev.windows[&id].active_tab().content, Content::Start(s) if !s.search_focused && s.query == "Latin"),
            "clicking away keeps the text and drops focus"
        );
        assert_eq!(
            ring_pixels(&left, band),
            0,
            "dark {dark}: Start's filter with text but no focus shows no ring"
        );

        // Markdown: the same cue.
        let mut md = markdown_app(1040.);
        let label = label_bounds(&mut md, &prev::fl!("markdown-search"))
            .expect("Markdown's search field");
        let band = Rectangle::new(
            iced::Point::new(label.x, label.y - 12.),
            Size::new(label.width.min(60.), 6.),
        );
        let resting = image_of(&mut md, &theme);
        assert_eq!(ring_pixels(&resting, band), 0, "dark {dark}: resting Markdown search");
        toolbar_click(&mut md, label.center());
        let doc = md.doc();
        assert!(md.prev.markdown_mut(doc).unwrap().search_state().1);
        let focused = image_of(&mut md, &theme);
        assert!(
            ring_pixels(&focused, band) > 20,
            "dark {dark}: Markdown's focused search shows the 2 pt ring"
        );
        type_text_in_app(&mut md, "Week");
        toolbar_click(&mut md, iced::Point::new(520., 420.));
        let (open, focused) = md.prev.markdown_mut(doc).unwrap().search_state();
        assert!(
            open && !focused,
            "clicking the page keeps search open and drops focus"
        );
        let left = image_of(&mut md, &theme);
        assert_eq!(
            ring_pixels(&left, band),
            0,
            "dark {dark}: Markdown search with text but no focus shows no ring"
        );
    }
}

/// Decision 3: the floating text-selection buttons take their hover and
/// pressed fills from the theme, as the other controls do.
#[test]
fn ui_invariant_selection_pill_hover_reads_the_theme() {
    use iced::widget::button::Status;
    for (name, theme) in every_theme() {
        let scheme = ui::Scheme::of(&theme);
        let fill = |status| {
            match selection_pill::pill_button_style(&theme, status, false, 1.0).background {
                Some(iced::Background::Color(c)) => Some(rgb(c)),
                _ => None,
            }
        };
        assert_eq!(fill(Status::Hovered), Some(rgb(scheme.hover)), "{name}: hover");
        assert_eq!(fill(Status::Pressed), Some(rgb(scheme.pressed)), "{name}: pressed");
        assert_eq!(fill(Status::Active), None, "{name}: at rest");
        // Faded while Shift is held: no hover fill at all.
        assert!(
            selection_pill::pill_button_style(&theme, Status::Hovered, true, 0.25)
                .background
                .is_none(),
            "{name}: faded pill"
        );
    }
    // Cove's warm light hover, not the old cool #E5E7EA.
    let cove = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);
    let hovered = selection_pill::pill_button_style(
        &cove,
        iced::widget::button::Status::Hovered,
        false,
        1.0,
    );
    assert_eq!(
        hovered.background,
        Some(iced::Background::Color(Color::from_rgb8(0xED, 0xE7, 0xDF)))
    );
}

/// Decision 4: one hover-help style. The reading bar, the selection pill and
/// Start all draw the library's tooltip card (Cove's warm card since wish
/// 278, 12 pt type and its padding) 6 pt from the control.
#[test]
fn ui_invariant_one_tooltip_style_for_reading_bar_selection_pill_and_start() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    assert_eq!(ui::reading::TIP_GAP, 6.0);
    assert_eq!(ui::reading::TIP_DELAY, Duration::from_millis(500));
    for dark in [false, true] {
        let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true);
        // Wish 278: the warm card (see D3); its fill ends inside a 1 pt
        // outline, which is part of the card.
        let card = rgb(ui::style::tooltip_colors(&ui::Scheme::of(&theme)).0);
        let outline = ui::style::tooltip(&theme).border.width;

        // The reference: the shared helper below a 30 pt control at (100, 100).
        let reference = hovered_element(
            || {
                iced::widget::container(ui::reading::hover(
                    iced::widget::button(iced::widget::space().width(30).height(30))
                        .padding(0)
                        .on_press(()),
                    "Sidebar",
                ))
                .padding(iced::Padding::default().left(100).top(100))
                .into()
            },
            Size::new(400., 300.),
            iced::Point::new(115., 115.),
            &theme,
            true,
        );
        let reference = color_box(
            &reference,
            card,
            Rectangle::new(iced::Point::new(60., 120.), Size::new(200., 60.)),
            6,
        )
        .expect("the shared hover help card")
        .expand(outline);
        assert!(
            (reference.y - 136.).abs() <= 0.5,
            "dark {dark}: the card sits 6 pt below the control (top at {})",
            reference.y
        );
        // 12 pt type on a 16 pt line, with 4 pt above and below.
        assert!(
            (reference.height - 24.).abs() <= 0.5,
            "dark {dark}: card height {}",
            reference.height
        );

        // The selection pill, above a selected line: its help opens above.
        let placement = selection_pill::place(PlacementInput {
            first_line: Rectangle::new(iced::Point::new(100., 200.), Size::new(200., 20.)),
            last_line: Rectangle::new(iced::Point::new(100., 200.), Size::new(200., 20.)),
            viewport: Rectangle::new(iced::Point::ORIGIN, Size::new(800., 600.)),
            column_right: 700.,
            margin_edge: 800.,
            button_count: 2,
            pointer: None,
        });
        let first = iced::Point::new(
            placement.bounds.x + selection_pill::PILL_PAD + selection_pill::BUTTON_SIZE / 2.,
            placement.bounds.y + selection_pill::PILL_PAD + selection_pill::BUTTON_SIZE / 2.,
        );
        let pill = hovered_element(
            || {
                selection_pill::overlay(
                    placement,
                    vec![
                        PillAction {
                            glyph: PillGlyph::Icon(ui::Icon::ContentCopy),
                            tip: "Copy ⌘C".into(),
                            on_press: (),
                        },
                        PillAction {
                            glyph: PillGlyph::Icon(ui::Icon::Search),
                            tip: "Look Up ⌃⌘D".into(),
                            on_press: (),
                        },
                    ],
                    false,
                    None,
                )
            },
            Size::new(800., 600.),
            first,
            &theme,
            true,
        );
        let button_top = placement.bounds.y + selection_pill::PILL_PAD;
        let pill_card = color_box(
            &pill,
            card,
            Rectangle::new(
                iced::Point::new(placement.bounds.x - 80., button_top - 60.),
                Size::new(240., 58.),
            ),
            6,
        )
        .expect("the selection pill's hover help")
        .expand(outline);
        assert!(
            (pill_card.height - reference.height).abs() <= 0.5,
            "dark {dark}: pill help is {} pt tall, the shared card {}",
            pill_card.height,
            reference.height
        );
        assert!(
            (button_top - (pill_card.y + pill_card.height) - 6.).abs() <= 0.5,
            "dark {dark}: pill help sits {} pt above its button",
            button_top - (pill_card.y + pill_card.height)
        );

        // The reading bar: the Sidebar tool's help below the bar.
        let mut pdf = fixture(900.);
        hover_until_tip(&mut pdf, iced::Point::new(110., 27.));
        let img = image_of(&mut pdf, &theme);
        let bar_card = color_box(
            &img,
            card,
            // From just below the button (its hover fill may share the
            // card's tone in dark mode), before the 6 pt gap ends.
            Rectangle::new(iced::Point::new(20., 44.), Size::new(320., 52.)),
            6,
        )
        .expect("the reading bar's hover help")
        .expand(outline);
        assert!(
            (bar_card.height - reference.height).abs() <= 0.5,
            "dark {dark}: reading-bar help is {} pt tall, the shared card {}",
            bar_card.height,
            reference.height
        );

        // Start: the Settings button at the bar's right end.
        let mut start = start_app(960., true);
        let tree = inspect_geometry(&mut start);
        let settings = tree
            .texts
            .iter()
            .filter(|(_, r)| r.y < 54. && r.x > 960. - 80.)
            .map(|(_, r)| *r)
            .max_by(|a, b| a.x.total_cmp(&b.x))
            .expect("Start's Settings button");
        hover_until_tip(&mut start, settings.center());
        let img = image_of(&mut start, &theme);
        let start_card = color_box(
            &img,
            card,
            Rectangle::new(iced::Point::new(600., 44.), Size::new(360., 62.)),
            6,
        )
        .expect("Start's hover help")
        .expand(outline);
        assert!(
            (start_card.height - reference.height).abs() <= 0.5,
            "dark {dark}: Start help is {} pt tall, the shared card {}",
            start_card.height,
            reference.height
        );
    }
}

/// A Start window listing one recent file named `name`.
fn start_with(name: &str) -> App {
    let mut app = start_app(960., true);
    let path = app._dir.path().join(name);
    std::fs::write(&path, SAMPLE_MD).unwrap();
    app.prev.recent_files = vec![start::RecentFile {
        path,
        preview: None,
        modified: None,
    }];
    app.settle(vec![]);
    app
}

/// The ink width, in pixels, of the text laid out at `rect`.
fn ink_width(img: &::image::RgbaImage, rect: Rectangle) -> u32 {
    let bg = pixel(img, rect.x + 1., rect.y + 1.);
    let x0 = (rect.x * 2.) as u32;
    let x1 = ((rect.x + rect.width) * 2.) as u32;
    let y0 = (rect.y * 2.) as u32;
    let y1 = ((rect.y + rect.height) * 2.) as u32;
    let cols: Vec<u32> = (x0..x1)
        .filter(|&x| {
            (y0..y1).any(|y| {
                let p = img.get_pixel(x, y).0;
                !near([p[0], p[1], p[2]], bg, 40)
            })
        })
        .collect();
    cols.last().map_or(0, |last| last + 1 - cols[0])
}

/// Decision 5: a recent file's name keeps its size when Grid and List swap.
#[test]
fn ui_invariant_start_grid_and_list_draw_names_at_the_same_size() {
    let name = "Quiz answers.md";
    for dark in [false, true] {
        let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true);
        let mut widths = Vec::new();
        for view in [
            prev_store::settings::StartView::Grid,
            prev_store::settings::StartView::List,
        ] {
            let mut app = start_with(name);
            let id = app.id;
            app.deliver(vec![Message::StartView(id, view)]);
            app.settle(vec![]);
            let rect = label_bounds(&mut app, name)
                .unwrap_or_else(|| panic!("{view:?}: the recent file's name"));
            let img = image_of(&mut app, &theme);
            widths.push(ink_width(&img, rect));
        }
        assert!(widths[0] > 60, "a name was drawn: {widths:?}");
        assert!(
            widths[0].abs_diff(widths[1]) <= 1,
            "dark {dark}: the name is {} px wide in Grid but {} px in List",
            widths[0],
            widths[1]
        );
    }
}

/// The Rename popover's field outline colour and the gap from the field's
/// bottom edge to the Show in Finder label, measured on the frame.
fn rename_metrics(app: &mut App, theme: &Theme, format: &str) -> ([u8; 3], f32) {
    let reveal = label_bounds(app, &prev::fl!("reading-reveal-file"))
        .unwrap_or_else(|| panic!("{format}: Show in Finder in the Rename popover"));
    let img = image_of(app, theme);
    let x = reveal.center_x();
    let accent = rgb(ui::reading::accent(theme));
    // Walk up from the label to the field's bottom outline: the first row
    // tinted toward the accent.
    let mut y = reveal.y - 0.5;
    while y > reveal.y - 40. {
        let p = pixel(&img, x, y);
        let toward = (0..3)
            .map(|c| p[c].abs_diff(accent[c]) as u32)
            .sum::<u32>();
        if p[0] as i32 - p[2] as i32 > 30 && toward < 330 {
            return (p, reveal.y - y);
        }
        y -= 0.5;
    }
    panic!("{format}: no accent field outline above Show in Finder");
}

/// Decision 6: PDF's Rename popover shares the card used by Photo, SVG and
/// Markdown: the same field outline (55% accent) and the same 8 pt gap.
#[test]
fn ui_invariant_pdf_and_other_formats_share_rename_metrics() {
    assert_eq!(ui::reading::NAME_POPOVER_GAP, 8.0);
    assert_eq!(ui::reading::NAME_FIELD_BORDER_ALPHA, 0.55);
    for dark in [false, true] {
        let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true);

        let mut photo = photo_app(1040.);
        photo.deliver(vec![Message::Image(photo.doc(), I::Named(true))]);
        photo.settle(vec![]);
        let photo_metrics = rename_metrics(&mut photo, &theme, "Photo");

        let mut md = markdown_app(1040.);
        md.deliver(vec![Message::Markdown(md.doc(), M::Name(true))]);
        md.settle(vec![]);
        let md_metrics = rename_metrics(&mut md, &theme, "Markdown");

        let mut pdf = fixture(1040.);
        pdf.deliver(vec![Message::Pdf(pdf.doc(), P::ToggleNamePopover)]);
        pdf.settle(vec![]);
        let pdf_metrics = rename_metrics(&mut pdf, &theme, "PDF");

        for (format, metrics) in [("Markdown", md_metrics), ("PDF", pdf_metrics)] {
            assert!(
                near(metrics.0, photo_metrics.0, 4),
                "dark {dark}: {format}'s field outline {:?} differs from Photo's {:?}",
                metrics.0,
                photo_metrics.0
            );
            assert!(
                (metrics.1 - photo_metrics.1).abs() <= 0.5,
                "dark {dark}: {format}'s field-to-footer gap {} differs from Photo's {}",
                metrics.1,
                photo_metrics.1
            );
        }
    }
}

#[test]
fn ui_invariant_wish_224_blank_split_contrast() {
    use iced::widget::button::Status;
    use ui::{reading as bar, scheme::contrast_ratio};
    for (name, theme) in every_theme() {
        let surface = ui::Scheme::of(&theme).surface_container_low;
        for state in [Status::Active, Status::Hovered, Status::Pressed] {
            let button = bar::cta_fill(&theme, state);
            assert!(
                contrast_ratio(bar::cta_ink(&theme), button) >= 4.5,
                "{name} plus {state:?}"
            );
        }
        assert!(
            contrast_ratio(bar::title(&theme), surface) >= 4.5,
            "{name} hint"
        );
        assert!(
            contrast_ratio(bar::title(&theme), bar::selection_fill(&theme)) >= 4.5,
            "{name} drop"
        );
        assert!(
            contrast_ratio(bar::active_ink(&theme), surface) >= 3.,
            "{name} outline"
        );
    }
}
