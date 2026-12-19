//! A selection circle on each recent file for picking several
//! with plain clicks. It shows on the card under the pointer, and on every
//! card once one is picked, when a plain click picks instead of opening.
//! Escape or a click on empty space lets go. Real clicks through the view.

use super::*;
use prev_store::settings::StartView;

const NAMES: [&str; 3] = [
    "Week 5 Responses.md",
    "Lab Report Rubric.md",
    "Field Survey Notes.md",
];

/// The selection circles drawn now: the square containers of their size.
struct Circles {
    size: f32,
    found: Vec<Rectangle>,
}

impl Operation for Circles {
    fn container(&mut self, _id: Option<&iced::widget::Id>, bounds: Rectangle) {
        if (bounds.width - self.size).abs() < 0.5 && (bounds.height - self.size).abs() < 0.5 {
            self.found.push(bounds);
        }
    }

    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }
}

fn circles(app: &mut App, view: StartView) -> Vec<Rectangle> {
    let size = if view == StartView::Grid { 22.0 } else { 18.0 };
    let mut circles = Circles {
        size,
        found: Vec::new(),
    };
    app.operate(&mut circles);
    circles.found.dedup();
    circles.found
}

fn start_in(view: StartView) -> App {
    let mut app = start_listing(&NAMES);
    app.send(Message::StartView(app.id, view));
    app.pointer = mouse::Cursor::Unavailable;
    app.settle(vec![]);
    app
}

/// Where the name of the recent file starting with `prefix` is drawn.
fn card(app: &mut App, prefix: &str) -> Rectangle {
    laid_out_labels(app)
        .into_iter()
        .find(|(text, _)| text.starts_with(prefix))
        .unwrap_or_else(|| panic!("no card {prefix}"))
        .1
}

fn picked(app: &App) -> Vec<String> {
    let Content::Start(start) = &app.window().active_tab().content else {
        panic!("Start is shown");
    };
    start
        .picked
        .iter()
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

fn hold(app: &mut App, modifiers: Modifiers) {
    app.settle(vec![Event::Keyboard(keyboard::Event::ModifiersChanged(
        modifiers,
    ))]);
}

/// A click at `at` with `modifiers` held: the messages it sent.
fn click(app: &mut App, at: iced::Point, modifiers: Modifiers) -> Vec<Message> {
    hold(app, modifiers);
    app.pointer = mouse::Cursor::Available(at);
    let mut sent = app.mouse(mouse::Event::CursorMoved { position: at });
    sent.extend(app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left)));
    sent.extend(app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left)));
    hold(app, Modifiers::empty());
    sent
}

fn opened(sent: &[Message]) -> bool {
    sent.iter().any(|m| matches!(m, Message::StartOpen(..)))
}

fn hover(app: &mut App, at: iced::Point) {
    app.pointer = mouse::Cursor::Available(at);
    app.mouse(mouse::Event::CursorMoved { position: at });
}

/// Moves the pointer off the files, onto the heading's empty middle.
fn away(app: &mut App) {
    let heading = card(app, "Recents");
    hover(app, iced::Point::new(heading.x + 200., heading.center_y()));
}

fn escape(app: &mut App) {
    app.deliver(vec![Message::Key(
        app.id,
        Key::Named(keyboard::key::Named::Escape),
        Modifiers::empty(),
    )]);
    app.settle(vec![]);
}

#[test]
fn ui_invariant_316_the_circle_picks_without_opening_and_then_plain_clicks_pick() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    for view in [StartView::Grid, StartView::List] {
        let mut app = start_in(view);
        // Nobody is picking: no circles, and a plain click opens.
        assert!(circles(&mut app, view).is_empty(), "{view:?}: none at rest");
        let week = card(&mut app, "Week 5");
        let sent = click(&mut app, week.center(), Modifiers::empty());
        assert!(opened(&sent), "{view:?}: a plain click opens");

        let mut app = start_in(view);
        let week = card(&mut app, "Week 5");
        hover(&mut app, week.center());
        let shown = circles(&mut app, view);
        assert_eq!(shown.len(), 1, "{view:?}: one circle on hover: {shown:?}");
        let circle = shown[0];
        // Beside the picture, never over the name.
        let clear = match view {
            StartView::Grid => circle.y + circle.height <= week.y,
            StartView::List => circle.x + circle.width < week.x,
        };
        assert!(
            clear && !circle.intersects(&week),
            "{view:?}: {circle:?} clear of the name {week:?}"
        );

        let sent = click(&mut app, circle.center(), Modifiers::empty());
        assert!(!opened(&sent), "{view:?}: the circle opens nothing");
        assert_eq!(picked(&app), ["Week 5 Responses.md"], "{view:?}");
        away(&mut app);
        assert_eq!(
            circles(&mut app, view).len(),
            3,
            "{view:?}: every card shows one"
        );
        let marks = inspect_geometry(&mut app)
            .texts
            .into_iter()
            .filter(|(text, _)| text == "\u{e668}")
            .count();
        assert_eq!(marks, 1, "{view:?}: only the picked circle is checked");

        for name in ["Lab Report", "Field Survey"] {
            let at = card(&mut app, name).center();
            let sent = click(&mut app, at, Modifiers::empty());
            assert!(!opened(&sent), "{view:?}: {name} is picked, not opened");
        }
        assert_eq!(picked(&app).len(), 3, "{view:?}");
        assert!(label_bounds(&mut app, "Open 3").is_some(), "{view:?}");
        // A second plain click lets one go.
        let lab = card(&mut app, "Lab Report").center();
        click(&mut app, lab, Modifiers::empty());
        assert_eq!(
            picked(&app),
            ["Week 5 Responses.md", "Field Survey Notes.md"],
            "{view:?}"
        );
        click(&mut app, lab, Modifiers::empty());
        let open = label_bounds(&mut app, "Open 3").expect("Open 3");
        let sent = click(&mut app, open.center(), Modifiers::empty());
        assert!(
            sent.iter()
                .any(|m| matches!(m, Message::StartOpenSeveral(_, None))),
            "{view:?}: Open 3 opens the three: {sent:?}"
        );
    }
}

#[test]
fn ui_invariant_316_escape_and_empty_space_let_go_of_the_picks() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    for view in [StartView::Grid, StartView::List] {
        let mut app = start_in(view);
        let week = card(&mut app, "Week 5");
        hover(&mut app, week.center());
        let circle = circles(&mut app, view)[0];
        click(&mut app, circle.center(), Modifiers::empty());
        let lab = card(&mut app, "Lab Report").center();
        click(&mut app, lab, Modifiers::empty());
        assert_eq!(picked(&app).len(), 2, "{view:?}");
        escape(&mut app);
        assert!(picked(&app).is_empty(), "{view:?}: Escape lets go");
        away(&mut app);
        assert!(circles(&mut app, view).is_empty(), "{view:?}: back to rest");
        let sent = click(&mut app, lab, Modifiers::empty());
        assert!(opened(&sent), "{view:?}: a plain click opens again");

        // One picked is enough for Escape too.
        let mut app = start_in(view);
        let week = card(&mut app, "Week 5");
        hover(&mut app, week.center());
        let circle = circles(&mut app, view)[0];
        click(&mut app, circle.center(), Modifiers::empty());
        escape(&mut app);
        assert!(picked(&app).is_empty(), "{view:?}: Escape lets go of one");

        // A click on empty space, below the files, lets go.
        hover(&mut app, week.center());
        let circle = circles(&mut app, view)[0];
        click(&mut app, circle.center(), Modifiers::empty());
        let field = card(&mut app, "Field Survey");
        let empty = iced::Point::new(field.center_x(), field.y + field.height + 90.);
        assert!(
            empty.y < app.window().size.height - 120.,
            "{empty:?} above the Open bar"
        );
        let sent = click(&mut app, empty, Modifiers::empty());
        assert!(!opened(&sent), "{view:?}");
        assert!(picked(&app).is_empty(), "{view:?}: empty space lets go");
    }
}

#[test]
fn ui_invariant_316_command_and_shift_clicks_pick_as_before() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    for view in [StartView::Grid, StartView::List] {
        let mut app = start_in(view);
        let [week, lab, field] = NAMES.map(|name| card(&mut app, &name[..6]).center());
        let sent = click(&mut app, week, Modifiers::LOGO);
        assert!(!opened(&sent), "{view:?}: ⌘-click picks");
        assert!(
            sent.iter()
                .any(|m| matches!(m, Message::StartPick(_, _, start::Pick::Toggle))),
            "{view:?}: {sent:?}"
        );
        assert_eq!(picked(&app), ["Week 5 Responses.md"], "{view:?}");
        click(&mut app, field, Modifiers::SHIFT);
        assert_eq!(picked(&app).len(), 3, "{view:?}: ⇧-click picks the run");
        click(&mut app, lab, Modifiers::LOGO);
        assert_eq!(
            picked(&app),
            ["Week 5 Responses.md", "Field Survey Notes.md"],
            "{view:?}: ⌘-click lets one go"
        );
        click(&mut app, lab, Modifiers::LOGO);
        assert_eq!(picked(&app).len(), 3, "{view:?}");

        // The arrow keys pick one file without the circles; its own circle
        // then picks it rather than letting it go.
        let mut app = start_in(view);
        app.send(Message::StartMove(app.id, start::Move::Down));
        assert_eq!(picked(&app).len(), 1, "{view:?}");
        let chosen = picked(&app)[0].clone();
        away(&mut app);
        assert!(
            circles(&mut app, view).is_empty(),
            "{view:?}: arrows show none"
        );
        let at = card(&mut app, &chosen[..6]);
        hover(&mut app, at.center());
        let circle = circles(&mut app, view)[0];
        click(&mut app, circle.center(), Modifiers::empty());
        assert_eq!(picked(&app), [chosen], "{view:?}: its circle picks it");
        away(&mut app);
        assert_eq!(circles(&mut app, view).len(), 3, "{view:?}");
    }
}

/// Pictures: a hovered card with its one circle, and two picked
/// with every circle showing, in Grid and List, light and dark. Run by hand
/// with `PREV_WISH_SHOTS_OUT` set.
#[test]
#[ignore = "writes circle pictures when PREV_WISH_SHOTS_OUT is set"]
fn selection_circle_pictures() {
    let out = PathBuf::from(std::env::var_os("PREV_WISH_SHOTS_OUT").expect("PREV_WISH_SHOTS_OUT"));
    std::fs::create_dir_all(&out).unwrap();
    ui::motion::set_reduced(true);
    load_ui_fonts();
    for dark in [false, true] {
        let shade = if dark { "dark" } else { "light" };
        let theme = cove_theme(dark);
        for view in [StartView::Grid, StartView::List] {
            let name = if view == StartView::Grid {
                "grid"
            } else {
                "list"
            };
            let mut app = start_in(view);
            app.frame(TITLE_BAR, Size::new(1100., 760.), false);
            let week = card(&mut app, "Week 5");
            hover(&mut app, week.center());
            let circle = circles(&mut app, view)[0];
            if view == StartView::Grid {
                render_with_theme(
                    &mut app,
                    theme.clone(),
                    &out,
                    &format!("316-circles-hover-{shade}.png"),
                );
            }
            click(&mut app, circle.center(), Modifiers::empty());
            let lab = card(&mut app, "Lab Report").center();
            click(&mut app, lab, Modifiers::empty());
            away(&mut app);
            let file = if view == StartView::Grid {
                format!("316-circles-two-picked-{shade}.png")
            } else {
                format!("316-circles-two-picked-{name}-{shade}.png")
            };
            render_with_theme(&mut app, theme.clone(), &out, &file);
        }
    }
}
