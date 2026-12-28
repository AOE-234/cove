//! Preserve the original picture and its intrinsic size across pressure
//! trims. Rebuild pixels from that snapshot, never from a path which might
//! now refer to a different file. Printing and export use the very same
//! pixels, without warming the reader's entire cache.

use super::{MarkdownWindow, Message, rich::RichOutput};
use crate::memory_budget::{self, Cache, Inventory, Priority};
use iced::advanced::image::{Handle, Id};
use iced::advanced::{Layout, Widget, layout, renderer, widget::Tree};
use iced::{ContentFit, Element, Length, Rectangle, Renderer, Size, Theme, mouse};
use prev_image::ImageFormat;
use prev_image::decode::Frame;
use prev_image::svg::Svg;
use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Debug, Clone)]
pub(super) enum Source {
    Raster(Arc<Vec<u8>>, ImageFormat),
    Vector(Svg, f32),
}

impl Source {
    pub(super) fn render(&self) -> Option<Frame> {
        match self {
            // A moving picture stands still on the page. The others of these
            // have one frame, which is read the same way.
            Self::Raster(
                bytes,
                format @ (ImageFormat::Gif | ImageFormat::Png | ImageFormat::WebP),
            ) => prev_image::decode::first_frame(bytes, *format).ok(),
            Self::Raster(bytes, format) => prev_image::decode::decode_shared(bytes, *format)
                .ok()?
                .frames
                .into_iter()
                .next(),
            Self::Vector(svg, scale) => svg.render(*scale).ok(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Picture {
    pub(super) id: iced::widget::Id,
    pub(super) revision: Option<prev_store::atomic::FileIdentity>,
    pub(super) width: f32,
    source: Source,
    pixels: Size,
    state: Arc<Mutex<State>>,
}

#[derive(Default, Debug)]
struct State {
    handle: Option<Handle>,
    visible: bool,
    warming: bool,
    used: u64,
}

fn handle(frame: Frame) -> Handle {
    Handle::from_rgba(frame.width, frame.height, frame.pixels)
}

impl Picture {
    pub(super) fn new(source: Source, frame: Frame, width: f32) -> Self {
        let pixels = Size::new(frame.width as f32, frame.height as f32);
        let image = handle(frame);
        Self {
            id: iced::widget::Id::unique(),
            revision: None,
            width,
            source,
            pixels,
            state: Arc::new(Mutex::new(State {
                handle: Some(image),
                ..State::default()
            })),
        }
    }

    pub(super) fn deferred(source: Source, (w, h): (u32, u32)) -> Self {
        Self {
            id: iced::widget::Id::unique(),
            revision: None,
            width: w as f32,
            source,
            pixels: Size::new(w as f32, h as f32),
            state: Default::default(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn bytes(&self) -> usize {
        self.state().handle.as_ref().map_or(0, memory_budget::size)
    }

    pub(super) fn view(&self, display: bool, size: Option<(f32, f32)>) -> Element<'_, Message> {
        let (width, height, fit) = match size {
            Some((w, h)) => (w.into(), h.into(), ContentFit::Contain),
            None => (Length::Fill, Length::Shrink, ContentFit::ScaleDown),
        };
        let view = Element::new(View {
            picture: self,
            display,
            width,
            height,
            fit,
        });
        if display {
            let id = self.id.clone();
            iced::widget::sensor(view)
                .key((id.clone(), self.state().handle.is_some()))
                .anticipate(1800.)
                .on_show(move |_| Message::WarmPicture(id.clone()))
                .into()
        } else {
            view
        }
    }

    fn shed(&self) {
        self.state().handle = None;
    }
}

struct View<'a> {
    picture: &'a Picture,
    display: bool,
    width: Length,
    height: Length,
    fit: ContentFit,
}

impl Widget<Message, Theme, Renderer> for View<'_> {
    fn size(&self) -> Size<Length> {
        Size::new(self.width, self.height)
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        // Same Size/ContentFit rules as iced Image, using known dimensions
        // instead of requiring a decoded handle just to measure a long page.
        let pixels = self.picture.pixels;
        let mut bounds = limits.resolve(self.width, self.height, pixels);
        if self.height == Length::Shrink {
            bounds.height = bounds.height.min(self.fit.fit(pixels, bounds).height);
        }
        layout::Node::new(bounds)
    }

    fn draw(
        &self,
        _: &Tree,
        renderer: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        if !layout.bounds().intersects(viewport) {
            return;
        }
        let picture = self.picture;
        let cached = {
            let mut state = picture.state();
            if self.display {
                state.visible = true;
                state.used = memory_budget::touch();
            }
            state.handle.clone()
        };
        let image = match cached {
            Some(image) => image,
            // Only output needs pixels immediately. The reader's sensor
            // requests a worker even when a jump bypasses its margin.
            None if self.display => return,
            None => {
                let Some(frame) = picture.source.render() else {
                    return;
                };
                handle(frame)
            }
        };
        iced::widget::image::draw(
            renderer,
            layout,
            &image,
            None,
            Default::default(),
            self.fit,
            Default::default(),
            Default::default(),
            1.,
            1.,
        );
    }
}

impl MarkdownWindow {
    fn pictures(&self) -> impl Iterator<Item = &Picture> {
        self.images
            .values()
            .chain(self.rich.values().filter_map(|output| match output {
                RichOutput::Ready { picture, .. } => Some(picture),
                RichOutput::Failed(_) => None,
            }))
    }

    pub(super) fn begin_view(&self) {
        // The primary and split panes mark a union of the pictures drawn.
        for picture in self.pictures() {
            picture.state().visible = false;
        }
    }

    pub(super) fn warm_picture(&self, id: iced::widget::Id) -> iced::Task<Message> {
        let Some(picture) = self.pictures().find(|p| p.id == id) else {
            return iced::Task::none();
        };
        {
            let mut state = picture.state();
            if state.handle.is_some() || state.warming {
                return iced::Task::none();
            }
            state.warming = true;
        }
        let source = picture.source.clone();
        iced::Task::perform(
            crate::bg::spawn(move || source.render().map(handle)),
            move |image| Message::WarmedPicture(id.clone(), image.ok().flatten()),
        )
    }

    pub(super) fn warmed_picture(&self, id: iced::widget::Id, image: Option<Handle>) {
        if let Some(picture) = self.pictures().find(|p| p.id == id) {
            let mut state = picture.state();
            state.warming = false;
            if state.handle.is_none()
                && let Some(image) = image
            {
                memory_budget::incoming(memory_budget::size(&image));
                state.handle = Some(image);
            }
        }
    }

    pub(super) fn admit_picture(&self, picture: &Picture) {
        // Do not eagerly retain a document's entire photo collection.
        // Warm the first few pictures, keep later snapshots until nearby.
        let bytes = picture.bytes();
        if !self.images.is_empty()
            && self.images.values().map(Picture::bytes).sum::<usize>() + bytes > 64 * 1024 * 1024
        {
            picture.shed();
        } else {
            memory_budget::incoming(bytes);
        }
    }
}

impl Cache for MarkdownWindow {
    fn inventory(&self, pictures: &mut Inventory, active: bool) {
        for p in self.pictures() {
            let state = p.state();
            if let Some(handle) = state.handle.as_ref() {
                let priority = if !active {
                    Priority::Background
                } else if state.visible {
                    Priority::Visible
                } else {
                    Priority::Detail
                };
                pictures.add(handle, priority, state.used);
            }
        }
    }

    fn release(&mut self, victims: &HashSet<Id>) {
        for picture in self.pictures() {
            let mut state = picture.state();
            if state
                .handle
                .as_ref()
                .is_some_and(|h| victims.contains(&h.id()))
            {
                state.handle = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{file_signature, load_image};

    #[test]
    fn eviction_and_disk_replacement_cannot_change_an_export_or_reheat_the_page() {
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("figure.png");
        let md = dir.path().join("notes.md");
        let source = "![diagram](figure.png)\n\n$$\nx^2\n$$\n";
        std::fs::write(&md, source).unwrap();
        let write = |color| {
            ::image::RgbImage::from_pixel(400, 100, ::image::Rgb::<u8>(color))
                .save(&png)
                .unwrap();
        };
        write([240, 10, 30]);
        let (mut window, _) = MarkdownWindow::open(md.clone());
        let _ = window.update(Message::Loaded(Ok((
            source.to_owned(),
            file_signature(&md).unwrap(),
        ))));
        *window.theme.borrow_mut() = Some(Theme::Light);
        window
            .images
            .insert("figure.png".into(), load_image(png.clone(), false).unwrap());
        window.rich = window.missing_rich_sync(false);
        let before = window.draw_picture(1.).unwrap();
        assert!(
            before
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[0] > 220 && p[1] < 40 && p[2] < 60)
        );
        let ids = window
            .pictures()
            .filter_map(|p| p.state().handle.as_ref().map(Handle::id))
            .collect::<HashSet<_>>();
        assert_eq!(ids.len(), 2);
        window.release(&ids);
        write([0, 0, 255]);
        assert_eq!(window.picture_bytes(), 0);
        let after = window.draw_picture(1.).unwrap();
        assert_eq!((before.width, before.height), (after.width, after.height));
        assert!(before.pixels == after.pixels);
        assert_eq!(window.picture_bytes(), 0);
    }

    #[test]
    fn a_picture_in_html_is_drawn_from_the_same_folder_and_never_from_the_internet() {
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("figure.png");
        ::image::RgbImage::from_pixel(400, 100, ::image::Rgb::<u8>([240, 10, 30]))
            .save(&png)
            .unwrap();
        let draw = |source: &str| {
            let md = dir.path().join("notes.md");
            std::fs::write(&md, source).unwrap();
            let (mut window, _) = MarkdownWindow::open(md.clone());
            let _ = window.update(Message::Loaded(Ok((
                source.to_owned(),
                file_signature(&md).unwrap(),
            ))));
            *window.theme.borrow_mut() = Some(Theme::Light);
            let asked: Vec<_> = window.images_requested.iter().cloned().collect();
            for url in &asked {
                let path = crate::picture_path(&md, url).unwrap();
                let image = load_image(path, false).unwrap();
                window.images.insert(url.clone(), image);
            }
            assert_eq!(std::fs::read_to_string(&md).unwrap(), source);
            (asked, window.draw_picture(1.).unwrap().pixels.to_vec())
        };
        let (asked, pixels) = draw("a <img src=\"figure.png\" alt=\"b\">");
        assert_eq!(asked, ["figure.png"]);
        assert!(pixels == draw("a ![b](figure.png)").1);
        for source in [
            "<img src=\"https://a.example/b.png\">",
            "![](https://a.example/b.png)",
        ] {
            let (asked, pixels) = draw(source);
            assert!(asked.is_empty(), "{source}: {asked:?}");
            let page = &pixels[..4];
            assert!(
                pixels.as_chunks::<4>().0.iter().any(|p| p != page),
                "{source}"
            );
        }
    }

    #[test]
    fn deferred_picture_keeps_the_original_pixels_and_layout_after_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("diagram.png");
        let write = |color| {
            ::image::RgbImage::from_pixel(213, 100, ::image::Rgb::<u8>(color))
                .save(&path)
                .unwrap()
        };
        write([200, 19, 3]);
        let picture = load_image(path.clone(), true).unwrap();
        assert_eq!(picture.pixels, Size::new(213., 100.));
        assert_eq!(picture.bytes(), 0);
        write([0, 0, 255]);
        let frame = picture.source.render().unwrap();
        assert_eq!(&frame.pixels[..4], &[200, 19, 3, 255]);
        assert_eq!((frame.width, frame.height), (213, 100));
    }

    #[test]
    fn a_drawing_that_names_the_svg_standard_shows_in_a_note() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("figure.svg");
        let drawing = r#"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "svg11.dtd">
<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><rect width="4" height="4" fill="red"/></svg>"#;
        std::fs::write(&path, drawing).unwrap();
        let frame = load_image(path, false).unwrap().source.render().unwrap();
        assert_eq!(&frame.pixels[..4], &[255, 0, 0, 255]);
    }

    #[test]
    fn reading_paper_drives_reflow_without_changing_the_export_theme() {
        use crate::ui::reading::PaperMode;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.md");
        let source = "$$\nx^2\n$$\n";
        std::fs::write(&path, source).unwrap();
        let (mut window, _) = MarkdownWindow::open(path.clone());
        *window.theme.borrow_mut() = Some(Theme::Light);
        let _ = window.update(Message::Loaded(Ok((
            source.to_owned(),
            file_signature(&path).unwrap(),
        ))));
        for paper in [PaperMode::Night, PaperMode::Hearth, PaperMode::Original] {
            let _ = window.update(Message::Paper(paper));
            let _ = window.set_font(window.font_size + 1);
            assert_eq!(window.rich_requested.len(), 1);
            assert_eq!(
                window.rich_requested.iter().next().unwrap().dark,
                paper != PaperMode::Original
            );
            assert!(matches!(window.theme.borrow().as_ref(), Some(Theme::Light)));
        }
    }

    #[test]
    fn rich_jobs_follow_the_selected_theme_and_ignore_the_previous_answer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.md");
        let source = "$$\nx^2\n$$\n";
        std::fs::write(&path, source).unwrap();
        let (mut window, _) = MarkdownWindow::open(path.clone());
        let _ = window.update(Message::Loaded(Ok((
            source.to_owned(),
            file_signature(&path).unwrap(),
        ))));
        assert_eq!(window.rich_requested.len(), 1);
        let old = window.rich_requested.iter().next().unwrap().clone();
        let _ = window.update(Message::RichTheme(!old.dark));
        assert_eq!(window.rich_requested.len(), 1);
        assert!(!window.rich_requested.contains(&old));
        let _ = window.update(Message::RichReady(
            window.edit.load,
            old,
            RichOutput::Failed("late".into()),
        ));
        assert!(window.rich.is_empty());
    }

    #[test]
    fn a_formula_whose_drawing_ended_early_shows_its_source() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.md");
        let source = "$$\nx^2\n$$\n";
        std::fs::write(&path, source).unwrap();
        let (mut window, _) = MarkdownWindow::open(path.clone());
        let _ = window.update(Message::Loaded(Ok((
            source.to_owned(),
            file_signature(&path).unwrap(),
        ))));
        let earlier = Arc::downgrade(&window.rich_batch);
        let _ = window.set_font(window.font_size + 1);
        let _ = window.update(Message::RichEnded(earlier));
        assert!(window.rich.is_empty() && window.rich_requested.len() == 1);
        let _ = window.update(Message::RichEnded(Arc::downgrade(&window.rich_batch)));
        assert!(window.rich_requested.is_empty());
        let drawn: Vec<_> = window.rich.values().collect();
        assert!(matches!(drawn[..], [RichOutput::Failed(_)]), "{drawn:?}");
    }
}
