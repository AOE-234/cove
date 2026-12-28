use super::*;
use iced::advanced::widget::operation::{Focusable, Operation};
use iced::{Rectangle, Vector};

#[derive(Default)]
struct Checkmark(Option<Rectangle>);

impl Operation for Checkmark {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }
    fn focusable(
        &mut self,
        _: Option<&iced::widget::Id>,
        bounds: Rectangle,
        state: &mut dyn Focusable,
    ) {
        if state.is_focused() && bounds.width == 26. && bounds.height == 26. {
            self.0 = Some(bounds);
        }
    }
}

fn focused(app: &mut App) -> Option<Rectangle> {
    let mut found = Checkmark::default();
    app.operate(&mut found);
    found.0
}

/// The list's view and how far down it is.
fn list(app: &mut App) -> (Rectangle, Vector) {
    let long = |all: &Rectangle| all.height == 60. * 26.;
    let mut scrollers = app.scrollers().into_iter();
    let (view, _, offset) = scrollers.find(|(_, all, _)| long(all)).expect("the list");
    (view, offset)
}

fn tab(app: &mut App) {
    app.send(Message::Key(
        app.id,
        Key::Named(Named::Tab),
        Modifiers::empty(),
    ));
    reading::finish(app);
}

#[test]
fn space_checks_only_a_file_in_sight() {
    let _guard = options();
    let names: Vec<String> = (1..=60).map(|n| format!("Paper {n:02}.md")).collect();
    let long = b"A line of the essay.\n\n".repeat(200);
    let mut files: Vec<_> = names
        .iter()
        .map(|name| (name.as_str(), long.clone()))
        .collect();
    files.swap(0, 29);
    let mut app = class(&files, &[]);
    side(&mut app, Action::Sidebar);
    side(&mut app, Action::Checkmarks);
    reading::finish(&mut app);
    assert!(list(&mut app).1.y > 0., "the first file is out of sight");
    for _ in 0..40 {
        tab(&mut app);
        if focused(&mut app).is_some() {
            break;
        }
    }
    let row = focused(&mut app).expect("Tab reaches the checkmarks");
    let (view, offset) = list(&mut app);
    let shown = row.y - offset.y;
    press(&mut app, Named::Space, Modifiers::empty());
    let checked = app_folder(&app).prefs.checked.len();
    assert!(
        checked == 1 && view.y <= shown && shown + 26. <= view.y + view.height + 0.1,
        "{checked} checked, its row at {shown} of {view:?}"
    );

    let page = app.offset().y;
    app.pointer = mouse::Cursor::Available(view.center());
    app.mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x: 0., y: -900. },
    });
    app.pointer = mouse::Cursor::Unavailable;
    assert!(list(&mut app).1.y > offset.y + 100.);
    press(&mut app, Named::Space, Modifiers::empty());
    reading::finish(&mut app);
    assert_eq!(app_folder(&app).prefs.checked.len(), checked);
    assert!(app.offset().y > page + 100., "Space turns the page");
}
