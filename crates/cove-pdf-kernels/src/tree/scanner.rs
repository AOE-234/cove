//! Reads object streams and dictionaries just far enough, and gives up on anything that is not plainly a node of
//! a page tree. The length of a stream is only trusted if the stream ends there.

use super::*;

/// What a dictionary says about its place in the tree.
#[derive(Default)]
pub(super) struct Node {
    pub(super) kind: Option<u64>,
    pub(super) keys: u64,
    pub(super) count: Option<u32>,
    pub(super) parent: u32,
}

pub(super) struct Scanner<'a> {
    pub(super) data: &'a [u8],
    pub(super) at: usize,
}

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\n' | b'\r' | b'\t' | 0 | 12)
}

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
        self.at = from
            + rest
                .iter()
                .position(|b| ENDS_WORD[*b as usize])
                .unwrap_or(rest.len());
        &rest[..self.at - from]
    }

    fn name(&mut self) -> Option<&'a [u8]> {
        self.at += 1;
        Some(self.word()).filter(|w| !w.contains(&b'#'))
    }

    fn integer(&mut self) -> Option<u32> {
        self.peek()?;
        let word = self.word();
        if word.is_empty() || word.len() > 9 {
            return None;
        }
        word.iter().try_fold(0, |n, b| {
            b.is_ascii_digit().then(|| n * 10 + u32::from(b - b'0'))
        })
    }

    fn reference(&mut self) -> Option<u32> {
        let number = self.integer()?;
        self.integer()?;
        (self.peek()? == b'R' && self.word() == b"R" && number > 0 && number < 1 << NUMBER)
            .then_some(number)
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
    pub(super) fn skip(&mut self) -> Option<()> {
        let mut depth = 0;
        loop {
            match self.peek()? {
                b'(' => self.string()?,
                b'<' if self.data.get(self.at + 1) == Some(&b'<') => {
                    (self.at, depth) = (self.at + 2, depth + 1)
                }
                b'>' if self.data.get(self.at + 1) == Some(&b'>') => {
                    (self.at, depth) = (self.at + 2, depth - 1)
                }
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
    pub(super) fn node(&mut self, kids: &mut Vec<u32>) -> Option<Node> {
        if self.peek()? != b'<' || self.data.get(self.at + 1) != Some(&b'<') {
            return None;
        }
        self.at += 2;
        let mut node = Node::default();
        loop {
            match self.peek()? {
                b'>' => break,
                b'/' => {}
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
pub(super) fn places(data: &[u8], count: usize) -> Option<Vec<(u32, usize)>> {
    let mut s = Scanner { data, at: 0 };
    if count > data.len() / 4 + 1 {
        return None;
    }
    (0..count)
        .map(|_| Some((s.integer()?, s.integer()? as usize)))
        .collect()
}

/// The object stream `number` at `at`, if it is written as they all are.
pub(super) fn stream(data: &[u8], number: u32, at: usize) -> Option<Stream<'_>> {
    let mut s = Scanner { data, at };
    if s.integer()? != number
        || s.integer()? != 0
        || s.peek()? != b'o'
        || s.word() != b"obj"
        || s.peek()? != b'<'
        || !data[s.at..].starts_with(b"<<")
    {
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
    s.at += if data[s.at..].starts_with(b"\r\n") {
        2
    } else {
        (data.get(s.at) == Some(&b'\n')).then_some(1)?
    };
    let end = s.at.checked_add(length?)?;
    let behind = data.get(end..)?;
    let behind = behind.strip_prefix(b"\r").unwrap_or(behind);
    if !behind
        .strip_prefix(b"\n")
        .unwrap_or(behind)
        .starts_with(b"endstream")
    {
        return None;
    }
    let data = &data[s.at..end];
    Some(Stream {
        number,
        data,
        flate,
        count: count.filter(|n| *n > 0)?,
        first: first.filter(|n| *n > 0)?,
    })
}
