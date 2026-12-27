//! Finds one page in a deep page tree whose nodes live in object streams.
//!
//! Walking down such a tree means decoding a stream for every few nodes, in an order nobody can foresee. So all
//! streams are decoded at once, on all threads, and each object is read just far enough to know its place in the
//! tree. The walk itself then only follows numbers. If it is long, it is cut into pieces: from nodes picked at random
//! all threads walk up to the next one that is picked, and the pieces make the way down. What a reader would have to
//! think twice about ends the search.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::OnceLock;

use crate::image::inflate;
use crate::par;

/// A file with its cross-reference table.
pub struct File<'a, P: Fn(usize) -> Place + Sync> {
    pub data: &'a [u8],
    pub objects: usize,
    pub place: P,
}

/// Where an object is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Nowhere,
    At(usize),
    /// In the object stream with this number.
    In(u32),
}

/// An object stream as it is in the file.
struct Stream<'a> {
    number: u32,
    data: &'a [u8],
    /// Compressed with Flate, or not at all.
    flate: bool,
    count: usize,
    first: usize,
}

/// What pages take from the nodes above them.
pub const KEYS: [&[u8]; 4] = [b"MediaBox", b"CropBox", b"Rotate", b"Resources"];

#[derive(Debug, PartialEq, Eq)]
pub struct Found {
    pub page: u32,
    pub parent: u32,
    /// Its place in the kids of the parent.
    pub index: usize,
    /// For each of [`KEYS`] the closest node above the page that has it, or 0 if none has up to the first one.
    pub holders: [u32; KEYS.len()],
}

/// Longest decoded object stream.
const LONGEST: usize = 1 << 28;
/// Object numbers need no more bits.
const NUMBER: u32 = 23;

/// What is known of an object, in two words. The first holds the kind, the keys, the parent and the count; the second
/// one or two kids, or where the list of them is.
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

/// What a dictionary says about its place in the tree.
#[derive(Default)]
struct Node {
    kind: Option<u64>,
    keys: u64,
    count: Option<u32>,
    parent: u32,
}

struct Scanner<'a> {
    data: &'a [u8],
    at: usize,
}

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\n' | b'\r' | b'\t' | 0 | 12)
}

/// The bytes that end a word.
static ENDS_WORD: [bool; 256] = {
    let mut ends = [false; 256];
    let bytes = b" \n\r\t\0\x0c()<>[]{}/%";
    let mut i = 0;
    while i < bytes.len() {
        ends[bytes[i] as usize] = true;
        i += 1;
    }
    ends
};

impl<'a> Scanner<'a> {
    fn peek(&mut self) -> Option<u8> {
        while let Some(&b) = self.data.get(self.at) {
            if !is_space(b) {
                return Some(b);
            }
            self.at += 1;
        }
        None
    }

    fn word(&mut self) -> &'a [u8] {
        let from = self.at;
        let rest = &self.data[from.min(self.data.len())..];
        self.at = from + rest.iter().position(|b| ENDS_WORD[*b as usize]).unwrap_or(rest.len());
        &rest[..self.at - from]
    }

    /// A name without escapes, behind its slash.
    fn name(&mut self) -> Option<&'a [u8]> {
        self.at += 1;
        Some(self.word()).filter(|w| !w.contains(&b'#'))
    }

    /// An integer of at most nine digits, without a sign.
    fn integer(&mut self) -> Option<u32> {
        self.peek()?;
        let word = self.word();
        if word.is_empty() || word.len() > 9 {
            return None;
        }
        word.iter().try_fold(0, |n, b| b.is_ascii_digit().then(|| n * 10 + u32::from(b - b'0')))
    }

    fn reference(&mut self) -> Option<u32> {
        let number = self.integer()?;
        self.integer()?;
        (self.peek()? == b'R' && self.word() == b"R" && number > 0 && number < 1 << NUMBER).then_some(number)
    }

    fn string(&mut self) -> Option<()> {
        let mut depth = 0;
        loop {
            match *self.data.get(self.at)? {
                b'\\' => self.at += 1,
                b'(' => depth += 1,
                b')' => depth -= 1,
                _ => {}
            }
            self.at += 1;
            if depth == 0 {
                return Some(());
            }
        }
    }

    /// Passes over an array or a dictionary, or one word of a simple value.
    fn skip(&mut self) -> Option<()> {
        let mut depth = 0;
        loop {
            match self.peek()? {
                b'(' => self.string()?,
                b'<' if self.data.get(self.at + 1) == Some(&b'<') => (self.at, depth) = (self.at + 2, depth + 1),
                b'>' if self.data.get(self.at + 1) == Some(&b'>') => (self.at, depth) = (self.at + 2, depth - 1),
                b'<' => {
                    let end = self.data[self.at..].iter().position(|b| *b == b'>')?;
                    self.at += end + 1;
                }
                b'[' => (self.at, depth) = (self.at + 1, depth + 1),
                b']' => (self.at, depth) = (self.at + 1, depth - 1),
                b'/' => {
                    self.at += 1;
                    self.word();
                }
                b'{' | b'}' | b')' | b'>' | b'%' => return None,
                _ => {
                    self.word();
                }
            }
            if depth <= 0 {
                return (depth == 0).then_some(());
            }
        }
    }

    /// Reads a dictionary. `None` for anything that is not plainly a node of a page tree.
    fn node(&mut self, kids: &mut Vec<u32>) -> Option<Node> {
        if self.peek()? != b'<' || self.data.get(self.at + 1) != Some(&b'<') {
            return None;
        }
        self.at += 2;
        let mut node = Node::default();
        loop {
            match self.peek()? {
                b'>' => break,
                b'/' => {}
                // The rest of a reference, or something stranger that the caller will never see.
                b'0'..=b'9' | b'R' => {
                    self.word();
                    continue;
                }
                _ => return None,
            }
            let key = self.name()?;
            if self.peek()? == b'%' {
                return None;
            }
            match key {
                b"Type" => {
                    node.kind = match (self.data[self.at] == b'/').then(|| self.name())?? {
                        b"Page" => Some(PAGE),
                        b"Pages" => Some(PAGES),
                        _ => return None,
                    }
                }
                b"Kids" => {
                    kids.clear();
                    if self.data[self.at] != b'[' {
                        return None;
                    }
                    self.at += 1;
                    while self.peek()? != b']' {
                        kids.push(self.reference()?);
                    }
                    self.at += 1;
                }
                b"Count" => {
                    node.count = Some(self.integer()?);
                    // Not a reference.
                    if !matches!(self.peek()?, b'/' | b'>') {
                        return None;
                    }
                }
                b"Parent" => node.parent = self.reference()?,
                _ => {
                    if let Some(i) = KEYS.iter().position(|k| *k == key) {
                        if self.data[self.at..].starts_with(b"null") {
                            return None;
                        }
                        node.keys |= 1 << i;
                    }
                    self.skip()?;
                }
            }
        }
        Some(node)
    }
}

/// The numbers and places in front of the objects of a stream.
fn places(data: &[u8], count: usize) -> Option<Vec<(u32, usize)>> {
    let mut s = Scanner { data, at: 0 };
    // Each takes four bytes or more.
    if count > data.len() / 4 + 1 {
        return None;
    }
    (0..count).map(|_| Some((s.integer()?, s.integer()? as usize))).collect()
}

/// The object stream `number` at `at`, if it is written as they all are.
fn stream(data: &[u8], number: u32, at: usize) -> Option<Stream<'_>> {
    let mut s = Scanner { data, at };
    if s.integer()? != number || s.integer()? != 0 || s.peek()? != b'o' || s.word() != b"obj" || s.peek()? != b'<' || !data[s.at..].starts_with(b"<<") {
        return None;
    }
    s.at += 2;
    let (mut flate, mut length, mut count, mut first) = (false, None, None, None);
    while s.peek()? == b'/' {
        let key = s.name()?;
        s.peek()?;
        match key {
            b"Length" | b"N" | b"First" => {
                let value = s.integer()? as usize;
                // Not a reference.
                if !matches!(s.peek()?, b'/' | b'>') {
                    return None;
                }
                *match key {
                    b"N" => &mut count,
                    b"First" => &mut first,
                    _ => &mut length,
                } = Some(value);
            }
            b"Filter" => {
                let list = data[s.at] == b'[';
                s.at += usize::from(list);
                if s.peek()? != b'/' || s.name()? != b"FlateDecode" || list && s.peek()? != b']' {
                    return None;
                }
                s.at += usize::from(list);
                flate = true;
            }
            b"DecodeParms" => return None,
            _ => s.skip()?,
        }
    }
    s.at += data[s.at..].starts_with(b">>").then_some(2)?;
    s.at += (s.peek()? == b's' && data[s.at..].starts_with(b"stream")).then_some(6)?;
    s.at += if data[s.at..].starts_with(b"\r\n") { 2 } else { (data.get(s.at) == Some(&b'\n')).then_some(1)? };
    let end = s.at.checked_add(length?)?;
    // Otherwise the length is not to be trusted.
    let behind = data.get(end..)?;
    let behind = behind.strip_prefix(b"\r").unwrap_or(behind);
    if !behind.strip_prefix(b"\n").unwrap_or(behind).starts_with(b"endstream") {
        return None;
    }
    let data = &data[s.at..end];
    Some(Stream { number, data, flate, count: count.filter(|n| *n > 0)?, first: first.filter(|n| *n > 0)? })
}

impl<P: Fn(usize) -> Place + Sync> File<'_, P> {
    /// The stream each object is in, or 0, and those streams.
    fn streams(&self) -> Option<(Vec<u32>, Vec<Stream<'_>>)> {
        const PART: usize = 1 << 15;
        let mut homes = vec![0; self.objects];
        let mut found: Vec<Vec<u32>> = vec![Vec::new(); self.objects.div_ceil(PART)];
        let mut parts: Vec<_> = homes.chunks_mut(PART).zip(&mut found).collect();
        par::chunks_mut(&mut parts, 1, || (), |(), part, own| {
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
        });
        drop(parts);
        let mut numbers = found.concat();
        numbers.sort_unstable();
        numbers.dedup();
        let streams = par::map(numbers.len(), |i| match (self.place)(numbers[i] as usize) {
            Place::At(at) if (numbers[i] as usize) < self.objects => stream(self.data, numbers[i], at),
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
            if !broken.load(Relaxed) && read(&streams[i], i, &homes, &entries, &mut longer).is_none() {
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

/// All that is known of the nodes and pages.
struct Tree {
    entries: Vec<Entry>,
    longer: Vec<Vec<u32>>,
}

/// Where a walk down has come to.
struct Walk {
    at: u32,
    skip: u32,
    holders: [u32; KEYS.len()],
}

/// Steps down that are not worth more than one thread.
const SHORT: usize = 20_000;
/// Nodes to walk up from.
const PICKED: usize = 1 << 12;

/// The way up from a node that was picked to the next one, `top`.
#[derive(Clone, Copy)]
struct Climb {
    top: u32,
    /// Pages of `top` before those of the node.
    before: u64,
    /// Pages of `top` up to the end of the node that ends first on the way.
    end: u64,
    /// The closest nodes with each of the keys below `top`.
    holders: [u32; KEYS.len()],
}

impl Tree {
    fn first(&self, number: u32) -> Option<u64> {
        self.entries.get(number as usize).map(|e| e.0[0].load(Relaxed))
    }

    /// Calls `f` for each kid of the node `at` until it is done.
    fn kids<T>(&self, at: u32, mut f: impl FnMut(usize, u32) -> Option<Option<T>>) -> Option<Option<T>> {
        let kids = self.entries.get(at as usize)?.0[1].load(Relaxed);
        let (kind, a, b) = (kids & 3, (kids >> 2) as u32 & ((1 << NUMBER) - 1), (kids >> (2 + NUMBER)) as u32);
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
        let mut walk = Walk { at: start, skip, holders: [0; KEYS.len()] };
        if let Some(found) = self.down(&mut walk, SHORT.min(self.entries.len()))? {
            return Some(found);
        }
        self.jump(&mut walk);
        // A walk in circles never ends otherwise.
        self.down(&mut walk, self.entries.len())?
    }

    /// Walks down some steps. `None` if there is no such page, and nothing in it if the page is further down.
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
                return Some(Some(Found { page: kid, parent: at, index, holders: walk.holders }));
            }
            (walk.at, walk.skip, entry) = (kid, skip, below);
        }
        Some(None)
    }

    /// Goes down to the last of some nodes picked at random that is on the way.
    fn jump(&self, walk: &mut Walk) {
        let n = self.entries.len();
        let mut picked: Vec<u32> = (0..PICKED * 8)
            .map(|i| ((i as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 32) as usize * n >> 32)
            .filter(|&i| Entry::kind(self.entries[i].0[0].load(Relaxed)) == PAGES)
            .map(|i| i as u32)
            .take(PICKED)
            .collect();
        picked.push(walk.at);
        picked.sort_unstable();
        picked.dedup();
        let is_picked: std::collections::HashSet<u32> = picked.iter().copied().collect();
        let climbs = par::map(picked.len(), |i| if picked[i] == walk.at { None } else { self.climb(picked[i], &is_picked) });
        let of = |node: u32| picked.binary_search(&node).ok();
        // For each the pages before it, below where the walk is, and how many climbs there are between them.
        let known: Vec<OnceLock<Option<(u64, usize)>>> = vec![OnceLock::new(); picked.len()];
        let mut last: Option<(usize, usize, u64)> = None;
        for i in 0..picked.len() {
            // Up to one that is known, and back.
            let mut path = Vec::new();
            let mut at = Some(i);
            while let Some(i) = at.filter(|i| known[*i].get().is_none() && path.len() <= picked.len()) {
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
                        (before + c.before <= skip && skip < before + c.end).then_some((before + c.before, depth + 1))
                    })
                };
                known[i].get_or_init(|| place);
                if let Some((before, depth)) = place && last.is_none_or(|l| depth > l.1) {
                    last = Some((i, depth, before));
                }
            }
        }
        let Some((i, _, before)) = last.filter(|l| l.1 > 0) else { return };
        let mut holders = [0; KEYS.len()];
        let mut at = i;
        while let Some(c) = &climbs[at] {
            holders.iter_mut().zip(c.holders).filter(|(h, _)| **h == 0).for_each(|(h, own)| *h = own);
            let Some(top) = of(c.top) else { break };
            at = top;
        }
        holders.iter_mut().zip(walk.holders).filter(|(h, _)| **h == 0).for_each(|(h, own)| *h = own);
        *walk = Walk { at: picked[i], skip: walk.skip - before as u32, holders };
    }

    /// Walks up from `node` to the next one that is picked. `None` if there is none, or if it cannot be reached down again.
    fn climb(&self, node: u32, picked: &std::collections::HashSet<u32>) -> Option<Climb> {
        let mut entry = self.first(node)?;
        let mut c = Climb { top: node, before: 0, end: u64::from(Entry::count(entry)), holders: [0; KEYS.len()] };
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

/// Notes what the objects of a stream are.
fn read(stream: &Stream, index: usize, homes: &[u32], entries: &[Entry], longer: &mut Vec<u32>) -> Option<()> {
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
        let to = places.get(i + 1).map_or(data.len(), |p| (stream.first + p.1).min(data.len()));
        kids.clear();
        let Some(node) = data.get(from..to).and_then(|data| Scanner { data, at: 0 }.node(&mut kids)) else { continue };
        let kind = node.kind.unwrap_or(if node.keys & 1 == 1 { PAGE } else { PAGES });
        let count = if kind == PAGE { 0 } else if let Some(count) = node.count { count } else { continue };
        if kind == PAGES && kids.is_empty() {
            continue;
        }
        let entry = &entries[number as usize].0;
        if entry[0].load(Relaxed) != 0 {
            // Twice in the same stream.
            return None;
        }
        entry[0].store(kind | node.keys << 2 | u64::from(node.parent) << 6 | u64::from(count) << (6 + NUMBER), Relaxed);
        let (kind, a, b) = match kids[..] {
            [a] => (1, a, 0),
            [a, b] => (2, a, b),
            _ => {
                longer.push(u32::try_from(kids.len()).ok()?);
                longer.extend(&kids);
                (0, index as u32, u32::try_from(longer.len() - kids.len() - 1).ok()?)
            }
        };
        entry[1].store(kind | u64::from(a) << 2 | u64::from(b) << (2 + NUMBER), Relaxed);
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::encode;
    use crate::test_rng::Rng;

    /// Writes the objects from number 1 on, shared out among some streams, and finds a page.
    fn find(objects: &[String], start: usize, skip: usize, rng: &mut Rng) -> Option<Found> {
        const STREAMS: usize = 7;
        let mut streams = vec![(String::new(), String::new(), 0); STREAMS];
        let mut places = vec![Place::Nowhere];
        for (i, object) in objects.iter().enumerate() {
            let to = rng.below(STREAMS);
            let (front, rest, count) = &mut streams[to];
            *front += &format!("{} {} ", i + 1, rest.len());
            *rest += object;
            rest.push(' ');
            *count += 1;
            places.push(Place::In((1 + objects.len() + to) as u32));
        }
        let mut data = b"%PDF-1.5 ".to_vec();
        for (i, (front, rest, count)) in streams.into_iter().enumerate() {
            places.push(if count == 0 { Place::Nowhere } else { Place::At(data.len()) });
            let (first, number) = (front.len(), 1 + objects.len() + i);
            let mut body = (front + &rest).into_bytes();
            let mut filter = "";
            if i % 2 == 0 {
                body = encode::zlib(&body, 5000, rng);
                filter = ["/Filter/FlateDecode", "/Filter [ /FlateDecode ]"][i / 2 % 2];
            }
            data.extend(format!("{number} 0 obj\n<</Type /ObjStm {filter}/N {count}/First {first} /Length {}>>\nstream\r\n", body.len()).bytes());
            data.extend(body);
            data.extend(b"\nendstream\nendobj\n");
        }
        File { data: &data, objects: places.len(), place: |i| places[i] }.find_page(start as u32, skip as u32)
    }

    struct Sample {
        objects: Vec<String>,
        /// In order: page, parent, index, holders.
        pages: Vec<Found>,
    }

    impl Sample {
        fn grow(&mut self, rng: &mut Rng, parent: usize, depth: usize, holders: [u32; 4]) -> (usize, usize) {
            self.objects.push(String::new());
            let own = self.objects.len();
            let mut keys = String::from(" ");
            let mut below = holders;
            for (i, (key, value)) in ["MediaBox [0 0 9 (a\\)>>) ]", "CropBox[0 0 1 1]", "Rotate 90", "Resources<</A<</Kids[1 0 R]>>>>"].iter().enumerate().map(|(i, s)| (i, s.split_at(s.find([' ', '[', '<']).unwrap()))) {
                if rng.below(6) == 0 {
                    keys += &format!("/{key}{value}");
                    below[i] = own as u32;
                }
            }
            let (mut kids, mut count) = (String::new(), 0);
            for i in 0..1 + rng.below(4) {
                let kid = if depth > 0 && rng.below(2) == 0 {
                    let (kid, more) = self.grow(rng, own, depth - 1, below);
                    count += more;
                    kid
                } else {
                    count += 1;
                    self.objects.push(format!("<</Parent {own} 0 R/Contents 7 0 R/Type/Page/A true>>"));
                    self.pages.push(Found { page: self.objects.len() as u32, parent: own as u32, index: i, holders: below });
                    self.objects.len()
                };
                kids += &format!(" {kid} 0 R");
            }
            let up = if parent > 0 { format!("/Parent {parent} 0 R") } else { String::new() };
            self.objects[own - 1] = format!("<< /Kids [{kids} ] {keys}{up} /Count {count} /Type /Pages >>");
            (own, count)
        }
    }

    #[test]
    fn every_page_of_random_trees_is_found() {
        let mut rng = Rng::new(5);
        for _ in 0..30 {
            let mut tree = Sample { objects: vec!["(no node)".into()], pages: Vec::new() };
            let (root, count) = tree.grow(&mut rng, 0, 7, [0; 4]);
            assert_eq!(count, tree.pages.len());
            for (i, page) in tree.pages.iter().enumerate() {
                assert_eq!(find(&tree.objects, root, i, &mut rng).as_ref(), Some(page));
            }
            assert_eq!(find(&tree.objects, root, count, &mut rng), None);
        }
    }

    /// A tree so deep that the walk is cut into pieces.
    #[test]
    fn pages_far_down_are_found() {
        const DEPTH: usize = 3 * SHORT;
        let mut rng = Rng::new(9);
        // Of each two kids one is a page, and the other one goes on.
        let page_first: Vec<bool> = (0..DEPTH).map(|_| rng.below(2) == 0).collect();
        let sized: Vec<bool> = (0..DEPTH).map(|i| i == 0 || rng.below(DEPTH / 40) == 0).collect();
        let node = |i: usize| 2 * i + 1;
        let mut objects = Vec::new();
        for i in 0..DEPTH {
            let next = if i + 1 < DEPTH { node(i + 1) } else { node(i) + 2 };
            let kids = if page_first[i] { [node(i) + 1, next] } else { [next, node(i) + 1] };
            let mut keys = if i > 0 { format!("/Parent {} 0 R", node(i - 1)) } else { String::new() };
            if sized[i] {
                keys += "/MediaBox[0 0 9 9]";
            }
            objects.push(format!("<</Type/Pages/Kids[{} 0 R {} 0 R]/Count {}{keys}>>", kids[0], kids[1], DEPTH - i + 1));
            objects.push(format!("<</Type/Page/Parent {} 0 R>>", node(i)));
        }
        objects.push(format!("<</Type/Page/Parent {} 0 R>>", node(DEPTH - 1)));
        let mut depths = vec![DEPTH - 1, SHORT, SHORT - 1, 0];
        depths.extend((0..8).map(|_| rng.below(DEPTH)));
        for depth in depths {
            // The pages in front of the one that hangs on this node.
            let mut skip = page_first[..depth].iter().filter(|first| **first).count();
            if !page_first[depth] {
                skip += DEPTH - depth;
            }
            let holder = node((0..=depth).rev().find(|i| sized[*i]).unwrap()) as u32;
            let expected = Found { page: node(depth) as u32 + 1, parent: node(depth) as u32, index: usize::from(!page_first[depth]), holders: [holder, 0, 0, 0] };
            assert_eq!(find(&objects, 1, skip, &mut rng), Some(expected), "{depth}");
        }
    }

    #[test]
    fn odd_trees_are_left_to_the_reader() {
        let page = "<</Type/Page/Parent 1 0 R>>";
        let find = |objects: &[&str]| find(&objects.iter().map(|s| s.to_string()).collect::<Vec<_>>(), 1, 1, &mut Rng::new(1));
        let root = "<</Type/Pages/Count 2/Kids[2 0 R 3 0 R]>>";
        assert!(find(&[root, page, page]).is_some());
        for root in [
            "<</Type/Pages/Count 2/Kids 4 0 R>>",
            "<</Type/Pages/Count 2 0 R/Kids[2 0 R 3 0 R]>>",
            "<</Type/Pages/Count 2/Kids[2 0 R null 3 0 R]>>",
            "<</Type/Pages/Count 2/Kids[2 0 R 3 0 R]/MediaBox null>>",
            "<</Type/P#61ges/Count 2/Kids[2 0 R 3 0 R]>>",
            "<</Type/Pages/Count 2/Kids[2 0 R 3 0 R]",
            "[1]",
        ] {
            assert_eq!(find(&[root, page, page]), None, "{root}");
        }
        for other in ["<</Type/Page/Parent 2 0 R>>", "<</Type/Font/Parent 1 0 R>>", "<</Type/Pages/Parent 1 0 R/Kids[3 0 R]/Count 5>>", "7"] {
            assert_eq!(find(&[root, page, other]), None, "{other}");
        }
    }
}
