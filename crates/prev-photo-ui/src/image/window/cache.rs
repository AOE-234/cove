use super::*;

/// Uploads `handle` to the GPU, then yields the allocation that keeps it
/// there, so swapping it in draws immediately instead of a blank frame.
pub(super) fn allocate(
    handle: Handle,
    done: impl Fn(Option<Allocation>) -> Message + Send + 'static,
) -> Task<Message> {
    iced_runtime::image::allocate(handle).map(move |result| done(result.ok()))
}

pub(super) fn rgba_handle(width: u32, height: u32, pixels: Bytes) -> Handle {
    Handle::from_rgba(width, height, pixels)
}

// Keep the decoded Frame API used by automation. Both the GPU handle and
// the editor borrow the same immutable RGBA storage through its Arc.
pub(super) struct SharedPixels(pub(super) Arc<Frame>);

impl AsRef<[u8]> for SharedPixels {
    fn as_ref(&self) -> &[u8] {
        &self.0.pixels
    }
}

pub(super) fn into_frame_handle(frame: Frame) -> Handle {
    rgba_handle(frame.width, frame.height, frame.pixels.into())
}

#[cfg(test)]
pub(super) fn frame_handle(frame: &Frame) -> Handle {
    rgba_handle(frame.width, frame.height, Bytes::from(frame.pixels.clone()))
}

/// Tie the bytes to the actual open file. A path checked both before and
/// after a separate read could briefly have pointed at another document.
pub(super) fn read_revision(
    path: &Path,
) -> std::io::Result<(Vec<u8>, prev_store::atomic::FileIdentity)> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let identity = prev_store::atomic::FileIdentity::from_metadata(&file.metadata()?);
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    identity.require_at(path)?;
    Ok((bytes, identity))
}

pub(super) fn decode_fitted_neighbor(
    path: &Path,
    format: ImageFormat,
    target_px: u32,
) -> Option<FittedPayload> {
    let (bytes, identity) = read_revision(path).ok()?;
    let revision = Some(editor::Revision::new(identity));

    if prev_image::apple::handles(format) {
        let bytes = Arc::new(bytes);
        let copy = prev_image::apple::display_copy(&bytes, |(w, h)| w.max(h).min(target_px))?;
        let (handle, thumb) = photo_handles(copy.frame);
        return Some(FittedPayload {
            handle,
            thumbnail: Some(thumb),
            size: copy.size,
            revision,
        });
    }

    let decoded = decode_owned(bytes, format).ok()?;
    if decoded.frames.len() != 1 {
        return None;
    }
    let frame = decoded.frames.into_iter().next()?;
    let frame = decoded
        .display_profile
        .and_then(|profile| profile.convert(&frame))
        .unwrap_or(frame);
    let size = (frame.width, frame.height);
    let thumb = thumbnail_of(&frame);
    let max_side = frame.width.max(frame.height).max(1);
    let handle = if max_side > target_px {
        let small = editor::shrunk(size, &frame.pixels, target_px, Duration::ZERO)?;
        rgba_handle(small.width, small.height, small.pixels.into())
    } else {
        rgba_handle(frame.width, frame.height, frame.pixels.into())
    };
    Some(FittedPayload {
        handle,
        thumbnail: Some(thumb),
        size,
        revision,
    })
}

impl FittedPayload {
    pub fn handle(&self) -> &Handle {
        &self.handle
    }

    /// Whether `file` is still the one the picture was made from.
    pub fn is_of(&self, file: &std::fs::Metadata) -> bool {
        let file = prev_store::atomic::FileIdentity::from_metadata(file);
        (self.revision.as_ref()).and_then(editor::Revision::snapshot) == Some(file)
    }
}

/// Makes the picture a window opened on `path` soon would show first.
pub fn prepare(path: &Path, format: ImageFormat) -> Option<FittedPayload> {
    decode_fitted_neighbor(path, format, screen_target_px())
}

/// The longest side of a picture that fills the screen.
pub(super) fn screen_target_px() -> u32 {
    let longest = prev_image::apple::main_display_pixels()
        .map_or(0.0, |(w, h)| (w.max(h) as f32).min(3840.0));
    longest.max(1600.0).round() as u32
}

impl ImageWindow {
    /// The picture this window made ahead for the photo at `path`, beside
    /// the one it shows.
    pub fn prepared(&self, path: &Path) -> Option<FittedPayload> {
        let item = self.items.iter().find(|item| item.path == path)?;
        let fitted = item.fitted.as_ref()?;
        Some(FittedPayload {
            handle: fitted.handle.clone(),
            thumbnail: item.thumbnail.clone(),
            size: item.size?,
            revision: fitted.revision.clone(),
        })
    }

    /// Shows `photo` until the photo just opened is decoded whole.
    pub fn show_prepared(&mut self, photo: FittedPayload) {
        let item = &mut self.items[self.current];
        if !matches!(item.state, ItemState::Loading) {
            return;
        }
        item.size = Some(photo.size);
        if photo.thumbnail.is_some() {
            item.thumbnail = photo.thumbnail;
            item.thumbnail_early = true;
        }
        item.early = Some(early::Early {
            handle: photo.handle,
            allocation: None,
        });
    }
}

pub(super) fn load(path: &Path, source: Source) -> Result<LoadedImage, String> {
    load_for_display(path, source, None, |_| None)
}

pub(super) fn load_for_display(
    path: &Path,
    source: Source,
    screen: Option<(f32, f32)>,
    opening_scale: impl FnOnce(&Svg) -> Option<f32>,
) -> Result<LoadedImage, String> {
    match source {
        Source::Svg => {
            let (bytes, identity) = read_revision(path).map_err(|error| error.to_string())?;
            let svg = Svg::parse(&bytes).map_err(|error| error.describe())?;
            let svg_source = (bytes.len() <= 8 * 1024 * 1024)
                .then(|| String::from_utf8(bytes).ok())
                .flatten()
                .map(Arc::new);
            let (width, height) = svg.size();
            let scale = THUMBNAIL_SIZE as f32 / width.max(height).max(1.0);
            // Start the selected page immediately. Keep the separate ink
            // sample and thumbnail at their exact sizes for backdrop,
            // export and filmstrip consistency. Neighbours need no page.
            let page_scale = opening_scale(&svg);
            let (thumbnail, ink, opening_svg) = std::thread::scope(|scope| {
                let page = page_scale.and_then(|zoom| {
                    let svg = &svg;
                    std::thread::Builder::new()
                        .spawn_scoped(scope, move || {
                            svg.render(zoom)
                                .ok()
                                .map(|frame| (zoom, into_frame_handle(frame)))
                        })
                        .ok()
                });
                let thumbnail = svg.render(scale).map_err(|error| error.describe())?;
                let ink = svg.ink();
                let page = page.and_then(|job| job.join().ok().flatten());
                Ok::<_, String>((thumbnail, ink, page))
            })?;

            let svg_paints_background = ink.is_some_and(|ink| ink.paints_own_background());
            let svg_ink_luminance = ink.map(|ink| ink.luminance);
            Ok(LoadedImage {
                width: width.round().max(1.0) as u32,
                height: height.round().max(1.0) as u32,
                frames: Vec::new(),
                full: None,
                profile: None,
                thumbnail: rgba_handle(thumbnail.width, thumbnail.height, thumbnail.pixels.into()),
                svg: Some(svg),
                opening_svg,
                svg_source,
                svg_ink_luminance,
                svg_paints_background,
                reduced: None,
                transparent: true,
                copy_only: None,
                revision: Some(editor::Revision::new(identity)),
            })
        }
        Source::Raster(format) => {
            let (bytes, identity) = read_revision(path).map_err(|error| {
                prev_image::decode::DecodeError::Io(error.to_string()).describe()
            })?;
            let copy_only = prev_image::decode::copy_only(&bytes, format);
            let decoded = decode_owned(bytes, format).map_err(|error| error.describe())?;
            identity
                .require_at(path)
                .map_err(|error| error.to_string())?;
            let screen = screen.filter(|_| {
                u64::from(decoded.width()) * u64::from(decoded.height()) >= LARGE_STILL
            });
            let mut loaded = loaded_raster(decoded, screen);
            loaded.copy_only = copy_only;
            loaded.revision = Some(editor::Revision::new(identity));
            Ok(loaded)
        }
    }
}

/// A decoded raster image, ready to show.
pub(super) fn loaded_raster(
    mut decoded: prev_image::decode::Decoded,
    screen: Option<(f32, f32)>,
) -> LoadedImage {
    // Only stills carry a display profile, so there is one frame.
    let profile = decoded.display_profile.take();
    let mut full = profile.as_ref().and_then(|profile| {
        let frame = &mut decoded.frames[0];
        let pixels = profile.convert(frame)?.pixels;
        Some(Bytes::from(std::mem::replace(&mut frame.pixels, pixels)))
    });
    let (width, height) = (decoded.width(), decoded.height());
    let first = &decoded.frames[0];
    let level = screen
        .filter(|_| decoded.frames.len() == 1)
        .map(|size| early::level_for((width, height), size))
        .filter(|&n| n > 1);
    let reduce = || {
        let n = level?;
        downscale(&first.pixels, width, height, n).map(|handle| (n, handle))
    };
    let describe = || {
        // Test four alphas together to avoid a branch for every pixel of
        // an opaque camera image. Include the last incomplete group.
        let (groups, tail) = first.pixels.as_chunks::<16>();
        let transparent = groups.iter().any(|p| p[3] & p[7] & p[11] & p[15] != 255)
            || tail.as_chunks::<4>().0.iter().any(|p| p[3] != 255);
        (transparent, thumbnail_of(first))
    };

    // Only the selected large still needs both views before its first draw.
    // They read the same immutable decode. Never copy the camera original
    // or fan out the folder's thumbnail queue into extra workers.
    let ((transparent, thumbnail), reduced) =
        if level.is_some() && u64::from(width) * u64::from(height) >= LARGE_STILL {
            std::thread::scope(|scope| {
                let job = std::thread::Builder::new()
                    .name("prev-image-display".into())
                    .spawn_scoped(scope, reduce);
                let info = describe();
                let copy = match job {
                    Ok(handle) => handle.join().ok().flatten(),
                    Err(_) => reduce(),
                };
                (info, copy)
            })
        } else {
            (describe(), reduce())
        };
    let frames = decoded
        .frames
        .into_iter()
        .map(|frame| {
            let pixels = Bytes::from(frame.pixels);
            full.get_or_insert_with(|| pixels.clone());
            (rgba_handle(frame.width, frame.height, pixels), frame.delay)
        })
        .collect();
    LoadedImage {
        width,
        height,
        frames,
        full,
        profile,
        svg: None,
        opening_svg: None,
        svg_source: None,
        svg_ink_luminance: None,
        svg_paints_background: false,
        thumbnail,
        reduced,
        transparent,
        copy_only: None,
        revision: None,
    }
}

/// Transfer ImageIO's pixels directly. A thumbnail-sized frame can serve
/// both roles with the same handle and no second buffer.
pub(super) fn photo_handles(frame: Frame) -> (Handle, Handle) {
    let thumb = (frame.width.max(frame.height) > THUMBNAIL_SIZE).then(|| thumbnail_of(&frame));
    let handle = rgba_handle(frame.width, frame.height, frame.pixels.into());
    let thumb = thumb.unwrap_or_else(|| handle.clone());
    (handle, thumb)
}

pub(super) fn thumbnail_of(frame: &Frame) -> Handle {
    // Read in place: copying a 48-megapixel photo's pixels first costs
    // about 190 MB and time, for the same thumbnail.
    let Some(buffer) = ::image::ImageBuffer::<::image::Rgba<u8>, &[u8]>::from_raw(
        frame.width,
        frame.height,
        frame.pixels.as_slice(),
    ) else {
        return rgba_handle(1, 1, Bytes::from_static(&[0, 0, 0, 0]));
    };
    let scale = THUMBNAIL_SIZE as f32 / frame.width.max(frame.height).max(1) as f32;
    let small = if scale < 1.0 {
        let width = ((frame.width as f32 * scale).round() as u32).max(1);
        let height = ((frame.height as f32 * scale).round() as u32).max(1);
        // Whole source rows per thumbnail row let bands use exactly the
        // same filter as a single pass. Fractional boundaries need the full view.
        if frame.pixels.len() >= 16 * 1024 * 1024
            && height >= 4
            && frame.height.is_multiple_of(height)
            && height.is_multiple_of(4)
        {
            return std::thread::scope(|scope| {
                let jobs: Vec<_> = frame
                    .pixels
                    .chunks_exact(frame.pixels.len() / 4)
                    .map(|band| {
                        scope.spawn(move || {
                            let view = ::image::ImageBuffer::<::image::Rgba<u8>, _>::from_raw(
                                frame.width,
                                frame.height / 4,
                                band,
                            )
                            .unwrap();
                            ::image::imageops::thumbnail(&view, width, height / 4).into_raw()
                        })
                    })
                    .collect();
                let pixels: Vec<_> = jobs
                    .into_iter()
                    .flat_map(|job| job.join().expect("thumbnail rows"))
                    .collect();
                rgba_handle(width, height, pixels.into())
            });
        }
        ::image::imageops::thumbnail(&buffer, width, height)
    } else {
        ::image::RgbaImage::from_raw(frame.width, frame.height, frame.pixels.clone())
            .unwrap_or_default()
    };
    rgba_handle(small.width(), small.height(), small.into_raw().into())
}

pub(super) fn downscale(pixels: &[u8], width: u32, height: u32, divisor: u32) -> Option<Handle> {
    if divisor >= 2
        && divisor.is_power_of_two()
        && let Some(resized) = half::resize(pixels, width, height)
    {
        if divisor == 2 {
            return Some(resized);
        }
        if let Handle::Rgba { pixels, .. } = resized {
            return downscale(&pixels, width / 2, height / 2, divisor / 2);
        }
    }

    let buffer = ::image::ImageBuffer::<::image::Rgba<u8>, &[u8]>::from_raw(width, height, pixels)?;
    let small = ::image::imageops::resize(
        &buffer,
        (width / divisor).max(1),
        (height / divisor).max(1),
        ::image::imageops::FilterType::Triangle,
    );
    Some(rgba_handle(
        small.width(),
        small.height(),
        small.into_raw().into(),
    ))
}

impl ImageWindow {
    /// Whether the picture at `index` holds work not yet in its file, or is
    /// in use by a job, so its pixels must stay in memory.
    pub(super) fn must_keep(&self, index: usize) -> bool {
        let item = &self.items[index];
        item.save_failed
            || item.reloading_after_revert
            || item.markup_starting
            || markup::keeps(item)
            || self.metadata_running > 0
            || self.saves_running.iter().any(|(i, ..)| *i == index)
            || self.pending_edits.iter().any(|(i, ..)| *i == index)
            || self.restoring.is_some_and(|(i, _)| i == index)
            || self
                .chrome
                .filmstrip_context
                .is_some_and(|(i, _)| i == index)
            || matches!(&item.state, ItemState::Loaded(shown) if shown.editor.is_some())
    }
}

/// The pictures this window holds, for the app's memory limit.
impl crate::memory_budget::Cache for ImageWindow {
    fn inventory(&self, pictures: &mut crate::memory_budget::Inventory, active: bool) {
        use crate::memory_budget::Priority;
        if let Some((handle, _)) = &self.last_shown {
            pictures.keep(handle);
        }

        let neighbors = self.fitted_neighbors();
        for (index, item) in self.items.iter().enumerate() {
            if let Some(markup) = item.markup.as_ref() {
                markup
                    .window
                    .inventory(pictures, active && index == self.current);
            }
            if let Some(early) = &item.early {
                pictures.keep(&early.handle);
            }
            let selected = index == self.current;
            let protected = selected || self.must_keep(index);
            let used = self.thumbnail_used.get(&index).copied().unwrap_or_default();
            if let Some(thumb) = &item.thumbnail {
                if protected || self.filmstrip_rows.contains(&index) || neighbors.contains(&index) {
                    pictures.keep(thumb);
                } else {
                    pictures.add(thumb, Priority::Preview, used);
                }
            }
            if let Some(fitted) = &item.fitted {
                let priority =
                    if protected || (active && neighbors.iter().take(2).any(|&i| i == index)) {
                        Priority::Visible
                    } else if active {
                        Priority::Prefetch
                    } else {
                        Priority::Background
                    };
                pictures.add(&fitted.handle, priority, used);
            }
            let ItemState::Loaded(shown) = &item.state else {
                continue;
            };
            // Edits, animations, and the current picture are indivisible.
            // An ordinary speculative still may be decoded again on demand.
            let disposable = !protected && shown.image.frames.len() == 1;
            for (handle, _) in &shown.image.frames {
                if disposable {
                    pictures.add(
                        handle,
                        if active {
                            Priority::Prefetch
                        } else {
                            Priority::Background
                        },
                        used,
                    );
                } else {
                    pictures.keep(handle);
                }
            }
            if let Some(source) = &shown.image.full
                && let Some((Handle::Rgba { pixels, .. }, _)) = shown.image.frames.first()
                && source.as_ptr() != pixels.as_ptr()
            {
                pictures.protected_bytes(source.len());
            }
            pictures.keep(&shown.image.thumbnail);
            if let Some(editor) = &shown.editor {
                pictures.protected_bytes(editor.protected_bytes());
            }
            if let Some(frame) = &shown.edited
                && shown
                    .image
                    .full
                    .as_ref()
                    .is_none_or(|full| full.as_ptr() != frame.pixels.as_ptr())
            {
                pictures.protected_bytes(frame.pixels.len());
            }
            if let Some((_, handle)) = &shown.reduced {
                pictures.keep(handle);
            }
            if !shown.levels.is_empty() {
                let primary = selected.then(|| self.display_handle()).flatten();
                let secondary = (self.split_placement())
                    .filter(|_| selected)
                    .and_then(|placement| self.display_handle_at(Some(placement)));
                for allocation in shown.levels.values() {
                    let handle = allocation.handle();
                    if [primary, secondary]
                        .into_iter()
                        .flatten()
                        .any(|h| h.id() == handle.id())
                    {
                        pictures.keep(handle);
                    } else {
                        pictures.add(handle, Priority::Prefetch, used);
                    }
                }
            }
            for allocation in shown
                .frame_allocations
                .values()
                .chain(shown.full_allocation.iter())
                .chain(shown.preview.iter().map(|(_, allocation)| allocation))
                .chain(shown.render.iter().map(|(_, allocation)| allocation))
            {
                pictures.keep(allocation.handle());
            }
            for tile in shown.svg_tile.iter().flatten() {
                let handle = tile.allocation.handle();
                if (!active || !selected) && shown.render.is_some() && !markup::keeps(item) {
                    pictures.add(handle, Priority::Background, used);
                } else {
                    pictures.keep(handle);
                }
            }
        }
    }

    fn release(&mut self, victims: &HashSet<iced::advanced::image::Id>) {
        for (index, item) in self.items.iter_mut().enumerate() {
            if let Some(markup) = item.markup.as_mut() {
                markup.window.release(victims);
            }
            if item
                .fitted
                .as_ref()
                .is_some_and(|f| victims.contains(&f.handle.id()))
            {
                item.fitted = None;
                self.prefetch_limited = true;
            }
            if let ItemState::Loaded(shown) = &mut item.state {
                shown
                    .levels
                    .retain(|_, a| !victims.contains(&a.handle().id()));
                for slot in 0..2 {
                    if shown.svg_tile[slot]
                        .as_ref()
                        .is_some_and(|tile| victims.contains(&tile.allocation.handle().id()))
                    {
                        shown.discard_svg_tile(slot);
                        self.resume_detail |= index == self.current;
                    }
                }
            }
            if let ItemState::Loaded(shown) = &item.state
                && shown
                    .image
                    .frames
                    .first()
                    .is_some_and(|(h, _)| victims.contains(&h.id()))
            {
                item.state = ItemState::Waiting;
                self.prefetch_limited = true;
            }
            if item
                .thumbnail
                .as_ref()
                .is_some_and(|h| victims.contains(&h.id()))
            {
                item.thumbnail = None;
                item.early_tried = false;
                item.thumbnail_early = false;
                self.thumbnail_used.remove(&index);
                self.prefetch_limited = true;
            }
        }
    }
}
