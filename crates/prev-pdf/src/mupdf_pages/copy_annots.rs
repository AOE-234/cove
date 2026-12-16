use super::*;

/// Whether a link goes to a place in its own document, which a copy of
/// the page elsewhere cannot keep.
fn is_internal_link(annot: &PdfObject) -> Result<bool> {
    if annot.get_dict("Dest").map_err(engine_error)?.is_some() {
        return Ok(true);
    }
    let action = annot.get_dict("A").map_err(engine_error)?;
    Ok(action
        .and_then(|action| name(&action, "S"))
        .is_none_or(|kind| kind != b"URI"))
}

/// Copies the entries of `source` into a new dictionary, leaving out
/// `skip`.
fn copy_dict(
    document: &PdfDocument,
    map: &mut mupdf::pdf::PdfGraftMap,
    source: &PdfObject,
    skip: &[&[u8]],
) -> Result<PdfObject> {
    let mut dict = document.new_dict().map_err(engine_error)?;
    for (key, value) in dict_entries(source)? {
        // A `null` value is as good as no entry.
        let Some(value) = value else {
            continue;
        };
        if skip.contains(&key.as_name().map_err(engine_error)?.as_slice()) {
            continue;
        }
        let value = map.graft_object(&value).map_err(engine_error)?;
        dict.dict_put(key, value).map_err(engine_error)?;
    }
    Ok(dict)
}

/// Copies a form field and the fields above it, once each, linking the
/// copies as parent and kid. Returns the copy's reference.
fn copy_field(
    document: &mut PdfDocument,
    map: &mut mupdf::pdf::PdfGraftMap,
    field: &PdfObject,
    copies: &mut HashMap<i32, PdfObject>,
    roots: &mut Vec<PdfObject>,
) -> Result<PdfObject> {
    let number = field.as_indirect().map_err(engine_error)?;
    if let Some(copy) = copies.get(&number) {
        return copy.try_clone().map_err(engine_error);
    }
    let mut dict = copy_dict(document, map, field, &[b"Parent", b"Kids", b"P"])?;
    dict.dict_put("Kids", document.new_array().map_err(engine_error)?)
        .map_err(engine_error)?;
    let reference = document.add_object(&dict).map_err(engine_error)?;
    copies.insert(number, reference.try_clone().map_err(engine_error)?);
    attach_field(document, map, field, &reference, copies, roots)?;
    Ok(reference)
}

/// Makes the copy of `field` a kid of its parent's copy, or a top-level
/// field when it has no parent.
fn attach_field(
    document: &mut PdfDocument,
    map: &mut mupdf::pdf::PdfGraftMap,
    field: &PdfObject,
    copy: &PdfObject,
    copies: &mut HashMap<i32, PdfObject>,
    roots: &mut Vec<PdfObject>,
) -> Result<()> {
    let parent = field
        .get_dict("Parent")
        .map_err(engine_error)?
        .filter(|parent| parent.is_indirect().unwrap_or(false));
    let Some(parent) = parent.filter(|_| copies.len() < 10_000) else {
        roots.push(copy.try_clone().map_err(engine_error)?);
        return Ok(());
    };
    let parent_copy = copy_field(document, map, &parent, copies, roots)?;
    let mut copy = copy.try_clone().map_err(engine_error)?;
    copy.dict_put("Parent", parent_copy.try_clone().map_err(engine_error)?)
        .map_err(engine_error)?;
    let mut kids = parent_copy
        .get_dict("Kids")
        .map_err(engine_error)?
        .ok_or_else(|| Error::Engine("a copied field has no kids".into()))?;
    kids.array_push(copy).map_err(engine_error)?;
    Ok(())
}

/// Copies the annotations of source pages onto the pages grafted from
/// them, which MuPDF leaves bare. Form fields come along with the fields
/// above them; links into the source document and popups are left behind.
pub(super) fn copy_annotations(
    document: &mut PdfDocument,
    source: &PdfDocument,
    pairs: &[(usize, usize)],
    keep: &dyn Fn(&PdfObject) -> bool,
) -> Result<()> {
    let mut map = document.new_graft_map().map_err(engine_error)?;
    copy_annotations_mapped(document, &mut map, source, pairs, keep)
}

/// The same, through `map`, so what the annotations share with what was
/// copied through it before (a layer, say) leads to that one copy.
pub(super) fn copy_annotations_mapped(
    document: &mut PdfDocument,
    map: &mut mupdf::pdf::PdfGraftMap,
    source: &PdfDocument,
    pairs: &[(usize, usize)],
    keep: &dyn Fn(&PdfObject) -> bool,
) -> Result<()> {
    // Top-level fields, and the copies of every field by source number.
    let mut fields = Vec::new();
    let mut fields_copied = HashMap::new();
    for &(from, to) in pairs {
        let source_page = source.find_page(from as i32).map_err(engine_error)?;
        let Some(annots) = source_page.get_dict("Annots").map_err(engine_error)? else {
            continue;
        };
        if !annots.is_array().map_err(engine_error)? {
            continue;
        }
        let mut target_page = document.find_page(to as i32).map_err(engine_error)?;
        let mut copied = document.new_array().map_err(engine_error)?;
        for index in 0..annots.len().map_err(engine_error)? {
            let Some(annot) = annots.get_array(index as i32).map_err(engine_error)? else {
                continue;
            };
            if !annot.is_dict().map_err(engine_error)? {
                continue;
            }
            let subtype = name(&annot, "Subtype").unwrap_or_default();
            if subtype == b"Popup"
                || (subtype == b"Link" && is_internal_link(&annot)?)
                || !keep(&annot)
            {
                continue;
            }
            let mut dict = copy_dict(document, map, &annot, &[b"P", b"Parent", b"Popup", b"IRT"])?;
            dict.dict_put("P", target_page.try_clone().map_err(engine_error)?)
                .map_err(engine_error)?;
            let reference = document.add_object(&dict).map_err(engine_error)?;
            if subtype == b"Widget" {
                attach_field(
                    document,
                    map,
                    &annot,
                    &reference,
                    &mut fields_copied,
                    &mut fields,
                )?;
            }
            copied.array_push(reference).map_err(engine_error)?;
        }
        if copied.len().map_err(engine_error)? > 0 {
            target_page
                .dict_put("Annots", copied)
                .map_err(engine_error)?;
        }
    }
    if fields.is_empty() {
        return Ok(());
    }
    let mut catalog = document.catalog().map_err(engine_error)?;
    let mut form = match catalog.get_dict("AcroForm").map_err(engine_error)? {
        Some(form) => form,
        None => {
            let mut form = document.new_dict().map_err(engine_error)?;
            if let Some(source_form) = source
                .catalog()
                .and_then(|catalog| catalog.get_dict("AcroForm"))
                .map_err(engine_error)?
            {
                for key in ["DA", "DR", "NeedAppearances"] {
                    if let Some(value) = source_form.get_dict(key).map_err(engine_error)? {
                        let value = map.graft_object(&value).map_err(engine_error)?;
                        form.dict_put(key, value).map_err(engine_error)?;
                    }
                }
            }
            let form = document.add_object(&form).map_err(engine_error)?;
            catalog
                .dict_put("AcroForm", form.try_clone().map_err(engine_error)?)
                .map_err(engine_error)?;
            form
        }
    };
    let mut list = match form.get_dict("Fields").map_err(engine_error)? {
        Some(list) if list.is_array().map_err(engine_error)? => list,
        _ => {
            form.dict_put("Fields", document.new_array().map_err(engine_error)?)
                .map_err(engine_error)?;
            form.get_dict("Fields")
                .map_err(engine_error)?
                .ok_or_else(|| Error::Engine("could not add form fields".into()))?
        }
    };
    let renames = unique_field_names(&list, &fields)?;
    for mut field in fields {
        if let Some(name) = field_name(&field)
            && let Some(new) = renames.get(&name)
        {
            field
                .dict_put("T", document.new_string(new).map_err(engine_error)?)
                .map_err(engine_error)?;
        }
        list.array_push(field).map_err(engine_error)?;
    }
    Ok(())
}

/// A field's own (partial) name, as text.
fn field_name(field: &PdfObject) -> Option<String> {
    field.get_dict("T").ok()??.as_string().ok()
}

/// New names for copied top-level `fields` whose names the document's
/// `existing` fields already have. Fields of the same name are
/// one field to Preview, Acrobat and other readers, which show one value in
/// all of them: a grade typed on one student's page would show on every
/// student's page once pages of one form are added to another. A copied
/// field so named becomes `name_2` (or the next number free); the name sits
/// on the top-level field, so the fields under it follow. Copied fields
/// sharing a name among themselves get the same new name, so what was one
/// field in their own document stays one. Its value and look are kept.
fn unique_field_names(
    existing: &PdfObject,
    fields: &[PdfObject],
) -> Result<HashMap<String, String>> {
    let mut taken = HashSet::new();
    for index in 0..existing.len().map_err(engine_error)? {
        if let Some(name) = existing
            .get_array(index as i32)
            .map_err(engine_error)?
            .as_ref()
            .and_then(field_name)
        {
            taken.insert(name);
        }
    }
    let copied: Vec<String> = fields.iter().filter_map(field_name).collect();
    let mut renames = HashMap::new();
    let clashing: Vec<&String> = copied.iter().filter(|name| taken.contains(*name)).collect();
    // A copied name that clashes with none keeps its name; no new name
    // may take it.
    taken.extend(copied.iter().cloned());
    for name in clashing {
        if renames.contains_key(name) {
            continue;
        }
        let new = (2..)
            .map(|number| format!("{name}_{number}"))
            .find(|candidate| !taken.contains(candidate))
            .expect("a free name");
        taken.insert(new.clone());
        renames.insert(name.clone(), new);
    }
    Ok(renames)
}

/// The id prev gives an annotation object: `/NM`, or its object number.
fn annotation_id(annot: &PdfObject) -> Option<String> {
    if let Some(name) = annot
        .get_dict("NM")
        .ok()
        .flatten()
        .and_then(|name| name.as_string().ok())
        .filter(|name| !name.is_empty())
    {
        return Some(name);
    }
    annot
        .as_indirect()
        .ok()
        .map(|number| format!("object-{number}"))
}

/// A one-page copy of `page` with the annotations `keep` accepts, and
/// with the page's own contents or without them.
pub(crate) fn page_copy(
    document: &PdfDocument,
    page: usize,
    keep: &dyn Fn(&PdfObject) -> bool,
    empty: bool,
) -> Result<PdfDocument> {
    let mut copy = PdfDocument::new();
    copy.insert_pdf(
        document,
        InsertPdfOptions {
            source_pages: PageSelection::Pages(vec![page]),
            ..InsertPdfOptions::default()
        },
    )
    .map_err(engine_error)?;
    if empty {
        let mut page_object = copy.find_page(0).map_err(engine_error)?;
        page_object.dict_delete("Contents").map_err(engine_error)?;
    }
    copy_annotations(&mut copy, document, &[(page, 0)], keep)?;
    Ok(copy)
}

/// Two copies of `page` for moving annotation `id` on screen: one with
/// every other annotation, to paint over where it was, and one with the
/// annotation alone on an empty page. The document is not changed.
pub(crate) fn lift(
    document: &PdfDocument,
    page: usize,
    id: &str,
) -> Result<(PdfDocument, PdfDocument)> {
    check_page(document, page)?;
    let without = page_copy(
        document,
        page,
        &|annot| annotation_id(annot).as_deref() != Some(id),
        false,
    )?;
    Ok((without, alone(document, page, id)?))
}

/// A copy of `page` with annotation `id` alone on an empty page. The
/// document is not changed.
pub(crate) fn alone(document: &PdfDocument, page: usize, id: &str) -> Result<PdfDocument> {
    check_page(document, page)?;
    page_copy(
        document,
        page,
        &|annot| annotation_id(annot).as_deref() == Some(id),
        true,
    )
}

/// A copy of `page` with its annotations and none of its own contents,
/// to draw the markup over something else.
pub(crate) fn annotations_alone(document: &PdfDocument, page: usize) -> Result<PdfDocument> {
    check_page(document, page)?;
    page_copy(document, page, &|_| true, true)
}
