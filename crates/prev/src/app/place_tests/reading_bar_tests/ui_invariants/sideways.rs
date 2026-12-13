//! Actual menu widgets, timed redraws and pointer events in an offscreen window.
use super::*;
use prev::ui::reading::controls::{Control, MODES, Pane, Rate};
use prev_store::settings::{LinkedScrollMode, SplitOrientation};

fn open(app: &mut App) {
    app.deliver(vec![Message::Pdf(
        app.doc(),
        P::Overflow(Some(pdf_window::Bar::Main)),
    )]);
    app.settle(vec![]);
}

fn at(app: &mut App, label: &str) -> Rectangle {
    label_bounds(app, label).unwrap_or_else(|| panic!("Missing {label}"))
}

fn redraw(app: &mut App, instant: Instant) {
    let events = app.pass(&[Event::Window(window::Event::RedrawRequested(instant))]);
    app.deliver(events);
}

fn rest(app: &mut App, name: &str, help: &str) {
    let row = at(app, name);
    move_pointer(app, row.center());
    assert!(
        label_bounds(app, help).is_none(),
        "{name} explained on entry"
    );
    let start = Instant::now();
    redraw(app, start + Duration::from_millis(525));
    assert!(
        label_bounds(app, help).is_none(),
        "{name} interrupted a quick hover"
    );
    redraw(app, start + Duration::from_millis(725));
    let card = at(app, help);
    assert!(
        !card.contains(row.center())
            && card.x >= 0.
            && card.y >= 0.
            && card.x + card.width <= app.size.width
            && card.y + card.height <= app.size.height,
        "{name} at {row:?}, help {card:?}, window {:?}",
        app.size
    );
    assert!(matches!(
        reading_cursor(app),
        mouse::Interaction::Pointer | mouse::Interaction::Idle
    ));
}

#[test]
fn ui_invariant_all_more_flyouts_use_the_left_seam_without_losing_clicks() {
    for width in [420., 510., 1100.] {
        let mut app = fixture(width);
        app.frame(TITLE_BAR, Size::new(width, 780.), false);
        open(&mut app);
        for (parent, child) in [
            ("Page Layout", "Two Pages"),
            ("Paper", "Night"),
            ("Split View", "Top & Bottom"),
            ("Reading Locks", "Lock Zoom"),
            ("Page Tools", "Rotate Left"),
            ("Open File", "Open in New Tab"),
        ] {
            let anchor = at(&mut app, parent);
            move_pointer(&mut app, anchor.center());
            let target = at(&mut app, child);
            assert!(
                target.x + target.width < anchor.x,
                "{width} {child} {target:?} beside {anchor:?}"
            );
            assert_eq!(at(&mut app, parent), anchor, "{width} {parent} moved");
            let mut x = anchor.center_x();
            while x > target.center_x() {
                x -= 5.;
                move_pointer(&mut app, iced::Point::new(x, anchor.center_y()));
            }
            move_pointer(&mut app, target.center());
            assert_eq!(at(&mut app, child), target, "{width} lost {parent}");
            assert!(matches!(
                reading_cursor(&mut app),
                mouse::Interaction::Pointer | mouse::Interaction::Idle
            ));
            move_pointer(&mut app, iced::Point::new(width - 62., 35.));
            assert!(
                label_bounds(&mut app, child).is_none(),
                "{parent} stayed open after exit"
            );
        }
    }
}

#[test]
fn ui_invariant_delayed_menu_help_survives_redraw_and_yields_to_the_click() {
    for width in [420., 1120.] {
        let mut app = fixture(width);
        open(&mut app);
        toolbar_click_label(&mut app, "Reading Locks");
        let help = Control::Vertical.help();
        rest(&mut app, "Lock Vertical Scroll", help);
        toolbar_click_label(&mut app, "Lock Vertical Scroll");
        assert!(app.prev.menu_state().reading.locks.vertical);
        assert!(label_bounds(&mut app, help).is_none());
        toolbar_click_label(&mut app, "Page Layout");
        let gap =
            prev::ui::reading::controls::margin_help(prev_store::settings::WidthMargins::Wide);
        rest(&mut app, "Wide", gap);
        let speed = at(&mut app, "Slow").center();
        move_pointer(&mut app, speed);
        assert!(label_bounds(&mut app, gap).is_none());
        rest(
            &mut app,
            "Slow",
            prev::ui::reading::controls::SPEEDS[0].help(),
        );
    }
}

#[test]
fn ui_invariant_more_command_help_is_quiet_and_yields_to_the_open_panel() {
    for (i, mut app) in [
        fixture(1040.),
        markdown_app(1040.),
        photo_app(1040.),
        svg_app(1040.),
    ]
    .into_iter()
    .enumerate()
    {
        let doc = app.doc();
        app.frame(TITLE_BAR, Size::new(1040., 765.), false);
        app.deliver(vec![match i {
            0 => Message::Pdf(doc, P::Overflow(Some(pdf_window::Bar::Main))),
            1 => Message::Markdown(doc, M::More(true)),
            _ => Message::Image(doc, I::ToggleOverflow),
        }]);
        app.settle(vec![]);
        let help = "Point things out without leaving marks on the document.";
        rest(&mut app, "Laser Pointer", help);
        let hint = at(&mut app, help);
        let row = at(&mut app, "Laser Pointer");
        assert!(hint.x + hint.width + 20. < row.x, "{i} {hint:?} {row:?}");
        toolbar_click_label(&mut app, "Split View");
        let choice = at(&mut app, "Side by Side");
        assert!(label_bounds(&mut app, help).is_none());
        move_pointer(&mut app, row.center());
        redraw(&mut app, Instant::now() + Duration::from_secs(1));
        assert!(
            label_bounds(&mut app, help).is_none(),
            "help covers pinned options in reader {i}"
        );
        assert_eq!(at(&mut app, "Side by Side"), choice);
    }

    let mut app = fixture(900.);
    open(&mut app);
    rest(
        &mut app,
        "Add Note",
        "Click the page where you want to leave a note.",
    );
    rest(
        &mut app,
        "Bookmark This Page",
        "Keep a shortcut to this page in Bookmarks.",
    );
    toolbar_click_label(&mut app, "Bookmark This Page");
    open(&mut app);
    assert!(label_bounds(&mut app, "Remove Bookmark").is_some());

    #[cfg(target_os = "macos")]
    {
        toolbar_click_label(&mut app, "Open File");
        toolbar_click_label(&mut app, "Open in New Window");
        rest(
            &mut app,
            "Open from Finder…",
            "Choose a file to open in a separate window.",
        );
        capture(&mut app, "open-context.png");
    }
}

fn compare() -> App {
    let mut app = fixture(1152.);
    let active = app.doc();
    app.prev.settings_path = Some(app._dir.path().join("split.toml"));
    let first = paired_pdfs::add(&mut app, "Response Sheets.pdf", &[(526, 714); 8]);
    app.deliver(vec![Message::Strip(
        app.id,
        tabs::StripMessage::Select(active),
    )]);
    finish(&mut app);
    app.frame(TITLE_BAR, Size::new(1152., 778.), false);
    open(&mut app);
    toolbar_click_label(&mut app, "Split View");
    toolbar_click_label(&mut app, "Side by Side");
    let ticket = app.prev.windows[&app.id].choosing().unwrap().ticket;
    app.deliver(vec![Message::Choose(ticket, paired::Choice::Tab(first))]);
    finish(&mut app);
    assert_eq!(app.doc(), active);
    app
}

fn select_rate(app: &mut App, label: &str, side: Pane) {
    let speeds = laid_out_labels(app)
        .into_iter()
        .filter_map(|(s, b)| (s == label).then_some(b))
        .collect::<Vec<_>>();
    assert_eq!(speeds.len(), 2, "{label}");
    assert!(speeds[0].y < speeds[1].y);
    toolbar_click(app, speeds[side as usize].center());
}

fn rates(app: &mut App) {
    open(app);
    toolbar_click_label(app, "Split View");
    assert!(label_bounds(app, "Left speed").is_none());
    toolbar_click_label(app, "Link Scrolling");
    assert!(app.prev.menu_state().linked);
    assert!(label_bounds(app, "Left speed").is_some());
    assert!(label_bounds(app, "Right speed").is_some());
    toolbar_click_label(app, "Keep Pages Aligned");
    let state = app.prev.menu_state();
    assert_eq!(state.reading.mode, LinkedScrollMode::MatchPagePosition);
    select_rate(app, "0.5×", Pane::Second);
    select_rate(app, "1.5×", Pane::First);
    assert_eq!(
        app.prev.menu_state().reading.linked.rates,
        [Rate::OneAndHalf, Rate::Half]
    );
}

#[test]
fn ui_invariant_linked_speeds_are_clickable_for_both_panes_and_follow_their_files() {
    let mut app = compare();
    rates(&mut app);
    assert_scene_text_enclosure(&mut app, "Linked Split View");
    rest(&mut app, "Keep Pages Aligned", MODES[1].help());
    toolbar_click_label(&mut app, "Top & Bottom");
    finish(&mut app);
    assert_eq!(
        app.prev.menu_state().split_active,
        Some(SplitOrientation::Horizontal)
    );
    open(&mut app);
    toolbar_click_label(&mut app, "Split View");
    for name in ["Top speed", "Bottom speed"] {
        at(&mut app, name);
    }
    toolbar_click_label(&mut app, "Swap Sides");
    let flipped = [Rate::Half, Rate::OneAndHalf];
    assert_eq!(app.prev.menu_state().reading.linked.rates, flipped);
    open(&mut app);
    toolbar_click_label(&mut app, "Split View");
    toolbar_click_label(&mut app, "Link Scrolling");
    assert!(label_bounds(&mut app, "Bottom speed").is_none());
    toolbar_click_label(&mut app, "Link Scrolling");
    assert_eq!(app.prev.menu_state().reading.linked.rates, flipped);
    toolbar_click_label(&mut app, "Close Split View");
    assert!(!app.prev.menu_state().linked);
    assert_eq!(app.prev.menu_state().reading.linked.rates, [Rate::One; 2]);
}

fn capture(app: &mut App, label: &str) {
    if let Some(folder) = std::env::var_os("COVE_MENU_EVIDENCE") {
        let theme = app.prev.theme.clone();
        render_with_theme(app, theme, Path::new(&folder), label);
    }
}

#[test]
fn ui_invariant_markup_more_closes_its_tools_before_drawing() {
    use prev::pdf::{markup::Tool, viewer::editing::EditMessage};
    let mut app = markup_overflow(1100., 750.);
    toolbar_click_label(&mut app, &prev::fl!("markup-more-extras"));
    rest(
        &mut app,
        &prev::fl!("markup-tool-area"),
        "Drag to select a rectangular part of the page.",
    );
    toolbar_click_label(&mut app, &prev::fl!("markup-more-extras"));
    toolbar_click_label(&mut app, &prev::fl!("markup-text-style"));
    assert!(label_bounds(&mut app, "Courier").is_some());
    app.deliver(vec![Message::Pdf(
        app.doc(),
        P::Edit(EditMessage::SetTool(Tool::Draw)),
    )]);
    app.settle(vec![]);
    assert!(!app.pdf().overflow_shown());
    assert!(label_bounds(&mut app, "Courier").is_none());
    if std::env::var_os("COVE_INK_MEASURE").is_some() {
        // Build the actual window, including the visible marking strip.
        // Excludes rendering and input-to-screen display time.
        let mut elapsed = Vec::new();
        for _ in 0..160 {
            let start = Instant::now();
            std::hint::black_box(app.pass(&[]));
            elapsed.push(start.elapsed().as_micros());
        }
        elapsed.sort_unstable();
        eprintln!(
            "Marking strip layout median {} μs, p95 {} μs",
            elapsed[80], elapsed[152]
        );
    }
}

#[test]
fn ui_invariant_markup_more_shares_the_free_column_with_reading_groups() {
    use prev_store::settings::MarkupItem;
    let mut app = fixture(420.);
    app.frame(TITLE_BAR, Size::new(420., 850.), false);
    app.prev.settings_path = Some(app._dir.path().join("toolbar-settings.toml"));
    let mut right = TOOLS_RIGHT.to_vec();
    let shape = MarkupItem::Shape.toolbar_key().unwrap();
    right.push(&shape);
    set_toolbar_layout(&mut app, TOOLS_LEFT, &right);
    open(&mut app);
    capture(&mut app, "reading-custom.png");
    let shape = prev::fl!("reading-shape");
    let star = prev::fl!("markup-shape-star");
    let rectangle = prev::fl!("markup-shape-rectangle");
    for (branch, choice) in [
        ("Page Layout", "Two Pages"),
        ("Open File", "Open in New Tab"),
        ("Page Tools", "Rotate Left"),
    ] {
        toolbar_click_label(&mut app, &shape);
        assert!(label_bounds(&mut app, &star).is_some());
        assert!(label_bounds(&mut app, choice).is_none());
        toolbar_click_label(&mut app, branch);
        assert!(label_bounds(&mut app, choice).is_some(), "{branch}");
        assert!(
            label_bounds(&mut app, &rectangle).is_none(),
            "Shape overlaps {branch}"
        );
    }
}

#[test]
fn ui_invariant_markup_more_hidden_tools_keep_their_popovers_beside_the_menu() {
    use prev::pdf::{markup::Tool, viewer::editing::EditMessage};
    use prev_store::settings::{MarkupBar, MarkupItem};
    load_ui_fonts();
    for width in [1100., 420.] {
        let mut app = fixture(width);
        app.frame(TITLE_BAR, Size::new(width, 520.), false);
        let doc = app.doc();
        let mut layout = MarkupBar::default();
        layout
            .items
            .retain(|item| !matches!(item, MarkupItem::Shape | MarkupItem::Pen));
        app.prev.pdf_mut(doc).unwrap().set_markup_layout(layout);
        let open = Message::Pdf(doc, P::Overflow(Some(pdf_window::Bar::Markup)));
        app.deliver(vec![
            Message::Pdf(doc, P::ToggleMarkupBar),
            Message::Pdf(doc, P::Edit(EditMessage::SetTool(Tool::Draw))),
            open.clone(),
        ]);
        app.settle(vec![]);
        assert!(label_bounds(&mut app, &prev::fl!("markup-more-shapes")).is_none());
        assert!(label_bounds(&mut app, &prev::fl!("markup-more-extras")).is_none());
        let shape = at(&mut app, &prev::fl!("reading-shape"));
        toolbar_click(&mut app, shape.center());
        capture(&mut app, &format!("hidden-shapes-{width}.png"));
        let rect = at(&mut app, &prev::fl!("markup-shape-rectangle"));
        assert!(
            rect.x + rect.width < shape.x,
            "Rectangle {rect:?}, Shape {shape:?}"
        );
        assert!(label_bounds(&mut app, &prev::fl!("markup-shape-star")).is_some());
        toolbar_click(&mut app, rect.center());
        assert!(matches!(
            app.pdf().viewer().unwrap().edit.tool,
            Tool::Shape(_)
        ));
        assert!(!app.pdf().overflow_shown());
        app.deliver(vec![
            Message::Pdf(doc, P::Edit(EditMessage::SetTool(Tool::Draw))),
            open,
        ]);
        app.settle(vec![]);
        let pen = at(&mut app, &prev::fl!("reading-pen"));
        toolbar_click(&mut app, pen.center());
        capture(&mut app, &format!("hidden-pen-{width}.png"));
        let thickness = at(&mut app, &prev::fl!("markup-section-thickness"));
        assert!(
            thickness.x + thickness.width < pen.x,
            "Thickness {thickness:?}, Pen {pen:?}"
        );
        if width == 420. {
            app.frame(TITLE_BAR, Size::new(width, 320.), false);
            app.deliver(vec![Message::Pdf(
                doc,
                P::OpenColorPicker(
                    pdf_window::ColorPalette::Pen,
                    prev_pdf::annotation::Rgb::from_rgb8(255, 59, 48),
                ),
            )]);
            app.settle(vec![]);
            capture(&mut app, "pen-picker-short.png");
            let under = app.pdf().viewer().unwrap().view;
            app.pointer = mouse::Cursor::Available(iced::Point::new(126., 216.));
            app.settle(vec![Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels { x: 0., y: -410. },
            })]);
            capture(&mut app, "pen-picker-scrolled.png");
            assert_eq!(app.pdf().viewer().unwrap().view, under);
            let preset = at(&mut app, &prev::fl!("markup-pen-bold"));
            // Widget operations report row positions in the scrollable's
            // content coordinates. The actual click must use the visible point.
            let (card, _, offset) = app
                .scrollers()
                .into_iter()
                .find(|(bounds, _, offset)| {
                    bounds.x < 12. && (270. ..315.).contains(&bounds.width) && offset.y > 0.
                })
                .expect("expanded palette scrolls independently");
            let visible = preset.center() - offset;
            assert!(card.contains(visible) && preset.height >= 12., "{preset:?}");
            toolbar_click(&mut app, visible);
            assert_eq!(app.pdf().viewer().unwrap().edit.pen_style().line_width, 4.);
        }
    }
}

fn markup_overflow(width: f32, height: f32) -> App {
    let mut app = fixture(width);
    app.frame(TITLE_BAR, Size::new(width, height), false);
    app.deliver(vec![
        Message::Pdf(app.doc(), P::ToggleMarkupBar),
        Message::Pdf(app.doc(), P::Overflow(Some(pdf_window::Bar::Markup))),
    ]);
    app.settle(vec![]);
    let label = if label_bounds(&mut app, &prev::fl!("markup-more-extras")).is_some() {
        prev::fl!("markup-more-extras")
    } else {
        prev::fl!("markup-more-shapes")
    };
    let row = at(&mut app, &label);
    if row.center_y() > height - 16. {
        app.pointer = mouse::Cursor::Available(iced::Point::new(row.x, height - 50.));
        app.settle(vec![Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels {
                x: 0.,
                y: height * 0.65 - row.center_y(),
            },
        })]);
    }
    let anchor = at(&mut app, &label);
    assert!(
        anchor.center_y() < height - 10.,
        "Marking tools should scroll into view at {width}: {anchor:?}"
    );
    toolbar_click(&mut app, anchor.center());
    app
}

#[test]
fn ui_invariant_markup_more_keeps_the_palette_and_its_styles_in_the_window() {
    load_ui_fonts();
    for (width, height) in [(1100., 770.), (420., 620.), (420., 320.)] {
        let mut app = markup_overflow(width, height);
        capture(&mut app, &format!("shapes-{width}-{height}.png"));
        let choices = label_bounds(&mut app, &prev::fl!("markup-more-extras"))
            .unwrap_or_else(|| at(&mut app, &prev::fl!("markup-more-shapes")));
        let star = prev::fl!("markup-shape-star");
        let shape = at(&mut app, &star);
        assert!(shape.x >= 0. && shape.x + shape.width < choices.x);
        rest(&mut app, &star, &prev::fl!("markup-extra-star"));
        capture(&mut app, &format!("star-{width}-{height}.png"));
        let style = at(&mut app, &prev::fl!("markup-shape-style"));
        assert!(style.y + style.height <= height, "{style:?}");
        move_pointer(&mut app, style.center());
        capture(&mut app, &format!("style-{width}-{height}.png"));
        let dashed = at(&mut app, &prev::fl!("markup-dashed"));
        assert!(dashed.x >= 0. && dashed.x + dashed.width < style.x);
        assert_eq!(at(&mut app, &prev::fl!("markup-shape-style")), style);
        let fill = at(&mut app, &prev::fl!("markup-fill-color"));
        assert!(
            fill.y + fill.height + 23. < height,
            "Fill choices offscreen: {fill:?}"
        );
        for width in ["0.5 pt", "1 pt", "2 pt", "3 pt", "5 pt", "8 pt"] {
            let cell = at(&mut app, width);
            assert!(cell.y >= 54. && cell.x >= 0. && cell.x + cell.width < style.x);
        }
        toolbar_click_label(&mut app, "5 pt");
        assert_eq!(app.pdf().viewer().unwrap().edit.style.line_width, 5.);
        toolbar_click(&mut app, dashed.center());
        assert!(app.pdf().viewer().unwrap().edit.style.dashed);
        capture(&mut app, &format!("dashed-{width}-{height}.png"));
        let type_row = at(&mut app, &prev::fl!("markup-text-style"));
        assert!(type_row.y + type_row.height < height, "{type_row:?}");
        toolbar_click(&mut app, type_row.center());
        let courier = at(&mut app, "Courier");
        assert!(courier.x + courier.width < type_row.x);
        capture(&mut app, &format!("font-{width}-{height}.png"));
        toolbar_click(&mut app, courier.center());
        assert_eq!(
            app.pdf().viewer().unwrap().edit.text_style.font,
            prev_pdf::annotation::Font::Courier
        );
        assert_scene_text_enclosure(&mut app, "Style menu beside the markup tools");
    }
}

#[test]
fn ui_invariant_short_linked_split_scrolls_only_its_own_options() {
    let mut app = compare();
    rates(&mut app);
    app.frame(TITLE_BAR, Size::new(420., 320.), false);
    finish(&mut app);
    capture(&mut app, "linked-short.png");
    rest(&mut app, "Keep Pages Aligned", MODES[1].help());
    capture(&mut app, "short-help.png");
    let card = at(&mut app, MODES[1].help());
    assert!(
        card.y + card.height < 54.
            && (!cfg!(target_os = "macos") || card.x >= 82.)
            && card.x + card.width <= app.size.width - 60.,
        "The menus fill the window. The hint must clear both panes and the window buttons: {card:?}"
    );
    assert_scene_text_enclosure(&mut app, "Narrow linked controls");
    let source = app.pdf().viewer().unwrap().view.y;
    let rate = at(&mut app, "Left speed");
    let before = menu_scroll(&mut app);
    let anchor = at(&mut app, "Split View");
    let flyout = |app: &mut App| {
        app.scrollers()
            .into_iter()
            .find(|(b, c, _)| b.x < 12. && b.width < 200. && c.height > b.height + 4.)
            .expect("scrollable flyout")
    };
    let (area, _, initial) = flyout(&mut app);
    assert!(area.y >= 54. && area.y + area.height <= 320., "{area:?}");
    assert!(area.contains(rate.center()), "{area:?} {rate:?}");
    app.pointer = mouse::Cursor::Available(rate.center());
    app.settle(vec![Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x: 0., y: -150. },
    })]);
    let (_, _, after) = flyout(&mut app);
    capture(&mut app, "linked-scrolled.png");
    assert!(after.y > initial.y, "{initial:?} -> {after:?}");
    assert_eq!(before, menu_scroll(&mut app));
    let mut close = at(&mut app, "Close Split View");
    // The operating tree reports content coordinates, before the scroller's translation.
    close.y -= after.y;
    assert!(
        area.contains(close.center()),
        "close {close:?}, area {area:?}"
    );
    assert_eq!(anchor, at(&mut app, "Split View"));
    assert_eq!(source, app.pdf().viewer().unwrap().view.y);
    toolbar_click(&mut app, close.center());
    assert!(app.prev.menu_state().split_active.is_none());
}

#[test]
fn ui_invariant_sideways_in_every_reader_at_minimum_width() {
    let pdf = &[
        "Page Layout",
        "Paper",
        "Split View",
        "Reading Locks",
        "Page Tools",
        "Open File",
    ][..];
    let md = &[
        "Page Layout",
        "Paper",
        "Split View",
        "Reading Locks",
        "Open File",
    ][..];
    let photo = &[
        "Image Display",
        "Canvas Backdrop",
        "Split View",
        "Reading Locks",
        "Image Tools",
        "Open File",
    ][..];
    let svg = &[
        "Image Display",
        "Canvas Backdrop",
        "Split View",
        "Reading Locks",
        "Open File",
    ][..];
    for (i, (mut app, groups)) in [
        (fixture(420.), pdf),
        (markdown_app(420.), md),
        (photo_app(420.), photo),
        (svg_app(420.), svg),
    ]
    .into_iter()
    .enumerate()
    {
        let doc = app.doc();
        app.frame(TITLE_BAR, Size::new(420., 725.), false);
        app.deliver(vec![match i {
            0 => Message::Pdf(doc, P::Overflow(Some(pdf_window::Bar::Main))),
            1 => Message::Markdown(doc, M::More(true)),
            _ => Message::Image(doc, I::ToggleOverflow),
        }]);
        app.settle(vec![]);
        for &group in groups {
            let parent = at(&mut app, group);
            toolbar_click(&mut app, parent.center());
            let tag = format!("{i}-{}.png", group.replace(' ', "-"));
            capture(&mut app, &tag);
            assert_scene_text_enclosure(&mut app, &tag);
            assert!(
                laid_out_labels(&mut app)
                    .iter()
                    .any(|(_, b)| b.x + b.width < parent.x - 8. && b.y >= 65.),
                "{tag} opens to the left"
            );
            assert_eq!(parent, at(&mut app, group), "{tag} moves the parent");
        }
    }
}

#[test]
fn ui_invariant_laser_and_reading_defaults_wait_before_explaining() {
    use prev::pdf::window::laser::Event as Laser;
    let mut app = fixture(1000.);
    app.shortcut(Action::LaserPointer);
    app.deliver(vec![Message::Pdf(app.doc(), P::Laser(Laser::Button))]);
    app.settle(vec![]);
    rest(
        &mut app,
        "Off",
        "Hide the laser dot when the pointer leaves the window.",
    );
    capture(&mut app, "laser-bounce-help.png");
    app.deliver(vec![Message::Pdf(app.doc(), P::Laser(Laser::CloseOptions))]);
    app.prev.windows.get_mut(&app.id).unwrap().settings_open = true;
    app.prev.settings_tab = settings_view::SettingsTab::Reading;
    app.frame(TITLE_BAR, Size::new(1000., 800.), false);
    rest(&mut app, "Same Distance", MODES[0].help());
    capture(&mut app, "settings-alignment-help.png");
}

pub(super) fn pictures(out: &Path, light: Theme, dark: Theme) {
    let mut marks = markup_overflow(420., 320.);
    toolbar_click_label(&mut marks, &prev::fl!("markup-shape-style"));
    toolbar_click_label(&mut marks, &prev::fl!("markup-dashed"));
    render_with_theme(
        &mut marks,
        dark.clone(),
        out,
        "48-narrow-shape-style-dark.png",
    );
    let mut marks = markup_overflow(1100., 720.);
    rest(
        &mut marks,
        &prev::fl!("markup-shape-star"),
        &prev::fl!("markup-extra-star"),
    );
    render_with_theme(
        &mut marks,
        light.clone(),
        out,
        "48-markup-star-help-light.png",
    );
    toolbar_click_label(&mut marks, &prev::fl!("markup-text-style"));
    render_with_theme(&mut marks, light.clone(), out, "48-markup-fonts-light.png");

    let mut menu = fixture(1096.);
    open(&mut menu);
    rest(
        &mut menu,
        "Add Note",
        "Click the page where you want to leave a note.",
    );
    render_with_theme(&mut menu, light.clone(), out, "32-note-help-light.png");

    let mut app = compare();
    render_with_theme(&mut app, light.clone(), out, "33-two-documents-light.png");
    rates(&mut app);
    render_with_theme(&mut app, light.clone(), out, "33-linked-speeds-light.png");
    rest(&mut app, "Keep Pages Aligned", MODES[1].help());
    render_with_theme(&mut app, light.clone(), out, "33-linked-help-light.png");
    render_with_theme(&mut app, dark.clone(), out, "33-linked-help-dark.png");
    toolbar_click_label(&mut app, "Top & Bottom");
    finish(&mut app);
    open(&mut app);
    toolbar_click_label(&mut app, "Split View");
    render_with_theme(&mut app, dark.clone(), out, "34-stacked-speeds-dark.png");
    app.frame(TITLE_BAR, Size::new(420., 320.), false);
    finish(&mut app);
    rest(&mut app, "Keep Pages Aligned", MODES[1].help());
    render_with_theme(&mut app, dark, out, "34-short-linked-help-dark.png");
    let mut narrow = fixture(420.);
    narrow.frame(TITLE_BAR, Size::new(420., 590.), false);
    open(&mut narrow);
    toolbar_click_label(&mut narrow, "Page Layout");
    render_with_theme(&mut narrow, light, out, "34-narrow-layout-light.png");
}
