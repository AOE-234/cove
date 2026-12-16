#![allow(clippy::disallowed_methods, reason = "Only disposable test files")]
extern crate prev_app as prev;

#[path = "common"]
mod app {
    include!("common/prelude.rs");
    use iced::{Color, Size, Theme};
    use prev::dnd::DragEvent;
    use prev::markdown::{self, MarkdownWindow};
    use prev::shortcuts::Action;
    use prev::ui;
    use prev::ui::Type;
    use prev_store::settings::{self, Appearance, Settings};
    use prev_test_kit::save as save_tests;
    use std::collections::BTreeMap;
    include!("common/inline.rs");
    mod place_tests {
        pub(super) use prev_test_kit::bookmark_file_lock;
        pub(super) use prev_test_kit::load_test_fonts;
    }
    mod assistant;
    mod drag_preview;
    mod premium_c_tests;
    mod reading_assistant;
    mod reading_places;
    mod rename_tests;
    mod settings_view;
    mod start;
    mod tab_move;
    mod tab_open;
    mod tools;
    mod window_drop {
        use super::*;
        pub(crate) use prev_app::app::window_drop::*;
        mod tests;
    }
}
