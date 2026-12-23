//! What the application is told.

use std::time::Instant;

use iced_core::SmolStr;
use iced_core::keyboard::{self, Modifiers};
use iced_core::mouse;

use crate::dpi::{PhysicalPosition, PhysicalSize};
use crate::window::{Theme, WindowId};

/// What [`EventLoop::run`](crate::event_loop::EventLoop::run) hands over.
#[derive(Debug, Clone, PartialEq)]
pub enum Event<T> {
    /// The time asked for in
    /// [`ControlFlow::WaitUntil`](crate::event_loop::ControlFlow) has come.
    TimeReached,
    WindowEvent {
        window_id: WindowId,
        event: WindowEvent,
    },
    /// Sent with an [`EventLoopProxy`](crate::event_loop::EventLoopProxy).
    UserEvent(T),
    /// Windows has nothing more to tell for now.
    AboutToWait,
}

#[derive(Debug, Clone, PartialEq)]
pub enum WindowEvent {
    /// The size of the content. A minimized window keeps the one it had.
    Resized(PhysicalSize<u32>),
    /// The window's top left corner. A minimized window keeps the one it had.
    Moved(PhysicalPosition<i32>),
    CloseRequested,
    Focused(bool),
    KeyboardInput(KeyEvent),
    ModifiersChanged(Modifiers),
    Ime(Ime),
    CursorMoved(PhysicalPosition<f64>),
    CursorEntered,
    CursorLeft,
    MouseWheel(MouseScrollDelta),
    MouseInput {
        pressed: bool,
        button: mouse::Button,
    },
    Touch(Touch),
    /// The window is now on a screen of this scale. If that changes its size,
    /// `Resized` follows.
    ScaleFactorChanged(f64),
    /// Windows was set to light or dark.
    ThemeChanged(Theme),
    RedrawRequested,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyEvent {
    /// Which key of the keyboard, whatever its layout.
    pub physical_key: keyboard::key::Physical,
    /// What the key means with the modifiers held, Ctrl apart.
    pub logical_key: keyboard::Key,
    /// What the key means by itself, for shortcuts: an accent that waits for
    /// a letter is that accent's own character.
    pub key_without_modifiers: keyboard::Key,
    /// What was typed, Ctrl included.
    pub text: Option<SmolStr>,
    pub location: keyboard::Location,
    pub pressed: bool,
    /// Whether the key is only still held.
    pub repeat: bool,
}

/// Text being composed, as Japanese, Chinese and Korean are typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ime {
    Enabled,
    /// The text so far, and the part of it being chosen, in bytes. An empty
    /// text clears what was shown.
    Preedit(String, Option<(usize, usize)>),
    /// The finished text.
    Commit(String),
    Disabled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TouchPhase {
    Started,
    Moved,
    Ended,
    /// Windows took it for something else, or a pen is out of reach.
    Cancelled,
}

/// A finger or a pen on the screen, or a pen close above it, which moves
/// without having started.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Touch {
    /// The same for as long as it stays down.
    pub id: u64,
    pub phase: TouchPhase,
    /// Nowhere in particular once cancelled.
    pub location: PhysicalPosition<f64>,
    /// When it was there, however long the application was busy since.
    pub at: Instant,
    /// For a pen, the mouse button that it stands for.
    pub pen: Option<mouse::Button>,
}

/// How far a wheel or a touchpad moves the content: to the right and down is
/// more than nothing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MouseScrollDelta {
    LineDelta(f32, f32),
    PixelDelta(PhysicalPosition<f64>),
}
