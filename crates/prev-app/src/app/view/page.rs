//! One tab's page with its bars, for the tab a window shows and for the one
//! that gets ready behind it. The assistant goes in the window's side, under
//! its bars, where the inspector goes; the window carries its messages back.
//! A pending or refused restore has no live reader, but its tab strip must
//! still support switching and closing.
use super::{column, *};

impl Prev {
    pub(super) fn page<'a>(
        &'a self,
        id: window::Id,
        tab: &'a Tab,
        document: &'a Document,
        strip: Option<Element<'a, prev::ui::Outside>>,
        comparison: Option<pdf_window::Comparison<'a>>,
        companion: Option<ui::reading::split::Companion<'a>>,
    ) -> Element<'a, Message> {
        let doc = tab.id;
        let window = &self.windows[&id];
        let width = window.size.width;
        document.set_peer_zoom(window.zoom_peer(doc).and_then(Tab::zoom_state));
        let side = move || {
            self.panel_view(doc)
                .map(|panel| panel.map(prev::ui::Outside::new))
        };
        match document {
            Document { pdf: Some(pdf), .. } => {
                let panel = side();
                pdf.view_with_comparison(
                    panel.map(|panel| panel.map(pdf_window::Message::Side)),
                    strip.map(|strip| strip.map(pdf_window::Message::Side)),
                    comparison,
                    companion,
                )
                .map(move |message| Message::Pdf(doc, message))
            }
            Document {
                images: Some(images),
                ..
            } => images
                .view_with_companion(
                    side().map(|panel| panel.map(image_window::Message::Side)),
                    strip.map(|strip| strip.map(image_window::Message::Side)),
                    width,
                    companion,
                )
                .map(move |message| Message::Image(doc, message)),
            Document {
                markdown: Some(document),
                ..
            } => document
                .view_with_companion(
                    &self.theme,
                    side().map(|panel| panel.map(markdown::Message::Side)),
                    strip.map(|strip| strip.map(markdown::Message::Side)),
                    width,
                    companion,
                )
                .map(move |message| Message::Markdown(doc, message)),
            document => {
                let body = if self.session.is_opening(doc) {
                    component::empty_state(
                        Icon::Draft,
                        prev::fl!("session-opening"),
                        tab.content.title(),
                    )
                } else {
                    document_view(document)
                };
                match strip {
                    Some(strip) => column![
                        strip.map(|outside| outside.take::<Message>().unwrap_or(Message::Nothing)),
                        body
                    ]
                    .into(),
                    None => body,
                }
            }
        }
    }
}

fn document_view(document: &Document) -> Element<'_, Message> {
    let status = match &document.kind {
        Ok(Some(kind)) => prev::fl!("app-viewer-missing", kind = kind_name(*kind)),
        Ok(None) => prev::fl!("app-cannot-open"),
        Err(error) => prev::fl!("app-cannot-read", error = error.to_string()),
    };
    let name = document.path.file_name().map_or_else(
        || document.path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    container(component::empty_state(Icon::BrokenImage, name, status))
        .style(style::surface)
        .into()
}
