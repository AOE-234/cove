//! The paper colours and Retina artwork from the locked Mac reading bar.
#[cfg(target_os = "macos")]
mod symbols_macos;
mod tile;
use std::cell::RefCell;
use std::collections::HashMap;
use tile::Tile;

use iced::advanced::image::{Image, Renderer as _};
use iced::advanced::{Layout, Widget, layout, renderer, widget::Tree};
use iced::widget::{button, container, image::Handle, text, tooltip};
use iced::{Center, Color, Element, Length, Rectangle, Size, Theme, mouse};

pub fn tone(theme: &Theme, light: u32, dark: u32) -> Color {
    let rgb = if theme.extended_palette().is_dark {
        dark
    } else {
        light
    };
    Color::from_rgb8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}
pub fn paper(theme: &Theme) -> container::Style {
    container::Style::default().background(tone(theme, 0xf8f4ee, 0x24201d))
}
pub fn ink(theme: &Theme) -> Color {
    tone(theme, 0x6f6157, 0xa99a8d)
}
pub fn muted(theme: &Theme) -> Color {
    tone(theme, 0x9a8b7e, 0x8d7f73)
}
/// Subtle informational text on the bar's paper (page subtitle, menu heading),
/// shifted just past 4.5:1 along the muted-to-ink hue line.
pub fn paper_hint(theme: &Theme) -> Color {
    tone(theme, 0x7b6d62, 0x948579)
}
/// Subtle informational text on a search field (placeholder, ⌘F hint, match
/// count), shifted just past 4.5:1 along the muted-to-ink hue line.
pub fn field_hint(theme: &Theme) -> Color {
    tone(theme, 0x73655b, 0xa39588)
}
pub fn title(theme: &Theme) -> Color {
    tone(theme, 0x3d342e, 0xf1e7dd)
}
pub fn field(theme: &Theme) -> Color {
    tone(theme, 0xefe7dd, 0x332f2d)
}
/// Search's faint one-point outline, as in the locked mock: the bar's
/// icon ink at 14% in light and 18% in dark.
pub fn search_outline(theme: &Theme) -> Color {
    let dark = theme.extended_palette().is_dark;
    Color {
        a: if dark { 0.18 } else { 0.14 },
        ..ink(theme)
    }
}
/// Search's focused coral ring: the bar's accent at 78% in light and 85% in dark.
pub fn search_focus_ring(theme: &Theme) -> Color {
    let dark = theme.extended_palette().is_dark;
    Color {
        a: if dark { 0.85 } else { 0.78 },
        ..accent(theme)
    }
}
/// The hairline under the bar once the page is scrolled beneath it:
/// black at 12% in light, white at 16% in dark, faded in by `shown`.
pub fn scrolled_edge(theme: &Theme, shown: f32) -> Color {
    let shown = shown.clamp(0., 1.);
    if theme.extended_palette().is_dark {
        Color::from_rgba(1., 1., 1., 0.16 * shown)
    } else {
        Color::from_rgba(0., 0., 0., 0.12 * shown)
    }
}
pub fn accent(theme: &Theme) -> Color {
    tone(theme, 0xb8573b, 0xe8805f)
}

/// Roboto Flex at weight 600, cut from the bundled variable font, so the
/// reading bar's file name is drawn semibold rather than at the nearest
/// registered weight.
pub const NAME_FONT_FILE: &[u8] = include_bytes!("../../assets/fonts/RobotoFlexSemibold.ttf");

/// The interface fonts plus the file name's semibold face.
pub fn fonts() -> impl Iterator<Item = std::borrow::Cow<'static, [u8]>> {
    crate::ui::font::files().chain([std::borrow::Cow::Borrowed(NAME_FONT_FILE)])
}

/// The PDF window's larger artwork and controls (also used in full screen).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum BarScale {
    Standard,
    Windowed,
}

impl BarScale {
    pub(crate) fn points(self, base: f32) -> f32 {
        match self {
            Self::Standard => base,
            Self::Windowed => base * 1.35,
        }
    }
}

/// Masks preserve the single AppKit text baseline. Only horizontal transparent
/// bearings are removed, so the row can space the actual ink.
#[derive(Debug, Copy, Clone, Eq, PartialEq, Hash)]
pub enum Glyph {
    Sidebar,
    Back,
    Forward,
    Search,
    SearchTool,
    ClearSearch,
    Assistant,
    Width,
    Page,
    Rotate,
    Pen,
    Info,
    Share,
    More,
    OneColumn,
    TwoPages,
    Bookmark,
    Bookmarked,
    Notes,
    Undo,
    Redo,
    Select,
    Hand,
    ZoomOut,
    ZoomIn,
    RotateLeft,
}
impl Glyph {
    fn mask(self, scale: BarScale) -> Option<&'static [u8]> {
        macro_rules! window_mask {
            ($name:literal) => {
                match scale {
                    BarScale::Standard => {
                        Some(include_bytes!(concat!("reading_icons/", $name, ".mask")).as_slice())
                    }
                    BarScale::Windowed => Some(
                        include_bytes!(concat!("reading_icons/window/", $name, ".mask")).as_slice(),
                    ),
                }
            };
        }
        match self {
            // Original Cove artwork and Material Symbols Rounded.
            Self::Sidebar => window_mask!("sidebar"),
            Self::Rotate => window_mask!("prev.rotate-right-crisp"),
            Self::Pen => window_mask!("pen"),
            Self::More => window_mask!("more"),
            Self::Notes => window_mask!("sticky_note_thin"),
            Self::RotateLeft => window_mask!("prev.rotate-left-crisp"),
            // Runtime macOS SF Symbols; fall back to bundled Material Symbols Rounded otherwise.
            #[cfg(target_os = "macos")]
            _ => symbols_macos::glyph_mask(self, scale),
            #[cfg(not(target_os = "macos"))]
            _ => None,
        }
    }

    fn fallback_icon(self) -> (crate::ui::Icon, bool) {
        use crate::ui::Icon;
        match self {
            Self::Sidebar => (Icon::LeftPanelOpen, false),
            Self::Back => (Icon::ChevronLeft, false),
            Self::Forward => (Icon::ChevronRight, false),
            Self::Search | Self::SearchTool => (Icon::Search, false),
            Self::ClearSearch => (Icon::Close, false),
            Self::Assistant => (Icon::SmartToy, false),
            Self::Width => (Icon::FitWidth, false),
            Self::Page => (Icon::FitPage, false),
            Self::Rotate => (Icon::RotateRight, false),
            Self::Pen => (Icon::EditDocument, false),
            Self::Info => (Icon::Info, false),
            Self::Share => (Icon::Upload, false),
            Self::More => (Icon::MoreVert, false),
            Self::OneColumn => (Icon::Draft, false),
            Self::TwoPages => (Icon::TwoPager, false),
            Self::Bookmark => (Icon::Bookmark, false),
            Self::Bookmarked => (Icon::Bookmark, true),
            Self::Notes => (Icon::StickyNote, false),
            Self::Undo => (Icon::Undo, false),
            Self::Redo => (Icon::Redo, false),
            Self::Select => (Icon::ArrowSelector, false),
            Self::Hand => (Icon::Resize, false),
            Self::ZoomOut => (Icon::ZoomOut, false),
            Self::ZoomIn => (Icon::ZoomIn, false),
            Self::RotateLeft => (Icon::RotateLeft, false),
        }
    }

    fn fallback_size(self, scale: BarScale) -> f32 {
        let base = match self {
            Self::Search | Self::ClearSearch => 12.0,
            Self::Back | Self::Forward => 14.0,
            Self::ZoomOut | Self::ZoomIn => 14.0,
            _ => 15.0,
        };
        scale.points(base)
    }

    fn fallback_image<'a, M: 'a>(self, scale: BarScale) -> Element<'a, M> {
        let (glyph, filled) = self.fallback_icon();
        let size = self.fallback_size(scale);
        let text_icon = if filled {
            crate::ui::icon::filled(glyph, size)
        } else {
            crate::ui::icon::icon(glyph, size)
        };
        container(text_icon)
            .center_x(size)
            .center_y(scale.points(26.))
            .into()
    }

    pub fn width(self) -> f32 {
        self.width_at(BarScale::Standard)
    }
    pub(crate) fn width_at(self, scale: BarScale) -> f32 {
        match self.mask(scale) {
            Some(mask) => mask[0] as f32 / 2.,
            None => self.fallback_size(scale),
        }
    }
    pub fn image<'a, M: 'a>(self) -> Element<'a, M> {
        self.image_at(BarScale::Standard)
    }
    pub(crate) fn image_at<'a, M: 'a>(self, scale: BarScale) -> Element<'a, M> {
        self.image_at_opacity(scale, 1.)
    }

    pub(crate) fn image_at_opacity<'a, M: 'a>(
        self,
        scale: BarScale,
        opacity: f32,
    ) -> Element<'a, M> {
        match self.mask(scale) {
            Some(mask) => Element::new(Mask(mask, opacity)),
            None if opacity < 1. => container(self.fallback_image(scale))
                .style(move |theme| {
                    container::Style::default().color(ink(theme).scale_alpha(opacity))
                })
                .into(),
            None => self.fallback_image(scale),
        }
    }
}

/// Markup-strip tool icons loaded from macOS SF Symbols at runtime,
/// falling back to bundled Material Symbols Rounded off macOS.
#[derive(Debug, Copy, Clone, Eq, PartialEq, Hash)]
pub enum MarkGlyph {
    Pen,
    Eraser,
    Highlight,
    Text,
    Shape,
    Note,
    Sign,
    Redact,
}

impl MarkGlyph {
    fn mask(self) -> Option<&'static [u8]> {
        #[cfg(target_os = "macos")]
        {
            symbols_macos::mark_mask(self)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = self;
            None
        }
    }

    fn fallback_image<'a, M: 'a>(self) -> Element<'a, M> {
        use crate::ui::Icon;
        let glyph = match self {
            Self::Eraser => {
                return iced::widget::canvas(EraserIcon).width(15).height(15).into();
            }
            Self::Pen => Icon::Draw,
            Self::Highlight => Icon::InkHighlighter,
            Self::Text => Icon::TextFields,
            Self::Shape => Icon::Shapes,
            Self::Note => Icon::StickyNote,
            Self::Sign => Icon::Signature,
            Self::Redact => Icon::Rectangle,
        };
        let icon = if self == Self::Redact {
            crate::ui::icon::filled(glyph, 14.0)
        } else {
            crate::ui::icon::icon(glyph, 14.0)
        };
        container(icon).center_x(15.0).center_y(15.0).into()
    }

    pub fn image<'a, M: 'a>(self) -> Element<'a, M> {
        match self.mask() {
            Some(mask) => mask_image(mask),
            None => self.fallback_image(),
        }
    }
}

struct EraserIcon;

impl<M> iced::widget::canvas::Program<M> for EraserIcon {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &iced::Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<iced::widget::canvas::Geometry> {
        use iced::Point;
        use iced::widget::canvas::{Frame, LineCap, LineJoin, Path, Stroke};
        let point = Point::new;
        let shape = Path::new(|path| {
            path.move_to(point(5.5, 12.5));
            path.line_to(point(2.0, 9.0));
            path.line_to(point(9.0, 2.0));
            path.line_to(point(13.0, 6.0));
            path.line_to(point(6.5, 12.5));
            path.close();
            path.move_to(point(5.0, 6.0));
            path.line_to(point(9.0, 10.0));
            path.move_to(point(6.5, 12.5));
            path.line_to(point(13.0, 12.5));
        });
        let mut frame = Frame::new(renderer, bounds.size());
        frame.stroke(
            &shape,
            Stroke {
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default().with_color(ink(theme)).with_width(1.2)
            },
        );
        vec![frame.into_geometry()]
    }
}

struct Mask(&'static [u8], f32);
pub fn mask_image<'a, M: 'a>(mask: &'static [u8]) -> Element<'a, M> {
    Element::new(Mask(mask, 1.))
}
thread_local! { static MASKS: RefCell<HashMap<(usize, [u8; 4]), Handle>> = RefCell::default(); }
impl<M> Widget<M, Theme, iced::Renderer> for Mask {
    fn size(&self) -> Size<Length> {
        Size::new(
            (self.0[0] as f32 / 2.).into(),
            (self.0[1] as f32 / 2.).into(),
        )
    }
    fn layout(
        &mut self,
        _: &mut Tree,
        _: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.resolve(self.0[0] as f32 / 2., self.0[1] as f32 / 2., Size::ZERO))
    }
    fn draw(
        &self,
        _: &Tree,
        renderer: &mut iced::Renderer,
        _: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let rgba = style.text_color.into_rgba8();
        let handle = MASKS.with_borrow_mut(|cache| {
            cache
                .entry((self.0.as_ptr() as usize, rgba))
                .or_insert_with(|| {
                    let mask = self.0;
                    let pixels: Vec<u8> = mask[2..]
                        .iter()
                        .flat_map(|a| [rgba[0], rgba[1], rgba[2], *a])
                        .collect();
                    Handle::from_rgba(mask[0] as u32, mask[1] as u32, pixels)
                })
                .clone()
        });
        renderer.draw_image(
            Image::new(handle).opacity(self.1),
            layout.bounds(),
            *viewport,
        );
    }
}
pub fn hover<'a, M: 'a>(control: impl Into<Element<'a, M>>, label: String) -> Element<'a, M> {
    tooltip(
        control,
        container(text(label).size(11))
            .padding([5, 9])
            .style(|theme| {
                container::Style::default()
                    .background(tone(theme, 0x3d342e, 0x4a4038))
                    .color(Color::from_rgb8(251, 247, 241))
                    .border(iced::border::rounded(7))
            }),
        tooltip::Position::Bottom,
    )
    .gap(4)
    .delay(std::time::Duration::from_millis(450))
    .into()
}
#[cfg(target_os = "macos")]
pub use crate::title_bar_macos::BUTTONS_END as NATIVE_BUTTON_ROOM;

/// Reserve the native buttons, More, and the trailing inset before sizing a panel.
#[cfg(target_os = "macos")]
pub fn beside_pdf_bar<'a, M: 'a>(
    fullscreen: bool,
    panel: impl Fn() -> Element<'a, M> + 'a,
) -> Element<'a, M> {
    let reserve = if fullscreen {
        BarScale::Windowed.points(crate::ui::component::TOOL_WIDTH) + 4.
    } else {
        NATIVE_BUTTON_ROOM + BarScale::Windowed.points(crate::ui::component::TOOL_WIDTH) + 2.
    };
    iced::widget::responsive(move |size| {
        container(panel())
            .max_width((size.width - reserve).max(0.))
            .into()
    })
    .width(Length::Shrink)
    .into()
}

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
#[allow(clippy::too_many_arguments)]
pub(crate) fn glyph_button_with_tail<'a, M: Clone + 'a>(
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

pub(crate) fn boxed_glyph<'a, M: Clone + 'a>(
    glyph: Glyph,
    label: String,
    message: Option<M>,
    active: bool,
    width: f32,
    scale: BarScale,
) -> Element<'a, M> {
    reading_glyph(glyph, label, message, active, width, 0., true, scale, false)
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy)]
pub(crate) enum Arrangement {
    Fixed,
    Tool {
        selected: bool,
        dragging: bool,
        source: bool,
    },
}

#[cfg(target_os = "macos")]
pub(crate) fn arranged_glyph<'a, M: Clone + 'a>(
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

#[allow(clippy::too_many_arguments)]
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
        tail,
        active,
        enabled,
        held,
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
                    tone(theme, 0xc9bcb0, 0x5c524a)
                } else if active {
                    tone(theme, 0x9a4027, 0xf0947a)
                } else {
                    ink(theme)
                },
                border: iced::border::rounded(7),
                ..Default::default()
            }
        });
    hover(crate::ui::bound::Bound::new(glyph, button), label)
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

/// Paint behind the filename while leaving the measured title box alone.
#[cfg(target_os = "macos")]
pub(crate) fn title_tile<'a, M: 'a>(title: Element<'a, M>, active: bool) -> Element<'a, M> {
    iced::widget::stack![title]
        .push_under(Element::new(Tile {
            width: 0.,
            height: 0.,
            radius: 7.,
            outset: Some(iced::Padding::from([2., 6.])),
            tail: 0.,
            active,
            enabled: true,
            held: false,
        }))
        .into()
}

pub fn choice_style(t: &Theme, s: button::Status, selected: bool) -> button::Style {
    use button::Status::*;
    button::Style {
        background: match (selected, s) {
            (true, Hovered) => Some(tone(t, 0xf0d3c6, 0x47312a).into()),
            (true, Pressed) => Some(tone(t, 0xeac8b9, 0x523830).into()),
            (true, _) => Some(tone(t, 0xf4ddd3, 0x3d2a22).into()),
            (false, Hovered) => Some(field(t).into()),
            (false, Pressed) => Some(tone(t, 0xe6dccf, 0x3d3835).into()),
            (false, _) => None,
        },
        text_color: if s == button::Status::Disabled {
            tone(t, 0xc9bcb0, 0x5c524a)
        } else if selected {
            tone(t, 0x9a4027, 0xf0947a)
        } else {
            ink(t)
        },
        border: iced::border::rounded(7),
        ..Default::default()
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn menu_row_style(t: &Theme, status: button::Status, open: bool) -> button::Style {
    use button::Status::*;
    let fill = match status {
        Disabled => None,
        Pressed => Some(tone(t, 0xe5d7c8, 0x4b4039)),
        Hovered => Some(tone(t, 0xf0e6db, 0x3f3631)),
        Active if open => Some(tone(t, 0xf0e6db, 0x3f3631)),
        Active => None,
    };
    button::Style {
        background: fill.map(Into::into),
        text_color: if status == Disabled {
            tone(t, 0xc9bcb0, 0x5c524a)
        } else if fill.is_some() {
            title(t)
        } else {
            ink(t)
        },
        border: iced::border::rounded(6),
        ..Default::default()
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn segment_style(t: &Theme, status: button::Status, chosen: bool) -> button::Style {
    use button::Status::*;
    let fill = match (chosen, status) {
        (true, Pressed) => Some(tone(t, 0xf7f1ea, 0x4d3f36)),
        (true, _) => Some(tone(t, 0xfffdfa, 0x44372f)),
        (false, Pressed) => Some(tone(t, 0xddd1c3, 0x474038)),
        (false, Hovered) => Some(tone(t, 0xe6dccf, 0x3d3835)),
        (false, _) => None,
    };
    button::Style {
        background: fill.map(Into::into),
        text_color: if chosen {
            tone(t, 0x9a4027, 0xf0947a)
        } else if fill.is_some() {
            title(t)
        } else {
            ink(t)
        },
        border: iced::border::rounded(7),
        shadow: if chosen {
            iced::Shadow {
                color: Color::from_rgba8(50, 34, 26, 0.10),
                offset: iced::Vector::new(0., 1.),
                blur_radius: 2.,
            }
        } else {
            Default::default()
        },
        ..Default::default()
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn menu_fill(t: &Theme) -> Color {
    tone(t, 0xfffdfa, 0x302a26)
}

#[cfg(target_os = "macos")]
pub(crate) fn menu_surface(t: &Theme) -> container::Style {
    container::Style::default()
        .background(menu_fill(t))
        .color(ink(t))
        .border(
            iced::border::rounded(12)
                .width(1)
                .color(tone(t, 0xe4d9ce, 0x51463e)),
        )
        .shadow(iced::Shadow {
            color: Color::from_rgba8(50, 34, 26, 0.18),
            offset: iced::Vector::new(0., 4.),
            blur_radius: 12.,
        })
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
    #[cfg(target_os = "macos")]
    {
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
    }
    match action {
        Some(msg) if selected => component::toggle_tool(icon, name, true, msg),
        msg => component::tool(icon, name, msg),
    }
}

pub fn document_toolbar<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    use crate::ui::component;
    #[cfg(target_os = "macos")]
    if !component::floating_bars_enabled() {
        // Keep the same 56-point viewport boundary on both document types.
        return container(
            container(content)
                .padding([0, 8])
                .width(Length::Fill)
                .height(46)
                .align_y(Center),
        )
        .width(Length::Fill)
        .height(component::TOOLBAR_HEIGHT)
        .style(paper)
        .into();
    }
    component::toolbar(content)
}

/// The Markdown find field keeps its match counter, movement commands and
/// editable input. It uses the PDF reader's field artwork and shortcut hint.
pub fn document_search<'a, M: Clone + 'a>(
    input: iced::widget::text_input::TextInput<'a, M>,
    trailing: Vec<Element<'a, M>>,
    width: f32,
    empty: bool,
) -> Element<'a, M> {
    #[cfg(not(target_os = "macos"))]
    {
        let _ = empty;
        crate::ui::component::search_bar(input, trailing, width)
    }
    #[cfg(target_os = "macos")]
    {
        let mut row = iced::widget::row![
            Glyph::Search.image(),
            input
                .size(11.5)
                .padding(0)
                .width(Length::Fill)
                .style(|theme, status| iced::widget::text_input::Style {
                    icon: field_hint(theme),
                    placeholder: field_hint(theme),
                    ..crate::ui::style::bare_field(theme, status)
                })
        ]
        .align_y(Center)
        .spacing(5);
        if empty {
            if let Some(keys) = crate::shortcuts::label(crate::shortcuts::Action::Find) {
                row = row.push(text(keys).size(10.5));
            }
        } else {
            row = row.extend(trailing);
        }
        hover(
            container(row)
                .width(width)
                .height(28)
                .align_y(Center)
                .padding([0, 8])
                .clip(true)
                .style(|theme| {
                    container::Style::default()
                        .background(field(theme))
                        .color(field_hint(theme))
                        .border(
                            iced::border::rounded(8)
                                .width(1)
                                .color(Color::from_rgba8(90, 60, 40, 0.07)),
                        )
                }),
            crate::fl!("markdown-search"),
        )
    }
}

#[cfg(test)]
mod light_icon_tests {
    use super::*;

    /// A typical line thickness in points: the 30th percentile of the
    /// coverage summed across each separate stretch of ink, along every row
    /// and column of the 2x mask.
    #[cfg(target_os = "macos")]
    fn line(mask: &[u8]) -> f32 {
        let (w, h) = (mask[0] as usize, mask[1] as usize);
        let at = |x: usize, y: usize| mask[2 + y * w + x] as f32;
        let mut runs = vec![];
        let mut scan = |values: &mut dyn Iterator<Item = f32>| {
            let mut sum = 0.;
            for v in values.chain(std::iter::once(0.)) {
                if v > 10. {
                    sum += v;
                } else if sum > 0. {
                    runs.push(sum / 255.);
                    sum = 0.;
                }
            }
        };
        for y in 0..h {
            scan(&mut (0..w).map(|x| at(x, y)));
        }
        for x in 0..w {
            scan(&mut (0..h).map(|y| at(x, y)));
        }
        runs.retain(|&r| r > 0.8);
        runs.sort_by(f32::total_cmp);
        runs[runs.len() * 3 / 10] / 2.
    }

    #[cfg(target_os = "macos")]
    fn ink_box(mask: &[u8]) -> (usize, usize, usize) {
        let (w, h) = (mask[0] as usize, mask[1] as usize);
        let solid = |x: usize, y: usize| mask[2 + y * w + x] > 40;
        let rows: Vec<_> = (0..h).filter(|&y| (0..w).any(|x| solid(x, y))).collect();
        let cols: Vec<_> = (0..w).filter(|&x| (0..h).any(|y| solid(x, y))).collect();
        let (top, bottom) = (rows[0], *rows.last().unwrap());
        (
            bottom - top + 1,
            cols.last().unwrap() - cols[0] + 1,
            top + bottom,
        )
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn window_icons_are_lighter_at_round_fives_drawn_size() {
        // Round 5's line (points) and solid-ink box (2x pixels: height,
        // width, top + bottom row) for each enlarged icon.
        for (glyph, round_five_line, (height, width, centre)) in [
            (Glyph::Sidebar, 1.72, (33_usize, 41_usize, 68_usize)),
            (Glyph::Back, 2.23, (31, 18, 68)),
            (Glyph::Forward, 2.25, (32, 18, 69)),
            (Glyph::Search, 1.20, (28, 27, 69)),
            (Glyph::Assistant, 1.49, (39, 41, 66)),
            (Glyph::Width, 1.45, (35, 34, 70)),
            (Glyph::Page, 1.45, (35, 34, 70)),
            (Glyph::Rotate, 1.94, (39, 33, 64)),
            (Glyph::RotateLeft, 1.94, (39, 33, 64)),
            (Glyph::Pen, 2.42, (36, 36, 69)),
            (Glyph::Info, 1.59, (38, 38, 67)),
            (Glyph::Share, 1.48, (42, 34, 63)),
            (Glyph::Bookmark, 1.49, (42, 26, 67)),
            (Glyph::Undo, 1.74, (36, 36, 69)),
            (Glyph::Redo, 1.74, (36, 36, 69)),
        ] {
            let mask = glyph.mask(BarScale::Windowed).expect("window mask");
            let now = line(mask);
            assert!(
                now <= 0.85 * round_five_line,
                "{glyph:?}: {now} points, was {round_five_line}"
            );
            assert!(
                (0.95..=1.45).contains(&now)
                    || glyph == Glyph::Back
                    || glyph == Glyph::Forward
                    || glyph == Glyph::Pen,
                "{glyph:?}: {now} points"
            );
            let (h, w, c) = ink_box(mask);
            assert!(
                height - h <= 2 && h <= height && width.abs_diff(w) <= 2,
                "{glyph:?}: {h}x{w}, was {height}x{width}"
            );
            assert!(
                centre.abs_diff(c) <= 2,
                "{glyph:?}: centre {c}, was {centre}"
            );
        }
        // More keeps its three dots, smaller like Apple's light ellipsis.
        let (h, _, _) = ink_box(Glyph::More.mask(BarScale::Windowed).expect("More mask"));
        assert!(h < 9, "{h}");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_two_zoom_symbols_share_their_neighbours_size_weight_and_centre() {
        for glyph in [Glyph::ZoomOut, Glyph::ZoomIn] {
            let mask = glyph.mask(BarScale::Windowed).expect("window mask");
            let (height, _, centre) = ink_box(mask);
            assert_eq!((height, centre), (40, 67));
            assert!(
                (1.0..=1.55).contains(&line(mask)),
                "{glyph:?}: {} pt",
                line(mask)
            );
        }
    }

    fn relative_luminance(color: Color) -> f64 {
        let linear = |channel: f32| {
            let c = f64::from(channel);
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    }

    fn contrast_ratio(a: Color, b: Color) -> f64 {
        let la = relative_luminance(a);
        let lb = relative_luminance(b);
        let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn small_text_hints_sit_just_above_four_point_five_contrast_in_both_themes() {
        for dark in [false, true] {
            let theme =
                crate::ui::scheme::theme("Reading".into(), Color::from_rgb8(184, 87, 59), dark);
            let paper_bg = tone(&theme, 0xf8f4ee, 0x24201d);
            let field_bg = field(&theme);
            let paper_ratio = contrast_ratio(paper_hint(&theme), paper_bg);
            let field_ratio = contrast_ratio(field_hint(&theme), field_bg);
            assert!(
                (4.5..4.7).contains(&paper_ratio),
                "dark={dark}: paper_hint contrast {paper_ratio:.3} should be in [4.5, 4.7)"
            );
            assert!(
                (4.5..4.7).contains(&field_ratio),
                "dark={dark}: field_hint contrast {field_ratio:.3} should be in [4.5, 4.7)"
            );
            // Disabled controls keep muted unchanged.
            let expected_muted = if dark {
                Color::from_rgb8(0x8d, 0x7f, 0x73)
            } else {
                Color::from_rgb8(0x9a, 0x8b, 0x7e)
            };
            assert_eq!(muted(&theme), expected_muted);
        }
    }
}
