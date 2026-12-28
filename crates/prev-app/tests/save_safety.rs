#![allow(clippy::disallowed_methods, reason = "Only disposable test files")]
extern crate prev_app as prev;
use prev::External;

#[path = "common"]
mod app {
    include!("common/prelude.rs");
    use iced::Size;
    use prev::dnd::DragEvent;
    use prev::markdown;
    use prev::shortcuts::{self, Action};
    use prev_app::app::tab_open::OpenFrom;
    use prev_store::settings::Settings;
    mod corpus_tests;
    mod form_fields_tests;
    mod late_drop_tests;
    mod property_tests;
    mod save_tests;
    mod session;
    mod session_tests;
    mod rename_tests {
        pub(super) use prev_test_kit::save::submit_rename;
    }
    mod place_tests {
        pub(super) use prev_test_kit::bookmark_file_lock;
    }
    mod real_folder_tests;
    mod svg_export_tests;
    mod trash;
}
