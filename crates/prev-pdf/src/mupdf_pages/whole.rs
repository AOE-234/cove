use super::*;

/// The whole document as it is open, every edit included, as a new
/// document: everything its catalog and information dictionary reach is
/// copied across, with its pages, forms, layers and the settings for
/// which layers show; unprotected. `document` is only read.
/// What only the pages in `gone` used is left out.
pub(crate) fn copy_whole(document: &PdfDocument, gone: &[Gone]) -> Result<Vec<u8>> {
    rewrite(&graft_whole(document, gone)?, rewrite_options())
}

/// As [`copy_whole`], not yet written. One map copies everything, so an
/// object reached twice (a layer named by a page and by the layer settings,
/// say) is copied once.
pub(super) fn graft_whole(document: &PdfDocument, gone: &[Gone]) -> Result<PdfDocument> {
    let source = document.trailer()?;
    let root = source
        .get_dict("Root")?
        .ok_or_else(|| Error::Engine("the document has no catalog".into()))?;
    let info = source.get_dict("Info")?;
    let copy = PdfDocument::new()?;
    let mut map = copy.new_graft_map()?;
    let root = map.graft_object(&root)?;
    let info = info.map(|info| map.graft_object(&info)).transpose()?;
    // Under the numbers the copy has for them.
    let mut numbers = |old: &[i32]| -> Result<Vec<i32>> {
        old.iter()
            .map(|old| {
                let copied = map.graft_object(&document.new_indirect(*old, 0)?)?;
                Ok(copied.as_indirect().unwrap_or(0))
            })
            .collect()
    };
    let mut copied_gone = Vec::new();
    for gone in gone {
        copied_gone.push(Gone {
            page: numbers(&[gone.page])?[0],
            fields: numbers(&gone.fields)?,
            reached: numbers(&gone.reached)?,
            ..gone.clone()
        });
    }
    drop(map);
    let mut trailer = copy.trailer()?;
    trailer.dict_put("Root", root)?;
    if let Some(info) = info {
        trailer.dict_put("Info", info)?;
    }
    drop_orphans(&copy, &copied_gone, false)?;
    Ok(copy)
}
