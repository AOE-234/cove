use super::*;

impl Window {
    /// Forgets every Don't Save once this window stays open. A note in
    /// `leaving` keeps its own: it still closes, and asking it to save now
    /// would write what the reader refused.
    pub(in crate::app) fn forget_discards(&mut self, leaving: &BTreeMap<DocId, CloseWait>) {
        self.confirmed_photo_closes.clear();
        for tab in &mut self.tabs {
            let Content::Document(document) = &mut tab.content else {
                continue;
            };
            if let Some(images) = document.images.as_deref_mut() {
                images.reset_quit_discard();
            }
            if let Some(markdown) = document.markdown.as_deref_mut()
                && !leaving.contains_key(&tab.id)
            {
                markdown.reset_quit_discard();
            }
        }
    }
}
