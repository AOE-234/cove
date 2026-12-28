//! Layers of a PDF whose pages go into another one. Which of them show is set
//! for a whole document, so without its settings a hidden answer key would show.

use super::*;

const LISTED: [&str; 4] = ["Order", "RBGroups", "Locked", "AS"];

/// Whether some layer may be hidden when the document opens.
pub(crate) fn has_hidden_layers(document: &PdfDocument) -> Result<bool> {
    let Some(layers) = document.catalog()?.get_dict("OCProperties")? else {
        return Ok(false);
    };
    let settings = layers.get_dict("D")?;
    let starts_off = settings.as_ref().and_then(|d| name(d, "BaseState"));
    Ok(starts_off.is_some_and(|state| state == b"OFF")
        || !items(settings.as_ref(), "OFF")?.is_empty()
        || !items(settings.as_ref(), "AS")?.is_empty())
}

/// Adds the layers of `source`, copied through `map` as its pages were, each
/// showing or hidden as it is there.
pub(super) fn add_layers(
    document: &mut PdfDocument,
    map: &mut PdfGraftMap,
    source: &PdfDocument,
) -> Result<()> {
    let Some(added) = source.catalog()?.get_dict("OCProperties")? else {
        return Ok(());
    };
    let added = map.graft_object(&added)?;
    let mut catalog = document.catalog()?;
    match catalog.get_dict("OCProperties")? {
        Some(mut layers) if layers.is_dict()? => join(document, &mut layers, &added)?,
        _ => catalog.dict_put("OCProperties", added)?,
    }
    document.reload_layers();
    Ok(())
}

fn join(document: &PdfDocument, layers: &mut PdfObject, added: &PdfObject) -> Result<()> {
    if layers.get_dict("D")?.is_none() {
        layers.dict_put("D", document.new_dict()?)?;
    }
    let mut settings = layers
        .get_dict("D")?
        .ok_or_else(|| Error::Engine("could not add layer settings".into()))?;
    let theirs = added.get_dict("D")?;
    let numbers = |key| -> Result<HashSet<i32>> {
        let items = items(theirs.as_ref(), key)?;
        Ok(items.iter().filter_map(|i| i.as_indirect().ok()).collect())
    };
    let (on, off) = (numbers("ON")?, numbers("OFF")?);
    let starts_off = theirs
        .as_ref()
        .and_then(|theirs| name(theirs, "BaseState"))
        .is_some_and(|state| state == b"OFF");
    let mut all = array_in(document, layers, "OCGs")?;
    for layer in items(Some(added), "OCGs")? {
        let number = layer.as_indirect()?;
        let shows = (!starts_off || on.contains(&number)) && !off.contains(&number);
        let state = if shows { "ON" } else { "OFF" };
        array_in(document, &mut settings, state)?.array_push(document.new_indirect(number, 0)?)?;
        all.array_push(layer)?;
    }
    for key in LISTED {
        let listed = items(theirs.as_ref(), key)?;
        if !listed.is_empty() {
            let mut list = array_in(document, &mut settings, key)?;
            for item in listed {
                list.array_push(item)?;
            }
        }
    }
    Ok(())
}

fn items(owner: Option<&PdfObject>, key: &str) -> Result<Vec<PdfObject>> {
    let mut items = Vec::new();
    if let Some(list) = owner
        .map(|owner| owner.get_dict(key))
        .transpose()?
        .flatten()
        && list.is_array()?
    {
        for index in 0..list.len()? as i32 {
            items.extend(list.get_array(index)?);
        }
    }
    Ok(items)
}
