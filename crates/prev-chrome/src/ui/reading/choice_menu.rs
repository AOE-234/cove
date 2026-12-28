//! A right-click menu's rows for the keyboard as well.

use iced::keyboard::{self, Key, key::Named};
use iced::widget::{button::Status, column, text};
use iced::{Element, Event, mouse};

use super::document::{context_overlay_escape, menu_icon, menu_width};
use crate::ui::{Icon, bound::Bound};

/// A [`super::context_menu_escape`] the keyboard can use: `rows` under a `heading`.
/// The arrows and the pointer, once it moves, change the one row that is
/// `lit`, and Return presses it. The rows share the cell, so that an arrow
/// and Return arriving together press the right row; `redraw` only shows it.
pub fn choice_menu<'a, M: Clone + 'a>(
    content: Element<'a, M>,
    point: iced::Point,
    heading: Element<'a, M>,
    rows: Vec<(Icon, String, M)>,
    lit: &'a std::cell::Cell<usize>,
    width: f32,
    [redraw, dismiss, on_escape]: [M; 3],
) -> Element<'a, M> {
    let presses: Vec<M> = rows.iter().map(|row| row.2.clone()).collect();
    let mut menu = column![heading];
    for (index, (icon, label, message)) in rows.into_iter().enumerate() {
        let face = super::more::menu_row(menu_icon(icon), label, text(""), false)
            .on_press(message)
            // Not where the pointer rests: one row is lit, never two.
            .style(move |t, _| {
                let lit = lit.get() == index;
                super::menu_row_style(t, if lit { Status::Pressed } else { Status::Active }, false)
            });
        let redraw = redraw.clone();
        let row = Bound::new((), face).observe(move |event, cursor, bounds| {
            let over = matches!(event, Event::Mouse(mouse::Event::CursorMoved { .. }))
                && cursor.is_over(bounds);
            (over && lit.replace(index) != index).then(|| (redraw.clone(), false))
        });
        menu = menu.push(Element::new(row));
    }
    let menu = Bound::new((), menu).observe(move |event, _, _| {
        let Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(key),
            repeat,
            ..
        }) = event
        else {
            return None;
        };
        let step = match key {
            Named::ArrowDown => 1,
            Named::ArrowUp => presses.len() - 1,
            // Holding Return must not press a row.
            Named::Enter if !repeat => return Some((presses[lit.get()].clone(), true)),
            _ => return None,
        };
        lit.set((lit.get() + step) % presses.len());
        Some((redraw.clone(), true))
    });
    // One row to the menu, so that opening upward never turns it over.
    let menu = column![Element::new(menu)];
    context_overlay_escape(
        content,
        Some(point),
        move || menu_width(menu, width),
        dismiss,
        on_escape,
    )
}
