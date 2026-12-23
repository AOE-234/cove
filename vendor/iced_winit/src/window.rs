mod state;

use state::State;

pub use crate::core::window::{Event, Id, RedrawRequest, Settings};

use crate::conversion;
use crate::core;
use crate::core::alignment;
use crate::core::input_method;
use crate::core::mouse;
use crate::core::renderer;
use crate::core::text;
use crate::core::theme;
use crate::core::time::Instant;
use crate::core::{Color, InputMethod, Padding, Point, Rectangle, Size, Text, Vector};
use crate::fingers::Fingers;
use crate::graphics::Compositor;
use crate::program::{self, Program};

use winit::dpi::LogicalPosition;
use winit::event::{Touch, WindowEvent};
use winit::event_loop::ControlFlow;

use std::collections::BTreeMap;
use std::sync::Arc;

pub struct WindowManager<P, C>
where
    P: Program,
    C: Compositor<Renderer = P::Renderer>,
    P::Theme: theme::Base,
{
    aliases: BTreeMap<winit::window::WindowId, Id>,
    entries: BTreeMap<Id, Window<P, C>>,
}

impl<P, C> WindowManager<P, C>
where
    P: Program,
    C: Compositor<Renderer = P::Renderer>,
    P::Theme: theme::Base,
{
    pub fn new() -> Self {
        Self {
            aliases: BTreeMap::new(),
            entries: BTreeMap::new(),
        }
    }

    pub fn insert(
        &mut self,
        id: Id,
        window: Arc<winit::window::Window>,
        program: &program::Instance<P>,
        compositor: &mut C,
        system_theme: theme::Mode,
    ) -> &mut Window<P, C> {
        let state = State::new(program, id, &window, system_theme);
        let surface_size = state.physical_size();
        let surface_version = state.surface_version();
        let surface =
            compositor.create_surface(window.clone(), surface_size.width, surface_size.height);
        let renderer = compositor.create_renderer();

        let _ = self.aliases.insert(window.id(), id);

        let _ = self.entries.insert(
            id,
            Window {
                raw: window,
                state,
                fingers: Fingers::default(),
                surface,
                surface_version,
                renderer,
                mouse_interaction: mouse::Interaction::None,
                redraw_at: None,
                preedit: None,
                caret: None,
            },
        );

        self.entries
            .get_mut(&id)
            .expect("Get window that was just inserted")
    }

    /// Gives up everything the windows draw with, which `old` shares, and
    /// then gives each window its own again, from what `make` makes.
    pub async fn draw_anew<E>(
        &mut self,
        old: C,
        make: impl AsyncFnOnce(Arc<winit::window::Window>) -> Result<C, E>,
    ) -> Result<C, E> {
        // Windows lets one thing at a time draw in a window, so all of the
        // old goes before any of the new is made.
        let mut kept = Vec::new();
        while let Some((id, window)) = self.entries.pop_first() {
            let Window {
                raw,
                state,
                fingers,
                mouse_interaction,
                surface,
                surface_version,
                renderer,
                redraw_at,
                preedit,
                caret,
            } = window;
            drop((surface, renderer));
            kept.push((id, raw.clone(), move |compositor: &mut C| {
                let size = state.physical_size();
                Window {
                    surface: compositor.create_surface(raw.clone(), size.width, size.height),
                    renderer: compositor.create_renderer(),
                    raw,
                    state,
                    fingers,
                    mouse_interaction,
                    surface_version,
                    redraw_at,
                    preedit,
                    caret,
                }
            }));
        }
        drop(old);
        let window = kept.first().expect("a window is being drawn").1.clone();
        let mut compositor = make(window).await?;
        for (id, raw, again) in kept {
            let _ = self.entries.insert(id, again(&mut compositor));
            raw.request_redraw();
        }
        Ok(compositor)
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn is_idle(&self) -> bool {
        self.entries
            .values()
            .all(|window| window.redraw_at.is_none())
    }

    /// How long to wait for something to happen.
    pub fn flow(&self) -> ControlFlow {
        self.entries
            .values()
            .filter_map(|window| window.redraw_at)
            .min()
            .map_or(ControlFlow::Wait, ControlFlow::WaitUntil)
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (Id, &mut Window<P, C>)> {
        self.entries.iter_mut().map(|(k, v)| (*k, v))
    }

    pub fn get(&self, id: Id) -> Option<&Window<P, C>> {
        self.entries.get(&id)
    }

    pub fn get_mut(&mut self, id: Id) -> Option<&mut Window<P, C>> {
        self.entries.get_mut(&id)
    }

    pub fn get_mut_alias(
        &mut self,
        id: winit::window::WindowId,
    ) -> Option<(Id, &mut Window<P, C>)> {
        let id = self.aliases.get(&id).copied()?;

        Some((id, self.get_mut(id)?))
    }

    pub fn remove(&mut self, id: Id) -> Option<Window<P, C>> {
        let window = self.entries.remove(&id)?;
        let _ = self.aliases.remove(&window.raw.id());

        Some(window)
    }
}

pub struct Window<P, C>
where
    P: Program,
    C: Compositor<Renderer = P::Renderer>,
    P::Theme: theme::Base,
{
    pub raw: Arc<winit::window::Window>,
    pub state: State<P>,
    pub fingers: Fingers,
    pub mouse_interaction: mouse::Interaction,
    pub surface: C::Surface,
    pub surface_version: u64,
    pub renderer: P::Renderer,
    pub redraw_at: Option<Instant>,
    preedit: Option<Preedit<P::Renderer>>,
    /// Where text is being typed.
    caret: Option<Rectangle>,
}

impl<P, C> Window<P, C>
where
    P: Program,
    C: Compositor<Renderer = P::Renderer>,
    P::Theme: theme::Base,
{
    pub fn position(&self) -> Option<Point> {
        self.raw.outer_position().map(conversion::desktop_point)
    }

    /// Notes what Windows, or a finger, did in the window, and says what the
    /// widgets are to hear of it, with where the pointer is now.
    pub fn take_in(
        &mut self,
        id: Id,
        event: WindowEvent,
        program: &program::Instance<P>,
    ) -> Option<(Id, core::Event, mouse::Cursor)> {
        self.state.update(program, &self.raw, &event);
        let event =
            conversion::window_event(event, self.state.scale_factor(), self.state.modifiers())?;
        Some((id, event, self.state.cursor()))
    }

    /// What the widgets are to hear of what a finger or a pen did.
    pub fn touched(
        &mut self,
        id: Id,
        touch: Touch,
        program: &program::Instance<P>,
    ) -> Vec<(Id, core::Event, mouse::Cursor)> {
        let does = self.fingers.touched(
            touch,
            self.mouse_interaction,
            self.state.modifiers(),
            self.state.scale_factor().into(),
        );
        let heard = does
            .into_iter()
            .filter_map(|event| self.take_in(id, event, program))
            .collect();
        self.follow_fingers();
        heard
    }

    /// Goes on with what the fingers set going, and has Cove find the button
    /// held where one of them holds it.
    pub fn follow_fingers(&self) {
        if self.fingers.goes_on() {
            self.raw.request_redraw();
        }
        let scale = f64::from(self.state.scale_factor());
        let held = self
            .state
            .cursor()
            .position()
            .filter(|_| self.fingers.hold());
        prev_windows::pointer::set_stand_in(
            self.raw.id().into(),
            held.map(|at| (f64::from(at.x) * scale, f64::from(at.y) * scale)),
        );
    }

    pub fn request_redraw(&mut self, redraw_request: RedrawRequest) {
        match redraw_request {
            RedrawRequest::NextFrame => {
                self.raw.request_redraw();
                self.redraw_at = None;
            }
            RedrawRequest::At(at) => {
                self.redraw_at = Some(at);
            }
            RedrawRequest::Wait => {}
        }
    }

    pub fn request_input_method(&mut self, input_method: InputMethod) {
        match input_method {
            InputMethod::Disabled => {
                self.disable_ime();
            }
            InputMethod::Enabled {
                cursor, preedit, ..
            } => {
                self.enable_ime(cursor);

                if let Some(preedit) = preedit {
                    if preedit.content.is_empty() {
                        self.preedit = None;
                    } else {
                        let mut overlay = self.preedit.take().unwrap_or_else(Preedit::new);

                        overlay.update(
                            cursor,
                            &preedit,
                            self.state.background_color(),
                            &self.renderer,
                        );

                        self.preedit = Some(overlay);
                    }
                } else {
                    self.preedit = None;
                }
            }
        }
    }

    pub fn update_mouse(&mut self, interaction: mouse::Interaction, input: &crate::input::Batch) {
        input.dispatch_cursor(
            &mut self.mouse_interaction,
            interaction,
            |icon| self.raw.set_cursor(icon),
            |visible| self.raw.set_cursor_visible(visible),
        );
    }

    pub fn draw_preedit(&mut self) {
        if let Some(preedit) = &self.preedit {
            preedit.draw(
                &mut self.renderer,
                self.state.text_color(),
                self.state.background_color(),
                &Rectangle::new(Point::ORIGIN, self.state.viewport().logical_size()),
            );
        }
    }

    fn enable_ime(&mut self, cursor: Rectangle) {
        if self.caret.is_none() {
            self.raw.set_ime_allowed(true);
        }

        if self.caret != Some(cursor) {
            self.raw.set_ime_cursor_area(
                LogicalPosition::new(cursor.x, cursor.y).cast(),
                conversion::logical_size(cursor.size()),
            );

            self.caret = Some(cursor);
        }
    }

    fn disable_ime(&mut self) {
        if self.caret.is_some() {
            self.raw.set_ime_allowed(false);
            self.caret = None;
        }

        self.preedit = None;
    }
}

struct Preedit<Renderer>
where
    Renderer: text::Renderer,
{
    position: Point,
    content: Renderer::Paragraph,
    spans: Vec<text::Span<'static, (), Renderer::Font>>,
}

impl<Renderer> Preedit<Renderer>
where
    Renderer: text::Renderer,
{
    fn new() -> Self {
        Self {
            position: Point::ORIGIN,
            spans: Vec::new(),
            content: Renderer::Paragraph::default(),
        }
    }

    fn update(
        &mut self,
        cursor: Rectangle,
        preedit: &input_method::Preedit,
        background: Color,
        renderer: &Renderer,
    ) {
        self.position = cursor.position() + Vector::new(0.0, cursor.height);

        let background = Color {
            a: 1.0,
            ..background
        };

        let spans = match &preedit.selection {
            Some(selection) => {
                vec![
                    text::Span::new(&preedit.content[..selection.start]),
                    text::Span::new(if selection.start == selection.end {
                        "\u{200A}"
                    } else {
                        &preedit.content[selection.start..selection.end]
                    })
                    .color(background),
                    text::Span::new(&preedit.content[selection.end..]),
                ]
            }
            _ => vec![text::Span::new(&preedit.content)],
        };

        if spans != self.spans.as_slice() {
            use text::Paragraph as _;

            self.content = Renderer::Paragraph::with_spans(Text {
                content: &spans,
                bounds: Size::INFINITE,
                size: preedit.text_size.unwrap_or_else(|| renderer.default_size()),
                line_height: text::LineHeight::default(),
                font: renderer.default_font(),
                align_x: text::Alignment::Default,
                align_y: alignment::Vertical::Top,
                shaping: text::Shaping::Advanced,
                wrapping: text::Wrapping::None,
            });

            self.spans.clear();
            self.spans
                .extend(spans.into_iter().map(text::Span::to_static));
        }
    }

    fn draw(&self, renderer: &mut Renderer, color: Color, background: Color, viewport: &Rectangle) {
        use text::Paragraph as _;

        if self.content.min_width() < 1.0 {
            return;
        }

        let mut bounds = Rectangle::new(
            self.position - Vector::new(0.0, self.content.min_height()),
            self.content.min_bounds(),
        );

        bounds.x = bounds
            .x
            .max(viewport.x)
            .min(viewport.x + viewport.width - bounds.width);

        bounds.y = bounds
            .y
            .max(viewport.y)
            .min(viewport.y + viewport.height - bounds.height);

        renderer.with_layer(bounds, |renderer| {
            let background = Color {
                a: 1.0,
                ..background
            };

            renderer.fill_quad(
                renderer::Quad {
                    bounds,
                    ..Default::default()
                },
                background,
            );

            renderer.fill_paragraph(&self.content, bounds.position(), color, bounds);

            const UNDERLINE: f32 = 2.0;

            renderer.fill_quad(
                renderer::Quad {
                    bounds: bounds.shrink(Padding {
                        top: bounds.height - UNDERLINE,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                color,
            );

            for span_bounds in self.content.span_bounds(1) {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: span_bounds + (bounds.position() - Point::ORIGIN),
                        ..Default::default()
                    },
                    color,
                );
            }
        });
    }
}
