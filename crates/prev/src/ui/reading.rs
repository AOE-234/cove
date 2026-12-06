//! The paper colours and Retina artwork from the locked Mac reading bar.
pub(crate) mod document;
pub(crate) mod popover;
#[cfg(target_os = "macos")]
mod symbols_macos;
mod tile;
use std::cell::RefCell;
use std::collections::HashMap;
use tile::Tile;

use iced::advanced::image::{Image, Renderer as _};
use iced::advanced::{Layout, Widget, layout, renderer, widget::Tree};
use iced::widget::{button, container, image::Handle, text, text_input, tooltip};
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
    container::Style::default().background(tone(theme, 0xf7f8f9, 0x222326))
}
pub fn canvas(theme: &Theme) -> container::Style {
    container::Style::default().background(tone(theme, 0xf2f3f5, 0x1a1b1d))
}
pub fn reading_page(theme: &Theme) -> container::Style {
    container::Style::default().background(tone(theme, 0xfbfaf8, 0x1e1f22))
}
pub fn ink(theme: &Theme) -> Color {
    tone(theme, 0x5a6069, 0xa4a9b4)
}
pub fn muted(theme: &Theme) -> Color {
    tone(theme, 0xa3a8b0, 0x5e626b)
}
pub fn disabled_ink(theme: &Theme) -> Color {
    muted(theme)
}
/// Subtle informational text on the bar's chrome (page subtitle, menu heading),
/// meeting WCAG AA (>= 4.5:1) in both light and dark modes.
pub fn paper_hint(theme: &Theme) -> Color {
    tone(theme, 0x676d76, 0x8e94a0)
}
/// Subtle informational text on a search field (placeholder, ⌘F hint, match
/// count), meeting WCAG AA (>= 4.5:1) on the recessed field well.
pub fn field_hint(theme: &Theme) -> Color {
    tone(theme, 0x60666f, 0x9ca2ae)
}
pub fn title(theme: &Theme) -> Color {
    tone(theme, 0x1c1e21, 0xf2f3f5)
}
pub fn field(theme: &Theme) -> Color {
    tone(theme, 0xeceef0, 0x313338)
}
pub fn hairline(theme: &Theme) -> Color {
    tone(theme, 0xdfe1e5, 0x3b3e45)
}
pub fn active_ink(theme: &Theme) -> Color {
    tone(theme, 0x9e4229, 0xe88b6d)
}
pub fn cta_fill(theme: &Theme, status: button::Status) -> Color {
    match status {
        button::Status::Hovered => tone(theme, 0xa3462d, 0xc65d41),
        button::Status::Pressed => tone(theme, 0x923d26, 0xa5482f),
        _ => tone(theme, 0xb55035, 0xb85237),
    }
}
pub fn selection_fill(theme: &Theme) -> Color {
    tone(theme, 0xf2d2c6, 0x5c362a)
}
pub fn search_match(theme: &Theme, current: bool) -> Color {
    if current {
        tone(theme, 0xf0cb69, 0x7c5f24)
    } else {
        tone(theme, 0xf5e5b8, 0x4c3f23)
    }
}
pub fn search_match_ink(theme: &Theme) -> Color {
    tone(theme, 0x1c1e21, 0xffffff)
}
/// Search's faint one-point outline: neutral ink at 14% in light and 18% in dark.
pub fn search_outline(theme: &Theme) -> Color {
    let dark = theme.extended_palette().is_dark;
    Color {
        a: if dark { 0.18 } else { 0.14 },
        ..ink(theme)
    }
}
/// Search's focused terracotta ring: 65% in light and 75% in dark.
pub fn search_focus_ring(theme: &Theme) -> Color {
    let dark = theme.extended_palette().is_dark;
    Color {
        a: if dark { 0.75 } else { 0.65 },
        ..tone(theme, 0xb55035, 0xe88b6d)
    }
}
pub fn search_input_style(theme: &iced::Theme, status: text_input::Status) -> text_input::Style {
    text_input::Style {
        background: Color::TRANSPARENT.into(),
        border: Default::default(),
        icon: field_hint(theme),
        placeholder: field_hint(theme),
        value: title(theme),
        ..text_input::default(theme, status)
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
pub fn tab_well(theme: &Theme) -> Color {
    tone(theme, 0xe8eaed, 0x161719)
}

pub fn tab_active(theme: &Theme) -> Color {
    tone(theme, 0xf7f8f9, 0x2b2d31)
}

pub fn tab_outline(theme: &Theme) -> Color {
    if theme.extended_palette().is_dark {
        Color::WHITE.scale_alpha(0.08)
    } else {
        ink(theme).scale_alpha(0.12)
    }
}

pub fn tab_hover(theme: &Theme, pressed: bool) -> Color {
    let base = if theme.extended_palette().is_dark {
        Color::WHITE
    } else {
        ink(theme)
    };
    base.scale_alpha(if pressed { 0.10 } else { 0.06 })
}

pub fn name_font() -> iced::Font {
    iced::Font {
        weight: iced::font::Weight::Semibold,
        ..crate::ui::font::TEXT
    }
}

pub fn accent(theme: &Theme) -> Color {
    tone(theme, 0xa6462b, 0xe88b6d)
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
            Some(mask) => Element::new(Mask(mask, Some(opacity))),
            None if opacity < 1. => container(self.fallback_image(scale))
                .style(move |theme| {
                    container::Style::default().color(ink(theme).scale_alpha(opacity))
                })
                .into(),
            None => self.fallback_image(scale),
        }
    }
}

/// The new-tab or failed-save icon, sized to its ink.
pub fn tab_symbol<'a, M: 'a>(failed: bool) -> Element<'a, M> {
    let size = if failed { 12.0 } else { 11.0 };
    #[cfg(target_os = "macos")]
    if let Some(mask) = symbols_macos::tab_mask(failed) {
        return Element::new(Mask(mask, None));
    }
    let glyph = if failed {
        crate::ui::Icon::Error
    } else {
        crate::ui::Icon::Add
    };
    crate::ui::icon::icon(glyph, size).into()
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

struct Mask(&'static [u8], Option<f32>);
pub fn mask_image<'a, M: 'a>(mask: &'static [u8]) -> Element<'a, M> {
    Element::new(Mask(mask, Some(1.)))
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
        let mut rgba = style.text_color.into_rgba8();
        rgba[3] = 255;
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
            Image::new(handle).opacity(self.1.unwrap_or(style.text_color.a)),
            layout.bounds(),
            *viewport,
        );
    }
}
pub fn hover<'a, M: 'a>(control: impl Into<Element<'a, M>>, label: String) -> Element<'a, M> {
    hover_after(control, label, 450)
}

pub fn hover_after<'a, M: 'a>(
    control: impl Into<Element<'a, M>>,
    label: String,
    millis: u64,
) -> Element<'a, M> {
    tooltip(
        control,
        container(text(label).size(11))
            .padding([5, 9])
            .style(|theme| {
                container::Style::default()
                    .background(tone(theme, 0x1c1e21, 0x313338))
                    .color(Color::from_rgb8(0xf7, 0xf8, 0xf9))
                    .border(iced::border::rounded(7))
            }),
        tooltip::Position::Bottom,
    )
    .gap(4)
    .delay(std::time::Duration::from_millis(millis))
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
        #[cfg(target_os = "macos")]
        heading: None,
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
        #[cfg(target_os = "macos")]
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

/// Paint under both lines without changing their layout or press bounds.
#[cfg(target_os = "macos")]
pub(crate) fn title_tile<'a, M: 'a>(
    heading: Element<'a, M>,
    active: bool,
    scale: BarScale,
) -> Element<'a, M> {
    let pointer = std::rc::Rc::new(std::cell::Cell::new(tile::TileState::default()));
    iced::widget::stack![heading, tile::heading_pointer(pointer.clone())]
        .push_under(Element::new(Tile {
            width: 0.,
            height: 0.,
            radius: if scale == BarScale::Standard { 8. } else { 10. },
            outset: Some(iced::Padding::from([3., 6.])),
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
#[cfg(target_os = "macos")]
pub(crate) fn page_input_pill<'a, M: 'a>(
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

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct GhostColors {
    pub border: Color,
    pub back: Color,
    pub shadow: Color,
    pub blur: f32,
    pub accent: Color,
    pub ring: Color,
    pub count: Color,
}

pub(crate) fn drag_ghost_colors(theme: &Theme) -> GhostColors {
    let dark = theme.extended_palette().is_dark;
    GhostColors {
        border: tone(theme, 0x1c1e21, 0xffffff).scale_alpha(0.14),
        back: tone(theme, 0xffffff, 0x2b2d31),
        shadow: if dark {
            Color::BLACK.scale_alpha(0.55)
        } else {
            Color::BLACK.scale_alpha(0.18)
        },
        blur: if dark { 18. } else { 16. },
        accent: accent(theme),
        ring: crate::ui::Scheme::of(theme).chrome,
        count: tone(theme, 0xffffff, 0x1a1b1d),
    }
}

pub(crate) fn sidebar_row_style(t: &Theme, status: button::Status, current: bool) -> button::Style {
    let background = if current {
        choice_style(t, status, true).background
    } else {
        match status {
            button::Status::Hovered => Some(tone(t, 0xe5e7ea, 0x36383e).into()),
            button::Status::Pressed => Some(tone(t, 0xdcdfe4, 0x3f4248).into()),
            _ => None,
        }
    };
    button::Style {
        background,
        text_color: title(t),
        border: iced::border::rounded(8),
        ..Default::default()
    }
}

pub(crate) fn search_drop_surface(t: &Theme, scale: BarScale) -> container::Style {
    let dark = t.extended_palette().is_dark;
    paper(t)
        .color(ink(t))
        .border(
            iced::border::rounded(scale.points(8.) + 6.)
                .width(1.)
                .color(hairline(t)),
        )
        .shadow(iced::Shadow {
            color: if dark {
                Color::BLACK.scale_alpha(0.40)
            } else {
                Color::BLACK.scale_alpha(0.12)
            },
            offset: iced::Vector::new(0., 3.),
            blur_radius: if dark { 12. } else { 10. },
        })
}

pub fn choice_style(t: &Theme, s: button::Status, selected: bool) -> button::Style {
    use button::Status::*;
    button::Style {
        background: match (selected, s) {
            (true, Hovered) => Some(tone(t, 0xdcdfe4, 0x3f4249).into()),
            (true, Pressed) => Some(tone(t, 0xd3d7dd, 0x474b53).into()),
            (true, _) => Some(tone(t, 0xe5e7eb, 0x36393f).into()),
            (false, Hovered) => Some(tone(t, 0xe5e7ea, 0x36383e).into()),
            (false, Pressed) => Some(tone(t, 0xdcdfe4, 0x3f4248).into()),
            (false, _) => None,
        },
        text_color: if s == button::Status::Disabled {
            disabled_ink(t)
        } else if selected {
            active_ink(t)
        } else {
            ink(t)
        },
        border: iced::border::rounded(7),
        ..Default::default()
    }
}

pub(crate) fn menu_row_style(t: &Theme, status: button::Status, open: bool) -> button::Style {
    use button::Status::*;
    let fill = match status {
        Disabled => None,
        Pressed => Some(tone(t, 0xdcdfe4, 0x3f4248)),
        Hovered => Some(tone(t, 0xe5e7ea, 0x36383e)),
        Active if open => Some(tone(t, 0xe5e7ea, 0x36383e)),
        Active => None,
    };
    button::Style {
        background: fill.map(Into::into),
        text_color: if status == Disabled {
            disabled_ink(t)
        } else if fill.is_some() {
            title(t)
        } else {
            ink(t)
        },
        border: iced::border::rounded(6),
        ..Default::default()
    }
}

pub(crate) fn segment_style(t: &Theme, status: button::Status, chosen: bool) -> button::Style {
    use button::Status::*;
    let fill = match (chosen, status) {
        (true, Pressed) => Some(tone(t, 0xf2f3f5, 0x454952)),
        (true, _) => Some(tone(t, 0xffffff, 0x3b3e45)),
        (false, Pressed) => Some(tone(t, 0xdcdfe4, 0x36383e)),
        (false, Hovered) => Some(tone(t, 0xe5e7ea, 0x2e3036)),
        (false, _) => None,
    };
    button::Style {
        background: fill.map(Into::into),
        text_color: if chosen {
            active_ink(t)
        } else if fill.is_some() {
            title(t)
        } else {
            ink(t)
        },
        border: iced::border::rounded(7),
        shadow: if chosen {
            iced::Shadow {
                color: Color::BLACK.scale_alpha(if t.extended_palette().is_dark {
                    0.22
                } else {
                    0.08
                }),
                offset: iced::Vector::new(0., 1.),
                blur_radius: 2.,
            }
        } else {
            Default::default()
        },
        ..Default::default()
    }
}

pub fn menu_fill(t: &Theme) -> Color {
    tone(t, 0xffffff, 0x2b2d31)
}

pub(crate) fn menu_surface(t: &Theme) -> container::Style {
    container::Style::default()
        .background(menu_fill(t))
        .color(ink(t))
        .border(iced::border::rounded(12).width(1).color(hairline(t)))
        .shadow(iced::Shadow {
            color: Color::BLACK.scale_alpha(if t.extended_palette().is_dark {
                0.45
            } else {
                0.14
            }),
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
                                .color(search_outline(theme)),
                        )
                }),
            crate::fl!("markdown-search"),
        )
    }
}

/// Shortens a filename while keeping a steady suffix and its extension.
pub fn fit_name(content: &str, fits: impl FnMut(&str) -> bool) -> String {
    fit_filename(content, fits, false)
}

/// Narrow pills give the complete filename suffix priority over the head.
pub fn fit_tab_name(content: &str, fits: impl FnMut(&str) -> bool) -> String {
    fit_filename(content, fits, true)
}

fn fit_filename(content: &str, mut fits: impl FnMut(&str) -> bool, suffix_first: bool) -> String {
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
    if suffix_first && !fits(&elide(1, tail)) {
        let suffix = elide(0, tail);
        if fits(&suffix) {
            return suffix;
        }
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

pub(crate) fn note_ghost_surface(theme: &Theme) -> container::Style {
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
    fn document_reading_text_and_controls_meet_the_design_contrast() {
        for dark in [false, true] {
            let theme = crate::ui::scheme::theme(
                "Reading".into(),
                Color::from_rgb8(184, 87, 59),
                dark,
                true,
            );
            let bar_bg = tone(&theme, 0xf7f8f9, 0x222326);
            let page_bg = tone(&theme, 0xfbfaf8, 0x1e1f22);
            let body = tone(&theme, 0x2e3238, 0xe1e3e8);
            let code = tone(&theme, 0xeceef0, 0x2b2d31);
            let well = field(&theme);
            let menu = menu_fill(&theme);
            let selected = document::selected(&theme);
            let selection = selection_fill(&theme);
            for (label, foreground, background) in [
                ("body", body, page_bg),
                ("heading", title(&theme), bar_bg),
                ("subtitle", paper_hint(&theme), bar_bg),
                ("outline", ink(&theme), bar_bg),
                ("selected outline", document::link(&theme), selected),
                ("link", document::link(&theme), page_bg),
                ("search", field_hint(&theme), well),
                ("code", body, code),
                ("code comments", field_hint(&theme), code),
                (
                    "primary cta",
                    Color::WHITE,
                    cta_fill(&theme, button::Status::Active),
                ),
                ("accent badge", document::on_accent(&theme), accent(&theme)),
                (
                    "current match",
                    search_match_ink(&theme),
                    search_match(&theme, true),
                ),
                ("other matches", body, search_match(&theme, false)),
                ("table header", title(&theme), well),
                ("menu item", ink(&theme), menu),
                ("menu labels", document::menu_hint(&theme), menu),
                ("stepper", title(&theme), well),
                ("selected number", title(&theme), selection),
            ] {
                let ratio = contrast_ratio(foreground, background);
                assert!(ratio >= 4.5, "{label}, dark={dark}: {ratio:.3}");
            }
        }
    }

    #[test]
    fn small_text_hints_sit_just_above_four_point_five_contrast_in_both_themes() {
        for dark in [false, true] {
            let theme = crate::ui::scheme::theme(
                "Reading".into(),
                Color::from_rgb8(184, 87, 59),
                dark,
                true,
            );
            let bar_bg = tone(&theme, 0xf7f8f9, 0x222326);
            let field_bg = field(&theme);
            let paper_ratio = contrast_ratio(paper_hint(&theme), bar_bg);
            let field_ratio = contrast_ratio(field_hint(&theme), field_bg);
            assert!(
                (4.5..=5.5).contains(&paper_ratio),
                "dark={dark}: paper_hint contrast {paper_ratio:.3} should be in [4.5, 5.5]"
            );
            assert!(
                (4.5..=5.5).contains(&field_ratio),
                "dark={dark}: field_hint contrast {field_ratio:.3} should be in [4.5, 5.5]"
            );
            let expected_muted = if dark {
                Color::from_rgb8(0x5e, 0x62, 0x6b)
            } else {
                Color::from_rgb8(0xa3, 0xa8, 0xb0)
            };
            assert_eq!(muted(&theme), expected_muted);
        }
    }
}
