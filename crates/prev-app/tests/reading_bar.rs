#![allow(clippy::disallowed_methods, reason = "Only disposable test files")]
extern crate prev_app as prev;
use prev::External;

#[path = "common"]
mod app {
    include!("common/prelude.rs");
    use iced::widget::text;
    use iced::{Color, Element, Event, Size, Task};
    use prev::markdown;
    use prev::shortcuts::{self, Action};
    use prev::ui;
    use prev_store::settings::{Appearance, Settings};
    use prev_test_kit::save as save_tests;
    mod place_tests {
        use super::*;
        use iced::advanced::clipboard;
        use iced::advanced::renderer::Headless;
        use iced::{Rectangle, mouse};
        use iced_runtime::user_interface::{Cache, UserInterface};
        use prev::pdf::layout::ViewMode;
        use prev::pdf::viewer::PdfMessage;
        use prev_pdf::geometry::{Point, Rect};
        pub(super) use prev_test_kit::bookmark_file_lock;
        pub(super) use prev_test_kit::load_test_fonts;
        use prev_test_kit::place::*;
        mod reading_bar_tests;
    }
}
