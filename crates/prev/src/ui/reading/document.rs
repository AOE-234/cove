//! The reading chrome shared by Markdown, photographs and SVG.

use iced::widget::{
    Row, button, column, container, mouse_area, row, scrollable, space, stack, text,
};
use iced::{Center, Color, Element, Fill, Length, Theme};

use super::{self as bar, BarScale, Glyph};
use crate::ui::{Icon, style};

pub const HEIGHT: f32 = 54.;
#[cfg(target_os = "macos")]
pub const TRAFFIC_LIGHT_ROOM: f32 = crate::title_bar_macos::BUTTONS_END;
#[cfg(not(target_os = "macos"))]
pub const TRAFFIC_LIGHT_ROOM: f32 = 4.;
pub const LEADING: f32 = 44.;
pub const PITCH: f32 = 42.;
pub const END: f32 = 10.;
pub const NAME_GAP: f32 = 16.;
pub const NAME_FIRST: f32 = 100.;
pub const SCALE: BarScale = BarScale::Windowed;

pub(crate) fn bar<'a, M: Clone + 'a>(
    controls: Row<'a, M>,
    drag: Option<M>,
    scrolled: bool,
) -> Element<'a, M> {
    let surface = mouse_area(space().width(Fill).height(Fill));
    let surface = match drag {
        Some(message) => surface.on_press(message),
        None => surface,
    };
    let surface = container(surface)
        .padding(iced::Padding::default().top(5).left(5).right(5))
        .width(Fill)
        .height(Fill);
    let controls = container(controls.push(space().width(END)).align_y(Center))
        .width(Fill)
        .height(Fill)
        .align_y(Center);
    let mut bar = stack![surface, controls].width(Fill).height(HEIGHT);
    if scrolled {
        let hairline = container(space().width(Fill).height(1.))
            .style(|theme| container::Style::default().background(bar::scrolled_edge(theme, 1.)));
        bar = bar.push(container(hairline).width(Fill).align_bottom(HEIGHT));
    }
    container(bar).style(bar::paper).into()
}

pub fn leading<'a, M: Clone + 'a>(
    control: Option<Element<'a, M>>,
    split: Option<Element<'a, M>>,
) -> Row<'a, M> {
    let row = row![space().width(TRAFFIC_LIGHT_ROOM)];
    let row = row.extend(split);
    let row = if let Some(control) = control {
        row.push(control)
    } else {
        row
    };
    row.push(space().width(8))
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

/// The reader, wish #145: "please make sure all versions and everything is equally
/// spaced". The clear spaces along the bar are equal, ink to ink. `margins`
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

/// Wish #187, the reader, 10 Dec: "also with wide enough normal windows give me
/// zoom in and out on the left side of title and search bar please centered
/// good space." Zoom Out and Zoom In appear just before the name only while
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
    match crate::shortcuts::label(action) {
        Some(key) if action == Action::ZoomIn && key.ends_with('=') => {
            format!("{name}  {}+", &key[..key.len() - 1])
        }
        // A true minus sign, as macOS menus and Cove's Tips write it.
        Some(key) if action == Action::ZoomOut && key.ends_with('-') => {
            format!("{name}  {}\u{2212}", &key[..key.len() - 1])
        }
        Some(key) => format!("{name}  {key}"),
        None => name,
    }
}

/// The Zoom Out and Zoom In tools of wish #187.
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
#[cfg(target_os = "macos")]
pub const WINDOW_BUTTONS_INK: f32 = 79.;
#[cfg(not(target_os = "macos"))]
pub const WINDOW_BUTTONS_INK: f32 = 0.;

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
    // Drawn as measured: with kerning (wish #145).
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
    #[cfg(target_os = "macos")]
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

pub fn menu<'a, M: Clone + 'a>(content: iced::widget::Column<'a, M>) -> Element<'a, M> {
    menu_width(content, super::popover::MORE_WIDTH)
}

pub(super) fn menu_width<'a, M: Clone + 'a>(
    content: iced::widget::Column<'a, M>,
    width: f32,
) -> Element<'a, M> {
    menu_padded(content, width, 9.)
}

pub(crate) fn menu_padded<'a, M: Clone + 'a>(
    content: iced::widget::Column<'a, M>,
    width: f32,
    inset: f32,
) -> Element<'a, M> {
    let scroll = scrollable(container(content.width(Fill)).padding(inset))
        .direction(iced::widget::scrollable::Direction::Vertical(
            iced::widget::scrollable::Scrollbar::new()
                .width(3)
                .scroller_width(3)
                .margin(3),
        ))
        .height(Length::Shrink)
        .width(Fill)
        .style(|theme, status| {
            let mut st = style::scrollbar(theme, status);
            #[cfg(target_os = "macos")]
            crate::pdf::window::reading_scroll::transparent(&mut st);
            st
        });
    #[cfg(target_os = "macos")]
    let body: Element<'a, M> = crate::pdf::window::reading_scroll::decorate(
        scroll,
        crate::pdf::window::reading_scroll::Kind::Menu,
    );
    #[cfg(not(target_os = "macos"))]
    let body: Element<'a, M> = scroll.into();
    container(body).width(width).style(bar::menu_surface).into()
}

pub fn menu_label<'a, M: 'a>(label: String) -> Element<'a, M> {
    container(text(label).size(bar::MENU_HEADING_SIZE).style(|t| text::Style {
        color: Some(menu_hint(t)),
    }))
    .padding(iced::Padding::default().left(2).bottom(2))
    .into()
}

/// The SF Symbol the PDF and Markdown bars draw for the Assistant, so the
/// one feature has one picture wherever it is offered.
pub const ASSISTANT_SYMBOL: &str = "questionmark.bubble";

/// A More-menu row's 15-point icon. The Assistant uses the bars' symbol
/// rather than the Material robot, which Photo and SVG used to show.
fn menu_icon<'a, M: 'a>(icon: Icon) -> Element<'a, M> {
    if icon == Icon::SmartToy {
        return bar::sf_symbol(
            ASSISTANT_SYMBOL,
            icon,
            13.,
            15,
            false,
            bar::SymbolTint::Ink,
        );
    }
    crate::ui::icon(icon, 15.).into()
}

pub fn menu_row<'a, M: Clone + 'a>(
    icon: Icon,
    label: impl Into<String>,
    hint: &str,
    message: Option<M>,
) -> Element<'a, M> {
    let icon = container(menu_icon(icon)).width(15).center_x(15);
    let enabled = message.is_some();
    button(
        row![
            icon,
            text(label.into()).size(12).wrapping(text::Wrapping::None),
            space().width(Fill),
            text(hint.to_owned()).size(bar::MENU_SHORTCUT_SIZE).style(move |t| text::Style {
                color: Some(row_hint(t, enabled))
            }),
        ]
        .spacing(7)
        .height(Fill)
        .align_y(Center),
    )
    .height(26)
    .width(Fill)
    .padding([0, 7])
    .on_press_maybe(message)
    .style(|t, status| bar::menu_row_style(t, status, false))
    .into()
}

/// The Rename card's title size; the action row's controls are
/// [`NAME_ACTION_HEIGHT`] tall.
pub const NAME_TITLE_SIZE: f32 = 13.0;
pub const NAME_ACTION_HEIGHT: f32 = 28.0;
/// The name field's padding: 6 above and below a 13 pt line (16.9 pt) makes
/// it at least 28 points tall.
pub const NAME_FIELD_PADDING: [f32; 2] = [6.0, 7.0];

/// "Rename File", in 13 pt semibold at the top of the Rename card.
pub fn name_title<'a, M: 'a>() -> Element<'a, M> {
    text(crate::fl!("rename-title"))
        .size(NAME_TITLE_SIZE)
        .font(bar::name_font())
        .wrapping(text::Wrapping::None)
        .style(|t| text::Style {
            color: Some(bar::title(t)),
        })
        .into()
}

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

/// What the left of the Rename card's action row shows.
pub enum NameLeft<M> {
    /// "Show in Finder" as a quiet text action; hovering it names the folder.
    Reveal(M),
    /// A status while the file is being saved or renamed.
    Status(String),
}

/// The Rename card's last row: "Show in Finder" (or a status) on the left
/// and the default Rename button on the right, both 28 points tall.
pub fn name_actions<'a, M: Clone + 'a>(
    path: &std::path::Path,
    left: NameLeft<M>,
    rename: Option<M>,
) -> Element<'a, M> {
    let left: Element<'a, M> = match left {
        NameLeft::Reveal(message) => {
            let reveal = button(
                container(text(crate::fl!("reading-reveal-file")).size(12))
                    .height(Fill)
                    .align_y(Center),
            )
            .height(NAME_ACTION_HEIGHT)
            .padding([0, 7])
            .on_press(message)
            .style(|t, status| bar::menu_row_style(t, status, false));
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
    };
    let enabled = rename.is_some();
    let rename = button(
        container(text(crate::fl!("reading-rename-confirm")).size(13).font(iced::Font {
            weight: iced::font::Weight::Medium,
            ..crate::ui::font::TEXT
        }))
        .height(Fill)
        .align_y(Center),
    )
    .height(NAME_ACTION_HEIGHT)
    .padding([0, 14])
    .on_press_maybe(rename)
    .style(move |t, status| {
        // Until the name changes the button is a quiet neutral, not a
        // faded accent that could pass for an active one in dark mode.
        let (background, text_color) = if enabled {
            (bar::cta_fill(t, status), bar::cta_ink(t))
        } else {
            (bar::hover_fill(t), bar::disabled_ink(t))
        };
        button::Style {
            background: Some(background.into()),
            text_color,
            border: iced::border::rounded(7),
            ..Default::default()
        }
    });
    row![left, space().width(Fill), rename]
        .align_y(Center)
        .spacing(8)
        .into()
}

/// The Rename popover shared by Markdown, Photo and SVG, in the same layout
/// as PDF's: the title, the name field (Return renames, Escape cancels),
/// then "Show in Finder" and the Rename button.
pub fn name_popover_card<'a, M: Clone + 'a>(
    path: &std::path::Path,
    input_id: iced::widget::Id,
    draft: &str,
    saving: bool,
    on_input: impl Fn(String) -> M + 'a,
    on_submit: M,
    on_reveal: M,
) -> Element<'a, M> {
    use iced::widget::text_input;
    let current = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let mut input = text_input(&crate::fl!("reading-rename-file"), draft)
        .id(input_id)
        .size(13)
        .padding(NAME_FIELD_PADDING)
        .width(Fill)
        .style(move |t: &Theme, status| {
            let mut s = bar::search_input_style(t, status);
            let dark = t.extended_palette().is_dark;
            s.background = bar::field(t).into();
            s.selection = Color {
                a: if dark { 0.34 } else { 0.24 },
                ..bar::accent(t)
            };
            s.border = iced::border::rounded(6)
                .width(1)
                .color(bar::name_field_border(t, !saving));
            if saving {
                s.value = Color {
                    a: 0.65,
                    ..bar::title(t)
                };
            }
            s
        });
    if !saving {
        input = input.on_input(on_input).on_submit(on_submit.clone());
    }
    let actions = if saving {
        name_actions(path, NameLeft::Status(crate::fl!("rename-renaming")), None)
    } else {
        name_actions(
            path,
            NameLeft::Reveal(on_reveal),
            name_can_rename(draft, current).then_some(on_submit),
        )
    };
    container(
        column![name_title(), input, actions]
            .spacing(bar::NAME_POPOVER_GAP)
            .width(Fill),
    )
    .padding(bar::NAME_POPOVER_PADDING)
    .width(Fill)
    .style(bar::menu_surface)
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

struct ContextAnchor<'a, M> {
    content: Element<'a, M>,
    open: Box<dyn Fn(iced::Point) -> M + 'a>,
    capture_right: bool,
}

impl<M> iced::advanced::Widget<M, Theme, iced::Renderer> for ContextAnchor<'_, M> {
    fn tag(&self) -> iced::advanced::widget::tree::Tag {
        iced::advanced::widget::tree::Tag::of::<iced::keyboard::Modifiers>()
    }
    fn state(&self) -> iced::advanced::widget::tree::State {
        iced::advanced::widget::tree::State::new(iced::keyboard::Modifiers::empty())
    }
    fn children(&self) -> Vec<iced::advanced::widget::Tree> {
        vec![iced::advanced::widget::Tree::new(&self.content)]
    }
    fn diff(&self, tree: &mut iced::advanced::widget::Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }
    fn size(&self) -> iced::Size<iced::Length> {
        self.content.as_widget().size()
    }
    fn size_hint(&self) -> iced::Size<iced::Length> {
        self.content.as_widget().size_hint()
    }
    fn layout(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        renderer: &iced::Renderer,
        limits: &iced::advanced::layout::Limits,
    ) -> iced::advanced::layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }
    fn draw(
        &self,
        tree: &iced::advanced::widget::Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &iced::advanced::renderer::Style,
        layout: iced::advanced::Layout<'_>,
        cursor: iced::mouse::Cursor,
        viewport: &iced::Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }
    fn operate(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        layout: iced::advanced::Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn iced::advanced::widget::Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }
    fn update(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        event: &iced::Event,
        layout: iced::advanced::Layout<'_>,
        cursor: iced::mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn iced::advanced::Clipboard,
        shell: &mut iced::advanced::Shell<'_, M>,
        viewport: &iced::Rectangle,
    ) {
        use iced::{Event, keyboard, mouse};
        let modifiers = tree.state.downcast_mut::<keyboard::Modifiers>();
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(next)) => *modifiers = *next,
            Event::Window(iced::window::Event::Unfocused) => {
                *modifiers = keyboard::Modifiers::empty();
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) => {
                if let Some(at) = cursor.position_over(layout.bounds()) {
                    shell.publish((self.open)(at));
                    if self.capture_right {
                        shell.capture_event();
                        return;
                    }
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                if cfg!(target_os = "macos") && modifiers.control() =>
            {
                if let Some(at) = cursor.position_over(layout.bounds()) {
                    shell.publish((self.open)(at));
                    shell.capture_event();
                    return;
                }
            }
            _ => {}
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }
    fn mouse_interaction(
        &self,
        tree: &iced::advanced::widget::Tree,
        layout: iced::advanced::Layout<'_>,
        cursor: iced::mouse::Cursor,
        viewport: &iced::Rectangle,
        renderer: &iced::Renderer,
    ) -> iced::mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }
    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut iced::advanced::widget::Tree,
        layout: iced::advanced::Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &iced::Rectangle,
        translation: iced::Vector,
    ) -> Option<iced::advanced::overlay::Element<'b, M, Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

/// Captures right-click and macOS Control-click directly on a specific target
/// item so its stable identity and click position are published together.
pub fn on_context<'a, M: Clone + 'a>(
    content: Element<'a, M>,
    open: impl Fn(iced::Point) -> M + 'a,
) -> Element<'a, M> {
    Element::new(ContextAnchor {
        content,
        open: Box::new(open),
        capture_right: true,
    })
}

/// Anchors a context menu popover over `content` without intercepting clicks
/// itself (used when individual children open the menu with `on_context`).
pub fn context_overlay<'a, M: Clone + 'a>(
    content: Element<'a, M>,
    point: Option<iced::Point>,
    menu: impl FnOnce() -> Element<'a, M>,
    dismiss: M,
) -> Element<'a, M> {
    super::popover::anchored_popover(
        content,
        point.map(|_| menu()),
        super::popover::Placement::Context(point.unwrap_or(iced::Point::ORIGIN)),
        true,
        dismiss,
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
/// the Start screen's files and the tab row (wish #281). It opens at
/// `point`, in window points, over `content`, `width` points wide.
pub fn context_menu<'a, M: Clone + 'a>(
    content: Element<'a, M>,
    point: Option<iced::Point>,
    rows: impl FnOnce() -> Vec<ContextRow<M>>,
    width: f32,
    dismiss: M,
) -> Element<'a, M> {
    context_overlay(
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
    let anchor = Element::new(ContextAnchor {
        content,
        open: Box::new(move |at| context(Some(at))),
        capture_right: false,
    });
    context_overlay(anchor, point, menu, dismiss)
}

pub fn sheet<'a, M: Clone + 'a>(
    title: String,
    content: Element<'a, M>,
    width: f32,
    close: M,
    resize: impl Fn(crate::ui::resize::Drag) -> M + 'a,
) -> Element<'a, M> {
    let close = bar::hover(
        button(crate::ui::icon(Icon::Close, 16))
            .padding(5)
            .on_press(close)
            .style(|t, status| bar::menu_row_style(t, status, false)),
        crate::fl!("common-close"),
    );
    let header = row![
        text(title).size(15).font(bar::name_font()),
        space().width(Fill),
        close,
    ]
    .align_y(Center)
    .padding([8, 12]);
    let scroll = scrollable(container(content).padding([4, 12]))
        .direction(iced::widget::scrollable::Direction::Vertical(
            iced::widget::scrollable::Scrollbar::new()
                .width(3)
                .scroller_width(3)
                .margin(3),
        ))
        .height(Fill)
        .style(|theme, status| {
            let mut st = style::scrollbar(theme, status);
            #[cfg(target_os = "macos")]
            crate::pdf::window::reading_scroll::transparent(&mut st);
            st
        });
    #[cfg(target_os = "macos")]
    let content: Element<'a, M> = crate::pdf::window::reading_scroll::decorate(
        scroll,
        crate::pdf::window::reading_scroll::Kind::Menu,
    );
    #[cfg(not(target_os = "macos"))]
    let content: Element<'a, M> = scroll.into();
    crate::ui::resize::on_left_edge(
        container(column![header, content])
            .width(width)
            .height(Fill)
            .style(|t| {
                container::Style::default()
                    .background(bar::menu_fill(t))
                    .color(bar::ink(t))
            }),
        resize,
    )
}

pub fn fact<'a, M: 'a>(label: String, value: String) -> Element<'a, M> {
    row![
        text(label).size(11).width(104).style(|t| text::Style {
            color: Some(menu_hint(t))
        }),
        text(value).size(12).wrapping(text::Wrapping::WordOrGlyph),
    ]
    .spacing(8)
    .into()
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
            let theme = crate::ui::scheme::theme("Cove".into(), crate::ui::scheme::COVE_SEED, dark, true);
            assert_eq!(row_hint(&theme, true), menu_hint(&theme));
            let disabled = bar::menu_row_style(&theme, button::Status::Disabled, false).text_color;
            assert_eq!(row_hint(&theme, false), disabled);
        }
    }
}
