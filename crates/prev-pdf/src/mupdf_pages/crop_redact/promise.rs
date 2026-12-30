//! What a redaction promises, noted before it starts, and the check that the
//! file it would write keeps it. It judges that file alone, not the steps that
//! made it: the original is only replaced by one that passes.
//!
//! It asks three things. Does a letter, the dots of a picture, a mark or an
//! answer still stand under a redaction, or has one beside it moved or gone?
//! Does an object that no page draws, or a tag for screen readers, still hold
//! what was redacted? Are all pages and all other marks there?
//!
//! Letters are told apart by their shape, so ones that no table names count
//! too. Pages are never drawn: that could take forever, and a picture made
//! smaller changes its shades. So a drawing that is lost is not noticed. A redaction leaves words on purpose in the title, the subject, the
//! keywords, the bookmarks, the names of jump targets, the summary of a table
//! and what describes something beside it (`Alt`, `T`): not asked for either.

use super::covered::Found;
use super::drawn::inside;
use super::*;
use content::{Content, hash, shows_words};

mod content;

/// What a tag says instead of, or about, what it is for.
const SPOKEN: [&str; 4] = ["ActualText", "E", "Alt", "T"];

#[derive(Default)]
pub(crate) struct Promise {
    /// Each page's number, with those of its marks, links and fields.
    pages: Vec<(i32, Vec<i32>)>,
    redacted: Vec<Redacted>,
    gone: HashSet<i32>,
    answers: HashSet<i32>,
    /// What the redacted pages drew.
    pub(super) drew: HashSet<i32>,
}

struct Redacted {
    page: usize,
    whole: bool,
    kept: Vec<i32>,
    /// `None` if the page could not be read.
    content: Option<Content>,
}

/// What the tags of a page may no longer say: anything, or these words.
struct Unsaid {
    whole: bool,
    words: HashSet<String>,
}

/// For the log, so without the words themselves.
fn ensure(kept: bool, what: &str) -> Result<()> {
    if kept {
        return Ok(());
    }
    Err(Error::Engine(format!(
        "the redacted file is not as it should be: {what}"
    )))
}

fn numbers(entries: &[PdfObject]) -> Result<Vec<i32>> {
    let mut numbers = Vec::new();
    for entry in entries {
        if entry.is_dict()? {
            numbers.push(number(entry));
        }
    }
    Ok(numbers)
}

fn pages_and_marks(document: &PdfDocument) -> Result<Vec<(i32, Vec<i32>)>> {
    (0..page_count(document)?)
        .map(|index| {
            let page = document.find_page(index as i32)?;
            let marks = page.get_dict("Annots")?.map(|marks| inside(&marks));
            let marks = marks.transpose()?.unwrap_or_default();
            Ok((number(&page), numbers(&marks)?))
        })
        .collect()
}

impl Promise {
    pub(super) fn redacts(&mut self, index: usize, page: &PdfPage, found: &Found) -> Result<()> {
        self.gone.extend(&found.gone);
        self.answers.extend(found.answers()?);
        let ctm = page.ctm()?;
        let on_page =
            |[x0, y0, x1, y1]: &[f32; 4]| mupdf::Rect::new(*x0, *y0, *x1, *y1).transform(&ctm);
        self.redacted.push(Redacted {
            page: index,
            whole: found.whole,
            kept: numbers(&found.kept)?,
            content: Content::of(page, found.redacted.iter().map(on_page).collect(), false).ok(),
        });
        Ok(())
    }

    /// Notes all pages and marks, once every redacted page is known.
    pub(super) fn keeps_the_rest(&mut self, document: &PdfDocument) -> Result<()> {
        self.pages = pages_and_marks(document)?;
        for redacted in &mut self.redacted {
            self.pages[redacted.page].1 = std::mem::take(&mut redacted.kept);
        }
        for (_, marks) in &mut self.pages {
            marks.retain(|mark| !self.gone.contains(mark));
        }
        Ok(())
    }

    /// Fails unless `saved` keeps the promise.
    pub(crate) fn check(&self, saved: &[u8], password: Option<&str>) -> Result<()> {
        let mut document = PdfDocument::from_bytes(saved)?;
        let opens = !document.needs_password()? || document.authenticate(password.unwrap_or(""))?;
        ensure(opens, "its password")?;
        let same = pages_and_marks(&document)? == self.pages;
        ensure(same, "a page or a mark is missing or left over")?;
        for mark in &self.gone {
            let mark = document.new_indirect(*mark, 0)?;
            ensure(mark.get_dict("Rect")?.is_none(), "a mark is left over")?;
        }
        for field in &self.answers {
            let field = document.new_indirect(*field, 0)?;
            for key in ["V", "DV", "RV", "I"] {
                ensure(field.get_dict(key)?.is_none(), "an answer is left over")?;
            }
        }
        let mut unsaid = HashMap::new();
        for redacted in &self.redacted {
            let words = match &redacted.content {
                Some(before) => {
                    let page = document.load_pdf_page(redacted.page as i32)?;
                    let after = Content::of(&page, before.marks.clone(), true)?;
                    let words = before.kept_in(&after)?;
                    // It can fill something else too, and show no words there.
                    let named = Drawn::on(&page.object())?;
                    let left = before
                        .redacted_patterns()
                        .any(|pattern| named.contains(&pattern));
                    ensure(!left, "a pattern with words")?;
                    words
                }
                None => {
                    ensure(false, "a page that could not be read")?;
                    HashSet::new()
                }
            };
            let whole = redacted.whole;
            unsaid.insert(self.pages[redacted.page].0, Unsaid { whole, words });
        }
        self.nothing_unused(&document)?;
        let drawings = self
            .redacted
            .iter()
            .filter_map(|page| page.content.as_ref());
        no_drawn_words(
            &document,
            &drawings.flat_map(Content::redacted_drawings).collect(),
        )?;
        nothing_said(&document, &unsaid)
    }

    /// Whether everything the redacted pages drew is gone or still drawn.
    fn nothing_unused(&self, document: &PdfDocument) -> Result<()> {
        let mut left = Vec::new();
        for object in &self.drew {
            if present(document, *object)? {
                left.push(*object);
            }
        }
        for redacted in self.redacted.iter().filter(|_| !self.drew.is_empty()) {
            let drawn = Drawn::on(&document.find_page(redacted.page as i32)?)?;
            left.retain(|object| !drawn.contains(object));
        }
        if !left.is_empty() {
            let drawn = Drawn::anywhere(document)?;
            left.retain(|object| !drawn.contains(object));
        }
        ensure(left.is_empty(), "an object that no page draws")
    }
}

/// Calls `visit` for every dictionary in the file, also one inside another.
fn each_dict(
    document: &PdfDocument,
    mut visit: impl FnMut(&PdfObject) -> Result<()>,
) -> Result<()> {
    walk_objects(document, |_, object| {
        let mut parts = vec![object.try_clone()?];
        while let Some(part) = parts.pop() {
            if part.is_dict()? {
                visit(&part)?;
            }
            for part in inside(&part)? {
                if !part.is_indirect()? {
                    parts.push(part);
                }
            }
        }
        Ok(())
    })?;
    Ok(())
}

/// Fails if a font still has one of `drawings`, of letters that are redacted,
/// and it shows words itself.
fn no_drawn_words(document: &PdfDocument, drawings: &HashSet<u64>) -> Result<()> {
    if drawings.is_empty() {
        return Ok(());
    }
    each_dict(document, |font| {
        if name(font, "Subtype").as_deref() != Some(b"Type3") {
            return Ok(());
        }
        let letters = dict(font, "CharProcs")?.map(|letters| inside(&letters));
        for letter in letters.transpose()?.unwrap_or_default() {
            let drawing = letter.read_stream().unwrap_or_default();
            if !drawings.contains(&hash(&drawing)) {
                continue;
            }
            let mut words = shows_words(&drawing);
            for form in Drawn::on(font)? {
                let form = document.new_indirect(form, 0)?;
                words |= name(&form, "Subtype").as_deref() == Some(b"Form")
                    && form.is_stream()?
                    && shows_words(&form.read_stream()?);
            }
            ensure(!words, "words in the drawing of a letter")?;
        }
        Ok(())
    })
}

fn says(text: &str, words: &HashSet<String>) -> bool {
    text.split(|letter: char| !letter.is_alphanumeric())
        .any(|word| words.contains(word))
}

/// The pages that `tag` is about, and whether there are tags in it.
fn about(tag: &PdfObject) -> Result<(HashSet<i32>, bool)> {
    let (mut pages, mut holds_tags) = (HashSet::new(), false);
    let kids = match tag.get_dict("K")? {
        Some(kids) if kids.is_array()? => inside(&kids)?,
        kid => kid.into_iter().collect(),
    };
    for kid in kids.iter().filter(|kid| matches!(kid.is_dict(), Ok(true))) {
        if kid.get_dict("S")?.is_some() {
            holds_tags = true;
        } else {
            pages.extend(kid.get_dict("Pg")?.map(|page| number(&page)));
        }
    }
    let mut around = Some(tag.try_clone()?);
    for _ in 0..FIELD_DEPTH {
        let Some(tag) = around else { break };
        if let Some(page) = tag.get_dict("Pg")? {
            pages.insert(number(&page));
            break;
        }
        around = dict(&tag, "P")?;
    }
    Ok((pages, holds_tags))
}

/// Fails if a tag still says what was redacted. A tag that names no page is
/// taken to be about any, unless it only holds other tags.
fn nothing_said(document: &PdfDocument, unsaid: &HashMap<i32, Unsaid>) -> Result<()> {
    let words = unsaid.values().flat_map(|page| page.words.iter().cloned());
    let words: HashSet<String> = words.collect();
    if words.is_empty() && !unsaid.values().any(|page| page.whole) {
        return Ok(());
    }
    let still_said = |tag: &PdfObject, key: &str, text: &str| -> Result<bool> {
        let (pages, holds_tags) = about(tag)?;
        let mut redacted = pages.iter().filter_map(|page| unsaid.get(page));
        let instead = matches!(key, "ActualText" | "E");
        Ok(!text.trim().is_empty()
            && (pages.is_empty() && !holds_tags && says(text, &words)
                || redacted.any(|page| page.whole || instead && says(text, &page.words))))
    };
    each_dict(document, |part| {
        let tag = part.get_dict("S")?.is_some()
            && (part.get_dict("P")?.is_some() || part.get_dict("K")?.is_some());
        for key in SPOKEN.iter().filter(|_| tag) {
            let text = part.get_dict(*key)?.map(|text| text.as_string());
            let text = text.and_then(|text| text.ok()).unwrap_or_default();
            ensure(!still_said(part, key, &text)?, "a tag")?;
        }
        Ok(())
    })
}
