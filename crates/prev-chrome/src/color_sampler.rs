//! The on-screen eyedropper: a magnifier over every screen, as Windows has
//! none of its own.

use iced::futures::channel::oneshot;

/// Starts picking a colour, and resolves to it, or to `None` when Escape
/// or a right-click calls it off.
pub fn start_sample() -> oneshot::Receiver<Option<[u8; 3]>> {
    // It keeps its thread busy until a colour is picked.
    crate::bg::spawn(prev_windows::sampler::pick)
}
