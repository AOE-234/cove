//! The Menu, Minimize, Maximize and Close buttons at the ends of a window's
//! bar. Windows itself works them, with its Snap layouts over
//! Maximize; here they are only drawn, in the symbols and sizes of its own.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::Tree;
use iced::advanced::{Renderer as _, Text, Widget, renderer, text::Renderer as _};
use iced::{Color, Element, Fill, Font, Length, Point, Rectangle, Renderer, Size, Theme, mouse};
use prev_windows::window::{self, BUTTON_WIDTH, Button, Buttons};

/// Windows' own red under the pointer on Close.
const CLOSE: Color = Color::from_rgb8(0xc4, 0x2b, 0x1c);
const SYMBOL: f32 = 10.;

/// The buttons of the window `surface` over its top `height`, to lay on
/// top of everything else in it. In full screen only Menu is there.
pub fn over<'a, M: 'a>(surface: usize, height: f32, fullscreen: bool) -> Element<'a, M> {
    Element::new(Drawn {
        surface,
        height,
        fullscreen,
    })
}

/// The font Windows draws these with: a newer one since Windows 11.
fn font() -> Font {
    static FONT: std::sync::LazyLock<Font> = std::sync::LazyLock::new(|| {
        let fonts = prev_windows::files::system_root().join("Fonts");
        Font::with_name(if fonts.join("SegoeIcons.ttf").is_file() {
            "Segoe Fluent Icons"
        } else {
            "Segoe MDL2 Assets"
        })
    });
    *FONT
}

fn symbol(button: Button, maximized: bool) -> char {
    match button {
        Button::Menu => '\u{e700}',
        Button::Minimize => '\u{e921}',
        Button::Maximize if maximized => '\u{e923}',
        Button::Maximize => '\u{e922}',
        Button::Close => '\u{e8bb}',
    }
}

/// Where a button is in a bar `width` wide.
fn place(button: Button, width: f32) -> f32 {
    match button {
        Button::Menu => 0.,
        Button::Minimize => width - 3. * BUTTON_WIDTH,
        Button::Maximize => width - 2. * BUTTON_WIDTH,
        Button::Close => width - BUTTON_WIDTH,
    }
}

/// The colour behind a button, if any, and of its symbol.
fn colors(button: Button, now: Buttons, theme: &Theme) -> (Option<Color>, Color) {
    let scheme = super::Scheme::of(theme);
    let (over, down) = (now.over == Some(button), now.down == Some(button));
    if button == Button::Close && (over || down) {
        let back = if down { CLOSE.scale_alpha(0.9) } else { CLOSE };
        return (Some(back), Color::WHITE);
    }
    // Tints, not the scheme's own solid colours: the bar behind is darker
    // while a box such as Settings is open.
    let back = if down {
        Some(scheme.on_surface.scale_alpha(0.12))
    } else {
        over.then(|| scheme.on_surface.scale_alpha(0.08))
    };
    let ink = if now.active || over || down {
        scheme.on_surface
    } else {
        scheme.disabled
    };
    (back, ink)
}

struct Drawn {
    surface: usize,
    height: f32,
    fullscreen: bool,
}

impl<M> Widget<M, Theme, Renderer> for Drawn {
    fn size(&self) -> Size<Length> {
        Size::new(Fill, Length::Fixed(self.height))
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, Fill, self.height)
    }

    fn draw(
        &self,
        _: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let now = window::buttons(self.surface);
        let shown = [
            Button::Menu,
            Button::Minimize,
            Button::Maximize,
            Button::Close,
        ];
        for button in shown.into_iter().take(if self.fullscreen { 1 } else { 4 }) {
            let area = Rectangle {
                x: bounds.x + place(button, bounds.width),
                width: BUTTON_WIDTH,
                ..bounds
            };
            let (back, ink) = colors(button, now, theme);
            if let Some(back) = back {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: area,
                        snap: true,
                        ..Default::default()
                    },
                    back,
                );
            }
            // The menu's three lines are drawn a little larger, as in
            // Windows' own apps.
            let size = if button == Button::Menu {
                SYMBOL + 4.
            } else {
                SYMBOL
            };
            renderer.fill_text(
                Text {
                    content: symbol(button, now.maximized).to_string(),
                    bounds: area.size(),
                    size: size.into(),
                    line_height: iced::widget::text::LineHeight::Relative(1.),
                    font: font(),
                    align_x: iced::widget::text::Alignment::Center,
                    align_y: iced::alignment::Vertical::Center,
                    shaping: iced::widget::text::Shaping::Basic,
                    wrapping: iced::widget::text::Wrapping::None,
                },
                area.center(),
                ink,
                *viewport,
            );
            if button == Button::Close && now.edited {
                // Edits not yet written: a dot by the Close symbol.
                let side = 5.;
                let at = Point::new(area.center_x() + 8., area.center_y() - 8. - side);
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: Rectangle::new(at, Size::new(side, side)),
                        border: iced::border::rounded(side / 2.),
                        ..Default::default()
                    },
                    ink,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_turns_red_and_an_idle_window_fades_its_buttons() {
        let theme = Theme::Light;
        let idle = colors(Button::Close, Buttons::default(), &theme);
        let used = Buttons {
            active: true,
            ..Buttons::default()
        };
        assert_ne!(idle.1, colors(Button::Close, used, &theme).1);
        let over = Buttons {
            over: Some(Button::Close),
            ..used
        };
        assert_eq!(
            colors(Button::Close, over, &theme),
            (Some(CLOSE), Color::WHITE)
        );
        assert_eq!(colors(Button::Menu, over, &theme).0, None);
    }

    #[test]
    fn the_buttons_are_where_windows_looks_for_them() {
        assert_eq!(place(Button::Menu, 900.), 0.);
        assert_eq!(place(Button::Minimize, 900.), 900. - 138.);
        assert_eq!(place(Button::Close, 900.), 900. - 46.);
        assert_eq!(symbol(Button::Maximize, true), '\u{e923}');
    }
}
