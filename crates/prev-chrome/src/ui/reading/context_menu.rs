//! Reader right-click menus. Keep the order in command data as well as in
//! directly drawn menus. Only the layout pass mirrors rows for an upward menu.
use super::{self as bar, document as doc};
use crate::{
    shortcuts::{self, Action},
    ui::Icon,
};
use iced::Element;
use iced::widget::{column, container, text};

/// No empty groups and no doubled or trailing dividers.
pub fn grouped<T>(groups: impl IntoIterator<Item = Vec<T>>, divider: impl Fn() -> T) -> Vec<T> {
    let mut rows = Vec::new();
    for group in groups.into_iter().filter(|g| !g.is_empty()) {
        if !rows.is_empty() {
            rows.push(divider());
        }
        rows.extend(group);
    }
    rows
}

/// Keep the most frequent actions closest to the pointer. Ask may also stand alone.
pub fn lookup_search_ask_group<T>(
    lookup: Option<T>,
    document: Option<T>,
    web: Option<T>,
    ask: Option<T>,
) -> Vec<T> {
    [lookup, document, web, ask].into_iter().flatten().collect()
}

fn words(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn lookup(whole: Option<&str>) -> String {
    match whole {
        Some(words) => crate::fl!("pdf-look-up", text = words.to_owned()),
        None => crate::fl!("pdf-look-up-plain"),
    }
}

/// Leave space beside the selection for the icon and ⌃⌘D in a measured menu.
pub fn look_up_label(text: &str) -> String {
    let words = words(text);
    lookup((!words.is_empty() && measure(&words, 12.) <= 96.).then_some(&words))
}

/// A command with the same shortcut as the menu bar.
pub fn action<'a, M: Clone + 'a>(
    icon: Icon,
    label: String,
    binding: Action,
    message: Option<M>,
) -> Element<'a, M> {
    doc::menu_row(
        icon,
        label,
        &shortcuts::label(binding).unwrap_or_default(),
        message,
    )
}

pub fn command<'a, M: Clone + 'a>(
    icon: Icon,
    label: impl Into<String>,
    message: M,
) -> Element<'a, M> {
    doc::menu_row(icon, label, "", Some(message))
}

pub fn selection<'a, M: Clone + 'a>(
    text: &str,
    look_up: Option<M>,
    search: M,
    web: M,
    ask: Option<Element<'a, M>>,
) -> Vec<Element<'a, M>> {
    let words = words(text);
    let whole = (words.chars().count() <= 20).then_some(words.as_str());
    let label = match whole {
        Some(words) => format!("Search “{words}”"),
        None => crate::fl!("markdown-search-document"),
    };
    lookup_search_ask_group(
        look_up.map(|msg| doc::menu_row(Icon::AutoStories, lookup(whole), "⌃⌘D", Some(msg))),
        Some(command(Icon::Search, label, search)),
        Some(command(Icon::Language, crate::fl!("pdf-search-web"), web)),
        ask,
    )
}

pub fn view_share_print_submenu<T>(
    view: Vec<T>,
    history: Vec<T>,
    share: T,
    print: T,
    divider: impl Fn() -> T,
) -> Vec<T> {
    grouped([view, history, vec![share, print]], divider)
}

pub fn view_row<'a, M: Clone + 'a>(
    open: bool,
    drill: fn(bool) -> M,
    view: impl FnOnce() -> Vec<Element<'a, M>>,
    share: Option<M>,
    print: Option<M>,
) -> Element<'a, M> {
    let submenu = open.then(|| {
        let share = doc::menu_row(
            Icon::Upload,
            doc::without_ellipsis(&crate::fl!("reading-share")),
            "",
            share,
        );
        let print = action(
            Icon::Print,
            doc::without_ellipsis(&crate::fl!("reading-print")),
            Action::Print,
            print,
        );
        doc::menu(column(view_share_print_submenu(
            view(),
            vec![],
            share,
            print,
            doc::divider,
        )))
    });
    doc::menu_submenu_row(
        Icon::FitScreen,
        crate::fl!("reading-view-share-print"),
        "",
        drill(true),
        drill(false),
        doc::SubmenuPosition::Single,
        submenu,
    )
}

pub const MIN_WIDTH: f32 = 200.;
pub const MAX_WIDTH: f32 = 272.;

pub fn measure(label: &str, size: f32) -> f32 {
    doc::measure(label, size, crate::ui::font::TEXT)
}

pub fn row_need(label: &str, hint: &str) -> f32 {
    // Sides, icon and gaps, then at least 14 pt before a shortcut.
    50. + measure(label, 12.)
        + if hint.is_empty() {
            0.
        } else {
            14. + measure(hint, bar::MENU_SHORTCUT_SIZE)
        }
}

pub fn row_icon<'a, M: 'a>(icon: Icon) -> Element<'a, M> {
    container(doc::menu_icon(icon))
        .width(15)
        .center_x(15)
        .into()
}

/// The PDF menu never wraps its shortcut. Other document rows retain normal wrapping.
pub fn row<'a, M: Clone + 'a>(
    icon: Icon,
    label: String,
    hint: String,
    message: Option<M>,
    nowrap: bool,
) -> Element<'a, M> {
    let enabled = message.is_some();
    let mut hint = text(hint)
        .size(bar::MENU_SHORTCUT_SIZE)
        .style(move |t| text::Style {
            color: Some(doc::row_hint(t, enabled)),
        });
    if nowrap {
        hint = hint.wrapping(text::Wrapping::None);
    }
    bar::more::menu_row(doc::menu_icon(icon), label, hint, false)
        .on_press_maybe(message)
        .into()
}

pub fn secondary(button: iced::mouse::Button, modifiers: iced::keyboard::Modifiers) -> bool {
    button == iced::mouse::Button::Right
        || (button == iced::mouse::Button::Left && modifiers.control())
}

/// A transparent layer above editable controls. Capture a secondary press even
/// when there is no valid target, so it never moves a caret underneath.
pub fn capture<'a, M: 'a>(
    initial: iced::keyboard::Modifiers,
    pick: impl Fn(iced::Point, iced::Point) -> Option<M> + 'a,
) -> Element<'a, M> {
    use iced::{Event, Fill, Point, keyboard, mouse, widget::canvas};
    struct Capture<F> {
        initial: keyboard::Modifiers,
        pick: F,
    }
    impl<M, F: Fn(Point, Point) -> Option<M>> canvas::Program<M> for Capture<F> {
        type State = Option<keyboard::Modifiers>;
        fn update(
            &self,
            state: &mut Self::State,
            event: &Event,
            bounds: iced::Rectangle,
            cursor: mouse::Cursor,
        ) -> Option<canvas::Action<M>> {
            if let Event::Keyboard(keyboard::Event::ModifiersChanged(next)) = event {
                *state = Some(*next);
            }
            let Event::Mouse(mouse::Event::ButtonPressed(button)) = event else {
                return None;
            };
            if !secondary(*button, state.unwrap_or(self.initial)) {
                return None;
            }
            let message = (self.pick)(cursor.position_over(bounds)?, cursor.position_in(bounds)?);
            Some(match message {
                Some(msg) => canvas::Action::publish(msg).and_capture(),
                None => canvas::Action::capture(),
            })
        }
        fn draw(
            &self,
            _: &Self::State,
            _: &iced::Renderer,
            _: &iced::Theme,
            _: iced::Rectangle,
            _: mouse::Cursor,
        ) -> Vec<canvas::Geometry> {
            Vec::new()
        }
    }
    canvas(Capture { initial, pick })
        .width(Fill)
        .height(Fill)
        .into()
}
