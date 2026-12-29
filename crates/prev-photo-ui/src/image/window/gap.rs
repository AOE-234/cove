//! What a photo's or drawing's file lacks of what its window shows, and what
//! to do about it. A drag of the file says it here in full, and a card another
//! window shows for it says it in a few words.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gap {
    Saving,
    SaveFailed,
    /// Marks are only in this window.
    Marks,
    /// Marks or edits went to a copy the reader saved.
    Copied,
    /// Edits to a kind of file Cove does not write.
    CopyOnly,
    TurnedDrawing,
    Details,
    Loading,
    ChangedOutside,
}

impl Gap {
    pub fn text(self) -> String {
        let save = crate::drag::how_to_save;
        match self {
            Gap::Saving => crate::fl!("drag-saving"),
            Gap::SaveFailed => crate::fl!("drag-photo-save-failed", save = save()),
            Gap::Marks => crate::fl!("drag-marks", save = save()),
            Gap::Copied => crate::fl!("drag-copied"),
            Gap::CopyOnly => crate::fl!("drag-copy-only", save = save()),
            Gap::TurnedDrawing => crate::fl!("drag-turned-drawing"),
            Gap::Details => crate::fl!("drag-details", save = save()),
            Gap::Loading => crate::fl!("drag-loading"),
            Gap::ChangedOutside => crate::fl!("drag-changed-outside"),
        }
    }

    pub fn card(self) -> &'static str {
        match self {
            Gap::Saving => "Saving…",
            Gap::SaveFailed => "Save edits first",
            Gap::Marks | Gap::CopyOnly => "Save a copy first",
            Gap::Copied => "Use the saved copy",
            Gap::TurnedDrawing => "Export a copy first",
            Gap::Details => "Save details first",
            Gap::Loading => "Still loading",
            Gap::ChangedOutside => "File changed",
        }
    }
}

impl ImageWindow {
    /// `None` when the current photo's file holds everything shown.
    pub fn file_gap(&self) -> Option<Gap> {
        self.item_gap(self.current)
    }

    pub(super) fn item_gap(&self, index: usize) -> Option<Gap> {
        let item = self.items.get(index)?;
        if let Some(markup) = item.markup.as_ref().filter(|markup| markup.has_content()) {
            return Some(if markup.exporting > 0 {
                Gap::Saving
            } else if markup.unexported() {
                Gap::Marks
            } else {
                Gap::Copied
            });
        }
        if self.turned_svg(index) {
            return Some(Gap::TurnedDrawing);
        }
        if index == self.current && self.has_unsaved_metadata() {
            return Some(Gap::Details);
        }
        if item.save_failed {
            return Some(Gap::SaveFailed);
        }
        let another_tab = self.shared_files.get(&index);
        if self.item_changing(index) || another_tab.is_some_and(|file| file.another_writer()) {
            return Some(Gap::Saving);
        }
        if item.markup_starting || self.arrives_at(index) {
            return Some(Gap::Loading);
        }
        if item.awaiting_restore {
            return Some(Gap::ChangedOutside);
        }
        if !self.item_decoded(index) {
            return None;
        }
        if let (Source::Raster(format), ItemState::Loaded(shown)) = (item.source, &item.state)
            && let Some(editor) = shown.editor.as_ref().filter(|editor| !editor.is_saved())
        {
            return Some(if shown.image.saves_as(format).is_some() {
                Gap::Saving
            } else if shown.exported_generation < editor.generation {
                Gap::CopyOnly
            } else {
                Gap::Copied
            });
        }
        (!self.item_clean_under_markup(index)).then_some(Gap::ChangedOutside)
    }
}
