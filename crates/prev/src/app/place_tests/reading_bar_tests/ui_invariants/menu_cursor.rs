//! Wish #143: the pointer vanished over the ⋯ More menu.
//!
//! A popover took every click over its surface but answered for the pointer
//! only over its clickable rows. Over headings, dividers, gaps and greyed-out
//! rows, and over the whole More menu while Page Tools or Open File was open
//! beside it (iced asks only the innermost menu), the page underneath
//! decided, and a page with the Eraser chosen (or the Laser on) hides the
//! pointer. These checks build the real window, open the real menus, and ask
//! the window, point by point over each menu, which pointer it would show.

use super::*;
use pdf_window::Bar;
use prev::pdf::markup::Tool;
use prev::pdf::viewer::editing::EditMessage;
use prev::pdf::window::laser::Event as Laser;
use prev::ui::reading::open_menu::OpenMenuEvent;

/// The pointer the window asks for with the pointer at `at`, without moving
/// it there (so no hover opens or closes anything while measuring).
fn cursor_at(app: &mut App, at: iced::Point) -> mouse::Interaction {
    app.pointer = mouse::Cursor::Available(at);
    reading_cursor(app)
}

/// A grid samples one fixed layout. No mouse events or messages are
/// delivered between points, so build the widget tree once for the scan.
fn scan_pointers(app: &mut App, scan: impl FnOnce(&mut dyn FnMut(iced::Point) -> mouse::Interaction)) {
    let mut view = UserInterface::build(
        app.prev.view(app.id),
        app.size,
        app.cache.take().unwrap_or_default(),
        &mut app.renderer,
    );
    scan(&mut |point| {
        let (state, _) = view.update(
            &[],
            mouse::Cursor::Available(point),
            &mut app.renderer,
            &mut clipboard::Null,
            &mut vec![],
        );
        match state {
            iced_runtime::user_interface::State::Updated { mouse_interaction, .. } => mouse_interaction,
            _ => panic!("expected a settled canvas"),
        }
    });
    app.cache = Some(view.into_cache());
    app.pointer = mouse::Cursor::Unavailable;
}

/// The rows of a menu from its first row's label to its last's: the
/// headings, dividers, gaps and greyed-out rows between them included.
/// Clipped to the window, as a long menu scrolls inside it; `width` stays
/// inside the menu's surface.
fn menu_rows(app: &mut App, first: &str, last: &str, width: f32) -> Rectangle {
    let top = label_bounds(app, first).unwrap_or_else(|| panic!("menu row {first} is not shown"));
    let bottom = label_bounds(app, last).unwrap_or_else(|| panic!("menu row {last} is not shown"));
    let end = (bottom.y + bottom.height + 3.).min(app.size.height - 16.);
    Rectangle {
        x: top.x - 6.,
        y: top.y - 3.,
        width,
        height: end - (top.y - 3.),
    }
}

/// Every point of `area`, 4 points apart, shows a visible arrow: never the
/// hidden pointer, never the page's text, crosshair or eraser pointer.
fn assert_arrow_over(app: &mut App, area: Rectangle, scene: &str) {
    assert!(
        area.width > 0. && area.height > 0. && area.intersects(&Rectangle::with_size(app.size)),
        "{scene}: no visible menu area to sample: {area:?}"
    );
    let mut wrong = Vec::new();
    scan_pointers(app, |sample| {
        let mut y = area.y;
        while y <= area.y + area.height {
            let mut x = area.x;
            while x <= area.x + area.width {
                let interaction = sample(iced::Point::new(x, y));
                if !matches!(
                    interaction,
                    mouse::Interaction::Idle | mouse::Interaction::Pointer
                ) {
                    wrong.push((x, y, interaction));
                }
                x += 4.;
            }
            y += 4.;
        }
    });
    assert!(
        wrong.is_empty(),
        "{scene}: the pointer over the open menu must be a visible arrow, but {} of the points \
         were not, e.g. {:?}",
        wrong.len(),
        &wrong[..wrong.len().min(6)]
    );
}

fn pdf_with(eraser: bool, laser: bool) -> App {
    let mut app = fixture(1100.);
    let doc = app.doc();
    if eraser {
        app.deliver(vec![Message::Pdf(doc, P::Edit(EditMessage::SetTool(Tool::Eraser)))]);
        app.settle(vec![]);
        assert_eq!(app.pdf().viewer().unwrap().edit.tool, Tool::Eraser);
    }
    if laser {
        app.deliver(vec![Message::Pdf(doc, P::Laser(Laser::SetActive(true)))]);
        app.settle(vec![]);
        assert!(app.pdf().laser_active());
    }
    app
}

/// A point on the page well left of the More menu.
const PAGE: iced::Point = iced::Point::new(300., 400.);

#[test]
fn ui_invariant_pointer_stays_a_visible_arrow_over_every_open_menu() {
    load_ui_fonts();
    for (eraser, laser) in [(true, false), (true, true), (false, true), (false, false)] {
        let scene = format!(
            "PDF, {} chosen, Laser {}",
            if eraser { "Eraser" } else { "Select" },
            if laser { "on" } else { "off" }
        );
        let mut app = pdf_with(eraser, laser);
        let doc = app.doc();
        // The deliberate hiding over the page still works.
        let page = cursor_at(&mut app, PAGE);
        if eraser || laser {
            assert_eq!(page, mouse::Interaction::Hidden, "{scene}: the page must still hide the pointer");
        }

        app.deliver(vec![Message::Pdf(doc, P::Overflow(Some(Bar::Main)))]);
        app.settle(vec![]);
        let more = menu_rows(&mut app, &prev::fl!("menu-start-screen"), &prev::fl!("menu-settings"), 196.);
        assert_arrow_over(&mut app, more, &format!("{scene}, More menu"));

        // Page Tools open beside More: both menus keep the arrow.
        app.deliver(vec![Message::Pdf(doc, P::PinPageTools)]);
        app.settle(vec![]);
        let tools = menu_rows(&mut app, &prev::fl!("pages-insert-blank"), "Delete Page", 170.);
        assert_arrow_over(&mut app, tools, &format!("{scene}, Page Tools submenu"));
        assert_arrow_over(&mut app, more, &format!("{scene}, More menu beside Page Tools"));
        // The More menu beneath still takes its own clicks: clicking its Page
        // Tools row closes the pinned submenu.
        let row = label_bounds(&mut app, &prev::fl!("reading-page-tools")).unwrap();
        toolbar_click(&mut app, row.center());
        assert!(
            label_bounds(&mut app, "Delete Page").is_none(),
            "{scene}: a click on More's Page Tools row must still reach More and close Page Tools"
        );

        // Open File open beside More.
        app.deliver(vec![Message::Pdf(doc, P::OpenMenu(OpenMenuEvent::PinRoot))]);
        app.settle(vec![]);
        assert_arrow_over(&mut app, more, &format!("{scene}, More menu beside Open File"));

        // Closing the menu gives the page its own pointer back.
        app.deliver(vec![Message::Pdf(doc, P::Overflow(None))]);
        app.settle(vec![]);
        let after = cursor_at(&mut app, PAGE);
        assert_eq!(after, page, "{scene}: closing the menu must restore the page's pointer");
    }
}

#[test]
fn ui_invariant_pointer_stays_a_visible_arrow_over_markup_and_other_format_menus() {
    load_ui_fonts();
    // The markup bar's Shapes menu, a library popover, with the Eraser chosen.
    let mut app = pdf_with(true, false);
    let doc = app.doc();
    app.deliver(vec![Message::Pdf(doc, P::ToggleMarkupBar)]);
    app.settle(vec![]);
    assert!(app.pdf().markup_bar_shown());
    app.deliver(vec![Message::Pdf(doc, P::Edit(EditMessage::SetTool(Tool::Eraser)))]);
    app.settle(vec![]);
    app.deliver(vec![Message::Pdf(doc, P::Menu(Some(pdf_window::Menu::Shapes)))]);
    app.settle(vec![]);
    {
        let rect = label_bounds(&mut app, &prev::fl!("markup-shape-rectangle")).expect("Shapes menu shows Rectangle");
        let area = Rectangle {
            x: rect.x - 4.,
            y: rect.y - 2.,
            width: rect.width + 8.,
            height: rect.height + 4.,
        };
        assert_arrow_over(&mut app, area, "PDF, Eraser chosen, Shapes menu");
    }

    // Markdown and Photo More menus with the Laser on.
    let mut md = markdown_app(1100.);
    let md_doc = md.doc();
    md.deliver(vec![Message::Markdown(md_doc, M::Laser(Laser::SetActive(true)))]);
    md.settle(vec![]);
    assert_eq!(cursor_at(&mut md, iced::Point::new(400., 360.)), mouse::Interaction::Hidden);
    md.deliver(vec![Message::Markdown(md_doc, M::More(true))]);
    md.settle(vec![]);
    let more = menu_rows(&mut md, &prev::fl!("menu-start-screen"), &prev::fl!("menu-settings"), 196.);
    assert_arrow_over(&mut md, more, "Markdown, Laser on, More menu");

    for (name, mut photo) in [("Photo", photo_app(1100.)), ("SVG", svg_app(1100.))] {
        let photo_doc = photo.doc();
        photo.deliver(vec![Message::Image(photo_doc, I::Laser(Laser::SetActive(true)))]);
        photo.settle(vec![]);
        photo.deliver(vec![Message::Image(photo_doc, I::ToggleOverflow)]);
        photo.settle(vec![]);
        let more = menu_rows(&mut photo, &prev::fl!("menu-start-screen"), &prev::fl!("menu-settings"), 196.);
        assert_arrow_over(&mut photo, more, &format!("{name}, Laser on, More menu"));
    }
}


/// Hiding the pointer is one on/off state per window (winit swaps in a blank
/// pointer picture), never AppKit's counted `NSCursor hide`/`unhide`, where
/// one missed `unhide` would leave the pointer gone over everything.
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
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs" || e == "m" || e == "swift") {
                let text = std::fs::read_to_string(&path).unwrap_or_default();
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


// Round 2: chained submenus (More → Open File → Open in New Tab), switching
// between submenus, and the page's own pointer right next to the menus.

/// The card a menu row sits on: the outermost container around its label.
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

/// The pointer the window asks for at every point 12 pt apart below the
/// reading bar.
fn pointer_map(app: &mut App) -> Vec<(iced::Point, mouse::Interaction)> {
    let mut map = Vec::new();
    let size = app.size;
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

/// Over the open menus' cards the pointer is a visible arrow; everywhere
/// else (the page paper around them included) it is exactly what the window
/// showed there before any menu opened. The one exception is the Laser,
/// which stands down while a menu is open (wish #94): there the page shows
/// what it shows with the Laser off (`laser_off`), never a menu's arrow.
fn assert_only_menus_take_the_pointer(
    app: &mut App,
    before: &[(iced::Point, mouse::Interaction)],
    laser_off: Option<&[(iced::Point, mouse::Interaction)]>,
    menus: &[Rectangle],
    scene: &str,
) {
    let near = |surface: &Rectangle, at: iced::Point, margin: f32| {
        at.x >= surface.x - margin
            && at.x <= surface.x + surface.width + margin
            && at.y >= surface.y - margin
            && at.y <= surface.y + surface.height + margin
    };
    // A missing or clipped-away card must not silently shrink the scan.
    assert!(!menus.is_empty(), "{scene}: no menus");
    for card in menus {
        assert!(
            before.iter().any(|(at, _)| near(card, *at, -1.)),
            "{scene}: no samples inside {card:?}"
        );
    }
    assert!(
        before.iter().any(|(at, _)| menus.iter().all(|m| !near(m, *at, 2.))),
        "{scene}: no page samples outside the menus"
    );
    let mut hidden_in_menu = Vec::new();
    let mut taken_from_page = Vec::new();
    scan_pointers(app, |sample| {
        for (index, &(at, page)) in before.iter().enumerate() {
            if menus.iter().any(|menu| near(menu, at, -1.)) {
                let now = sample(at);
                if !matches!(now, mouse::Interaction::Idle | mouse::Interaction::Pointer) {
                    hidden_in_menu.push((at.x, at.y, now));
                }
            } else if !menus.iter().any(|menu| near(menu, at, 2.)) {
                let now = sample(at);
                let standing_down = laser_off.map(|map| map[index]);
                debug_assert!(standing_down.is_none_or(|(point, _)| point == at));
                if now != page && standing_down.is_none_or(|(_, plain)| now != plain) {
                    taken_from_page.push((at.x, at.y, page, now));
                }
            }
        }
    });
    assert!(
        hidden_in_menu.is_empty(),
        "{scene}: over the open menus the pointer must be a visible arrow, but {} points were \
         not, e.g. {:?}",
        hidden_in_menu.len(),
        &hidden_in_menu[..hidden_in_menu.len().min(6)]
    );
    assert!(
        taken_from_page.is_empty(),
        "{scene}: outside the open menus the page keeps its own pointer (the Eraser circle or \
         the Laser), but {} points changed, e.g. (x, y, before, now) {:?}",
        taken_from_page.len(),
        &taken_from_page[..taken_from_page.len().min(6)]
    );
}

fn surfaces(app: &mut App, labels: &[&str]) -> Vec<Rectangle> {
    labels
        .iter()
        .map(|label| surface_of(app, label).unwrap_or_else(|| panic!("menu with {label} is not shown")))
        .collect()
}

const START: &str = "Start Screen";
const OPEN_FILE: &str = "Open File";
const NEW_TAB: &str = "Open in New Tab";
const NEW_WINDOW: &str = "Open in New Window";
const FINDER: &str = "Open from Finder";

/// More → Open File → Open in New Tab, opened with real clicks.
fn open_the_chain(app: &mut App, scene: &str) {
    toolbar_click_label(app, OPEN_FILE);
    assert!(shown(app, NEW_TAB), "{scene}: a click on Open File opens its submenu");
    toolbar_click_label(app, NEW_TAB);
    assert!(shown(app, FINDER), "{scene}: a click on Open in New Tab opens its submenu");
}

/// A PDF with the Eraser chosen or the Laser on, and the page's pointer
/// with the Laser off (it stands down while a menu is open) and as set up.
type CursorChecks = Vec<(iced::Point, mouse::Interaction)>;
fn pdf_scene(eraser: bool, laser: bool) -> (App, CursorChecks, CursorChecks) {
    let mut app = pdf_with(eraser, false);
    let plain = pointer_map(&mut app);
    if laser {
        let doc = app.doc();
        app.deliver(vec![Message::Pdf(doc, P::Laser(Laser::SetActive(true)))]);
        app.settle(vec![]);
    }
    let before = pointer_map(&mut app);
    (app, plain, before)
}

const PDF_SCENES: [(&str, bool, bool); 2] = [("PDF, Eraser chosen", true, false), ("PDF, Laser on", false, true)];

/// Clicks reach the menu under the pointer at every depth, whichever
/// submenu is open: the reviewer's hold on 7870e20 (a click on More's Page
/// Tools row was lost while Open File → Open in New Tab was open).
#[test]
fn ui_invariant_clicks_reach_every_level_of_chained_submenus() {
    load_ui_fonts();
    for (scene, eraser, laser) in PDF_SCENES {
        let mut app = pdf_with(eraser, laser);
        let doc = app.doc();
        app.deliver(vec![Message::Pdf(doc, P::Overflow(Some(Bar::Main)))]);
        app.settle(vec![]);
        open_the_chain(&mut app, scene);

        // A click two menus down switches the third: Open in New Window's
        // submenu replaces Open in New Tab's, lower down beside its row.
        let new_tab_menu = surface_of(&mut app, FINDER).unwrap();
        toolbar_click_label(&mut app, NEW_WINDOW);
        let new_window_menu = surface_of(&mut app, FINDER).expect("Open in New Window's submenu");
        assert!(
            new_window_menu.y > new_tab_menu.y,
            "{scene}: a click on Open in New Window must reach Open File and switch its submenu \
             ({new_tab_menu:?} -> {new_window_menu:?})"
        );

        // A click back in More, two menus beneath the last one, reaches
        // More: Page Tools replaces the Open File menus.
        toolbar_click_label(&mut app, &prev::fl!("reading-page-tools"));
        assert!(
            shown(&mut app, "Delete Page"),
            "{scene}: a click on More's Page Tools row while Open File's submenus are open must \
             reach More and open Page Tools"
        );
        assert!(!shown(&mut app, NEW_TAB), "{scene}: Page Tools replaces Open File");

        // And back again: Open File replaces Page Tools.
        toolbar_click_label(&mut app, OPEN_FILE);
        assert!(shown(&mut app, NEW_TAB), "{scene}: a click on Open File beside Page Tools opens Open File");
        assert!(!shown(&mut app, "Delete Page"), "{scene}: Open File replaces Page Tools");

        // With the pointer resting on a More row while Open File's submenus
        // are pinned beside it, the keyboard still reaches the menus: Escape
        // closes them all and the page gets its own pointer back.
        toolbar_click_label(&mut app, NEW_TAB);
        let row = label_bounds(&mut app, START).unwrap();
        move_pointer(&mut app, row.center());
        dispatch_real_escape(&mut app);
        assert!(!shown(&mut app, START), "{scene}: Escape closes More and its submenus");
        assert!(!shown(&mut app, FINDER), "{scene}: Escape closes every submenu");
        assert_eq!(cursor_at(&mut app, PAGE), mouse::Interaction::Hidden, "{scene}: after Escape");

        // A click on the paper outside every menu closes them all.
        app.deliver(vec![Message::Pdf(doc, P::Overflow(Some(Bar::Main)))]);
        app.settle(vec![]);
        open_the_chain(&mut app, scene);
        let paper = iced::Point::new(200., 500.);
        toolbar_click(&mut app, paper);
        assert!(!shown(&mut app, START), "{scene}: a click on the paper closes More");
        assert!(!shown(&mut app, FINDER), "{scene}: a click on the paper closes every submenu");
        assert_eq!(cursor_at(&mut app, PAGE), mouse::Interaction::Hidden, "{scene}: after the click outside");
    }

    // Markdown, Photo and SVG share the Open File menus: a click on More's
    // Open File row, two menus beneath the last one, reaches More and closes
    // them.
    for (scene, mut app) in other_formats_with_more_open(false) {
        open_the_chain(&mut app, scene);
        toolbar_click_label(&mut app, OPEN_FILE);
        assert!(
            !shown(&mut app, NEW_TAB),
            "{scene}: a click on More's Open File row while its submenus are open must reach More"
        );
        assert!(shown(&mut app, START), "{scene}: More stays open");
        dispatch_real_escape(&mut app);
        assert!(!shown(&mut app, START), "{scene}: Escape closes More");
    }
}

/// Over chained and switched submenus the arrow covers exactly the menu
/// cards: never the page paper beside them, where the Eraser circle (or the
/// page's own pointer, while the Laser stands down) belongs.
#[test]
fn ui_invariant_only_menu_cards_take_the_pointer_over_chained_submenus() {
    load_ui_fonts();
    for (scene, eraser, laser) in PDF_SCENES {
        let (mut app, plain, before) = pdf_scene(eraser, laser);
        let laser_off = laser.then_some(plain.as_slice());
        let doc = app.doc();
        assert_eq!(cursor_at(&mut app, PAGE), mouse::Interaction::Hidden, "{scene}: the page hides the pointer");
        app.deliver(vec![Message::Pdf(doc, P::Overflow(Some(Bar::Main)))]);
        app.settle(vec![]);
        open_the_chain(&mut app, scene);
        let menus = surfaces(&mut app, &[START, NEW_TAB, FINDER]);
        assert_only_menus_take_the_pointer(&mut app, &before, laser_off, &menus, &format!("{scene}, More → Open File → Open in New Tab"));
        toolbar_click_label(&mut app, NEW_WINDOW);
        let menus = surfaces(&mut app, &[START, NEW_TAB, FINDER]);
        assert_only_menus_take_the_pointer(&mut app, &before, laser_off, &menus, &format!("{scene}, More → Open File → Open in New Window"));
        app.deliver(vec![Message::Pdf(doc, P::PinPageTools)]);
        app.settle(vec![]);
        let menus = surfaces(&mut app, &[START, "Delete Page"]);
        assert_only_menus_take_the_pointer(&mut app, &before, laser_off, &menus, &format!("{scene}, More → Page Tools"));
        app.deliver(vec![Message::Pdf(doc, P::Overflow(None))]);
        app.settle(vec![]);
        assert_eq!(pointer_map(&mut app), before, "{scene}: closing the menus gives the page its pointer back everywhere");
    }

    for (scene, mut app) in other_formats_with_more_open(true) {
        // The page's pointer before More opened, with the Laser off and on.
        let (plain, before) = app.maps.take().unwrap();
        open_the_chain(&mut app, scene);
        let menus = surfaces(&mut app, &[START, NEW_TAB, FINDER]);
        assert_only_menus_take_the_pointer(&mut app, &before, Some(&plain), &menus, &format!("{scene}, Laser on, More → Open File → Open in New Tab"));
        dispatch_real_escape(&mut app);
        assert!(!shown(&mut app, START), "{scene}: Escape closes More");
        assert_eq!(pointer_map(&mut app), before, "{scene}: closing the menus gives the page its pointer back everywhere");
    }
}

type PointerMap = Vec<(iced::Point, mouse::Interaction)>;

/// A Markdown, Photo or SVG window with the Laser on and More open, and
/// (when measured) the page's pointer before More opened, with the Laser
/// off and on.
struct Format {
    app: App,
    maps: Option<(PointerMap, PointerMap)>,
}

impl std::ops::Deref for Format {
    type Target = App;
    fn deref(&self) -> &App {
        &self.app
    }
}

impl std::ops::DerefMut for Format {
    fn deref_mut(&mut self) -> &mut App {
        &mut self.app
    }
}

fn other_formats_with_more_open(measure: bool) -> [(&'static str, Format); 3] {
    [("Markdown", markdown_app(1100.)), ("Photo", photo_app(1100.)), ("SVG", svg_app(1100.))].map(
        |(scene, mut app)| {
            let doc = app.doc();
            let plain = if measure { pointer_map(&mut app) } else { Vec::new() };
            let laser = Laser::SetActive(true);
            let more = if scene == "Markdown" {
                app.deliver(vec![Message::Markdown(doc, M::Laser(laser))]);
                Message::Markdown(doc, M::More(true))
            } else {
                app.deliver(vec![Message::Image(doc, I::Laser(laser))]);
                Message::Image(doc, I::ToggleOverflow)
            };
            app.settle(vec![]);
            let before = if measure { pointer_map(&mut app) } else { Vec::new() };
            assert!(
                !measure || before.iter().any(|(_, pointer)| *pointer == mouse::Interaction::Hidden),
                "{scene}: the Laser hides the pointer over the page"
            );
            app.deliver(vec![more]);
            app.settle(vec![]);
            assert!(shown(&mut app, START), "{scene}: More is open");
            (scene, Format { app, maps: Some((plain, before)) })
        },
    )
}

#[test]
fn ui_invariant_markup_more_opens_shapes_and_styles_beside_the_pointer() {
    load_ui_fonts();
    let mut app = pdf_with(true, false);
    let doc = app.doc();
    let open = Message::Pdf(doc, P::Overflow(Some(Bar::Markup)));
    app.deliver(vec![
        Message::Pdf(doc, P::ToggleMarkupBar),
        Message::Pdf(doc, P::Edit(EditMessage::SetTool(Tool::Eraser))),
        open.clone(),
    ]);
    app.settle(vec![]);
    let row = prev::fl!("markup-more-extras");
    let star = prev::fl!("markup-shape-star");
    let style = prev::fl!("markup-shape-style");
    let font = prev::fl!("markup-text-style");
    let root = label_bounds(&mut app, &row).unwrap().center();
    move_pointer(&mut app, root);
    let choice = label_bounds(&mut app, &star).expect("hover should open the shape choices");
    assert!(choice.x + choice.width < root.x, "shape choices must open to the left");
    let target = label_bounds(&mut app, &style).unwrap().center();
    // Travel across the seam, then down within the submenu.
    for i in 1..=12 {
        move_pointer(&mut app, iced::Point::new(root.x + (target.x - root.x) * i as f32 / 12., root.y));
        assert!(shown(&mut app, &star), "lost the hover path at {i}");
    }
    move_pointer(&mut app, target);
    let dashed = label_bounds(&mut app, &prev::fl!("markup-dashed")).unwrap();
    assert!(dashed.x + dashed.width < target.x, "style choices must open to the left");
    assert!(shown(&mut app, &prev::fl!("markup-border-color")));
    assert!(shown(&mut app, &prev::fl!("markup-fill-color")));
    let cards = surfaces(&mut app, &[&row, &star, &prev::fl!("markup-dashed")]);
    for card in cards {
        assert_arrow_over(&mut app, card.shrink(5.), "Markup ⋯ with Shape style open");
    }
    toolbar_click_label(&mut app, &font);
    assert!(shown(&mut app, "Helvetica") && !shown(&mut app, &prev::fl!("markup-dashed")));
    toolbar_click_label(&mut app, "Courier");
    assert!(shown(&mut app, "Courier"), "style stays open for further choices");
    toolbar_click_label(&mut app, &star);
    assert_eq!(app.pdf().viewer().unwrap().edit.tool, Tool::Shape(prev::pdf::markup::Shape::Star));
    assert!(app.pdf().overflow_shown() && shown(&mut app, &star));
    dispatch_real_escape(&mut app);
    assert!(!app.pdf().overflow_shown());
    app.deliver(vec![open]);
    app.settle(vec![]);
    assert!(!shown(&mut app, &star), "reopening starts with only the main choices");
}

#[test]
fn ui_invariant_markup_shapes_menu_takes_only_its_own_surface_and_clicks() {
    load_ui_fonts();
    let mut app = pdf_with(true, false);
    let doc = app.doc();
    app.deliver(vec![Message::Pdf(doc, P::ToggleMarkupBar)]);
    app.settle(vec![]);
    app.deliver(vec![Message::Pdf(doc, P::Edit(EditMessage::SetTool(Tool::Eraser)))]);
    app.settle(vec![]);
    let before = pointer_map(&mut app);
    app.deliver(vec![Message::Pdf(doc, P::Menu(Some(pdf_window::Menu::Shapes)))]);
    app.settle(vec![]);
    let rectangle = prev::fl!("markup-shape-rectangle");
    let menus = surfaces(&mut app, &[&rectangle]);
    assert_only_menus_take_the_pointer(&mut app, &before, None, &menus, "PDF, Eraser chosen, Shapes menu");
    toolbar_click_label(&mut app, &rectangle);
    assert!(
        matches!(app.pdf().viewer().unwrap().edit.tool, Tool::Shape(_)),
        "a click on the Shapes menu's Rectangle row picks the shape tool, got {:?}",
        app.pdf().viewer().unwrap().edit.tool
    );
}

/// The Eraser circle is drawn on the paper beside open submenus, exactly as
/// with no menu open, and the paper under it stays clean once the pointer
/// leaves: the menus take only their own cards.
#[test]
fn ui_invariant_eraser_circle_shows_on_paper_beside_open_submenus() {
    load_ui_fonts();
    fn patch(app: &mut App, center: iced::Point) -> Vec<u8> {
        let (width, _, pixels) = render_app_rgba(app, Theme::Light);
        let (x, y, radius) = ((2. * center.x) as usize, (2. * center.y) as usize, 30);
        let mut region = Vec::new();
        for row in y - radius..y + radius {
            let start = 4 * (row * width as usize + x - radius);
            region.extend_from_slice(&pixels[start..start + 8 * radius]);
        }
        region
    }
    let mut app = pdf_with(true, false);
    let doc = app.doc();
    let circle = prev::pdf::viewer::editing::ToolSetting::EraserMode(
        prev_store::settings::EraserMode::Circle,
    );
    app.deliver(vec![Message::Pdf(doc, P::Edit(EditMessage::ToolSetting(circle, false)))]);
    app.settle(vec![]);
    app.pointer = mouse::Cursor::Unavailable;
    let paper = patch(&mut app, PAGE);
    move_pointer(&mut app, PAGE);
    let with_circle = patch(&mut app, PAGE);
    assert_ne!(paper, with_circle, "the Eraser circle draws on the paper");

    move_pointer(&mut app, iced::Point::new(PAGE.x, 120.));
    app.pointer = mouse::Cursor::Unavailable;
    app.deliver(vec![Message::Pdf(doc, P::Overflow(Some(Bar::Main)))]);
    app.settle(vec![]);
    open_the_chain(&mut app, "PDF, circle Eraser");
    let menus = surfaces(&mut app, &[START, NEW_TAB, FINDER]);
    assert!(menus.iter().all(|menu| !menu.contains(PAGE)), "the test point is on bare paper");
    move_pointer(&mut app, PAGE);
    assert!(shown(&mut app, FINDER), "moving over the paper leaves the pinned submenus open");
    assert_eq!(
        patch(&mut app, PAGE),
        with_circle,
        "the Eraser circle shows on the paper beside open submenus, as with no menu open"
    );
}
