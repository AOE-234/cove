//! The photo stays in its place until its markup page is drawn, and comes back
//! there. A mark made meanwhile is not kept out of sight for long.
use super::*;
use crate::pdf::viewer::PdfViewer;

/// The longest a photo stands in for a page without marks.
const PHOTO_STAYS: Duration = Duration::from_secs(5);

impl Markup {
    pub(super) fn takes_over(&self) -> bool {
        let waited = self.made.elapsed();
        let marked =
            || self.has_content() || self.window.viewer().is_some_and(PdfViewer::dragging_mark);
        self.window.pictured()
            || waited >= PHOTO_STAYS
            || (waited >= ui::tab_keep::LONGEST && marked())
    }
}

impl ImageWindow {
    pub(super) fn wait_for_markup(index: usize) -> Task<Message> {
        Task::perform(crate::bg::delay(ui::tab_keep::LONGEST), move |_| {
            Message::MarkupShown(index)
        })
    }

    pub(super) fn show_markup(&mut self, index: usize) -> Task<Message> {
        let item = self.items.get_mut(index);
        if let Some(markup) = item.and_then(|item| item.markup.as_mut()) {
            markup.shown |= markup.takes_over();
            if !markup.shown {
                return Self::wait_for_markup(index);
            }
        }
        Task::none()
    }

    pub(super) fn markup_is_slow(&mut self, index: usize) -> Task<Message> {
        if let Some(item) = self.items.get_mut(index)
            && markup::preparing(item)
        {
            item.markup_slow = true;
        }
        Task::none()
    }

    /// The photo, or its markup `page` once that is drawn.
    pub(super) fn marked_canvas<'a>(
        &'a self,
        page: Option<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        let shown = self.markup().is_some_and(|markup| markup.shown);
        let (content, next) = match page {
            Some(page) if shown => (page, None),
            page => (self.photo_canvas(), page.map(|page| (true, page))),
        };
        Element::new(ui::tab_keep::Kept {
            key: shown,
            live: next.iter().map(|(key, _)| *key).collect(),
            content,
            next,
            handed_over: true,
            keys: iced::keyboard::Modifiers::empty(),
        })
    }

    /// Where the photo, or its markup page, shows in its part of the window.
    pub(super) fn photo_shown(&self) -> Option<iced::Rectangle> {
        if self.split_pane.is_some() {
            return None;
        }
        if let Some(markup) = self.markup().filter(|markup| markup.shown) {
            let viewer = markup.window.viewer()?;
            let page = viewer.layout.page_area(0)?;
            return Some(iced::Rectangle {
                x: page.x - viewer.view.x,
                y: page.y - viewer.view.y,
                width: page.width,
                height: page.height,
            });
        }
        let image = self.placement()?.image;
        Some(iced::Rectangle {
            x: image.x - self.view.0,
            y: image.y - self.view.1,
            width: image.width,
            height: image.height,
        })
    }
}
