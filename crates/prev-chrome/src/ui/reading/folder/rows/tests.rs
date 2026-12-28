//! A folder of 600 files, used through its sidebar as the reader uses it.
use super::super::Preferences;
use super::*;
use crate::ui::Outside;
use iced::advanced::renderer::Headless as _;
use iced::advanced::widget::operation::{self, Outcome, Scrollable};
use iced::keyboard::{self, key};
use iced_runtime::user_interface::{Cache, UserInterface};
use std::sync::Arc;

const COUNT: usize = 600;
const WINDOW: Size = Size::new(800., 700.);

struct App {
    folder: Folder,
    renderer: iced::Renderer,
    cache: Cache,
    pointer: Cursor,
}

/// What the window says of the list: its view, how far down that is, the
/// height of everything in it, the names built, and the focused checkmarks.
#[derive(Default)]
struct Found {
    view: Rectangle,
    offset: f32,
    height: f32,
    names: Vec<String>,
    focused: Vec<Rectangle>,
}

impl Operation for Found {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }
    fn scrollable(
        &mut self,
        _: Option<&iced::widget::Id>,
        view: Rectangle,
        content: Rectangle,
        offset: Vector,
        _: &mut dyn Scrollable,
    ) {
        (self.view, self.offset, self.height) = (view, offset.y, content.height);
    }
    fn text(&mut self, _: Option<&iced::widget::Id>, _: Rectangle, text: &str) {
        if text.starts_with("File ") {
            self.names.push(text.to_owned());
        }
    }
    fn focusable(
        &mut self,
        _: Option<&iced::widget::Id>,
        bounds: Rectangle,
        state: &mut dyn Focusable,
    ) {
        if state.is_focused() {
            self.focused.push(bounds);
        }
    }
}

impl App {
    fn new(current: usize) -> Self {
        let files = (1..=COUNT).map(|i| format!("/Class/File {i}.pdf").into());
        Self {
            folder: Folder {
                files: files.collect(),
                current,
                prefs: Arc::new(Preferences {
                    sidebar: true,
                    checkmarks: true,
                    ..Preferences::default()
                }),
                ..Folder::default()
            },
            renderer: iced::futures::executor::block_on(iced::Renderer::new(
                crate::ui::font::TEXT,
                iced::Pixels(16.),
                Some("tiny-skia"),
            ))
            .unwrap(),
            cache: Cache::default(),
            pointer: Cursor::Unavailable,
        }
    }

    fn with<R>(
        &mut self,
        act: impl FnOnce(
            &mut UserInterface<'_, Outside, Theme, iced::Renderer>,
            &mut iced::Renderer,
        ) -> R,
    ) -> R {
        let page = iced::widget::space().into();
        let mut ui = UserInterface::build(
            self.folder.frame(page, 0, |action| action),
            WINDOW,
            std::mem::take(&mut self.cache),
            &mut self.renderer,
        );
        let result = act(&mut ui, &mut self.renderer);
        self.cache = ui.into_cache();
        result
    }

    /// Sends `event` and shows the frame after it, as the window does.
    fn send(&mut self, event: Event) -> Vec<Action> {
        let now = iced::time::Instant::now();
        let redraw = Event::Window(iced::window::Event::RedrawRequested(now));
        let (mut messages, pointer) = (Vec::new(), self.pointer);
        self.with(|ui, renderer| {
            for event in [event, redraw] {
                let clipboard = &mut iced::advanced::clipboard::Null;
                let _ = ui.update(&[event], pointer, renderer, clipboard, &mut messages);
            }
        });
        messages.iter().filter_map(Outside::take).collect()
    }

    fn run(&mut self, operation: impl Operation + 'static) {
        self.with(|ui, renderer| {
            let mut operation: Box<dyn Operation> = Box::new(operation);
            loop {
                ui.operate(renderer, operation.as_mut());
                match operation.finish() {
                    Outcome::Chain(next) => operation = next,
                    _ => break,
                }
            }
        });
    }

    fn look(&mut self) -> Found {
        let mut found = Found::default();
        self.with(|ui, renderer| ui.operate(renderer, &mut found));
        found
    }

    fn point(&mut self, at: Point) -> Vec<Action> {
        self.pointer = Cursor::Available(at);
        self.send(Event::Mouse(mouse::Event::CursorMoved { position: at }))
    }

    fn press(&mut self) -> Vec<Action> {
        self.send(Event::Mouse(mouse::Event::ButtonPressed(
            mouse::Button::Left,
        )))
    }

    fn release(&mut self) -> Vec<Action> {
        self.send(Event::Mouse(mouse::Event::ButtonReleased(
            mouse::Button::Left,
        )))
    }

    fn scroll(&mut self, down: f32) {
        self.send(Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0., y: -down },
        }));
        // The next press belongs to the row, not to the scroll before it.
        self.send(Event::Mouse(mouse::Event::CursorLeft));
    }

    fn space(&mut self) -> Vec<Action> {
        self.send(Event::Keyboard(keyboard::Event::KeyPressed {
            key: keyboard::Key::Named(key::Named::Space),
            modified_key: keyboard::Key::Named(key::Named::Space),
            physical_key: key::Physical::Code(key::Code::Space),
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::empty(),
            text: None,
            repeat: false,
        }))
    }
}

fn file(n: usize) -> PathBuf {
    format!("/Class/File {n}.pdf").into()
}

#[test]
fn every_row_opens_checks_and_drags_its_own_file_wherever_the_list_is() {
    let mut app = App::new(0);
    let start = app.look();
    assert_eq!(start.height, COUNT as f32 * 26., "room for every file");
    let middle = Point::new(start.view.x + 60., start.view.center_y());
    app.point(middle);
    for down in [0., 40., 7777., 20., -31., 1e6, -300., -1e6] {
        app.scroll(down);
        let now = app.look();
        let (first, last) = (now.offset, now.offset + now.view.height);
        // The first and last whole rows in view, and the one in the middle.
        for from_top in [
            (first / 26.).ceil() * 26. - first,
            (last / 26.).floor() * 26. - first - 26.,
            now.view.height / 2.,
        ] {
            let y = now.view.y + from_top + 13.;
            let n = ((from_top + 13. + now.offset) / 26.) as usize + 1;
            let name = Point::new(now.view.x + 60., y);
            app.point(name);
            app.press();
            assert!(
                matches!(&app.release()[..], [Action::Go(path)] if *path == file(n)),
                "row {n} opens"
            );
            app.press();
            let dragged = app.point(name + Vector::new(0., 9.));
            assert!(
                matches!(&dragged[..], [Action::Drag(path)] if *path == file(n)),
                "row {n} drags: {dragged:?}"
            );
            app.release();
            app.point(Point::new(now.view.x + now.view.width - 11. - 13., y));
            app.press();
            assert!(
                matches!(&app.release()[..], [Action::Tick(path)] if *path == file(n)),
                "row {n} checks"
            );
        }
        // Six hundred rows would take a third of a frame; those in view, none.
        assert!(now.names.len() < 40, "{} rows built", now.names.len());
    }
}

#[test]
fn the_list_opens_near_the_current_file() {
    for (current, shown) in [(0, 0.), (300, 298. * 26.), (599, f32::MAX)] {
        let found = App::new(current).look();
        let end = found.height - found.view.height;
        let off = found.offset - shown.min(end);
        assert!(off.abs() < 1., "opening on file {current}: {off} out");
        let name = format!("File {}.pdf", current + 1);
        assert!(found.names.contains(&name), "{name} in {:?}", found.names);
    }
}

#[test]
fn a_press_survives_a_scroll_that_leaves_its_row_in_view() {
    let mut app = App::new(0);
    let view = app.look().view;
    app.point(Point::new(view.x + 60., view.y + 26. * 20. + 13.));
    app.press();
    // Five rows on, the pointer is over file 26, so letting go opens nothing.
    app.scroll(130.);
    assert!(
        app.release().is_empty(),
        "a file under a scrolled press opened"
    );
    // Pressed again and scrolled there and back, it is the same row's press.
    app.press();
    app.scroll(130.);
    app.scroll(-130.);
    assert!(matches!(&app.release()[..], [Action::Go(path)] if *path == file(26)));
}

#[test]
fn tab_reaches_every_checkmark_in_turn_and_shows_it() {
    let mut app = App::new(30);
    let view = app.look().view;
    let shows = |app: &mut App, n: usize| {
        let now = app.look();
        assert_eq!(now.focused.len(), 1);
        let top = (n - 1) as f32 * 26.;
        assert_eq!(now.focused[0].y, view.y + top, "file {n}");
        // The scroller stops at whole points.
        assert!(
            now.offset < top + 0.5 && top + 26. < now.offset + view.height + 0.5,
            "file {n} is out of sight at {}",
            now.offset
        );
    };
    for n in 1..=COUNT {
        app.run(operation::focusable::focus_next::<()>());
        app.run(show_focused::<()>());
        shows(&mut app, n);
        if [1, 2, 45, 300, COUNT].contains(&n) {
            assert!(
                matches!(&app.space()[..], [Action::Tick(path)] if *path == file(n)),
                "Space checks file {n}"
            );
        }
    }
    app.run(operation::focusable::focus_previous::<()>());
    app.run(show_focused::<()>());
    shows(&mut app, COUNT - 1);
    // It keeps the keyboard while its row scrolls within the view.
    app.point(view.center());
    app.scroll(-40.);
    assert!(matches!(&app.space()[..], [Action::Tick(path)] if *path == file(COUNT - 1)));
    // Out of sight, Space checks nothing and lets go of it.
    app.scroll(-1e6);
    assert!(app.space().is_empty() && app.look().focused.is_empty());
    app.scroll(1e6);
    assert!(app.space().is_empty());
    // A click anywhere takes it away, as does a file leaving the folder.
    app.run(operation::focusable::focus_next::<()>());
    app.press();
    assert!(app.release().iter().all(|a| !matches!(a, Action::Tick(_))));
    assert!(app.look().focused.is_empty() && app.space().is_empty());
    app.run(operation::focusable::focus_next::<()>());
    app.folder.files = app.folder.files[1..].into();
    assert!(app.look().focused.is_empty() && app.space().is_empty());
}

#[test]
fn the_tally_follows_each_checkmark_and_the_files() {
    let mut app = App::new(0);
    let said = |app: &App| app.folder.checked();
    assert_eq!(said(&app), 0);
    for n in [3, 5] {
        let mut prefs = (*app.folder.prefs).clone();
        prefs
            .checked
            .extend([file(n), "/Elsewhere/File 9.pdf".into()]);
        app.folder.prefs = Arc::new(prefs);
    }
    assert_eq!(said(&app), 2);
    // Changed in place, as the app does with a list no one else holds.
    Arc::make_mut(&mut app.folder.prefs)
        .checked
        .remove(&file(3));
    assert_eq!(said(&app), 1);
    app.folder.files = app.folder.files[5..].into();
    assert_eq!(said(&app), 0);
}
