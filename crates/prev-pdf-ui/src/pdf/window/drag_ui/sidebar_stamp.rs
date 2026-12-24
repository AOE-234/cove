use super::*;

/// A sidebar move owns only the unchanged mark that was dragged.
#[derive(Debug, Clone)]
pub struct SidebarStamp {
    pub(super) order: PageOrder,
    pub(super) page: usize,
    pub(super) mark: prev_pdf::annotation::Annotation,
}

impl SidebarStamp {
    pub(in crate::pdf::window) fn matches(&self, viewer: &PdfViewer) -> bool {
        self.order.viewer.is(&viewer.alive)
            && self.order.still_in(viewer)
            && !viewer.page_change_pending()
            && !viewer.has_edits_in_flight()
            && viewer.annotation(self.page, &self.mark.id) == Some(&self.mark)
    }

    pub(in crate::pdf::window) fn inserted(&mut self, gap: usize) {
        self.page += usize::from(self.page >= gap);
        self.order.map += 1;
    }
}

impl PdfWindow {
    pub(in crate::pdf::window) fn annotation_rendered(
        &mut self,
        result: Result<Bitmap, String>,
        gap: usize,
        source: Box<SidebarStamp>,
        moving: bool,
    ) -> Task<Message> {
        let image = match result {
            Ok(image) => image,
            Err(error) => {
                self.notice = Some(error);
                return Task::none();
            }
        };
        if self.viewer().is_none_or(|viewer| !source.matches(viewer)) {
            self.notice = Some(crate::fl!("pages-insert-cancelled"));
            return Task::none();
        }
        let source = moving.then_some(source);
        if self.image_mode {
            self.effects
                .push(super::super::Effect::ToSidebar(image, source));
            Task::none()
        } else {
            self.insert_sidebar_image(image, gap, source)
        }
    }

    /// The picture is in its new place, so the stamp it came from can go.
    pub(in crate::pdf::window) fn finish_sidebar_move(
        &mut self,
        source: &SidebarStamp,
    ) -> Task<Message> {
        let Some(viewer) = self.viewer_mut().filter(|v| source.matches(v)) else {
            return Task::none();
        };
        let removed = viewer.remove_annotation(source.page, &source.mark.id);
        self.viewer_task(removed)
    }
}
