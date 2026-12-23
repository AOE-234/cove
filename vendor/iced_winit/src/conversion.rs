//! Convert what [`winit`] tells into what iced takes, and back.

use crate::core::input_method;
use crate::core::keyboard::{self, Modifiers};
use crate::core::mouse;
use crate::core::theme;
use crate::core::window;
use crate::core::{Event, Point, Size};

use winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition};
use winit::event::{Ime, KeyEvent, MouseScrollDelta, WindowEvent};
use winit::window::{CursorIcon, Theme, WindowAttributes};

/// What a new window is like. Cove gives a window a size, a place and a least
/// size; the rest of [`window::Settings`] is as it is for all of them.
pub(crate) fn window_attributes(settings: &window::Settings, title: String) -> WindowAttributes {
    WindowAttributes {
        title,
        inner_size: logical_size(settings.size),
        min_inner_size: settings.min_size.map(logical_size),
        position: match settings.position {
            window::Position::Specific(position) => Some(desktop_position(position)),
            _ => None,
        },
    }
}

pub(crate) fn logical_size(size: Size) -> LogicalSize<f64> {
    LogicalSize::new(size.width, size.height).cast()
}

/// Converts what happened in a window of this scale, with these keys held.
pub fn window_event(event: WindowEvent, scale_factor: f32, modifiers: Modifiers) -> Option<Event> {
    Some(match event {
        WindowEvent::Resized(size) => {
            let size = size.to_logical(f64::from(scale_factor));

            Event::Window(window::Event::Resized(Size::new(size.width, size.height)))
        }
        WindowEvent::Moved(position) => {
            Event::Window(window::Event::Moved(desktop_point(position)))
        }
        WindowEvent::ScaleFactorChanged(scale_factor) => {
            Event::Window(window::Event::Rescaled(scale_factor as f32))
        }
        WindowEvent::CloseRequested => Event::Window(window::Event::CloseRequested),
        WindowEvent::Focused(true) => Event::Window(window::Event::Focused),
        WindowEvent::Focused(false) => Event::Window(window::Event::Unfocused),
        WindowEvent::CursorMoved(position) => Event::Mouse(mouse::Event::CursorMoved {
            position: cursor_position(position, scale_factor),
        }),
        WindowEvent::CursorEntered => Event::Mouse(mouse::Event::CursorEntered),
        WindowEvent::CursorLeft => Event::Mouse(mouse::Event::CursorLeft),
        WindowEvent::MouseInput { button, pressed } => Event::Mouse(if pressed {
            mouse::Event::ButtonPressed(button)
        } else {
            mouse::Event::ButtonReleased(button)
        }),
        WindowEvent::MouseWheel(delta) => Event::Mouse(mouse::Event::WheelScrolled {
            delta: match delta {
                MouseScrollDelta::LineDelta(x, y) => mouse::ScrollDelta::Lines { x, y },
                MouseScrollDelta::PixelDelta(position) => mouse::ScrollDelta::Pixels {
                    x: position.x as f32,
                    y: position.y as f32,
                },
            },
        }),
        WindowEvent::KeyboardInput(event) => Event::Keyboard(key_event(event, modifiers)),
        WindowEvent::ModifiersChanged(modifiers) => {
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers))
        }
        WindowEvent::Ime(event) => Event::InputMethod(match event {
            Ime::Enabled => input_method::Event::Opened,
            Ime::Preedit(content, part) => {
                input_method::Event::Preedit(content, part.map(|(start, end)| start..end))
            }
            Ime::Commit(content) => input_method::Event::Commit(content),
            Ime::Disabled => input_method::Event::Closed,
        }),
        // `Fingers` says what the mouse would do.
        WindowEvent::Touch(_) | WindowEvent::ThemeChanged(_) | WindowEvent::RedrawRequested => {
            return None;
        }
    })
}

fn key_event(event: KeyEvent, modifiers: Modifiers) -> keyboard::Event {
    let KeyEvent {
        physical_key,
        logical_key: modified_key,
        key_without_modifiers: key,
        text,
        location,
        pressed,
        repeat,
    } = event;

    if pressed {
        keyboard::Event::KeyPressed {
            key,
            modified_key,
            physical_key,
            location,
            modifiers,
            text: text.filter(|text| !text.chars().any(is_private_use)),
            repeat,
        }
    } else {
        keyboard::Event::KeyReleased {
            key,
            modified_key,
            physical_key,
            location,
            modifiers,
        }
    }
}

// See: https://en.wikipedia.org/wiki/Private_Use_Areas
fn is_private_use(c: char) -> bool {
    ('\u{E000}'..='\u{F8FF}').contains(&c)
}

/// Where the pointer is in a window of this scale, in points.
pub(crate) fn cursor_position(position: PhysicalPosition<f64>, scale_factor: f32) -> Point {
    let position = position.to_logical(f64::from(scale_factor));

    Point::new(position.x, position.y)
}

/// Where a window is on the desktop, in points. Each screen can have a scale
/// of its own, so the main screen's measures them all, and a place means the
/// same whichever screen the window is on.
pub(crate) fn desktop_point(position: PhysicalPosition<i32>) -> Point {
    let position = position.to_logical(prev_windows::display::main_scale());

    Point::new(position.x, position.y)
}

/// The place [`desktop_point`] gives, in pixels.
pub(crate) fn desktop_position(at: Point) -> PhysicalPosition<i32> {
    LogicalPosition::new(at.x, at.y).to_physical(prev_windows::display::main_scale())
}

pub(crate) fn theme_mode(theme: Theme) -> theme::Mode {
    match theme {
        Theme::Light => theme::Mode::Light,
        Theme::Dark => theme::Mode::Dark,
    }
}

pub(crate) fn window_theme(mode: theme::Mode) -> Option<Theme> {
    match mode {
        theme::Mode::None => None,
        theme::Mode::Light => Some(Theme::Light),
        theme::Mode::Dark => Some(Theme::Dark),
    }
}

/// The cursor for a [`mouse::Interaction`], or nothing for a hidden one.
pub(crate) fn mouse_interaction(interaction: mouse::Interaction) -> Option<CursorIcon> {
    use mouse::Interaction;

    Some(match interaction {
        Interaction::Hidden => return None,
        Interaction::None | Interaction::Idle => CursorIcon::Default,
        Interaction::ContextMenu => CursorIcon::ContextMenu,
        Interaction::Help => CursorIcon::Help,
        Interaction::Pointer => CursorIcon::Pointer,
        Interaction::Progress => CursorIcon::Progress,
        Interaction::Wait => CursorIcon::Wait,
        // Looks as over anything like it, but a finger drags it too: text
        // under the highlighter, a slider, and what moves or scrolls.
        Interaction::Cell => CursorIcon::Text,
        Interaction::Crosshair => CursorIcon::Crosshair,
        Interaction::Text => CursorIcon::Text,
        Interaction::Alias => CursorIcon::Alias,
        Interaction::Copy => CursorIcon::Copy,
        Interaction::Move => CursorIcon::Pointer,
        Interaction::AllScroll => CursorIcon::Default,
        Interaction::NoDrop => CursorIcon::NoDrop,
        Interaction::NotAllowed => CursorIcon::NotAllowed,
        Interaction::Grab => CursorIcon::Grab,
        Interaction::Grabbing => CursorIcon::Grabbing,
        Interaction::ResizingHorizontally => CursorIcon::EwResize,
        Interaction::ResizingVertically => CursorIcon::NsResize,
        Interaction::ResizingDiagonallyUp => CursorIcon::NeswResize,
        Interaction::ResizingDiagonallyDown => CursorIcon::NwseResize,
        Interaction::ResizingColumn => CursorIcon::ColResize,
        Interaction::ResizingRow => CursorIcon::RowResize,
        Interaction::ZoomIn => CursorIcon::ZoomIn,
        Interaction::ZoomOut => CursorIcon::ZoomOut,
    })
}
