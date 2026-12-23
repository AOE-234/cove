//! Premium pass C (reading and Start fixes from the on-screen audit): the
//! fixes checked on real laid-out and drawn windows. Synthetic files only.

use super::notes_app;
use super::*;

const HEADINGS: [&str; 7] = [
    "Coastal Watershed Survey Lab Notes",
    "1. Sediment Transport & Shoreline Dynamics",
    "1.1 Longshore Current Measurement",
    "2. Tidal Inundation",
    "2.1 Salt Marsh Accretion and the Sediment Budgets",
    "3. Groundwater Seepage",
    "3.1 Beach Cusp Formations",
];

fn all_labels(app: &mut App) -> Vec<String> {
    laid_out_labels(app).into_iter().map(|(t, _)| t).collect()
}

fn open_settings(tab: settings_view::SettingsTab) -> App {
    open_settings_tab(start_app(960., false), tab)
}

/// The most contrasting pixel of the ink inside `bounds` against `paper`.
fn ink_contrast(rgba: &[u8], width: u32, bounds: Rectangle, paper: Color) -> f32 {
    let x0 = (bounds.x * 2.).floor().max(0.) as u32;
    let x1 = ((bounds.x + bounds.width) * 2.).ceil().min(width as f32) as u32;
    let y0 = (bounds.y * 2.).floor().max(0.) as u32;
    let y1 = ((bounds.y + bounds.height) * 2.).ceil() as u32;
    let mut best = 1.0f32;
    for y in y0..y1 {
        for x in x0..x1 {
            let Some(p) = rgba
                .get(((y * width + x) * 4) as usize..)
                .and_then(|s| s.get(..3))
            else {
                continue;
            };
            best = best
                .max(ui::scheme::contrast_ratio(Color::from_rgb8(p[0], p[1], p[2]), paper) as f32);
        }
    }
    best
}

/// C1 & C2: Markdown contents headings end-truncate with one "…" and Focused mode centres the column.
#[test]
fn ui_invariant_markdown_contents_and_centred_column() {
    let mut md = notes_app(1040.);
    md.send_markdown(M::Outline);
    let rows: Vec<String> = inspect_geometry(&mut md)
        .texts
        .into_iter()
        .filter(|(_, b)| b.x < 232. && b.y > 54.)
        .map(|(text, _)| text)
        .collect();
    assert!(
        !rows.iter().any(|r| r.trim() == "…" || r.contains("...")),
        "{rows:?}"
    );
    for heading in HEADINGS {
        let first = heading.split_whitespace().next().unwrap();
        let row = rows
            .iter()
            .find(|r| r.starts_with(first) && heading.starts_with(r.trim_end_matches('…')))
            .unwrap_or_else(|| panic!("no contents row for {heading:?} in {rows:?}"));
        if row != heading {
            assert!(
                row.ends_with('…') && row.matches('…').count() == 1,
                "{row:?}"
            );
        }
    }

    let theme = cove_theme(false);
    let header = ui::Scheme::of(&theme)
        .surface_container_highest
        .into_rgba8();
    let column = |md: &mut App| {
        let (w, h, rgba) = render_app_rgba(md, theme.clone());
        let (mut left, mut right) = (u32::MAX, 0);
        for y in 150..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                if (0..3).all(|c| rgba[i + c].abs_diff(header[c]) <= 1) {
                    left = left.min(x);
                    right = right.max(x);
                }
            }
        }
        assert!(left < right, "no table header drawn");
        (left as f32 / 2., (right + 1) as f32 / 2.)
    };
    let mut wide = notes_app(1920.);
    let (left, right) = column(&mut wide);
    assert!(
        (left - (wide.size.width - right)).abs() <= 2.,
        "{left:.1} vs {:.1}",
        wide.size.width - right
    );
    assert!(left > 400., "column hugs left edge: {left:.1}");
    wide.send_markdown(M::ToggleFullWidth);
    let (left, right) = column(&mut wide);
    assert!(
        left <= 41. && right >= wide.size.width - 41.,
        "{left}..{right}"
    );
    wide.deliver(vec![Message::Markdown(wide.doc(), M::ToggleFullWidth)]);
    wide.send_markdown(M::Outline);
    let (left, right) = column(&mut wide);
    assert!(((left - 232.) - (wide.size.width - right)).abs() <= 2.);
}

/// C3 & C6: Start labels SVG as "SVG", English FTL uses "…", and disabled More rows dim shortcuts.
#[test]
fn ui_invariant_start_svg_label_ellipsis_and_dimmed_disabled_shortcut() {
    let mut start = start_app(960., false);
    let drawing = start._dir.path().join("Coastal Transect Diagram.svg");
    std::fs::write(&drawing, SAMPLE_SVG).unwrap();
    let photo = start._dir.path().join("Bench.png");
    ImageFixture::rgba(&photo, 8, 8, [200, 120, 90, 255]);
    start.recent(&[drawing, photo]);
    start.send(Message::StartView(
        start.id,
        prev_store::settings::StartView::List,
    ));
    let texts: Vec<String> = inspect_geometry(&mut start)
        .texts
        .into_iter()
        .map(|(t, _)| t)
        .collect();
    assert!(texts.iter().any(|t| t == "SVG"), "{texts:?}");
    assert_eq!(
        texts.iter().filter(|t| *t == "Photo").count(),
        1,
        "{texts:?}"
    );

    for line in include_str!("../../../../../../../i18n/en/prev.ftl").lines() {
        if !line.starts_with('#') && !line.contains("[FILE]...") {
            assert!(!line.contains("..."), "three dots in {line:?}");
        }
    }

    load_test_fonts();
    let cove_light = cove_theme(false);
    let mut pdf = App::open_pdf("Review.pdf", five_pages);
    pdf.send_pdf(P::Overflow(Some(pdf_window::Bar::Main)));
    let label = label_bounds(&mut pdf, &prev::fl!("pdf-undo")).expect("Undo row");
    let key = prev::shortcuts::label(prev::shortcuts::Action::Undo).unwrap();
    let hint = laid_out_labels(&mut pdf)
        .into_iter()
        .find(|(t, b)| *t == key && (b.center_y() - label.center_y()).abs() < 4.)
        .map(|(_, b)| b)
        .expect("Undo's shortcut");
    let menu = ui::Scheme::of(&cove_light).menu;
    let (w, _, rgba) = render_app_rgba(&mut pdf, cove_light);
    let (label_ink, hint_ink) = (
        ink_contrast(&rgba, w, label, menu),
        ink_contrast(&rgba, w, hint, menu),
    );
    assert!(
        hint_ink <= label_ink + 0.6,
        "disabled Ctrl+Z brighter: {hint_ink:.2} vs {label_ink:.2}"
    );
    assert!(
        hint_ink < 4.0,
        "disabled Ctrl+Z stays full strength: {hint_ink:.2}"
    );
}

/// C7 & C9: Settings share/tone wording, disabled agent switches, and Start Screen first in More menus.
#[test]
fn ui_invariant_settings_share_switches_and_more_menu_start_screen() {
    // Settings > General share button + Appearance light-only tone note.
    let mut start = open_settings(settings_view::SettingsTab::General);
    let texts = all_labels(&mut start);
    assert!(
        texts.iter().any(|t| t == "Customize Share Menu…"),
        "{texts:?}"
    );
    assert!(
        !texts.iter().any(|t| t.starts_with("Customize Toolbar")),
        "{texts:?}"
    );
    start.prev.settings_tab = settings_view::SettingsTab::Appearance;
    for (dark, want_note) in [(true, true), (false, false)] {
        start.prev.theme = cove_theme(dark);
        start.settle(vec![]);
        let texts = all_labels(&mut start);
        assert_eq!(
            texts.iter().any(|t| t == "Used in light mode."),
            want_note,
            "{texts:?}"
        );
        if dark {
            assert!(texts.iter().any(|t| t == "Soft Stone"), "{texts:?}");
        }
    }

    // Outside-control off locks agent switches; on unlocks them. Builds
    // without outside control have no Agents sub-tab.
    if cfg!(feature = "mcp") {
        let mut agents = open_settings(settings_view::SettingsTab::AssistantAgents);
        agents.prev.settings.outside_control = false;
        agents.settle(vec![]);
        let row =
            label_bounds(&mut agents, &prev::fl!("settings-ask-reading")).expect("reading switch");
        let before = agents.prev.settings.ask_before;
        let switch = iced::Point::new((agents.size.width + 520.) / 2. - 44., row.center_y());
        toolbar_click(&mut agents, switch);
        assert_eq!(
            agents.prev.settings.ask_before, before,
            "switch changed while off"
        );
        agents.prev.settings.outside_control = true;
        agents.settle(vec![]);
        toolbar_click(&mut agents, switch);
        assert_ne!(
            agents.prev.settings.ask_before, before,
            "switch did not change when on"
        );
    }

    // Every document's More menu offers Start Screen first and emits StartScreen.
    let label = prev::fl!("menu-start-screen");
    assert_eq!(label, "Start Screen");
    let mut pdf = App::open_pdf("Review.pdf", five_pages);
    pdf.send_pdf(P::Overflow(Some(pdf_window::Bar::Main)));
    let start_row = label_bounds(&mut pdf, &label).expect("PDF Start Screen");
    assert!(start_row.y < label_bounds(&mut pdf, &prev::fl!("pdf-undo")).unwrap().y);
    assert!(
        click_label(&mut pdf, &label)
            .iter()
            .any(|m| matches!(m, P::StartScreen))
    );

    let mut md = markdown_app(1040.);
    md.send_markdown(M::More(true));
    let row = label_bounds(&mut md, &label).expect("Markdown Start Screen");
    assert!(
        md.mouse_click(row.center())
            .iter()
            .any(|m| matches!(m, Message::Markdown(_, M::StartScreen)))
    );

    let mut photo = photo_app(1040.);
    photo.send_image(I::ToggleOverflow);
    let row = label_bounds(&mut photo, &label).expect("Photo Start Screen");
    assert!(
        photo
            .mouse_click(row.center())
            .iter()
            .any(|m| matches!(m, Message::Image(_, I::StartScreen)))
    );
}
