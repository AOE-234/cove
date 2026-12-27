//! Where a menu opens in a window with little room, and what it does with
//! the keys pressed meanwhile.
use std::cell::Cell;
use std::rc::Rc;

use iced::advanced::widget::{Operation, Tree, Widget};
use iced::advanced::{Clipboard, Layout, Shell, clipboard, layout, renderer, renderer::Headless};
use iced::keyboard::{self, Key, key::Named};
use iced::mouse::{self, Cursor};
use iced::widget::{Space, column, row};
use iced::{Element, Event, Font, Length, Pixels, Point, Rectangle, Renderer, Size, Theme, window};
use iced_runtime::user_interface::{Cache, UserInterface};
use scramble_ui::component::scroll;
use scramble_ui::dropdown::{Entry, menu};
use scramble_ui::popover::popover;

const BAR: f32 = 54.0;

fn renderer() -> Renderer {
    iced::futures::executor::block_on(Renderer::new(Font::DEFAULT, Pixels(16.), Some("tiny-skia")))
        .unwrap()
}

/// Every box a scrolled menu holds, and how much it shows of how much.
#[derive(Default)]
struct Scrolled(Option<(Rectangle, Rectangle)>);

impl Operation for Scrolled {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        _id: Option<&iced::widget::Id>,
        bounds: Rectangle,
        content: Rectangle,
        _translation: iced::Vector,
        _state: &mut dyn iced::advanced::widget::operation::Scrollable,
    ) {
        self.0 = Some((bounds, content));
    }
}

/// The part in view and the whole of what the open menu scrolls.
fn scrolled<'a>(view: impl Into<Element<'a, bool>>, window: Size) -> (Rectangle, Rectangle) {
    let mut renderer = renderer();
    let mut ui = UserInterface::build(view, window, Cache::default(), &mut renderer);
    let _ = ui.update(
        &[],
        Cursor::Unavailable,
        &mut renderer,
        &mut clipboard::Null,
        &mut vec![],
    );
    let mut found = Scrolled::default();
    ui.operate(&renderer, &mut found);
    found.0.expect("the open menu")
}

/// An open menu of `rows`, its button `top` from the top of the window.
fn listed(rows: usize, top: f32, room: f32) -> (Rectangle, Rectangle) {
    let entries = (0..rows).map(|row| Entry::item(format!("Row {row}"), false));
    let menu = menu("Language", entries.collect())
        .open(true, |open| open)
        .top_room(room);
    scrolled(
        column![Space::new().height(top), menu],
        Size::new(540., 720.),
    )
}

#[test]
fn a_menu_opening_upward_leaves_the_title_bar_free() {
    let (tall, whole) = listed(30, 640., BAR);
    assert!(tall.y >= BAR, "starts at {}", tall.y);
    assert!(tall.y + tall.height <= 640., "over its button: {tall:?}");
    // All of it is reached by scrolling.
    assert!(whole.height > tall.height);
    // Without the room it goes up to the top, as before.
    let (tall, _) = listed(30, 640., 0.);
    assert!(tall.y < 10., "starts at {}", tall.y);
}

#[test]
fn a_menu_that_already_fitted_stays_where_it_was() {
    // Below its button, above it, and near the bar on either side.
    for (rows, top) in [(3, 100.), (3, 640.), (8, 640.), (30, 0.), (30, 60.)] {
        assert_eq!(listed(rows, top, BAR), listed(rows, top, 0.), "{rows} rows");
    }
}

#[test]
fn a_panel_with_no_room_on_either_side_takes_the_roomier_one_and_scrolls() {
    let window = Size::new(400., 500.);
    let panel = |top: f32| {
        let anchor = Space::new().width(40).height(40);
        let content = scroll(Space::new().width(200).height(480));
        scrolled(
            column![
                Space::new().height(top),
                popover(anchor, Some(content.into()), false).top_room(BAR)
            ],
            window,
        )
    };
    let (seen, whole) = panel(0.);
    assert!(seen.y >= 40., "over its button: {seen:?}");
    assert!(seen.y + seen.height <= 500.);
    assert_eq!(whole.height, 480.);
    let (seen, _) = panel(440.);
    assert!(seen.y >= BAR, "over the bar: {seen:?}");
    assert!(seen.y + seen.height <= 440., "over its button: {seen:?}");
}

/// Counts the keys that reach the page.
struct Page(Rc<Cell<usize>>);

impl Widget<bool, Theme, Renderer> for Page {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(10.), Length::Fixed(10.))
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, _: &layout::Limits) -> layout::Node {
        layout::Node::new(Size::new(10., 10.))
    }

    fn update(
        &mut self,
        _: &mut Tree,
        event: &Event,
        _: Layout<'_>,
        _: Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, bool>,
        _: &Rectangle,
    ) {
        if let Event::Keyboard(keyboard::Event::KeyPressed { .. }) = event
            && !shell.is_event_captured()
        {
            self.0.set(self.0.get() + 1);
        }
    }

    fn draw(
        &self,
        _: &Tree,
        _: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        _: Layout<'_>,
        _: Cursor,
        _: &Rectangle,
    ) {
    }
}

fn key(named: Named) -> Event {
    let key = Key::Named(named);
    Event::Keyboard(keyboard::Event::KeyPressed {
        modified_key: key.clone(),
        key,
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers: keyboard::Modifiers::empty(),
        text: None,
        repeat: false,
    })
}

#[test]
fn an_open_menu_keeps_the_keys_and_closes_as_the_window_loses_the_keyboard() {
    let mut renderer = renderer();
    let reached = Rc::new(Cell::new(0));
    let mut ui = UserInterface::build(
        row![
            menu("Style", vec![Entry::item("Thin", true)]),
            Element::<bool>::new(Page(reached.clone()))
        ],
        Size::new(400., 300.),
        Cache::default(),
        &mut renderer,
    );
    let button = Cursor::Available(Point::new(10., 10.));
    // How many keys have reached the page.
    let mut after = |event: Event| {
        let _ = ui.update(
            &[event],
            button,
            &mut renderer,
            &mut clipboard::Null,
            &mut vec![],
        );
        reached.get()
    };
    let press = || Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    for (close, before) in [
        (key(Named::Escape), 0),
        (Event::Window(window::Event::Unfocused), 1),
    ] {
        after(press());
        for named in [Named::ArrowDown, Named::Space, Named::Delete] {
            assert_eq!(after(key(named)), before, "{named:?} reached the page");
        }
        after(close);
        assert_eq!(after(key(Named::Delete)), before + 1, "closed again");
    }
}
