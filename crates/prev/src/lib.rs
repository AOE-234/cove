//! Compatibility exports for the launcher, native checks and prev-speed.

#![cfg_attr(not(test), deny(clippy::disallowed_methods))]
#![cfg_attr(test, allow(clippy::disallowed_methods))]

pub mod crash_note;
pub use prev_app::*;
