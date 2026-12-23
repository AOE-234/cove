#![allow(clippy::disallowed_methods, reason = "Only disposable test files")]
extern crate prev_app as prev;

#[path = "common"]
mod app {
    include!("common/prelude.rs");
    use iced::{Event, Size};
    use prev::markdown;
    use prev::shortcuts::Action;
    use prev::ui;
    use prev_store::settings::Settings;
    use prev_test_kit::save as save_tests;
    mod tests {
        use super::*;
        include!("common/bare.rs");
    }
    mod place_tests;
}
