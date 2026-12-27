use super::super::{Edit, ImageWindow, ItemState, Message, Source, SplitImagePane};
use super::{Early, SCREEN};
use crate::image::canvas::CanvasEvent;
use crate::image::view::Fit;
use crate::shortcuts::Action;
use iced::futures::{StreamExt, executor::block_on};
use iced::widget::image::Handle;
use prev_image::ImageFormat;
use std::path::{Path, PathBuf};

fn run(window: &mut ImageWindow, task: iced::Task<Message>) -> Vec<Message> {
    let mut seen = Vec::new();
    let mut queue = vec![task];
    while let Some(task) = queue.pop() {
        let Some(mut stream) = iced_runtime::task::into_stream(task) else {
            continue;
        };
        while let Some(action) = block_on(stream.next()) {
            if let iced_runtime::Action::Output(message) = action {
                seen.push(message.clone());
                let soon = std::time::Duration::from_millis(15);
                queue.push(crate::with_autosave_delay(soon, || window.update(message)));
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
        .map(|i| {
            let path = dir.join(format!("photo-{i}.jpg"));
            photo(&path, 2400, 1600, (i * 40) as u8);
            (path, Source::Raster(ImageFormat::Jpeg))
        })
        .collect()
}

fn small_screen(files: Vec<(PathBuf, Source)>) -> (ImageWindow, iced::Task<Message>) {
    // Exercise the large-photo preview path with small fixtures.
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

fn early_only(window: &mut ImageWindow, path: &Path) -> (u64, super::super::LoadedImage) {
    let item = &mut window.items[0];
    item.state = ItemState::Loading;
    item.early = Some(Early {
        allocation: None,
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

fn opened_early(path: &Path) -> (ImageWindow, Message) {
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
    assert!(window.early_handle().is_some());
    (window, decoded.expect("prev's own decode"))
}

fn saved(replies: &[Message]) -> bool {
    replies
        .iter()
        .any(|m| matches!(m, Message::Saved(_, _, Ok(_))))
}

#[test]
fn svg_extreme_tile_and_upload_failure_do_not_spin() {
    let dir = tempfile::tempdir().unwrap();
    for (w, h) in [(2_147_483_648u32, 512u32), (512, 2_147_483_648)] {
        let path = dir.path().join("poster.svg");
        std::fs::write(&path, format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}"><rect width="100%" height="100%" fill="red"/></svg>"#)).unwrap();
        let (mut window, task) = ImageWindow::open(vec![(path, Source::Svg)]);
        let _ = window.update(Message::Canvas(CanvasEvent::ViewChanged {
            x: 0.,
            y: 0.,
            width: 512.,
            height: 512.,
        }));
        run(&mut window, task);
        let task = window.update(Message::ActualSize);
        run(&mut window, task);
        window.shown_mut(0).unwrap().discard_svg_tile(0);
        // Scroll to the artwork's far corner, including the zoomed inset.
        let image = window.placement().unwrap().image;
        let task = window.update(Message::Canvas(CanvasEvent::ViewChanged {
            x: image.x + (w - 512) as f32,
            y: image.y + (h - 512) as f32,
            width: 512.,
            height: 512.,
        }));
        let mut replies = iced_runtime::task::into_stream(task).unwrap();
        let mut failed = 0;
        while let Some(action) = block_on(replies.next()) {
            if let iced_runtime::Action::Output(msg @ Message::SvgTileRendered(..)) = action {
                assert!(matches!(
                    &msg,
                    Message::SvgTileRendered(_, _, false, _, _, (x, y), (tw, th), Err(err))
                    if i64::from(*x) + i64::from(*tw) >= i64::from(w) - 1
                        && i64::from(*y) + i64::from(*th) >= i64::from(h) - 1
                        && err.contains("Zoom out")
                ));
                assert_eq!(window.update(msg).units(), 0);
                failed += 1;
            }
        }
        assert!(failed == 1 && window.notices().iter().any(|s| s.contains("Zoom out")));
        assert!(
            window.display_handle().is_some()
                && window.shown().unwrap().svg_tile_pending[0].is_none()
        );
    }

    let path = dir.path().join("drawing.svg");
    std::fs::write(&path, br#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="48"><rect width="64" height="48"/></svg>"#).unwrap();
    let (mut window, task) = ImageWindow::open(vec![(path, Source::Svg)]);
    let messages = run(&mut window, task);
    let (index, load, req, scale) = messages
        .iter()
        .find_map(|m| match m {
            Message::SvgRendered(i, l, r, s, Some(_)) => Some((*i, *l, *r, *s)),
            _ => None,
        })
        .expect("first render offered to GPU");
    assert_eq!(
        window
            .update(Message::SvgAllocated(index, load, req, scale, None))
            .units(),
        0
    );
    assert!(window.shown().unwrap().render_pending.is_none() && window.display_handle().is_some());
    let zoomed = window.update(Message::ZoomIn);
    assert!(
        run(&mut window, zoomed)
            .iter()
            .any(|m| matches!(m, Message::SvgRendered(_, _, next, _, Some(_)) if *next != req))
    );
}

#[test]
fn memory_release_fitted_gate_pressure_and_thumbnail_queue() {
    use crate::memory_budget::{Cache, Inventory};

    // 1. Closing releases decoded frames and thumbnails across all raster/SVG formats.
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
            std::fs::write(
                &path,
                include_bytes!("../../../../../prev-app/tests/common/corpus_tests/coral.heic"),
            )
            .unwrap();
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
        for (i, (_, source)) in files.iter().enumerate() {
            let task = window.select(i);
            run(&mut window, task);
            let image = &window.shown().expect("full image decoded").image;
            assert_eq!((image.width, image.height), (64, 48));
            if matches!(source, Source::Raster(_)) {
                let pixels = image.full.as_ref().unwrap();
                assert_eq!(pixels.len(), 64 * 48 * 4);
                payloads.push(pixels.clone());
            }
            let Handle::Rgba { pixels, .. } = &image.thumbnail else {
                panic!("no thumbnail")
            };
            assert!(!pixels.is_empty() && !pixels.is_unique());
            payloads.push(pixels.clone());
        }
        assert_eq!(payloads.len(), 9);
        drop(window);
        for (i, pixels) in payloads.iter().enumerate() {
            assert!(pixels.is_unique(), "cycle {cycle} leaked buffer {i}");
        }
    }

    // 2. Fitted copy must reach GPU before replacing resident frame.
    let path = dir.path().join("small.jpg");
    photo(&path, 64, 48, 20);
    let (mut win, task) = small_screen(vec![(path.clone(), Source::Raster(ImageFormat::Jpeg))]);
    run(&mut win, task);
    let prior = win.display_handle().unwrap().clone();
    win.items[0].state = ItemState::Loading;
    win.items[0].fitted = Some(super::super::Fitted {
        handle: Handle::from_rgba(1024, 1024, vec![80; 4 * 1024 * 1024]),
        allocation: None,
        target_px: 1024,
        revision: None,
    });
    win.last_shown = Some((prior.clone(), (64, 48)));
    assert_eq!(win.display_handle().unwrap().id(), prior.id());
    let load = win.items[0].load;
    let _ = win.update(Message::FittedAllocated(0, load - 1, 1024, None));
    assert_eq!(win.display_handle().unwrap().id(), prior.id());

    // 3. Memory pressure preserves edits & scrolled filmstrip and reloads cold rows.
    let files = (0..80)
        .map(|i| {
            let p = dir.path().join(format!("p-{i}.jpg"));
            photo(&p, 64, 48, i);
            (p, Source::Raster(ImageFormat::Jpeg))
        })
        .collect();
    let (mut window, task) = small_screen(files);
    run(&mut window, task);
    assert!(window.has_thumbnail(20) && !window.has_thumbnail(75));
    let _ = window.update(Message::Edit(Edit::RotateLeft));
    assert_eq!(output_size(&window), Some((48, 64)));
    window.current = 1;
    let task = window.update(Message::FilmstripRow(75, true));
    run(&mut window, task);
    let (pixels, original, current) = (
        handle_pixels(window.items[75].thumbnail.as_ref().unwrap()),
        handle_pixels(window.items[20].thumbnail.as_ref().unwrap()),
        window.display_handle().unwrap().id(),
    );
    let mut inv = Inventory::default();
    window.inventory(&mut inv, true);
    window.release(&inv.victims(usize::MAX));
    assert_eq!(
        (output_size(&window), window.display_handle().unwrap().id()),
        (Some((48, 64)), current)
    );
    assert!(
        handle_pixels(window.items[75].thumbnail.as_ref().unwrap()) == pixels
            && !window.has_thumbnail(20)
    );
    let task = window.update(Message::FilmstripRow(20, true));
    run(&mut window, task);
    assert_eq!(
        handle_pixels(window.items[20].thumbnail.as_ref().unwrap()),
        original
    );

    // 4. Full thumbnail queue never owns the selected photo; thumbnail-sized pixels share backing store.
    let source = Source::Raster(ImageFormat::Jpeg);
    photo(&path, 80, 60, 123);
    let (mut window, first) = ImageWindow::open(vec![(path.clone(), source)]);
    run(&mut window, first);
    for i in 1..=16 {
        let mut item = super::super::Item::new(path.clone(), source);
        item.fitted_failed = Some((
            item.load,
            prev_store::atomic::FileIdentity::of_path(&path).ok(),
        ));
        if i == 8 || i == 9 {
            item.state = ItemState::Failed(Default::default());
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
    assert!(fresh != old && window.is_current_load(index, fresh));
    let stale = super::EarlyImage {
        copy: None,
        thumbnail: Handle::from_rgba(1, 1, vec![0; 4]),
        size: (1, 1),
    };
    let _ = window.early_arrived(index, old, true, Some(stale.clone()));
    assert!(window.is_current_load(index, fresh) && !window.has_thumbnail(index));
    run(&mut window, selected);
    run(&mut window, pending);
    let _ = window.early_arrived(index, old, true, Some(stale));
    assert!(
        matches!(window.items[index].state, ItemState::Loaded(_))
            && window.items[index].size == Some((80, 60))
            && window.thumbnail_loading.is_empty()
    );

    let frame = prev_image::decode::Frame {
        width: 480,
        height: 2,
        pixels: vec![12; 480 * 2 * 4],
        delay: std::time::Duration::ZERO,
    };
    let addr = frame.pixels.as_ptr();
    let (handle, thumb) = super::super::photo_handles(frame);
    let Handle::Rgba { ref pixels, .. } = thumb else {
        panic!("missing pixels")
    };
    assert_eq!((handle.id(), pixels.as_ptr()), (thumb.id(), addr));
}

#[test]
fn early_decode_pixel_ownership_stale_drops_and_reduced_views() {
    let dir = tempfile::tempdir().unwrap();
    let files = photos(dir.path(), 5);

    // 1. Far photos get early thumbnails without full decode; failed open clears thumbnail.
    let (mut window, task) = ImageWindow::open(files.clone());
    let seen = run(&mut window, task);
    assert!(
        !seen
            .iter()
            .any(|m| matches!(m, Message::Early(0, _, false, _)))
    );
    let ItemState::Loaded(shown) = &window.items[0].state else {
        panic!("first shown")
    };
    let decoded = prev_image::decode::decode_file(&files[0].0, ImageFormat::Jpeg).unwrap();
    assert_eq!(
        shown.image.full.as_deref(),
        Some(decoded.frames[0].pixels.as_slice())
    );
    assert!(
        (shown.image.width, shown.image.height) == (2400, 1600) && !window.items[0].thumbnail_early
    );
    for item in &window.items[2..] {
        assert!(
            matches!(item.state, ItemState::Waiting)
                && item.thumbnail.is_some()
                && item.early_tried
                && item.thumbnail_early
                && item.size == Some((2400, 1600))
        );
    }
    std::fs::remove_file(&files[3].0).unwrap();
    let task = window.update(Message::Select(3));
    run(&mut window, task);
    assert!(
        matches!(window.items[3].state, ItemState::Failed(_))
            && window.items[3].thumbnail.is_none()
            && window.items[3].size.is_none()
    );

    // 2. Once decoded, screen shows prev's own downscaled pixels, not early copy or full photo.
    let (mut window, task) = small_screen(vec![files[0].clone()]);
    let seen = run(&mut window, task);
    let early = seen
        .iter()
        .find_map(|m| match m {
            Message::Early(_, _, false, Some(img)) => img.copy.clone(),
            _ => None,
        })
        .expect("early copy");
    let ItemState::Loaded(shown) = &window.items[0].state else {
        panic!("shown")
    };
    let (level, reduced) = shown.reduced.clone().expect("reduced");
    let ours = super::super::downscale(shown.image.full.as_ref().unwrap(), 2400, 1600, 2).unwrap();
    assert_eq!((level, handle_pixels(&reduced)), (2, handle_pixels(&ours)));
    let drawn = window.display_handle().unwrap().id();
    assert!(
        drawn == reduced.id()
            && drawn != early.id()
            && drawn != shown.image.frames[0].0.id()
            && window.items[0].early.is_none()
    );

    // 3. Stale load/edit replies, failed-photo late copies, and GPU-refused copies behave safely.
    let load = window.items[0].load;
    let other = dir.path().join("other.jpg");
    photo(&other, 300, 200, 255);
    let img = super::super::load(&other, Source::Raster(ImageFormat::Jpeg)).unwrap();
    let _ = window.update(Message::Loaded(0, load - 1, Ok(img)));
    assert!(matches!(&window.items[0].state, ItemState::Loaded(s) if s.image.width == 2400));
    window.items[0].state = ItemState::Loading;
    let made = super::make(
        &std::sync::Arc::new(std::fs::read(&other).unwrap()),
        false,
        (1000., 700.),
    );
    let _ = window.early_arrived(0, load - 1, false, made);
    assert!(window.items[0].early.is_none());
    let img = super::super::load(&files[0].0, files[0].1).unwrap();
    let _ = window.update(Message::Loaded(0, load, Ok(img)));
    if let ItemState::Loaded(s) = &mut window.items[0].state {
        s.shown_generation = 1;
        s.levels_pending.clear();
    }
    let stale = Handle::from_rgba(1200, 800, vec![0; 1200 * 800 * 4]);
    assert!(
        iced_runtime::task::into_stream(window.update(Message::LevelReady(
            0,
            load,
            0,
            2,
            Some(stale)
        )))
        .is_none()
    );
    if let ItemState::Loaded(s) = &mut window.items[0].state {
        s.levels_pending.insert(2);
    }
    let _ = window.update(Message::LevelAllocated(0, load, 0, 2, None));
    let _ = window.update(Message::LevelAllocated(0, load + 1, 1, 2, None));
    assert!(
        matches!(&window.items[0].state, ItemState::Loaded(s) if s.levels_pending.contains(&2) && s.reduced.is_none())
    );

    // GPU-refused copy is still drawn from memory; older load refused copy ignored.
    let copy = super::super::downscale(
        window.shown().unwrap().image.full.as_ref().unwrap(),
        2400,
        1600,
        2,
    )
    .unwrap();
    let _ = window.update(Message::LevelRefused(0, load, 1, 2, copy.clone()));
    assert!(
        window.shown().unwrap().levels_pending.is_empty()
            && window.display_handle().unwrap().id() == copy.id()
    );
    let _ = window.update(Message::LevelRefused(
        0,
        load - 1,
        1,
        2,
        Handle::from_rgba(1, 1, vec![0; 4]),
    ));
    assert_eq!(window.display_handle().unwrap().id(), copy.id());

    // Edit drops reduced copy; late copy after failure is ignored.
    let (mut w2, task) = small_screen(vec![files[0].clone()]);
    run(&mut w2, task);
    let _ = w2.full_rendered(
        0,
        0,
        std::sync::Arc::new(prev_image::decode::Frame {
            width: 2,
            height: 2,
            pixels: vec![0; 16],
            delay: std::time::Duration::ZERO,
        }),
        Handle::from_rgba(2, 2, vec![0; 16]),
        None,
    );
    assert!(w2.shown().unwrap().reduced.is_none());
    let load2 = w2.items[0].load;
    let made2 = super::make(
        &std::sync::Arc::new(std::fs::read(&files[0].0).unwrap()),
        false,
        (1000., 700.),
    );
    w2.items[0].state = ItemState::Failed(Default::default());
    w2.items[0].thumbnail = None;
    w2.items[0].size = None;
    let _ = w2.early_arrived(0, load2, false, made2);
    assert!(
        w2.items[0].thumbnail.is_none()
            && w2.items[0].size.is_none()
            && w2.items[0].early.is_none()
    );

    // PNG draws whole image as before; reduced phone photo avoids drawing full photo.
    let png = dir.path().join("drawing.png");
    photo(&png, 2400, 1600, 90);
    let (mut wp, task) = small_screen(vec![(png, Source::Raster(ImageFormat::Png))]);
    run(&mut wp, task);
    let s = wp.shown().unwrap();
    assert!(
        s.reduced.is_none()
            && wp.items[0].early.is_none()
            && wp.display_handle().unwrap().id() == s.image.frames[0].0.id()
    );

    let (mut wr, task) = ImageWindow::open(vec![files[0].clone()]);
    let _ = wr.set_device_scale(1.0);
    let _ = wr.update(Message::Canvas(CanvasEvent::ViewChanged {
        x: 0.,
        y: 0.,
        width: 500.,
        height: 400.,
    }));
    run(&mut wr, task);
    assert_ne!(
        wr.display_handle().unwrap().id(),
        wr.shown().unwrap().image.frames[0].0.id()
    );
}

#[test]
fn one_read_feeds_both_decoders_and_protects_reverted_or_replaced_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("answer.jpg");
    let solid = |p: &Path, c: [u8; 3]| {
        image::RgbImage::from_pixel(1200, 800, image::Rgb(c))
            .save(p)
            .unwrap();
    };
    solid(&path, [220, 30, 30]);
    let (mut window, task) = small_screen(vec![(path.clone(), Source::Raster(ImageFormat::Jpeg))]);
    let mut stream = iced_runtime::task::into_stream(task).unwrap();
    let first = loop {
        match block_on(stream.next()) {
            Some(iced_runtime::Action::Output(m)) => break m,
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
        if let iced_runtime::Action::Output(m) = action {
            seen.push(m.clone());
            let next = window.update(m);
            seen.extend(run(&mut window, next));
        }
    }
    let red = |px: &[u8]| px[0] > 150 && px[2] < 100;
    let early = seen.iter().find_map(|m| match m {
        Message::Early(_, _, false, Some(img)) => img.copy.clone(),
        _ => None,
    });
    assert!(red(&handle_pixels(&early.expect("early copy"))));
    assert!(red(window.shown().unwrap().image.full.as_ref().unwrap()));
    let exported = dir.path().join("exported.png");
    let task = window.export_to(
        exported.clone(),
        prev_image::encode::SaveFormat::Png,
        "png",
        None,
    );
    run(&mut window, task);
    assert!(red(&image::open(&exported)
        .unwrap()
        .to_rgba8()
        .get_pixel(600, 400)
        .0));

    // Revert while early copy shows leaves restored file untouched.
    let path = dir.path().join("photo.jpg");
    let restored_path = dir.path().join("restored.jpg");
    photo(&restored_path, 64, 32, 211);
    let restored = std::fs::read(&restored_path).unwrap();
    photo(&path, 2400, 1600, 31);
    let (mut window, old) = opened_early(&path);
    let first = window.display_handle().unwrap().id();
    std::fs::write(&path, &restored).unwrap();
    let reload = super::super::meta_tests::restored(&mut window);
    assert!(
        window.items[0].early.is_none() && window.display_handle().map(Handle::id) != Some(first)
    );
    let _ = window.shortcut(Action::RotateRight).unwrap();
    let _ = window.update(old);
    let replies = run(&mut window, reload);
    assert!(
        !saved(&replies)
            && std::fs::read(&path).unwrap() == restored
            && output_size(&window).is_none()
    );
    let _ = window.shortcut(Action::RotateRight).unwrap();
    assert_eq!(output_size(&window), Some((32, 64)));

    // Queued rotate while early copy shows never writes over a replaced file.
    let sub = dir.path().join("submission.jpg");
    for replace_first in [false, true] {
        photo(&sub, 2400, 1600, 31);
        let (mut window, decoded) = opened_early(&sub);
        let replace = || {
            let other = dir.path().join("different.jpg");
            photo(&other, 64, 32, 211);
            std::fs::rename(&other, &sub).unwrap();
        };
        if replace_first {
            replace();
        }
        let _ = window.shortcut(Action::RotateRight).unwrap();
        if !replace_first {
            replace();
        }
        let repl = std::fs::read(&sub).unwrap();
        let task = window.update(decoded);
        let replies = run(&mut window, task);
        assert!(
            !saved(&replies)
                && std::fs::read(&sub).unwrap() == repl
                && output_size(&window).is_none()
                && window.can_live_reload_current()
        );
    }
}

#[test]
fn early_preview_queues_only_turns_and_flips_and_shows_preparing_cue() {
    use iced::advanced::{clipboard, renderer::Headless, widget::Operation};
    use iced::{Event, Rectangle, Size, mouse};
    use iced_runtime::user_interface::{Cache, UserInterface};
    use prev_image::edit::Operation as EditOp;

    // 1. Only turns & flips queue while decoding; Markup/Paste/Drop wait.
    let dir = tempfile::tempdir().unwrap();
    let files = photos(dir.path(), 1);
    photo(&files[0].0, 240, 160, 31);
    let (mut window, task) = small_screen(files.clone());
    run(&mut window, task);
    let (load, image) = early_only(&mut window, &files[0].0);
    let untouched = |w: &ImageWindow| {
        let item = &w.items[0];
        output_size(w).is_none()
            && !item.markup_starting
            && item.markup.is_none()
            && item.on_open.is_none()
    };
    for edit in [
        Edit::RotateLeft,
        Edit::RotateRight,
        Edit::FlipHorizontal,
        Edit::FlipVertical,
    ] {
        let _ = window.update(Message::Edit(edit));
        assert!(untouched(&window));
    }
    let _ = window.update(Message::ToggleMarkup);
    assert!(untouched(&window));
    for action in [
        Action::RotateLeft,
        Action::RotateRight,
        Action::FlipHorizontal,
        Action::FlipVertical,
        Action::ShowMarkup,
        Action::Paste,
    ] {
        let _ = window.shortcut(action);
        assert!(untouched(&window));
    }
    let (_, refused) = window.drop_in(
        500.,
        350.,
        crate::drag::Dropped::Text("Late".into()),
        crate::drag::Action::Copy,
        false,
        |_| panic!("not file open"),
    );
    assert!(refused.is_empty() && untouched(&window));
    assert!(
        window.save_state() == crate::saving::SaveState::Saving
            && !window.share_status().permits(true)
    );
    let _ = window.update(Message::Loaded(0, load, Ok(image)));
    assert!(
        !window.items[0].markup_starting
            && window.items[0].markup.is_none()
            && window.items[0].on_open.is_none()
    );
    let seq = [
        EditOp::Rotate(3),
        EditOp::Rotate(1),
        EditOp::FlipHorizontal,
        EditOp::FlipVertical,
    ];
    assert_eq!(
        window
            .shown()
            .unwrap()
            .editor
            .as_ref()
            .unwrap()
            .stack
            .operations(),
        seq.repeat(2)
    );

    let (mut w2, task) = small_screen(files.clone());
    run(&mut w2, task);
    let _ = w2.update(Message::ToggleMarkup);
    assert!(w2.items[0].markup_starting);
    let mut w3 = small_screen(files).0;
    let (load, img) = early_only(&mut w3, &dir.path().join("photo-0.jpg"));
    let _ = w3.update(Message::Loaded(0, load, Ok(img)));
    let _ = w3.update(Message::Edit(Edit::RotateLeft));
    assert_eq!(output_size(&w3), Some((160, 240)));
    let _ = w3.shortcut(Action::RotateRight);
    assert_eq!(output_size(&w3), Some((240, 160)));

    // 2. Preparing cue and toolbar button availability before vs after decode.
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
    let inspect_bar = |w: &ImageWindow| -> (Vec<String>, Vec<Message>) {
        let mut renderer = block_on(iced::Renderer::new(
            crate::ui::font::TEXT,
            iced::Pixels(16.),
            Some("tiny-skia"),
        ))
        .unwrap();
        let mut ui = UserInterface::build(
            w.toolbar_at(1200., None, false),
            Size::new(1200., 56.),
            Cache::default(),
            &mut renderer,
        );
        let mut labels = Labels::default();
        ui.operate(&renderer, &mut labels);
        let mut messages = Vec::new();
        for x in (10..1190).step_by(16) {
            let cursor = mouse::Cursor::Available(iced::Point::new(x as f32, 28.));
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
        (labels.0, messages)
    };
    let path = dir.path().join("cue.jpg");
    photo(&path, 2400, 1600, 40);
    let (mut window, decoded) = opened_early(&path);
    let preparing = crate::fl!("image-preparing");
    assert!(window.is_early_preview() && !window.can_edit_current());
    let (labels, clicks) = inspect_bar(&window);
    assert!(labels.iter().any(|t| t == &preparing));
    assert!(
        clicks
            .iter()
            .any(|m| matches!(m, Message::Edit(Edit::RotateRight)))
    );
    assert!(!clicks.iter().any(|m| matches!(m, Message::ToggleMarkup)));
    let _ = window.update(decoded);
    assert!(!window.is_early_preview() && window.can_edit_current());
    let (labels, clicks) = inspect_bar(&window);
    assert!(!labels.iter().any(|t| t == &preparing));
    assert!(
        clicks
            .iter()
            .any(|m| matches!(m, Message::Edit(Edit::RotateRight)))
    );
    assert!(clicks.iter().any(|m| matches!(m, Message::ToggleMarkup)));
}

#[test]
fn wide_colour_display_keeps_source_pixels_for_edits() {
    use ::image::{ImageEncoder, codecs::png::PngEncoder};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("graded.png");
    let source = [209, 94, 51, 255, 28, 190, 129, 255].repeat(32);
    for name in ["sRGB Profile", "Display P3", "AdobeRGB1998"] {
        let wide = name != "sRGB Profile";
        let profile =
            std::fs::read(format!("/System/Library/ColorSync/Profiles/{name}.icc")).unwrap();
        let mut png = Vec::new();
        let mut encoder = PngEncoder::new(&mut png);
        encoder.set_icc_profile(profile).unwrap();
        encoder
            .write_image(&source, 8, 8, ::image::ExtendedColorType::Rgba8)
            .unwrap();
        std::fs::write(&path, &png).unwrap();
        let loaded = super::super::load(&path, Source::Raster(ImageFormat::Png)).unwrap();
        assert_eq!(loaded.full.as_deref(), Some(source.as_slice()));
        let Handle::Rgba { pixels, .. } = &loaded.frames[0].0 else {
            panic!()
        };
        assert_eq!(
            pixels.as_ptr() != loaded.full.as_ref().unwrap().as_ptr(),
            wide
        );
        let preview = prev_image::apple::display_copy(&std::sync::Arc::new(png), |_| 8).unwrap();
        assert!(
            pixels
                .iter()
                .zip(&preview.frame.pixels)
                .all(|(a, b)| a.abs_diff(*b) <= 2)
        );
        assert_eq!(handle_pixels(&loaded.thumbnail), pixels.as_ref());
    }
}

/// When the GPU refuses the full-size picture, the handle made in the
/// background is shown. It must be this edit's picture, in display colours.
#[test]
fn review_321_refused_upload_never_shows_an_older_picture() {
    use ::image::{ImageEncoder, codecs::png::PngEncoder};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wide.png");
    let mut source = Vec::new();
    for _ in 0..30 {
        for x in 0..40 {
            source.extend_from_slice(if x < 10 {
                &[204, 102, 51, 255]
            } else {
                &[51, 160, 90, 255]
            });
        }
    }
    let mut png = Vec::new();
    let mut encoder = PngEncoder::new(&mut png);
    encoder
        .set_icc_profile(
            // Adobe RGB differs from any Mac screen's colours, so the
            // conversion below changes pixels whichever display mode is on.
            std::fs::read("/System/Library/ColorSync/Profiles/AdobeRGB1998.icc").unwrap(),
        )
        .unwrap();
    encoder
        .write_image(&source, 40, 30, ::image::ExtendedColorType::Rgba8)
        .unwrap();
    std::fs::write(&path, png).unwrap();
    let kind = Source::Raster(ImageFormat::Png);
    let (mut win, _) = small_screen(vec![(path.clone(), kind)]);
    let load = win.items[0].load;
    let image = super::super::load(&path, kind).unwrap();
    let profile = image
        .profile
        .clone()
        .expect("wide photo has a display profile");
    let _ = win.update(Message::Loaded(0, load, Ok(image)));
    let render = |win: &mut ImageWindow, edit: Edit| {
        let task = win.update(Message::Edit(edit));
        let mut stream = iced_runtime::task::into_stream(task).unwrap();
        loop {
            let action = block_on(stream.next()).expect("a full render");
            if let iced_runtime::Action::Output(message) = action
                && let Message::FullRendered(_, _, generation, frame, _, handle) = message.clone()
            {
                // The window keeps it and asks the GPU for room, as in the app.
                let _upload = win.update(message);
                return (generation, frame, handle);
            }
        }
    };
    let (g1, f1, h1) = render(&mut win, Edit::RotateRight);
    let expected = profile.convert(&f1).unwrap().pixels;
    assert_ne!(
        expected, f1.pixels,
        "display colours differ from the file's"
    );
    assert_eq!(handle_pixels(&h1), expected);
    let _ = win.update(Message::FullAllocated(
        0,
        load,
        g1,
        f1.clone(),
        h1.clone(),
        None,
    ));
    let shown = win.shown().unwrap();
    assert_eq!((shown.image.width, shown.image.height), (30, 40));
    assert_eq!(shown.image.frames[0].0.id(), h1.id());
    assert_eq!(
        shown.image.full.as_deref(),
        Some(f1.pixels.as_slice()),
        "editing keeps the file's numbers"
    );

    let (g2, f2, h2) = render(&mut win, Edit::FlipVertical);
    assert_ne!(g1, g2);
    assert_ne!(handle_pixels(&h2), handle_pixels(&h1));
    let _ = win.update(Message::FullAllocated(
        0,
        load,
        g2,
        f2.clone(),
        h2.clone(),
        None,
    ));
    assert_eq!(win.shown().unwrap().image.frames[0].0.id(), h2.id());
    // The older render's refusal arrives late: it must change nothing.
    let _ = win.update(Message::FullAllocated(0, load, g1, f1, h1, None));
    let shown = win.shown().unwrap();
    assert_eq!(shown.image.frames[0].0.id(), h2.id());
    assert_eq!(shown.image.full.as_deref(), Some(f2.pixels.as_slice()));
    assert_eq!(
        handle_pixels(&shown.image.frames[0].0),
        profile.convert(&f2).unwrap().pixels
    );
    println!("REVIEW refused-upload path: correct picture each time, late older result ignored");
}

#[test]
fn heic_rotation_saves_the_photo_and_refuses_a_replacement() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("turn.heic");
    // A synthetic dark/light split with Display P3, EXIF Make and XMP dc:title.
    let original = include_bytes!("test-turn.heic");
    std::fs::write(&path, original).unwrap();
    let (mut window, opening) =
        small_screen(vec![(path.clone(), Source::Raster(ImageFormat::Heif))]);
    run(&mut window, opening);
    let task = window.update(Message::Edit(Edit::RotateRight));
    assert!(saved(&run(&mut window, task)), "{:?}", window.notices());
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(&bytes[4..12], b"ftypheic");
    assert!(bytes.windows(b"Turn test".len()).any(|s| s == b"Turn test"));
    let png = dir.path().join("readback.png");
    let read = std::process::Command::new("/usr/bin/sips")
        .args(["-g", "profile", "-g", "make"])
        .arg(&path)
        .output()
        .unwrap();
    let properties = String::from_utf8_lossy(&read.stdout);
    assert!(
        properties.contains("Display P3") && properties.contains("Cove Test Camera"),
        "{read:?}"
    );
    let read = std::process::Command::new("/usr/bin/sips")
        .args(["-s", "format", "png"])
        .arg(&path)
        .arg("--out")
        .arg(&png)
        .output()
        .unwrap();
    assert!(read.status.success(), "{read:?}");
    let pixels = image::open(png).unwrap().to_rgb8();
    assert_eq!(pixels.dimensions(), (96, 128));
    assert!(pixels[(48, 20)][0] < 60 && pixels[(48, 110)][0] > 190);

    let other = dir.path().join("replacement.heic");
    std::fs::write(&other, original).unwrap();
    std::fs::rename(other, &path).unwrap();
    let task = window.update(Message::Edit(Edit::RotateRight));
    assert!(
        run(&mut window, task)
            .iter()
            .any(|m| matches!(m, Message::Saved(_, _, Err(_))))
    );
    assert_eq!(std::fs::read(path).unwrap(), original);
}

#[test]
fn sharpened_export_keeps_paper_clean_and_increases_edge_contrast() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("edge.png");
    let pixels = image::RgbaImage::from_fn(40, 16, |x, y| {
        let v = match x {
            0..=16 => 40,
            17..=22 => [48, 72, 108, 152, 188, 212][(x - 17) as usize],
            _ => 220 + ((x + y) % 2) as u8 * 5,
        };
        image::Rgba([v, v + 10, v - 10, 255])
    });
    pixels.save(&path).unwrap();
    let mut edits = prev_image::edit::EditStack::default();
    assert!(edits.sharpen(Some(prev_image::edit::Sharpen {
        upscale: prev_image::edit::Upscale::One,
        ..Default::default()
    })));
    let frame = edits.apply(
        &prev_image::decode::decode_file(&path, ImageFormat::Png)
            .unwrap()
            .frames[0],
    );
    let target = dir.path().join("sharpened.png");
    crate::image::editor::export_revision(
        &path,
        &frame,
        &prev_store::atomic::ExportTarget::capture(target.clone()),
        prev_image::encode::SaveFormat::Png,
        None,
    )
    .unwrap();
    let out = image::open(target).unwrap().into_rgba8();
    let row: Vec<u8> = (16..24).map(|x| out[(x, 8)][0]).collect();
    assert!(
        out[(20, 8)][0] - out[(19, 8)][0] > 50,
        "44 before, now {row:?}"
    );
    for (x, y, p) in out.enumerate_pixels() {
        // No halo beside the edge, and the tint stays.
        assert!((36..=229).contains(&p[0]), "{x} {p:?}");
        assert!(
            p[1].abs_diff(p[0] + 10) <= 2 && p[2].abs_diff(p[0] - 10) <= 2,
            "{x} {p:?}"
        );
        if x > 28 {
            assert!(p[0].abs_diff(pixels[(x, y)][0]) <= 5, "{x} {p:?}");
        }
    }
}

/// A picture that is out of focus, with some detail everywhere.
fn blurry(width: u32, height: u32) -> image::RgbImage {
    let sharp = image::RgbImage::from_fn(width, height, |x, y| {
        let ink = (x / 6 + y / 9) % 3 == 0;
        image::Rgb(if ink { [40, 60, 130] } else { [240, 236, 224] })
    });
    image::imageops::blur(&sharp, 1.4)
}

#[test]
fn a_sharpened_photo_reaches_the_file_exactly_as_shown() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("blurry.png");
    let before = blurry(180, 120);
    before.save(&path).unwrap();
    let (mut window, opening) =
        small_screen(vec![(path.clone(), Source::Raster(ImageFormat::Png))]);
    run(&mut window, opening);
    let task = window.update(Message::OpenSharpen);
    let replies = run(&mut window, task);
    assert!(saved(&replies), "{:?}", window.notices());

    // What the engine makes of the untouched original, once.
    let mut edits = prev_image::edit::EditStack::default();
    edits.sharpen(Some(Default::default()));
    let source = image::DynamicImage::ImageRgb8(before.clone()).into_rgba8();
    let wanted = edits.apply_pixels(180, 120, &source, std::time::Duration::ZERO);
    let written = image::open(&path).unwrap().into_rgba8();
    assert_eq!(written.dimensions(), (360, 240));
    assert!(written.as_raw() == &wanted.pixels);
    assert_eq!(output_size(&window), Some((360, 240)));

    // Another strength starts from the original again, not from the file.
    let strong = prev_image::edit::Sharpen {
        strength: prev_image::edit::Strength::Strong,
        ..Default::default()
    };
    let task = window.update(Message::Sharpen(
        crate::ui::reading::sharpen::Event::Choose(strong),
    ));
    assert!(saved(&run(&mut window, task)), "{:?}", window.notices());
    edits.sharpen(Some(strong));
    let wanted = edits.apply_pixels(180, 120, &source, std::time::Duration::ZERO);
    assert!(image::open(&path).unwrap().into_rgba8().as_raw() == &wanted.pixels);

    // Restore Original Image brings the first pixels back into the file.
    let task = window.update(Message::Edit(Edit::Sharpen(None)));
    assert!(saved(&run(&mut window, task)), "{:?}", window.notices());
    assert!(image::open(&path).unwrap().into_rgb8() == before);
}

/// Sharpening gives a small photo finer pixels. On the screen it stays as
/// large and where it was, and a crop still cuts where it is framed.
#[test]
fn sharpening_leaves_the_photo_where_it_is_on_the_screen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("blurry.png");
    for fit in [Fit::Fit, Fit::Width, Fit::Zoom(3.)] {
        blurry(180, 120).save(&path).unwrap();
        let (mut window, opening) =
            small_screen(vec![(path.clone(), Source::Raster(ImageFormat::Png))]);
        run(&mut window, opening);
        window.fit = fit;
        window.split_pane = Some(SplitImagePane::new(500., 400.));
        window.split_pane.as_mut().unwrap().fit = fit;
        let places = |w: &ImageWindow| [w.placement().unwrap(), w.split_placement().unwrap()];
        let before = places(&window);
        let task = window.update(Message::OpenSharpen);
        run(&mut window, task);
        assert_eq!(output_size(&window), Some((360, 240)));
        for (now, before) in places(&window).iter().zip(&before) {
            assert_eq!(
                (now.image, now.content),
                (before.image, before.content),
                "{fit:?}"
            );
            assert_eq!(
                now.zoom * 2.,
                before.zoom,
                "a crop counts in the finer pixels"
            );
        }
        let task = window.update(Message::Edit(Edit::Undo));
        run(&mut window, task);
        assert_eq!(places(&window), before, "{fit:?}");
    }
}

#[test]
fn compare_shows_the_unsharpened_photo_and_never_saves_it() {
    use crate::ui::reading::sharpen::Event;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("blurry.png");
    blurry(180, 120).save(&path).unwrap();
    let (mut window, opening) =
        small_screen(vec![(path.clone(), Source::Raster(ImageFormat::Png))]);
    run(&mut window, opening);
    let task = window.update(Message::OpenSharpen);
    run(&mut window, task);
    let sharpened = std::fs::read(&path).unwrap();
    assert!(window.original_shown().is_none());
    let task = window.update(Message::Sharpen(Event::Before(true)));
    // What goes to the screen to compare with.
    let mut drawing = iced_runtime::task::into_stream(task).unwrap();
    let shown = loop {
        match block_on(drawing.next()).expect("the photo as it was") {
            iced_runtime::Action::Image(iced_runtime::image::Action::Allocate(handle, _)) => {
                break handle_pixels(&handle);
            }
            iced_runtime::Action::Output(message) => {
                assert!(!matches!(message, Message::Saved(..)));
                let _ = window.update(message);
            }
            _ => {}
        }
    };
    // It is the soft one: no step in it is as steep as in the sharpened one.
    let steepest = |pixels: &[u8]| {
        (pixels.as_chunks::<4>().0.windows(2))
            .map(|p| p[0][0].abs_diff(p[1][0]))
            .max()
    };
    let file = image::load_from_memory(&sharpened).unwrap().into_rgba8();
    assert!(steepest(&shown) < steepest(file.as_raw()));
    let task = window.update(Message::Sharpen(Event::Before(false)));
    assert!(!saved(&run(&mut window, task)));
    assert_eq!(std::fs::read(&path).unwrap(), sharpened);
}

#[test]
fn rotation_keeps_zoomed_photo_point_centered_before_render_finishes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("edge.png");
    photo(&path, 800, 600, 128);
    let (mut w, opening) = small_screen(vec![(path, Source::Raster(ImageFormat::Png))]);
    run(&mut w, opening);
    let _ = w.show_centered(Some((4., (0.4, 0.35))));
    let _ = w.update(Message::Edit(Edit::RotateRight));
    let (_, (x, y)) = w.zoomed_center().unwrap();
    assert!(
        (x - 0.65).abs() < 0.001 && (y - 0.4).abs() < 0.001,
        "{x},{y}"
    );
    let _ = w.update(Message::Edit(Edit::RotateLeft));
    let (_, (x, y)) = w.zoomed_center().unwrap();
    assert!(
        (x - 0.4).abs() < 0.001 && (y - 0.35).abs() < 0.001,
        "{x},{y}"
    );
}

fn opened_png(path: &Path) -> (ImageWindow, image::RgbaImage) {
    photo(path, 300, 200, 90);
    let (mut window, opening) =
        small_screen(vec![(path.to_owned(), Source::Raster(ImageFormat::Png))]);
    run(&mut window, opening);
    (window, image::open(path).unwrap().to_rgba8())
}

/// Edits made while a full-size drawing runs are drawn together after it,
/// and closing right after them still writes every one to the file.
#[test]
fn quick_edits_share_one_later_drawing_and_all_reach_the_file() {
    use image::imageops::{flip_horizontal, flip_vertical, rotate90};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sheet.png");
    let (mut window, mut expected) = opened_png(&path);
    let mut tasks = Vec::new();
    for step in 0..10 {
        let edit = match step % 5 {
            3 => {
                expected = flip_horizontal(&expected);
                Edit::FlipHorizontal
            }
            4 => {
                expected = flip_vertical(&expected);
                Edit::FlipVertical
            }
            _ => {
                expected = rotate90(&expected);
                Edit::RotateRight
            }
        };
        tasks.push(window.update(Message::Edit(edit)));
    }
    tasks.push(window.flush());
    assert_eq!(window.save_state(), crate::saving::SaveState::Saving);
    let seen = run(&mut window, iced::Task::batch(tasks));
    let drawn = seen
        .iter()
        .filter(|message| matches!(message, Message::FullRendered(..)))
        .count();
    assert_eq!(drawn, 2, "full-size drawings for ten edits");
    assert_eq!(window.save_state(), crate::saving::SaveState::Saved);
    assert!(image::open(&path).unwrap().to_rgba8() == expected);
}

#[test]
fn edits_waiting_for_a_drawing_that_stopped_still_reach_the_file() {
    use image::imageops::{flip_horizontal, rotate90};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sheet.png");
    let (mut window, original) = opened_png(&path);
    let _never_arrives = window.update(Message::Edit(Edit::RotateRight));
    let drawing = window.shown().unwrap().editor.as_ref().unwrap().generation;
    let _ = window.update(Message::Edit(Edit::FlipHorizontal));
    let next = window.update(Message::Saved(0, drawing, Err("stopped".into())));
    let closing = window.flush();
    run(&mut window, iced::Task::batch([next, closing]));
    assert_eq!(window.save_state(), crate::saving::SaveState::Saved);
    let expected = flip_horizontal(&rotate90(&original));
    assert!(image::open(&path).unwrap().to_rgba8() == expected);
}

#[test]
fn a_finished_jpeg_thumbnail_does_not_turn_twice_while_the_upload_is_pending() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wide.jpg");
    photo(&path, 1800, 900, 100);
    let (mut window, opening) = small_screen(vec![(path, Source::Raster(ImageFormat::Jpeg))]);
    run(&mut window, opening);
    let shown = window.shown_mut(0).unwrap();
    shown.reduced = None;
    shown.levels.clear();
    let task = window.update(Message::Edit(Edit::RotateRight));
    let mut stream = iced_runtime::task::into_stream(task).unwrap();
    while let Some(action) = block_on(stream.next()) {
        if let iced_runtime::Action::Output(msg @ Message::FullRendered(..)) = action {
            let _upload = window.update(msg);
            let Handle::Rgba { width, height, .. } = window.display_handle().unwrap() else {
                panic!()
            };
            // The canvas is still applying a quarter turn, so its source must be landscape.
            assert!(width > height, "{width} by {height}");
            return;
        }
    }
    panic!("no full render");
}

#[test]
fn photo_turn_shows_the_rotated_pixels_while_the_save_is_pending() {
    use iced::advanced::renderer::Headless;
    use iced_runtime::user_interface::{Cache, UserInterface};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("halves.png");
    image::RgbImage::from_fn(400, 200, |x, _| {
        image::Rgb([if x < 200 { 30u8 } else { 190 }; 3])
    })
    .save(&path)
    .unwrap();
    let (mut window, opening) = small_screen(vec![(path, Source::Raster(ImageFormat::Png))]);
    run(&mut window, opening);
    let _pending = window.update(Message::Edit(Edit::RotateRight));
    let mut renderer = block_on(iced::Renderer::new(
        crate::ui::font::TEXT,
        iced::Pixels(14.),
        Some("tiny-skia"),
    ))
    .unwrap();
    let mut ui = UserInterface::build(
        window.comparison_canvas(),
        iced::Size::new(1000., 700.),
        Cache::default(),
        &mut renderer,
    );
    ui.draw(
        &mut renderer,
        &iced::Theme::Light,
        &Default::default(),
        iced::mouse::Cursor::Unavailable,
    );
    let pixels = renderer.screenshot(iced::Size::new(2000, 1400), 2., iced::Color::WHITE);
    let sample = |y: usize| pixels[(y * 2000 + 1000) * 4];
    assert_eq!((sample(420), sample(980)), (30, 190));
}

#[test]
fn compare_redraws_after_zoom_and_keeps_the_small_picture_until_then() {
    use crate::ui::reading::sharpen::Event;
    use iced::advanced::{image::Renderer as _, renderer::Headless};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("compare.png");
    blurry(180, 120).save(&path).unwrap();
    let (mut window, opening) = small_screen(vec![(path, Source::Raster(ImageFormat::Png))]);
    run(&mut window, opening);
    let task = window.update(Message::OpenSharpen);
    run(&mut window, task);
    let renderer = block_on(iced::Renderer::new(
        crate::ui::font::TEXT,
        iced::Pixels(14.),
        Some("tiny-skia"),
    ))
    .unwrap();
    let deliver = |window: &mut ImageWindow, task| {
        let mut stream = iced_runtime::task::into_stream(task).expect("image requested");
        while let Some(action) = block_on(stream.next()) {
            match action {
                iced_runtime::Action::Image(iced_runtime::image::Action::Allocate(
                    handle,
                    reply,
                )) => {
                    let _ = reply.send(renderer.load_image(&handle));
                }
                iced_runtime::Action::Output(message) => {
                    let _ = window.update(message);
                }
                _ => {}
            }
        }
    };
    window.fit = Fit::Zoom(0.125);
    let task = window.update(Message::Sharpen(Event::Before(true)));
    deliver(&mut window, task);
    let pixels = |w: &ImageWindow| handle_pixels(w.original_shown().unwrap()).len();
    let small = pixels(&window);
    window.fit = Fit::Zoom(3.);
    let task = window.schedule();
    assert_eq!(pixels(&window), small);
    deliver(&mut window, task);
    assert!(pixels(&window) > small);
    assert_eq!(pixels(&window), 180 * 120 * 4);
}
