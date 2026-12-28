//! What pages draw, found by reading what they are made of rather than what
//! their resource lists name. Pages often share one list, and it goes on
//! naming a picture that a redaction has replaced on the only page showing it.
//!
//! Taking a word inside a string for a name only keeps more. A form without a
//! list of its own borrows another's, so what it names counts in every list.

use super::*;
use crate::mupdf_pages::removed::{cut_entry, pdf_text};

/// The parts of a list whose entries count only when named: the first four for
/// redaction, and all of them for a copy or a deleted page.
const BY_NAME: [&str; 6] = [
    "XObject",
    "Properties",
    "Pattern",
    "ExtGState",
    "Font",
    "Shading",
];

#[derive(Clone, Copy, PartialEq)]
enum Purpose {
    /// Content that cannot be read counts as empty.
    Redaction,
    /// A copy to give away. What it uses has to be certain: content that
    /// cannot be read is an error.
    Copy,
    /// To find what only a deleted page used. Content that cannot be read
    /// counts as using all it could.
    Deletion,
}

/// What a page uses.
pub(in crate::mupdf_pages) struct Uses {
    pub reached: HashSet<i32>,
    pub named: HashSet<i32>,
    pub written: HashSet<(Vec<u8>, String)>,
    /// What its lists have besides.
    pub spare: HashSet<i32>,
}

pub(in crate::mupdf_pages) struct Drawn {
    enter_pages: bool,
    purpose: Purpose,
    /// Content was met that cannot be read and could use any list.
    unsure: bool,
    stack: Vec<PdfObject>,
    seen: HashSet<i32>,
    /// Each list with the object it is written in and its key there, if that
    /// has a number.
    lists: Vec<(PdfObject, i32, Vec<Step>)>,
    used: HashSet<Vec<u8>>,
    /// Entries already taken, by the number of their part or list: one without
    /// a number of its own can lead back to itself.
    taken: HashSet<(i32, &'static str, Vec<u8>)>,
    /// Names looked up in every list, and what the lists have for the others.
    borrowed: HashSet<Vec<u8>>,
    offered: HashMap<Vec<u8>, Vec<PdfObject>>,
    /// Entries taken that have no number: the name, and the entry as text.
    written: HashSet<(Vec<u8>, String)>,
    named: HashSet<i32>,
}

fn names(content: &[u8]) -> HashSet<Vec<u8>> {
    let mut found = HashSet::new();
    for word in content.split(|byte| *byte == b'/').skip(1) {
        let ends = |byte: &u8| b"\0\t\n\x0c\r ()<>[]{}%".contains(byte);
        let raw = &word[..word.iter().position(ends).unwrap_or(word.len())];
        let mut name = Vec::new();
        let mut at = 0;
        while at < raw.len() {
            let coded = raw
                .get(at + 1..at + 3)
                .filter(|code| raw[at] == b'#' && code.iter().all(u8::is_ascii_hexdigit));
            let byte = coded
                .and_then(|code| str::from_utf8(code).ok())
                .and_then(|code| u8::from_str_radix(code, 16).ok())
                .filter(|byte| *byte > 0);
            name.push(byte.unwrap_or(raw[at]));
            at += if byte.is_some() { 3 } else { 1 };
        }
        // MuPDF reads no more of a name.
        name.truncate(127);
        if !name.is_empty() {
            found.insert(name);
        }
    }
    found
}

/// Whether `value`, or what is written inside it, names an object in `numbers`.
fn leads_to(value: Option<PdfObject>, numbers: &HashSet<i32>) -> Result<bool> {
    let mut stack: Vec<_> = value.into_iter().collect();
    while let Some(value) = stack.pop() {
        if numbers.contains(&number(&value)) {
            return Ok(true);
        }
        if !value.is_indirect()? {
            stack.extend(inside(&value)?);
        }
    }
    Ok(false)
}

pub(super) fn inside(value: &PdfObject) -> Result<Vec<PdfObject>> {
    let mut parts = Vec::new();
    if value.is_array()? {
        for index in 0..value.len()? {
            parts.extend(value.get_array(index as i32)?);
        }
    } else if value.is_dict()? {
        parts.extend(
            dict_entries(value)?
                .into_iter()
                .filter_map(|(_, part)| part),
        );
    }
    Ok(parts)
}

/// An entry as text, without the numbers it refers to: a copy has others.
fn numberless(value: &PdfObject) -> Result<String> {
    let (mut text, refs) = pdf_text(value)?;
    for number in refs {
        for before in [' ', '['] {
            text = text.replace(&format!("{before}{number} 0 R"), &format!("{before}R"));
        }
    }
    Ok(text)
}

impl Drawn {
    fn new(enter_pages: bool, purpose: Purpose) -> Self {
        Self {
            enter_pages,
            purpose,
            unsure: false,
            written: HashSet::new(),
            stack: Vec::new(),
            seen: HashSet::new(),
            lists: Vec::new(),
            used: HashSet::new(),
            taken: HashSet::new(),
            borrowed: HashSet::new(),
            offered: HashMap::new(),
            named: HashSet::new(),
        }
    }

    /// What `page` draws, whichever other pages draw it too.
    pub fn on(page: &PdfObject) -> Result<HashSet<i32>> {
        let mut drawn = Self::new(false, Purpose::Redaction);
        drawn.holder(page, page)?;
        if let Some(list) = page.get_dict_inheritable("Resources")? {
            drawn.list(list, 0, "Resources")?;
        }
        drawn.follow()?;
        Ok(drawn.named)
    }

    /// Everything `page` uses, its marks and fields too.
    pub fn by(page: &PdfObject) -> Result<Uses> {
        let mut drawn = Self::new(false, Purpose::Deletion);
        drawn.holder(page, page)?;
        if let Some(list) = page.get_dict_inheritable("Resources")? {
            drawn.list(list, 0, "Resources")?;
        }
        for (key, value) in dict_entries(page)? {
            if key != b"Resources" && key != b"Parent" {
                drawn.stack.extend(value);
            }
        }
        drawn.follow()?;
        let mut spare = HashSet::new();
        if !drawn.unsure {
            for entry in drawn.offered.values().flatten() {
                spare.extend(pdf_text(entry)?.1);
            }
            spare.retain(|number| !drawn.seen.contains(number));
        }
        Ok(Uses {
            reached: drawn.seen,
            named: drawn.named,
            written: drawn.written,
            spare,
        })
    }

    /// What `document`, a copy about to be written, still uses, or nothing if
    /// that is not certain.
    pub fn still(document: &PdfDocument) -> Result<Option<Self>> {
        let mut drawn = Self::new(true, Purpose::Deletion);
        drawn.stack.push(document.trailer()?);
        drawn.follow()?;
        Ok((!drawn.unsure).then_some(drawn))
    }

    pub fn reaches(&self, number: i32) -> bool {
        self.seen.contains(&number)
    }

    /// Takes out of the lists still in use each entry without a number that the
    /// pages in `gone` named and nothing names any more.
    pub fn cut_written(&self, document: &PdfDocument, gone: &[&Gone]) -> Result<Vec<Cut>> {
        let mut written: HashMap<_, Vec<i32>> = HashMap::new();
        for gone in gone {
            for entry in &gone.written {
                written.entry(entry).or_default().push(gone.page);
            }
        }
        let mut cuts = Vec::new();
        if written.is_empty() {
            return Ok(cuts);
        }
        for (list, holder, path) in &self.lists {
            for part in BY_NAME {
                let Some(entries) = dict(list, part)? else {
                    continue;
                };
                let (holder, mut path) = match number(&entries) {
                    0 => (*holder, path.clone()),
                    part => (part, Vec::new()),
                };
                if holder == 0 {
                    continue;
                }
                if number(&entries) == 0 {
                    path.push(Step::Key(part.into()));
                }
                for (key, value) in dict_entries(&entries)? {
                    let Some(value) = value.filter(|value| number(value) == 0) else {
                        continue;
                    };
                    if self.used.contains(&key) || self.borrowed.contains(&key) {
                        continue;
                    }
                    if let Some(pages) = written.get(&(key.clone(), numberless(&value)?)) {
                        let mut path = path.clone();
                        path.push(Step::Key(key));
                        cuts.extend(cut_entry(document, holder, path, pages.clone())?);
                    }
                }
            }
        }
        Ok(cuts)
    }

    /// Everything in use in `document`. Entries of a resource list count only
    /// when something that uses the list names them, and what a tag for screen
    /// readers says is its content (`Stm`, `Obj`) does not count for that.
    pub fn anywhere(document: &PdfDocument) -> Result<HashSet<i32>> {
        let mut drawn = Self::new(true, Purpose::Redaction);
        drawn.stack.push(document.trailer()?);
        drawn.follow()?;
        Ok(drawn.seen)
    }

    /// Takes everything out of the resource lists of `copy`, a document to give
    /// away, that nothing in it uses. A list pages share still leads to what
    /// the pages left behind show.
    pub fn keep_used(copy: &PdfDocument) -> Result<()> {
        let mut drawn = Self::new(true, Purpose::Copy);
        drawn.stack.push(copy.trailer()?);
        drawn.follow()?;
        let mut unused = walk_objects(copy, |_, _| Ok(()))?;
        unused.retain(|number| !drawn.seen.contains(number));
        // A list written inside another goes first, so that what the other then
        // leads to is what it uses.
        for (list, ..) in drawn.lists.iter().rev() {
            for part in BY_NAME {
                let Some(mut part) = dict(list, part)? else {
                    continue;
                };
                for (key, value) in dict_entries(&part)? {
                    let used = drawn.used.contains(&key) || drawn.borrowed.contains(&key);
                    if !used || leads_to(value, &unused)? {
                        part.dict_delete(key)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn by_name(&self) -> &'static [&'static str] {
        &BY_NAME[..if self.purpose == Purpose::Redaction {
            4
        } else {
            BY_NAME.len()
        }]
    }

    fn borrow(&mut self, names: impl IntoIterator<Item = Vec<u8>>) -> Result<()> {
        for name in names {
            let entries = self.offered.remove(&name);
            self.take(&name, entries.unwrap_or_default())?;
            self.borrowed.insert(name);
        }
        Ok(())
    }

    fn take(&mut self, name: &[u8], entries: Vec<PdfObject>) -> Result<()> {
        for entry in entries {
            if number(&entry) > 0 {
                self.named.insert(number(&entry));
            } else if self.purpose == Purpose::Deletion {
                self.written.insert((name.to_vec(), numberless(&entry)?));
            }
            self.stack.push(entry);
        }
        Ok(())
    }

    fn follow(&mut self) -> Result<()> {
        while let Some(value) = self.stack.pop() {
            self.step(value)?;
        }
        Ok(())
    }

    fn step(&mut self, value: PdfObject) -> Result<()> {
        // Not a copy: its lists are the ones to change.
        let resolved;
        let object = if value.is_indirect()? {
            if number(&value) <= 0 || !self.seen.insert(number(&value)) {
                return Ok(());
            }
            let Some(object) = value.resolve()? else {
                return Ok(());
            };
            if !self.enter_pages && is_page_node(&object)? {
                self.seen.remove(&number(&value));
                return Ok(());
            }
            resolved = object;
            &resolved
        } else {
            &value
        };
        if !object.is_dict()? {
            self.stack.extend(inside(object)?);
            return Ok(());
        }
        self.holder(&value, object)?;
        for (key, entry) in dict_entries(object)? {
            match entry {
                Some(list) if key == b"Resources" => {
                    self.list(list, number(&value), "Resources")?
                }
                Some(list) if key == b"DR" => self.list(list, number(&value), "DR")?,
                // The style of a field, which names its font.
                Some(style) if key == b"DA" => {
                    self.borrow(names(&style.as_bytes().unwrap_or_default()))?
                }
                Some(_) if self.purpose != Purpose::Copy && (key == b"Stm" || key == b"Obj") => {}
                Some(entry) => {
                    // The form of a soft mask, whose state may have no number.
                    if key == b"G" && self.purpose == Purpose::Redaction && entry.is_stream()? {
                        self.named.insert(number(&entry));
                    }
                    self.stack.push(entry);
                }
                None => {}
            }
        }
        Ok(())
    }

    /// Reads a resource list, which object `holder` has under `key`.
    fn list(&mut self, list: PdfObject, holder: i32, key: &str) -> Result<()> {
        if number(&list) > 0 && !self.seen.insert(number(&list)) || !list.is_dict()? {
            return Ok(());
        }
        let by_name = self.by_name();
        for (part, value) in dict_entries(&list)? {
            let Some(value) = value else { continue };
            if !by_name.iter().any(|name| part == name.as_bytes()) {
                self.stack.push(value);
                continue;
            }
            if number(&value) > 0 {
                self.seen.insert(number(&value));
            }
            if !value.is_dict()? {
                continue;
            }
            for (name, entry) in dict_entries(&value)? {
                if self.borrowed.contains(&name) {
                    self.take(&name, entry.into_iter().collect())?;
                } else {
                    self.offered.entry(name).or_default().extend(entry);
                }
            }
        }
        let (holder, path) = match number(&list) {
            0 => (holder, vec![Step::Key(key.into())]),
            own => (own, Vec::new()),
        };
        self.lists.push((list, holder, path));
        Ok(())
    }

    fn holder(&mut self, reference: &PdfObject, object: &PdfObject) -> Result<()> {
        let mut streams = Vec::new();
        let page = name(object, "Type").as_deref() == Some(b"Page");
        if page {
            if let Some(contents) = object.get_dict("Contents")? {
                if contents.is_array()? {
                    for index in 0..contents.len()? {
                        streams.extend(contents.get_array(index as i32)?);
                    }
                } else {
                    streams.push(contents);
                }
            }
        } else if name(object, "Subtype").as_deref() == Some(b"Type3") {
            if let Some(letters) = dict(object, "CharProcs")? {
                let letters = dict_entries(&letters)?;
                streams.extend(letters.into_iter().filter_map(|(_, letter)| letter));
            }
        } else if name(object, "Subtype").as_deref() == Some(b"Form")
            || object.get_dict("PatternType")?.is_some()
            || object.get_dict("BBox")?.is_some()
        {
            streams.push(reference.try_clone()?);
        }
        let list = match object.get_dict_inheritable("Resources") {
            Ok(list) if page => list,
            _ => object.get_dict("Resources")?,
        };
        let mut used = HashSet::new();
        for stream in streams {
            let content = match self.purpose {
                Purpose::Deletion => stream.read_sound_stream(),
                _ => stream.read_stream(),
            };
            match content {
                Ok(content) => used.extend(names(&content)),
                Err(_) if self.purpose == Purpose::Redaction || !stream.is_stream()? => {}
                Err(error) if self.purpose == Purpose::Copy => return Err(error.into()),
                Err(_) => {
                    self.unsure |= !page;
                    for kind in BY_NAME {
                        let part = list.as_ref().map(|list| dict(list, kind)).transpose()?;
                        if let Some(part) = part.flatten() {
                            used.extend(dict_entries(&part)?.into_iter().map(|(name, _)| name));
                        }
                    }
                }
            }
        }
        for name in used {
            let mut own = false;
            for kind in self.by_name() {
                let part = list.as_ref().map(|list| dict(list, kind)).transpose()?;
                let Some(part) = part.flatten() else { continue };
                let Some(entry) = part.get_dict(&*name)? else {
                    continue;
                };
                own = true;
                let place = match number(&part) {
                    0 => -list.as_ref().map_or(0, number),
                    part => part,
                };
                if place == 0 || self.taken.insert((place, kind, name.clone())) {
                    self.take(&name, vec![entry])?;
                }
            }
            if !own && !page {
                self.borrow([name.clone()])?;
            }
            self.used.insert(name);
        }
        Ok(())
    }
}
