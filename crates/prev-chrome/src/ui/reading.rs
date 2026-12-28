//! The paper colours and Retina artwork from the locked Mac reading bar.
pub mod actions;
pub mod cards;
pub mod context_menu;
pub mod folder;
pub mod frame;
pub mod laser;
pub mod modal;
pub mod more;
pub mod paper;
pub mod reading_scroll;
pub mod rename;
pub mod results;
pub mod search;
pub mod search_pill;
pub mod shell;
pub mod versions;
pub use paper::PaperMode;
pub mod cascade;
mod choice_menu;
pub use choice_menu::choice_menu;
pub mod controls;
pub mod document;
pub mod split;
pub use document::{ASSISTANT_SYMBOL, ContextRow, context_menu, context_menu_escape, measure};
mod glyphs;
mod metrics;
pub mod open_menu;
mod palette;
pub mod pill;
pub mod popover;
pub mod shade;
pub mod sharpen;
pub mod switch;
pub mod symbols_macos;
mod tile;

pub use glyphs::*;
pub use metrics::*;
pub use palette::*;

use std::cell::RefCell;
use std::collections::HashMap;
use tile::Tile;

use iced::advanced::graphics::text::{Version, font_system};
use iced::advanced::image::{Image, Renderer as _};
use iced::advanced::{Layout, Widget, layout, renderer, widget::Tree};
use iced::widget::{button, container, image::Handle, text, text_input, tooltip};
use iced::{Color, Element, Length, Rectangle, Size, Theme, mouse};

/// Whether the left button is down at this moment, which can be ahead of the
/// events: it already reads up at the move the Mac sends with a release. To end
/// a stroke, ask `scroll_touch::button_down` instead. In headless/unit/bin
/// tests no `NSApplication` event loop is running, so we return true to let
/// synthetic press/drag sequences run cleanly, or what [`BUTTON_DOWN`] says.
pub fn left_mouse_button_down() -> bool {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(down) = BUTTON_DOWN.get() {
        return down;
    }
    let running = objc2::MainThreadMarker::new()
        .is_some_and(|mtm| objc2_app_kit::NSApplication::sharedApplication(mtm).isRunning());
    !running || (objc2_app_kit::NSEvent::pressedMouseButtons() & 1) != 0
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// The left button's state for this test's window, when set.
    pub static BUTTON_DOWN: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Roboto Flex at weight 600, cut from the bundled variable font, so the
/// reading bar's file name is drawn semibold rather than at the nearest
/// registered weight.
pub const NAME_FONT_FILE: &[u8] = include_bytes!("../../assets/fonts/RobotoFlexSemibold.ttf");

/// The interface fonts plus the file name's semibold face.
pub fn fonts() -> impl Iterator<Item = std::borrow::Cow<'static, [u8]>> {
    crate::ui::font::files().chain([std::borrow::Cow::Borrowed(NAME_FONT_FILE)])
}

/// Popover and menu text (More, Laser Options, Open and similar menus):
/// section headings and shortcut hints 11 pt, compact option labels 12 pt.
pub const MENU_HEADING_SIZE: f32 = 11.0;
pub const MENU_SHORTCUT_SIZE: f32 = 11.0;
pub const MENU_OPTION_SIZE: f32 = 12.0;

/// How far hover help sits from its control, in points, as drawn.
pub const TIP_GAP: f32 = 6.0;
/// The tooltip widget keeps this margin around its card (also its distance
/// from the window's edges) and adds it to the gap, so the gap it is given
/// is `TIP_GAP - TIP_MARGIN`.
const TIP_MARGIN: f32 = 5.0;
/// How long the pointer rests on a control before its help appears.
pub const TIP_DELAY: std::time::Duration = std::time::Duration::from_millis(500);

/// Hover help with Cove’s standard type and padding.
pub fn tip_card<'a, M: 'a>(label: impl text::IntoFragment<'a>) -> Element<'a, M> {
    tip_body(label).style(crate::ui::style::tooltip).into()
}

fn tip_body<'a, M: 'a>(label: impl text::IntoFragment<'a>) -> iced::widget::Container<'a, M> {
    container(
        crate::ui::font::styled(label, crate::ui::Type::BodySmall)
            .wrapping(text::Wrapping::WordOrGlyph),
    )
    .padding([4, 8])
}

#[allow(clippy::disallowed_methods, reason = "Cove's hover help")]
fn build_tip<'a, M: 'a>(
    control: impl Into<Element<'a, M>>,
    card: impl Into<Element<'a, M>>,
    position: tooltip::Position,
    extra_gap: f32,
) -> Element<'a, M> {
    if crate::ui::component::tooltips_suppressed() {
        return control.into();
    }
    tooltip(control, card, position)
        .padding(TIP_MARGIN)
        .gap(TIP_GAP - TIP_MARGIN + extra_gap)
        .delay(TIP_DELAY)
        .into()
}

/// Hover help on `control` at `position`, used alike by the reading bar,
/// the text-selection pill and Start.
pub fn tip_at<'a, M: 'a>(
    control: impl Into<Element<'a, M>>,
    label: impl text::IntoFragment<'a>,
    position: tooltip::Position,
) -> Element<'a, M> {
    build_tip(control, tip_card(label), position, 0.)
}

/// How strongly the quieter second line of a hover card shows: the card's
/// own text colour at this opacity, which keeps it above 4.5:1 on the
/// card in light and dark alike.
pub const TIP_HINT_ALPHA: f32 = 0.7;

/// The colour of a hover card's quieter second line.
pub fn tip_hint(theme: &Theme) -> Color {
    crate::ui::style::tooltip_colors(&crate::ui::Scheme::of(theme))
        .1
        .scale_alpha(TIP_HINT_ALPHA)
}

/// The hover card with a second, quieter line under its label, as a tab
/// shows its full name and what dragging it does.
pub fn tip_card_with_hint<'a, M: 'a>(
    label: impl text::IntoFragment<'a>,
    hint: impl text::IntoFragment<'a>,
) -> Element<'a, M> {
    container(
        iced::widget::column![
            crate::ui::font::styled(label, crate::ui::Type::BodySmall)
                .wrapping(text::Wrapping::WordOrGlyph),
            crate::ui::font::styled(hint, crate::ui::Type::BodySmall).style(|theme| {
                iced::widget::text::Style {
                    color: Some(tip_hint(theme)),
                }
            }),
        ]
        .spacing(2),
    )
    .max_width(FILE_CARD_WIDTH)
    .padding([4, 8])
    .style(crate::ui::style::tooltip)
    .into()
}

/// Hover help below `control` in that two-line card.
pub fn hover_with_hint<'a, M: 'a>(
    control: impl Into<Element<'a, M>>,
    label: impl text::IntoFragment<'a>,
    hint: impl text::IntoFragment<'a>,
) -> Element<'a, M> {
    build_tip(
        control,
        tip_card_with_hint(label, hint),
        tooltip::Position::Bottom,
        0.,
    )
}

/// Hover help below `control`.
pub fn hover<'a, M: 'a>(
    control: impl Into<Element<'a, M>>,
    label: impl text::IntoFragment<'a>,
) -> Element<'a, M> {
    tip_at(control, label, tooltip::Position::Bottom)
}

const FILE_CARD_WIDTH: f32 = 356.;

/// The PDF title and its page field are separate click targets. Leave
/// the field visible when the pointer rests on the name above it.
pub fn title_hover<'a, M: 'a>(
    control: impl Into<Element<'a, M>>,
    name: String,
    subtitle_height: f32,
) -> Element<'a, M> {
    let card = container(tip_card(name)).max_width(FILE_CARD_WIDTH);
    build_tip(control, card, tooltip::Position::Bottom, subtitle_height)
}

#[derive(Clone, Copy)]
pub enum FilePlacement {
    Below,
    Beside,
    Menu,
    Submenu,
}

/// Expand a file label on the same paper as its menu. This is also used
/// inside active menus, where background controls' help is suppressed.
pub fn file_reveal<'a, M: 'a>(
    control: impl Into<Element<'a, M>>,
    name: String,
    detail: Option<String>,
    placement: FilePlacement,
) -> Element<'a, M> {
    let filename = text(name)
        .size(12.5)
        .font(iced::Font {
            weight: iced::font::Weight::Medium,
            ..crate::ui::font::TEXT
        })
        .shaping(text::Shaping::Advanced)
        .wrapping(text::Wrapping::WordOrGlyph)
        .style(|t| text::Style {
            color: Some(title(t)),
        });
    let mut lines = iced::widget::column![filename].spacing(3);
    if let Some(detail) = detail.filter(|s| !s.is_empty()) {
        lines = lines.push(
            text(detail)
                .size(12)
                .font(crate::ui::font::TEXT)
                .shaping(text::Shaping::Advanced)
                .wrapping(text::Wrapping::WordOrGlyph)
                .style(|t| text::Style {
                    color: Some(paper_hint(t)),
                }),
        );
    }
    let card = container(lines)
        .max_width(FILE_CARD_WIDTH)
        .padding([7, 10])
        .style(|t| {
            let mut style = menu_surface(t);
            style.border.radius = 8.0.into();
            style
        });
    popover::file_card(control, card, placement)
}

/// A recent file's hover card, on the warm hover-help paper
///: its full name, then where it lives as Finder's path bar
/// reads, then a quiet note when it can no longer be found.
pub fn recent_reveal<'a, M: 'a>(
    control: impl Into<Element<'a, M>>,
    name: String,
    path: &std::path::Path,
    placement: FilePlacement,
) -> Element<'a, M> {
    let path = path.to_owned();
    // Built only once it shows, so a list of files asks the disk about the
    // one pointed at and no other.
    let card = iced::widget::responsive(move |_| recent_card(name.clone(), &path))
        .width(iced::Shrink)
        .height(iced::Shrink);
    popover::file_card(control, card, placement)
}

fn recent_card<'a, M: 'a>(name: String, path: &std::path::Path) -> Element<'a, M> {
    let (location, missing) = open_menu::recent_detail(path);
    let quiet = |line: String, glyph: crate::ui::Icon| {
        iced::widget::row![
            container(
                crate::ui::icon::icon(glyph, 12).style(|t: &Theme| text::Style {
                    color: Some(tip_hint(t)),
                })
            )
            .padding(iced::Padding {
                top: 1.,
                ..iced::Padding::ZERO
            }),
            text(line)
                .size(12)
                .font(crate::ui::font::TEXT)
                .shaping(text::Shaping::Advanced)
                .wrapping(text::Wrapping::WordOrGlyph)
                .style(|t| text::Style {
                    color: Some(tip_hint(t)),
                }),
        ]
        .spacing(5)
    };
    let filename = text(name)
        .size(12.5)
        .font(iced::Font {
            weight: iced::font::Weight::Medium,
            ..crate::ui::font::TEXT
        })
        .shaping(text::Shaping::Advanced)
        .wrapping(text::Wrapping::WordOrGlyph);
    let mut lines =
        iced::widget::column![filename, quiet(location, crate::ui::Icon::FolderOpen)].spacing(4);
    if missing {
        lines = lines.push(quiet(
            "Can’t be found. It may have been moved or deleted.".to_owned(),
            crate::ui::Icon::Warning,
        ));
    }
    container(lines)
        .max_width(FILE_CARD_WIDTH)
        .padding([7, 10])
        .style(crate::ui::style::tooltip)
        .into()
}

pub use crate::title_bar_macos::BUTTONS_END as NATIVE_BUTTON_ROOM;

pub fn glyph_button<'a, M: Clone + 'a>(
    glyph: Glyph,
    label: String,
    message: Option<M>,
    active: bool,
    gap: f32,
) -> Element<'a, M> {
    glyph_button_with_tail(
        glyph,
        label,
        message,
        active,
        gap,
        0.,
        BarScale::Standard,
        false,
    )
}

/// Extend the click area on the trailing side without disturbing ink spacing.
#[expect(
    clippy::too_many_arguments,
    reason = "A trailing hit area must be independent of visible glyph spacing"
)]
pub fn glyph_button_with_tail<'a, M: Clone + 'a>(
    glyph: Glyph,
    label: String,
    message: Option<M>,
    active: bool,
    gap: f32,
    tail: f32,
    scale: BarScale,
    held: bool,
) -> Element<'a, M> {
    reading_glyph(
        glyph,
        label,
        message,
        active,
        glyph.width_at(scale) + gap + tail,
        tail,
        false,
        scale,
        held,
    )
}

pub fn boxed_glyph<'a, M: Clone + 'a>(
    glyph: Glyph,
    label: String,
    message: Option<M>,
    active: bool,
    width: f32,
    scale: BarScale,
) -> Element<'a, M> {
    reading_glyph(glyph, label, message, active, width, 0., true, scale, false)
}

/// Non-interactive pill segment used while customizing the wide full-screen
/// toolbar: keeps the exact live appearance (including the selected highlight)
/// with no press handler and without dimming to `disabled_ink`.
pub fn inert_boxed_glyph<'a, M: 'a>(
    glyph: Glyph,
    active: bool,
    width: f32,
    scale: BarScale,
) -> Element<'a, M> {
    let tile_height = scale.points(28.) - 2.;
    let tile_radius = (scale.points(8.) - 1.).max(0.);
    let icon = container(glyph.image_at(scale))
        .center_x(Length::Fill)
        .center_y(tile_height)
        .style(move |theme| {
            container::Style::default().color(if active {
                active_ink(theme)
            } else {
                ink(theme)
            })
        });
    let tile = Tile {
        width,
        height: tile_height,
        radius: tile_radius,
        outset: None,
        ink: None,
        heading: None,
        tail: 0.,
        active,
        enabled: false,
        held: false,
    };
    container(iced::widget::stack![icon].push_under(Element::new(tile)))
        .width(width)
        .height(tile_height)
        .into()
}

#[derive(Clone, Copy)]
pub enum Arrangement {
    Fixed,
    Tool {
        selected: bool,
        dragging: bool,
        source: bool,
    },
}

pub fn arranged_tool_id(glyph: Glyph) -> iced::widget::Id {
    iced::widget::Id::from(format!("arranged-{glyph:?}"))
}

pub fn arranged_glyph<'a, M: Clone + 'a>(
    glyph: Glyph,
    width: f32,
    tail: f32,
    scale: BarScale,
    arrangement: Arrangement,
) -> Element<'a, M> {
    let height = scale.points(26.);
    let source = matches!(arrangement, Arrangement::Tool { source: true, .. });
    let icon = container(glyph.image_at_opacity(scale, if source { 0.3 } else { 1. }))
        .padding(iced::Padding::default().right(tail))
        .center_x(Length::Fill)
        .center_y(height);
    let icon = match arrangement {
        Arrangement::Tool { .. } => icon.id(arranged_tool_id(glyph)),
        Arrangement::Fixed => icon,
    };
    let face = if let Arrangement::Tool {
        selected,
        dragging,
        source: false,
    } = arrangement
    {
        iced::widget::stack![icon]
            .push_under(Element::new(tile::ArrangedTile {
                width: glyph.width_at(scale) + scale.points(7.),
                height,
                radius: scale.points(7.),
                selected,
                dragging,
            }))
            .into()
    } else {
        Element::from(icon)
    };
    // The input layer owns arranging. The underlying button has no command,
    // even if a release reaches it after a normal button press.
    let face = crate::ui::bound::Bound::new(
        glyph,
        button(face)
            .width(width)
            .height(height)
            .padding(0)
            .on_press_maybe(None)
            .style(|theme, _| button::Style {
                text_color: ink(theme),
                ..Default::default()
            }),
    );
    if matches!(
        arrangement,
        Arrangement::Tool {
            dragging: false,
            ..
        }
    ) {
        hover(
            iced::widget::mouse_area(face).interaction(mouse::Interaction::Grab),
            crate::fl!("toolbar-customize-tool-tip"),
        )
    } else {
        Element::new(face)
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "Glyph layout separates tile width, hit area and visual state"
)]
fn reading_glyph<'a, M: Clone + 'a>(
    glyph: Glyph,
    label: String,
    message: Option<M>,
    active: bool,
    width: f32,
    tail: f32,
    boxed: bool,
    scale: BarScale,
    held: bool,
) -> Element<'a, M> {
    let enabled = message.is_some();
    let tile_height = if boxed {
        scale.points(28.) - 2.
    } else {
        scale.points(26.)
    };
    let tile_radius = if boxed {
        (scale.points(8.) - 1.).max(0.)
    } else {
        scale.points(7.)
    };
    let icon = container(glyph.image_at(scale))
        .padding(iced::Padding::default().right(tail))
        .center_x(Length::Fill)
        .center_y(tile_height);
    let tile = Tile {
        width: if boxed {
            width
        } else {
            glyph.width_at(scale) + scale.points(7.)
        },
        height: tile_height,
        radius: tile_radius,
        outset: None,
        ink: None,
        heading: None,
        tail,
        active,
        enabled,
        held,
    };
    // Pressing one of these anchors dismisses the other menu, restoring
    // tooltips before mouse-up. Keep the optional tooltip inside the
    // button so the same glyph still owns the press when it is released.
    let (icon, outer_tip) = if !boxed && matches!(glyph, Glyph::More | Glyph::Laser) {
        (hover(icon, label), None)
    } else {
        (icon.into(), Some(label))
    };
    let content = iced::widget::stack![icon].push_under(Element::new(tile));
    let button = button(content)
        .width(width)
        .padding(0)
        .height(tile_height)
        .on_press_maybe(message)
        .style(move |theme, status| {
            // A freshly rebuilt iced button reports Disabled until its first update.
            let disabled = !enabled && status == button::Status::Disabled;
            button::Style {
                text_color: if disabled {
                    disabled_ink(theme)
                } else if active {
                    active_ink(theme)
                } else {
                    ink(theme)
                },
                border: iced::border::rounded(7),
                ..Default::default()
            }
        });
    let control = crate::ui::bound::Bound::new(glyph, button);
    crate::ui::drag_region::no_drag(match outer_tip {
        Some(label) => hover(control, label),
        None => control.into(),
    })
}

/// The icon determines the hit bounds; the painted tile may extend past them.
pub(crate) fn find_arrow<'a, M: Clone + 'a>(
    icon: Element<'a, M>,
    message: Option<M>,
    scale: BarScale,
) -> Element<'a, M> {
    let enabled = message.is_some();
    let tile = Tile {
        width: scale.points(21.),
        height: scale.points(20.),
        radius: scale.points(7.),
        outset: None,
        ink: None,
        heading: None,
        tail: 0.,
        active: false,
        enabled,
        held: false,
    };
    button(iced::widget::stack![icon].push_under(Element::new(tile)))
        .padding(0)
        .on_press_maybe(message)
        .style(move |theme, _| button::Style {
            text_color: if enabled { ink(theme) } else { muted(theme) },
            ..Default::default()
        })
        .into()
}

/// Wraps a document title control so dragging it (`>= 6 pt`) initiates a
/// native file copy drag while clicking (`< 6 pt`) triggers the button as usual.
pub fn title_drag<'a, M: Clone + 'a>(
    content: Element<'a, M>,
    on_drag: Option<M>,
) -> Element<'a, M> {
    Element::new(tile::TitleDrag::new(content, on_drag))
}

/// Paint under the filename without moving either line or the click target.
pub fn title_tile<'a, M: 'a>(
    heading: Element<'a, M>,
    active: bool,
    scale: BarScale,
    ink: HeadingInk,
) -> Element<'a, M> {
    let pointer = std::rc::Rc::new(std::cell::Cell::new(tile::TileState::default()));
    iced::widget::stack![heading, tile::heading_pointer(pointer.clone(), ink)]
        .push_under(Element::new(Tile {
            width: 0.,
            height: 0.,
            radius: if scale == BarScale::Standard { 6. } else { 7. },
            outset: Some(iced::Padding::from([3., 6.])),
            ink: Some(ink),
            heading: Some(pointer),
            tail: 0.,
            active,
            enabled: true,
            held: false,
        }))
        .into()
}

/// Paint a crisp input pill directly behind the focused page number digits
/// without shifting surrounding text horizontally or vertically.
pub fn page_input_pill<'a, M: 'a>(
    field: Element<'a, M>,
    focused: bool,
    left: f32,
    right: f32,
) -> Element<'a, M> {
    iced::widget::stack![field]
        .push_under(Element::new(tile::PagePill {
            focused,
            left,
            right,
        }))
        .into()
}

/// The photo and Markdown layouts have no drawn replacement. Match only
/// the shared glyphs and keep their established hit areas and overflow.
pub fn document_tool<'a, M: Clone + 'a>(
    icon: crate::ui::Icon,
    name: String,
    selected: bool,
    action: Option<M>,
) -> Element<'a, M> {
    use crate::ui::{Icon, component};
    let glyph = match icon {
        Icon::LeftPanelOpen | Icon::LeftPanelClose => Some(Glyph::Sidebar),
        Icon::FitPage => Some(Glyph::Page),
        Icon::RotateRight => Some(Glyph::Rotate),
        Icon::EditDocument => Some(Glyph::Pen),
        Icon::Info => Some(Glyph::Info),
        Icon::SmartToy => Some(Glyph::Assistant),
        _ => None,
    };
    if let Some(glyph) = glyph {
        return glyph_button(
            glyph,
            name,
            action,
            selected,
            component::TOOL_WIDTH - glyph.width(),
        );
    }
    let tool = match action {
        Some(msg) if selected => component::toggle_tool(icon, name, true, msg),
        msg => component::tool(icon, name, msg),
    };
    crate::ui::drag_region::no_drag(tool)
}

/// The height of a window's tab row, drawn right under the bar.
pub const TAB_ROW_HEIGHT: f32 = 32.;

/// In a compact file menu, keep the distinguishing part (a folder or
/// section) visible even when the name alone would fill the row.
pub fn file_label(name: &str, detail: Option<&str>, size: f32, room: f32) -> (String, bool) {
    let width = |s: &str| document::measure(s, size, crate::ui::font::TEXT).ceil() + 1.;
    let Some(detail) = detail.filter(|s| !s.is_empty()) else {
        // Fitting measures a name a dozen times, and a list of files asks for
        // the same ones on every rebuild.
        type Asked = (Version, u32, u32, String);
        thread_local! {
            static FITTED: RefCell<HashMap<Asked, (String, bool)>> = RefCell::default();
        }
        let version = font_system().read().expect("read font version").version();
        let asked = (version, size.to_bits(), room.to_bits(), name.to_owned());
        if let Some(fitted) = FITTED.with_borrow(|known| known.get(&asked).cloned()) {
            return fitted;
        }
        let label = fit_name(name, |s| width(s) <= room);
        let shortened = label != name;
        let fitted = (label, shortened);
        FITTED.with_borrow_mut(|known| {
            if known.len() >= 1024 {
                known.clear();
            }
            known.insert(asked, fitted.clone());
        });
        return fitted;
    };
    fit_name_and_detail(name, detail, room, width)
}

/// Fit a filename and its distinguishing caption in the row's own font.
pub fn fit_name_and_detail(
    name: &str,
    detail: &str,
    room: f32,
    width: impl Fn(&str) -> f32,
) -> (String, bool) {
    let full = format!("{name} — {detail}");
    if width(&full) <= room {
        return (full, false);
    }
    // Share the space when both parts are long. A short file name leaves
    // the rest to the folder or section.
    let budget = (room - width(name) - width(" — ")).max(room * 0.5);
    let caption = fit_name(detail, |s| width(s) <= budget);
    let suffix = format!(" — {caption}");
    let available = room - width(&suffix);
    let prefix = fit_name(name, |s| width(s) <= available);
    (format!("{prefix}{suffix}"), true)
}

/// Shortens a filename while keeping a steady suffix and its extension. Its
/// first letter stays where it can, so similar files still say which is which.
pub fn fit_name(content: &str, mut fits: impl FnMut(&str) -> bool) -> String {
    use unicode_segmentation::UnicodeSegmentation;

    if fits(content) {
        return content.to_owned();
    }
    if !fits("…") {
        return String::new();
    }
    let boundaries: Vec<_> = content
        .grapheme_indices(true)
        .map(|(start, _)| start)
        .chain(std::iter::once(content.len()))
        .collect();
    let count = boundaries.len() - 1;
    let extension = content
        .rfind('.')
        .filter(|&dot| dot > 0 && dot + 1 < content.len())
        .and_then(|dot| boundaries.binary_search(&dot).ok())
        .map_or(0, |stem| count - stem);
    let stem_end = count - extension;
    let last_word = (0..stem_end)
        .rev()
        .find(|&i| {
            content[boundaries[i]..boundaries[i + 1]].chars().any(|c| {
                c.is_whitespace()
                    || matches!(c, '_' | '-' | '–' | '—' | '(' | '[' | '{' | ',' | ';')
            })
        })
        .map_or(stem_end, |i| stem_end - i - 1);
    let word = if (1..=12).contains(&last_word) {
        last_word
    } else {
        6
    };
    let floor = (extension + stem_end.min(3)).min(count.saturating_sub(1));
    let tail = (extension + word.max(stem_end.min(3))).min(count.saturating_sub(1));
    let elide = |head: usize, tail: usize| {
        let prefix = content[..boundaries[head]].trim_end();
        let suffix = content[boundaries[count - tail]..].trim_start();
        format!("{prefix}…{suffix}")
    };
    // Keep the name's first letter where it can stay, giving up stem
    // letters before the head ("L…t.pdf" rather than "…ort.pdf"), so a
    // shortened name still says which file it is. Narrower still, only the
    // shortest ending shows, so as the room grows the name changes in one
    // place at a time: "…t.pdf", "L…t.pdf", "L…rt.pdf", "L…ort.pdf".
    if floor > 0 && count >= 3 && !fits(&elide(1, floor)) {
        let least = (extension + 1).min(floor);
        for n in (least..floor).rev() {
            let headed = elide(1, n);
            if fits(&headed) {
                return headed;
            }
        }
        let bare = elide(0, least);
        return if fits(&bare) { bare } else { "…".into() };
    }
    let mut shown = elide(0, floor);
    if !fits(&shown) {
        return "…".into();
    }
    let tail = tail.min(count.saturating_sub(2));
    for n in floor..=tail {
        let next = elide(1, n);
        if !fits(&next) {
            return shown;
        }
        shown = next;
    }
    // The tail is now fixed. Find the longest head that fits without shaping
    // every prefix of a potentially long filename.
    if floor > tail {
        return shown;
    }
    let mut low = 1;
    let mut high = count - tail - 1;
    while low < high {
        let middle = (low + high).div_ceil(2);
        if fits(&elide(middle, tail)) {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    if low == 1 { shown } else { elide(low, tail) }
}

pub fn note_ghost_surface(theme: &Theme) -> container::Style {
    let mut style = menu_surface(theme);
    style.background = Some(menu_fill(theme).scale_alpha(0.94).into());
    style.shadow = iced::Shadow {
        color: Color::BLACK.scale_alpha(if theme.extended_palette().is_dark {
            0.45
        } else {
            0.14
        }),
        offset: iced::Vector::new(0., 4.),
        blur_radius: 12.,
    };
    style
}

#[cfg(test)]
mod find_marks_tests;

#[cfg(test)]
#[path = "reading/tests.rs"]
mod light_icon_tests;

#[cfg(test)]
mod fit_name_tests {
    use super::fit_name;

    /// Regression check: with little room a name such as
    /// "Lab Report.pdf" was shortened to "…ort.pdf", losing its first
    /// letter. The first letter now stays, and stem letters go first.
    #[test]
    fn a_shortened_name_keeps_its_first_letter_where_it_fits() {
        let fits = |room: usize| move |text: &str| text.chars().count() <= room;
        assert_eq!(fit_name("Lab Report.pdf", fits(8)), "L…rt.pdf");
        assert_eq!(fit_name("Lab Report.pdf", fits(7)), "L…t.pdf");
        // Roomier, as before: the first letter and more of the end.
        assert_eq!(fit_name("Lab Report.pdf", fits(9)), "L…ort.pdf");
        // Narrower: the shortest ending alone, then the ellipsis alone.
        assert_eq!(fit_name("Lab Report.pdf", fits(6)), "…t.pdf");
        assert_eq!(fit_name("Lab Report.pdf", fits(1)), "…");
    }

    /// Tab names kept a whole last word over the first letter,
    /// so five tabs could read "…Section.md", "…Lab.svg" and "…Diagram.svg".
    /// Done when: with five tabs open in a narrow window, every shortened
    /// tab name starts with its first letter, as the title does.
    #[test]
    fn a_shortened_tab_name_keeps_its_first_letter_like_the_title() {
        for name in [
            "Week 14 Coastlines Section.md",
            "Week 14 Field Photo Lab.png",
            "Week 14 Cell Diagram Lab.svg",
        ] {
            let first = name.chars().next().unwrap();
            for room in 7..name.chars().count() {
                let fits = |text: &str| text.chars().count() <= room;
                let shown = fit_name(name, fits);
                assert!(shown.starts_with(first), "{name} in {room}: {shown}");
            }
        }
    }
}
