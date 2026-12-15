//! Shared pieces of the prev application.

#![cfg_attr(not(test), deny(clippy::disallowed_methods))]
#![cfg_attr(test, allow(clippy::disallowed_methods))]

#[cfg(target_os = "macos")]
pub mod color_sampler_macos;
pub mod control;
pub mod default_app;
pub mod dialog;
pub mod dnd;
#[cfg(target_os = "macos")]
mod dnd_macos;
#[cfg(windows)]
mod dnd_windows;
pub mod drag;
#[cfg(target_os = "macos")]
pub mod drag_preview_macos;
pub mod filetype;
pub mod i18n;
pub mod image;
pub mod info;
pub use scramble_ui::input;
#[cfg(unix)]
pub mod instance;
#[cfg(windows)]
#[path = "instance_windows.rs"]
pub mod instance;
#[cfg(target_os = "macos")]
pub mod lookup_macos;
pub mod markdown;
pub mod mcp;
#[cfg(target_os = "macos")]
pub mod menu_macos;
pub use scramble_ui::omarchy;
#[cfg(target_os = "macos")]
pub mod ask;
pub mod paste;
pub mod pdf;
pub mod portal;
pub mod preview_helper;
pub mod print;
#[cfg(target_os = "macos")]
mod print_macos;
#[cfg(windows)]
mod print_windows;
#[cfg(target_os = "macos")]
pub mod recents_macos;
pub mod rename;
#[cfg(target_os = "macos")]
pub mod rename_macos;
pub mod saving;
#[cfg(target_os = "macos")]
pub mod share_macos;
#[cfg(test)]
mod shared_file_model;
pub mod shortcuts;
#[cfg(target_os = "macos")]
#[expect(unsafe_code, reason = "Present the native macOS confirmation sheet before trashing files")]
pub mod trash_macos;
#[cfg(target_os = "macos")]
pub mod title_bar_macos;
pub mod ui;
// scramble-ui's layout macros, which follow the interface's direction,
// where prev's own were.
pub use scramble_ui::{column, line, row};

thread_local! {
    static AUTOSAVE_OVERRIDE: std::cell::Cell<Option<std::time::Duration>> = const { std::cell::Cell::new(None) };
}

fn autosave_delay(normal: std::time::Duration) -> std::time::Duration {
    AUTOSAVE_OVERRIDE.get().unwrap_or(normal)
}

// The headless driver is in the binary's tests, so the library is built
// without cfg(test). Capture the delay before dispatching to a worker.
#[doc(hidden)]
pub fn with_autosave_delay<T>(delay: std::time::Duration, run: impl FnOnce() -> T) -> T {
    struct Restore(Option<std::time::Duration>);
    impl Drop for Restore {
        fn drop(&mut self) {
            AUTOSAVE_OVERRIDE.set(self.0);
        }
    }
    let _restore = Restore(AUTOSAVE_OVERRIDE.replace(Some(delay)));
    run()
}
