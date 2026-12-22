//! Shared pieces of the prev application.

#![cfg_attr(not(test), deny(clippy::disallowed_methods))]
#![cfg_attr(test, allow(clippy::disallowed_methods))]

extern crate self as prev;

pub mod app;
pub use app::Prev;
pub mod control;
pub mod default_app;
pub mod drag_preview_macos;
pub use prev_photo_ui::image;
pub use scramble_ui::input;
pub mod instance;
#[cfg(feature = "mcp")]
pub mod mcp;
pub mod menu_macos;
pub use prev_pdf_ui::pdf;
#[cfg(test)]
mod shared_file_model;
pub use prev_chrome::*;
pub use prev_markdown as markdown;
#[expect(
    unsafe_code,
    reason = "Present the native macOS confirmation sheet before trashing files or restarting to update"
)]
pub mod trash_macos;
// scramble-ui's layout macros, which follow the interface's direction,
// where prev's own were.
pub use scramble_ui::line;

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use iced::futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender};

/// Events from background threads, delivered through a subscription.
#[derive(Debug, Clone)]
pub enum External {
    MemoryPressure,
    OpenPaths(Vec<PathBuf>),
    OpenRecentInNewTab(PathBuf),
    OpenRecentInNewWindow(PathBuf),
    OpenFinderInNewWindow,
    RecentsCleared,
    /// The Move to Trash warning with this number was answered: whether
    /// to move the files, and whether "Don't ask again" was ticked.
    TrashAnswered(u64, bool, bool),
    #[cfg(feature = "public-updates")]
    Updates(app::updates::Event),
    SystemQuitRequested,
    /// A menu bar item was chosen.
    Menu(prev::shortcuts::Action),
    RecordedKey(
        iced::window::Id,
        iced::keyboard::Key,
        iced::keyboard::Modifiers,
    ),
    /// File > Share chose a service for the front window's file, whose
    /// edits are to be written first.
    SaveForShare,
    Share(prev::share_macos::Event),
    Drag(prev::dnd::DragEvent),
    /// A request on the control channel, for `prev --mcp` and other
    /// clients.
    Control(prev::control::Call),
    /// What a window's assistant chat or one of its tool calls said.
    Assistant(app::DocId, app::assistant::Heard),
}

static EXTERNAL_EVENTS: Mutex<Option<UnboundedReceiver<External>>> = Mutex::new(None);
static EXTERNAL_SENDER: OnceLock<UnboundedSender<External>> = OnceLock::new();

/// Sends `event` to the app from any thread.
pub fn post(event: External) {
    if let Some(sender) = EXTERNAL_SENDER.get() {
        send(sender, event);
    }
}

pub const VERSION: &str = env!("COVE_VERSION");
pub const COMMIT: &str = env!("PREV_COMMIT");
pub const BUILT: &str = env!("PREV_BUILT");

/// Connect the launcher's platform handlers to the app subscription.
pub fn event_channel() -> UnboundedSender<External> {
    let (sender, receiver) = mpsc::unbounded();
    let _ = EXTERNAL_SENDER.set(sender.clone());
    *EXTERNAL_EVENTS.lock().unwrap() = Some(receiver);
    sender
}

pub fn send(sender: &UnboundedSender<External>, event: External) {
    let _ = sender.unbounded_send(event);
}

/// Hands the receiver to the subscription once.
fn external_events() -> impl iced::futures::Stream<Item = External> {
    let receiver = EXTERNAL_EVENTS.lock().unwrap().take();
    iced::futures::StreamExt::flatten(iced::futures::stream::iter(receiver))
}
