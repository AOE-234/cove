//! How much one drawing may ask for, together with the drawings inside it.
//!
//! Added for Cove, see `vendor/PATCHES.md`. When a limit is reached, reading
//! ends with `Error::ElementsLimitReached`. It never gives half a drawing.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// The most one drawing may use.
#[derive(Clone, Copy, Debug)]
pub struct Most {
    /// Groups, shapes, filter steps and markers, copies included.
    pub parts: u64,
    /// Bytes of text, paths, pictures and lists of numbers, copies included.
    pub bytes: u64,
    /// Steps while matching styles and looking for links.
    pub steps: u64,
    /// Parts inside each other, through links as well.
    pub depth: u64,
    /// How long reading may take.
    pub time: Duration,
}

impl Default for Most {
    fn default() -> Self {
        Self {
            parts: 1_000_000,
            bytes: 1 << 30,
            steps: 500_000_000,
            depth: 256,
            time: Duration::from_secs(60),
        }
    }
}

/// What a drawing has used so far. Clones count together.
#[derive(Clone, Debug)]
pub struct Limits(Arc<Counts>);

#[derive(Debug)]
struct Counts {
    most: Most,
    started: Instant,
    parts: AtomicU64,
    bytes: AtomicU64,
    steps: AtomicU64,
    depth: AtomicU64,
    deepest: AtomicU64,
    over: AtomicBool,
}

impl Default for Limits {
    fn default() -> Self {
        Self::new(Most::default())
    }
}

impl Limits {
    /// Limits for one drawing.
    pub fn new(most: Most) -> Self {
        Self(Arc::new(Counts {
            most,
            started: Instant::now(),
            parts: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            steps: AtomicU64::new(0),
            depth: AtomicU64::new(0),
            deepest: AtomicU64::new(0),
            over: AtomicBool::new(false),
        }))
    }

    /// What was used: parts, bytes, steps and depth.
    pub fn used(&self) -> [u64; 4] {
        [
            &self.0.parts,
            &self.0.bytes,
            &self.0.steps,
            &self.0.deepest,
        ]
        .map(|count| count.load(Relaxed))
    }

    pub(crate) fn over(&self) -> bool {
        self.0.over.load(Relaxed)
    }

    fn check(&self, fine: bool) -> bool {
        if !fine {
            self.0.over.store(true, Relaxed);
        }
        !self.over()
    }

    fn in_time(&self) -> bool {
        self.0.started.elapsed() <= self.0.most.time
    }

    pub(crate) fn parts(&self, count: usize) -> bool {
        let count = count as u64;
        let used = self.0.parts.fetch_add(count, Relaxed).saturating_add(count);
        self.check(used <= self.0.most.parts && self.in_time())
    }

    pub(crate) fn bytes(&self, count: usize) -> bool {
        let count = count as u64;
        let used = self.0.bytes.fetch_add(count, Relaxed).saturating_add(count);
        self.check(used <= self.0.most.bytes)
    }

    pub(crate) fn steps(&self, count: usize) -> bool {
        const LOOK: u64 = 4096;
        let before = self.0.steps.fetch_add(count as u64, Relaxed);
        let used = before.saturating_add(count as u64);
        let in_time = before / LOOK == used / LOOK || self.in_time();
        self.check(used <= self.0.most.steps && in_time)
    }

    /// Whether a finished group with this many levels may be kept.
    pub(crate) fn depth(&self, levels: u32) -> bool {
        let levels = u64::from(levels);
        self.0.deepest.fetch_max(levels, Relaxed);
        self.check(levels <= self.0.most.depth)
    }

    /// One level further in, until the result is dropped. A ring of links
    /// reaches the limit like any other chain that is too long.
    pub(crate) fn enter(&self) -> Option<Level<'_>> {
        let level = Level(self);
        let depth = self.0.depth.fetch_add(1, Relaxed) + 1;
        self.0.deepest.fetch_max(depth, Relaxed);
        self.check(depth <= self.0.most.depth).then_some(level)
    }
}

pub(crate) struct Level<'a>(&'a Limits);

impl Drop for Level<'_> {
    fn drop(&mut self) {
        self.0.0.depth.fetch_sub(1, Relaxed);
    }
}
