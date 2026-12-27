//! Open menus and chained submenus always keep a visible arrow
//! pointer over their cards, leave the page's own pointer/Eraser circle intact
//! beside them, route clicks to every menu level, and never use counted cursor
//! hiding APIs.

use super::*;
use pdf_window::Bar;
use prev::pdf::markup::Tool;
use prev::pdf::viewer::editing::EditMessage;
use prev::pdf::window::laser::Event as Laser;
use prev::ui::reading::open_menu::OpenMenuEvent;

const PAGE: iced::Point = iced::Point::new(300., 400.);
const START: &str = "Start Screen";
const OPEN_FILE: &str = "Open File";
const NEW_TAB: &str = "Open in New Tab";
const NEW_WINDOW: &str = "Open in New Window";
const FINDER: &str = "Open from Finder";
const PDF_SCENES: [(&str, bool, bool); 2] = [
    ("PDF, Eraser chosen", true, false),
    ("PDF, Laser on", false, true),
];

type PointerMap = Vec<(iced::Point, mouse::Interaction)>;

fn cursor_at(app: &mut App, at: iced::Point) -> mouse::Interaction {
    app.pointer = mouse::Cursor::Available(at);
    reading_cursor(app)
}

fn scan_pointers(
    app: &mut App,
    scan: impl FnOnce(&mut dyn FnMut(iced::Point) -> mouse::Interaction),
) {
    app.probe(|probe| scan(&mut |point| probe.cursor(mouse::Cursor::Available(point))));
    app.pointer = mouse::Cursor::Unavailable;
}

fn is_arrow(interaction: mouse::Interaction) -> bool {
    matches!(
        interaction,
        mouse::Interaction::Idle | mouse::Interaction::Pointer
    )
}

pub(super) fn menu_rows(app: &mut App, first: &str, last: &str, width: f32) -> Rectangle {
    let top = label_bounds(app, first).unwrap_or_else(|| panic!("menu row {first} missing"));
    let bottom = label_bounds(app, last).unwrap_or_else(|| panic!("menu row {last} missing"));
    let end = (bottom.y + bottom.height + 3.).min(app.size.height - 16.);
    Rectangle {
        x: top.x - 6.,
        y: top.y - 3.,
        width,
        height: end - (top.y - 3.),
    }
}

pub(super) fn assert_arrow_over(app: &mut App, area: Rectangle, scene: &str) {
    assert!(
        area.width > 0. && area.height > 0. && area.intersects(&Rectangle::with_size(app.size)),
        "{scene}: {area:?}"
    );
    // The shortest menu row is 26 pt tall, so every row is still tried.
    const STEP: f32 = 8.;
    let mut wrong = Vec::new();
    scan_pointers(app, |sample| {
        let mut y = area.y;
        while y <= area.y + area.height {
            let mut x = area.x;
            while x <= area.x + area.width {
                let interaction = sample(iced::Point::new(x, y));
                if !is_arrow(interaction) {
                    wrong.push((x, y, interaction));
                }
                x += STEP;
            }
            y += STEP;
        }
    });
    assert!(
        wrong.is_empty(),
        "{scene}: {} non-arrow points, e.g. {:?}",
        wrong.len(),
        &wrong[..wrong.len().min(6)]
    );
}

fn pdf_with(eraser: bool, laser: bool) -> App {
    let mut app = fixture(1100.);
    if eraser {
        app.send_pdf(P::Edit(EditMessage::SetTool(Tool::Eraser)));
        assert_eq!(app.viewer().edit.tool, Tool::Eraser);
    }
    if laser {
        app.send_pdf(P::Laser(Laser::SetActive(true)));
        assert!(app.pdf().laser_active());
    }
    app
}

fn surface_of(app: &mut App, label: &str) -> Option<Rectangle> {
    inspect_geometry(app)
        .text_ancestors
        .into_iter()
        .rev()
        .find(|(text, _, _)| text.starts_with(label))
        .and_then(|(_, _, ancestors)| ancestors.first().copied())
}

fn shown(app: &mut App, label: &str) -> bool {
    surface_of(app, label).is_some()
}

fn surfaces(app: &mut App, labels: &[&str]) -> Vec<Rectangle> {
    labels
        .iter()
        .map(|l| surface_of(app, l).unwrap_or_else(|| panic!("missing {l}")))
        .collect()
}

fn pointer_map(app: &mut App) -> PointerMap {
    let (mut map, size) = (Vec::new(), app.size);
    scan_pointers(app, |sample| {
        let mut y = 64.;
        while y < size.height - 8. {
            let mut x = 6.;
            while x < size.width - 6. {
                let at = iced::Point::new(x, y);
                map.push((at, sample(at)));
                x += 12.;
            }
            y += 12.;
        }
    });
    map
}

fn assert_only_menus_take_the_pointer(
    app: &mut App,
    before: &[(iced::Point, mouse::Interaction)],
    laser_off: Option<&[(iced::Point, mouse::Interaction)]>,
    menus: &[Rectangle],
    scene: &str,
) {
    let near = |s: &Rectangle, p: iced::Point, m: f32| {
        p.x >= s.x - m && p.x <= s.x + s.width + m && p.y >= s.y - m && p.y <= s.y + s.height + m
    };
    assert!(!menus.is_empty());
    assert!(
        menus
            .iter()
            .all(|c| before.iter().any(|(at, _)| near(c, *at, -1.)))
    );
    assert!(
        before
            .iter()
            .any(|(at, _)| menus.iter().all(|m| !near(m, *at, 2.)))
    );
    let (mut hidden_in_menu, mut taken_from_page) = (Vec::new(), Vec::new());
    scan_pointers(app, |sample| {
        for (index, &(at, page)) in before.iter().enumerate() {
            if menus.iter().any(|m| near(m, at, -1.)) {
                let now = sample(at);
                if !is_arrow(now) {
                    hidden_in_menu.push((at.x, at.y, now));
                }
            } else if !menus.iter().any(|m| near(m, at, 2.)) {
                let now = sample(at);
                if now != page
                    && laser_off
                        .map(|m| m[index])
                        .is_none_or(|(_, plain)| now != plain)
                {
                    taken_from_page.push((at.x, at.y, page, now));
                }
            }
        }
    });
    assert!(
        hidden_in_menu.is_empty(),
        "{scene}: hidden in menu {:?}",
        &hidden_in_menu[..hidden_in_menu.len().min(6)]
    );
    assert!(
        taken_from_page.is_empty(),
        "{scene}: page changed {:?}",
        &taken_from_page[..taken_from_page.len().min(6)]
    );
}

fn open_the_chain(app: &mut App, scene: &str) {
    toolbar_click_label(app, OPEN_FILE);
    assert!(shown(app, NEW_TAB), "{scene}: Open File submenu");
    toolbar_click_label(app, NEW_TAB);
    assert!(shown(app, FINDER), "{scene}: Open in New Tab submenu");
}

fn other_formats_with_more_open(measure: bool) -> [(&'static str, App, PointerMap, PointerMap); 3] {
    [
        ("Markdown", markdown_app(1100.)),
        ("Photo", photo_app(1100.)),
        ("SVG", svg_app(1100.)),
    ]
    .map(|(scene, mut app)| {
        let plain = if measure {
            pointer_map(&mut app)
        } else {
            Vec::new()
        };
        let laser = Laser::SetActive(true);
        if scene == "Markdown" {
            app.send_markdown(M::Laser(laser));
        } else {
            app.send_image(I::Laser(laser));
        }
        let before = if measure {
            pointer_map(&mut app)
        } else {
            Vec::new()
        };
        assert!(
            !measure || before.iter().any(|(_, p)| *p == mouse::Interaction::Hidden),
            "{scene}: Laser hides"
        );
        if scene == "Markdown" {
            app.send_markdown(M::More(true));
        } else {
            app.send_image(I::ToggleOverflow);
        }
        assert!(shown(&mut app, START), "{scene}: More open");
        (scene, app, plain, before)
    })
}

#[test]
fn ui_invariant_pointer_stays_a_visible_arrow_over_every_open_menu_and_format() {
    load_ui_fonts();
    for (eraser, laser) in [(true, false), (true, true), (false, true), (false, false)] {
        let scene = format!("PDF eraser={eraser} laser={laser}");
        let mut app = pdf_with(eraser, laser);
        let page = cursor_at(&mut app, PAGE);
        if eraser || laser {
            assert_eq!(page, mouse::Interaction::Hidden, "{scene}");
        }
        app.send_pdf(P::Overflow(Some(Bar::Main)));
        let more = menu_rows(
            &mut app,
            &prev::fl!("menu-start-screen"),
            &prev::fl!("menu-settings"),
            196.,
        );
        assert_arrow_over(&mut app, more, &format!("{scene}, More"));

        app.send_pdf(P::PinPageTools);
        let tools = menu_rows(
            &mut app,
            &prev::fl!("pages-insert-blank"),
            "Delete Page",
            170.,
        );
        assert_arrow_over(&mut app, tools, &format!("{scene}, Page Tools"));
        assert_arrow_over(&mut app, more, &format!("{scene}, More beside Page Tools"));
        toolbar_click_label(&mut app, &prev::fl!("reading-page-tools"));
        assert!(label_bounds(&mut app, "Delete Page").is_none());

        app.send_pdf(P::OpenMenu(OpenMenuEvent::PinRoot));
        assert_arrow_over(&mut app, more, &format!("{scene}, More beside Open File"));
        app.send_pdf(P::Overflow(None));
        assert_eq!(cursor_at(&mut app, PAGE), page);
    }

    // Markup Shapes popover + Markdown/Photo/SVG More menus.
    let mut app = pdf_with(true, false);
    app.send_pdf_batch(vec![
        P::ToggleMarkupBar,
        P::Edit(EditMessage::SetTool(Tool::Eraser)),
        P::Menu(Some(pdf_window::Menu::Shapes)),
    ]);
    assert!(app.pdf().markup_bar_shown());
    let rect = label_bounds(&mut app, &prev::fl!("markup-shape-rectangle")).unwrap();
    assert_arrow_over(
        &mut app,
        Rectangle {
            x: rect.x - 4.,
            y: rect.y - 2.,
            width: rect.width + 8.,
            height: rect.height + 4.,
        },
        "Shapes",
    );

    for (name, mut app, _, _) in other_formats_with_more_open(false) {
        let more = menu_rows(
            &mut app,
            &prev::fl!("menu-start-screen"),
            &prev::fl!("menu-settings"),
            196.,
        );
        assert_arrow_over(&mut app, more, &format!("{name}, Laser on, More"));
    }
}

#[test]
fn pointer_hiding_never_uses_counted_hide_and_unhide() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let banned = [
        ["NSCursor", "::hide"].concat(),
        ["NSCursor", "::unhide"].concat(),
        ["setHidden", "UntilMouseMoves"].concat(),
        ["CGDisplay", "HideCursor"].concat(),
        ["CGDisplay", "ShowCursor"].concat(),
        ["sel!(", "hide)"].concat(),
        ["sel!(", "unhide)"].concat(),
    ];
    let mut found = Vec::new();
    let mut stack = vec![
        root.join("crates"),
        root.join("vendor/iced_winit/src"),
        root.join("vendor/winit/src/platform_impl/macos"),
    ];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else if path
                .extension()
                .is_some_and(|e| matches!(e.to_str(), Some("rs" | "m" | "swift")))
            {
                let bytes = std::fs::read(&path)
                    .unwrap_or_else(|e| panic!("unreadable {}: {e}", path.display()));
                let text = String::from_utf8_lossy(&bytes);
                for word in &banned {
                    if text.contains(word.as_str()) {
                        found.push(format!("{} uses {word}", path.display()));
                    }
                }
            }
        }
    }
    assert!(found.is_empty(), "counted pointer hiding found: {found:?}");
}

#[test]
fn ui_invariant_chained_submenus_clicks_and_exact_menu_pointer_bounds() {
    load_ui_fonts();

    // 1. Clicks reach every level of chained submenus and Escape/outside click dismiss all.
    for (scene, eraser, laser) in PDF_SCENES {
        let mut app = pdf_with(eraser, laser);
        app.send_pdf(P::Overflow(Some(Bar::Main)));
        open_the_chain(&mut app, scene);
        let new_tab_menu = surface_of(&mut app, FINDER).unwrap();
        toolbar_click_label(&mut app, NEW_WINDOW);
        assert!(surface_of(&mut app, FINDER).unwrap().y > new_tab_menu.y);
        toolbar_click_label(&mut app, &prev::fl!("reading-page-tools"));
        assert!(shown(&mut app, "Delete Page") && !shown(&mut app, NEW_TAB));
        toolbar_click_label(&mut app, OPEN_FILE);
        assert!(shown(&mut app, NEW_TAB) && !shown(&mut app, "Delete Page"));
        toolbar_click_label(&mut app, NEW_TAB);
        let row = label_bounds(&mut app, START).unwrap();
        move_pointer(&mut app, row.center());
        dispatch_real_escape(&mut app);
        assert!(
            !shown(&mut app, START)
                && !shown(&mut app, FINDER)
                && cursor_at(&mut app, PAGE) == mouse::Interaction::Hidden
        );

        app.send_pdf(P::Overflow(Some(Bar::Main)));
        open_the_chain(&mut app, scene);
        toolbar_click(&mut app, iced::Point::new(200., 500.));
        assert!(
            !shown(&mut app, START)
                && !shown(&mut app, FINDER)
                && cursor_at(&mut app, PAGE) == mouse::Interaction::Hidden
        );
    }

    // 2. Only menu cards take the pointer (PDF Eraser/Laser + Markdown/Photo/SVG Laser).
    for (scene, eraser, laser) in PDF_SCENES {
        let mut app = pdf_with(eraser, false);
        let plain = pointer_map(&mut app);
        if laser {
            app.send_pdf(P::Laser(Laser::SetActive(true)));
        }
        let before = pointer_map(&mut app);
        let laser_off = laser.then_some(plain.as_slice());
        assert_eq!(cursor_at(&mut app, PAGE), mouse::Interaction::Hidden);
        app.send_pdf(P::Overflow(Some(Bar::Main)));
        open_the_chain(&mut app, scene);
        let menus = surfaces(&mut app, &[START, NEW_TAB, FINDER]);
        assert_only_menus_take_the_pointer(&mut app, &before, laser_off, &menus, scene);
        toolbar_click_label(&mut app, NEW_WINDOW);
        let menus = surfaces(&mut app, &[START, NEW_TAB, FINDER]);
        assert_only_menus_take_the_pointer(&mut app, &before, laser_off, &menus, scene);
        app.send_pdf(P::PinPageTools);
        let menus = surfaces(&mut app, &[START, "Delete Page"]);
        assert_only_menus_take_the_pointer(&mut app, &before, laser_off, &menus, scene);
        app.send_pdf(P::Overflow(None));
        assert_eq!(pointer_map(&mut app), before);
    }
    for (scene, mut app, plain, before) in other_formats_with_more_open(true) {
        open_the_chain(&mut app, scene);
        let menus = surfaces(&mut app, &[START, NEW_TAB, FINDER]);
        assert_only_menus_take_the_pointer(&mut app, &before, Some(&plain), &menus, scene);
        toolbar_click_label(&mut app, OPEN_FILE);
        assert!(!shown(&mut app, NEW_TAB) && shown(&mut app, START));
        dispatch_real_escape(&mut app);
        assert!(!shown(&mut app, START) && pointer_map(&mut app) == before);
    }
}

#[test]
fn ui_invariant_markup_more_shapes_and_eraser_circle_beside_menus() {
    load_ui_fonts();

    // 1. Markup More hover seam → Shape style / Text style / Star + reset on reopen.
    let mut app = pdf_with(true, false);
    app.send_pdf_batch(vec![
        P::ToggleMarkupBar,
        P::Edit(EditMessage::SetTool(Tool::Eraser)),
        P::Overflow(Some(Bar::Markup)),
    ]);
    let (row, star, style, font) = (
        prev::fl!("markup-more-extras"),
        prev::fl!("markup-shape-star"),
        prev::fl!("markup-shape-style"),
        prev::fl!("markup-text-style"),
    );
    let root = label_bounds(&mut app, &row).unwrap().center();
    move_pointer(&mut app, root);
    let choice = label_bounds(&mut app, &star).expect("shape choices");
    assert!(choice.x + choice.width < root.x);
    let target = label_bounds(&mut app, &style).unwrap().center();
    for i in 1..=12 {
        move_pointer(
            &mut app,
            iced::Point::new(root.x + (target.x - root.x) * i as f32 / 12., root.y),
        );
        assert!(shown(&mut app, &star));
    }
    move_pointer(&mut app, target);
    let dashed = label_bounds(&mut app, &prev::fl!("markup-dashed")).unwrap();
    assert!(
        dashed.x + dashed.width < target.x
            && shown(&mut app, &prev::fl!("markup-border-color"))
            && shown(&mut app, &prev::fl!("markup-fill-color"))
    );
    for card in surfaces(&mut app, &[&row, &star, &prev::fl!("markup-dashed")]) {
        assert_arrow_over(&mut app, card.shrink(5.), "Markup ⋯");
    }
    toolbar_click_label(&mut app, &font);
    assert!(shown(&mut app, "Helvetica") && !shown(&mut app, &prev::fl!("markup-dashed")));
    toolbar_click_label(&mut app, "Courier");
    assert!(shown(&mut app, "Courier"));
    toolbar_click_label(&mut app, &star);
    assert!(
        app.viewer().edit.tool == Tool::Shape(prev::pdf::markup::Shape::Star)
            && app.pdf().overflow_shown()
            && shown(&mut app, &star)
    );
    dispatch_real_escape(&mut app);
    assert!(!app.pdf().overflow_shown());
    app.send_pdf(P::Overflow(Some(Bar::Markup)));
    assert!(!shown(&mut app, &star));

    // 2. Markup Shapes popover takes only its own surface and picks Rectangle.
    let mut shapes = pdf_with(true, false);
    shapes.send_pdf_batch(vec![
        P::ToggleMarkupBar,
        P::Edit(EditMessage::SetTool(Tool::Eraser)),
    ]);
    let before = pointer_map(&mut shapes);
    shapes.send_pdf(P::Menu(Some(pdf_window::Menu::Shapes)));
    let rectangle = prev::fl!("markup-shape-rectangle");
    let menus = surfaces(&mut shapes, &[&rectangle]);
    assert_only_menus_take_the_pointer(&mut shapes, &before, None, &menus, "Shapes");
    toolbar_click_label(&mut shapes, &rectangle);
    assert!(matches!(shapes.viewer().edit.tool, Tool::Shape(_)));

    // 3. Circle Eraser draws identically on bare paper beside pinned submenus.
    fn patch(app: &mut App, center: iced::Point) -> Vec<u8> {
        let (width, _, pixels) = render_app_rgba(app, Theme::Light);
        let (x, y, r) = ((2. * center.x) as usize, (2. * center.y) as usize, 30);
        (y - r..y + r)
            .flat_map(|row| {
                let s = 4 * (row * width as usize + x - r);
                pixels[s..s + 8 * r].iter().copied()
            })
            .collect()
    }
    let mut app = pdf_with(true, false);
    app.send_pdf(P::Edit(EditMessage::ToolSetting(
        prev::pdf::viewer::editing::ToolSetting::EraserMode(
            prev_store::settings::EraserMode::Circle,
        ),
        false,
    )));
    app.pointer = mouse::Cursor::Unavailable;
    let paper = patch(&mut app, PAGE);
    move_pointer(&mut app, PAGE);
    let with_circle = patch(&mut app, PAGE);
    assert_ne!(paper, with_circle);
    move_pointer(&mut app, iced::Point::new(PAGE.x, 120.));
    app.pointer = mouse::Cursor::Unavailable;
    app.send_pdf(P::Overflow(Some(Bar::Main)));
    open_the_chain(&mut app, "circle Eraser");
    assert!(
        surfaces(&mut app, &[START, NEW_TAB, FINDER])
            .iter()
            .all(|m| !m.contains(PAGE))
    );
    move_pointer(&mut app, PAGE);
    assert!(shown(&mut app, FINDER) && patch(&mut app, PAGE) == with_circle);
}
