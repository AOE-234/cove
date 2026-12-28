//! Finds one page in a deep page tree whose nodes live in object streams.
//!
//! Walking down such a tree means decoding a stream for every few nodes, in an order nobody can foresee. So all
//! streams are decoded at once, on all threads, and each object is read just far enough to know its place in the
//! tree. The walk itself then only follows numbers. If it is long, it is cut into pieces: from nodes picked at random
//! all threads walk up to the next one that is picked, and the pieces make the way down. What a reader would have to
//! think twice about ends the search.
//!
//! What is known of an object takes two words. The first holds the kind, the keys, the parent and the count; the
//! second one or two kids, or where the list of them is. A walk ends after as many steps as there are objects, as
//! one in circles would never end otherwise.

mod scanner;

use crate::image::inflate;
use crate::par;
use scanner::{Scanner, places, stream};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

/// A file with its cross-reference table.
pub struct File<'a, P: Fn(usize) -> Place + Sync> {
    pub data: &'a [u8],
    pub objects: usize,
    pub place: P,
}

/// Where an object is.
///
/// - `In`: In the object stream with this number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Nowhere,
    At(usize),
    In(u32),
}

struct Stream<'a> {
    number: u32,
    data: &'a [u8],
    flate: bool,
    count: usize,
    first: usize,
}

/// What pages take from the nodes above them.
pub const KEYS: [&[u8]; 4] = [b"MediaBox", b"CropBox", b"Rotate", b"Resources"];

/// - `index`: Its place in the kids of the parent.
/// - `holders`: For each of [`KEYS`] the closest node above the page that has it, or 0 if none has up to the first one.
#[derive(Debug, PartialEq, Eq)]
pub struct Found {
    pub page: u32,
    pub parent: u32,
    pub index: usize,
    pub holders: [u32; KEYS.len()],
}

const LONGEST: usize = 1 << 28;

const NUMBER: u32 = 23;

#[derive(Default)]
struct Entry([AtomicU64; 2]);

const PAGE: u64 = 1;

const PAGES: u64 = 2;

impl Entry {
    fn kind(first: u64) -> u64 {
        first & 3
    }
    fn holds(first: u64, key: usize) -> bool {
        first >> (2 + key) & 1 == 1
    }
    fn parent(first: u64) -> u32 {
        (first >> 6) as u32 & ((1 << NUMBER) - 1)
    }
    fn count(first: u64) -> u32 {
        (first >> (6 + NUMBER)) as u32
    }
}

impl<P: Fn(usize) -> Place + Sync> File<'_, P> {
    fn streams(&self) -> Option<(Vec<u32>, Vec<Stream<'_>>)> {
        const PART: usize = 1 << 15;
        let mut homes = vec![0; self.objects];
        let mut found: Vec<Vec<u32>> = vec![Vec::new(); self.objects.div_ceil(PART)];
        let mut parts: Vec<_> = homes.chunks_mut(PART).zip(&mut found).collect();
        par::chunks_mut(
            &mut parts,
            1,
            || (),
            |(), part, own| {
                let (homes, found) = &mut own[0];
                for (i, home) in homes.iter_mut().enumerate() {
                    if let Place::In(stream) = (self.place)(part * PART + i) {
                        *home = stream;
                        if found.last() != Some(&stream) {
                            found.push(stream);
                        }
                    }
                }
                found.sort_unstable();
                found.dedup();
            },
        );
        drop(parts);
        let mut numbers = found.concat();
        numbers.sort_unstable();
        numbers.dedup();
        let streams = par::map(numbers.len(), |i| match (self.place)(numbers[i] as usize) {
            Place::At(at) if (numbers[i] as usize) < self.objects => {
                stream(self.data, numbers[i], at)
            }
            _ => None,
        });
        Some((homes, streams.into_iter().collect::<Option<_>>()?))
    }

    /// Walks down from the node `start` to the page with `skip` others before it. `None` if anything on the way is not
    /// as plain as it could be.
    pub fn find_page(&self, start: u32, skip: u32) -> Option<Found> {
        if self.objects > 1 << NUMBER {
            return None;
        }
        let (homes, streams) = self.streams()?;
        let mut entries = Vec::new();
        entries.resize_with(homes.len(), Entry::default);
        let broken = AtomicBool::new(false);
        let longer = par::map(streams.len(), |i| {
            let mut longer = Vec::new();
            if !broken.load(Relaxed)
                && read(&streams[i], i, &homes, &entries, &mut longer).is_none()
            {
                broken.store(true, Relaxed);
            }
            longer
        });
        if broken.into_inner() {
            return None;
        }
        Tree { entries, longer }.find(start, skip)
    }
}

struct Tree {
    entries: Vec<Entry>,
    longer: Vec<Vec<u32>>,
}

struct Walk {
    at: u32,
    skip: u32,
    holders: [u32; KEYS.len()],
}

const SHORT: usize = 20_000;

const PICKED: usize = 1 << 12;

#[derive(Clone, Copy)]
struct Climb {
    top: u32,
    before: u64,
    end: u64,
    holders: [u32; KEYS.len()],
}

impl Tree {
    fn first(&self, number: u32) -> Option<u64> {
        self.entries
            .get(number as usize)
            .map(|e| e.0[0].load(Relaxed))
    }

    fn kids<T>(
        &self,
        at: u32,
        mut f: impl FnMut(usize, u32) -> Option<Option<T>>,
    ) -> Option<Option<T>> {
        let kids = self.entries.get(at as usize)?.0[1].load(Relaxed);
        let (kind, a, b) = (
            kids & 3,
            (kids >> 2) as u32 & ((1 << NUMBER) - 1),
            (kids >> (2 + NUMBER)) as u32,
        );
        let two = [a, b];
        let kids = match kind {
            0 => {
                let list = &self.longer[a as usize][b as usize..];
                &list[1..=list[0] as usize]
            }
            n => &two[..n as usize],
        };
        for (index, &kid) in kids.iter().enumerate() {
            if let Some(done) = f(index, kid)? {
                return Some(Some(done));
            }
        }
        Some(None)
    }

    fn find(&self, start: u32, skip: u32) -> Option<Found> {
        let mut walk = Walk {
            at: start,
            skip,
            holders: [0; KEYS.len()],
        };
        if let Some(found) = self.down(&mut walk, SHORT.min(self.entries.len()))? {
            return Some(found);
        }
        self.jump(&mut walk);
        self.down(&mut walk, self.entries.len())?
    }

    fn down(&self, walk: &mut Walk, steps: usize) -> Option<Option<Found>> {
        let mut entry = self.first(walk.at)?;
        for _ in 0..steps {
            if Entry::kind(entry) != PAGES {
                return None;
            }
            for (key, holder) in walk.holders.iter_mut().enumerate() {
                if Entry::holds(entry, key) {
                    *holder = walk.at;
                }
            }
            let (at, mut skip) = (walk.at, walk.skip);
            let (index, kid, below) = self.kids(at, |index, kid| {
                let entry = self.first(kid)?;
                if Entry::parent(entry) != at {
                    return None;
                }
                let pages = match Entry::kind(entry) {
                    PAGE => 1,
                    PAGES => Entry::count(entry),
                    _ => return None,
                };
                if skip < pages {
                    return Some(Some((index, kid, entry)));
                }
                skip -= pages;
                Some(None)
            })??;
            if Entry::kind(below) == PAGE {
                return Some(Some(Found {
                    page: kid,
                    parent: at,
                    index,
                    holders: walk.holders,
                }));
            }
            (walk.at, walk.skip, entry) = (kid, skip, below);
        }
        Some(None)
    }

    fn jump(&self, walk: &mut Walk) {
        let n = self.entries.len();
        let mut picked: Vec<u32> = (0..PICKED * 8)
            .map(|i| {
                (((i as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 32) as usize * n) >> 32
            })
            .filter(|&i| Entry::kind(self.entries[i].0[0].load(Relaxed)) == PAGES)
            .map(|i| i as u32)
            .take(PICKED)
            .collect();
        picked.push(walk.at);
        picked.sort_unstable();
        picked.dedup();
        let is_picked: std::collections::HashSet<u32> = picked.iter().copied().collect();
        let climbs = par::map(picked.len(), |i| {
            if picked[i] == walk.at {
                None
            } else {
                self.climb(picked[i], &is_picked)
            }
        });
        let of = |node: u32| picked.binary_search(&node).ok();
        let known: Vec<OnceLock<Option<(u64, usize)>>> = vec![OnceLock::new(); picked.len()];
        let mut last: Option<(usize, usize, u64)> = None;
        for i in 0..picked.len() {
            let mut path = Vec::new();
            let mut at = Some(i);
            while let Some(i) =
                at.filter(|i| known[*i].get().is_none() && path.len() <= picked.len())
            {
                path.push(i);
                at = climbs[i].as_ref().and_then(|c| of(c.top));
            }
            for &i in path.iter().rev() {
                let place = if picked[i] == walk.at {
                    Some((0, 0))
                } else {
                    climbs[i].as_ref().and_then(|c| {
                        let (before, depth) = (*known[of(c.top)?].get()?)?;
                        let skip = u64::from(walk.skip);
                        (before + c.before <= skip && skip < before + c.end)
                            .then_some((before + c.before, depth + 1))
                    })
                };
                known[i].get_or_init(|| place);
                if let Some((before, depth)) = place
                    && last.is_none_or(|l| depth > l.1)
                {
                    last = Some((i, depth, before));
                }
            }
        }
        let Some((i, _, before)) = last.filter(|l| l.1 > 0) else {
            return;
        };
        let mut holders = [0; KEYS.len()];
        let mut at = i;
        while let Some(c) = &climbs[at] {
            holders
                .iter_mut()
                .zip(c.holders)
                .filter(|(h, _)| **h == 0)
                .for_each(|(h, own)| *h = own);
            let Some(top) = of(c.top) else { break };
            at = top;
        }
        holders
            .iter_mut()
            .zip(walk.holders)
            .filter(|(h, _)| **h == 0)
            .for_each(|(h, own)| *h = own);
        *walk = Walk {
            at: picked[i],
            skip: walk.skip - before as u32,
            holders,
        };
    }

    fn climb(&self, node: u32, picked: &std::collections::HashSet<u32>) -> Option<Climb> {
        let mut entry = self.first(node)?;
        let mut c = Climb {
            top: node,
            before: 0,
            end: u64::from(Entry::count(entry)),
            holders: [0; KEYS.len()],
        };
        for _ in 0..self.entries.len() {
            for (key, holder) in c.holders.iter_mut().enumerate() {
                if *holder == 0 && Entry::holds(entry, key) {
                    *holder = c.top;
                }
            }
            let (kid, parent) = (c.top, Entry::parent(entry));
            entry = self.first(parent).filter(|e| Entry::kind(*e) == PAGES)?;
            let mut before = 0;
            self.kids(parent, |_, other| {
                if other == kid {
                    return Some(Some(()));
                }
                let entry = self.first(other)?;
                before += match Entry::kind(entry) {
                    _ if Entry::parent(entry) != parent => return None,
                    PAGE => 1,
                    PAGES => u64::from(Entry::count(entry)),
                    _ => return None,
                };
                Some(None)
            })??;
            (c.top, c.before, c.end) = (parent, c.before + before, c.end + before);
            if picked.contains(&parent) {
                return Some(c);
            }
            c.end = c.end.min(u64::from(Entry::count(entry)));
        }
        None
    }
}

fn read(
    stream: &Stream,
    index: usize,
    homes: &[u32],
    entries: &[Entry],
    longer: &mut Vec<u32>,
) -> Option<()> {
    let own;
    let data = if stream.flate {
        own = inflate::inflate(stream.data, LONGEST).ok()?;
        &own
    } else {
        stream.data
    };
    let places = places(data, stream.count)?;
    let mut kids = Vec::new();
    for (i, &(number, at)) in places.iter().enumerate() {
        if homes.get(number as usize) != Some(&stream.number) {
            continue;
        }
        let from = stream.first + at;
        let to = places
            .get(i + 1)
            .map_or(data.len(), |p| (stream.first + p.1).min(data.len()));
        kids.clear();
        let Some(node) = data
            .get(from..to)
            .and_then(|data| Scanner { data, at: 0 }.node(&mut kids))
        else {
            continue;
        };
        let kind = node
            .kind
            .unwrap_or(if node.keys & 1 == 1 { PAGE } else { PAGES });
        let count = if kind == PAGE {
            0
        } else if let Some(count) = node.count {
            count
        } else {
            continue;
        };
        if kind == PAGES && kids.is_empty() {
            continue;
        }
        let entry = &entries[number as usize].0;
        if entry[0].load(Relaxed) != 0 {
            return None;
        }
        entry[0].store(
            kind | node.keys << 2 | u64::from(node.parent) << 6 | u64::from(count) << (6 + NUMBER),
            Relaxed,
        );
        let (kind, a, b) = match kids[..] {
            [a] => (1, a, 0),
            [a, b] => (2, a, b),
            _ => {
                longer.push(u32::try_from(kids.len()).ok()?);
                longer.extend(&kids);
                (
                    0,
                    index as u32,
                    u32::try_from(longer.len() - kids.len() - 1).ok()?,
                )
            }
        };
        entry[1].store(
            kind | u64::from(a) << 2 | u64::from(b) << (2 + NUMBER),
            Relaxed,
        );
    }
    Some(())
}

#[cfg(test)]
mod tests;
