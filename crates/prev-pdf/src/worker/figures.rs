//! The worker's unfiltered PDF owns the original objects, including masks,
//! color profiles and interpolation. Histories hold only occurrence keys.
//! Every output is derived from the latest markup on that original layer.
//! `refused` is why the last save left the newest pictures out.
use super::*;
use crate::sharpen::{Enhancement, Follow};

#[derive(Default, Clone)]
pub(super) struct Shared {
    pub saved: Arc<Mutex<Enhancements>>,
    pub revision: Arc<AtomicU64>,
    pub access: Arc<OnceLock<(bool, bool)>>,
    pub filed: Arc<AtomicU64>,
}

impl DocumentHandle {
    /// Whether the last save wrote the change the document thread numbered
    /// `revision`. The answer to a save can be heard before the change's own.
    pub fn file_holds(&self, revision: u64) -> bool {
        revision <= self.figures.filed.load(Ordering::Acquire)
    }
}

impl DocumentThread {
    pub(super) fn changed(&mut self) -> u64 {
        self.revision += 1;
        self.revision
    }

    pub(super) fn edited(&self) -> bool {
        self.revision > self.figures.shared.filed.load(Ordering::Acquire)
    }

    pub(super) fn filed(&self) {
        let filed = &self.figures.shared.filed;
        filed.store(self.revision, Ordering::Release);
    }
}

#[derive(Default)]
pub(super) struct Figures {
    pub shared: Shared,
    pub revision: u64,
    pub active: Enhancements,
    pub baseline: Enhancements,
    pub refused: Option<Error>,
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
        Ok(Some((edit.clone(), doc.page_sizes()?)))
    }

    /// Follow every image to where the edit left it, in `doc` as it is now.
    pub fn remap(
        &mut self,
        doc: &dyn Document,
        mapping: Option<(PageEdit, Vec<Size>)>,
        outcome: &PageOutcome,
    ) {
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
                // A crop moves everything on the page alike. Redaction can
                // take a whole image away, but moves nothing.
                let find = match edit {
                    PageEdit::Crop { .. } | PageEdit::SetCrop(_) => Some(Follow::Order),
                    PageEdit::ApplyRedactions => Some(Follow::Place),
                    _ => None,
                };
                if let Some(find) = find {
                    let page = doc.display(index).ok();
                    changes.retain_mut(|change| {
                        let now = page.as_ref().and_then(|p| p.follow(change.image, find));
                        now.is_some_and(|image| {
                            change.image = image;
                            true
                        })
                    });
                }
                if !changes.is_empty() {
                    map.insert(index, changes);
                }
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
        // A detached copy can renumber widgets and marks. Compare every other
        // property in page order, including names, values, kind and rectangle.
        let fields = |doc: &dyn Document| -> Result<_> {
            let mut fields = doc.fields(page)?;
            for field in &mut fields {
                field.id = 0;
                field.owner = 0;
            }
            Ok(fields)
        };
        let marks = |doc: &dyn Document| -> Result<_> {
            let mut marks = doc.annotations(page)?;
            for mark in marks.iter_mut().filter(|mark| !mark.named) {
                mark.id.clear();
            }
            Ok(marks)
        };
        if base.page_label(page) != output.page_label(page)
            || base.links(page)? != output.links(page)?
            || marks(base)? != marks(output)?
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
