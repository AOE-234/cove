//! Restores blurred, shaken, grainy, faint and badly compressed pictures.
//!
//! First find out what happened to the picture (`look`), then undo exactly
//! that (`solve`), and keep every pixel within what its surroundings allow
//! (`limits`). Print, photographs, dark slides and pencil take the same road.
mod alpha;
mod blur;
mod clean;
mod fft;
mod fine;
mod limits;
mod look;
mod plane;
mod restore;
mod settings;
mod solve;
mod trust;

pub use alpha::{extend_colors, restore_rgba};
pub use restore::restore;
pub use settings::{Choice, Mode, Settings, Strength, Upscale};
