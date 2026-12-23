use super::*;
use prev_store::places::Place;
use std::time::Duration;

const DEBOUNCE: Duration = Duration::from_secs(2);

pub struct PendingPlace {
    pub ticket: u64,
    timer: iced::task::Handle,
    place: Place,
}

impl Prev {
    pub(super) fn schedule_place(&mut self, doc: DocId, place: Place) -> Task<Message> {
        if !self.places.enabled() {
            return Task::none();
        }
        self.place_ticket += 1;
        let ticket = self.place_ticket;
        let (task, timer) = Task::perform(futures_timer::Delay::new(DEBOUNCE), move |()| {
            Message::ReadingPlaceDue(doc, ticket)
        })
        .abortable();
        self.dirty_places.insert(
            doc,
            PendingPlace {
                ticket,
                timer: timer.abort_on_drop(),
                place,
            },
        );
        task
    }

    // A filmstrip changes pictures without changing the tab. Finish a
    // queued write against the outgoing item before tracking its neighbor.
    pub(super) fn photo_place_change(
        &mut self,
        doc: DocId,
        index: usize,
        before: Option<Place>,
        task: Task<Message>,
    ) -> Task<Message> {
        if !self.places.enabled() {
            return task;
        }
        let Some(images) = self.images_mut(doc) else {
            return task;
        };
        if images.current_index() != index {
            if let Some(path) = images.item_path(index).map(Path::to_owned) {
                self.queue_place(doc, &path);
            }
        } else if let Some(new) = images.changed_reading_place(before) {
            return Task::batch([task, self.schedule_place(doc, new)]);
        }
        task
    }

    pub(super) fn place_path(&mut self, doc: DocId) -> Option<PathBuf> {
        self.pdf_mut(doc)
            .map(|pdf| pdf.path().to_owned())
            .or_else(|| self.markdown_mut(doc).map(|md| md.path().to_owned()))
            .or_else(|| {
                self.images_mut(doc)
                    .map(|images| images.current_path().to_owned())
            })
    }

    pub(super) fn place_due(&mut self, doc: DocId, ticket: u64) {
        if self
            .dirty_places
            .get(&doc)
            .is_some_and(|pending| pending.ticket == ticket)
            && let Some(path) = self.place_path(doc)
        {
            self.queue_place(doc, &path);
        }
    }

    pub fn flush_place(&mut self, doc: DocId, path: &Path) {
        self.queue_place(doc, path);
        let _ = self.places.drain();
    }

    pub(super) fn queue_place(&mut self, doc: DocId, path: &Path) {
        self.stage_place(doc, path);
        self.submit_places();
    }

    pub(super) fn stage_place(&mut self, doc: DocId, path: &Path) {
        let pending_sidebar = self
            .pdf_mut(doc)
            .and_then(PdfWindow::take_pending_sidebar_place);
        let queued = self.dirty_places.remove(&doc).map(|pending| pending.place);
        let place = match (pending_sidebar, queued) {
            (Some(side), Some(mut latest)) => {
                latest.sidebar = side.sidebar;
                Some(latest)
            }
            (side, latest) => side.or(latest),
        };
        if let Some(place) = place {
            self.closing_places.push((path.to_owned(), place));
        }
    }

    pub(super) fn submit_places(&mut self) {
        if let Err(error) = self.places.queue(std::mem::take(&mut self.closing_places)) {
            eprintln!("Could not save reading places: {error}");
        }
    }

    pub(super) fn forget_reading_places(&mut self) {
        self.closing_places.clear();
        for pending in std::mem::take(&mut self.dirty_places).into_values() {
            pending.timer.abort();
        }
        for tab in self
            .windows
            .values_mut()
            .flat_map(|window| &mut window.tabs)
        {
            if let Content::Document(Document { pdf: Some(pdf), .. }) = &mut tab.content {
                pdf.forget_reading_place();
            } else if let Content::Document(Document {
                markdown: Some(md), ..
            }) = &mut tab.content
            {
                md.forget_reading_place();
            } else if let Content::Document(Document {
                images: Some(images),
                ..
            }) = &mut tab.content
            {
                images.forget_reading_place();
            }
        }
        if let Err(error) = self.places.clear() {
            let error = error.to_string();
            self.settings_error = Some(prev::fl!("settings-save-failed", error = error));
        }
    }
}
