//! Phone photos shown sooner on a Mac. The photo shown is read from disk
//! once; from those same bytes the Mac's own photo engine (ImageIO,
//! through `prev_image::apple`) makes a copy at the size the screen needs
//! — HEIC on the chip's media engine, JPEG decoded straight at a reduced
//! size — before decoding the full image from the same buffer. Editing,
//! saving, exporting and printing always start from the full image.
//!
//! Photos away from the one shown get their sidebar thumbnails from the
//! photo engine, without a full decode; prev's own replaces each once the
//! photo is opened, and a photo prev cannot open loses it.
//!
//! Every result names the load it belongs to, so nothing made for an
//! earlier load of an image is ever shown. For other formats, none of this
//! runs.

use iced::Task;
use iced::widget::image::Handle;

use super::{ImageWindow, ItemState, Message, Source};

/// A copy shown while the whole photo decodes.
#[derive(Debug, Clone)]
pub(super) struct Early {
    pub(super) handle: Handle,
    pub(super) allocation: Option<iced::advanced::image::Allocation>,
}

impl Early {
    pub(super) fn uploaded(allocation: iced::advanced::image::Allocation) -> Self {
        Self {
            handle: allocation.handle().clone(),
            allocation: Some(allocation),
        }
    }

    pub(super) fn resident(&self, handle: &Handle) -> bool {
        self.allocation.is_some() && self.handle.id() == handle.id()
    }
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
    matches!(source, Source::Raster(format) if prev_image::apple::handles(format))
}

#[cfg(test)]
thread_local! {
    /// The screen the tests pretend to have, in pixels.
    static SCREEN: std::cell::Cell<Option<(f32, f32)>> = const { std::cell::Cell::new(None) };
}

impl ImageWindow {
    /// Starts the photo engine's thumbnail of image `index`, which is away
    /// from the one shown. `None` where the engine does not take part:
    /// formats other than phone photos, or a thumbnail it already failed to
    /// make.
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
        {
            use crate::i18n::Describe;
            use std::sync::Arc;
            let path = item.path.clone();
            let screen = self.screen_pixels();
            // Through 24 MP the full JPEG wins the race, and racing two HEIC
            // decodes blocks both. Keep the preview for large photos and AVIF.
            let preview_limit = 24_000_000;
            #[cfg(test)]
            let preview_limit = if SCREEN.get().is_some() {
                0
            } else {
                preview_limit
            };
            let (sender, receiver) = iced::futures::channel::mpsc::unbounded();
            std::thread::Builder::new()
                .name("prev-image-load".into())
                .spawn(move || {
                    let stopped = || crate::fl!("image-loading-stopped");
                    let (bytes, identity) = match super::read_revision(&path) {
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
                    if format == prev_image::ImageFormat::Avif
                        || prev_image::apple::pixel_count(&bytes).is_none_or(|n| n > preview_limit)
                    {
                        let made = std::panic::catch_unwind(|| make(&bytes, false, screen))
                            .ok()
                            .flatten();
                        let _ = sender.unbounded_send(Message::Early(index, load, false, made));
                    }
                    let result = std::panic::catch_unwind(|| {
                        let decoded = prev_image::decode::decode_shared(&bytes, format)
                            .map_err(|error| error.describe())?;
                        let mut image = super::loaded_raster(decoded, Some(screen));
                        image.copy_only = prev_image::decode::copy_only(&bytes, format);
                        image.revision = Some(super::editor::Revision::new(identity));
                        Ok(image)
                    })
                    .unwrap_or_else(|_| Err(stopped()));
                    let _ = sender.unbounded_send(Message::Loaded(index, load, result));
                })
                .ok()?;
            Some(Task::stream(receiver))
        }
    }

    /// The most pixels the image can take up on screen: the window's view,
    /// or the main display if larger (the view may not be known yet).
    pub(super) fn screen_pixels(&self) -> (f32, f32) {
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
            if index == self.current && self.last_shown.is_some() {
                if item.fitted.as_ref().is_some_and(|f| f.allocation.is_some()) {
                    return Task::none();
                }
                return super::allocate(handle, move |allocation| {
                    Message::EarlyAllocated(index, load, allocation)
                });
            }
            item.early = Some(Early {
                handle,
                allocation: None,
            });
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
pub(super) fn level_for(size: (u32, u32), screen: (f32, f32)) -> u32 {
    use super::view;
    let image = (size.0 as f32, size.1 as f32);
    let zoom = view::resolve_zoom(view::Fit::Fit, image, screen);
    let placed = view::place(image, zoom, screen);
    view::downscale_level(size.0, placed.image.width)
}

/// The photo engine's copy of the photo in `bytes`: a thumbnail alone, or
/// a copy big enough for a window filling `screen` pixels.
fn make(
    bytes: &std::sync::Arc<Vec<u8>>,
    only_thumbnail: bool,
    screen: (f32, f32),
) -> Option<EarlyImage> {
    let copy = prev_image::apple::display_copy(bytes, |size| {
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

#[cfg(test)]
mod tests;
