//! The worker's unfiltered PDF owns the original objects, including masks,
//! color profiles and interpolation. Histories hold only occurrence keys.
//! Every output is derived from the latest markup on that original layer.
use super::*;
use crate::sharpen::Enhancement;

#[derive(Default, Clone)]
pub(super) struct Shared {
    pub saved: Arc<Mutex<Enhancements>>,
    pub revision: Arc<AtomicU64>,
    pub access: Arc<OnceLock<(bool, bool)>>,
}

#[derive(Default)]
pub(super) struct Figures {
    pub shared: Shared,
    pub revision: u64,
    pub active: Enhancements,
    pub baseline: Enhancements,
    removed: HashMap<i32, (Vec<Enhancement>, Vec<Enhancement>)>,
}

impl Figures {
    pub fn superseded(&self) -> bool {
        self.revision != self.shared.revision.load(Ordering::Acquire)
    }

    pub fn acknowledge(&mut self) {
        self.baseline.clone_from(&self.active);
        self.publish();
    }

    fn publish(&self) {
        self.shared
            .saved
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone_from(&self.baseline);
    }

    pub fn prepare(
        &self,
        doc: &dyn Document,
        edit: &PageEdit,
    ) -> Result<Option<(PageEdit, Vec<Size>)>> {
        if self.active.is_empty() && self.baseline.is_empty() && self.removed.is_empty() {
            return Ok(None);
        }
        let affected = |p| self.active.contains_key(p) || self.baseline.contains_key(p);
        let unsupported = match edit {
            PageEdit::Crop { pages, .. } => pages.iter().any(affected),
            PageEdit::SetCrop(crops) => crops.iter().any(|(p, _)| affected(p)),
            PageEdit::ApplyRedactions => !self.active.is_empty() || !self.baseline.is_empty(),
            _ => false,
        };
        if unsupported {
            return Err(Error::Engine(
                "Restore the original images and save before cropping or redacting these pages."
                    .into(),
            ));
        }
        Ok(Some((edit.clone(), doc.page_sizes()?)))
    }

    pub fn remap(&mut self, mapping: Option<(PageEdit, Vec<Size>)>, outcome: &PageOutcome) {
        let Some((edit, sizes)) = mapping else { return };
        if let PageOutcome::Removed(pages) = outcome {
            for (p, removed) in pages {
                self.removed.insert(
                    removed.object,
                    (
                        self.active.remove(p).unwrap_or_default(),
                        self.baseline.remove(p).unwrap_or_default(),
                    ),
                );
            }
        }
        if matches!(edit, PageEdit::ApplyRedactions) {
            self.removed.clear();
        }
        for map in [&mut self.active, &mut self.baseline] {
            for (page, mut changes) in std::mem::take(map) {
                let mut index = page;
                match &edit {
                    PageEdit::Reorder(order) => {
                        index = order.iter().position(|&old| old == page).unwrap()
                    }
                    PageEdit::Rotate {
                        pages,
                        quarter_turns,
                    } if pages.contains(&page) => {
                        for change in &mut changes {
                            change.image.rotate(sizes[page], *quarter_turns);
                        }
                    }
                    PageEdit::Restore(pages) => {
                        for (at, _) in pages {
                            index += usize::from(index >= *at);
                        }
                    }
                    _ => match outcome {
                        PageOutcome::Removed(pages) => {
                            index -= pages.iter().filter(|(p, _)| *p < page).count()
                        }
                        PageOutcome::Inserted { at, count } if page >= *at => index += count,
                        _ => {}
                    },
                }
                map.insert(index, changes);
            }
        }
        if let PageEdit::Restore(pages) = edit {
            for (at, page) in pages {
                if let Some((active, baseline)) = self.removed.remove(&page.object) {
                    if !active.is_empty() {
                        self.active.insert(at, active);
                    }
                    if !baseline.is_empty() {
                        self.baseline.insert(at, baseline);
                    }
                }
            }
        }
        self.publish();
    }
}

pub(super) fn compare(base: &dyn Document, output: &dyn Document, pages: usize) -> Result<()> {
    if base.outline()? != output.outline()? || base.page_sizes()? != output.page_sizes()? {
        return Err(Error::SavedUnreadable);
    }
    for page in 0..pages {
        // A detached copy can renumber widgets. Compare every property
        // in page order, including names, values, kind and rectangle.
        let fields = |doc: &dyn Document| -> Result<_> {
            let mut fields = doc.fields(page)?;
            for field in &mut fields {
                field.id = 0;
                field.owner = 0;
            }
            Ok(fields)
        };
        if base.page_label(page) != output.page_label(page)
            || base.links(page)? != output.links(page)?
            || base.annotations(page)? != output.annotations(page)?
            || fields(base)? != fields(output)?
            || base.display(page)?.shared_text()? != output.display(page)?.shared_text()?
        {
            return Err(Error::Engine(format!(
                "The image edit changed other content on page {}.",
                page + 1
            )));
        }
    }
    Ok(())
}

impl DocumentThread {
    pub(super) fn figure_copy(&self) -> Result<Box<dyn Document>> {
        if !self.document.figure_access().1 {
            return Err(Error::PasswordProtected);
        }
        let bytes =
            crate::sharpen::apply(&self.document.copy_whole()?, &self.figures.active, None)?;
        let pages = self.document.page_count()?;
        let doc = crate::sharpen::validate(&bytes, pages, None)?;
        compare(self.document.as_ref(), doc.as_ref(), pages)?;
        Ok(doc)
    }

    pub(super) fn extract_visible(&self, pages: &[usize]) -> Result<Vec<u8>> {
        self.require_page_order()?;
        if self.figures.active.is_empty() {
            self.document.extract_pages(pages)
        } else {
            self.figure_copy()?.extract_pages(pages)
        }
    }
}
