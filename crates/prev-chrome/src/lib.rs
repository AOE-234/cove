//! Shared reader controls and platform services.

#![cfg_attr(not(test), deny(clippy::disallowed_methods))]
#![cfg_attr(test, allow(clippy::disallowed_methods))]

pub mod bg;
pub mod bitmap_macos;
pub mod color_sampler_macos;
pub mod dialog;
pub mod dnd;
pub mod dnd_macos;
pub mod drag;
pub mod filetype;
pub mod i18n;
pub mod info;
pub mod memory_budget;
pub mod page_area;
pub mod paste;
pub mod picture_export;
pub mod portal;
pub mod print;
pub mod print_macos;
pub mod rename;
pub mod rotation;
pub mod saving;
pub mod tile_budget;
pub mod ui;
pub mod undo;
pub use scramble_ui::{column, delegate_widget, row};
pub use ui::shortcuts;

pub mod alerts_macos;
pub mod ask;
pub mod lookup_macos;
pub mod native_macos;
pub mod recents_macos;
pub mod rename_macos;
pub mod share_macos;
pub mod title_bar_macos;

thread_local! {
    static AUTOSAVE_OVERRIDE: std::cell::Cell<Option<std::time::Duration>> = const { std::cell::Cell::new(None) };
}

pub fn autosave_delay(normal: std::time::Duration) -> std::time::Duration {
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
