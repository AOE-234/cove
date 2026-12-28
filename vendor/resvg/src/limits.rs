//! What one drawing may use while it is drawn, the drawings inside it included.
//!
//! Added for Cove, see `vendor/PATCHES.md`.

use std::cell::Cell;
use std::time::{Duration, Instant};

/// The most one drawing may use.
#[allow(missing_debug_implementations)]
pub struct Limits<'a> {
    /// Bytes for all layers, masks, tiles and filter steps alive at once.
    pub bytes: u64,
    /// How long drawing may take.
    pub time: Duration,
    /// Whether somebody still wants the picture.
    pub live: &'a dyn Fn() -> bool,
}

impl Default for Limits<'_> {
    fn default() -> Self {
        Self {
            bytes: 4 << 30,
            time: Duration::from_secs(180),
            live: &|| true,
        }
    }
}

/// Why a drawing was not finished. What is on the canvas then is not whole.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stopped {
    /// It would have used more memory or time than its limits.
    TooLarge,
    /// Nobody wants it any more.
    NotWanted,
}

pub(crate) struct Work<'a> {
    limits: Limits<'a>,
    started: Instant,
    held: Cell<u64>,
    most: Cell<u64>,
    stopped: Cell<Option<Stopped>>,
}

impl<'a> Work<'a> {
    pub(crate) fn new(limits: Limits<'a>) -> Self {
        Self {
            limits,
            started: Instant::now(),
            held: Cell::new(0),
            most: Cell::new(0),
            stopped: Cell::new(None),
        }
    }

    /// The most bytes held at once, or why drawing stopped.
    pub(crate) fn result(&self) -> Result<u64, Stopped> {
        self.stopped.get().map_or(Ok(self.most.get()), Err)
    }

    /// Looked at between the parts of a drawing and the rows of slow filters.
    pub(crate) fn goes_on(&self) -> bool {
        if self.stopped.get().is_none() {
            if self.started.elapsed() > self.limits.time {
                self.stopped.set(Some(Stopped::TooLarge));
            } else if !(self.limits.live)() {
                self.stopped.set(Some(Stopped::NotWanted));
            }
        }
        self.stopped.get().is_none()
    }

    /// Room for this many pictures of one size, until the result is dropped.
    pub(crate) fn hold(&self, pictures: u64, width: u32, height: u32) -> Option<Held<'_>> {
        let bytes = pictures
            .saturating_mul(4 * u64::from(width))
            .saturating_mul(u64::from(height));
        let held = self.held.get().saturating_add(bytes);
        if held > self.limits.bytes {
            self.stopped.set(Some(Stopped::TooLarge));
        }
        self.goes_on().then(|| {
            self.held.set(held);
            self.most.set(self.most.get().max(held));
            Held(&self.held, bytes)
        })
    }
}

pub(crate) struct Held<'a>(&'a Cell<u64>, u64);

impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get() - self.1);
    }
}
