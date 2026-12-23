//! Cove's windows, and what the mouse, the keys and the fingers do in them:
//! winit 0.30.13 with only what Cove uses, for Windows 10 1903 and later.

pub use dpi;
pub use raw_window_handle;

pub mod event;
pub mod event_loop;
pub mod platform;
pub mod window;

mod ime;
mod keyboard;
mod layout;
mod messages;
mod monitor;
mod runner;
mod state;
mod theme;
mod wheel;

/// `text` as Windows takes it, with a zero at its end.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}
