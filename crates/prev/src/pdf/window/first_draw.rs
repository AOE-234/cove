//! Observe the page canvas after its normal draw, in its actual scroll viewport.
//! Forward the canvas's widget state unchanged, including a press in progress.
use super::{Message, PageCanvas, PdfViewer};
use crate::pdf::layout::{Area, visible_tiles};
use iced::advanced::{
    Clipboard, Layout, Shell, Widget, layout, renderer,
    widget::{Tree, tree},
};
use iced::futures::channel::oneshot;
use iced::mouse::{Cursor, Interaction};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme};
use std::cell::RefCell;

#[derive(Default)]
pub(super) struct FirstDraw(RefCell<Option<oneshot::Sender<()>>>);
impl FirstDraw {
    pub(super) fn watch(&self) -> oneshot::Receiver<()> {
        let (tx, rx) = oneshot::channel();
        self.0.replace(Some(tx));
        rx
    }
    pub(super) fn observe<'a>(
        &'a self,
        canvas: PageCanvas<'a, Message>,
        viewer: &'a PdfViewer,
    ) -> Element<'a, Message> {
        if self
            .0
            .borrow()
            .as_ref()
            .is_none_or(oneshot::Sender::is_canceled)
        {
            return canvas.into();
        }
        Element::new(Observed {
            canvas,
            viewer,
            watch: self,
        })
    }
}
struct Observed<'a> {
    canvas: PageCanvas<'a, Message>,
    viewer: &'a PdfViewer,
    watch: &'a FirstDraw,
}

impl Widget<Message, Theme, Renderer> for Observed<'_> {
    fn tag(&self) -> tree::Tag {
        self.canvas.tag()
    }
    fn state(&self) -> tree::State {
        self.canvas.state()
    }
    fn size(&self) -> Size<Length> {
        self.canvas.size()
    }
    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        layout: &layout::Limits,
    ) -> layout::Node {
        self.canvas.layout(tree, renderer, layout)
    }
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.canvas.update(
            tree, event, layout, cursor, renderer, clipboard, shell, viewport,
        )
    }
    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> Interaction {
        self.canvas
            .mouse_interaction(tree, layout, cursor, viewport, renderer)
    }
    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
    ) {
        self.canvas
            .draw(tree, renderer, theme, style, layout, cursor, viewport);
        let bounds = layout.bounds();
        let view = Area {
            x: viewport.x - bounds.x,
            y: viewport.y - bounds.y,
            width: viewport.width,
            height: viewport.height,
        };
        let viewer = self.viewer;
        let visible = viewer.layout.visible_pages(&view);
        if visible.is_empty() {
            return;
        }
        // Match the canvas's three pixel sources across whichever page(s) the
        // opened window actually displays (page 0 on fresh opens, or a restored
        // reading page such as page 42 of 59).
        let painted = visible.into_iter().any(|page_index| {
            let Some(page) = viewer
                .layout
                .page_area(page_index)
                .filter(|page| page.intersects(&view))
            else {
                return false;
            };
            let tiles = visible_tiles(&page, &view, viewer.device_scale);
            !tiles.is_empty()
                && (viewer.previews.contains_key(&page_index)
                    || tiles
                        .iter()
                        .any(|tile| viewer.tile(&viewer.tile_key(page_index, tile)).is_some())
                    || viewer.stand_in_tiles(page_index).iter().any(|(pixels, scale, _)| {
                        let device = viewer.device_scale.max(0.01);
                        let snap = |point: f32, shift: f32| {
                            ((point - shift) * device).round() / device + shift
                        };
                        let unit = viewer.render_scale() / viewer.device_scale / scale;
                        Rectangle {
                            x: snap(bounds.x + page.x, view.x) + pixels.x as f32 * unit,
                            y: snap(bounds.y + page.y, view.y) + pixels.y as f32 * unit,
                            width: pixels.width as f32 * unit,
                            height: pixels.height as f32 * unit,
                        }
                        .intersects(viewport)
                    }))
        });
        if painted && let Some(sender) = self.watch.0.borrow_mut().take() {
            let _ = sender.send(());
        }
    }
}
