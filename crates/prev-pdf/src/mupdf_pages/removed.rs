//! What a deleted page leaves in the rest of the document: entries for its
//! pictures in a list that pages share, references to its marks and fields, and
//! its words in the tags for screen readers. All of it goes when the document is
//! written, from the copy that is written, never from the open document.
//!
//! What goes is only what the page used and nothing else does. Each cut is
//! kept in memory with the place it was made at, so Undo after a save finds the
//! lists as they were. A cut is undone when what it led to is back, so a page
//! that comes back brings nothing of another that stays deleted.

use super::*;

/// Readers do without this entry, and Cove knows a page by it.
pub(super) fn name_page(page: &mut PdfObject) -> Result<()> {
    if name(page, "Type").as_deref() != Some(b"Page") {
        page.dict_put("Type", PdfObject::new_name("Page")?)?;
    }
    Ok(())
}

/// [`name_page`] for every page of `document`, since a link from a page to
/// another without a type would seem to lead to something of its own.
pub(crate) fn name_pages(document: &PdfDocument) -> Result<()> {
    for index in 0..page_count(document)? {
        name_page(&mut document.find_page(index as i32)?)?;
    }
    Ok(())
}

/// The place reached in an object while it is changed, and the cuts made.
#[derive(Default)]
pub(super) struct Trail {
    pub holder: i32,
    pub path: Vec<Step>,
    pub cuts: Vec<Cut>,
}

impl Trail {
    /// Notes that `value` goes from `last` in the place reached.
    pub fn cut(&mut self, last: Step, value: &PdfObject, needs: Vec<i32>) -> Result<()> {
        let mut path = self.path.clone();
        path.push(last);
        self.cuts.push(Cut {
            holder: self.holder,
            path,
            value: pdf_text(value)?.0,
            needs,
            pages: Vec::new(),
        });
        Ok(())
    }
}

/// `value` as PDF text, and the objects it refers to.
pub(super) fn pdf_text(value: &PdfObject) -> Result<(String, Vec<i32>)> {
    let (mut text, mut refs) = (String::new(), Vec::new());
    write_pdf_text(value, &mut text, &mut refs, true)?;
    Ok((text, refs))
}

/// The dictionary or array that holds the last step of `path` in `holder`.
fn place(document: &PdfDocument, holder: i32, path: &[Step]) -> Result<Option<PdfObject>> {
    let found = match holder {
        0 => Some(document.trailer()?),
        _ => document.new_indirect(holder, 0)?.resolve()?,
    };
    let Some(mut at) = found else {
        return Ok(None);
    };
    for step in &path[..path.len().saturating_sub(1)] {
        let next = match step {
            Step::Key(key) if at.is_dict()? => at.get_dict(key.as_slice())?,
            Step::Index(index) if at.is_array()? => at.get_array(*index)?,
            _ => None,
        };
        let Some(next) = next.filter(|next| !next.is_indirect().unwrap_or(true)) else {
            return Ok(None);
        };
        at = next;
    }
    Ok(Some(at))
}

/// Undoes each of `cuts` whose object is in `document` again, unless something
/// else has taken the place. Returns those still to undo.
pub(super) fn undo_cuts(document: &PdfDocument, cuts: &[Cut]) -> Result<Vec<Cut>> {
    let mut rest = Vec::new();
    for cut in cuts {
        let mut ready = cut.pages.is_empty();
        for page in &cut.pages {
            ready = ready || present(document, *page)?;
        }
        for object in &cut.needs {
            ready = ready && present(document, *object)?;
        }
        let place = place(document, cut.holder, &cut.path)?.filter(|_| ready);
        let (Some(mut place), Some(last)) = (place, cut.path.last()) else {
            rest.push(cut.clone());
            continue;
        };
        // Alone, a reference would be read as its number.
        let value = document.new_object_from_str(&format!("[{}]", cut.value))?;
        let Some(value) = value.get_array(0)? else {
            continue;
        };
        match last {
            Step::Key(key) if place.is_dict()? && place.get_dict(key.as_slice())?.is_none() => {
                place.dict_put(key.as_slice(), value)?;
            }
            Step::Index(index) if place.is_array()? && *index < place.len()? as i32 => {
                let now = place.get_array(*index)?;
                if now.is_none_or(|now| now.is_null().unwrap_or(false)) {
                    place.array_put(*index, value)?;
                }
            }
            _ => {}
        }
    }
    Ok(rest)
}

/// Every mark, link and field on `page` that has a number, and their pop-ups.
fn page_marks(page: &PdfObject) -> Result<HashSet<i32>> {
    let mut marks = HashSet::new();
    let Some(list) = page.get_dict("Annots")? else {
        return Ok(marks);
    };
    if !list.is_array()? {
        return Ok(marks);
    }
    for index in 0..list.len()? {
        let Some(mark) = list.get_array(index as i32)? else {
            continue;
        };
        marks.insert(mark.as_indirect().unwrap_or(0));
        if let Some(popup) = mark.get_dict("Popup")? {
            marks.insert(popup.as_indirect().unwrap_or(0));
        }
    }
    marks.remove(&0);
    Ok(marks)
}

/// The numbers of the fields and boxes that the form of `document` lists.
fn listed_fields(document: &PdfDocument) -> Result<HashSet<i32>> {
    let mut listed = HashSet::new();
    let form = document.catalog()?.get_dict("AcroForm")?;
    let fields = form.map(|form| form.get_dict("Fields")).transpose()?;
    if let Some(fields) = fields.flatten()
        && fields.is_array()?
    {
        for index in 0..fields.len()? {
            if let Some(field) = fields.get_array(index as i32)? {
                field_subtree(&field, &mut listed, 0)?;
            }
        }
    }
    Ok(listed)
}

/// What `page`, about to be deleted, uses, and the numbers its lists have for
/// other pages only.
pub(super) fn note_page(page: &PdfObject) -> Result<(Gone, HashSet<i32>)> {
    let uses = Drawn::by(page)?;
    let gone = Gone {
        page: page.as_indirect()?,
        fields: Vec::new(),
        reached: uses.reached.into_iter().collect(),
        named: uses.named.into_iter().collect(),
        written: uses.written.into_iter().collect(),
    };
    Ok((gone, uses.spare))
}

/// The fields `taken` off the form with a deleted page, and all under them.
pub(super) fn all_fields(document: &PdfDocument, taken: &[DetachedField]) -> Result<Vec<i32>> {
    let mut fields = HashSet::new();
    for field in taken {
        let field = document.new_indirect(field.object, 0)?;
        field_subtree(&field, &mut fields, 0)?;
    }
    Ok(fields.into_iter().collect())
}

/// Whether the page `gone` tells of, back in `document`, uses all it did. `kept`
/// are its own objects: those of a field it shares may be others by now.
pub(super) fn is_whole(document: &PdfDocument, gone: &Gone, kept: &KeptObjects) -> Result<bool> {
    let now = Drawn::by(&document.new_indirect(gone.page, 0)?)?;
    let own: HashSet<i32> = kept.0.iter().map(|object| object.number).collect();
    let mut named = gone.named.iter().filter(|number| own.contains(number));
    Ok(named.all(|number| now.named.contains(number))
        && gone.written.iter().all(|entry| now.written.contains(entry)))
}

/// In `document`, a copy about to be written whole: pages no longer in its
/// page tree that something still leads to (a bookmark, a link, the tags
/// for accessibility, a form field's widget) and their marks are cut
/// loose, and form fields only on them go, so writing leaves
/// them all out. Older files that kept fields of removed pages are cleaned
/// the same way. With them goes what only the pages in `gone` used. In a copy
/// to give away (`strays`) so does each field that the form does not list and
/// no page shows. Returns the numbers of the objects still in use, and what was
/// cut.
pub(super) fn drop_orphans(
    document: &PdfDocument,
    gone: &[Gone],
    strays: bool,
) -> Result<(HashSet<i32>, Vec<Cut>)> {
    let mut live_pages = HashSet::new();
    let mut live_marks = HashSet::new();
    let mut live_widgets = HashSet::new();
    for index in 0..page_count(document)? {
        let mut page = document.find_page(index as i32)?;
        name_page(&mut page)?;
        live_pages.insert(page.as_indirect().unwrap_or(0));
        live_marks.extend(page_marks(&page)?);
        live_widgets.extend(page_widgets(&page)?);
    }
    // Undo may have brought one back since.
    let gone: Vec<&Gone> = gone
        .iter()
        .filter(|gone| gone.page > 0 && !live_pages.contains(&gone.page))
        .collect();
    let mut lost_pages: HashSet<i32> = gone.iter().map(|gone| gone.page).collect();
    let mut widget_pages = Vec::new();
    let mut unlisted = HashSet::new();
    let reachable = walk_objects(document, |number, object| {
        let page = name(object, "Type").as_deref() == Some(b"Page");
        if page && !live_pages.contains(&number) {
            lost_pages.insert(number);
        }
        let widget = is_widget(object)?;
        if widget && !live_widgets.contains(&number) {
            let page = object
                .get_dict("P")?
                .map_or(0, |page| page.as_indirect().unwrap_or(0));
            widget_pages.push((number, page));
        }
        let field = || -> Result<bool> {
            Ok(object.get_dict("T")?.is_some()
                && (object.get_dict("FT")?.is_some() || object.get_dict("Kids")?.is_some()))
        };
        if strays && (widget || field()?) {
            unlisted.insert(number);
        }
        Ok(())
    })?;
    if strays {
        let listed = listed_fields(document)?;
        unlisted.retain(|field| !listed.contains(field));
        for &widget in &live_widgets {
            let mut field = Some(document.new_indirect(widget, 0)?);
            for _ in 0..=FIELD_DEPTH {
                let Some(shown) = field else { break };
                unlisted.remove(&shown.as_indirect().unwrap_or(0));
                field = shown.get_dict("Parent")?;
            }
        }
    }
    if lost_pages.is_empty() && unlisted.is_empty() {
        return Ok((reachable, Vec::new()));
    }
    let mut orphans: HashSet<i32> = widget_pages
        .into_iter()
        .filter(|(_, page)| lost_pages.contains(page))
        .map(|(widget, _)| widget)
        .collect();
    for &page in &lost_pages {
        let marks = page_marks(&document.new_indirect(page, 0)?)?;
        orphans.extend(marks.difference(&live_marks));
    }
    if gone.iter().any(|gone| !gone.fields.is_empty()) {
        let listed = listed_fields(document)?;
        let fields = gone.iter().flat_map(|gone| &gone.fields);
        orphans.extend(fields.filter(|field| !listed.contains(field)));
    }
    orphans.extend(unlisted);
    detach_fields(document, &orphans)?;
    let mut cuts = forget_words(document, &lost_pages, &orphans)?;
    orphans.extend(lost_pages);
    cuts.extend(let_go(document, &orphans)?);
    if !gone.is_empty() {
        let used = Drawn::still(document)?;
        if let Some(used) = &used {
            cuts.extend(used.cut_written(document, &gone)?);
        }
        let mut unused = HashSet::new();
        for &number in gone.iter().flat_map(|gone| &gone.reached) {
            let needed = match &used {
                Some(used) => used.reaches(number),
                None => present(document, number)?,
            };
            if !needed && !orphans.contains(&number) {
                unused.insert(number);
            }
        }
        cuts.extend(let_go(document, &unused)?);
    }
    Ok((walk_objects(document, |_, _| Ok(()))?, cuts))
}

/// Deletes the entry at `path` in `holder`, which has no number of its own. It is
/// put back with one of `pages`, or with any page if there are none.
pub(super) fn cut_entry(
    document: &PdfDocument,
    holder: i32,
    path: Vec<Step>,
    pages: Vec<i32>,
) -> Result<Option<Cut>> {
    let (Some(mut place), Some(Step::Key(key))) = (place(document, holder, &path)?, path.last())
    else {
        return Ok(None);
    };
    let Some(value) = place.get_dict(key.as_slice())? else {
        return Ok(None);
    };
    let (value, needs) = pdf_text(&value)?;
    place.dict_delete(key.as_slice())?;
    Ok(Some(Cut {
        holder,
        path,
        value,
        needs,
        pages,
    }))
}

struct Tag {
    number: i32,
    around: usize,
    /// It is also about something that stays, or that is not certain.
    stays: bool,
    pages: HashSet<i32>,
}

/// Takes the words out of each tag that is only about the pages `lost` and the
/// `marks` on them. They repeat what the page said. A tag that is also about
/// another page keeps them.
fn forget_words(
    document: &PdfDocument,
    lost: &HashSet<i32>,
    marks: &HashSet<i32>,
) -> Result<Vec<Cut>> {
    let root = document.catalog()?.get_dict("StructTreeRoot")?;
    let Some(inner) = root.map(|root| root.get_dict("K")).transpose()?.flatten() else {
        return Ok(Vec::new());
    };
    let tag = |number, around| Tag {
        number,
        around,
        stays: false,
        pages: HashSet::new(),
    };
    let mut tags = vec![tag(0, 0)];
    let mut seen = HashSet::new();
    // Something in a tag, the place of that tag, and the page it is about.
    let mut stack = vec![(inner, 0, 0)];
    while let Some((item, around, page)) = stack.pop() {
        let own = item.get_dict("Pg")?;
        let page = own.map_or(page, |page| page.as_indirect().unwrap_or(0));
        let number = item.as_indirect().unwrap_or(0);
        let mut about = |shown: bool| {
            if shown {
                tags[around].pages.insert(page);
            } else {
                tags[around].stays = true;
            }
        };
        if number > 0 && !seen.insert(number) {
            about(false);
        } else if item.is_array()? {
            for index in 0..item.len()? {
                stack.extend(
                    item.get_array(index as i32)?
                        .map(|item| (item, around, page)),
                );
            }
        } else if let Some(mark) = item.get_dict("Obj")? {
            about(lost.contains(&page) && marks.contains(&mark.as_indirect().unwrap_or(0)));
        } else if item.is_int()? || item.get_dict("MCID")?.is_some() {
            about(lost.contains(&page));
        } else if item.is_dict()? {
            tags.push(tag(number, around));
            let place = tags.len() - 1;
            if let Some(inner) = item.get_dict("K")? {
                stack.push((inner, place, page));
            } else if lost.contains(&page) {
                tags[place].pages.insert(page);
            }
        }
    }
    let mut cuts = Vec::new();
    // A tag stands after the one around it.
    for at in (1..tags.len()).rev() {
        let pages = std::mem::take(&mut tags[at].pages);
        let (number, around, stays) = (tags[at].number, tags[at].around, tags[at].stays);
        tags[around].stays |= stays;
        if !stays && !pages.is_empty() && number > 0 {
            for key in ["ActualText", "Alt", "E", "T"] {
                let path = vec![Step::Key(key.into())];
                if let Some(mut cut) = cut_entry(document, number, path, Vec::new())? {
                    cut.needs.extend(&pages);
                    cuts.push(cut);
                }
            }
        }
        tags[around].pages.extend(pages);
    }
    Ok(cuts)
}
