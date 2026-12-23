use crate::conversion;
use crate::core::keyboard::Modifiers;
use crate::core::{Color, Size};
use crate::core::{mouse, theme, window};
use crate::graphics::Viewport;
use crate::program::{self, Program};

use winit::dpi::PhysicalPosition;
use winit::event::WindowEvent;
use winit::window::Window;

/// The state of the window of a [`Program`].
pub struct State<P: Program>
where
    P::Theme: theme::Base,
{
    title: String,
    viewport: Viewport,
    surface_version: u64,
    cursor_position: Option<PhysicalPosition<f64>>,
    modifiers: Modifiers,
    theme: Option<P::Theme>,
    theme_mode: theme::Mode,
    default_theme: P::Theme,
    style: theme::Style,
}

impl<P: Program> State<P>
where
    P::Theme: theme::Base,
{
    /// Creates a new [`State`] for the provided [`Program`]'s `window`.
    pub fn new(
        program: &program::Instance<P>,
        window_id: window::Id,
        window: &Window,
        system_theme: theme::Mode,
    ) -> Self {
        let title = program.title(window_id);
        let theme = program.theme(window_id);
        let theme_mode = theme.as_ref().map(theme::Base::mode).unwrap_or_default();
        let default_theme = <P::Theme as theme::Base>::default(system_theme);
        let style = program.style(theme.as_ref().unwrap_or(&default_theme));

        let viewport = {
            let physical_size = window.inner_size();

            Viewport::with_physical_size(
                Size::new(physical_size.width, physical_size.height),
                window.scale_factor() as f32,
            )
        };

        Self {
            title,
            viewport,
            surface_version: 0,
            cursor_position: None,
            modifiers: Modifiers::default(),
            theme,
            theme_mode,
            default_theme,
            style,
        }
    }

    pub fn viewport(&self) -> &Viewport {
        &self.viewport
    }

    pub fn surface_version(&self) -> u64 {
        self.surface_version
    }

    pub fn physical_size(&self) -> Size<u32> {
        self.viewport.physical_size()
    }

    pub fn logical_size(&self) -> Size<f32> {
        self.viewport.logical_size()
    }

    pub fn scale_factor(&self) -> f32 {
        self.viewport.scale_factor()
    }

    pub fn cursor(&self) -> mouse::Cursor {
        self.cursor_position
            .map(|cursor_position| {
                conversion::cursor_position(cursor_position, self.viewport.scale_factor())
            })
            .map(mouse::Cursor::Available)
            .unwrap_or(mouse::Cursor::Unavailable)
    }

    pub fn modifiers(&self) -> Modifiers {
        self.modifiers
    }

    pub fn theme(&self) -> &P::Theme {
        self.theme.as_ref().unwrap_or(&self.default_theme)
    }

    pub fn theme_mode(&self) -> theme::Mode {
        self.theme_mode
    }

    pub fn background_color(&self) -> Color {
        self.style.background_color
    }

    pub fn text_color(&self) -> Color {
        self.style.text_color
    }

    pub fn update(&mut self, program: &program::Instance<P>, window: &Window, event: &WindowEvent) {
        match event {
            WindowEvent::Resized(size) => {
                self.resize(
                    Size::new(size.width, size.height),
                    window.scale_factor() as f32,
                );
            }
            WindowEvent::ScaleFactorChanged(scale_factor) => {
                self.resize(self.viewport.physical_size(), *scale_factor as f32);
            }
            WindowEvent::CursorMoved(position) => {
                self.cursor_position = Some(*position);
            }
            WindowEvent::CursorLeft => {
                self.cursor_position = None;
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = *modifiers;
            }
            WindowEvent::ThemeChanged(theme) => {
                self.default_theme =
                    <P::Theme as theme::Base>::default(conversion::theme_mode(*theme));

                if self.theme.is_none() {
                    self.style = program.style(&self.default_theme);
                    window.request_redraw();
                }
            }
            _ => {}
        }
    }

    /// Windows tells of a size the window has already as it is shown and as
    /// it comes back from the taskbar, and all of it would be laid out anew.
    fn resize(&mut self, size: Size<u32>, scale_factor: f32) {
        if size != self.viewport.physical_size() || scale_factor != self.viewport.scale_factor() {
            self.viewport = Viewport::with_physical_size(size, scale_factor);
            self.surface_version += 1;
        }
    }

    pub fn synchronize(
        &mut self,
        program: &program::Instance<P>,
        window_id: window::Id,
        window: &Window,
    ) {
        // Update window title
        let new_title = program.title(window_id);

        if self.title != new_title {
            window.set_title(&new_title);
            self.title = new_title;
        }

        // Update theme and appearance
        self.theme = program.theme(window_id);
        self.style = program.style(self.theme());

        let new_mode = self
            .theme
            .as_ref()
            .map(theme::Base::mode)
            .unwrap_or_default();

        if self.theme_mode != new_mode {
            window.set_theme(conversion::window_theme(new_mode));

            // Assume the old mode matches the system one
            // We will be notified otherwise
            if new_mode == theme::Mode::None {
                self.default_theme = <P::Theme as theme::Base>::default(self.theme_mode);

                if self.theme.is_none() {
                    self.style = program.style(&self.default_theme);
                }
            }

            self.theme_mode = new_mode;
        }
    }
}
