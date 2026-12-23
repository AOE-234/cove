#![allow(clippy::disallowed_methods, reason = "Only disposable test files")]
extern crate prev_app as prev;
#[path = "../../test_rng.rs"]
mod random;
use prev::External;

#[path = "common"]
mod app {
    include!("common/prelude.rs");
    use iced::{Color, Element, Event, Size, Task, Theme};
    use prev::markdown;
    use prev::shortcuts::{self, Action};
    use prev::ui;
    use prev::ui::Icon;
    use prev_store::settings::{self, Settings};
    #[path = "corpus_driver.rs"]
    mod corpus_tests;
    use prev_test_kit::save as save_tests;
    mod window_drop {
        use super::*;
        pub(crate) use prev_app::app::window_drop::*;
        #[path = "drop_invariants.rs"]
        mod tests;
    }
    mod place_tests {
        use super::*;
        use iced::advanced::clipboard;
        use iced::advanced::renderer::Headless;
        use iced::advanced::widget::operation::{Operation, Outcome};
        use iced::{Rectangle, Vector, mouse};
        use iced_runtime::user_interface::{Cache, UserInterface};
        use prev::pdf::viewer::PdfMessage;
        use prev_pdf::geometry::{Point, Rect};
        pub(super) use prev_test_kit::bookmark_file_lock;
        pub(super) use prev_test_kit::load_test_fonts;
        use prev_test_kit::place::*;
        mod laser;
        mod reading_bar_tests {
            use super::*;
            use prev_test_kit::reading::*;
            use std::time::{Duration, Instant};
            #[path = "notes_driver.rs"]
            mod cove_05_pkg_a;
            #[path = "formats_invariants.rs"]
            mod other_formats;
            mod ui_invariants;
        }
    }
}
