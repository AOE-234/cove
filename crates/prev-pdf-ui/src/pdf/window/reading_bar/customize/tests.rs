use super::*;
use Item::*;

impl<const WIDE: bool> BarLayout<WIDE> {
    fn unused_reading_items(&self) -> Vec<Item> {
        let target = if WIDE {
            TargetBar::FullScreen
        } else {
            TargetBar::Window
        };
        reading_items(target)
            .filter(|&item| self.location(item).is_none())
            .collect()
    }
}

fn sized(layout: &Layout, width: f32) -> Geometry {
    let scale = BarScale::Windowed;
    let fit = OrdinaryBar::fit(width, false, scale, 144., 73., layout);
    let mut g = geometry(width, &fit, layout, scale, 54.);
    crate::pdf::window::markup_ui::arranging::SheetLayout::compute(
        Size::new(width, 646.),
        0.,
        TargetBar::Window,
        &[],
    )
    .attach(&mut g, &MarkupBar::default());
    g
}

fn release_reading(
    state: &mut Customizing,
    point: Point,
    g: &Geometry,
    window: Size,
    layout: &Layout,
) -> Option<Layout> {
    let mut after = layout.clone();
    state
        .released(
            Some(point),
            g,
            window,
            &mut after,
            &mut FullLayout::standard(),
            &mut MarkupBar::default(),
        )
        .then_some(after)
}

fn point(positions: &[(Item, Rectangle)], item: Item) -> Point {
    positions
        .iter()
        .find(|(at, _)| *at == item)
        .unwrap()
        .1
        .center()
}

fn drag(layout: &Layout, item: Item, end: Point, g: &Geometry) -> Option<Layout> {
    let mut state = Customizing::default();
    let from = if layout.location(item).is_some() {
        &g.tools
    } else {
        &g.tiles
    };
    assert!(state.press(point(from, item), g, layout));
    let window = Size::new(g.bar.width, 700.);
    state.moved(end, g, window);
    assert!(state.active_drag().is_some());
    release_reading(&mut state, end, g, window, layout)
}

fn gap(g: &Geometry, zone: Zone, index: usize) -> Point {
    let gap = g
        .gaps
        .iter()
        .find(|g| g.zone == zone && g.index == index)
        .unwrap();
    Point::new(gap.x, g.bar.center_y())
}

pub(in crate::pdf::window::reading_bar) fn custom_layouts() -> [Layout; 4] {
    let standard = Layout::standard();
    [
        Layout {
            middle: Vec::new(),
            left: standard.left.clone(),
            right: standard
                .right
                .iter()
                .copied()
                .chain(standard.unused_reading_items())
                .collect(),
        },
        Layout {
            middle: Vec::new(),
            left: vec![],
            right: standard.right.clone(),
        },
        Layout {
            middle: Vec::new(),
            left: standard.left.clone(),
            right: vec![],
        },
        Layout {
            middle: Vec::new(),
            left: vec![Bookmark, ZoomIn, AddNote],
            right: vec![ZoomOut, RotateLeft, Undo, Redo, OnePage, TwoPages],
        },
    ]
}

#[test]
fn standard_layout_drag_reorder_cross_zone_and_removal() {
    let layout = Layout::standard();
    assert_eq!(
        layout.left.iter().map(|i| i.glyph()).collect::<Vec<_>>(),
        LEFT
    );
    assert_eq!(
        layout.right.iter().map(|i| i.glyph()).collect::<Vec<_>>(),
        RIGHT[..7]
    );
    assert_eq!(
        layout.unused_reading_items(),
        [
            Bookmark, AddNote, Undo, Redo, RotateLeft, ZoomOut, ZoomIn, OnePage, TwoPages, Split,
            Laser
        ]
    );
    assert_eq!(
        (Item::from_key("notes"), Item::from_key("add-note")),
        (Some(AddNote), Some(AddNote))
    );

    let g = sized(&layout, 889.);
    assert!(
        g.tray.y == 94.
            && g.tray.y + g.tray.height <= 700.
            && g.tray.contains(point(&g.tiles, Bookmark))
            && g.gaps.len() == 12
    );
    for gp in &g.gaps {
        let after = drag(&layout, Bookmark, Point::new(gp.x, g.bar.center_y()), &g).unwrap();
        assert_eq!(after.location(Bookmark), Some((gp.zone, gp.index)));
    }

    // Dragging out restores canonical tray order.
    let without_share = drag(&layout, Share, Point::new(700., 500.), &g).unwrap();
    assert_eq!(without_share.unused_reading_items()[..2], [Share, Bookmark]);
    let g2 = sized(&without_share, 889.);
    let without_both = drag(&without_share, Sidebar, Point::new(600., 130.), &g2).unwrap();
    assert_eq!(
        without_both.unused_reading_items()[..3],
        [Sidebar, Share, Bookmark]
    );

    // Within-zone reorder, cross-zone move, and own-gap noop.
    for (item, zone, insertion, final_idx) in [
        (Back, Zone::Left, 3, 2),
        (Back, Zone::Left, 0, 0),
        (FitPage, Zone::Right, 5, 4),
        (FitPage, Zone::Right, 0, 0),
    ] {
        let changed = drag(&layout, item, gap(&g, zone, insertion), &g).unwrap();
        assert_eq!(changed.location(item), Some((zone, final_idx)));
        let other = if zone == Zone::Left {
            Zone::Right
        } else {
            Zone::Left
        };
        assert_eq!(changed.zone(other), layout.zone(other));
    }
    for (item, zone, idx) in [
        (Back, Zone::Right, layout.right.len()),
        (Share, Zone::Left, 0),
    ] {
        assert_eq!(
            drag(&layout, item, gap(&g, zone, idx), &g)
                .unwrap()
                .location(item),
            Some((zone, idx))
        );
    }
    for idx in [1, 2] {
        assert!(drag(&layout, Back, gap(&g, Zone::Left, idx), &g).is_none());
    }
}

#[test]
fn reach_padding_clicks_escape_keyboard_reset_and_settings_parsing() {
    use super::super::super::tests::open_test_pdf;
    let layout = Layout::standard();
    let g = sized(&layout, 889.);
    let window = Size::new(889., 700.);

    // Pressing up to 4 pt above/below a tool or capsule grabs it; nearer wins between neighbors.
    let tool = g.tools.iter().find(|(at, _)| *at == RotateRight).unwrap().1;
    for p in [
        Point::new(tool.center_x(), tool.y - 4.),
        Point::new(tool.center_x(), tool.y + tool.height + 4.),
    ] {
        let mut s = Customizing::default();
        assert!(
            s.press(p, &g, &layout)
                && s.drag.map(|d| d.item) == Some(Some(RotateRight))
                && g.grabs(p)
                && g.within_reach(p)
        );
        s.moved(p + Vector::new(0., 30.), &g, window);
        assert!(s.active_drag().is_some());
    }
    let (left, right) = g
        .tools
        .windows(2)
        .map(|w| (w[0], w[1]))
        .find(|(a, b)| (a.1.x + a.1.width - b.1.x).abs() < 0.5)
        .unwrap();
    for (dx, expected) in [(-1.5, left.0), (1.5, right.0)] {
        let mut s = Customizing::default();
        assert!(
            s.press(Point::new(right.1.x + dx, left.1.y - 3.), &g, &layout)
                && s.drag.map(|d| d.item) == Some(Some(expected))
        );
    }
    let (capsule, at) = g.strip_tools[0];
    let mut s = Customizing::default();
    assert!(s.press(Point::new(at.center_x(), at.y - 4.), &g, &layout));
    assert_eq!(
        s.drag.map(|d| (d.item, d.source)),
        Some((Some(capsule), Source::Strip))
    );
    let far = Point::new(tool.center_x(), tool.y - 8.);
    let mut s = Customizing::default();
    s.press(far, &g, &layout);
    assert!(
        s.drag.is_none()
            && !g.grabs(far)
            && g.near(Point::new(at.center_x(), g.tray.y + 1.)).is_none()
    );

    // Under-threshold release selects; tray click adds before More; Escape cancels drag then closes.
    let mut s = Customizing::default();
    let start = point(&g.tools, RotateRight);
    let end = start + Vector::new(0., 4.);
    assert!(s.press(start, &g, &layout));
    s.moved(end, &g, window);
    assert!(
        s.active_drag().is_none() && release_reading(&mut s, end, &g, window, &layout).is_none()
    );
    assert!(s.selected == Some(RotateRight) && s.drag.is_none());

    let mut s = Customizing::default();
    let bp = point(&g.tiles, Bookmark);
    assert!(s.press(bp, &g, &layout));
    assert_eq!(
        release_reading(&mut s, bp, &g, window, &layout)
            .unwrap()
            .right
            .last(),
        Some(&Bookmark)
    );
    assert_eq!(s.selected, Some(Bookmark));

    let mut s = Customizing::default();
    assert!(s.press(bp, &g, &layout));
    s.moved(point(&g.tools, Share), &g, window);
    assert!(!s.escape() && s.drag.is_none() && s.escape());

    // Keyboard stepping across zones, Backspace to tray, Reset, and lenient settings loading.
    let mut s = Customizing {
        selected: Some(Assistant),
        ..Default::default()
    };
    let moved = s.key(&Key::Named(Named::ArrowLeft), &layout).unwrap();
    assert_eq!(moved.left.last(), Some(&Assistant));
    let restored = s.key(&Key::Named(Named::ArrowRight), &moved).unwrap();
    assert_eq!(restored, layout);
    let removed = s.key(&Key::Named(Named::Backspace), &restored).unwrap();
    assert!(removed.unused_reading_items()[0] == Assistant && s.selected == Some(FitWidth));
    s.selected = Some(Sidebar);
    assert!(s.key(&Key::Named(Named::ArrowLeft), &removed).is_none());

    let (_dir, mut pdf) = open_test_pdf();
    pdf.reading_bar.right.push(Bookmark);
    let _ = pdf.customize(Customize::Open);
    let _ = pdf.customize(Customize::Reset);
    assert!(pdf.reading_bar == Layout::standard() && pdf.reading_bar.to_settings().is_none());

    let loaded = Layout::from_settings(Some(&ReadingBar {
        left: vec!["  SHARE ".into(), "title".into(), "search".into()],
        right: vec!["share".into(), "unknown".into(), "more".into()],
    }));
    assert!(loaded.left == [Share] && loaded.right.is_empty());
    assert_eq!(
        Layout::from_settings(Some(&ReadingBar::default())).unused_reading_items(),
        Item::ALL
    );
}

#[test]
fn random_drags_narrow_hiding_full_layout_and_title_case_labels() {
    use prev_store::settings::MarkupItem;

    // 1. 2,000 deterministic random drags preserve uniqueness and never move More/Search.
    let mut seed = 42_u32;
    let mut random = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        seed >> 12
    };
    let mut layout = Layout::standard();
    for step in 0..2_000 {
        if step % 20 == 0 {
            layout = Layout {
                middle: Vec::new(),
                left: Vec::new(),
                right: Vec::new(),
            };
            for item in Item::ALL {
                match random() % 3 {
                    0 => layout.left.push(item),
                    1 => layout.right.push(item),
                    _ => {}
                }
            }
        }
        let width = 320. + (random() % 1409) as f32;
        let window = Size::new(width, 700.);
        let g = sized(&layout, width);
        let mut s = Customizing::default();
        let targets: Vec<_> = g.tools.iter().chain(&g.tiles).collect();
        let p = if !targets.is_empty() && random() % 5 != 0 {
            targets[random() as usize % targets.len()].1.center()
        } else {
            Point::new(width - 12., 27.)
        };
        s.press(p, &g, &layout);
        let end = Point::new((random() % 1840) as f32, (random() % 800) as f32);
        s.moved(end, &g, window);
        if let Some(after) = release_reading(&mut s, end, &g, window, &layout) {
            layout = after;
        }
        let items: Vec<_> = layout.tools().collect();
        assert_eq!(
            items.len(),
            items.iter().collect::<std::collections::HashSet<_>>().len()
        );
        assert!(
            !items.iter().any(|i| !matches!(i, Item::Markup(_))
                && matches!(i.glyph(), Glyph::More | Glyph::Search))
        );
    }

    // 2. Narrow custom bars hide strictly in HIDE_ORDER and keep More within bounds.
    for layout in custom_layouts() {
        let order: Vec<_> = HIDE_ORDER
            .into_iter()
            .filter(|&i| layout.location(i).is_some())
            .collect();
        let mut last = 0;
        for w in (114..=1728).rev() {
            let width = w as f32;
            let fit = OrdinaryBar::fit(width, false, BarScale::Windowed, 720., 58., &layout);
            assert_eq!(fit.hidden, order[..fit.hidden.len()]);
            let pair = order.get(last) == Some(&Back) && order.get(last + 1) == Some(&Forward);
            assert!(
                (last..=last + if pair { 2 } else { 1 }).contains(&fit.hidden.len()),
                "{width}"
            );
            assert!(
                !(fit.hidden.contains(&Back) && !fit.hidden.contains(&Forward))
                    || order.last() != Some(&Forward)
            );
            let zones = place_zones(&fit, &layout, BarScale::Windowed);
            let more_left = zones
                .right
                .last()
                .map_or(zones.right_start, |p| p.start + p.width);
            assert!(more_left + Glyph::More.width_at(BarScale::Windowed) <= width - fit.trailing);
            assert!(!fit.hidden.iter().any(|i| i.glyph() == Glyph::More));
            if fit.search_width == 0. {
                assert!(fit.hidden.len() >= order.len().saturating_sub(3));
            }
            last = fit.hidden.len();
        }
        assert_eq!(last, order.len());
    }

    // 3. FullLayout tray, settings filtering, keyboard moves, and overflow at narrowest expanded width.
    let standard = FullLayout::standard();
    assert!(
        standard.is_standard()
            && standard.to_settings().is_none()
            && standard.unused_reading_items() == [Split, Laser]
    );
    let loaded = FullLayout::from_settings(Some(&FullScreenBar {
        left: vec!["sidebar".into(), "one-page".into(), "bogus".into()],
        middle: vec!["sidebar".into(), "two-pages".into(), "add-note".into()],
        right: vec!["laser".into(), "mark-up".into()],
    }));
    assert!(
        loaded.left == [Sidebar] && loaded.middle == [AddNote] && loaded.right == [Laser, MarkUp]
    );
    assert!(
        !loaded.unused_reading_items().contains(&OnePage)
            && !loaded.unused_reading_items().contains(&TwoPages)
    );
    let mut s = Customizing {
        target: TargetBar::FullScreen,
        selected: Some(ZoomOut),
        ..Default::default()
    };
    let left_m = s.key(&Key::Named(Named::ArrowLeft), &standard).unwrap();
    assert_eq!(left_m.left.last(), Some(&ZoomOut));
    assert_eq!(
        s.key(&Key::Named(Named::ArrowRight), &left_m)
            .unwrap()
            .middle
            .first(),
        Some(&ZoomOut)
    );
    s.selected = Some(Redo);
    let right_m = s.key(&Key::Named(Named::ArrowRight), &standard).unwrap();
    assert_eq!(right_m.right.first(), Some(&Redo));
    assert!(
        s.key(&Key::Named(Named::Backspace), &right_m)
            .unwrap()
            .unused_reading_items()
            .contains(&Redo)
    );
    let first_wide = (1000..1450)
        .map(|w| w as f32)
        .find(|&w| super::super::BarRoom::new(w, true, BarScale::Windowed, 100., 0.).can_expand())
        .unwrap();
    let mut crowded = standard.clone();
    crowded.right.push(Laser);
    assert!(
        !super::super::layout_tests::fit_layout(
            first_wide,
            "",
            100.,
            BarScale::Windowed,
            &crowded,
            &[]
        )
        .unwrap()
        .hidden
        .is_empty()
    );

    // 4. Every Customize Toolbar tile label uses Title Case.
    crate::i18n::set_language(Some("en"));
    let check = |label: &str| {
        assert!(
            !label.is_empty()
                && label
                    .split_whitespace()
                    .all(|w| w.chars().next().unwrap().is_uppercase()),
            "{label:?}"
        );
    };
    for item in HIDE_ORDER {
        check(&item.label());
    }
    for item in [
        MarkupItem::Pen,
        MarkupItem::Eraser,
        MarkupItem::Highlight,
        MarkupItem::Text,
        MarkupItem::Shape,
        MarkupItem::Note,
        MarkupItem::Sign,
        MarkupItem::Redact,
        MarkupItem::PenColor,
        MarkupItem::PenThickness,
        MarkupItem::EraserMode,
        MarkupItem::HighlightColor,
        MarkupItem::HighlightStyle,
        MarkupItem::TextColor,
        MarkupItem::TextSize,
        MarkupItem::NoteColor,
        MarkupItem::RedactFill,
    ] {
        check(&Item::Markup(item).label());
    }
    assert_eq!(
        (
            Item::FitWidth.label(),
            Item::RotateRight.label(),
            Item::OnePage.label(),
            Item::MarkUp.label()
        ),
        (
            "Fit Width".into(),
            "Rotate Right".into(),
            "One Page".into(),
            "Markup".into()
        )
    );
}
