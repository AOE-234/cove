//! The reading chrome shared by Markdown, photographs and SVG.

use iced::widget::{Row, button, column, container, mouse_area, row, space, stack, text};
use iced::{Center, Color, Element, Fill, Theme};

use super::reading_scroll::{self, Kind};
use super::{self as bar, BarScale, Glyph};
use crate::ui::{Icon, style};

pub const HEIGHT: f32 = 54.;
pub const TRAFFIC_LIGHT_ROOM: f32 = crate::title_bar_macos::BUTTONS_END;
pub const LEADING: f32 = 44.;
pub const PITCH: f32 = 42.;
pub const END: f32 = 10.;
pub const NAME_GAP: f32 = 16.;
pub const NAME_FIRST: f32 = 100.;
pub const SCALE: BarScale = BarScale::Windowed;

/// Drag surface behind toolbar controls, leaving the outer 5 pt free for
/// AppKit's top and corner resize hit regions.
pub fn drag_surface<'a, M: Clone + 'a>(drag: Option<M>) -> Element<'a, M> {
    let surface = mouse_area(space().width(Fill).height(Fill));
    let surface = match drag {
        Some(message) => surface.on_press(message),
        None => surface,
    };
    container(surface)
        .padding(iced::Padding::default().top(5).left(5).right(5))
        .width(Fill)
        .height(Fill)
        .into()
}

/// The line under a scrolled bar across the whole window, for a reader whose
/// page is the whole window.
pub const FULL_EDGE: (f32, f32) = (0., f32::INFINITY);

/// The bar, with `edge`, once something has scrolled under it, the line
/// along its bottom from one window x to another: under the page alone,
/// so the margins beside it flow into the bar, as the PDF's does.
pub fn bar<'a, M: Clone + 'a>(
    controls: Row<'a, M>,
    more: Element<'a, M>,
    drag: Option<M>,
    edge: Option<(f32, f32)>,
) -> Element<'a, M> {
    let surface = drag_surface(drag);
    let controls = container(with_more(controls, more).push(space().width(END)))
        .width(Fill)
        .height(Fill)
        .align_y(Center);
    let mut bar = stack![surface, controls].width(Fill).height(HEIGHT);
    if let Some((left, right)) = edge {
        let width = if right.is_finite() {
            iced::Length::Fixed((right - left).max(0.))
        } else {
            Fill
        };
        let hairline = container(space().width(Fill).height(1.))
            .width(width)
            .style(|theme| container::Style::default().background(bar::scrolled_edge(theme, 1.)));
        let line = row![space().width(left.max(0.)), hairline];
        bar = bar.push(container(line).width(Fill).align_bottom(HEIGHT));
    }
    container(bar).style(bar::paper).into()
}

/// Iced reconciles a row by position. Keep More in the second slot even
/// when tools appear or collapse, so its open animation, hover and scroll
/// state survive. The inner row leaves each control's drag boundary intact.
pub fn with_more<'a, M: 'a>(controls: Row<'a, M>, more: Element<'a, M>) -> Row<'a, M> {
    row![controls.align_y(Center), more].align_y(Center)
}

/// Keep the list from the first layout of an open More. The live bar can
/// still rearrange itself for Laser or Add Note without moving menu rows.
/// Store only tool identities so selection and availability stay live.
pub struct MoreTools<K, T> {
    saved: std::cell::RefCell<Option<Snapshot<K, T>>>,
}

struct Snapshot<K, T> {
    bar: K,
    tools: std::rc::Rc<[T]>,
}

impl<K, T> Default for MoreTools<K, T> {
    fn default() -> Self {
        Self {
            saved: Default::default(),
        }
    }
}

impl<K: PartialEq, T> MoreTools<K, T> {
    pub fn clear(&self) {
        self.saved.take();
    }

    pub fn for_bar(&self, bar: K, capture: impl FnOnce() -> Vec<T>) -> std::rc::Rc<[T]> {
        let mut saved = self.saved.borrow_mut();
        if let Some(snapshot) = saved.as_ref()
            && snapshot.bar == bar
        {
            return snapshot.tools.clone();
        }
        let tools: std::rc::Rc<[T]> = capture().into();
        *saved = Some(Snapshot {
            bar,
            tools: tools.clone(),
        });
        tools
    }
}

/// Where a windowed bar's first symbol starts, in every reader and on
/// Start: that of the PDF bar's sidebar button, 23.5 pt right of the window
/// buttons' ink.
pub const WINDOWED_INK: f32 = WINDOW_BUTTONS_INK + 23.5;

/// The room the bar keeps before its first control: in a window, enough
/// that a sidebar button's symbol starts at [`WINDOWED_INK`], clear of the
/// window buttons. Full screen has no window buttons, so the bar starts
/// at the screen's edge with only its end room, as the PDF bar does.
pub fn leading_room(fullscreen: bool) -> f32 {
    if fullscreen {
        END
    } else {
        WINDOWED_INK - (LEADING - Glyph::Sidebar.width_at(SCALE)) / 2.
    }
}

/// Where a full-screen bar's first symbol starts, in every format: that of
/// the sidebar button here.
pub fn full_screen_ink() -> f32 {
    END + (LEADING - Glyph::Sidebar.width_at(SCALE)) / 2.
}

/// The clear part of [`leading_room`]: from the window buttons' ink, or in
/// full screen from the screen's edge, to the bar's first control.
pub fn leading_clear(fullscreen: bool) -> f32 {
    if fullscreen {
        END
    } else {
        leading_room(false) - WINDOW_BUTTONS_INK
    }
}

pub fn leading<'a, M: Clone + 'a>(
    control: Option<Element<'a, M>>,
    split: Option<Element<'a, M>>,
    fullscreen: bool,
) -> Row<'a, M> {
    row![space().width(leading_room(fullscreen))]
        .extend(split)
        .extend(control)
        .push(space().width(8))
}

pub fn tool<'a, M: Clone + 'a>(
    glyph: Glyph,
    label: impl Into<String>,
    message: Option<M>,
    active: bool,
    pitch: f32,
) -> Element<'a, M> {
    bar::glyph_button_with_tail(
        glyph,
        label.into(),
        message,
        active,
        pitch - glyph.width_at(SCALE),
        0.,
        SCALE,
        false,
    )
}

pub fn measure(content: &str, size: f32, font: iced::Font) -> f32 {
    scramble_ui::font::measure_at(content, size, font)
}

/// A name and the line under it, fitted to the room the bar leaves.
pub struct HeadingFit {
    pub shown: String,
    /// The heading's box: no wider than its lines need.
    pub width: f32,
    pub ink: bar::HeadingInk,
    /// Whether anything is written under the name.
    pub second: bool,
}

/// The line under a name: its ink `(left, right)` and its width. `None`
/// when nothing is written.
pub type SecondLine = Option<((f32, f32), f32)>;

/// The line under a name, laid out from `parts` in a row.
pub fn second_line(parts: &[&str]) -> SecondLine {
    let font = crate::ui::font::TEXT;
    let mut x = 0.;
    let mut ink: Option<(f32, f32)> = None;
    for part in parts {
        if let Some((left, right)) = bar::text_ink(part, 12.5, font) {
            ink = Some(ink.map_or((x + left, x + right), |(first, _)| (first, x + right)));
        }
        x += measure(part, 12.5, font);
    }
    ink.map(|ink| (ink, x))
}

/// The name as shown in at most `room`, the box the heading needs, and
/// where its ink sits.
pub fn heading_fit(name: &str, room: f32, second: SecondLine) -> HeadingFit {
    let font = bar::name_font();
    let shown = bar::fit_name(name, |s| measure(s, 15., font).ceil() + 1. <= room);
    let name_box = measure(&shown, 15., font).ceil() + 1.;
    let width = room.min(name_box.max(second.map_or(0., |(_, width)| width.ceil())));
    let (left, right) = bar::text_ink(&shown, 15., font).unwrap_or((0., 0.));
    let second = second.map(|((first, last), _)| (first, last.min(width)));
    HeadingFit {
        shown,
        width,
        ink: bar::HeadingInk::new((left, right.min(width)), 15., second, 12.5),
        second: second.is_some(),
    }
}

/// The clear spaces along the bar are equal, ink to ink. `margins`
/// holds, for each space, the room already between it and the ink on both
/// its sides; `free` is what the bar leaves for the spaces. The last space
/// takes whatever rounding leaves.
pub fn even_spaces<const N: usize>(free: f32, margins: [f32; N]) -> [f32; N] {
    let each = (free + margins.iter().sum::<f32>()) / N as f32;
    let mut left = free.max(0.);
    let mut spaces = [0.; N];
    for (space, margin) in spaces.iter_mut().zip(margins) {
        // Whole Retina pixels, so text keeps its crisp place.
        *space = (((each - margin) * 2.).round() / 2.).clamp(0., left);
        left -= *space;
    }
    spaces[N - 1] += left;
    spaces
}

/// The room between a bar tool's edge and its symbol. Spaces count the
/// symbol, not an active tool's tile, so nothing moves when a tool turns on.
pub fn tool_margin(glyph: Glyph) -> f32 {
    (PITCH - glyph.width_at(SCALE)) / 2.
}

/// Zoom Out and Zoom In appear just before the name only while
/// every equal space along the bar keeps at least this much, ink to ink.
pub const ZOOM_SPACE: f32 = 40.;
/// A name this wide (or its whole width, if shorter) keeps its room when
/// the zoom pair comes; as wide as the PDF bar's usual name.
pub const NAME_CAP: f32 = 240.;
/// Zoom Out and Zoom In, each at the ordinary tool pitch.
pub const ZOOM_PAIR: f32 = 2. * PITCH;

/// The clear room before Zoom Out's symbol, and after Zoom In's.
pub fn zoom_margins() -> (f32, f32) {
    (tool_margin(Glyph::ZoomOut), tool_margin(Glyph::ZoomIn))
}

/// A zoom tool's tip: the menu's name and its shortcut. Zoom In's key is
/// written ⌘+ and Zoom Out's ⌘− (a true minus sign), as Cove's tips and Help write it (⌘= on the keyboard, the
/// same key unshifted).
pub fn zoom_tip(action: crate::shortcuts::Action) -> String {
    use crate::shortcuts::Action;
    let name = if action == Action::ZoomIn {
        crate::fl!("menu-zoom-in")
    } else {
        crate::fl!("menu-zoom-out")
    };
    zoom_hint(name, action)
}

/// A zoom or text-size hint with its live shortcut, written ⌘+ and ⌘− as
/// macOS menus and Cove's Tips write it, not as the keys = and - it is
/// bound to.
pub fn zoom_hint(name: String, action: crate::shortcuts::Action) -> String {
    match spoken_label(action) {
        Some(key) => format!("{name}  {key}"),
        None => name,
    }
}

/// An action's live shortcut as people say it: Zoom In's ⌘= is ⌘+, and
/// Zoom Out's ⌘- uses a true minus sign.
pub fn spoken_label(action: crate::shortcuts::Action) -> Option<String> {
    use crate::shortcuts::Action;
    let key = crate::shortcuts::label(action)?;
    Some(match key.strip_suffix(['=', '-']) {
        Some(mods) if action == Action::ZoomIn && key.ends_with('=') => format!("{mods}+"),
        Some(mods) if action == Action::ZoomOut && key.ends_with('-') => format!("{mods}\u{2212}"),
        _ => key,
    })
}

/// The Zoom Out and Zoom In tools.
pub fn zoom_pair<'a, M: Clone + 'a>(zoom_out: Option<M>, zoom_in: Option<M>) -> Element<'a, M> {
    use crate::shortcuts::Action;
    row![
        tool(
            Glyph::ZoomOut,
            zoom_tip(Action::ZoomOut),
            zoom_out,
            false,
            PITCH
        ),
        tool(
            Glyph::ZoomIn,
            zoom_tip(Action::ZoomIn),
            zoom_in,
            false,
            PITCH
        ),
    ]
    .align_y(Center)
    .into()
}

/// The right edge of the green window button, where the bar's leading room
/// has ink (AppKit: origin 65, diameter 14).
pub const WINDOW_BUTTONS_INK: f32 = 79.;

pub fn heading<'a, M: Clone + 'a>(
    name: &str,
    subtitle: Element<'a, M>,
    fit: &HeadingFit,
    on_press: M,
    on_drag: Option<M>,
    active: bool,
) -> Element<'a, M> {
    let font = bar::name_font();
    let shortened = fit.shown != name;
    // Drawn as measured: with kerning.
    let label = text(fit.shown.clone())
        .size(15)
        .font(font)
        .shaping(text::Shaping::Advanced)
        .wrapping(text::Wrapping::None)
        .style(|t| text::Style {
            color: Some(bar::title(t)),
        });
    // With nothing under it, the name stands alone, level with the tools
    // rather than above an empty line.
    let lines = if fit.second {
        column![label, subtitle]
    } else {
        column![label]
    };
    let two_lines = button(lines)
        .padding(0)
        .style(|_, _| button::Style::default())
        .on_press(on_press);
    let tile = bar::title_drag(two_lines.into(), (!active).then_some(on_drag).flatten());
    let tile: Element<'a, M> = container(tile).width(fit.width).clip(true).into();
    let tile = bar::title_tile(tile, active, SCALE, fit.ink);
    let boxed: Element<'a, M> = container(crate::ui::drag_region::no_drag(tile))
        .width(fit.width)
        .into();
    if shortened && !active {
        bar::title_hover(boxed, name.to_owned(), 0.)
    } else {
        boxed
    }
}

pub fn subtitle<'a, M: 'a>(label: String) -> Element<'a, M> {
    text(label)
        .size(12.5)
        .shaping(text::Shaping::Advanced)
        .wrapping(text::Wrapping::None)
        .style(|t| text::Style {
            color: Some(bar::paper_hint(t)),
        })
        .into()
}

pub fn menu_hint(theme: &Theme) -> Color {
    bar::paper_hint(theme)
}

/// A menu row's shortcut hint: dimmed with its label when the row is
/// disabled, so a disabled row never looks half clickable.
pub fn row_hint(theme: &Theme, enabled: bool) -> Color {
    if enabled {
        menu_hint(theme)
    } else {
        bar::muted(theme)
    }
}

pub fn link(theme: &Theme) -> Color {
    bar::active_ink(theme)
}

pub fn selected(theme: &Theme) -> Color {
    bar::tool_sel_fill(theme)
}

pub fn on_accent(theme: &Theme) -> Color {
    bar::cta_ink(theme)
}

pub fn content_rule(theme: &Theme) -> Color {
    bar::ink(theme).scale_alpha(if theme.extended_palette().is_dark {
        0.20
    } else {
        0.18
    })
}

pub fn field(theme: &Theme) -> container::Style {
    container::Style::default()
        .background(bar::field(theme))
        .border(iced::border::rounded(9))
}

/// Shared inset from a menu surface to the buttons and their flyouts.
pub const MENU_INSET: f32 = 9.;

pub fn menu<'a, M: Clone + 'a>(content: iced::widget::Column<'a, M>) -> Element<'a, M> {
    menu_width(content, super::popover::MORE_WIDTH)
}

pub fn menu_width<'a, M: Clone + 'a>(
    content: iced::widget::Column<'a, M>,
    width: f32,
) -> Element<'a, M> {
    menu_padded(content, width, MENU_INSET)
}

pub fn menu_padded<'a, M: Clone + 'a>(
    content: iced::widget::Column<'a, M>,
    width: f32,
    inset: f32,
) -> Element<'a, M> {
    let rows = super::popover::menu_rows(content.width(Fill).into());
    let body = reading_scroll::decorate(
        reading_scroll::scroll(container(rows).padding(inset), Kind::Menu).width(Fill),
        Kind::Menu,
    );
    container(body).width(width).style(bar::menu_surface).into()
}

pub fn menu_label<'a, M: 'a>(label: String) -> Element<'a, M> {
    container(
        text(label)
            .size(bar::MENU_HEADING_SIZE)
            .style(|t| text::Style {
                color: Some(menu_hint(t)),
            }),
    )
    .padding(iced::Padding::default().left(2).bottom(2))
    .into()
}

/// The SF Symbol the PDF and Markdown bars draw for the Assistant, so the
/// one feature has one picture wherever it is offered.
pub const ASSISTANT_SYMBOL: &str = "questionmark.bubble";

/// A More-menu row's 15-point icon. The Assistant uses the bars' symbol
/// rather than the Material robot, which Photo and SVG used to show.
pub fn menu_icon<'a, M: 'a>(icon: Icon) -> Element<'a, M> {
    if icon == Icon::SmartToy {
        return bar::sf_symbol(ASSISTANT_SYMBOL, icon, 13., 15, false, bar::SymbolTint::Ink);
    }
    crate::ui::icon(icon, 15.).into()
}

pub fn menu_row<'a, M: Clone + 'a>(
    icon: Icon,
    label: impl Into<String>,
    hint: &str,
    message: Option<M>,
) -> Element<'a, M> {
    super::context_menu::row(icon, label.into(), hint.to_owned(), message, false)
}

/// A right-click menu's name for a command: the name without the trailing
/// "…" or "..." the menu bar and ⋯ give commands that open a window, since
/// a right-click row names what it does and stops there.
pub fn without_ellipsis(label: &str) -> String {
    let trimmed = label.trim_end();
    let bare = trimmed
        .strip_suffix('…')
        .or_else(|| trimmed.strip_suffix("..."))
        .unwrap_or(trimmed);
    bare.trim_end().to_owned()
}

/// Adjacent submenu rows in command order, before mirroring an upward menu.
#[derive(Clone, Copy)]
pub enum SubmenuPosition {
    Single,
    First,
    Last,
}

/// A right-click row that opens the same flyout on hover and click.
/// Keep the mouse area mounted when the flyout opens so the parent
/// button can finish a click without losing its hover state.
pub fn menu_submenu_row<'a, M: Clone + 'a>(
    icon: Icon,
    label: impl Into<String>,
    hint: &str,
    open: M,
    close: M,
    position: SubmenuPosition,
    submenu: Option<Element<'a, M>>,
) -> Element<'a, M> {
    let active = submenu.is_some();
    let trailing = row![
        text(hint.to_owned())
            .size(bar::MENU_SHORTCUT_SIZE)
            .wrapping(text::Wrapping::None)
            .style(|t| text::Style {
                color: Some(menu_hint(t)),
            }),
        crate::ui::icon(Icon::ChevronRight, 15.).style(|t| text::Style {
            color: Some(menu_hint(t)),
        }),
    ]
    .spacing(7)
    .align_y(Center);
    let row =
        bar::more::menu_row(menu_icon(icon), label.into(), trailing, active).on_press(open.clone());
    let mut anchor = iced::widget::mouse_area(row);
    if !active {
        anchor = anchor.on_enter(open.clone()).on_move(move |_| open.clone());
    }
    super::popover::anchored_popover(
        anchor,
        submenu,
        super::popover::Placement::ContextSubmenu {
            upward: false,
            position,
        },
        true,
        close,
    )
}

/// A menu's rows from its groups, one divider between groups that have
/// rows, never at an end or two together.
pub fn menu_groups<'a, M: 'a>(groups: Vec<Vec<Element<'a, M>>>) -> iced::widget::Column<'a, M> {
    column(super::context_menu::grouped(groups, divider))
}

/// The Rename card's controls beside the field are [`NAME_ACTION_HEIGHT`] tall.
pub const NAME_ACTION_HEIGHT: f32 = 28.0;
/// The name field's padding: 6 above and below a 13 pt line (16.9 pt) makes
/// it at least 28 points tall; 8 at the sides puts its text on the same edge
/// as the rows of the file name menu beneath it.
pub const NAME_FIELD_PADDING: [f32; 2] = [6.0, 8.0];

/// Whether the Rename button can be pressed for `draft`: not while the name
/// is empty or still the file's current name.
pub fn name_can_rename(draft: &str, current: &str) -> bool {
    !draft.trim().is_empty()
        && !matches!(
            crate::rename::validate_name(draft, current),
            Ok(crate::rename::NameChoice::Unchanged)
        )
}

/// Focuses the Rename field and selects the name before its extension.
pub fn focus_name_stem<T: Send + 'static>(id: iced::widget::Id, name: &str) -> iced::Task<T> {
    use unicode_segmentation::UnicodeSegmentation;
    let end = name[..crate::rename::stem_end_bytes(name)]
        .graphemes(true)
        .count();
    iced::widget::operation::focus(id.clone())
        .chain(iced::widget::operation::select_range(id, 0, end))
}

/// What sits beside the Rename field.
pub enum NameLeft<M> {
    /// "Show in Finder" as a button the field's height and shape; hovering
    /// it names the folder.
    Reveal(M),
    /// A status while the file is being saved or renamed.
    Status(String),
}

/// Beside the Rename field: "Show in Finder" (or a status), 28 points tall.
pub fn name_side<'a, M: Clone + 'a>(path: &std::path::Path, left: NameLeft<M>) -> Element<'a, M> {
    match left {
        NameLeft::Reveal(message) => {
            let reveal = button(
                container(text(crate::fl!("reading-reveal-file")).size(12))
                    .height(Fill)
                    .align_y(Center),
            )
            .height(NAME_ACTION_HEIGHT)
            .padding([0, 10])
            .on_press(message)
            .style(|t, status| button::Style {
                background: Some(
                    if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                        bar::tool_sel_fill(t)
                    } else {
                        bar::field(t)
                    }
                    .into(),
                ),
                text_color: bar::title(t),
                border: iced::border::rounded(7),
                ..Default::default()
            });
            let (short, full) = crate::rename::folder_labels(path);
            let place = if full.is_empty() { short } else { full };
            if place.is_empty() {
                reveal.into()
            } else {
                bar::hover(reveal, crate::fl!("rename-in-folder", folder = place))
            }
        }
        NameLeft::Status(status) => container(
            text(status)
                .size(12)
                .wrapping(text::Wrapping::None)
                .style(|t| text::Style {
                    color: Some(bar::paper_hint(t)),
                }),
        )
        .height(NAME_ACTION_HEIGHT)
        .padding([0, 7])
        .align_y(Center)
        .into(),
    }
}

/// Rename, inside the name field once the name has changed (Return works too).
pub fn name_confirm<'a, M: Clone + 'a>(rename: M) -> Element<'a, M> {
    button(
        container(
            text(crate::fl!("reading-rename-confirm"))
                .size(11.5)
                .wrapping(text::Wrapping::None)
                .font(iced::Font {
                    weight: iced::font::Weight::Medium,
                    ..crate::ui::font::TEXT
                }),
        )
        .height(Fill)
        .align_y(Center),
    )
    .height(20)
    .padding([0, 7])
    .on_press(rename)
    .style(|t, status| button::Style {
        background: Some(bar::cta_fill(t, status).into()),
        text_color: bar::cta_ink(t),
        border: iced::border::rounded(5),
        ..Default::default()
    })
    .into()
}

pub fn divider<'a, M: 'a>() -> Element<'a, M> {
    container(
        container(space().width(Fill).height(1))
            .style(|t| container::Style::default().background(content_rule(t))),
    )
    .padding([3, 0])
    .into()
}

pub fn segment<'a, M: Clone + 'a>(
    content: impl Into<Element<'a, M>>,
    chosen: bool,
    message: M,
) -> Element<'a, M> {
    button(container(content).center_x(Fill))
        .padding([5, 1])
        .on_press(message)
        .style(move |t, status| bar::segment_style(t, status, chosen))
        .into()
}

pub fn commit_on_outside<'a, M: Clone + 'a>(
    input: Element<'a, M>,
    commit: M,
    cancel: M,
) -> Element<'a, M> {
    use iced::keyboard::{self, Key, key::Named};
    use iced::{Event, mouse};
    Element::new(
        crate::ui::bound::Bound::new((), input).observe(move |event, cursor, bounds| match event {
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(Named::Escape),
                ..
            }) => Some((cancel.clone(), true)),
            Event::Mouse(mouse::Event::ButtonPressed(_)) if !cursor.is_over(bounds) => {
                Some((commit.clone(), false))
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(Named::Tab),
                ..
            })
            | Event::Window(iced::window::Event::Unfocused) => Some((commit.clone(), false)),
            _ => None,
        }),
    )
}

/// Captures right-click and macOS Control-click directly on a specific target
/// item so its stable identity and click position are published together.
pub fn on_context<'a, M: Clone + 'a>(
    content: Element<'a, M>,
    open: impl Fn(iced::Point) -> M + 'a,
) -> Element<'a, M> {
    super::popover::context_anchor(content, open, true)
}

/// Anchors a context menu popover over `content` without intercepting clicks
/// itself (used when individual children open the menu with `on_context`).
pub fn context_overlay<'a, M: Clone + 'a>(
    content: Element<'a, M>,
    point: Option<iced::Point>,
    menu: impl FnOnce() -> Element<'a, M>,
    dismiss: M,
) -> Element<'a, M> {
    context_overlay_escape(content, point, menu, dismiss.clone(), dismiss)
}

/// A [`context_overlay`] that reports a close by Escape with `on_escape`,
/// so the window can tell that Escape was already used.
pub fn context_overlay_escape<'a, M: Clone + 'a>(
    content: Element<'a, M>,
    point: Option<iced::Point>,
    menu: impl FnOnce() -> Element<'a, M>,
    dismiss: M,
    on_escape: M,
) -> Element<'a, M> {
    super::popover::anchored_popover_escape(
        content,
        point.map(|_| menu()),
        super::popover::Placement::Context(point.unwrap_or(iced::Point::ORIGIN)),
        true,
        dismiss,
        on_escape,
    )
}

/// One row of a [`context_menu`].
pub enum ContextRow<M> {
    Item {
        icon: Icon,
        label: String,
        /// The live shortcut, or nothing.
        hint: String,
        /// `None` shows the row greyed out.
        message: Option<M>,
    },
    Divider,
}

/// The Cove right-click menu the readers draw, for the app's own surfaces:
/// the Start screen's files and the tab row. It opens at
/// `point`, in window points, over `content`, `width` points wide.
pub fn context_menu<'a, M: Clone + 'a>(
    content: Element<'a, M>,
    point: Option<iced::Point>,
    rows: impl FnOnce() -> Vec<ContextRow<M>>,
    width: f32,
    dismiss: M,
) -> Element<'a, M> {
    context_menu_escape(content, point, rows, width, dismiss.clone(), dismiss)
}

/// A [`context_menu`] that reports a close by Escape with `on_escape`.
pub fn context_menu_escape<'a, M: Clone + 'a>(
    content: Element<'a, M>,
    point: Option<iced::Point>,
    rows: impl FnOnce() -> Vec<ContextRow<M>>,
    width: f32,
    dismiss: M,
    on_escape: M,
) -> Element<'a, M> {
    context_overlay_escape(
        content,
        point,
        move || {
            let mut menu = column![];
            for row in rows() {
                menu = menu.push(match row {
                    ContextRow::Item {
                        icon,
                        label,
                        hint,
                        message,
                    } => menu_row(icon, label, &hint, message),
                    ContextRow::Divider => divider(),
                });
            }
            menu_width(menu, width)
        },
        dismiss,
        on_escape,
    )
}

/// Open a menu at the click's window coordinates, independently of the
/// image or text's scroll offset. Children may refine its contents.
pub fn with_context<'a, M: Clone + 'a>(
    content: Element<'a, M>,
    point: Option<iced::Point>,
    menu: impl FnOnce() -> Element<'a, M>,
    context: impl Fn(Option<iced::Point>) -> M + 'a,
) -> Element<'a, M> {
    let dismiss = context(None);
    let anchor = super::popover::context_anchor(content, move |at| context(Some(at)), false);
    context_overlay(anchor, point, menu, dismiss)
}

/// The room an information panel keeps on each side of its content.
pub const SHEET_PAD: f32 = bar::PANEL_HEADER[3];

/// The Inspector of every format: a title row with its close button over
/// scrolling content, in the chrome colour, with a left edge that drags to
/// resize it. It sits below the reading bar, beside the page.
pub fn sheet<'a, M: Clone + 'a>(
    title: String,
    content: Element<'a, M>,
    width: f32,
    close: M,
    resize: impl Fn(crate::ui::resize::Drag) -> M + 'a,
) -> Element<'a, M> {
    let close = bar::hover(
        button(
            container(bar::sf_symbol(
                "xmark",
                Icon::Close,
                12.0,
                14,
                false,
                bar::SymbolTint::Ink,
            ))
            .center(bar::PANEL_BUTTON),
        )
        .padding(0)
        .on_press(close)
        .style(|t, status| bar::menu_row_style(t, status, false)),
        crate::fl!("common-close"),
    );
    let [top, right, bottom, left] = bar::PANEL_HEADER;
    let header = row![bar::panel_title(title), space().width(Fill), close]
        .align_y(Center)
        .padding(iced::Padding {
            top,
            right,
            bottom,
            left,
        });
    let content = container(content).padding(iced::Padding::new(SHEET_PAD).top(4));
    let content = reading_scroll::decorate(
        reading_scroll::scroll(content, Kind::Sidebar).height(Fill),
        Kind::Sidebar,
    );
    crate::ui::resize::on_left_edge(
        container(column![header, content])
            .width(width)
            .height(Fill)
            .style(style::chrome),
        resize,
    )
}

pub fn grouped_number(value: impl ToString) -> String {
    let digits = value.to_string();
    let mut grouped = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

#[cfg(test)]
mod premium_c_tests {
    use super::*;

    /// A disabled menu row's shortcut hint takes the disabled colour its
    /// label has; an enabled one keeps the readable hint colour.
    #[test]
    fn disabled_rows_dim_their_shortcut_hint() {
        for dark in [false, true] {
            let theme =
                crate::ui::scheme::theme("Cove".into(), crate::ui::scheme::COVE_SEED, dark, true);
            assert_eq!(row_hint(&theme, true), menu_hint(&theme));
            let disabled = bar::menu_row_style(&theme, button::Status::Disabled, false).text_color;
            assert_eq!(row_hint(&theme, false), disabled);
        }
    }

    /// Markdown's text-size buttons write their default shortcuts as ⌘+
    /// and ⌘−, like the zoom buttons and Cove's Tips, not as ⌘= and ⌘-.
    #[test]
    fn text_size_hints_write_plus_and_minus() {
        use crate::shortcuts::Action;
        assert_eq!(
            zoom_hint(crate::fl!("reading-larger-text"), Action::ZoomIn),
            format!("{}  ⌘+", crate::fl!("reading-larger-text"))
        );
        assert_eq!(
            zoom_hint(crate::fl!("reading-smaller-text"), Action::ZoomOut),
            format!("{}  ⌘\u{2212}", crate::fl!("reading-smaller-text"))
        );
    }
}
