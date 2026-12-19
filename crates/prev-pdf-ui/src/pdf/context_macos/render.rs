use super::{column, *};

// ---------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------

/// The menu surface's inset around its rows, as in ⋯.
pub(super) const INSET: f32 = doc::MENU_INSET;
const PAIR_GAP: f32 = 2.;
const TILE_HEIGHT: f32 = 44.;
const SWATCH: f32 = 18.;
const SWATCH_CELL: f32 = 26.;

/// Whether tiles fit their names in `inner` points, one beside another.
fn tiles_fit(tiles: &[Choice], inner: f32) -> bool {
    let n = tiles.len().max(1) as f32;
    let tile = (inner - 4. - PAIR_GAP * (n - 1.)) / n;
    tiles
        .iter()
        .all(|c| measure(&c.label, bar::MENU_SHORTCUT_SIZE) + 8. <= tile)
}

/// The room the widest of `entries` needs.
pub(super) fn need(entries: &[MenuEntry]) -> f32 {
    entries
        .iter()
        .map(|entry| match entry {
            MenuEntry::Item { id, label, .. } => row_need(label, &id.shortcut()),
            MenuEntry::Check { label, .. } => row_need(label, "✓"),
            // Its name and quiet word, and the chevron; open, its own rows.
            MenuEntry::Submenu {
                label, hint, items, ..
            } => (row_need(label, hint) + 22.).max(need(items)),
            MenuEntry::Tiles(tiles) => {
                let widest = tiles
                    .iter()
                    .map(|c| measure(&c.label, bar::MENU_SHORTCUT_SIZE))
                    .fold(0., f32::max);
                (widest + 8.) * tiles.len() as f32
                    + PAIR_GAP * (tiles.len().saturating_sub(1)) as f32
                    + 4.
            }
            MenuEntry::Colors { .. } => {
                SWATCH_CELL * (super::super::window::markup_ui::palette::NOTES.len() + 1) as f32
                    + 12.
            }
            MenuEntry::Divider => 0.,
        })
        .fold(0., f32::max)
}

fn item<'a>(id: MenuPick, label: &str, enabled: bool, shortcut: bool) -> Element<'a, Message> {
    let keys = if shortcut {
        id.shortcut()
    } else {
        String::new()
    };
    context::row(
        id.icon(),
        label.to_owned(),
        keys,
        enabled.then_some(Message::ContextPick(id)),
        true,
    )
}

fn tiles<'a>(choices: &[Choice], inner: f32) -> Element<'a, Message> {
    if !tiles_fit(choices, inner) {
        return column(
            choices
                .iter()
                .map(|c| item(c.id, &c.label, c.enabled, true)),
        )
        .into();
    }
    let strip = row(choices.iter().map(|c| {
        let enabled = c.enabled;
        button(
            column![
                row_icon(c.id.icon()),
                text(c.label.clone())
                    .size(bar::MENU_SHORTCUT_SIZE)
                    .wrapping(text::Wrapping::None),
            ]
            .width(Fill)
            .spacing(3)
            .align_x(Center),
        )
        .width(Fill)
        .height(TILE_HEIGHT)
        .padding([6, 2])
        .on_press_maybe(enabled.then_some(Message::ContextPick(c.id)))
        .style(|t, status| bar::menu_row_style(t, status, false))
        .into()
    }))
    .spacing(PAIR_GAP);
    // On the menu's own background, as every other row is.
    container(strip).padding(2).into()
}

fn colors<'a>(
    current: Option<usize>,
    swatch: &dyn Fn(usize) -> prev_pdf::annotation::Rgb,
) -> Element<'a, Message> {
    use super::super::window::markup_ui::palette;
    let mut swatches = row![].spacing(2).align_y(Center);
    for (index, &(_, name)) in palette::NOTES.iter().enumerate() {
        swatches = swatches.push(palette::dot(
            swatch(index),
            current == Some(index),
            SWATCH,
            SWATCH_CELL,
            1.5,
            Message::ContextPick(MenuPick::SetNoteColor(index)),
            name.to_owned(),
        ));
    }
    let custom = button(container(crate::ui::icon(Icon::Add, 15.)).center(SWATCH_CELL))
        .width(SWATCH_CELL)
        .height(SWATCH_CELL)
        .padding(0)
        .on_press(Message::ContextPick(MenuPick::CustomNoteColor))
        .style(|t, status| bar::choice_style(t, status, false));
    let custom = bar::hover(custom, crate::fl!("color-picker-custom"));
    column![
        doc::menu_label(crate::fl!("notes-change-color")),
        container(swatches.push(custom)).padding([1, 3]),
    ]
    .spacing(3)
    .padding(iced::Padding::default().left(5).top(3).bottom(2))
    .into()
}

fn check<'a>(id: MenuPick, label: &str, checked: bool) -> Element<'a, Message> {
    let mark: Element<'a, Message> = if checked {
        crate::ui::icon(Icon::Check, 15.)
            .style(|t| text::Style {
                color: Some(bar::accent(t)),
            })
            .into()
    } else {
        space().width(15).into()
    };
    bar::more::menu_row(doc::menu_icon(id.icon()), label.to_owned(), mark, false)
        .on_press(Message::ContextPick(id))
        .into()
}

fn entry<'a>(
    index: usize,
    active: Option<usize>,
    entries: &[MenuEntry],
    inner: f32,
    swatch: &dyn Fn(usize) -> prev_pdf::annotation::Rgb,
) -> Element<'a, Message> {
    match &entries[index] {
        MenuEntry::Item { id, label, enabled } => item(*id, label, *enabled, true),
        MenuEntry::Check { id, label, checked } => check(*id, label, *checked),
        MenuEntry::Submenu {
            icon,
            label,
            hint,
            items,
        } => {
            let submenu = (active == Some(index)).then(|| {
                let rows = column((0..items.len()).map(|i| entry(i, None, items, inner, swatch)));
                doc::menu_width(rows, inner + 2. * INSET)
            });
            let position = if matches!(entries.get(index + 1), Some(MenuEntry::Submenu { .. })) {
                doc::SubmenuPosition::First
            } else if matches!(entries[..index].last(), Some(MenuEntry::Submenu { .. })) {
                doc::SubmenuPosition::Last
            } else {
                doc::SubmenuPosition::Single
            };
            doc::menu_submenu_row(
                *icon,
                label.clone(),
                hint,
                Message::ContextDrill { index, open: true },
                Message::ContextDrill { index, open: false },
                position,
                submenu,
            )
        }
        MenuEntry::Tiles(choices) => tiles(choices, inner),
        MenuEntry::Colors { current } => colors(*current, swatch),
        MenuEntry::Divider => doc::divider(),
    }
}

/// Keep the clicked menu in place while its selected row hosts a flyout.
pub(in crate::pdf) fn view<'a>(
    entries: &[MenuEntry],
    active: Option<usize>,
    swatch: &dyn Fn(usize) -> prev_pdf::annotation::Rgb,
) -> Element<'a, Message> {
    let width = width(entries);
    let inner = width - 2. * INSET;
    let rows = column((0..entries.len()).map(|i| entry(i, active, entries, inner, swatch)));
    doc::menu_width(rows, width)
}

/// A transparent layer receives Control-click even over a primary button
/// or text field, and a right or trackpad secondary click, and opens the
/// menu for `target` where the pointer is.
pub(in crate::pdf) fn area<'a>(
    content: iced::Element<'a, super::super::window::Message>,
    modifiers: iced::keyboard::Modifiers,
    target: super::super::window::ContextTarget,
) -> iced::Element<'a, super::super::window::Message> {
    let control = context::capture(modifiers, move |at, _| {
        Some(Message::SidebarContext(target.clone(), at))
    });
    iced::widget::stack![content, control].into()
}
