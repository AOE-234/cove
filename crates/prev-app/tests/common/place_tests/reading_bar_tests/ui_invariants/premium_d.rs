//! Premium pass D: follow-ups from the reviewers and the on-screen audit.
//! Each test checks one item on the real laid-out or drawn window.

use super::*;
use super::{hover_until_tip, hovered_element};
use prev_test_kit::reading::cove_theme as cove;

/// Probes the hit-box `(first_x, width, height)` of a button emitting `matches`
/// along `xs` at `row_y`, then vertically along `ys` at its horizontal centre.
fn probe_button_box(
    app: &mut App,
    xs: std::ops::Range<u32>,
    row_y: f32,
    ys: std::ops::Range<u32>,
    matches: impl Fn(&P) -> bool,
) -> (u32, usize, usize) {
    let hits: Vec<u32> = xs
        .filter(|&x| fresh_click(app, x as f32, row_y).iter().any(&matches))
        .collect();
    let (&first, &last) = (hits.first().expect("button hit"), hits.last().unwrap());
    let centre = (first + last) as f32 / 2.;
    let tall = ys
        .filter(|&y| fresh_click(app, centre, y as f32).iter().any(&matches))
        .count();
    (first, (last - first + 1) as usize, tall)
}

/// D2: Bookmarks sidebar keeps Delete All Bookmarks… inside a 28×28 "…"
/// Bookmark Actions menu, requiring confirmation so bookmarks stay intact.
#[test]
fn ui_invariant_bookmarks_sidebar_keeps_delete_all_in_bookmark_actions() {
    load_test_fonts();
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
    app.send_pdf_batch(vec![
        P::ToggleBookmark(0),
        P::ToggleBookmark(1),
        P::ShowSidebar(Some(pdf_window::Sidebar::Bookmarks)),
    ]);
    assert_eq!(stored(), 2);
    let labels: Vec<_> = laid_out_labels(&mut app)
        .into_iter()
        .map(|(t, _)| t)
        .collect();
    for gone in ["Delete All Bookmarks…", "Delete All…"] {
        assert!(
            !labels.iter().any(|t| t == gone),
            "{gone} is not on view: {labels:?}"
        );
    }
    let count = label_bounds(&mut app, "2 bookmarks").expect("the count row");
    let row_y = count.center_y();
    let (first, width, tall) = probe_button_box(&mut app, 0..400, row_y, 0..160, |m| {
        matches!(m, P::BookmarkActions(true))
    });
    assert!(
        first as f32 > count.x + count.width,
        "button right of count"
    );
    assert!(
        (27..=29).contains(&width) && (27..=29).contains(&tall),
        "28pt square: {width}×{tall}"
    );
    hover_until_tip(
        &mut app,
        iced::Point::new(first as f32 + width as f32 / 2., row_y),
    );
    assert!(
        label_bounds(&mut app, "Bookmark Actions").is_some(),
        "Bookmark Actions tooltip"
    );
    app.pointer = mouse::Cursor::Unavailable;

    app.send_pdf(P::BookmarkActions(true));
    let toggle = label_bounds(&mut app, "Remove Bookmark from This Page")
        .expect("page's own bookmark row first");
    assert!(label_bounds(&mut app, "Remove Bookmark").is_none());
    let hits: Vec<u32> = (0..400)
        .filter(|&x| {
            click_at(&mut app, x as f32, toggle.center_y())
                .iter()
                .any(|m| matches!(m, P::BookmarkThisPage))
        })
        .collect();
    let (left, right) = (
        *hits.first().unwrap() as f32,
        *hits.last().unwrap() as f32 + 1.,
    );
    assert!(right - (toggle.x + toggle.width) >= toggle.x - left);
    let delete = label_bounds(&mut app, "Delete All Bookmarks…").expect("Delete All in menu");
    assert!(
        delete.y > toggle.y + 28. && delete.y > count.y,
        "last after divider below button"
    );
    let chose = click_at(&mut app, delete.center_x(), delete.center_y());
    assert!(
        chose.iter().any(|m| matches!(m, P::ClearBookmarks)),
        "ClearBookmarks: {chose:?}"
    );
    app.send_pdf(P::ClearBookmarks);
    assert_eq!(stored(), 2, "every bookmark is kept without a confirmation");
    assert!(label_bounds(&mut app, "2 bookmarks").is_some());
    assert!(
        label_bounds(&mut app, "Delete All Bookmarks…").is_none(),
        "choosing closes menu"
    );
    app.send_pdf(P::BookmarkThisPage);
    assert_eq!(stored(), 1, "only the page on screen lost its bookmark");
    app.send_pdf(P::BookmarkActions(true));
    assert!(label_bounds(&mut app, "Bookmark This Page").is_some());
    assert_eq!(prev::fl!("reading-bookmark"), "Add Bookmark");
}

/// D3: tooltips are a raised card in the theme's own colours, never
/// the inverted slate in light mode, with ≥4.5:1 title & quieter hint ink, an
/// outline and a shadow across Cove, System, Custom and Green themes.
#[test]
fn ui_invariant_dark_tooltips_use_the_warm_inverse() {
    use ui::scheme::contrast_ratio;
    load_test_fonts();
    let lum = |c: iced::Color| 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
    for (name, seed, cove_flag) in [
        ("Cove", ui::scheme::COVE_SEED, true),
        ("System", Color::from_rgb8(0x00, 0x7a, 0xff), false),
        ("Custom", Color::from_rgb8(0x6b, 0x3f, 0xa0), false),
        ("Green", Color::from_rgb8(0x2e, 0x7d, 0x32), false),
    ] {
        for dark in [false, true] {
            let theme = ui::scheme::theme(name.into(), seed, dark, cove_flag);
            let scheme = ui::Scheme::of(&theme);
            let (fill, ink) = ui::style::tooltip_colors(&scheme);
            let style = ui::style::tooltip(&theme);
            assert_eq!(style.background, Some(iced::Background::Color(fill)));
            assert_eq!(style.text_color, Some(ink));
            assert_eq!(ink, scheme.on_surface, "{name} dark {dark}: title ink");
            assert!(
                contrast_ratio(fill, ink) >= 4.5,
                "{name} dark {dark}: title contrast"
            );
            let h = ui::reading::tip_hint(&theme);
            let hint = iced::Color {
                r: h.r * h.a + fill.r * (1. - h.a),
                g: h.g * h.a + fill.g * (1. - h.a),
                b: h.b * h.a + fill.b * (1. - h.a),
                a: 1.,
            };
            assert!(
                contrast_ratio(hint, fill) >= 4.5,
                "{name} dark {dark}: quieter hint contrast"
            );
            assert!(
                style.border.width >= 1. && style.shadow.blur_radius > 0.,
                "{name} dark {dark}: outlined with shadow"
            );
            if dark {
                assert_eq!(fill, scheme.menu, "{name}: dark menus' raised tone");
                assert!(
                    lum(fill) < 0.3 && lum(ink) > 0.7,
                    "{name} dark: dark card, light ink"
                );
            } else {
                assert_ne!(fill, scheme.inverse_surface, "{name}: not the slate");
                assert_eq!(
                    fill, scheme.surface_container_low,
                    "{name}: palest warm cream"
                );
                assert!(
                    lum(fill) > 0.9 && lum(ink) < 0.2,
                    "{name} light: light card, dark ink"
                );
            }
        }
    }
    let [r, g, b, _] = ui::style::tooltip_colors(&ui::Scheme::of(&cove(true)))
        .0
        .into_rgba8();
    assert!(r > b && r >= g, "Cove's dark card is warm: {r} {g} {b}");
}

/// D4: when Markdown contents' scroll bar widens, the selected row's tint ends
/// at least 4 points before the bar's left edge while its heading stays put.
#[test]
fn ui_invariant_markdown_contents_tint_clears_the_widened_bar() {
    ui::motion::set_reduced(true);
    load_test_fonts();
    let mut app = App::open_with(
        "Long contents.md",
        |path| {
            let text: String = (1..=80)
                .map(|n| format!("## Heading {n}\n\nA short paragraph.\n\n"))
                .collect();
            std::fs::write(path, text).unwrap()
        },
        held,
    );
    app.frame(TITLE_BAR, Size::new(1100., 700.), false);
    finish(&mut app);
    app.send_markdown(M::Outline);
    finish(&mut app);
    let edge = 222.;
    for dark in [false, true] {
        let theme = cove(dark);
        let tint = ui::Scheme::of(&theme).tool_sel.into_rgba8();
        let near = |a: [u8; 3], b: [u8; 4]| (0..3).all(|c| a[c].abs_diff(b[c]) <= 3);
        app.pointer = mouse::Cursor::Unavailable;
        let (w, h, rgba) = render_app_rgba(&mut app, theme.clone());
        let px = |buf: &[u8], x: u32, y: u32| {
            let i = ((y * w + x) * 4) as usize;
            [buf[i], buf[i + 1], buf[i + 2]]
        };
        let band: Vec<u32> = (108..h)
            .filter(|&y| near(px(&rgba, 200, y), tint))
            .collect();
        assert!(!band.is_empty(), "dark {dark}: a selected contents row");
        let y = (band[0] + *band.last().unwrap()) / 2;
        let row = laid_out_labels(&mut app)
            .into_iter()
            .find(|(t, b)| t.starts_with("Heading ") && (b.center_y() * 2. - y as f32).abs() < 20.)
            .expect("the selected heading's text");
        assert!(
            (row.1.x - 34.).abs() <= 0.5,
            "heading keeps its place: {row:?}"
        );

        app.pointer = mouse::Cursor::Available(iced::Point::new(edge - 20., y as f32 / 2. + 200.));
        let _ = render_app_rgba(&mut app, theme.clone());
        let (_, _, rgba) = render_app_rgba(&mut app, theme.clone());
        let tint_end = (0..(edge as u32 * 2))
            .rev()
            .find(|&x| near(px(&rgba, x, y), tint))
            .expect("selected row's tint") as f32
            / 2.
            + 0.5;
        let bar_left = edge - 4.5 - 7.;
        assert_ne!(
            px(&rgba, ((tint_end + 1.) * 2.) as u32, y),
            px(&rgba, (bar_left * 2.) as u32 + 2, y),
            "dark {dark}: bar is drawn widened"
        );
        assert!(
            bar_left - tint_end >= 4.,
            "dark {dark}: gap {}",
            bar_left - tint_end
        );
        let wide_thumb = rgba_rgb(&rgba, w, h, edge - 4.5 - 6., 90.);
        assert!(rgb_near(wide_thumb, scroll_rgb(dark).0, 3));
    }
}

/// D6: PDF Inspector opens below the 54pt bar without shrinking it, with 15pt
/// title, 24pt close button, middle-ellipsized folder path and full hover tip.
#[test]
fn ui_invariant_inspector_sits_under_the_reading_bar() {
    load_test_fonts();
    let mut app = fixture(1100.);
    let bar_hits = |a: &mut App| -> Vec<String> {
        (0..1100)
            .step_by(4)
            .flat_map(|x| fresh_click(a, x as f32, 27.))
            .map(|m| format!("{m:?}"))
            .collect()
    };
    let bar_before = bar_hits(&mut app);
    app.send_pdf(P::ToggleInspector);
    finish(&mut app);
    assert_eq!(
        bar_before,
        bar_hits(&mut app),
        "reading bar keeps its width and buttons"
    );

    let title = label_bounds(&mut app, "Inspector").expect("Inspector title");
    assert!(
        title.y >= 54. && (title.height - 15. * 1.3).abs() <= 1.,
        "{title:?}"
    );
    let (_, width, tall) = probe_button_box(
        &mut app,
        title.x as u32..1100,
        title.center_y(),
        54..200,
        |m| matches!(m, P::ToggleInspector),
    );
    assert!(
        (23..=25).contains(&width) && (23..=25).contains(&tall),
        "24pt close: {width}×{tall}"
    );

    let folder = app
        .pdf()
        .path()
        .parent()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let labels = laid_out_labels(&mut app);
    let (shown, bounds) = labels
        .iter()
        .find(|(text, b)| {
            b.x > title.x
                && text.contains('…')
                && (text.starts_with(&folder[..folder.find(std::path::MAIN_SEPARATOR).unwrap() + 1])
                    // The temporary folder is in the person's own.
                    || text.starts_with("~\\"))
        })
        .cloned()
        .unwrap_or_else(|| panic!("shortened folder path in {labels:?}"));
    assert_eq!(shown.matches('…').count(), 1, "{shown:?}");
    assert!(
        bounds.height <= 21.
            && shown.ends_with(folder.rsplit(std::path::MAIN_SEPARATOR).next().unwrap())
    );
    hover_until_tip(&mut app, bounds.center());
    assert!(
        label_bounds(
            &mut app,
            &prev_store::paths::abbreviate_home(std::path::Path::new(&folder)).to_string_lossy()
        )
        .is_some(),
        "whole path on hover"
    );

    // Assistant also sits below the 54pt bar without shrinking it and closes from its button.
    let mut aside = with_assistant(1100.);
    assert_eq!(bar_before, bar_hits(&mut aside));
    let atitle = label_bounds(&mut aside, "Assistant").expect("Assistant title");
    assert!(
        atitle.y >= 54.,
        "Assistant starts below the bar: {atitle:?}"
    );
    let (close_x, close_w, _) = probe_button_box(
        &mut aside,
        atitle.x as u32..1100,
        atitle.center_y(),
        54..200,
        |m| format!("{m:?}").starts_with("Side("),
    );
    let close = iced::Point::new(close_x as f32 + close_w as f32 / 2., atitle.center_y());
    assert!(close.x > 1100. - 60.);
    let doc = aside.doc();
    let sent = fresh_click(&mut aside, close.x, close.y);
    aside.deliver(sent.into_iter().map(|m| Message::Pdf(doc, m)).collect());
    aside.settle(vec![]);
    assert!(label_bounds(&mut aside, "Assistant").is_none());

    // PDF sidebar tabs (45pt equal width) and Assistant close use warm tooltips (never slate).
    ui::motion::set_reduced(true);
    for dark in [true, false] {
        let theme = cove(dark);
        let mut s = fixture(1100.);
        s.send_pdf(P::ShowSidebar(Some(pdf_window::Sidebar::Bookmarks)));
        finish(&mut s);
        let row = (54..140)
            .step_by(2)
            .find(|&y| {
                (0..400).step_by(8).any(|x| {
                    fresh_click(&mut s, x as f32, y as f32)
                        .iter()
                        .any(|m| matches!(m, P::ShowSidebar(Some(pdf_window::Sidebar::Contents))))
                })
            })
            .unwrap() as f32
            + 12.;
        let tabs: Vec<iced::Point> = [
            pdf_window::Sidebar::Thumbnails,
            pdf_window::Sidebar::Contents,
            pdf_window::Sidebar::Notes,
            pdf_window::Sidebar::Bookmarks,
        ]
        .into_iter()
        .map(|which| {
            let (first, w, _) = probe_button_box(
                &mut s,
                0..400,
                row,
                54..160,
                |m| matches!(m, P::ShowSidebar(Some(t)) if *t == which),
            );
            iced::Point::new(first as f32 + w as f32 / 2., row)
        })
        .collect();
        if dark {
            let gaps: Vec<f32> = tabs.windows(2).map(|w| w[1].x - w[0].x).collect();
            assert!(gaps.iter().all(|g| (g - gaps[0]).abs() <= 2.));
            let (_, _, tall) = probe_button_box(&mut s, 0..400, row, 54..160, |m| {
                matches!(m, P::ShowSidebar(Some(pdf_window::Sidebar::Contents)))
            });
            assert!((44..=46).contains(&tall));
        }
        for (at, name) in
            tabs.into_iter()
                .zip(["Pages", "Contents", "Highlights and Notes", "Bookmarks"])
        {
            s.pointer = mouse::Cursor::Unavailable;
            let _ = s.pass(&[Event::Mouse(mouse::Event::CursorLeft)]);
            hover_until_tip(&mut s, at);
            assert!(label_bounds(&mut s, name).is_some());
            let (warm, slate) = tooltip_pixels(
                &mut s,
                &theme,
                Rectangle::new(iced::Point::new(at.x - 120., at.y), Size::new(240., 70.)),
            );
            assert!(warm > 400 && slate < 40, "{name} dark={dark}");
        }
        let mut a = with_assistant(1100.);
        hover_until_tip(&mut a, close);
        assert!(label_bounds(&mut a, "Close").is_some());
        let (warm, slate) = tooltip_pixels(
            &mut a,
            &theme,
            Rectangle::new(
                iced::Point::new(close.x - 120., close.y),
                Size::new(240., 70.),
            ),
        );
        assert!(warm > 300 && slate < 40, "Close dark={dark}");
    }
}

/// D8: Photo's More menu shows the bars' Assistant symbol, not the robot icon.
/// So does Markdown's, where a narrow bar used to show a plain
/// speech bubble. Both are narrow here: on a wider bar the Assistant is a
/// button, not a row of the menu.
#[test]
fn ui_invariant_assistant_has_one_icon() {
    load_test_fonts();
    let mut photo = photo_app(NARROWEST);
    photo.send_image(I::ToggleOverflow);
    assistant_row_has_the_bars_symbol(photo, "photo");
    let mut markdown = markdown_app(600.);
    markdown.send_markdown(M::More(true));
    assistant_row_has_the_bars_symbol(markdown, "Markdown");
}

fn assistant_row_has_the_bars_symbol(mut photo: App, format: &str) {
    let theme = cove(false);
    let label = label_bounds(&mut photo, "Assistant")
        .unwrap_or_else(|| panic!("{format}: Assistant in More"));
    let (w, _, rgba) = render_app_rgba(&mut photo, theme.clone());
    let (x0, y0) = (label.x - 22., label.center_y() - 7.5);
    let rgba = &rgba;
    let menu = |dx: i32, dy: i32| -> Vec<bool> {
        (0..30)
            .flat_map(|y| {
                let gy = ((y0 * 2.) as i32 + y + dy) as u32;
                (0..30).map(move |x| {
                    let gx = ((x0 * 2.) as i32 + x + dx) as u32;
                    let i = ((gy * w + gx) * 4) as usize;
                    rgba[i].min(rgba[i + 1]).min(rgba[i + 2]) < 200
                })
            })
            .collect()
    };
    let alone = |icon: fn() -> Element<'static, ()>| -> Vec<bool> {
        let shot = hovered_element(
            || {
                iced::widget::container(icon())
                    .padding(iced::Padding::default().left(20).top(20))
                    .into()
            },
            Size::new(60., 60.),
            iced::Point::ORIGIN,
            &theme,
            false,
        );
        (40..70)
            .flat_map(|y| (40..70).map(move |x| (x, y)))
            .map(|(x, y)| {
                let p = shot.get_pixel(x, y).0;
                p[0].min(p[1]).min(p[2]) < 200
            })
            .collect()
    };
    let best = |reference: &[bool]| {
        (-2..=2)
            .flat_map(|dx| (-2..=2).map(move |dy| (dx, dy)))
            .map(|(dx, dy)| {
                let m = menu(dx, dy);
                let both = m.iter().zip(reference).filter(|(a, b)| **a && **b).count() as f32;
                let either = m.iter().zip(reference).filter(|(a, b)| **a || **b).count() as f32;
                both / either.max(1.)
            })
            .fold(0f32, f32::max)
    };
    let symbol = alone(|| {
        ui::reading::symbol(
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
    assert!(symbol.iter().any(|&on| on) && robot.iter().any(|&on| on));
    let (as_symbol, as_robot) = (best(&symbol), best(&robot));
    assert!(
        as_symbol >= 0.6 && as_symbol > as_robot + 0.2,
        "{format}: bars' Assistant symbol ({as_symbol:.2}), not robot ({as_robot:.2})"
    );
}

/// D9: while preparing photo markup, Pen stays inactive, "Preparing photo…"
/// appears after 150ms, and clears once ready.
#[test]
fn ui_invariant_photo_markup_says_it_is_preparing() {
    load_test_fonts();
    let mut photo = photo_app(1040.);
    let doc = photo.doc();
    photo.send_image(I::ToggleMarkup);
    let images = photo.prev.images_mut(doc).unwrap();
    assert!(
        images.markup_shown() && !images.markup_ready_shown() && !images.markup_preparing_shown()
    );
    assert!(label_bounds(&mut photo, "Preparing photo…").is_none());

    photo.send_image(I::MarkupSlow(0));
    let images = photo.prev.images_mut(doc).unwrap();
    assert!(images.markup_preparing_shown() && !images.markup_ready_shown());
    let notice = label_bounds(&mut photo, "Preparing photo…").expect("preparing notice");
    assert!(
        notice.y >= 54. && notice.y + notice.height <= 102.,
        "{notice:?}"
    );
    assert_eq!(prev::fl!("image-markup-preparing").matches('…').count(), 1);

    finish(&mut photo);
    let images = photo.prev.images_mut(doc).unwrap();
    assert!(images.markup_ready_shown() && !images.markup_preparing_shown());
    assert!(label_bounds(&mut photo, "Preparing photo…").is_none());
}

/// D10: Grid card caption sits ~6pt under a one-line name; selected List row
/// keeps its date alongside Enter at ≥4.5:1 contrast.
#[test]
fn ui_invariant_start_cards_keep_their_date_close_and_visible() {
    let mut start = start_app(960., false);
    let photo = start._dir.path().join("Bench.png");
    ImageFixture::rgba(&photo, 8, 8, [200, 120, 90, 255]);
    start.recent(&[photo]);
    start.send(Message::StartView(
        start.id,
        prev_store::settings::StartView::Grid,
    ));
    let texts = inspect_geometry(&mut start).texts;
    let name = texts
        .iter()
        .find(|(t, _)| t == "Bench.png")
        .expect("card name")
        .1;
    let caption = texts
        .iter()
        .filter(|(_, b)| b.y > name.y + 1. && b.y < name.y + 60. && b.x < name.x + 200.)
        .map(|(_, b)| *b)
        .min_by(|a, b| a.y.total_cmp(&b.y))
        .expect("date and folder line");
    let gap = caption.y - (name.y + name.height);
    assert!(
        (4.5..=7.5).contains(&gap),
        "caption 6pt below name: {gap:.1}"
    );

    start.send(Message::StartView(
        start.id,
        prev_store::settings::StartView::List,
    ));
    let row_y = inspect_geometry(&mut start)
        .texts
        .into_iter()
        .find(|(t, _)| t == "Bench.png")
        .expect("List row")
        .1
        .center_y()
        + 9.;
    let date = inspect_geometry(&mut start)
        .texts
        .into_iter()
        .filter(|(_, b)| (b.center_y() - row_y).abs() < 20.)
        .max_by(|a, b| a.1.x.total_cmp(&b.1.x))
        .expect("row date")
        .0;
    assert!(!date.is_empty() && date != "Bench.png");
    start.send(Message::StartMove(start.id, start::Move::Down));
    let texts = inspect_geometry(&mut start).texts;
    assert!(
        texts.iter().any(|(t, _)| *t == date),
        "selected row keeps date: {texts:?}"
    );
    assert!(
        texts.iter().any(|(t, _)| t == "Enter"),
        "no Enter badge beside it"
    );
    for dark in [false, true] {
        let theme = cove(dark);
        let ratio = ui::scheme::contrast_ratio(
            ui::reading::ink(&theme),
            ui::reading::tool_sel_fill(&theme),
        );
        assert!(ratio >= 4.5, "dark {dark}: date on selection {ratio:.2}:1");
    }
}
