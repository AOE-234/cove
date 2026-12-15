//! Premium pass D: follow-ups from the reviewers and the on-screen audit.
//! Each test checks one item of `work/Premium pass D - reviewer follow-ups
//! (spec).md` on the real laid-out or drawn window. Synthetic files only.
//! (D1 is checked beside its status text in `reading_bar.rs`, D5 in the
//! dark scroll-thumb test, D7 beside the Share menu in `menu_macos.rs`,
//! D11 beside the Downloads save in `drag.rs`, and D12 in `laser.rs`.)

use super::premium_audit::{hover_until_tip, hovered_element};
use super::*;

fn cove(dark: bool) -> Theme {
    ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true)
}

/// A click at (x, y) after the pointer has left the window, so no hover
/// help opened by earlier clicks can stand in the way.
fn fresh_click(app: &mut App, x: f32, y: f32) -> Vec<P> {
    app.pointer = mouse::Cursor::Unavailable;
    let _ = app.pass(&[Event::Mouse(mouse::Event::CursorLeft)]);
    click_at(app, x, y)
}

fn send(app: &mut App, message: P) {
    app.deliver(vec![Message::Pdf(app.doc(), message)]);
    app.settle(vec![]);
}

/// D2: the Bookmarks sidebar has no visible "Clear All…" button. Its count
/// row ends in a 28-point "…" button, "Bookmark Actions" on hover, whose
/// menu ends with "Delete All Bookmarks…" after a divider. Choosing it goes
/// through the same confirmation as before, so nothing is removed without
/// one, and every bookmark of the file is still there.
#[test]
fn ui_invariant_bookmarks_sidebar_keeps_delete_all_in_bookmark_actions() {
    load_ui_fonts();
    let _file = super::super::bookmark_file_lock();
    let mut app = super::super::bookmark_fixture();
    let path = app.pdf().path().to_path_buf();
    let stored = || {
        prev_store::bookmarks::BookmarkStore::load_from(
            &prev_store::bookmarks::default_path().unwrap(),
        )
        .get(&path)
        .len()
    };
    send(&mut app, P::ToggleBookmark(0));
    send(&mut app, P::ToggleBookmark(1));
    send(&mut app, P::ShowSidebar(Some(pdf_window::Sidebar::Bookmarks)));
    assert_eq!(stored(), 2);
    let labels: Vec<String> = laid_out_labels(&mut app).into_iter().map(|(t, _)| t).collect();
    for gone in ["Clear All…", "Delete All Bookmarks…", "Delete All…"] {
        assert!(!labels.iter().any(|t| t == gone), "{gone} is not on view: {labels:?}");
    }
    let count = label_bounds(&mut app, "2 bookmarks").expect("the count row");

    // The "…" button at the end of the count row: 28 points square.
    let row_y = count.center_y();
    let hits: Vec<u32> = (0..400)
        .filter(|&x| {
            fresh_click(&mut app, x as f32, row_y)
                .iter()
                .any(|m| matches!(m, P::BookmarkActions(true)))
        })
        .collect();
    let (first, last) = (*hits.first().expect("a Bookmark Actions button"), *hits.last().unwrap());
    assert!(first as f32 > count.x + count.width, "the button is right of the count");
    assert!(
        (27..=29).contains(&(last - first + 1)),
        "the button is 28 points wide: {first}..={last}"
    );
    let centre = (first + last) as f32 / 2.;
    let tall: Vec<u32> = (0..160)
        .filter(|&y| {
            fresh_click(&mut app, centre, y as f32)
                .iter()
                .any(|m| matches!(m, P::BookmarkActions(true)))
        })
        .collect();
    assert!((27..=29).contains(&tall.len()), "the button is 28 points tall: {tall:?} count {count:?}");
    hover_until_tip(&mut app, iced::Point::new(centre, row_y));
    assert!(
        label_bounds(&mut app, "Bookmark Actions").is_some(),
        "its tooltip says \"Bookmark Actions\""
    );
    app.pointer = mouse::Cursor::Unavailable;

    send(&mut app, P::BookmarkActions(true));
    let toggle = label_bounds(&mut app, "Remove Bookmark from This Page")
        .or_else(|| label_bounds(&mut app, "Bookmark This Page"))
        .expect("the page's own bookmark row first");
    let delete =
        label_bounds(&mut app, "Delete All Bookmarks…").expect("Delete All Bookmarks… in the menu");
    assert!(delete.y > toggle.y + 28., "Delete All Bookmarks… is last, after a divider");
    assert!(delete.y > count.y, "the menu opens below its button");
    let chose = click_at(&mut app, delete.center_x(), delete.center_y());
    assert!(
        chose.iter().any(|m| matches!(m, P::ClearBookmarks)),
        "Delete All Bookmarks… asks to clear the bookmarks: {chose:?}"
    );
    // The confirmation cannot be answered here, so nothing may be removed.
    send(&mut app, P::ClearBookmarks);
    assert_eq!(stored(), 2, "every bookmark is kept without a confirmation");
    assert!(label_bounds(&mut app, "2 bookmarks").is_some());
    assert!(
        label_bounds(&mut app, "Delete All Bookmarks…").is_none(),
        "choosing closes the menu"
    );
}

/// D3, revised by wish 278: tooltips are a raised card in the theme's own
/// colours (the palest warm cream in light mode, the menus' raised tone
/// in dark), never the inverted slate, at 4.5:1 or better in every theme. The
/// drawn card has that colour.
#[test]
fn ui_invariant_dark_tooltips_use_the_warm_inverse() {
    use ui::scheme::contrast_ratio;
    load_ui_fonts();
    for (name, seed, cove) in [
        ("Cove", ui::scheme::COVE_SEED, true),
        ("Blue", Color::from_rgb8(0x00, 0x7a, 0xff), false),
        ("Green", Color::from_rgb8(0x2e, 0x7d, 0x32), false),
    ] {
        for dark in [false, true] {
            let theme = ui::scheme::theme(name.into(), seed, dark, cove);
            let scheme = ui::Scheme::of(&theme);
            let (fill, ink) = ui::style::tooltip_colors(&scheme);
            let style = ui::style::tooltip(&theme);
            assert_eq!(style.background, Some(iced::Background::Color(fill)));
            assert_eq!(style.text_color, Some(ink));
            let ratio = contrast_ratio(fill, ink);
            eprintln!("D3 tooltip {name} dark {dark}: {ratio:.2}:1");
            assert!(ratio >= 4.5, "{name} dark {dark}: {ratio:.2}:1");
            // Wish 278: never the inverted dark card with white text in
            // light mode (in dark mode the raised tone of the plain System
            // greys happens to be that slate's colour, and is meant).
            if !dark {
                assert_ne!(fill, scheme.inverse_surface, "{name}: not the slate");
            }
            assert_eq!(ink, scheme.on_surface, "{name} dark {dark}: the title ink");
            if dark {
                assert_eq!(fill, scheme.menu, "{name}: the menus' raised tone");
            } else {
                assert_eq!(fill, scheme.surface_container_low, "{name}: the palest warm cream");
            }
            assert!(style.border.width >= 1.0, "{name} dark {dark}: outlined");
        }
    }
    let dark = cove(true);
    let [r, g, b, _] = ui::style::tooltip_colors(&ui::Scheme::of(&dark)).0.into_rgba8();
    assert!(r > b && r >= g, "Cove's dark card is warm: {r} {g} {b}");

    // The drawn card, below a control in Cove dark.
    let shot = hovered_element(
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
        &dark,
        true,
    );
    let card = ui::style::tooltip_colors(&ui::Scheme::of(&dark)).0.into_rgba8();
    let found = shot.pixels().filter(|p| (0..3).all(|c| p.0[c].abs_diff(card[c]) <= 2)).count();
    assert!(found > 400, "the warm card is drawn ({found} pixels)");
}

/// D4: when the Markdown contents list's scroll bar widens, the selected
/// row's tint ends at least 4 points before the bar's left edge. The tint
/// is inset; the heading's text stays where it was.
#[test]
fn ui_invariant_markdown_contents_tint_clears_the_widened_bar() {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let mut app = App::open_with(
        "Long contents.md",
        |path| {
            let text = (1..=80)
                .map(|n| format!("## Heading {n}\n\nA short paragraph.\n\n"))
                .collect::<String>();
            std::fs::write(path, text).unwrap()
        },
        held,
    );
    app.frame(TITLE_BAR, Size::new(1100., 700.), false);
    finish(&mut app);
    app.deliver(vec![Message::Markdown(app.doc(), M::Outline)]);
    app.settle(vec![]);
    finish(&mut app);
    // The list's right edge, as in the sidebar-zone test.
    let edge = 222.;
    for dark in [false, true] {
        let theme = cove(dark);
        // Wish 272: the chosen file's beige on Start.
        let tint = ui::Scheme::of(&theme).tool_sel.into_rgba8();
        let near = |a: [u8; 3], b: [u8; 4]| (0..3).all(|c| a[c].abs_diff(b[c]) <= 3);
        // The selected row: the tinted band down the list at x = 100.
        app.pointer = mouse::Cursor::Unavailable;
        let (w, h, rgba) = render_app_rgba(&mut app, theme.clone());
        let px = |rgba: &[u8], x: u32, y: u32| {
            let i = ((y * w + x) * 4) as usize;
            [rgba[i], rgba[i + 1], rgba[i + 2]]
        };
        let band: Vec<u32> = (108..h).filter(|&y| near(px(&rgba, 200, y), tint)).collect();
        assert!(!band.is_empty(), "dark {dark}: a selected contents row");
        let y = (band[0] + band[band.len() - 1]) / 2;
        // Its heading keeps its place: the list's 10-point padding and the
        // level-2 indent of 24 points.
        let row = laid_out_labels(&mut app)
            .into_iter()
            .find(|(t, b)| t.starts_with("Heading ") && (b.center_y() * 2. - y as f32).abs() < 20.)
            .expect("the selected heading's text");
        assert!((row.1.x - 34.).abs() <= 0.5, "the text keeps its place: {row:?}");

        // Widen the bar and look along the row.
        app.pointer = mouse::Cursor::Available(iced::Point::new(edge - 20., y as f32 / 2. + 200.));
        let _ = render_app_rgba(&mut app, theme.clone());
        let (_, _, rgba) = render_app_rgba(&mut app, theme.clone());
        let tint_end = (0..(edge as u32 * 2))
            .rev()
            .find(|&x| near(px(&rgba, x, y), tint))
            .expect("the selected row's tint") as f32
            / 2.
            + 0.5;
        // The widened sidebar bar: 7 points wide, 4.5 points in from the edge.
        let bar_left = edge - 4.5 - 7.;
        let paper = px(&rgba, ((tint_end + 1.) * 2.) as u32, y);
        let rail = px(&rgba, (bar_left * 2.) as u32 + 2, y);
        assert_ne!(paper, rail, "dark {dark}: the bar is drawn widened");
        eprintln!("D4 dark {dark}: tint ends {:.1} points before the widened bar", bar_left - tint_end);
        assert!(
            bar_left - tint_end >= 4.,
            "dark {dark}: the tint ends at {tint_end}, {} points before the bar at {bar_left}",
            bar_left - tint_end
        );
    }
}

/// D6: the PDF Inspector opens below the 54-point reading bar, as the left
/// sidebar does, and leaves the bar its full width. Its title is 15-point
/// semibold, its close button 24 points square, and the file's folder is one
/// line shortened in the middle with "…", the whole path on hover.
#[test]
fn ui_invariant_inspector_sits_under_the_reading_bar() {
    load_ui_fonts();
    let mut app = fixture(1100.);
    let bar_before: Vec<String> = (0..1100)
        .step_by(4)
        .flat_map(|x| fresh_click(&mut app, x as f32, 27.))
        .map(|m| format!("{m:?}"))
        .collect();
    send(&mut app, P::ToggleInspector);
    finish(&mut app);
    let bar_after: Vec<String> = (0..1100)
        .step_by(4)
        .flat_map(|x| fresh_click(&mut app, x as f32, 27.))
        .map(|m| format!("{m:?}"))
        .collect();
    assert_eq!(bar_before, bar_after, "the reading bar keeps its width and buttons");

    let title = label_bounds(&mut app, "Inspector").expect("the Inspector's title");
    assert!(title.y >= 54., "the Inspector starts below the bar: {title:?}");
    assert!(
        (title.height - 15. * 1.3).abs() <= 1.,
        "15-point title (line {:.1})",
        title.height
    );
    let row = title.center_y();
    let hits: Vec<u32> = (title.x as u32..1100)
        .filter(|&x| {
            fresh_click(&mut app, x as f32, row)
                .iter()
                .any(|m| matches!(m, P::ToggleInspector))
        })
        .collect();
    let (first, last) = (*hits.first().expect("a close button"), *hits.last().unwrap());
    assert!(
        (23..=25).contains(&(last - first + 1)),
        "the close button is 24 points wide: {first}..={last}"
    );
    let centre = (first + last) as f32 / 2.;
    let tall = (54..200)
        .filter(|&y| {
            fresh_click(&mut app, centre, y as f32)
                .iter()
                .any(|m| matches!(m, P::ToggleInspector))
        })
        .count();
    assert!((23..=25).contains(&tall), "the close button is 24 points tall: {tall}");

    let folder = app.pdf().path().parent().unwrap().to_string_lossy().into_owned();
    let labels = laid_out_labels(&mut app);
    let (shown, bounds) = labels
        .iter()
        .find(|(text, bounds)| {
            bounds.x > title.x
                && text.contains('…')
                && text.starts_with(&folder[..folder.find('/').unwrap() + 1])
        })
        .cloned()
        .unwrap_or_else(|| panic!("a shortened folder path in {labels:?}"));
    assert_eq!(shown.matches('…').count(), 1, "{shown:?}");
    assert!(bounds.height <= 21., "one line: {bounds:?}");
    let last_part = folder.rsplit('/').next().unwrap();
    assert!(shown.ends_with(last_part), "the end of the path is kept: {shown:?}");
    hover_until_tip(&mut app, bounds.center());
    assert!(
        label_bounds(&mut app, &folder).is_some(),
        "the whole path on hover"
    );
}

/// D8: Photo's More menu shows the Assistant with the same symbol the PDF
/// and Markdown bars use, not the Material robot. Checked by the drawn ink
/// of the row's icon against each picture drawn alone.
#[test]
fn ui_invariant_assistant_has_one_icon() {
    load_ui_fonts();
    let theme = cove(false);
    let mut photo = photo_app(1040.);
    photo.deliver(vec![Message::Image(photo.doc(), I::ToggleOverflow)]);
    photo.settle(vec![]);
    let label = label_bounds(&mut photo, "Assistant").expect("Assistant in More");
    let (w, _, rgba) = render_app_rgba(&mut photo, theme.clone());
    // The row's 15-point icon box ends 7 points left of its label.
    let (x0, y0) = (label.x - 7. - 15., label.center_y() - 7.5);
    let menu = |dx: i32, dy: i32| -> Vec<bool> {
        let mut px = Vec::new();
        for y in 0..30 {
            for x in 0..30 {
                let gx = ((x0 * 2.) as i32 + x + dx) as u32;
                let gy = ((y0 * 2.) as i32 + y + dy) as u32;
                let i = ((gy * w + gx) * 4) as usize;
                px.push(rgba[i].min(rgba[i + 1]).min(rgba[i + 2]) < 200);
            }
        }
        px
    };
    let alone = |icon: fn() -> Element<'static, ()>| -> Vec<bool> {
        let shot = hovered_element(
            || {
                iced::widget::container(icon())
                    .padding(iced::Padding::default().left(20).top(20))
                    .into()
            },
            Size::new(60., 60.),
            iced::Point::new(0., 0.),
            &theme,
            false,
        );
        let mut px = Vec::new();
        for y in 40..70 {
            for x in 40..70 {
                let p = shot.get_pixel(x, y).0;
                px.push(p[0].min(p[1]).min(p[2]) < 200);
            }
        }
        px
    };
    let overlap = |a: &[bool], b: &[bool]| {
        let both = a.iter().zip(b).filter(|(a, b)| **a && **b).count() as f32;
        let either = a.iter().zip(b).filter(|(a, b)| **a || **b).count() as f32;
        both / either.max(1.)
    };
    let best = |reference: &[bool]| {
        (-2..=2)
            .flat_map(|dx| (-2..=2).map(move |dy| (dx, dy)))
            .map(|(dx, dy)| overlap(&menu(dx, dy), reference))
            .fold(0f32, f32::max)
    };
    let symbol = alone(|| {
        ui::reading::sf_symbol(
            ui::reading::ASSISTANT_SYMBOL,
            Icon::SmartToy,
            13.,
            15,
            false,
            ui::reading::SymbolTint::Ink,
        )
    });
    let robot = alone(|| {
        iced::widget::container(ui::icon(Icon::SmartToy, 15.))
            .width(15)
            .center_x(15)
            .into()
    });
    assert!(symbol.iter().any(|on| *on) && robot.iter().any(|on| *on));
    let (as_symbol, as_robot) = (best(&symbol), best(&robot));
    eprintln!("D8 icon overlap: Assistant symbol {as_symbol:.2}, robot {as_robot:.2}");
    assert!(
        as_symbol >= 0.6 && as_symbol > as_robot + 0.2,
        "the row draws the bars' Assistant symbol ({as_symbol:.2}), not the robot ({as_robot:.2})"
    );
}

/// D9: while a photo is being prepared for Markup the Pen does not look
/// active. Only once preparing has taken longer than 150 ms does the bar
/// say "Preparing photo…" (in the secondary text colour, where the markup
/// tools will be); when the photo is ready the notice goes and the Pen is
/// active.
#[test]
fn ui_invariant_photo_markup_says_it_is_preparing() {
    load_ui_fonts();
    let mut photo = photo_app(1040.);
    let doc = photo.doc();
    photo.deliver(vec![Message::Image(doc, I::ToggleMarkup)]);
    photo.settle(vec![]);
    {
        let images = photo.prev.images_mut(doc).unwrap();
        assert!(images.markup_shown(), "Markup is on its way");
        assert!(!images.markup_ready_shown(), "the Pen is not active while preparing");
        assert!(!images.markup_preparing_shown(), "a quick start shows no notice");
    }
    assert!(label_bounds(&mut photo, "Preparing photo…").is_none());

    // 150 ms later the photo is still being prepared.
    photo.deliver(vec![Message::Image(doc, I::MarkupSlow(0))]);
    photo.settle(vec![]);
    assert!(photo.prev.images_mut(doc).unwrap().markup_preparing_shown());
    assert!(!photo.prev.images_mut(doc).unwrap().markup_ready_shown());
    let notice = label_bounds(&mut photo, "Preparing photo…").expect("the notice");
    assert!(
        notice.y >= 54. && notice.y + notice.height <= 54. + 48.,
        "it sits in the markup bar's place under the bar: {notice:?}"
    );
    assert_eq!(prev::fl!("image-markup-preparing").matches('…').count(), 1);

    finish(&mut photo);
    let images = photo.prev.images_mut(doc).unwrap();
    assert!(images.markup_ready_shown(), "the Pen is active once the photo is ready");
    assert!(!images.markup_preparing_shown());
    assert!(label_bounds(&mut photo, "Preparing photo…").is_none());
}

/// D10: a Grid card's date and folder line sits 6 points below a one-line
/// name, not below an empty second line; a selected List row keeps its
/// date, at 4.5:1 or better on the selection colour.
#[test]
fn ui_invariant_start_cards_keep_their_date_close_and_visible() {
    let mut start = start_app(960., false);
    let photo = start._dir.path().join("Bench.png");
    ::image::RgbaImage::from_pixel(8, 8, ::image::Rgba([200, 120, 90, 255]))
        .save(&photo)
        .unwrap();
    start.recent(&[photo]);
    start.deliver(vec![Message::StartView(start.id, prev_store::settings::StartView::Grid)]);
    start.settle(vec![]);
    let texts = inspect_geometry(&mut start).texts;
    let name = texts
        .iter()
        .find(|(t, _)| t == "Bench.png")
        .map(|(_, b)| *b)
        .expect("the card's name");
    let caption = texts
        .iter()
        .filter(|(_, b)| b.y > name.y + 1. && b.y < name.y + 60. && b.x < name.x + 200.)
        .map(|(_, b)| *b)
        .min_by(|a, b| a.y.total_cmp(&b.y))
        .expect("the date and folder line");
    let gap = caption.y - (name.y + name.height);
    eprintln!("D10 grid: caption {gap:.1} points below the name");
    assert!((4.5..=7.5).contains(&gap), "the caption sits 6 points below the name: {gap:.1}");

    start.deliver(vec![Message::StartView(start.id, prev_store::settings::StartView::List)]);
    start.settle(vec![]);
    // The row's date: its right-most text before it is selected.
    let date = inspect_geometry(&mut start)
        .texts
        .into_iter()
        .filter(|(_, b)| (b.center_y() - name_row(&mut start)).abs() < 20.)
        .max_by(|a, b| a.1.x.total_cmp(&b.1.x))
        .map(|(t, _)| t)
        .expect("the row's date");
    assert!(!date.is_empty() && date != "Bench.png");
    start.deliver(vec![Message::StartMove(start.id, start::Move::Down)]);
    start.settle(vec![]);
    let texts = inspect_geometry(&mut start).texts;
    assert!(texts.iter().any(|(t, _)| *t == date), "the selected row keeps its date: {texts:?}");
    assert!(texts.iter().any(|(t, _)| t == "↩"), "beside the Return key");
    for dark in [false, true] {
        let theme = cove(dark);
        let ratio = ui::scheme::contrast_ratio(ui::reading::ink(&theme), ui::reading::tool_sel_fill(&theme));
        eprintln!("D10 list dark {dark}: date on the selection {ratio:.2}:1");
        assert!(ratio >= 4.5, "dark {dark}: the date on the selection {ratio:.2}:1");
    }
}

/// The middle of the List row named "Bench.png".
fn name_row(start: &mut App) -> f32 {
    inspect_geometry(start)
        .texts
        .into_iter()
        .find(|(t, _)| t == "Bench.png")
        .map(|(_, b)| b.center_y() + 9.)
        .expect("the List row")
}
