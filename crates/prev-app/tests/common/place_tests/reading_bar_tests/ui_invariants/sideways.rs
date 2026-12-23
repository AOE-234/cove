//! Sideways flyout menus, delayed hover help, linked speeds, markup overflow
//! palettes, and their audit sheet pictures.
use super::*;
use prev::ui::reading::controls::{Control, MODES, Pane, Rate};
use prev_store::settings::{LinkedScrollMode, SplitOrientation};

fn open(app: &mut App) {
    app.send_pdf(P::Overflow(Some(pdf_window::Bar::Main)));
}

fn open_more_for(app: &mut App, idx: usize) {
    let doc = app.doc();
    app.deliver(vec![match idx {
        0 => Message::Pdf(doc, P::Overflow(Some(pdf_window::Bar::Main))),
        1 => Message::Markdown(doc, M::More(true)),
        _ => Message::Image(doc, I::ToggleOverflow),
    }]);
    app.settle(vec![]);
}

fn at(app: &mut App, label: &str) -> Rectangle {
    label_bounds(app, label).unwrap_or_else(|| panic!("Missing {label}"))
}

fn redraw(app: &mut App, instant: Instant) {
    let events = app.pass(&[Event::Window(window::Event::RedrawRequested(instant))]);
    app.deliver(events);
}

fn wheel_at(app: &mut App, pos: iced::Point, dy: f32) {
    app.pointer = mouse::Cursor::Available(pos);
    app.settle(vec![Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x: 0., y: dy },
    })]);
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
        "{name} interrupted quick hover"
    );
    redraw(app, start + Duration::from_millis(725));
    let card = at(app, help);
    assert!(
        !card.contains(row.center())
            && card.x >= 0.
            && card.y >= 0.
            && card.x + card.width <= app.size.width
            && card.y + card.height <= app.size.height,
        "{name} help {card:?} in {:?}",
        app.size
    );
    assert!(matches!(
        reading_cursor(app),
        mouse::Interaction::Pointer | mouse::Interaction::Idle
    ));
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
    let ticket = app.window().choosing().unwrap().ticket;
    assert!(label_bounds(&mut app, "Link Scrolling").is_some());
    dispatch_real_escape(&mut app);
    app.deliver(vec![Message::Choose(ticket, paired::Choice::Tab(first))]);
    finish(&mut app);
    assert_eq!(app.doc(), active);
    app
}

pub(super) fn select_rate(app: &mut App, label: &str, side: Pane) {
    let speeds: Vec<_> = laid_out_labels(app)
        .into_iter()
        .filter_map(|(s, b)| (s == label).then_some(b))
        .collect();
    assert!(speeds.len() == 2 && speeds[0].y < speeds[1].y, "{label}");
    toolbar_click(app, speeds[side as usize].center());
}

fn rates(app: &mut App) {
    open(app);
    toolbar_click_label(app, "Split View");
    assert!(label_bounds(app, "Left speed").is_none());
    toolbar_click_label(app, "Link Scrolling");
    assert!(app.prev.menu_state().linked);
    assert!(
        label_bounds(app, "Left speed").is_some() && label_bounds(app, "Right speed").is_some()
    );
    toolbar_click_label(app, "Keep Pages Aligned");
    assert_eq!(
        app.prev.menu_state().reading.mode,
        LinkedScrollMode::MatchPagePosition
    );
    select_rate(app, "0.5×", Pane::Second);
    select_rate(app, "1.5×", Pane::First);
    assert_eq!(
        app.prev.menu_state().reading.linked.rates,
        [Rate::OneAndHalf, Rate::Half]
    );
}

fn markup_overflow(width: f32, height: f32) -> App {
    let mut app = fixture(width);
    app.frame(TITLE_BAR, Size::new(width, height), false);
    app.send_pdf_batch(vec![
        P::ToggleMarkupBar,
        P::Overflow(Some(pdf_window::Bar::Markup)),
    ]);
    let label = if label_bounds(&mut app, &prev::fl!("markup-more-extras")).is_some() {
        prev::fl!("markup-more-extras")
    } else {
        prev::fl!("markup-more-shapes")
    };
    let row = at(&mut app, &label);
    if row.center_y() > height - 16. {
        wheel_at(
            &mut app,
            iced::Point::new(row.x, height - 50.),
            height * 0.65 - row.center_y(),
        );
    }
    let anchor = at(&mut app, &label);
    assert!(anchor.center_y() < height - 10.);
    toolbar_click(&mut app, anchor.center());
    app
}

#[test]
fn ui_invariant_all_more_flyouts_seam_and_minimum_width_across_readers() {
    // Left seam traversal across widths in PDF.
    for width in [NARROWEST, 612., 1100.] {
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
            assert!(target.x + target.width < anchor.x && at(&mut app, parent) == anchor);
            let mut x = anchor.center_x();
            while x > target.center_x() {
                x -= 5.;
                move_pointer(&mut app, iced::Point::new(x, anchor.center_y()));
            }
            move_pointer(&mut app, target.center());
            assert_eq!(at(&mut app, child), target);
            assert!(matches!(
                reading_cursor(&mut app),
                mouse::Interaction::Pointer | mouse::Interaction::Idle
            ));
            move_pointer(&mut app, iced::Point::new(width - 62., 35.));
            assert!(label_bounds(&mut app, child).is_none());
        }
    }

    // All 4 readers at the smallest width open every sideways group cleanly.
    type ReaderGroups = (fn() -> App, &'static [&'static str]);
    let cases: &[ReaderGroups] = &[
        (
            || fixture(NARROWEST),
            &[
                "Page Layout",
                "Paper",
                "Split View",
                "Reading Locks",
                "Page Tools",
                "Open File",
            ],
        ),
        (
            || markdown_app(NARROWEST),
            &[
                "Page Layout",
                "Paper",
                "Split View",
                "Reading Locks",
                "Open File",
            ],
        ),
        (
            || photo_app(NARROWEST),
            &[
                "Image Display",
                "Canvas Backdrop",
                "Split View",
                "Reading Locks",
                "Image Tools",
                "Open File",
            ],
        ),
        (
            || svg_app(NARROWEST),
            &[
                "Image Display",
                "Canvas Backdrop",
                "Split View",
                "Reading Locks",
                "Open File",
            ],
        ),
    ];
    for (i, &(make, groups)) in cases.iter().enumerate() {
        let mut app = make();
        app.frame(TITLE_BAR, Size::new(NARROWEST, 725.), false);
        open_more_for(&mut app, i);
        for &group in groups {
            let parent = at(&mut app, group);
            toolbar_click(&mut app, parent.center());
            assert_scene_text_enclosure(&mut app, &format!("{i}-{group}"));
            assert!(
                laid_out_labels(&mut app)
                    .iter()
                    .any(|(_, b)| b.x + b.width < parent.x - 8. && b.y >= 65.)
            );
            assert_eq!(parent, at(&mut app, group));
        }
    }
}

#[test]
fn ui_invariant_delayed_menu_help_command_help_laser_and_reading_defaults() {
    use prev::pdf::window::laser::Event as Laser;
    use prev_store::settings::WidthMargins;

    for width in [NARROWEST, 1120.] {
        let mut app = fixture(width);
        open(&mut app);
        toolbar_click_label(&mut app, "Reading Locks");
        let help = Control::Vertical.help();
        rest(&mut app, "Lock Vertical Scroll", help);
        toolbar_click_label(&mut app, "Lock Vertical Scroll");
        assert!(
            app.prev.menu_state().reading.locks.vertical && label_bounds(&mut app, help).is_none()
        );
        toolbar_click_label(&mut app, "Page Layout");
        let gap = prev::ui::reading::controls::margin_help(WidthMargins::Wide);
        rest(&mut app, "Wide", gap);
        let extra = prev::ui::reading::controls::margin_help(WidthMargins::ExtraWide);
        rest(&mut app, "Extra Wide", extra);
        let speed = at(&mut app, "Slow").center();
        move_pointer(&mut app, speed);
        assert!(label_bounds(&mut app, gap).is_none() && label_bounds(&mut app, extra).is_none());
        rest(
            &mut app,
            "Slow",
            prev::ui::reading::controls::SPEEDS[0].help(),
        );
    }

    for (i, mut app) in [
        fixture(1040.),
        markdown_app(1040.),
        photo_app(1040.),
        svg_app(1040.),
    ]
    .into_iter()
    .enumerate()
    {
        app.frame(TITLE_BAR, Size::new(1040., 765.), false);
        open_more_for(&mut app, i);
        let help = "Point things out without leaving marks on the document.";
        rest(&mut app, "Laser Pointer", help);
        let (hint, row) = (at(&mut app, help), at(&mut app, "Laser Pointer"));
        assert!(hint.x + hint.width + 20. < row.x);
        toolbar_click(&mut app, row.center());
        assert!(label_bounds(&mut app, help).is_none());
        rest(&mut app, "Laser Pointer", "Put away the laser pointer.");
        toolbar_click(&mut app, row.center());
        toolbar_click_label(&mut app, "Split View");
        let choice = at(&mut app, "Side by Side");
        assert!(label_bounds(&mut app, help).is_none());
        move_pointer(&mut app, row.center());
        redraw(&mut app, Instant::now() + Duration::from_secs(1));
        assert!(label_bounds(&mut app, help).is_none() && at(&mut app, "Side by Side") == choice);
        for _ in 0..2 {
            toolbar_click(&mut app, row.center());
            assert_eq!(at(&mut app, "Side by Side"), choice);
        }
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
        "Add Bookmark",
        "Keep a shortcut to this page in Bookmarks.",
    );
    toolbar_click_label(&mut app, "Add Bookmark");
    open(&mut app);
    assert!(label_bounds(&mut app, "Remove Bookmark").is_some());
    {
        toolbar_click_label(&mut app, "Open File");
        toolbar_click_label(&mut app, "Open in New Window");
        rest(
            &mut app,
            "Open from File Explorer…",
            "Choose a file to open in a separate window.",
        );
    }

    let mut laser = fixture(1000.);
    laser.shortcut(Action::LaserPointer);
    laser.send_pdf(P::Laser(Laser::Button));
    rest(
        &mut laser,
        "Off",
        "Hide the laser dot when the pointer leaves the window.",
    );
    laser.send_pdf(P::Laser(Laser::CloseOptions));
    laser.prev.windows.get_mut(&laser.id).unwrap().settings_open = true;
    laser.prev.settings_tab = settings_view::SettingsTab::Reading;
    laser.frame(TITLE_BAR, Size::new(1000., 800.), false);
    rest(&mut laser, "Same Distance", MODES[0].help());
}

#[test]
fn ui_invariant_linked_speeds_and_short_linked_split_scroll() {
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
    for name in ["Top speed", "Bottom speed"] {
        at(&mut app, name);
    }
    toolbar_click_label(&mut app, "Swap Panes");
    let flipped = [Rate::Half, Rate::OneAndHalf];
    assert_eq!(app.prev.menu_state().reading.linked.rates, flipped);
    toolbar_click_label(&mut app, "Link Scrolling");
    assert!(label_bounds(&mut app, "Bottom speed").is_none());
    toolbar_click_label(&mut app, "Link Scrolling");
    assert_eq!(app.prev.menu_state().reading.linked.rates, flipped);
    toolbar_click_label(&mut app, "Top & Bottom");
    assert!(
        !app.prev.menu_state().linked
            && app.prev.menu_state().reading.linked.rates == [Rate::One; 2]
    );

    // The smallest window's linked split scrolls only its own flyout options.
    let mut narrow = compare();
    rates(&mut narrow);
    narrow.frame(TITLE_BAR, Size::new(NARROWEST, 320.), false);
    finish(&mut narrow);
    rest(&mut narrow, "Keep Pages Aligned", MODES[1].help());
    let card = at(&mut narrow, MODES[1].help());
    let end = bar_end(&narrow);
    assert!(
        card.y + card.height < 54.
            && card.x >= prev::title_bar::buttons_end()
            && card.x + card.width <= end,
        "{card:?}"
    );
    assert_scene_text_enclosure(&mut narrow, "Narrow linked controls");
    let source = narrow.viewer().view.y;
    let (rate, before, anchor) = (
        at(&mut narrow, "Left speed"),
        menu_scroll(&mut narrow),
        at(&mut narrow, "Split View"),
    );
    let flyout = |a: &mut App| {
        a.scrollers()
            .into_iter()
            .find(|(b, c, _)| {
                // The left page, below it, starts at the window's edge.
                b.x > 0. && b.contains(rate.center()) && c.height > b.height + 4.
            })
            .unwrap()
    };
    let (area, _, initial) = flyout(&mut narrow);
    assert!(area.y >= 54. && area.y + area.height <= 320. && area.contains(rate.center()));
    wheel_at(&mut narrow, rate.center(), -150.);
    let (_, _, after) = flyout(&mut narrow);
    assert!(after.y > initial.y && before == menu_scroll(&mut narrow));
    let mut bottom = at(&mut narrow, "Right speed");
    bottom.y -= after.y;
    assert!(
        area.contains(bottom.center())
            && anchor == at(&mut narrow, "Split View")
            && source == narrow.viewer().view.y
    );
    wheel_at(&mut narrow, bottom.center(), 500.);
    toolbar_click_label(&mut narrow, "Side by Side");
    assert!(narrow.prev.menu_state().split_active.is_none());
}

#[test]
fn ui_invariant_markup_more_choices_shared_column_hidden_tools_and_styles() {
    use prev::pdf::{markup::Tool, viewer::editing::EditMessage};
    use prev_store::settings::{MarkupBar, MarkupItem};
    load_test_fonts();

    // 1. Markup More keeps tool choices until Escape.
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
    app.send_pdf(P::Edit(EditMessage::SetTool(Tool::Draw)));
    assert!(app.pdf().overflow_shown() && label_bounds(&mut app, "Courier").is_some());
    dispatch_real_escape(&mut app);
    assert!(!app.pdf().overflow_shown() && label_bounds(&mut app, "Courier").is_none());

    // 2. Pinned Shape in Reading More shares the free column with reading groups.
    let mut col = fixture(NARROWEST);
    col.frame(TITLE_BAR, Size::new(NARROWEST, 850.), false);
    col.prev.settings_path = Some(col._dir.path().join("toolbar-settings.toml"));
    let mut right = TOOLS_RIGHT.to_vec();
    let shape_key = MarkupItem::Shape.toolbar_key().unwrap();
    right.push(&shape_key);
    set_toolbar_layout(&mut col, TOOLS_LEFT, &right);
    open(&mut col);
    let (shape, star, rect) = (
        prev::fl!("reading-shape"),
        prev::fl!("markup-shape-star"),
        prev::fl!("markup-shape-rectangle"),
    );
    for (branch, choice) in [
        ("Page Layout", "Two Pages"),
        ("Open File", "Open in New Tab"),
        ("Page Tools", "Rotate Left"),
    ] {
        toolbar_click_label(&mut col, &shape);
        assert!(
            label_bounds(&mut col, &star).is_some() && label_bounds(&mut col, choice).is_none()
        );
        toolbar_click_label(&mut col, branch);
        assert!(
            label_bounds(&mut col, choice).is_some() && label_bounds(&mut col, &rect).is_none()
        );
    }

    // 3. Hidden Shape/Pen tools keep popovers beside Markup More (and Pen spectrum scrolls in the smallest window).
    for width in [1100., NARROWEST] {
        let mut app = fixture(width);
        app.frame(TITLE_BAR, Size::new(width, 520.), false);
        let doc = app.doc();
        let mut layout = MarkupBar::default();
        layout
            .items
            .retain(|i| !matches!(i, MarkupItem::Shape | MarkupItem::Pen));
        app.prev.pdf_mut(doc).unwrap().set_markup_layout(layout);
        app.send_pdf_batch(vec![
            P::ToggleMarkupBar,
            P::Edit(EditMessage::SetTool(Tool::Draw)),
            P::Overflow(Some(pdf_window::Bar::Markup)),
        ]);
        assert!(
            label_bounds(&mut app, &prev::fl!("markup-more-shapes")).is_none()
                && label_bounds(&mut app, &prev::fl!("markup-more-extras")).is_none()
        );
        let shape_r = at(&mut app, &shape);
        toolbar_click(&mut app, shape_r.center());
        let rect_r = at(&mut app, &rect);
        assert!(rect_r.x + rect_r.width < shape_r.x && label_bounds(&mut app, &star).is_some());
        toolbar_click(&mut app, rect_r.center());
        assert!(
            matches!(app.viewer().edit.tool, Tool::Shape(_))
                && app.pdf().overflow_shown()
                && label_bounds(&mut app, &star).is_some()
        );
        dispatch_real_escape(&mut app);
        assert!(!app.pdf().overflow_shown());
        app.send_pdf_batch(vec![
            P::Edit(EditMessage::SetTool(Tool::Draw)),
            P::Overflow(Some(pdf_window::Bar::Markup)),
        ]);
        let pen = at(&mut app, &prev::fl!("reading-pen"));
        toolbar_click(&mut app, pen.center());
        let thickness = at(&mut app, &prev::fl!("markup-section-thickness"));
        assert!(thickness.x + thickness.width < pen.x);
        if width == NARROWEST {
            app.frame(TITLE_BAR, Size::new(width, 320.), false);
            app.send_pdf(P::OpenColorPicker(
                pdf_window::ColorPalette::Pen,
                prev_pdf::annotation::Rgb::from_rgb8(255, 59, 48),
            ));
            let under = app.viewer().view;
            wheel_at(&mut app, iced::Point::new(126., 216.), -410.);
            assert_eq!(app.viewer().view, under);
            let preset = at(&mut app, &prev::fl!("markup-pen-bold"));
            let (card, _, offset) = app
                .scrollers()
                .into_iter()
                .find(|(b, _, o)| b.x < 12. && (270. ..315.).contains(&b.width) && o.y > 0.)
                .expect("expanded palette scrolls");
            let visible = preset.center() - offset;
            assert!(card.contains(visible) && preset.height >= 12.);
            toolbar_click(&mut app, visible);
            assert_eq!(app.viewer().edit.pen_style().line_width, 4.);
        }
    }

    // 4. Palette and style submenus stay inside the window across sizes.
    for (width, height) in [(1100., 770.), (NARROWEST, 620.), (NARROWEST, 320.)] {
        let mut app = markup_overflow(width, height);
        let choices = label_bounds(&mut app, &prev::fl!("markup-more-extras"))
            .unwrap_or_else(|| at(&mut app, &prev::fl!("markup-more-shapes")));
        let shape_r = at(&mut app, &star);
        assert!(shape_r.x >= 0. && shape_r.x + shape_r.width < choices.x);
        rest(&mut app, &star, &prev::fl!("markup-extra-star"));
        let style = at(&mut app, &prev::fl!("markup-shape-style"));
        assert!(style.y + style.height <= height);
        move_pointer(&mut app, style.center());
        let dashed = at(&mut app, &prev::fl!("markup-dashed"));
        assert!(
            dashed.x >= 0.
                && dashed.x + dashed.width < style.x
                && at(&mut app, &prev::fl!("markup-shape-style")) == style
        );
        let fill = at(&mut app, &prev::fl!("markup-fill-color"));
        assert!(fill.y + fill.height + 23. < height);
        for w in ["0.5 pt", "1 pt", "2 pt", "3 pt", "5 pt", "8 pt"] {
            let cell = at(&mut app, w);
            assert!(cell.y >= 54. && cell.x >= 0. && cell.x + cell.width < style.x);
        }
        toolbar_click_label(&mut app, "5 pt");
        assert_eq!(app.viewer().edit.style.line_width, 5.);
        toolbar_click(&mut app, dashed.center());
        assert!(app.viewer().edit.style.dashed);
        let type_row = at(&mut app, &prev::fl!("markup-text-style"));
        assert!(type_row.y + type_row.height < height);
        toolbar_click(&mut app, type_row.center());
        let courier = at(&mut app, "Courier");
        assert!(courier.x + courier.width < type_row.x);
        toolbar_click(&mut app, courier.center());
        assert_eq!(
            app.viewer().edit.text_style.font,
            prev_pdf::annotation::Font::Courier
        );
        assert_scene_text_enclosure(&mut app, "Style menu beside markup tools");
    }
}
