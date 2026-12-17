//! A small whole-page layer below sidebar previews and sharp tiles.
//! Keep only one speculative page at a time on the document and render
//! workers. A short batch bounds both queued bytes and UI wakeups.
use super::*;

const BATCH: usize = 12;
const MAX_BYTES: usize = 48 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Overviews {
    pub(super) pages: HashMap<usize, (u32, Handle)>,
    pub(super) visited: std::ops::Range<usize>,
    pending: bool,
    ticket: Ticket,
}

impl Drop for Overviews {
    fn drop(&mut self) {
        self.ticket.cancel();
    }
}

impl Overviews {
    pub(super) fn release(&mut self, victims: &HashSet<iced::advanced::image::Id>) {
        let before = self.pages.len();
        self.pages
            .retain(|_, (_, handle)| !victims.contains(&handle.id()));
        if self.pages.len() < before {
            // Stop this chain of replies. The next scheduled view can fill gaps.
            self.visited = 0..0;
            self.ticket.cancel();
        }
    }
}

impl PdfViewer {
    /// The page's preview, else its overview if drawn at the current generation.
    pub fn page_preview(&self, page: usize) -> Option<&Handle> {
        self.previews.get(&page).or_else(|| {
            let (generation, handle) = self.overviews.pages.get(&page)?;
            (*generation == self.generation(page)).then_some(handle)
        })
    }

    pub(super) fn prepare_overviews(&mut self) -> Option<Task<PdfMessage>> {
        let count = self.page_count();
        if self.layout.zoom < 3.
            || self.zooming.is_some()
            || self.tile_share.is_none()
            || self.overviews.pending
            || self.overviews.visited.len() >= count
        {
            return None;
        }
        // Bound the long edge, including for unusually tall or wide sheets.
        let bytes = MAX_BYTES.min(self.tile_share() / 8);
        let edge = (bytes / 4 / count).isqrt().min(256);
        if edge == 0 {
            return None;
        }
        let mut visited = self.overviews.visited.clone();
        if visited.is_empty() {
            visited = self.current..self.current;
            self.overviews.ticket = Ticket::new();
        }
        let mut pages = Vec::with_capacity(BATCH);
        while pages.len() < BATCH && visited.len() < count {
            // Expand the nearer end first, including after a jump mid-pass.
            let page = if visited.end == count
                || (visited.start > 0
                    && self.current.abs_diff(visited.start - 1)
                        < self.current.abs_diff(visited.end))
            {
                visited.start -= 1;
                visited.start
            } else {
                visited.end += 1;
                visited.end - 1
            };
            let generation = self.generation(page);
            let kept = self.overviews.pages.get(&page);
            if kept.is_none_or(|(g, _)| *g != generation) {
                pages.push((page, generation, self.image_edits(page).to_vec()));
            }
        }
        self.overviews.visited = visited;
        if pages.is_empty() {
            return None;
        }
        self.overviews.pending = true;
        let doc = self.handle.clone();
        let mode = self.paper_mode;
        let pool = self.serial_pool();
        let ticket = self.overviews.ticket.clone();
        Some(self.picture(
            None,
            async move {
                let mut ready = Vec::new();
                for (page, generation, edits) in pages {
                    if ticket.is_cancelled() {
                        break;
                    }
                    let Ok(Ok(display)) = doc.display(page).await else {
                        continue;
                    };
                    let size = display.size();
                    let scale = edge as f32 / size.width.max(size.height).max(1.);
                    let (width, height) = prev_pdf::engine::page_pixels(size, scale);
                    let area = PixelRect {
                        x: 0,
                        y: 0,
                        width,
                        height,
                    };
                    let drawing = paper::screen_images(display, mode, &edits);
                    if let Ok(Ok(bitmap)) = pool
                        .render(drawing, scale, area, AHEAD_PRIORITY + 1, ticket.clone())
                        .await
                    {
                        ready.push((page, generation, to_handle(bitmap).0));
                    }
                }
                ready
            },
            PdfMessage::OverviewsReady,
        ))
    }

    pub(super) fn overviews_ready(&mut self, ready: Vec<(usize, u32, Handle)>) -> Task<PdfMessage> {
        self.overviews.pending = false;
        if self.overviews.ticket.is_cancelled() {
            return Task::none();
        }
        for (page, generation, handle) in ready {
            if generation == self.generation(page) {
                crate::memory_budget::incoming(crate::memory_budget::size(&handle));
                self.overviews.pages.insert(page, (generation, handle));
            }
        }
        self.prepare_overviews().unwrap_or_else(Task::none)
    }
}
