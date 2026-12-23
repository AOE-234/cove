//! One layout of the real app. Run operations, inspect input or draw without
//! dispatching messages. Each probe returns its widget state to the window.
use crate::AppHarness;
use iced::advanced::{clipboard, renderer::Headless, widget::Operation};
use iced::{Color, Event, Size, Theme, mouse, window};
use iced_runtime::user_interface::{State, UserInterface};
use prev::app::Message;
use std::time::Instant;

pub struct UiProbe<'a> {
    view: UserInterface<'a, Message, Theme, iced::Renderer>,
    renderer: &'a mut iced::Renderer,
    pointer: mouse::Cursor,
    size: Size,
}

impl AppHarness {
    pub fn probe<R>(&mut self, inspect: impl FnOnce(&mut UiProbe<'_>) -> R) -> R {
        let view = UserInterface::build(
            self.prev.view(self.id),
            self.size,
            self.cache.take().unwrap_or_default(),
            &mut self.renderer,
        );
        let mut probe = UiProbe {
            view,
            renderer: &mut self.renderer,
            pointer: self.pointer,
            size: self.size,
        };
        let result = inspect(&mut probe);
        self.cache = Some(probe.view.into_cache());
        result
    }

    pub fn operate(&mut self, op: &mut dyn Operation) {
        self.probe(|probe| probe.view.operate(probe.renderer, op));
    }
}

impl UiProbe<'_> {
    pub fn update(
        &mut self,
        events: &[Event],
        messages: &mut Vec<Message>,
    ) -> (State, Vec<iced::event::Status>) {
        self.view.update(
            events,
            self.pointer,
            self.renderer,
            &mut clipboard::Null,
            messages,
        )
    }

    pub fn cursor(&mut self, at: mouse::Cursor) -> mouse::Interaction {
        let (state, _) =
            self.view
                .update(&[], at, self.renderer, &mut clipboard::Null, &mut vec![]);
        match state {
            State::Updated {
                mouse_interaction, ..
            } => mouse_interaction,
            _ => panic!("expected a settled canvas"),
        }
    }

    pub fn draw(&mut self, theme: &Theme, text_color: Color) {
        self.view.draw(
            self.renderer,
            theme,
            &iced::advanced::renderer::Style { text_color },
            self.pointer,
        );
    }

    pub fn redraw(&mut self, now: Instant, theme: &Theme, text_color: Color) -> State {
        let (state, _) = self.update(
            &[Event::Window(window::Event::RedrawRequested(now))],
            &mut vec![],
        );
        self.draw(theme, text_color);
        state
    }

    /// Rasterize the current drawing at 2×. A shorter height crops the
    /// screenshot while preserving the whole window's layout.
    pub fn render_rgba(&mut self, theme: &Theme, height: f32) -> (u32, u32, Vec<u8>) {
        let px = Size::new((self.size.width * 2.) as u32, (height * 2.) as u32);
        let rgba = self.renderer.screenshot(px, 2., theme.palette().background);
        (px.width, px.height, rgba)
    }
}
