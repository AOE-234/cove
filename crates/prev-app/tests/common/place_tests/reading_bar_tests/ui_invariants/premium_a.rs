//! Premium pass A: markup badge contrast, Start/Markdown search
//! focus rings, selection pill hover fills, unified tooltip geometry, Start
//! Grid/List name sizing, Rename popover metrics, and blank-split contrast.

use super::*;
use super::{hover_until_tip, hovered_element};
use prev::ui::selection_pill::{self, PillAction, PillGlyph, PlacementInput};

fn every_theme() -> Vec<(String, Theme)> {
    let mut themes = Vec::new();
    for dark in [false, true] {
        let mode = if dark { "dark" } else { "light" };
        themes.push((format!("Cove {mode}"), cove_theme(dark)));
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

pub(super) use super::{color_box, image_of, rgb, ring_pixels};

fn ink_width(img: &::image::RgbaImage, rect: Rectangle) -> u32 {
    let bg = px_rgb(img, rect.x + 1., rect.y + 1.);
    let (x0, x1) = ((rect.x * 2.) as u32, ((rect.x + rect.width) * 2.) as u32);
    let (y0, y1) = ((rect.y * 2.) as u32, ((rect.y + rect.height) * 2.) as u32);
    let cols: Vec<u32> = (x0..x1)
        .filter(|&x| {
            (y0..y1).any(|y| {
                let p = img.get_pixel(x, y).0;
                !rgb_near([p[0], p[1], p[2]], bg, 40)
            })
        })
        .collect();
    cols.last().map_or(0, |last| last + 1 - cols[0])
}

fn rename_metrics(app: &mut App, theme: &Theme, format: &str) -> ([u8; 3], f32) {
    let reveal = label_bounds(app, &prev::fl!("reading-reveal-file")).expect(format);
    let img = image_of(app, theme);
    let (x, accent) = (reveal.center_x(), rgb(ui::reading::accent(theme)));
    let mut y = reveal.y - 0.5;
    while y > reveal.y - 40. {
        let p = px_rgb(&img, x, y);
        let toward: u32 = (0..3).map(|c| p[c].abs_diff(accent[c]) as u32).sum();
        if p[0] as i32 - p[2] as i32 > 30 && toward < 330 {
            return (p, reveal.y - y);
        }
        y -= 0.5;
    }
    panic!("{format}: no accent field outline above Show in Finder");
}

#[test]
fn ui_invariant_theme_badge_selection_pill_and_blank_split_contrast() {
    use iced::widget::button::Status;
    use ui::{reading as bar, scheme::contrast_ratio};
    for (name, theme) in every_theme() {
        let scheme = ui::Scheme::of(&theme);
        // Decision 1: markup badge check contrast.
        let (fill, check) = bar::accent_badge(&theme);
        assert_eq!(
            (rgb(fill), rgb(check)),
            (rgb(scheme.primary), rgb(scheme.on_primary)),
            "{name}"
        );
        assert!(contrast_ratio(check, fill) >= 4.5, "{name}: badge contrast");

        // Decision 3: selection pill hover/pressed/active/faded fills.
        let bg = |st| match selection_pill::pill_button_style(&theme, st, false, 1.0).background {
            Some(iced::Background::Color(c)) => Some(rgb(c)),
            _ => None,
        };
        assert_eq!(bg(Status::Hovered), Some(rgb(scheme.hover)), "{name}");
        assert_eq!(bg(Status::Pressed), Some(rgb(scheme.pressed)), "{name}");
        assert_eq!(bg(Status::Active), None, "{name}");
        assert!(
            selection_pill::pill_button_style(&theme, Status::Hovered, true, 0.25)
                .background
                .is_none()
        );

        // Blank split contrast.
        let surface = scheme.surface_container_low;
        for st in [Status::Active, Status::Hovered, Status::Pressed] {
            assert!(
                contrast_ratio(bar::cta_ink(&theme), bar::cta_fill(&theme, st)) >= 4.5,
                "{name} {st:?}"
            );
        }
        assert!(contrast_ratio(bar::title(&theme), surface) >= 4.5);
        assert!(contrast_ratio(bar::title(&theme), bar::selection_fill(&theme)) >= 4.5);
        assert!(contrast_ratio(bar::active_ink(&theme), surface) >= 3.);
    }
    let hovered =
        selection_pill::pill_button_style(&cove_theme(false), Status::Hovered, false, 1.0);
    assert_eq!(
        hovered.background,
        Some(iced::Background::Color(Color::from_rgb8(0xED, 0xE7, 0xDF)))
    );
}

#[test]
fn ui_invariant_search_focus_ring_start_sizes_and_rename_metrics() {
    ui::motion::set_reduced(true);
    assert_eq!(
        (
            ui::reading::NAME_POPOVER_GAP,
            ui::reading::NAME_FIELD_BORDER_ALPHA
        ),
        (8.0, 0.55)
    );
    for dark in [false, true] {
        let theme = cove_theme(dark);

        // Decision 2: Start automatic focus stays quiet; click/type/⌘F show 2pt ring, outside click clears it.
        let mut start = start_app(960., true);
        let id = start.id;
        let well = color_box(
            &image_of(&mut start, &theme),
            rgb(ui::reading::field(&theme)),
            Rectangle::new(iced::Point::new(150., 20.), Size::new(660., 14.)),
            4,
        )
        .expect("Start search well");
        let band = Rectangle::new(
            iced::Point::new(well.x + 16., 9.),
            Size::new(well.width - 32., 7.),
        );
        let start_state = |a: &App| match &a.prev.windows[&id].active_tab().content {
            Content::Start(s) => (s.search_focused, s.search_engaged, s.query.clone()),
            _ => unreachable!(),
        };
        let auto = start.prev.focus_start(id, false);
        start.absorb(auto);
        start.settle(vec![]);
        assert!(start_state(&start).0 && !start_state(&start).1);
        assert_eq!(ring_pixels(&image_of(&mut start, &theme), band), 0);

        toolbar_click(&mut start, iced::Point::new(well.center_x(), 27.));
        assert!(start_state(&start).0 && start_state(&start).1);
        assert!(ring_pixels(&image_of(&mut start, &theme), band) > 20);

        toolbar_click(&mut start, iced::Point::new(20., 400.));
        let auto = start.prev.focus_start(id, false);
        start.absorb(auto);
        start.settle(vec![]);
        assert_eq!(ring_pixels(&image_of(&mut start, &theme), band), 0);
        type_text_in_app(&mut start, "Latin");
        assert!(start_state(&start).1 && ring_pixels(&image_of(&mut start, &theme), band) > 20);

        toolbar_click(&mut start, iced::Point::new(20., 400.));
        assert!(!start_state(&start).0 && start_state(&start).2 == "Latin");
        assert_eq!(ring_pixels(&image_of(&mut start, &theme), band), 0);
        let find = start.prev.find_on_start(id);
        start.absorb(find);
        start.settle(vec![]);
        assert!(start_state(&start).1 && ring_pixels(&image_of(&mut start, &theme), band) > 20);

        let mut md = markdown_app(1040.);
        let label = label_bounds(&mut md, &prev::fl!("markdown-search")).unwrap();
        let band = Rectangle::new(
            iced::Point::new(label.x, label.y - 12.),
            Size::new(label.width.min(60.), 6.),
        );
        assert_eq!(ring_pixels(&image_of(&mut md, &theme), band), 0);
        toolbar_click(&mut md, label.center());
        let doc = md.doc();
        assert!(
            md.prev.markdown_mut(doc).unwrap().search_state().1
                && ring_pixels(&image_of(&mut md, &theme), band) > 20
        );
        type_text_in_app(&mut md, "Week");
        toolbar_click(&mut md, iced::Point::new(520., 420.));
        assert_eq!(
            md.prev.markdown_mut(doc).unwrap().search_state(),
            (true, false)
        );
        assert_eq!(ring_pixels(&image_of(&mut md, &theme), band), 0);

        // Decision 5: Start Grid and List draw names at identical size.
        let name = "Quiz answers.md";
        let widths: Vec<u32> = [
            prev_store::settings::StartView::Grid,
            prev_store::settings::StartView::List,
        ]
        .into_iter()
        .map(|view| {
            let mut app = start_app(960., true);
            let path = app._dir.path().join(name);
            std::fs::write(&path, SAMPLE_MD).unwrap();
            app.prev.recent_files = vec![start::RecentFile {
                path,
                preview: None,
                modified: None,
            }];
            app.settle(vec![]);
            app.send(Message::StartView(app.id, view));
            let rect = label_bounds(&mut app, name).unwrap();
            ink_width(&image_of(&mut app, &theme), rect)
        })
        .collect();
        assert!(
            widths[0] > 60 && widths[0].abs_diff(widths[1]) <= 1,
            "dark {dark}: {widths:?}"
        );

        // Decision 6: PDF, Markdown & Photo Rename popovers share outline and gap.
        let mut photo = photo_app(1040.);
        photo.send_image(I::Named(true));
        let photo_m = rename_metrics(&mut photo, &theme, "Photo");
        let mut md = markdown_app(1040.);
        md.send_markdown(M::Name(true));
        let md_m = rename_metrics(&mut md, &theme, "Markdown");
        let mut pdf = fixture(1040.);
        pdf.send_pdf(P::ToggleNamePopover);
        let pdf_m = rename_metrics(&mut pdf, &theme, "PDF");
        for (_, m) in [("Markdown", md_m), ("PDF", pdf_m)] {
            assert!(rgb_near(m.0, photo_m.0, 4) && (m.1 - photo_m.1).abs() <= 0.5);
        }
    }
}

#[test]
fn ui_invariant_one_tooltip_style_for_reading_bar_selection_pill_and_start() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    assert_eq!(
        (ui::reading::TIP_GAP, ui::reading::TIP_DELAY),
        (6.0, Duration::from_millis(500))
    );
    for dark in [false, true] {
        let theme = cove_theme(dark);
        let card = rgb(ui::style::tooltip_colors(&ui::Scheme::of(&theme)).0);
        let outline = ui::style::tooltip(&theme).border.width;

        let reference = color_box(
            &hovered_element(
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
            ),
            card,
            Rectangle::new(iced::Point::new(60., 120.), Size::new(200., 60.)),
            6,
        )
        .expect("shared hover help card")
        .expand(outline);
        assert!((reference.y - 136.).abs() <= 0.5 && (reference.height - 24.).abs() <= 0.5);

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
        .expect("selection pill hover help")
        .expand(outline);
        assert!(
            (pill_card.height - reference.height).abs() <= 0.5
                && (button_top - (pill_card.y + pill_card.height) - 6.).abs() <= 0.5
        );

        let mut pdf = fixture(900.);
        hover_until_tip(&mut pdf, iced::Point::new(110., 27.));
        let bar_card = color_box(
            &image_of(&mut pdf, &theme),
            card,
            Rectangle::new(iced::Point::new(20., 44.), Size::new(320., 52.)),
            6,
        )
        .expect("reading bar hover help")
        .expand(outline);
        assert!((bar_card.height - reference.height).abs() <= 0.5);

        let mut start = start_app(960., true);
        let settings = inspect_geometry(&mut start)
            .texts
            .iter()
            .filter(|(_, r)| r.y < 54. && r.x > 880.)
            .map(|(_, r)| *r)
            .max_by(|a, b| a.x.total_cmp(&b.x))
            .expect("Start Settings button");
        hover_until_tip(&mut start, settings.center());
        let start_card = color_box(
            &image_of(&mut start, &theme),
            card,
            Rectangle::new(iced::Point::new(600., 44.), Size::new(360., 62.)),
            6,
        )
        .expect("Start hover help")
        .expand(outline);
        assert!((start_card.height - reference.height).abs() <= 0.5);
    }
}
