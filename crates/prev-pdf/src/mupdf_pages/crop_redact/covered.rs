//! What lies on a page under its redactions: marks, comments, links and form
//! fields. One that a redaction only partly covers goes too. So do the other
//! places that repeat its words: its pop-up and replies, the value its field
//! shares with other boxes, the tags for screen readers and a form's XFA copy.
//!
//! A covered box takes the value it shows with it, so other boxes of the same
//! field turn blank. A round or tick box shows one if it is on, or if the
//! field's value is its own: some apps write the value and not `AS`, and the
//! value as text, which can take two bytes a letter.
//!
//! A highlight over several lines counts line by line, unless its lines are
//! not where its `Rect` is. A note's icon stays upright and the same size when
//! its page is turned, so where it is drawn counts as well as its `Rect`.
//!
//! A broken file can refer to an object it lacks, or lead round in a circle.
//! That counts as nothing being there: an error here would come after some
//! pages have changed. A signature that certifies the document is listed in
//! the catalog's `Perms` too, and goes from there.

use super::drawn::inside;
use super::*;
use crate::mupdf_annotations::value_owner;
use mupdf::pdf::{AnnotationFlags, PdfAnnotation, PdfPage, WidgetType};

type Area = [f32; 4];

/// A page's annotations, before it is redacted.
pub(super) struct Found {
    covered: Vec<PdfObject>,
    pub(super) kept: Vec<PdfObject>,
    pub(super) gone: HashSet<i32>,
    /// Where MuPDF takes letters and pictures out.
    pub(super) redacted: Vec<Area>,
    /// Whether one redaction covers all of the page.
    pub(super) whole: bool,
}

#[derive(Default)]
pub(super) struct Covered {
    gone: HashSet<i32>,
    emptied: HashSet<i32>,
    values: HashSet<i32>,
    fields: bool,
}

fn inherited(widget: &PdfObject, key: &str) -> Option<PdfObject> {
    widget.get_dict_inheritable(key).ok().flatten()
}

fn leads_to(object: &PdfObject, key: &str, numbers: &HashSet<i32>) -> Result<bool> {
    let target = object.get_dict(key)?;
    Ok(target.is_some_and(|target| numbers.contains(&number(&target))))
}

fn floats(object: &PdfObject, key: &str) -> Result<Vec<f32>> {
    let Some(array) = object.get_dict(key)? else {
        return Ok(Vec::new());
    };
    (0..array.len()?)
        .map(|index| match array.get_array(index as i32)? {
            Some(value) => Ok(value.as_float()?),
            None => Ok(0.),
        })
        .collect()
}

fn around(corners: &[f32]) -> Area {
    let mut area = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for [x, y] in corners.as_chunks::<2>().0 {
        area = [
            area[0].min(*x),
            area[1].min(*y),
            area[2].max(*x),
            area[3].max(*y),
        ];
    }
    area
}

fn overlap(a: &Area, b: &Area) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

fn lines(annotation: &PdfObject) -> Result<Vec<Area>> {
    let corners = floats(annotation, "QuadPoints")?;
    let lines = corners.as_chunks::<8>().0.iter();
    Ok(lines.map(|line| around(line)).collect())
}

fn areas(annotation: &PdfObject) -> Result<Vec<Area>> {
    let rect = around(&floats(annotation, "Rect")?);
    let mut areas = match name(annotation, "Subtype").as_deref() {
        Some(b"Redact" | b"Highlight" | b"Underline" | b"Squiggly" | b"StrikeOut") => {
            lines(annotation)?
        }
        _ => Vec::new(),
    };
    if areas.is_empty() || !areas.iter().all(|area| overlap(area, &rect)) {
        areas.push(rect);
    }
    Ok(areas)
}

fn upright(page: &PdfPage) -> Result<HashMap<i32, Area>> {
    let mut shown = HashMap::new();
    let Some(back) = page.ctm()?.invert() else {
        return Ok(shown);
    };
    let mut add = |annotation: &PdfAnnotation| -> Result<()> {
        let fixed = AnnotationFlags::NO_ROTATE | AnnotationFlags::NO_ZOOM;
        if annotation.flags()?.intersects(fixed) {
            let area = annotation.bounds()?.transform(&back);
            shown.insert(annotation.xref()?, [area.x0, area.y0, area.x1, area.y1]);
        }
        Ok(())
    };
    page.annotations().try_for_each(|mark| add(&mark))?;
    page.widgets()
        .try_for_each(|field| add(field.annotation()))?;
    Ok(shown)
}

/// Sorts the annotations of `page` into what its redactions cover and what
/// they leave.
pub(super) fn find(page: &PdfPage) -> Result<Found> {
    let mut entries = Vec::new();
    if let Some(annotations) = page.object().get_dict("Annots")? {
        for index in 0..annotations.len()? {
            entries.extend(annotations.get_array(index as i32)?);
        }
    }
    let upright = upright(page)?;
    let is = |entry: &PdfObject, kind: &[u8]| name(entry, "Subtype").as_deref() == Some(kind);
    let (mut redacted, mut taken_out) = (Vec::new(), Vec::new());
    for entry in entries.iter().filter(|entry| is(entry, b"Redact")) {
        redacted.extend(areas(entry)?);
        let lines = lines(entry)?;
        if lines.is_empty() {
            taken_out.push(around(&floats(entry, "Rect")?));
        }
        taken_out.extend(lines);
    }
    let whole = page
        .ctm()?
        .invert()
        .map(|back| page.bounds().map(|all| all.transform(&back)));
    let whole = whole.transpose()?.is_some_and(|all| {
        // Half a point is lost when a mark is written.
        let inner = [all.x0 + 0.5, all.y0 + 0.5, all.x1 - 0.5, all.y1 - 0.5];
        redacted.iter().any(|mark| {
            mark[0] <= inner[0] && mark[1] <= inner[1] && mark[2] >= inner[2] && mark[3] >= inner[3]
        })
    });
    let covers = |entry: &PdfObject, gone: &HashSet<i32>| -> Result<bool> {
        if is(entry, b"Redact") || gone.contains(&number(entry)) || leads_to(entry, "IRT", gone)? {
            return Ok(true);
        }
        if is(entry, b"Popup") && entry.get_dict("Parent")?.is_some() {
            return leads_to(entry, "Parent", gone);
        }
        let mut areas = areas(entry)?;
        areas.extend(upright.get(&number(entry)).filter(|_| number(entry) > 0));
        Ok(areas.iter().any(|a| redacted.iter().any(|b| overlap(a, b))))
    };
    let mut gone = HashSet::new();
    loop {
        let before = gone.len();
        for entry in &entries {
            if covers(entry, &gone)? {
                gone.insert(number(entry));
                if let Some(popup) = entry.get_dict("Popup")?
                    && is(&popup, b"Popup")
                {
                    gone.insert(number(&popup));
                }
                gone.remove(&0);
            }
        }
        if gone.len() == before {
            break;
        }
    }
    let (mut covered, mut kept) = (Vec::new(), Vec::new());
    for entry in entries {
        if covers(&entry, &gone)? {
            covered.push(entry);
        } else {
            kept.push(entry);
        }
    }
    Ok(Found {
        covered,
        kept,
        gone,
        redacted: taken_out,
        whole,
    })
}

impl Found {
    /// The numbers of the fields that hold a covered answer.
    pub(super) fn answers(&self) -> Result<HashSet<i32>> {
        let mut answers = HashSet::new();
        for entry in &self.covered {
            if is_widget(entry)? {
                answers.extend(holders(entry)?.iter().map(number));
            }
        }
        answers.remove(&0);
        Ok(answers)
    }
}

/// `widget` and the fields above it, if it shows the answer they hold.
fn holders(widget: &PdfObject) -> Result<Vec<PdfObject>> {
    let ticks =
        inherited(widget, "FT").is_some_and(|kind| kind.as_name().is_ok_and(|kind| kind == b"Btn"));
    let mut holders = Vec::new();
    if ticks && !ticked(widget)? {
        return Ok(holders);
    }
    let mut above = Some(widget.try_clone()?);
    for _ in 0..FIELD_DEPTH {
        let Some(field) = above else { break };
        above = dict(&field, "Parent")?;
        holders.push(field);
    }
    Ok(holders)
}

impl Covered {
    /// Leaves on `page`, now redacted, only what the redactions did not cover.
    pub(super) fn take_off(
        &mut self,
        document: &PdfDocument,
        page: &PdfPage,
        found: Found,
    ) -> Result<()> {
        for mut entry in found.covered {
            if is_widget(&entry)? {
                self.fields = true;
                self.empty(&mut entry)?;
            }
        }
        self.gone.extend(found.gone);
        let mut page = page.object();
        if found.kept.is_empty() {
            return page.dict_delete("Annots").map_err(Error::from);
        }
        let mut kept = document.new_array()?;
        for entry in found.kept {
            kept.array_push(entry)?;
        }
        page.dict_put("Annots", kept).map_err(Error::from)
    }

    fn empty(&mut self, widget: &mut PdfObject) -> Result<()> {
        let holders = holders(widget)?;
        if !holders.is_empty() {
            let owner = value_owner(widget)?;
            if owner.is_dict()? && number(&owner) > 0 && number(&owner) != number(widget) {
                self.emptied.insert(number(&owner));
            }
        }
        for mut field in holders {
            if let Some(value) = field.get_dict("V")? {
                self.values.insert(number(&value));
            }
            for key in ["V", "DV", "RV", "I"] {
                field.dict_delete(key)?;
            }
        }
        for key in ["V", "DV", "RV", "TU", "AS", "AP"] {
            widget.dict_delete(key)?;
        }
        Ok(())
    }

    /// Takes what was covered out of the rest of the document.
    pub(super) fn forget(mut self, document: &PdfDocument) -> Result<()> {
        if self.gone.is_empty() {
            return Ok(());
        }
        let fields = detach_fields(document, &self.gone)?;
        self.gone.extend(fields.iter().map(|field| field.object));
        self.values.remove(&0);
        forget_permits(document, &self.values)?;
        if self.fields
            && let Some(mut form) = dict(&document.catalog()?, "AcroForm")?
        {
            form.dict_delete("XFA")?;
            let flags = form.get_dict("SigFlags")?;
            form.dict_delete("SigFlags")?;
            if let Some(flags) = flags
                && is_signed(document)?
            {
                form.dict_put("SigFlags", flags)?;
            }
        }
        forget_tags(document, &self.gone, true)?;
        let_go(document, &self.gone)?;
        draw_emptied(document, &self.emptied)
    }
}

fn ticked(widget: &PdfObject) -> Result<bool> {
    let state = name(widget, "AS");
    if state.as_ref().is_some_and(|state| state != b"Off") {
        return Ok(true);
    }
    let value = match inherited(widget, "V") {
        Some(value) if value.is_name()? => value.as_name()?,
        Some(value) => match value.as_string() {
            Ok(words) => words.into_bytes(),
            Err(_) => value.as_bytes()?,
        },
        None => return Ok(false),
    };
    let mut states = Vec::new();
    if let Some(looks) = widget.get_dict("AP")?
        && let Some(look) = looks.get_dict("N")?
        && !look.is_stream()?
    {
        states.extend(dict_entries(&look)?.into_iter().map(|(state, _)| state));
        states.retain(|state| state != b"Off");
    }
    let own = states.contains(&value) || states.is_empty() && state.is_none();
    Ok(own && !value.is_empty() && value != b"Off")
}

fn forget_permits(document: &PdfDocument, signatures: &HashSet<i32>) -> Result<()> {
    let mut catalog = document.catalog()?;
    let Some(mut permits) = dict(&catalog, "Perms")? else {
        return Ok(());
    };
    for (key, value) in dict_entries(&permits)? {
        if value.is_some_and(|value| signatures.contains(&number(&value))) {
            permits.dict_delete(key)?;
        }
    }
    if permits.dict_len()? == 0 {
        catalog.dict_delete("Perms")?;
    }
    Ok(())
}

/// Takes the words out of the tags about what is `gone`, and with `around` out
/// of those around them too.
pub(in crate::mupdf_pages) fn forget_tags(
    document: &PdfDocument,
    gone: &HashSet<i32>,
    around: bool,
) -> Result<()> {
    if document.catalog()?.get_dict("StructTreeRoot")?.is_none() {
        return Ok(());
    }
    let mut tags = Vec::new();
    walk_objects(document, |tag, object| {
        let Some(kids) = object.get_dict("K")? else {
            return Ok(());
        };
        let mut holds = false;
        for key in ["Obj", "Stm"] {
            holds |= leads_to(&kids, key, gone)?;
            for index in 0..kids.len()? {
                if let Some(kid) = kids.get_array(index as i32)? {
                    holds |= leads_to(&kid, key, gone)?;
                }
            }
        }
        if holds {
            tags.push(tag);
        }
        Ok(())
    })?;
    let mut done = HashSet::new();
    for tag in tags {
        let mut tag = document.new_indirect(tag, 0)?;
        if around {
            forget_words(&mut tag, &mut done)?;
        } else {
            drop_words(&mut tag)?;
        }
    }
    Ok(())
}

/// The entries of a tag that repeat the words of what it is about.
pub(in crate::mupdf_pages) const TAG_WORDS: [&str; 4] = ["ActualText", "Alt", "E", "T"];

pub(in crate::mupdf_pages) fn drop_words(tag: &mut PdfObject) -> Result<()> {
    for key in TAG_WORDS {
        tag.dict_delete(key)?;
    }
    Ok(())
}

/// Takes the words out of `tag` and those around it, up to one in `done`.
fn forget_words(tag: &mut PdfObject, done: &mut HashSet<i32>) -> Result<()> {
    let mut around = None;
    loop {
        let tag = around.as_mut().unwrap_or(&mut *tag);
        if number(tag) > 0 && !done.insert(number(tag)) {
            return Ok(());
        }
        drop_words(tag)?;
        let Some(next) = dict(tag, "P")? else {
            return Ok(());
        };
        around = Some(next);
    }
}

/// The numbers of the marked content of `holder`, a page or form, itself, not
/// in what it draws. `lists` are its resources.
fn marks(holder: PdfObject, lists: Option<PdfObject>) -> Result<HashSet<i32>> {
    let mut marks = HashSet::new();
    if let Some(lists) = lists
        && let Some(named) = dict(&lists, "Properties")?
    {
        for entry in inside(&named)? {
            marks.extend(entry.get_dict("MCID")?.and_then(|mark| mark.as_int().ok()));
        }
    }
    let streams = match holder.get_dict("Contents")? {
        _ if holder.is_stream()? => vec![holder],
        Some(streams) if streams.is_array()? => inside(&streams)?,
        stream => stream.into_iter().collect(),
    };
    for stream in streams {
        let content = stream.read_stream().unwrap_or_default();
        for mark in String::from_utf8_lossy(&content).split("/MCID").skip(1) {
            let mark = mark
                .trim_start()
                .split(|digit: char| !digit.is_ascii_digit());
            marks.extend(mark.take(1).flat_map(str::parse::<i32>));
        }
    }
    marks.retain(|mark| (0..100_000).contains(mark));
    Ok(marks)
}

/// The file's own lists of the tags about a page or form, by `StructParents`.
fn own_lists(tree: &PdfObject) -> Result<HashMap<i32, HashSet<i32>>> {
    let mut lists: HashMap<_, HashSet<_>> = HashMap::new();
    let mut seen = HashSet::new();
    let mut stack: Vec<_> = tree.get_dict("ParentTree")?.into_iter().collect();
    while let Some(node) = stack.pop() {
        if number(&node) > 0 && !seen.insert(number(&node)) {
            continue;
        }
        if let Some(kids) = node.get_dict("Kids")? {
            stack.extend(inside(&kids)?);
        }
        let entries = node.get_dict("Nums")?;
        let entries = entries.map(|entries| inside(&entries)).transpose()?;
        for [key, tags] in entries.unwrap_or_default().as_chunks::<2>().0 {
            if tags.is_array()? {
                let list = lists.entry(key.as_int()?).or_default();
                list.extend(inside(tags)?.iter().map(number).filter(|tag| *tag > 0));
            }
        }
    }
    Ok(lists)
}

/// A page before its redaction.
struct Content {
    marks: HashSet<i32>,
    /// The numbers that content in a form on the page has.
    in_forms: HashSet<i32>,
    listed: HashSet<i32>,
    /// The tag about each mark, by its place, and whether it is in `listed`.
    tags: HashMap<i32, (usize, bool)>,
}

impl Content {
    fn of(document: &PdfDocument, page: &PdfObject, listed: HashSet<i32>) -> Result<Self> {
        let lists = || page.get_dict_inheritable("Resources");
        let mut in_forms = HashSet::new();
        for form in Drawn::on(page)? {
            let form = document.new_indirect(form, 0)?;
            if name(&form, "Subtype").as_deref() == Some(b"Form") {
                let own = form.get_dict("Resources")?;
                in_forms.extend(marks(form, own.map_or_else(lists, |own| Ok(Some(own)))?)?);
            }
        }
        Ok(Self {
            marks: marks(page.try_clone()?, lists()?)?,
            in_forms,
            listed,
            tags: HashMap::new(),
        })
    }

    /// Each tag at the number of its mark, where MuPDF looks first, and then
    /// all that the file lists.
    fn list(self, document: &PdfDocument, tags: &[PdfObject]) -> Result<PdfObject> {
        let mut list = document.new_array()?;
        for (mark, (tag, _)) in self.tags {
            while list.len()? <= mark as usize {
                list.array_push(document.new_null())?;
            }
            list.array_put(mark, tags[tag].try_clone()?)?;
        }
        for tag in self.listed {
            list.array_push(document.new_indirect(tag, 0)?)?;
        }
        Ok(list)
    }
}

/// The tags about each of `redacted`, by the number of the content they are
/// about, for [`with_tags`]. A tag that may be about one of these pages, of
/// which `pages` are all, loses its words here if it is not certain what it is
/// about: if it names no page, has no content, or more than the page's own.
/// Content in a form is counted on its own, so its tag can say the same number
/// as another about the page. The page's is then the one that the file lists.
/// On a page redacted as a whole all tags lose their words: one can be about
/// something that shows nothing, or that MuPDF cannot take out.
pub(super) fn sort_tags(
    document: &PdfDocument,
    pages: &HashSet<i32>,
    redacted: &[(PdfObject, bool)],
) -> Result<HashMap<i32, PdfObject>> {
    let root = || document.catalog()?.get_dict("StructTreeRoot");
    let (Some(tree), Some(item)) = (root()?, root()?) else {
        return Ok(HashMap::new());
    };
    let own = own_lists(&tree)?;
    let mut marked = HashMap::new();
    let mut whole = HashSet::new();
    for (page, all) in redacted {
        whole.extend(all.then(|| number(page)));
        let key = page.get_dict("StructParents")?;
        let listed = key.and_then(|key| own.get(&key.as_int().ok()?));
        let content = Content::of(document, page, listed.cloned().unwrap_or_default())?;
        marked.insert(number(page), content);
    }
    let (mut seen, mut done) = (HashSet::new(), HashSet::new());
    // Each tag as it stands in the file: a clone of one without a number is a copy.
    let mut tags = vec![tree];
    // Something in a tag, the place of that tag, and the page it is about.
    let mut stack = vec![(item, 0, 0)];
    while let Some((item, mut tag, page)) = stack.pop() {
        let own = item.get_dict("Pg")?.map_or(0, |page| number(&page));
        let page = if pages.contains(&own) { own } else { page };
        let mut certain = false;
        if number(&item) > 0 && !seen.insert(number(&item)) {
            // Two tags have it.
        } else if item.is_int()? {
            let mark = item.as_int()?;
            let about = number(&tags[tag]);
            if let Some(content) = marked.get_mut(&page)
                && about > 0
                && content.marks.contains(&mark)
            {
                let listed = content.listed.contains(&about);
                certain = listed || !content.in_forms.contains(&mark);
                if certain && let Some((other, sure)) = content.tags.get(&mark) {
                    certain = listed && !sure;
                    if listed || !sure {
                        forget_words(&mut tags[*other], &mut done)?;
                    }
                }
                if certain {
                    content.tags.insert(mark, (tag, listed));
                }
            }
        } else if let Some(shown) = item.get_dict("Obj")? {
            // Which marks and fields go is known.
            certain = shown.is_dict()? && !shown.is_stream()?;
        } else if item.is_array()? {
            let mut inner = inside(&item)?;
            inner.retain(|item| !item.is_null().unwrap_or(true));
            // MuPDF does not look into a list in a list.
            certain =
                !inner.is_empty() && !inner.iter().any(|item| item.is_array().unwrap_or(true));
            stack.extend(inner.into_iter().map(|item| (item, tag, page)));
        } else if item.is_dict()?
            && item.get_dict("MCID")?.is_none()
            && item.get_dict("Subtype")?.is_none()
        {
            // The words around it are found by way of `P`.
            let around = item.get_dict("P")?.map_or(0, |around| number(&around));
            if around <= 0 || around != number(&tags[tag]) {
                forget_words(&mut tags[tag], &mut done)?;
            }
            tag = tags.len();
            // Last, so first, the tree; what only its lists have counts too.
            for key in ["IDTree", "ParentTree", "Names", "Nums", "Kids", "K"] {
                if let Some(inner) = item.get_dict(key)? {
                    stack.push((inner, tag, page));
                    certain = true;
                }
            }
            tags.push(item);
        }
        if !certain && (page == 0 || marked.contains_key(&page)) || whole.contains(&page) {
            forget_words(&mut tags[tag], &mut done)?;
        }
    }
    let lists = marked.into_iter();
    lists
        .map(|(page, content)| Ok((page, content.list(document, &tags)?)))
        .collect()
}

/// Runs `redact` on `page` while the tag tree has `tags` as the list for it.
/// MuPDF takes out the words of the tags that it finds there. Apple's PDFs have
/// no list, and others leave some out.
pub(super) fn with_tags(
    document: &PdfDocument,
    page: &mut PdfObject,
    tags: Option<PdfObject>,
    redact: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let tree = document.catalog()?.get_dict("StructTreeRoot")?;
    let (Some(tags), Some(mut tree)) = (tags, tree) else {
        return redact();
    };
    let own = (
        page.get_dict("StructParents")?,
        tree.get_dict("ParentTree")?,
    );
    // The file's own list still has those of the forms on the page.
    let mut lists = document.new_array()?;
    for (last, tags) in [(i32::MAX - 1, None), (i32::MAX, Some(tags))] {
        let mut part = match (&own.1, &tags) {
            (Some(own), None) if own.is_dict()? => own.copy_dict()?,
            _ => document.new_dict()?,
        };
        let mut limits = document.new_array()?;
        limits.array_push(PdfObject::new_int(if tags.is_some() {
            last
        } else {
            i32::MIN
        })?)?;
        limits.array_push(PdfObject::new_int(last)?)?;
        part.dict_put("Limits", limits)?;
        if let Some(tags) = tags {
            let mut entry = document.new_array()?;
            entry.array_push(PdfObject::new_int(last)?)?;
            entry.array_push(tags)?;
            part.dict_put("Nums", entry)?;
        }
        lists.array_push(part)?;
    }
    let mut list = document.new_dict()?;
    list.dict_put("Kids", lists)?;
    page.dict_put("StructParents", PdfObject::new_int(i32::MAX)?)?;
    tree.dict_put("ParentTree", list)?;
    redact()?;
    put_back(page, "StructParents", own.0)?;
    put_back(&mut tree, "ParentTree", own.1)
}

fn put_back(holder: &mut PdfObject, key: &str, value: Option<PdfObject>) -> Result<()> {
    match value {
        Some(value) => holder.dict_put(key, value)?,
        None => holder.dict_delete(key)?,
    }
    Ok(())
}

fn draw_emptied(document: &PdfDocument, emptied: &HashSet<i32>) -> Result<()> {
    if emptied.is_empty() {
        return Ok(());
    }
    for index in 0..page_count(document)? {
        let page = document.load_pdf_page(index as i32)?;
        for mut widget in page.widgets() {
            let mut object = widget.annotation().object();
            if !emptied.contains(&number(&value_owner(&object)?)) {
                continue;
            }
            if matches!(
                widget.r#type()?,
                WidgetType::Checkbox | WidgetType::RadioButton
            ) {
                object.dict_put("AS", document.new_name("Off")?)?;
                if let Some(looks) = dict(&object, "AP")? {
                    let mut looks = looks.copy_dict()?;
                    looks.dict_delete("R")?;
                    looks.dict_delete("D")?;
                    object.dict_put("AP", looks)?;
                } else {
                    object.dict_delete("AP")?;
                }
            } else {
                object.dict_delete("AP")?;
                widget.request_appearance()?;
                widget.update()?;
            }
        }
    }
    Ok(())
}
