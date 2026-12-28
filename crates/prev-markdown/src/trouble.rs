//! A file that cannot be read keeps nothing of the last one.
use super::*;

impl MarkdownWindow {
    pub(super) fn fail(&mut self, error: String) {
        self.source = Arc::default();
        self.items.clear();
        self.front = Default::default();
        self.blocks.clear();
        self.images.clear();
        self.images_requested.clear();
        self.images_failed.clear();
        self.pending_picture = None;
        self.pending_print = None;
        self.rich.clear();
        self.rich_requested.clear();
        self.rich_batch = Arc::new(());
        self.rich_show_source.clear();
        self.counts = (0, 0);
        self.highlights.clear();
        self.export = None;
        self.edit.active = false;
        self.edit.reset_from_disk(Arc::clone(&self.source), None);
        self.error = Some(ui::reading::folder::Trouble::new(
            &self.path,
            crate::fl!("markdown-read-failed"),
            error,
        ));
    }
}
