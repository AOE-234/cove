//! Premium pass C (reading and Start fixes from the on-screen audit): the
//! fixes checked on real laid-out and drawn windows. Synthetic files only.

use super::premium_c_pictures::notes_app;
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

/// C1: every contents row shows its heading's own text (at least the first
/// word), cut only at the end with one "…"; never a bare "…" and never cut in
/// the middle like a file name.
#[test]
fn ui_invariant_markdown_contents_rows_show_their_headings() {
    let mut md = notes_app(1040.);
    md.deliver(vec![Message::Markdown(md.doc(), M::Outline)]);
    md.settle(vec![]);
    let rows: Vec<String> = inspect_geometry(&mut md)
        .texts
        .into_iter()
        .filter(|(_, bounds)| bounds.x < 232. && bounds.y > 54.)
        .map(|(text, _)| text)
        .collect();
    assert!(!rows.iter().any(|row| row.trim() == "…" || row.contains("...")), "{rows:?}");
    for heading in HEADINGS {
        let first_word = heading.split_whitespace().next().unwrap();
        let row = rows
            .iter()
            .find(|row| row.starts_with(first_word) && heading.starts_with(row.trim_end_matches('…')))
            .unwrap_or_else(|| panic!("no contents row for {heading:?} in {rows:?}"));
        if row != heading {
            assert!(row.ends_with('…') && row.matches('…').count() == 1, "{row:?}");
        }
    }
}

/// C2: in Focused mode the reading column sits in the middle of the page,
/// left and right margins equal, even maximised on a wide screen; Full uses
/// the full width. Measured on the drawn window by the table header, which
/// spans the column's whole width.
#[test]
fn ui_invariant_markdown_focused_column_is_centred() {
    let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);
    let header = ui::Scheme::of(&theme).surface_container_highest.into_rgba8();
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
    let mut md = notes_app(1920.);
    let (left, right) = column(&mut md);
    let (margin_left, margin_right) = (left, md.size.width - right);
    assert!(
        (margin_left - margin_right).abs() <= 2.,
        "Focused column is not centred: {margin_left:.1} pt left, {margin_right:.1} pt right"
    );
    assert!(margin_left > 400., "the column still hugs the left edge: {margin_left:.1}");
    md.deliver(vec![Message::Markdown(md.doc(), M::ToggleFullWidth)]);
    md.settle(vec![]);
    let (left, right) = column(&mut md);
    assert!(left <= 41. && right >= md.size.width - 41., "Full keeps the full width: {left}..{right}");
    // With the contents list open, the column is centred in the room beside it.
    md.deliver(vec![Message::Markdown(md.doc(), M::ToggleFullWidth)]);
    md.deliver(vec![Message::Markdown(md.doc(), M::Outline)]);
    md.settle(vec![]);
    let (left, right) = column(&mut md);
    let (beside_left, beside_right) = (left - 232., md.size.width - right);
    assert!(
        (beside_left - beside_right).abs() <= 2.,
        "beside the contents: {beside_left:.1} pt left, {beside_right:.1} pt right"
    );
}

/// C3: Start's List names an SVG "SVG", not "Photo".
#[test]
fn ui_invariant_start_names_svg_drawings_svg() {
    let mut start = start_app(960., false);
    let drawing = start._dir.path().join("Metabolic Pathway Diagram.svg");
    std::fs::write(&drawing, SAMPLE_SVG).unwrap();
    let photo = start._dir.path().join("Bench.png");
    ::image::RgbaImage::from_pixel(8, 8, ::image::Rgba([200, 120, 90, 255]))
        .save(&photo)
        .unwrap();
    start.recent(&[drawing, photo]);
    start.deliver(vec![Message::StartView(start.id, prev_store::settings::StartView::List)]);
    start.settle(vec![]);
    let texts: Vec<String> = inspect_geometry(&mut start)
        .texts
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert!(texts.iter().any(|t| t == "SVG"), "{texts:?}");
    assert_eq!(texts.iter().filter(|t| *t == "Photo").count(), 1, "{texts:?}");
}

/// The most contrasting pixel of the ink inside `bounds` against `paper`.
fn ink_contrast(rgba: &[u8], width: u32, bounds: Rectangle, paper: Color) -> f32 {
    let mut best = 1.0f32;
    let x0 = (bounds.x * 2.).floor().max(0.) as u32;
    let x1 = ((bounds.x + bounds.width) * 2.).ceil() as u32;
    let y0 = (bounds.y * 2.).floor().max(0.) as u32;
    let y1 = ((bounds.y + bounds.height) * 2.).ceil() as u32;
    for y in y0..y1 {
        for x in x0..x1.min(width) {
            let i = ((y * width + x) * 4) as usize;
            let Some(p) = rgba.get(i..i + 3) else { continue };
            let c = Color::from_rgb8(p[0], p[1], p[2]);
            best = best.max(ui::scheme::contrast_ratio(c, paper) as f32);
        }
    }
    best
}

/// C6: with nothing to undo, the More menu's Undo row and its ⌘Z hint are
/// both drawn in the disabled colour; with something to undo both are not.
#[test]
fn ui_invariant_disabled_more_menu_rows_dim_their_shortcut() {
    use pdf_window::{Bar, Message as P};
    load_ui_fonts();
    let cove_light = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);
    let mut pdf = App::open_pdf("Review.pdf", five_pages);
    pdf.deliver(vec![Message::Pdf(pdf.doc(), P::Overflow(Some(Bar::Main)))]);
    pdf.settle(vec![]);
    let undo = prev::fl!("pdf-undo");
    let key = prev::shortcuts::label(prev::shortcuts::Action::Undo).unwrap();
    let label = label_bounds(&mut pdf, &undo).expect("Undo row");
    let hint = laid_out_labels(&mut pdf)
        .into_iter()
        .find(|(text, bounds)| *text == key && (bounds.center_y() - label.center_y()).abs() < 4.)
        .map(|(_, bounds)| bounds)
        .expect("Undo's shortcut");
    let menu = ui::Scheme::of(&cove_light).menu;
    let (w, _, rgba) = render_app_rgba(&mut pdf, cove_light);
    let (label_ink, hint_ink) = (
        ink_contrast(&rgba, w, label, menu),
        ink_contrast(&rgba, w, hint, menu),
    );
    assert!(
        hint_ink <= label_ink + 0.6,
        "disabled ⌘Z hint is brighter than its label: {hint_ink:.2} vs {label_ink:.2}"
    );
    assert!(hint_ink < 4.0, "disabled ⌘Z hint stays at full strength: {hint_ink:.2}");
}

/// C6: menu and button labels use the single "…" character, never "...".
#[test]
fn ui_invariant_labels_use_the_ellipsis_character() {
    let english = include_str!("../../../../../../../i18n/en/prev.ftl");
    for line in english.lines() {
        if line.starts_with('#') || line.contains("[FILE]...") {
            continue;
        }
        assert!(!line.contains("..."), "three dots in {line:?}");
    }
}

/// C7: Settings > General names the Share menu button for what it does.
#[test]
fn ui_invariant_settings_share_button_and_light_only_tone() {
    let mut start = start_app(960., false);
    start.prev.windows.get_mut(&start.id).unwrap().settings_open = true;
    start.prev.settings_tab = settings_view::SettingsTab::General;
    start.settle(vec![]);
    let texts: Vec<String> = laid_out_labels(&mut start).into_iter().map(|(t, _)| t).collect();
    assert!(
        texts.iter().any(|t| t == "Customize Share Menu…"),
        "{texts:?}"
    );
    assert!(!texts.iter().any(|t| t.starts_with("Customize Toolbar")), "{texts:?}");
    // Appearance in dark mode: the light-only paper tone says so.
    start.prev.settings_tab = settings_view::SettingsTab::Appearance;
    start.prev.theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, true, true);
    start.settle(vec![]);
    let texts: Vec<String> = laid_out_labels(&mut start).into_iter().map(|(t, _)| t).collect();
    assert!(texts.iter().any(|t| t == "Used in light mode."), "{texts:?}");
    assert!(texts.iter().any(|t| t == "Soft Stone"), "{texts:?}");
    start.prev.theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);
    start.settle(vec![]);
    let texts: Vec<String> = laid_out_labels(&mut start).into_iter().map(|(t, _)| t).collect();
    assert!(!texts.iter().any(|t| t == "Used in light mode."), "{texts:?}");
}

/// C7: with outside control off, the permission switches cannot be changed
/// and keep their stored values; on, they can.
#[test]
fn ui_invariant_agent_switches_are_disabled_while_outside_control_is_off() {
    let mut start = start_app(960., false);
    start.prev.windows.get_mut(&start.id).unwrap().settings_open = true;
    start.prev.settings_tab = settings_view::SettingsTab::AssistantAgents;
    start.prev.settings.outside_control = false;
    start.settle(vec![]);
    let reading = prev::fl!("settings-ask-reading");
    let row = label_bounds(&mut start, &reading).expect("the reading switch's label");
    let before = start.prev.settings.ask_before.clone();
    // The switch sits at the right end of its row, inside the 520-point card.
    let card_right = (start.size.width + 520.) / 2. - 24.;
    let switch = iced::Point::new(card_right - 20., row.center_y());
    toolbar_click(&mut start, switch);
    assert_eq!(start.prev.settings.ask_before, before, "a switch changed while off");
    start.prev.settings.outside_control = true;
    start.settle(vec![]);
    toolbar_click(&mut start, switch);
    assert_ne!(start.prev.settings.ask_before, before, "the switch did not change when on");
}

/// C9: every document's More menu starts with Start Screen, which asks the
/// app to show Start.
#[test]
fn ui_invariant_more_menus_offer_start_screen_first() {
    use pdf_window::{Bar, Message as P};
    let label = prev::fl!("menu-start-screen");
    assert_eq!(label, "Start Screen");
    let mut pdf = App::open_pdf("Review.pdf", five_pages);
    pdf.deliver(vec![Message::Pdf(pdf.doc(), P::Overflow(Some(Bar::Main)))]);
    pdf.settle(vec![]);
    let start_row = label_bounds(&mut pdf, &label).expect("PDF More menu: Start Screen");
    let undo = label_bounds(&mut pdf, &prev::fl!("pdf-undo")).unwrap();
    assert!(start_row.y < undo.y, "Start Screen is near the top");
    let got = click_label(&mut pdf, &label);
    assert!(got.iter().any(|m| matches!(m, P::StartScreen)), "{got:?}");

    let mut md = markdown_app(1040.);
    md.deliver(vec![Message::Markdown(md.doc(), M::More(true))]);
    md.settle(vec![]);
    let row = label_bounds(&mut md, &label).expect("Markdown More menu: Start Screen");
    let got = md.mouse_click(row.center());
    assert!(
        got.iter().any(|m| matches!(m, Message::Markdown(_, M::StartScreen))),
        "{got:?}"
    );

    let mut photo = photo_app(1040.);
    photo.deliver(vec![Message::Image(photo.doc(), I::ToggleOverflow)]);
    photo.settle(vec![]);
    let row = label_bounds(&mut photo, &label).expect("Photo More menu: Start Screen");
    let got = photo.mouse_click(row.center());
    assert!(
        got.iter().any(|m| matches!(m, Message::Image(_, I::StartScreen))),
        "{got:?}"
    );
}

impl App {
    /// Presses and releases at `point`, returning what the window sent.
    fn mouse_click(&mut self, point: iced::Point) -> Vec<Message> {
        self.pointer = mouse::Cursor::Available(point);
        let mut sent = self.pass(&[Event::Mouse(mouse::Event::CursorMoved { position: point })]);
        sent.extend(self.pass(&[
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ]));
        sent
    }
}
