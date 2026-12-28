//! Search the displayed revision. Both Vision and SVG labels use fractions
//! of the picture, so zooming never needs another recognition pass.
use super::*;
use prev_pdf::geometry::Rect;
use prev_pdf::text::{Hit, TextChar, TextLayout, TextLine};

type Revision = (usize, u64, u64);

/// Said instead of the system's own error, which names no file or next step.
const UNREAD: &str =
    "Cove couldn’t read the words in this picture. Use Find again to try once more.";

#[derive(Default)]
pub(super) struct Search {
    pub focused: bool,
    pub query: String,
    pub field: Option<Id>,
    revision: Option<Revision>,
    text: Option<Arc<TextLayout>>,
    /// The words of `revision` could not be read. Using Find tries again.
    unread: bool,
    pub hits: Vec<Hit>,
    pub current: usize,
    pub after_turn: Option<usize>,
}

fn labels(svg: &Svg) -> TextLayout {
    let labels = svg.with_turns(0).diagram_text();
    let mut lines = Vec::new();
    for line in labels.lines {
        let mut chars = Vec::new();
        for pair in line.stops.windows(2) {
            let [(left, start), (right, end)] = [pair[0], pair[1]];
            let quad = Rect::new(left, line.top, right, line.bottom).into();
            chars.extend(
                labels.text[start..end]
                    .chars()
                    .map(|character| TextChar { character, quad }),
            );
        }
        if let (Some(first), Some(last)) = (chars.first(), chars.last()) {
            let bounds = first.quad.bounds().union(&last.quad.bounds());
            lines.push(TextLine { bounds, chars });
        }
    }
    let mut layout = TextLayout { lines };
    layout.turn(
        prev_pdf::geometry::Size::new(1., 1.),
        i32::from(svg.turns()),
    );
    layout
}

fn recognize(pixels: Pixels) -> Result<TextLayout, String> {
    if let Pixels::Svg(svg) = &pixels {
        let layout = labels(svg);
        if !layout.lines.is_empty() {
            return Ok(layout);
        }
    }
    let frame = pixels.draw(Some(2800))?;
    crate::pdf::ocr::recognize_image(prev_pdf::engine::Bitmap {
        width: frame.width,
        height: frame.height,
        pixels: frame.pixels,
    })
}

impl ImageWindow {
    pub(super) fn focus_search(&mut self) -> Task<Message> {
        self.dismiss_overflow();
        self.chrome.name = None;
        self.read_again();
        let search = &mut self.chrome.search;
        let id = search.field.get_or_insert_with(Id::unique).clone();
        Task::batch([operation::focus(id.clone()), operation::select_all(id)])
    }

    /// Lets the reader's next use of Find ask once more for words that could
    /// not be read. Doing it unasked would repeat a failure without end.
    fn read_again(&mut self) {
        if std::mem::take(&mut self.chrome.search.unread) {
            self.chrome.search.revision = None;
        }
    }

    pub(super) fn fold_search(&mut self) {
        self.chrome.search.field = None;
        self.chrome.search.focused = false;
    }

    pub(super) fn dismiss_search(&mut self) -> Task<Message> {
        self.fold_search();
        self.search_changed(String::new())
    }

    // While marking up, the embedded PDF owns both the page transform
    // and its search overlay. Keep the same field driving that viewer.
    pub(super) fn refresh_search(&mut self) -> Task<Message> {
        if let Some(viewer) = self.markup().and_then(|m| m.window.viewer()) {
            if viewer.search.query != self.chrome.search.query {
                let query = self.chrome.search.query.clone();
                return self.markup_find(PdfMessage::SearchChanged(query));
            }
            return Task::none();
        }
        let Some(shown) = self.shown() else {
            self.chrome.search.hits.clear();
            self.chrome.search.revision = None;
            self.chrome.search.text = None;
            return Task::none();
        };
        let revision = (
            self.current,
            self.items[self.current].load,
            shown.shown_generation,
        );
        if self.chrome.search.revision == Some(revision) {
            return Task::none();
        }
        let pixels = match &shown.image.svg {
            Some(svg) => Some(Pixels::Svg(svg.clone())),
            None => shown.current_pixels(),
        };
        let search = &mut self.chrome.search;
        if !search
            .revision
            .is_some_and(|(i, load, _)| (i, load) == (revision.0, revision.1))
        {
            search.after_turn = None;
        }
        search.revision = Some(revision);
        search.hits.clear();
        search.text = None;
        search.unread = false;
        let (index, load, generation) = revision;
        Task::perform(
            spawn(move || recognize(pixels.ok_or("Image unavailable")?).map(Arc::new)),
            move |result| {
                Message::Recognized(
                    index,
                    load,
                    generation,
                    result.unwrap_or_else(|_| Err("Text recognition stopped".into())),
                )
            },
        )
    }

    pub(super) fn recognized(
        &mut self,
        revision: Revision,
        result: Result<Arc<TextLayout>, String>,
    ) -> Task<Message> {
        if self.chrome.search.revision != Some(revision)
            || self.current != revision.0
            || !self.is_current_version(revision.0, revision.1, revision.2)
        {
            return Task::none();
        }
        match result {
            Ok(text) => {
                self.chrome.search.text = Some(text);
                self.notice.take_if(|notice| notice == UNREAD);
            }
            // No result is kept: an empty one would read as "No matches".
            Err(_) => {
                self.notice = Some(UNREAD.to_owned());
                self.chrome.search.unread = true;
            }
        }
        self.match_query()
    }

    fn markup_find(&mut self, message: PdfMessage) -> Task<Message> {
        self.with_markup(|pdf, _| pdf.update(pdf_window::Message::Viewer(message)))
            .unwrap_or_else(Task::none)
    }

    pub(super) fn search_changed(&mut self, query: String) -> Task<Message> {
        self.chrome.search.after_turn = None;
        self.chrome.search.query = query;
        if self.markup().is_some() {
            self.chrome.search.hits.clear();
            self.chrome.search.revision = None;
            self.chrome.search.text = None;
            return self.markup_find(PdfMessage::SearchChanged(self.chrome.search.query.clone()));
        }
        self.read_again();
        self.match_query()
    }

    fn match_query(&mut self) -> Task<Message> {
        let top = self.placement().map_or(0., |placement| {
            view::image_fraction(&placement, self.view.0, self.view.1).1
        });
        let search = &mut self.chrome.search;
        search.hits = search
            .text
            .as_ref()
            .map(|layout| layout.search(&search.query))
            .unwrap_or_default();
        search.current = search
            .after_turn
            .take()
            .filter(|&i| i < search.hits.len())
            .unwrap_or_else(|| {
                search
                    .hits
                    .iter()
                    .position(|hit| hit.bounds().y1 > top)
                    .unwrap_or_else(|| search.hits.len().saturating_sub(1))
            });
        self.reveal_match()
    }

    pub(super) fn step_match(&mut self, previous: bool) -> Task<Message> {
        if self.chrome.search.field.is_none() && self.chrome.search.query.is_empty() {
            return self.focus_search();
        }
        if self.markup().is_some() {
            return self.markup_find(if previous {
                PdfMessage::PreviousMatch
            } else {
                PdfMessage::NextMatch
            });
        }
        self.read_again();
        let search = &mut self.chrome.search;
        let n = search.hits.len();
        if n == 0 {
            return Task::none();
        }
        search.current = (search.current + if previous { n - 1 } else { 1 }) % n;
        self.reveal_match()
    }

    fn reveal_match(&mut self) -> Task<Message> {
        let search = &self.chrome.search;
        let Some(hit) = search.hits.get(search.current) else {
            return Task::none();
        };
        let Some((zoom, _)) = self.zoomed_center() else {
            return Task::none();
        };
        let b = hit.bounds();
        let middle = ((b.x0 + b.x1) * 0.5, (b.y0 + b.y1) * 0.5);
        if self.fit == Fit::Width {
            return self.center_photo(middle);
        }
        self.show_centered(Some((zoom, middle)))
    }

    pub(super) fn search_status(&self) -> Option<String> {
        let search = &self.chrome.search;
        if search.query.trim().is_empty() {
            return None;
        }
        if search.unread && self.markup().is_none() {
            return Some("Couldn’t read".to_owned());
        }
        let (current, total, ready) =
            if let Some(viewer) = self.markup().and_then(|m| m.window.viewer()) {
                (
                    viewer.search.current.unwrap_or(0),
                    viewer.search.matches.len(),
                    viewer.search.finished,
                )
            } else {
                (search.current, search.hits.len(), search.text.is_some())
            };
        Some(if total > 0 {
            format!("{} / {total}", current + 1)
        } else if ready {
            crate::fl!("reading-no-matches")
        } else {
            crate::fl!("pdf-searching")
        })
    }
}
