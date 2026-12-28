//! One destination for zoom commands, their buttons and the Mac menu.
use super::*;
use crate::app::state::on_reader;
use ui::reading::shell::ZoomState;

impl Window {
    pub(in crate::app) fn zoom_peer(&self, doc: DocId) -> Option<&Tab> {
        let pair = self.pair().filter(|_| self.active_tab().id == doc)?;
        let other = pair.other(doc)?;
        let side = self.pointed.page()?;
        self.tabs
            .iter()
            .find(|t| t.id == other && pair.docs[side as usize] == other)
    }
}

impl Document {
    /// The page beside this one, while this bar's zoom controls mean that page.
    pub(in crate::app) fn set_peer_zoom(&self, zoom: Option<ZoomState>) {
        on_reader!(self, r => r.peer_zoom.set(zoom));
    }
}

impl Tab {
    pub(in crate::app) fn zoom_state(&self) -> Option<ZoomState> {
        let Content::Document(d) = &self.content else {
            return None;
        };
        if let Some(pdf) = &d.pdf {
            return Some(pdf.zoom_state(pdf.viewer()?));
        }
        if let Some(image) = &d.images {
            return image.is_current_ready().then(|| image.zoom_state());
        }
        let md = d.markdown.as_ref()?;
        let (size, wide) = md.reading_preferences();
        Some(ZoomState {
            locked: md.reading.locks.zoom,
            selected: if wide {
                Some(Action::FitWidth)
            } else {
                (size == 16).then_some(Action::ActualSize)
            },
            percent: (u32::from(size) * 100 + 8) / 16,
            text_size: Some(size),
        })
    }
}

/// What a zoom button of the reading bar or its `…` menu asks for.
pub(in crate::app) fn bar_zoom(message: &Message) -> Option<(DocId, Action)> {
    use {image_window::Message as Photo, markdown::Message as Text};
    Some(match *message {
        Message::Pdf(doc, pdf_window::Message::ReadingShortcut(action)) => (doc, action),
        Message::Image(doc, Photo::ZoomIn) | Message::Markdown(doc, Text::ZoomIn) => {
            (doc, Action::ZoomIn)
        }
        Message::Image(doc, Photo::ZoomOut) | Message::Markdown(doc, Text::ZoomOut) => {
            (doc, Action::ZoomOut)
        }
        Message::Image(doc, Photo::ActualSize) | Message::Markdown(doc, Text::ActualSize) => {
            (doc, Action::ActualSize)
        }
        Message::Image(doc, Photo::FitToWindow) => (doc, Action::ZoomToFit),
        Message::Image(doc, Photo::FitWidth) | Message::Markdown(doc, Text::ToggleFullWidth) => {
            (doc, Action::FitWidth)
        }
        _ => return None,
    })
}

impl Prev {
    /// The text size box in the bar of `doc` is for the note pointed at now,
    /// wherever the pointer is when a size has been typed.
    pub(in crate::app) fn open_size_box(&mut self, doc: DocId) {
        let window = self.locate(doc).map(|(id, _)| &self.windows[&id]);
        let beside = window.and_then(|w| w.zoom_peer(doc)).map(|tab| tab.id);
        if let Some(document) = self.document_mut(doc) {
            document.size_beside = beside;
        }
    }

    /// Gives a size typed in the bar of `doc` to the note its box was for.
    pub(in crate::app) fn hand_over_size(&mut self, doc: DocId) -> Option<Task<Message>> {
        let document = self.document_mut(doc)?;
        let size = document.markdown.as_deref_mut()?.take_size_beside()?;
        let beside = document.size_beside.take()?;
        Some(self.update_markdown(beside, |note| {
            note.update(markdown::Message::ContextTextSize(size))
        }))
    }

    /// Zooms the page beside tab `doc`, the one in use, when the reader
    /// points at that one. The other stays in use.
    pub(in crate::app) fn zoom_beside(
        &mut self,
        doc: DocId,
        action: Action,
    ) -> Option<Task<Message>> {
        let window = &self.windows[&self.locate(doc)?.0];
        let other = window.zoom_peer(doc).filter(|_| action.zooms())?.id;
        Some(
            self.reader_shortcut(other, action)
                .unwrap_or_else(Task::none),
        )
    }
}
