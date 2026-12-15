//! Phone photos shown sooner on a Mac. The photo shown is read from disk
//! once; from those same bytes the Mac's own photo engine (ImageIO,
//! through `prev_image::apple`) makes a copy at the size the screen needs
//! — HEIC on the chip's media engine, JPEG decoded straight at a reduced
//! size — while prev's own decoder decodes the whole photo as before. The
//! copy only bridges that wait: once prev's decode arrives everything on
//! screen comes from prev's own pixels, including the reduced view of a
//! large photo, made from them with the decode, off the interface thread.
//! Editing, saving, exporting and printing start from prev's decode,
//! exactly as before.
//!
//! Photos away from the one shown get their sidebar thumbnails from the
//! photo engine, without a full decode; prev's own replaces each once the
//! photo is opened, and a photo prev cannot open loses it.
//!
//! Every result names the load it belongs to, so nothing made for an
//! earlier load of an image is ever shown. On other systems, and for
//! other formats, none of this runs.

use iced::Task;
use iced::widget::image::Handle;

use super::{ImageWindow, ItemState, Message, Source};

/// A copy shown while the whole photo decodes.
#[derive(Debug, Clone)]
pub(super) struct Early {
    handle: Handle,
}

/// What the photo engine made for an image: a screen-sized copy (none for
/// a thumbnail alone), its thumbnail and the whole photo's upright size.
#[derive(Debug, Clone)]
pub struct EarlyImage {
    copy: Option<Handle>,
    thumbnail: Handle,
    size: (u32, u32),
}

/// Whether the photo engine takes part for images of `source`.
pub(super) fn in_play(source: Source) -> bool {
    #[cfg(target_os = "macos")]
    {
        matches!(source, Source::Raster(format) if prev_image::apple::handles(format))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = source;
        false
    }
}

#[cfg(all(test, target_os = "macos"))]
thread_local! {
    /// The screen the tests pretend to have, in pixels.
    static SCREEN: std::cell::Cell<Option<(f32, f32)>> = const { std::cell::Cell::new(None) };
}

impl ImageWindow {
    /// Starts the photo engine's thumbnail of image `index`, which is away
    /// from the one shown. `None` where the engine does not take part:
    /// other systems, formats other than phone photos, or a thumbnail it
    /// already failed to make.
    pub(super) fn start_thumbnail(&mut self, index: usize) -> Option<Task<Message>> {
        let item = self.items.get_mut(index)?;
        if !in_play(item.source) || item.early_tried {
            return None;
        }
        item.early_tried = true;
        let load = super::next_load();
        self.thumbnail_loading.insert(index, load);
        item.load = load;
        item.early = None;
        let path = item.path.clone();
        Some(Task::perform(
            super::spawn(move || {
                let bytes = std::sync::Arc::new(std::fs::read(&path).ok()?);
                make(&bytes, true, (0.0, 0.0))
            }),
            move |result| Message::Early(index, load, true, result.ok().flatten()),
        ))
    }

    /// Loads image `index`, the one shown, for `load`: reads the file
    /// once, gives the photo engine's screen-sized copy as soon as it is
    /// made, then prev's own decode of the same bytes, with its reduced
    /// view for the screen. `None` where the engine does not take part.
    pub(super) fn start_current(&mut self, index: usize, load: u64) -> Option<Task<Message>> {
        let item = self.items.get(index)?;
        let (Source::Raster(format), true) = (item.source, in_play(item.source)) else {
            return None;
        };
        #[cfg(target_os = "macos")]
        {
            use crate::i18n::Describe;
            use std::sync::Arc;
            let path = item.path.clone();
            let screen = self.screen_pixels();
            let (sender, receiver) = iced::futures::channel::mpsc::unbounded();
            std::thread::Builder::new()
                .name("prev-image-load".into())
                .spawn(move || {
                    let stopped = || crate::fl!("image-loading-stopped");
                    let source = (|| {
                        use std::io::Read;
                        let mut file = std::fs::File::open(&path)?;
                        let identity =
                            prev_store::atomic::FileIdentity::from_metadata(&file.metadata()?);
                        let mut bytes = Vec::new();
                        file.read_to_end(&mut bytes)?;
                        identity.require_at(&path)?;
                        Ok::<_, std::io::Error>((bytes, identity))
                    })();
                    let (bytes, identity) = match source {
                        Ok((bytes, identity)) => (Arc::new(bytes), identity),
                        Err(error) => {
                            let error = prev_image::decode::DecodeError::Io(error.to_string());
                            let _ = sender.unbounded_send(Message::Loaded(
                                index,
                                load,
                                Err(error.describe()),
                            ));
                            return;
                        }
                    };
                    let early_bytes = Arc::clone(&bytes);
                    let early_sender = sender.clone();
                    let _ = std::thread::Builder::new()
                        .name("prev-image-early".into())
                        .spawn(move || {
                            let made =
                                std::panic::catch_unwind(|| make(&early_bytes, false, screen))
                                    .ok()
                                    .flatten();
                            let _ = early_sender
                                .unbounded_send(Message::Early(index, load, false, made));
                        });
                    let result = std::panic::catch_unwind(|| {
                        let decoded = prev_image::decode::decode(&bytes, format)
                            .map_err(|error| error.describe())?;
                        let mut image = super::loaded_raster(decoded);
                        image.revision = Some(super::editor::Revision::new(identity));
                        image.reduced = reduced(&image, screen);
                        Ok(image)
                    })
                    .unwrap_or_else(|_| Err(stopped()));
                    let _ = sender.unbounded_send(Message::Loaded(index, load, result));
                })
                .ok()?;
            Some(Task::stream(receiver))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (format, load);
            None
        }
    }

    /// The most pixels the image can take up on screen: the window's view,
    /// or the main display if larger (the view may not be known yet).
    #[cfg(target_os = "macos")]
    fn screen_pixels(&self) -> (f32, f32) {
        #[cfg(test)]
        if let Some(screen) = SCREEN.get() {
            return screen;
        }
        let view = (
            self.view.2 * self.device_scale,
            self.view.3 * self.device_scale,
        );
        prev_image::apple::main_display_pixels().map_or(view, |(width, height)| {
            (view.0.max(width as f32), view.1.max(height as f32))
        })
    }

    pub(super) fn early_arrived(
        &mut self,
        index: usize,
        load: u64,
        only_thumbnail: bool,
        image: Option<EarlyImage>,
    ) -> Task<Message> {
        if only_thumbnail {
            if self.thumbnail_loading.get(&index) != Some(&load) {
                return Task::none();
            }
            self.thumbnail_loading.remove(&index);
            if let Some(item) = self.items.get_mut(index)
                && item.load == load
                && matches!(item.state, ItemState::Waiting)
                && item.thumbnail.is_none()
                && let Some(image) = image
            {
                item.thumbnail = Some(image.thumbnail);
                item.thumbnail_early = true;
                item.size = Some(image.size);
            }
            // Refill even if the reader selected or reloaded this photo.
            return self.load_next();
        }
        let Some(item) = self.items.get_mut(index) else {
            return Task::none();
        };
        if item.load != load || !matches!(item.state, ItemState::Loading) {
            return Task::none();
        }
        if let Some(image) = &image
            && item.thumbnail.is_none()
        {
            item.thumbnail = Some(image.thumbnail.clone());
            item.thumbnail_early = true;
            item.size = Some(image.size);
        }
        if let Some(handle) = image.and_then(|image| image.copy) {
            item.early = Some(Early { handle });
        }
        Task::none()
    }

    /// Whether the current photo is showing only the photo engine's early
    /// preview while prev's own full decode is still running.
    pub fn is_early_preview(&self) -> bool {
        self.early_handle().is_some()
    }

    /// The copy for the image shown while it decodes.
    pub(super) fn early_handle(&self) -> Option<&Handle> {
        let item = self.items.get(self.current)?;
        match item.state {
            ItemState::Loading => item.early.as_ref().map(|early| &early.handle),
            _ => None,
        }
    }
}

/// The level of detail a window filling `screen` pixels needs of an image
/// `size` pixels: a power of two below its size, as the window's own
/// downscaled copies are.
#[cfg(target_os = "macos")]
fn level_for(size: (u32, u32), screen: (f32, f32)) -> u32 {
    use super::view;
    let image = (size.0 as f32, size.1 as f32);
    let zoom = view::resolve_zoom(view::Fit::Fit, image, screen);
    let placed = view::place(image, zoom, screen);
    view::downscale_level(size.0, placed.image.width)
}

/// The reduced view of a freshly decoded still image for a window filling
/// `screen`, made from its own pixels; `None` when it needs every pixel.
#[cfg(target_os = "macos")]
fn reduced(image: &super::LoadedImage, screen: (f32, f32)) -> Option<(u32, Handle)> {
    if image.frames.len() != 1 {
        return None;
    }
    let level = level_for((image.width, image.height), screen);
    let full = image.full.as_ref()?;
    (level > 1)
        .then(|| super::downscale(full, image.width, image.height, level))
        .flatten()
        .map(|handle| (level, handle))
}

/// The photo engine's copy of the photo in `bytes`: a thumbnail alone, or
/// a copy big enough for a window filling `screen` pixels.
#[cfg(target_os = "macos")]
fn make(
    bytes: &std::sync::Arc<Vec<u8>>,
    only_thumbnail: bool,
    screen: (f32, f32),
) -> Option<EarlyImage> {
    let copy = prev_image::apple::copy(bytes, |size| {
        if only_thumbnail {
            super::THUMBNAIL_SIZE
        } else {
            size.0.max(size.1) / level_for(size, screen)
        }
    })?;
    let (handle, thumbnail) = super::photo_handles(copy.frame);
    Some(EarlyImage {
        copy: (!only_thumbnail).then_some(handle),
        thumbnail,
        size: copy.size,
    })
}

#[cfg(not(target_os = "macos"))]
fn make(_: &std::sync::Arc<Vec<u8>>, _: bool, _: (f32, f32)) -> Option<EarlyImage> {
    None
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::super::{Edit, ImageWindow, ItemState, Message, Source};
    use super::Early;
    use super::SCREEN;
    use crate::image::canvas::CanvasEvent;
    use crate::shortcuts::Action;
    use iced::widget::image::Handle;
    use prev_image::ImageFormat;
    use std::path::{Path, PathBuf};

    /// Runs `task` and everything it leads to, as the app would, with the
    /// GPU's answers left out; gives every message that arrived.
    fn run(window: &mut ImageWindow, task: iced::Task<Message>) -> Vec<Message> {
        use iced::futures::{StreamExt, executor::block_on};
        let mut seen = Vec::new();
        let mut queue = vec![task];
        while let Some(task) = queue.pop() {
            let Some(mut stream) = iced_runtime::task::into_stream(task) else {
                continue;
            };
            // Each action is let go before the next is waited for: a GPU
            // request held on to would wait for an answer forever.
            while let Some(action) = block_on(stream.next()) {
                if let iced_runtime::Action::Output(message) = action {
                    seen.push(message.clone());
                    queue.push(window.update(message));
                }
            }
        }
        seen
    }

    fn photo(path: &Path, width: u32, height: u32, shade: u8) {
        image::RgbImage::from_fn(width, height, |x, y| {
            image::Rgb([(x / 10) as u8, (y / 7) as u8, shade])
        })
        .save(path)
        .unwrap();
    }

    fn photos(dir: &Path, count: usize) -> Vec<(PathBuf, Source)> {
        (0..count)
            .map(|index| {
                let path = dir.join(format!("photo-{index}.jpg"));
                photo(&path, 2400, 1600, (index * 40) as u8);
                (path, Source::Raster(ImageFormat::Jpeg))
            })
            .collect()
    }

    /// A window opened on `files` as on a screen of 1000 × 700 pixels, on
    /// which a 2400-pixel photo is shown at half its size.
    fn small_screen(files: Vec<(PathBuf, Source)>) -> (ImageWindow, iced::Task<Message>) {
        SCREEN.set(Some((1000.0, 700.0)));
        let (mut window, task) = ImageWindow::open(files);
        let _ = window.set_device_scale(1.0);
        let _ = window.update(Message::Canvas(CanvasEvent::ViewChanged {
            x: 0.0,
            y: 0.0,
            width: 1000.0,
            height: 700.0,
        }));
        (window, task)
    }

    fn handle_pixels(handle: &Handle) -> Vec<u8> {
        match handle {
            Handle::Rgba { pixels, .. } => pixels.to_vec(),
            _ => panic!("not pixels"),
        }
    }

    #[test]
    fn an_extreme_svg_keeps_the_overview_at_its_far_edge_without_retrying() {
        let dir = tempfile::tempdir().unwrap();
        for (w, h) in [(2_147_483_648u32, 512u32), (512, 2_147_483_648)] {
            let path = dir.path().join("poster.svg");
            std::fs::write(&path, format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}"><rect width="100%" height="100%" fill="red"/></svg>"#
            )).unwrap();
            let (mut window, task) = ImageWindow::open(vec![(path, Source::Svg)]);
            run(&mut window, task);
            let task = window.update(Message::ActualSize);
            run(&mut window, task);
            // This headless driver drops GPU requests. Cancel the initial
            // tile still waiting for one so the new viewport can render.
            window.shown_mut(0).unwrap().discard_svg_tile(0);
            let task = window.update(Message::Canvas(CanvasEvent::ViewChanged {
                x: (w - 512) as f32,
                y: (h - 512) as f32,
                width: 512.,
                height: 512.,
            }));
            use iced::futures::{StreamExt, executor::block_on};
            let mut replies = iced_runtime::task::into_stream(task).unwrap();
            let mut failed = 0;
            while let Some(action) = block_on(replies.next()) {
                if let iced_runtime::Action::Output(message @ Message::SvgTileRendered(..)) = action
                {
                    assert!(matches!(&message, Message::SvgTileRendered(
                        _, _, false, _, _, (x, y), (tw, th), Err(error))
                        if i64::from(*x) + i64::from(*tw) >= i64::from(w)-1
                            && i64::from(*y) + i64::from(*th) >= i64::from(h)-1
                            && error.contains("Zoom out")));
                    assert_eq!(window.update(message).units(), 0, "failed tile retried");
                    failed += 1;
                }
            }
            assert_eq!(failed, 1);
            assert!(window.notices().iter().any(|s| s.contains("Zoom out")));
            assert!(window.display_handle().is_some());
            assert!(!window.shown().unwrap().svg_tile_pending[0]);
        }
    }

    #[test]
    fn failed_svg_upload_waits_for_a_new_viewport_before_retrying() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("drawing.svg");
        std::fs::write(&path, br#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="48"><rect width="64" height="48"/></svg>"#).unwrap();
        let (mut window, task) = ImageWindow::open(vec![(path, Source::Svg)]);
        let messages = run(&mut window, task);
        let (index, load, req, scale) = messages
            .iter()
            .find_map(|m| match m {
                Message::SvgRendered(i, load, req, scale, Some(_)) => {
                    Some((*i, *load, *req, *scale))
                }
                _ => None,
            })
            .expect("the first render was offered to the GPU");
        let retry = window.update(Message::SvgAllocated(index, load, req, scale, None));
        assert_eq!(retry.units(), 0, "the same request must not spin");
        assert!(window.shown().unwrap().render_pending.is_none());
        assert!(
            window.display_handle().is_some(),
            "thumbnail stays available"
        );
        let zoomed = window.update(Message::ZoomIn);
        assert!(run(&mut window, zoomed).iter().any(|m| matches!(m,
            Message::SvgRendered(_,_,next,_,Some(_)) if *next != req)));
    }

    /// Retain one probe of each *actual* backing store. shown_image makes
    /// a copy for automation, so checking that copy would miss leaks.
    #[test]
    fn closing_after_switching_releases_decoded_frames_and_thumbnails() {
        let dir = tempfile::tempdir().unwrap();
        let mut files = Vec::new();
        for (ext, format) in [
            ("jpg", ImageFormat::Jpeg),
            ("png", ImageFormat::Png),
            ("tiff", ImageFormat::Tiff),
            ("heic", ImageFormat::Heif),
        ] {
            let path = dir.path().join(format!("photo.{ext}"));
            if format == ImageFormat::Heif {
                std::fs::write(&path, include_bytes!("../../app/corpus_tests/coral.heic")).unwrap();
            } else {
                photo(&path, 64, 48, 100);
            }
            files.push((path, Source::Raster(format)));
        }
        let svg = dir.path().join("photo.svg");
        std::fs::write(&svg, br#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="48"><rect width="64" height="48"/></svg>"#).unwrap();
        files.push((svg, Source::Svg));
        for cycle in 0..4 {
            let (mut window, task) = ImageWindow::open(files.clone());
            run(&mut window, task);
            let mut payloads = Vec::new();
            for (index, (_, source)) in files.iter().enumerate() {
                let task = window.select(index);
                run(&mut window, task);
                let image = &window.shown().expect("full image decoded").image;
                assert_eq!((image.width, image.height), (64, 48));
                if matches!(source, Source::Raster(_)) {
                    let pixels = image.full.as_ref().unwrap();
                    assert_eq!(pixels.len(), 64 * 48 * 4);
                    payloads.push(pixels.clone());
                }
                let Handle::Rgba { pixels, .. } = &image.thumbnail else {
                    panic!("no thumbnail for item {index}");
                };
                assert!(!pixels.is_empty());
                payloads.push(pixels.clone());
                assert!(!pixels.is_unique());
            }
            assert_eq!(payloads.len(), 9);
            drop(window);
            for (index, pixels) in payloads.iter().enumerate() {
                assert!(pixels.is_unique(), "cycle {cycle} kept pixel buffer {index}");
            }
        }
    }

    /// The photo shown decodes in full as before; photos further away get
    /// their thumbnails from the photo engine without a full decode.
    #[test]
    fn far_photos_get_thumbnails_without_a_full_decode() {
        let dir = tempfile::tempdir().unwrap();
        let files = photos(dir.path(), 5);
        let (mut window, task) = ImageWindow::open(files.clone());
        run(&mut window, task);
        let ItemState::Loaded(shown) = &window.items[0].state else {
            panic!("the first photo is shown")
        };
        // The pixels editing starts from are prev's own decode, unchanged.
        let decoded = prev_image::decode::decode_file(&files[0].0, ImageFormat::Jpeg).unwrap();
        assert_eq!(
            shown.image.full.as_deref(),
            Some(decoded.frames[0].pixels.as_slice())
        );
        assert_eq!((shown.image.width, shown.image.height), (2400, 1600));
        assert!(!window.items[0].thumbnail_early);
        for item in &window.items[2..] {
            assert!(matches!(item.state, ItemState::Waiting));
            assert!(item.thumbnail.is_some() && item.early_tried && item.thumbnail_early);
            assert_eq!(item.size, Some((2400, 1600)));
        }
    }

    #[test]
    fn a_full_thumbnail_queue_never_owns_the_selected_photo() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("small.jpg");
        photo(&path, 80, 60, 123);
        let source = Source::Raster(ImageFormat::Jpeg);
        let (mut window, first) = ImageWindow::open(vec![(path.clone(), source)]);
        run(&mut window, first);
        // Place the loaded picture in the middle of a reordered strip.
        // Keep the fitted jobs out of this test of thumbnail order.
        for index in 1..=16 {
            let mut item = super::super::Item::new(path.clone(), source);
            item.fitted_failed = Some((
                item.load,
                prev_store::atomic::FileIdentity::of_path(&path).ok(),
            ));
            if index == 8 || index == 9 {
                item.state = ItemState::Failed("unavailable".into());
            }
            window.items.push(item);
        }
        window.order = (1..=8).chain([0]).chain(9..=16).collect();
        window.travel_dir = -1;
        let pending = window.load_next();
        let mut jobs: Vec<_> = window
            .thumbnail_loading
            .iter()
            .map(|(&i, &id)| (id, i))
            .collect();
        jobs.sort_unstable();
        assert_eq!(
            jobs.iter().map(|&(_, i)| i).collect::<Vec<_>>(),
            [7, 10, 6, 11, 5, 12]
        );
        assert!(
            jobs.iter()
                .all(|&(_, i)| matches!(window.items[i].state, ItemState::Waiting))
        );
        let (old, index) = jobs[0];
        let selected = window.select(index);
        let fresh = window.items[index].load;
        assert_ne!(fresh, old);
        assert!(window.is_current_load(index, fresh));
        let stale = super::EarlyImage {
            copy: None,
            thumbnail: Handle::from_rgba(1, 1, vec![0; 4]),
            size: (1, 1),
        };
        let _ = window.early_arrived(index, old, true, Some(stale.clone()));
        assert!(window.is_current_load(index, fresh));
        assert!(!window.has_thumbnail(index));
        run(&mut window, selected);
        run(&mut window, pending);
        let _ = window.early_arrived(index, old, true, Some(stale));
        assert!(matches!(window.items[index].state, ItemState::Loaded(_)));
        assert_eq!(window.items[index].size, Some((80, 60)));
        assert!(window.thumbnail_loading.is_empty());
    }

    #[test]
    fn thumbnail_sized_imageio_pixels_are_shared() {
        let frame = prev_image::decode::Frame {
            width: 480,
            height: 2,
            pixels: vec![12; 480 * 2 * 4],
            delay: std::time::Duration::ZERO,
        };
        let address = frame.pixels.as_ptr();
        let (handle, thumbnail) = super::super::photo_handles(frame);
        assert_eq!(handle.id(), thumbnail.id());
        let Handle::Rgba { pixels, .. } = thumbnail else {
            panic!("missing pixels")
        };
        assert_eq!(pixels.as_ptr(), address);
    }

    /// Review point 1: Once prev's decode arrives, the reduced view on screen is made
    /// from prev's own pixels, never the photo engine's, and the whole
    /// photo is not drawn.
    #[test]
    fn once_decoded_the_screen_shows_only_prevs_own_pixels() {
        let dir = tempfile::tempdir().unwrap();
        let files = photos(dir.path(), 1);
        let (mut window, task) = small_screen(files.clone());
        let seen = run(&mut window, task);
        let early = seen
            .iter()
            .find_map(|message| match message {
                Message::Early(_, _, false, Some(image)) => image.copy.clone(),
                _ => None,
            })
            .expect("the photo engine's copy came first");
        let ItemState::Loaded(shown) = &window.items[0].state else {
            panic!("the photo is shown")
        };
        let (level, reduced) = shown
            .reduced
            .clone()
            .expect("a reduced view with the decode");
        assert_eq!(level, 2);
        let ours =
            super::super::downscale(shown.image.full.as_ref().unwrap(), 2400, 1600, 2).unwrap();
        assert_eq!(handle_pixels(&reduced), handle_pixels(&ours));
        let drawn = window.display_handle().expect("something drawn").id();
        assert_eq!(drawn, reduced.id());
        assert_ne!(drawn, early.id());
        assert_ne!(drawn, shown.image.frames[0].0.id());
        assert!(window.items[0].early.is_none());
    }

    /// Review point 2: The photo engine and prev's decoder read the same bytes: a file
    /// replaced after the read changes neither what is shown nor what is
    /// exported.
    #[test]
    fn one_read_feeds_both_decoders() {
        use iced::futures::{StreamExt, executor::block_on};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("answer.jpg");
        let solid = |path: &Path, colour: [u8; 3]| {
            image::RgbImage::from_pixel(1200, 800, image::Rgb(colour))
                .save(path)
                .unwrap();
        };
        solid(&path, [220, 30, 30]);
        let (mut window, task) =
            ImageWindow::open(vec![(path.clone(), Source::Raster(ImageFormat::Jpeg))]);
        let mut stream = iced_runtime::task::into_stream(task).unwrap();
        // The first answer comes once the file is read; then another
        // program replaces it.
        let first = loop {
            match block_on(stream.next()) {
                Some(iced_runtime::Action::Output(message)) => break message,
                Some(_) => {}
                None => panic!("no answer"),
            }
        };
        let replacement = dir.path().join("other.jpg");
        solid(&replacement, [30, 30, 220]);
        std::fs::rename(&replacement, &path).unwrap();
        let mut seen = vec![first.clone()];
        let rest = window.update(first);
        seen.extend(run(&mut window, rest));
        while let Some(action) = block_on(stream.next()) {
            if let iced_runtime::Action::Output(message) = action {
                seen.push(message.clone());
                let next = window.update(message);
                seen.extend(run(&mut window, next));
            }
        }
        let red = |pixels: &[u8]| pixels[0] > 150 && pixels[2] < 100;
        let early = seen.iter().find_map(|message| match message {
            Message::Early(_, _, false, Some(image)) => image.copy.clone(),
            _ => None,
        });
        assert!(red(&handle_pixels(
            &early.expect("the photo engine's copy")
        )));
        let ItemState::Loaded(shown) = &window.items[0].state else {
            panic!("the photo is shown")
        };
        assert!(red(shown.image.full.as_ref().unwrap()));
        let exported = dir.path().join("exported.png");
        let task = window.export_to(
            exported.clone(),
            prev_image::encode::SaveFormat::Png,
            "png",
            None,
        );
        run(&mut window, task);
        let out = image::open(&exported).unwrap().to_rgba8();
        assert!(red(&out.get_pixel(600, 400).0));
    }

    /// Review point 3: Answers for an earlier load of an image, or made from its pixels
    /// before an edit, are dropped.
    #[test]
    fn answers_for_an_older_load_or_edit_are_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let files = photos(dir.path(), 1);
        let (mut window, task) = small_screen(files.clone());
        run(&mut window, task);
        let load = window.items[0].load;
        // A decode from an earlier load does not replace the one shown.
        let other = dir.path().join("other.jpg");
        photo(&other, 300, 200, 255);
        let image = super::super::load(&other, Source::Raster(ImageFormat::Jpeg)).unwrap();
        let _ = window.update(Message::Loaded(0, load - 1, Ok(image)));
        let ItemState::Loaded(shown) = &window.items[0].state else {
            panic!("the photo is shown")
        };
        assert_eq!(shown.image.width, 2400);
        // A copy from an earlier load is not shown while loading again.
        window.items[0].state = ItemState::Loading;
        let made = super::make(
            &std::sync::Arc::new(std::fs::read(&other).unwrap()),
            false,
            (1000.0, 700.0),
        );
        let _ = window.early_arrived(0, load - 1, false, made);
        assert!(window.items[0].early.is_none());
        // A reduced copy of the unedited pixels, finishing after an edit,
        // is not kept.
        let image = super::super::load(&files[0].0, files[0].1).unwrap();
        let _ = window.update(Message::Loaded(0, load, Ok(image)));
        let ItemState::Loaded(shown) = &mut window.items[0].state else {
            panic!("the photo is shown")
        };
        // As an edit's finished render leaves it.
        shown.shown_generation = 1;
        shown.levels_pending.clear();
        let stale = Handle::from_rgba(1200, 800, vec![0; 1200 * 800 * 4]);
        let task = window.update(Message::LevelReady(0, load, 0, 2, Some(stale)));
        assert!(
            iced_runtime::task::into_stream(task).is_none(),
            "not sent to the GPU"
        );
        let ItemState::Loaded(shown) = &mut window.items[0].state else {
            panic!("the photo is shown")
        };
        shown.levels_pending.insert(2);
        let _ = window.update(Message::LevelAllocated(0, load, 0, 2, None));
        let _ = window.update(Message::LevelAllocated(0, load + 1, 1, 2, None));
        let ItemState::Loaded(shown) = &window.items[0].state else {
            panic!("the photo is shown")
        };
        assert!(
            shown.levels_pending.contains(&2),
            "the edited level is still awaited"
        );
        assert!(shown.reduced.is_none());
    }

    /// Re-check point 1: the photo engine's copy arriving after prev's own
    /// decode has failed does not give the failed photo a thumbnail.
    #[test]
    fn a_late_copy_for_a_failed_photo_is_not_kept() {
        let dir = tempfile::tempdir().unwrap();
        let files = photos(dir.path(), 1);
        let (mut window, task) = small_screen(files.clone());
        run(&mut window, task);
        let load = window.items[0].load;
        let made = super::make(
            &std::sync::Arc::new(std::fs::read(&files[0].0).unwrap()),
            false,
            (1000.0, 700.0),
        );
        assert!(made.is_some());
        let item = &mut window.items[0];
        item.state = ItemState::Failed("cannot open".into());
        item.thumbnail = None;
        item.size = None;
        let _ = window.early_arrived(0, load, false, made);
        let item = &window.items[0];
        assert!(item.thumbnail.is_none() && item.size.is_none() && item.early.is_none());
        assert!(matches!(item.state, ItemState::Failed(_)));
    }

    /// Re-check point 2: a copy for the screen that the GPU has no room
    /// for is drawn from memory, rather than leaving the thumbnail shown.
    #[test]
    fn a_copy_the_gpu_refuses_is_still_drawn() {
        let dir = tempfile::tempdir().unwrap();
        let files = photos(dir.path(), 1);
        let (mut window, task) = small_screen(files.clone());
        run(&mut window, task);
        let load = window.items[0].load;
        let ItemState::Loaded(shown) = &mut window.items[0].state else {
            panic!("the photo is shown")
        };
        // As for a neighbour decoded ahead, with no copy for this screen.
        shown.reduced = None;
        shown.levels.clear();
        shown.levels_pending.insert(2);
        let copy =
            super::super::downscale(shown.image.full.as_ref().unwrap(), 2400, 1600, 2).unwrap();
        let _ = window.update(Message::LevelRefused(0, load, 0, 2, copy.clone()));
        let ItemState::Loaded(shown) = &window.items[0].state else {
            panic!("the photo is shown")
        };
        assert!(shown.levels_pending.is_empty());
        assert_eq!(window.display_handle().expect("drawn").id(), copy.id());
        // One for an older load is not kept.
        let _ = window.update(Message::LevelRefused(
            0,
            load - 1,
            0,
            2,
            Handle::from_rgba(1, 1, vec![0; 4]),
        ));
        assert_eq!(window.display_handle().expect("drawn").id(), copy.id());
    }

    /// Shows photo 0 of `window` as only the photo engine's copy, as while
    /// it decodes, and returns its load and its own decode to deliver.
    fn early_only(window: &mut ImageWindow, path: &Path) -> (u64, super::super::LoadedImage) {
        let item = &mut window.items[0];
        item.state = ItemState::Loading;
        item.early = Some(Early {
            handle: Handle::from_rgba(1, 1, vec![0; 4]),
        });
        let image = super::super::load(path, Source::Raster(ImageFormat::Jpeg)).unwrap();
        (item.load, image)
    }

    fn output_size(window: &ImageWindow) -> Option<(u32, u32)> {
        let ItemState::Loaded(shown) = &window.items[0].state else {
            return None;
        };
        shown.editor.as_ref().map(|editor| editor.output_size())
    }

    /// Opens `path` as the one photo of a window and delivers the photo
    /// engine's copy, holding back prev's own decode, which it returns.
    fn opened_early(path: &Path) -> (ImageWindow, Message) {
        use iced::futures::{StreamExt, executor::block_on};
        let (mut window, opening) = small_screen(vec![(
            path.to_path_buf(),
            Source::Raster(ImageFormat::Jpeg),
        )]);
        let mut stream = iced_runtime::task::into_stream(opening).unwrap();
        let mut decoded = None;
        while let Some(action) = block_on(stream.next()) {
            if let iced_runtime::Action::Output(message) = action {
                match message {
                    Message::Early(..) => {
                        let _ = window.update(message);
                    }
                    Message::Loaded(..) => decoded = Some(message),
                    _ => {}
                }
            }
        }
        assert!(
            window.early_handle().is_some(),
            "the photo engine's copy shows"
        );
        (window, decoded.expect("prev's own decode"))
    }

    /// Whether a run of the window's tasks wrote the photo.
    fn saved(replies: &[Message]) -> bool {
        replies
            .iter()
            .any(|message| matches!(message, Message::Saved(_, _, Ok(_))))
    }

    /// The review's sequence: while the first file's photo engine copy
    /// shows, the file is reverted (here put back by hand, as Revert's
    /// restore does) and Rotate pressed. The old copy goes from the screen
    /// at once, Rotate does nothing, and the restored file stays as it was.
    #[test]
    fn rotate_after_a_revert_while_the_old_copy_shows_leaves_the_file_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        let restored_path = dir.path().join("restored.jpg");
        photo(&restored_path, 64, 32, 211);
        let restored = std::fs::read(&restored_path).unwrap();
        photo(&path, 2400, 1600, 31);
        let (mut window, old) = opened_early(&path);
        let first = window.display_handle().unwrap().id();
        std::fs::write(&path, &restored).unwrap();
        let reload = window.update(Message::Reverted(Ok(())));
        assert!(window.items[0].early.is_none(), "the old copy is dropped");
        assert_ne!(window.display_handle().map(Handle::id), Some(first));
        let _ = window.shortcut(Action::RotateRight).unwrap();
        let _ = window.update(old);
        let replies = run(&mut window, reload);
        assert!(!saved(&replies));
        assert_eq!(std::fs::read(&path).unwrap(), restored);
        // Once the restored photo's own decode is in, Rotate works on it.
        assert_eq!(output_size(&window), None);
        let _ = window.shortcut(Action::RotateRight).unwrap();
        assert_eq!(output_size(&window), Some((32, 64)));
    }

    /// The review's other sequence: Rotate pressed while the photo engine's
    /// copy shows, then another file moved over the photo before its decode
    /// arrives. A queued turn must never write over the replacement.
    #[test]
    fn rotate_while_the_early_copy_shows_never_writes_over_a_replaced_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("submission.jpg");
        for replace_first in [false, true] {
            photo(&path, 2400, 1600, 31);
            let (mut window, decoded) = opened_early(&path);
            let replace = || {
                let other = dir.path().join("different.jpg");
                photo(&other, 64, 32, 211);
                std::fs::rename(&other, &path).unwrap();
            };
            if replace_first {
                replace();
            }
            let _ = window.shortcut(Action::RotateRight).unwrap();
            if !replace_first {
                replace();
            }
            let replacement = std::fs::read(&path).unwrap();
            let task = window.update(decoded);
            let replies = run(&mut window, task);
            assert!(!saved(&replies));
            assert_eq!(std::fs::read(&path).unwrap(), replacement);
            assert_eq!(output_size(&window), None, "nothing turned");
            assert!(window.can_live_reload_current(), "allow the replacement to load");
        }
    }

    /// The preview itself is never edited. Only rotation and flipping can
    /// wait for the real pixels. Markup, paste and drops must still wait
    /// for the user to try again after decoding.
    #[test]
    fn only_turns_and_flips_wait_for_the_full_photo() {
        let dir = tempfile::tempdir().unwrap();
        let files = photos(dir.path(), 1);
        photo(&files[0].0, 240, 160, 31);
        let (mut window, task) = small_screen(files.clone());
        run(&mut window, task);
        let (load, image) = early_only(&mut window, &files[0].0);
        let untouched = |window: &ImageWindow| {
            let item = &window.items[0];
            output_size(window).is_none()
                && !item.markup_starting
                && item.markup.is_none()
                && item.on_open.is_none()
        };
        // The toolbar's buttons.
        for edit in [
            Edit::RotateLeft,
            Edit::RotateRight,
            Edit::FlipHorizontal,
            Edit::FlipVertical,
        ] {
            let _ = window.update(Message::Edit(edit));
            assert!(untouched(&window), "{edit:?}");
        }
        let _ = window.update(Message::ToggleMarkup);
        assert!(untouched(&window), "the Markup button");
        // The menu's items and their keys.
        for action in [
            Action::RotateLeft,
            Action::RotateRight,
            Action::FlipHorizontal,
            Action::FlipVertical,
            Action::ShowMarkup,
            Action::Paste,
        ] {
            let _ = window.shortcut(action);
            assert!(untouched(&window), "{action:?}");
        }
        // A drop onto the picture.
        let (_, refused) = window.drop_in(
            500.0,
            350.0,
            crate::drag::Dropped::Text("Late".into()),
            crate::drag::Action::Copy,
            false,
            |_| panic!("a text drop is not a file open"),
        );
        assert!(refused.is_empty());
        assert!(untouched(&window), "a drop");
        assert_eq!(window.save_state(), crate::saving::SaveState::Saving);
        assert!(!window.share_status().permits(true), "the original lacks these edits");
        let _ = window.update(Message::Loaded(0, load, Ok(image)));
        let item = &window.items[0];
        assert!(!item.markup_starting && item.markup.is_none() && item.on_open.is_none());
        let editor = window.shown().unwrap().editor.as_ref().unwrap();
        use prev_image::edit::Operation;
        let sequence = [
            Operation::Rotate(3),
            Operation::Rotate(1),
            Operation::FlipHorizontal,
            Operation::FlipVertical,
        ];
        assert_eq!(editor.stack.operations(), sequence.repeat(2));
        // Markup and ordinary edits work after decoding.
        let (mut window, task) = small_screen(files.clone());
        run(&mut window, task);
        let _ = window.update(Message::ToggleMarkup);
        assert!(window.items[0].markup_starting, "Markup on its way");
        let mut window = small_screen(files.clone()).0;
        let (load, image) = early_only(&mut window, &files[0].0);
        let _ = window.update(Message::Loaded(0, load, Ok(image)));
        let _ = window.update(Message::Edit(Edit::RotateLeft));
        assert_eq!(output_size(&window), Some((160, 240)));
        let _ = window.shortcut(Action::RotateRight);
        assert_eq!(output_size(&window), Some((240, 160)));
    }

    /// Rotate accepts a press during preparation. Markup still needs a decode.
    #[test]
    fn early_preview_shows_preparing_and_accepts_rotate_but_not_markup() {
        use iced::advanced::widget::Operation;
        use iced::advanced::{clipboard, renderer::Headless};
        use iced::{Event, Rectangle, Size, mouse};
        use iced_runtime::user_interface::{Cache, UserInterface};

        #[derive(Default)]
        struct Labels(Vec<String>);
        impl Operation for Labels {
            fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
                visit(self);
            }
            fn text(&mut self, _: Option<&iced::widget::Id>, _: Rectangle, text: &str) {
                self.0.push(text.to_owned());
            }
        }

        let toolbar_labels = |window: &ImageWindow| -> Vec<String> {
            let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
                crate::ui::font::TEXT,
                iced::Pixels(16.0),
                Some("tiny-skia"),
            ))
            .unwrap();
            let mut ui = UserInterface::build(
                window.toolbar_at(1200.0),
                Size::new(1200.0, 56.0),
                Cache::default(),
                &mut renderer,
            );
            let mut labels = Labels::default();
            ui.operate(&renderer, &mut labels);
            labels.0
        };

        let click_all_toolbar_points = |window: &ImageWindow| -> Vec<Message> {
            let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
                crate::ui::font::TEXT,
                iced::Pixels(16.0),
                Some("tiny-skia"),
            ))
            .unwrap();
            let mut ui = UserInterface::build(
                window.toolbar_at(1200.0),
                Size::new(1200.0, 56.0),
                Cache::default(),
                &mut renderer,
            );
            let mut messages = Vec::new();
            for x in (10..1190).step_by(16) {
                let cursor = mouse::Cursor::Available(iced::Point::new(x as f32, 28.0));
                let _ = ui.update(
                    &[
                        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
                    ],
                    cursor,
                    &mut renderer,
                    &mut clipboard::Null,
                    &mut messages,
                );
            }
            messages
        };

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        photo(&path, 2400, 1600, 40);
        let (mut window, decoded) = opened_early(&path);

        assert!(window.is_early_preview());
        assert!(!window.can_edit_current());
        let preparing = crate::fl!("image-preparing");
        assert!(
            toolbar_labels(&window)
                .iter()
                .any(|text| text == &preparing),
            "expected preparing cue while early preview is active"
        );
        let early_clicks = click_all_toolbar_points(&window);
        assert!(early_clicks.iter().any(|message| matches!(
            message,
            Message::Edit(Edit::RotateLeft)
        )));
        assert!(!early_clicks.iter().any(|message| matches!(message, Message::ToggleMarkup)));

        let _ = window.update(decoded);
        assert!(!window.is_early_preview());
        assert!(window.can_edit_current());
        assert!(
            !toolbar_labels(&window)
                .iter()
                .any(|text| text == &preparing),
            "preparing cue must vanish once loaded"
        );
        let loaded_clicks = click_all_toolbar_points(&window);
        assert!(
            loaded_clicks
                .iter()
                .any(|message| matches!(message, Message::Edit(Edit::RotateLeft))),
            "expected Rotate Left enabled once loaded"
        );
        assert!(
            loaded_clicks
                .iter()
                .any(|message| matches!(message, Message::ToggleMarkup)),
            "expected Markup enabled once loaded"
        );
    }

    /// Review point 4: A photo that fails to open loses the photo engine's thumbnail.
    #[test]
    fn a_failed_open_clears_the_photo_engines_thumbnail() {
        let dir = tempfile::tempdir().unwrap();
        let files = photos(dir.path(), 4);
        let (mut window, task) = ImageWindow::open(files.clone());
        run(&mut window, task);
        assert!(window.items[3].thumbnail_early);
        std::fs::remove_file(&files[3].0).unwrap();
        let task = window.update(Message::Select(3));
        run(&mut window, task);
        assert!(matches!(window.items[3].state, ItemState::Failed(_)));
        assert!(window.items[3].thumbnail.is_none());
        assert!(window.items[3].size.is_none());
    }

    /// Review point 5: For a format the photo engine does not take, a reduced view
    /// draws the whole image until its copy is ready, as before.
    #[test]
    fn other_formats_draw_as_before() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("drawing.png");
        photo(&path, 2400, 1600, 90);
        let (mut window, task) = small_screen(vec![(path, Source::Raster(ImageFormat::Png))]);
        run(&mut window, task);
        let ItemState::Loaded(shown) = &window.items[0].state else {
            panic!("the image is shown")
        };
        assert!(shown.reduced.is_none() && window.items[0].early.is_none());
        let whole = shown.image.frames[0].0.id();
        assert_eq!(
            window.display_handle().expect("something drawn").id(),
            whole
        );
    }

    /// A reduced view of a phone photo never draws the whole photo, which
    /// would send all of it to the GPU, while its reduced copy is made.
    #[test]
    fn a_reduced_view_does_not_draw_the_whole_photo() {
        let dir = tempfile::tempdir().unwrap();
        let (mut window, task) = ImageWindow::open(photos(dir.path(), 1));
        let _ = window.set_device_scale(1.0);
        let _ = window.update(Message::Canvas(CanvasEvent::ViewChanged {
            x: 0.0,
            y: 0.0,
            width: 500.0,
            height: 400.0,
        }));
        run(&mut window, task);
        let ItemState::Loaded(shown) = &window.items[0].state else {
            panic!("the photo is shown")
        };
        let whole = shown.image.frames[0].0.id();
        let drawn = window.display_handle().expect("something drawn").id();
        assert_ne!(drawn, whole);
    }

    /// An edit drops the reduced copy made with the decode.
    #[test]
    fn an_edit_drops_the_reduced_copy() {
        let dir = tempfile::tempdir().unwrap();
        let (mut window, task) = small_screen(photos(dir.path(), 1));
        run(&mut window, task);
        let frame = prev_image::decode::Frame {
            width: 2,
            height: 2,
            pixels: vec![0; 16],
            delay: std::time::Duration::ZERO,
        };
        let _ = window.full_rendered(0, 0, std::sync::Arc::new(frame), None);
        let ItemState::Loaded(shown) = &window.items[0].state else {
            panic!("the photo is shown")
        };
        assert!(shown.reduced.is_none());
    }
}
