//! With two or more recent files picked on Start, Open… becomes
//! Open Both (Open 3, …), whose ▾ and the picked cards' right-click menu
//! offer In Tabs, In Split View and In Separate Windows.

use super::context_menus::right_click;
use super::*;
use prev_store::settings::OpenSeveral;

const NAMES: [&str; 3] = [
    "Week 5 Responses.md",
    "Lab Report Rubric.md",
    "Field Survey Notes.md",
];
const WAYS: [&str; 3] = ["In Tabs", "In Split View", "In Separate Windows"];

fn pick(app: &mut App, count: usize) {
    let paths: Vec<_> = app
        .prev
        .recent_files
        .iter()
        .map(|f| f.path.clone())
        .collect();
    for path in &paths[..count] {
        app.send(Message::StartPick(
            app.id,
            path.clone(),
            start::Pick::Toggle,
        ));
    }
    app.pointer = mouse::Cursor::Unavailable;
    app.settle(vec![]);
}

fn texts(app: &mut App) -> Vec<String> {
    laid_out_labels(app)
        .into_iter()
        .map(|(text, _)| text)
        .collect()
}

/// The ▾ at the right end of the Open Both button.
fn choices_point(app: &mut App, name: &str) -> iced::Point {
    let label = label_bounds(app, name).unwrap_or_else(|| panic!("no {name}"));
    let width = app.window().size.width;
    iced::Point::new(width / 2.0 + 98.0 - 19.0, label.center_y())
}

fn open_choices(app: &mut App) {
    let at = choices_point(app, "Open Both");
    click_mouse(app, at);
    app.pointer = mouse::Cursor::Unavailable;
    app.settle(vec![]);
}

#[test]
fn ui_invariant_open_both_names_the_count_and_its_menus_offer_three_ways() {
    let mut app = start_listing(&NAMES);
    assert!(texts(&mut app).iter().any(|t| t == "Open…"));
    pick(&mut app, 1);
    assert!(
        texts(&mut app).iter().any(|t| t == "Open…"),
        "one file keeps Open…"
    );
    let mut app = start_listing(&NAMES);
    pick(&mut app, 3);
    let shown = texts(&mut app);
    assert!(shown.iter().any(|t| t == "Open 3") && !shown.iter().any(|t| t == "Open…"));

    let mut app = start_listing(&NAMES);
    pick(&mut app, 2);
    assert!(texts(&mut app).iter().any(|t| t == "Open Both"));
    open_choices(&mut app);
    assert!(app.window().menu.is_some());
    let shown = texts(&mut app);
    for way in WAYS {
        assert!(shown.iter().any(|t| t == way), "{way}: {shown:?}");
    }
    // The menu opens above the button, inside the window.
    let button = label_bounds(&mut app, "Open Both").unwrap();
    let tabs = label_bounds(&mut app, "In Tabs").unwrap();
    assert!(tabs.y + tabs.height < button.y, "{tabs:?} above {button:?}");
    let lowest = WAYS
        .iter()
        .filter_map(|way| label_bounds(&mut app, way))
        .map(|row| row.y + row.height)
        .fold(0.0, f32::max);
    // The button's 40 pt capsule is centred on its label; the menu clears it.
    assert!(
        lowest + 6.0 <= button.center_y() - 20.0,
        "{lowest} clears the button"
    );
    app.send(Message::WindowMenu(app.id, None));
    app.settle(vec![]);

    // A picked card's right-click offers the same three; an unpicked one
    // keeps plain Open.
    let card = laid_out_labels(&mut app)
        .into_iter()
        .find(|(t, _)| t.starts_with("Lab Report"))
        .unwrap()
        .1;
    right_click(&mut app, card.center());
    app.settle(vec![]);
    let shown = texts(&mut app);
    for way in [
        "Open in Tabs",
        "Open in Split View",
        "Open in Separate Windows",
    ] {
        assert!(shown.iter().any(|t| t == way), "{way}: {shown:?}");
    }
    assert!(shown.iter().any(|t| t == "Show in Finder"));
    app.send(Message::WindowMenu(app.id, None));
    app.settle(vec![]);
    let other = laid_out_labels(&mut app)
        .into_iter()
        .find(|(t, _)| t.starts_with("Field Survey"))
        .unwrap()
        .1;
    right_click(&mut app, other.center());
    app.settle(vec![]);
    let shown = texts(&mut app);
    assert!(shown.iter().any(|t| t == "Open") && !shown.iter().any(|t| t == "Open in Tabs"));
}

#[test]
fn ui_invariant_316_escape_closes_a_menu_and_keeps_the_picks() {
    let picked = |app: &App| match &app.window().active_tab().content {
        Content::Start(start) => start.picked.len(),
        _ => panic!("Start is shown"),
    };
    for by_card in [false, true] {
        let mut app = start_listing(&NAMES);
        pick(&mut app, 2);
        if by_card {
            let card = label_bounds(&mut app, "Lab Report Rubric.md").unwrap();
            right_click(&mut app, card.center());
            app.settle(vec![]);
        } else {
            open_choices(&mut app);
        }
        assert!(app.window().menu.is_some(), "by card {by_card}: menu open");
        dispatch_real_escape(&mut app);
        assert!(
            app.window().menu.is_none(),
            "by card {by_card}: Escape closes it"
        );
        assert_eq!(picked(&app), 2, "by card {by_card}: the picks stay");
        dispatch_real_escape(&mut app);
        assert_eq!(
            picked(&app),
            0,
            "by card {by_card}: a second Escape lets go"
        );
    }
}

/// Pictures: Start with two and three files picked, Open Both's ▾
/// menu, a picked card's right-click menu and the new Settings → General
/// row, light and dark. Run by hand with `PREV_WISH_SHOTS_OUT` set.
#[test]
#[ignore = "writes pictures when PREV_WISH_SHOTS_OUT is set"]
fn open_several_pictures() {
    let out = PathBuf::from(std::env::var_os("PREV_WISH_SHOTS_OUT").expect("PREV_WISH_SHOTS_OUT"));
    std::fs::create_dir_all(&out).unwrap();
    ui::motion::set_reduced(true);
    load_ui_fonts();
    for dark in [false, true] {
        let shade = if dark { "dark" } else { "light" };
        let theme = cove_theme(dark);
        let mut app = start_listing(&NAMES);
        app.frame(TITLE_BAR, Size::new(1100., 760.), false);
        pick(&mut app, 2);
        render_with_theme(
            &mut app,
            theme.clone(),
            &out,
            &format!("316-start-two-picked-{shade}.png"),
        );
        open_choices(&mut app);
        render_with_theme(
            &mut app,
            theme.clone(),
            &out,
            &format!("316-open-both-menu-{shade}.png"),
        );
        app.send(Message::WindowMenu(app.id, None));
        app.settle(vec![]);
        let card = laid_out_labels(&mut app)
            .into_iter()
            .find(|(t, _)| t.starts_with("Lab Report"))
            .unwrap()
            .1;
        right_click(&mut app, card.center());
        app.settle(vec![]);
        render_with_theme(
            &mut app,
            theme.clone(),
            &out,
            &format!("316-right-click-{shade}.png"),
        );
        app.send(Message::WindowMenu(app.id, None));

        let mut three = start_listing(&NAMES);
        three.frame(TITLE_BAR, Size::new(1100., 760.), false);
        pick(&mut three, 3);
        render_with_theme(
            &mut three,
            theme.clone(),
            &out,
            &format!("316-start-three-picked-{shade}.png"),
        );

        let mut settings =
            open_settings_tab(start_app(960., false), settings_view::SettingsTab::General);
        settings.prev.settings.open_several = OpenSeveral::Tabs;
        settings.prev.theme = theme.clone();
        settings.settle(vec![]);
        render_with_theme(
            &mut settings,
            theme,
            &out,
            &format!("316-settings-general-{shade}.png"),
        );
    }
}
