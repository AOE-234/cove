// Never send simulated drags, quit replies or trash prompts to the desktop.
#[cfg(not(headless))]
compile_error!("App tests require prev-chrome/test-support and isolated storage");

use prev_test_kit::prelude::*;
