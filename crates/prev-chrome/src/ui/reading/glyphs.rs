use super::*;

/// The reading bar's icons. Their masks keep one baseline. Only the clear
/// columns at each side are removed, so the row can space the actual ink.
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
    Split,
    Bookmark,
    Bookmarked,
    AddNote,
    Undo,
    Redo,
    Select,
    Hand,
    ZoomOut,
    ZoomIn,
    RotateLeft,
    Laser,
    /// Edit on Markdown: a text cursor, so the pencil means Markup alone
    ///.
    Edit,
}
impl Glyph {
    pub(super) fn mask(self, scale: BarScale) -> &'static [u8] {
        macro_rules! window_mask {
            ($name:literal) => {
                match scale {
                    BarScale::Standard => {
                        include_bytes!(concat!("../reading_icons/", $name, ".mask")).as_slice()
                    }
                    BarScale::Windowed => {
                        include_bytes!(concat!("../reading_icons/window/", $name, ".mask"))
                            .as_slice()
                    }
                }
            };
        }
        match self {
            // Where these come from: PROVENANCE.txt beside them.
            Self::Sidebar => window_mask!("sidebar"),
            Self::Rotate => window_mask!("prev.rotate-right-crisp"),
            Self::Pen => window_mask!("pen"),
            Self::More => window_mask!("more"),
            Self::RotateLeft => window_mask!("prev.rotate-left-crisp"),
            Self::Laser => laser_glyph_mask(scale),
            _ => symbols::glyph_mask(self, scale).expect(DRAWN),
        }
    }

    pub fn width(self) -> f32 {
        self.width_at(BarScale::Standard)
    }
    pub fn width_at(self, scale: BarScale) -> f32 {
        self.mask(scale)[0] as f32 / 2.
    }
    pub fn image<'a, M: 'a>(self) -> Element<'a, M> {
        self.image_at(BarScale::Standard)
    }
    pub fn image_at<'a, M: 'a>(self, scale: BarScale) -> Element<'a, M> {
        self.image_at_opacity(scale, 1.)
    }

    pub fn image_at_opacity<'a, M: 'a>(self, scale: BarScale, opacity: f32) -> Element<'a, M> {
        Element::new(Mask(self.mask(scale), Some(opacity)))
    }
}

/// The box a window-bar icon's visible strokes fill, in the mask's pixels,
/// counting pixels at least a quarter opaque. Checks compare the drawn icon
/// with it to prove the icon keeps its own proportions, never stretched.
#[cfg(any(test, feature = "test-support"))]
pub fn window_ink_size(glyph: Glyph) -> Option<(u32, u32)> {
    let mask = glyph.mask(BarScale::Windowed);
    let (width, height) = (usize::from(mask[0]), usize::from(mask[1]));
    let alpha = mask.get(2..2 + width * height)?;
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    for (i, &a) in alpha.iter().enumerate() {
        if a >= 64 {
            let (x, y) = (i % width, i / width);
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x + 1);
            y1 = y1.max(y + 1);
        }
    }
    (x1 > x0 && y1 > y0).then(|| ((x1 - x0) as u32, (y1 - y0) as u32))
}

/// The new-tab or failed-save icon, sized to its ink.
pub fn tab_symbol<'a, M: 'a>(failed: bool) -> Element<'a, M> {
    Element::new(Mask(symbols::tab_mask(failed).expect(DRAWN), None))
}

/// The markup strip's tool icons.
#[derive(Debug, Copy, Clone, Eq, PartialEq, Hash)]
pub enum MarkGlyph {
    Pen,
    Eraser,
    EraserObject,
    Highlight,
    Text,
    Shape,
    Note,
    Sign,
    Redact,
}

impl MarkGlyph {
    pub fn image<'a, M: 'a>(self) -> Element<'a, M> {
        Element::new(Mask(symbols::mark_mask(self).expect(DRAWN), Some(1.)))
    }
}

/// Colour choice for [`symbol`].
#[derive(Debug, Copy, Clone)]
pub enum SymbolTint {
    Ink,
    Active,
    Hint,
    Error,
    Disabled,
    AlphaInk(f32),
}

impl SymbolTint {
    fn color(self, theme: &Theme) -> Color {
        let s = crate::ui::Scheme::of(theme);
        match self {
            Self::Ink => ink(theme),
            Self::Active => active_ink(theme),
            Self::Hint => s.hint,
            Self::Error => s.error,
            Self::Disabled => s.disabled,
            Self::AlphaInk(a) => ink(theme).scale_alpha(a),
        }
    }
}

/// One of the icons that go by Apple's names, in a colour of the live theme.
pub fn symbol<'a, M: 'a>(
    name: &'static str,
    _: crate::ui::Icon,
    point: f64,
    side_pt: usize,
    medium: bool,
    tint: SymbolTint,
) -> Element<'a, M> {
    symbol_tinted(
        name,
        point,
        side_pt,
        side_pt as f32,
        medium,
        move |theme| tint.color(theme),
        || 1.0,
    )
}

/// The Stroke Eraser's icon, `eraser` with a crisp × badge, `side_pt` points
/// across, for the Eraser options mode card.
pub fn stroke_eraser_icon<'a, M: 'a>(
    point: f64,
    side_pt: usize,
    tint: SymbolTint,
) -> Element<'a, M> {
    symbol_tinted(
        symbols::STROKE_ERASER,
        point,
        side_pt,
        side_pt as f32,
        false,
        move |theme| tint.color(theme),
        || 1.0,
    )
}

/// One of the icons that go by Apple's names, centred in a `box_side` square,
/// its colour and opacity asked for on each frame.
pub fn symbol_tinted<'a, M: 'a>(
    name: &'static str,
    point: f64,
    side_pt: usize,
    box_side: f32,
    medium: bool,
    tint: impl Fn(&Theme) -> Color + 'a,
    opacity: impl Fn() -> f32 + 'a,
) -> Element<'a, M> {
    Element::new(SymbolBox {
        name,
        medium,
        point,
        side_pt,
        box_side,
        tint: Box::new(tint),
        opacity: Box::new(opacity),
    })
}

struct SymbolBox<'a> {
    name: &'static str,
    medium: bool,
    point: f64,
    side_pt: usize,
    box_side: f32,
    tint: Box<dyn Fn(&Theme) -> Color + 'a>,
    opacity: Box<dyn Fn() -> f32 + 'a>,
}

impl<M> iced::advanced::Widget<M, Theme, iced::Renderer> for SymbolBox<'_> {
    fn size(&self) -> iced::Size<Length> {
        iced::Size::new(Length::Fixed(self.box_side), Length::Fixed(self.box_side))
    }

    fn layout(
        &mut self,
        _: &mut iced::advanced::widget::Tree,
        _: &iced::Renderer,
        _: &iced::advanced::layout::Limits,
    ) -> iced::advanced::layout::Node {
        iced::advanced::layout::Node::new(iced::Size::new(self.box_side, self.box_side))
    }

    fn draw(
        &self,
        _: &iced::advanced::widget::Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        _: &iced::advanced::renderer::Style,
        layout: iced::advanced::Layout<'_>,
        _: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::image::Renderer as _;
        let color = (self.tint)(theme);
        let handle =
            symbols::tinted_symbol(self.name, self.point, self.side_pt, self.medium, color);
        let Some(handle) = handle else {
            return;
        };
        let bounds = layout.bounds();
        let side = self.side_pt as f32;
        let rect = Rectangle::new(
            iced::Point::new(
                bounds.x + (bounds.width - side) * 0.5,
                bounds.y + (bounds.height - side) * 0.5,
            ),
            iced::Size::new(side, side),
        );
        // A symbol scrolled past a clipped list (the Previews drawer) stays
        // inside it: the image's own clip is not honoured by every renderer.
        let (Some(clip), Some(layer)) =
            (rect.intersection(viewport), bounds.intersection(viewport))
        else {
            return;
        };
        use iced::advanced::Renderer as _;
        renderer.with_layer(layer, |renderer| {
            renderer.draw_image(
                iced::advanced::image::Image::new(handle)
                    .filter_method(iced::widget::image::FilterMethod::Linear)
                    .opacity((self.opacity)()),
                rect,
                clip,
            );
        });
    }
}

struct Mask(&'static [u8], Option<f32>);

/// Every icon is in the bundled fonts, which a test goes through.
const DRAWN: &str = "icons.bin holds every icon";

/// The four places the Laser picture appears: Standard bar, Windowed (PDF)
/// bar, and the 15 pt and 18 pt square tiles (Laser strip, ⋯ menu tray).
#[derive(Clone, Copy)]
enum LaserSlot {
    Standard,
    Windowed,
    Small15,
    Small18,
}

impl LaserSlot {
    /// (mask width px, mask height px, drawing box px, centre row px)
    fn frame(self) -> (usize, usize, f32, f32) {
        match self {
            Self::Standard => (34, 52, 28.0, 26.0),
            Self::Windowed => (46, 70, 36.0, 35.0),
            Self::Small15 => (30, 30, 25.0, 15.0),
            Self::Small18 => (36, 36, 30.0, 18.0),
        }
    }
}

/// The Laser picture as an alpha mask, two pixels to the point.
/// The bar masks keep only their drawn width, like the
/// system-symbol masks beside them, so the bar spaces the Laser by its ink.
fn laser_mask(slot: LaserSlot) -> &'static [u8] {
    use std::sync::OnceLock;
    static CACHE: [OnceLock<Vec<u8>>; 4] = [const { OnceLock::new() }; 4];
    CACHE[slot as usize]
        .get_or_init(|| {
            let (w, h, side, cy) = slot.frame();
            // Drawn about a tenth larger than the drawing box so its ink
            // matches the 34 to 38 px Light symbols beside it.
            let mask = rasterize_sdf(w, h, side * 1.12, cy, laser_beam);
            match slot {
                LaserSlot::Standard | LaserSlot::Windowed => trim_sides(&mask),
                LaserSlot::Small15 | LaserSlot::Small18 => mask,
            }
        })
        .as_slice()
}

fn laser_glyph_mask(scale: BarScale) -> &'static [u8] {
    match scale {
        BarScale::Standard => laser_mask(LaserSlot::Standard),
        BarScale::Windowed => laser_mask(LaserSlot::Windowed),
    }
}

/// Stroke half-width in drawing-box units (the box spans -1..1), matched to
/// the Light symbols beside the Laser.
const LASER_STROKE: f32 = 0.062;

fn sd_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let (vx, vy) = (bx - ax, by - ay);
    let (wx, wy) = (px - ax, py - ay);
    let len2 = vx * vx + vy * vy;
    let t = if len2 > 0.0 {
        ((wx * vx + wy * vy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (wx - t * vx).hypot(wy - t * vy)
}

/// The Laser picture: a slim outlined pointer pen at the lower left shines a
/// short beam onto a small solid dot at the upper right.
fn laser_beam(x: f32, y: f32) -> f32 {
    // Pointer body: an outlined capsule on the 45° diagonal.
    let body_r = 0.17;
    let body = (sd_segment(x, y, -0.74, 0.74, -0.22, 0.22) - body_r).abs() - LASER_STROKE;
    // Beam with a clear gap at each end.
    let beam = sd_segment(x, y, 0.04, -0.04, 0.33, -0.33) - LASER_STROKE;
    let dot = (x - 0.60).hypot(y + 0.60) - 0.22;
    body.min(beam).min(dot)
}

/// Draws a shape given as a signed distance (negative inside, in drawing-box
/// units) into an alpha mask with 8×8 supersampling.
fn rasterize_sdf(
    w: usize,
    h: usize,
    glyph_side: f32,
    cy_px: f32,
    shape: fn(f32, f32) -> f32,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(2 + w * h);
    out.push(w as u8);
    out.push(h as u8);
    let cx = w as f32 * 0.5;
    let half = glyph_side * 0.5;
    const N: usize = 8;
    for py in 0..h {
        for px in 0..w {
            let mut sum = 0usize;
            for sy in 0..N {
                for sx in 0..N {
                    let fx = (px as f32 + (sx as f32 + 0.5) / N as f32 - cx) / half;
                    let fy = (py as f32 + (sy as f32 + 0.5) / N as f32 - cy_px) / half;
                    if shape(fx, fy) <= 0.0 {
                        sum += 1;
                    }
                }
            }
            out.push(((sum as f32 / (N * N) as f32) * 255.0).round() as u8);
        }
    }
    out
}

/// Drops fully clear columns at each side, as the system-symbol masks do,
/// so the bar spaces the Laser by its ink like its neighbours.
fn trim_sides(mask: &[u8]) -> Vec<u8> {
    let (w, h) = (usize::from(mask[0]), usize::from(mask[1]));
    let alpha = &mask[2..];
    let used = |x: usize| (0..h).any(|y| alpha[y * w + x] > 8);
    let (Some(x0), Some(x1)) = ((0..w).find(|&x| used(x)), (0..w).rfind(|&x| used(x))) else {
        return mask.to_vec();
    };
    let nw = x1 + 1 - x0;
    let mut out = vec![nw as u8, h as u8];
    for y in 0..h {
        out.extend_from_slice(&alpha[y * w + x0..=y * w + x1]);
    }
    out
}

/// The Laser picture's mask at the Windowed (PDF) bar size and at the 18 pt
/// tile size, for its pin test.
#[cfg(any(test, feature = "test-support"))]
pub fn laser_pin_masks() -> (&'static [u8], &'static [u8]) {
    (
        laser_mask(LaserSlot::Windowed),
        laser_mask(LaserSlot::Small18),
    )
}

/// Square minimalist Laser Pointer icon sized to `side_pt` logical points,
/// tinted with `tint` (for the Laser control strip and Overflow menu).
pub fn laser_icon<'a, M: 'a>(side_pt: usize, tint: SymbolTint) -> Element<'a, M> {
    let mask: &'static [u8] = if side_pt <= 15 {
        laser_mask(LaserSlot::Small15)
    } else {
        laser_mask(LaserSlot::Small18)
    };
    container(Element::new(Mask(mask, None)))
        .width(side_pt as f32)
        .height(side_pt as f32)
        .center(side_pt as f32)
        .style(move |theme| container::Style::default().color(tint.color(theme)))
        .into()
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
            // Icons that fade from one colour to another leave the rest behind.
            if cache.len() >= symbols::TINTED_LIMIT {
                cache.clear();
            }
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
        // Never stretch the picture to a box of another shape: keep its own
        // width-to-height ratio at the scale of the side the box honoured,
        // centred in the box. The Markdown Cursor and Hand buttons are
        // shorter than their 35 pt window-bar pictures; drawn this way their
        // ink keeps its natural size and still fits inside the button.
        let bounds = layout.bounds();
        let (natural_w, natural_h) = (self.0[0] as f32 / 2., self.0[1] as f32 / 2.);
        let scale = (bounds.width / natural_w).max(bounds.height / natural_h);
        let size = Size::new(natural_w * scale, natural_h * scale);
        let drawn = Rectangle::new(
            iced::Point::new(
                bounds.center_x() - size.width / 2.,
                bounds.center_y() - size.height / 2.,
            ),
            size,
        );
        renderer.draw_image(
            Image::new(handle).opacity(self.1.unwrap_or(style.text_color.a)),
            drawn,
            *viewport,
        );
    }
}
