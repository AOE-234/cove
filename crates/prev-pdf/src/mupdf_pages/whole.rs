use super::*;

/// The whole document as it is open, every edit included, as a new
/// document: everything its catalog and information dictionary reach is
/// copied across, with its pages, forms, layers and the settings for
/// which layers show; unprotected. `document` is only read.
pub(crate) fn copy_whole(document: &PdfDocument) -> Result<Vec<u8>> {
    rewrite(&graft_whole(document)?, rewrite_options())
}

/// As [`copy_whole`], not yet written. One map copies everything, so an
/// object reached twice (a layer named by a page and by the layer settings,
/// say) is copied once.
pub(super) fn graft_whole(document: &PdfDocument) -> Result<PdfDocument> {
    let source = document.trailer()?;
    let root = source
        .get_dict("Root")?
        .ok_or_else(|| Error::Engine("the document has no catalog".into()))?;
    let info = source.get_dict("Info")?;
    let copy = PdfDocument::new()?;
    let mut map = copy.new_graft_map()?;
    let root = map.graft_object(&root)?;
    let info = info.map(|info| map.graft_object(&info)).transpose()?;
    drop(map);
    let mut trailer = copy.trailer()?;
    trailer.dict_put("Root", root)?;
    if let Some(info) = info {
        trailer.dict_put("Info", info)?;
    }
    Ok(copy)
}
