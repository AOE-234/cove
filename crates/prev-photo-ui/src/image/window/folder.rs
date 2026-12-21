//! Asynchronous discovery of sibling images in a photo's parent folder,
//! ordered the way macOS Finder sorts names (`IMG_2` before `IMG_10`).

use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use prev_image::ImageFormat;

use super::Source;

/// Stop scanning very large directories so we never stall or present a
/// misleading partial order as the full folder.
pub const MAX_FOLDER_ENTRIES: usize = 20_000;

/// Maps an image filename extension to its viewer [`Source`] without reading
/// file contents. Matches `filetype::EXTENSIONS` for images and SVGs.
pub fn image_source_by_extension(path: &Path) -> Option<Source> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "png" => Some(Source::Raster(ImageFormat::Png)),
        "jpg" | "jpeg" | "jpe" | "jfif" => Some(Source::Raster(ImageFormat::Jpeg)),
        "gif" => Some(Source::Raster(ImageFormat::Gif)),
        "webp" => Some(Source::Raster(ImageFormat::WebP)),
        "avif" => Some(Source::Raster(ImageFormat::Avif)),
        "heic" | "heif" => Some(Source::Raster(ImageFormat::Heif)),
        "bmp" => Some(Source::Raster(ImageFormat::Bmp)),
        "ico" => Some(Source::Raster(ImageFormat::Ico)),
        "tif" | "tiff" => Some(Source::Raster(ImageFormat::Tiff)),
        "jp2" => Some(Source::Raster(ImageFormat::Jpeg2000)),
        "svg" | "svgz" => Some(Source::Svg),
        "3fr" | "arw" | "cr2" | "cr3" | "crw" | "dcr" | "dng" | "erf" | "iiq" | "kdc" | "mef"
        | "mos" | "mrw" | "nef" | "nrw" | "orf" | "pef" | "raf" | "rw2" | "rwl" | "sr2" | "srf"
        | "srw" | "x3f" => Some(Source::Raster(ImageFormat::Raw)),
        _ => None,
    }
}

fn is_hidden(entry: &std::fs::DirEntry) -> bool {
    if entry.file_name().to_string_lossy().starts_with('.') {
        return true;
    }
    {
        use std::os::macos::fs::MetadataExt;
        const UF_HIDDEN: u32 = 0x8000;
        if let Ok(meta) = std::fs::symlink_metadata(entry.path())
            && (meta.st_flags() & UF_HIDDEN) != 0
        {
            return true;
        }
    }
    false
}

/// Compares two filenames using Finder's natural name order
/// (`NSString.localizedStandardCompare` on macOS, numeric-aware fallback
/// elsewhere) with a deterministic raw filename tie-breaker.
pub fn compare_names(a: &str, b: &str) -> Ordering {
    {
        use objc2_foundation::{NSComparisonResult, NSString};
        let left = NSString::from_str(a);
        let right = NSString::from_str(b);
        match left.localizedStandardCompare(&right) {
            NSComparisonResult::Ascending => Ordering::Less,
            NSComparisonResult::Descending => Ordering::Greater,
            NSComparisonResult::Same => a.cmp(b),
        }
    }
}

#[cfg(test)]
fn natural_compare_fallback(a: &str, b: &str) -> Ordering {
    let mut ai = a.chars().peekable();
    let mut bi = b.chars().peekable();
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(ac), Some(bc)) if ac.is_ascii_digit() && bc.is_ascii_digit() => {
                let mut an = String::new();
                while let Some(&c) = ai.peek() {
                    if c.is_ascii_digit() {
                        an.push(c);
                        ai.next();
                    } else {
                        break;
                    }
                }
                let mut bn = String::new();
                while let Some(&c) = bi.peek() {
                    if c.is_ascii_digit() {
                        bn.push(c);
                        bi.next();
                    } else {
                        break;
                    }
                }
                let at = an.trim_start_matches('0');
                let bt = bn.trim_start_matches('0');
                let ord = at
                    .len()
                    .cmp(&bt.len())
                    .then_with(|| at.cmp(bt))
                    .then_with(|| an.len().cmp(&bn.len()));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(ac), Some(bc)) => {
                ai.next();
                bi.next();
                let ord = ac
                    .to_lowercase()
                    .cmp(bc.to_lowercase())
                    .then_with(|| ac.cmp(&bc));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

fn filename_key(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Lists immediate non-hidden image files in `opened_path`'s parent directory
/// in Finder name order, always keeping `opened_path` in its sorted position.
/// Returns `None` if the directory cannot be read, exceeds
/// [`MAX_FOLDER_ENTRIES`], or has no other images.
pub fn discover_siblings(
    opened_path: &Path,
    opened_source: Source,
) -> Option<Vec<(PathBuf, Source)>> {
    let dir = opened_path.parent()?;
    let read_dir = std::fs::read_dir(dir).ok()?;
    let opened_identity = prev_store::atomic::FileIdentity::of_path(opened_path).ok();
    let opened_canonical = std::fs::canonicalize(opened_path).ok();
    let mut entries = Vec::new();
    let mut seen_count = 0usize;
    let mut found_opened = false;

    for entry in read_dir {
        seen_count += 1;
        if seen_count > MAX_FOLDER_ENTRIES {
            return None;
        }
        let Ok(entry) = entry else {
            continue;
        };
        let path = entry.path();
        let is_opened = path == opened_path
            || opened_canonical
                .as_deref()
                .is_some_and(|canon| std::fs::canonicalize(&path).ok().as_deref() == Some(canon))
            || opened_identity.as_ref().is_some_and(|id| {
                prev_store::atomic::FileIdentity::of_path(&path)
                    .ok()
                    .as_ref()
                    == Some(id)
            });
        if is_opened {
            if !found_opened {
                found_opened = true;
                entries.push((opened_path.to_path_buf(), opened_source));
            }
            continue;
        }
        if is_hidden(&entry) {
            continue;
        }
        // Only regular files: skip directories, packages, and unrequested symlinks.
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_file() {
            continue;
        }
        let Some(source) = image_source_by_extension(&path) else {
            continue;
        };
        entries.push((path, source));
    }

    if !found_opened {
        entries.push((opened_path.to_path_buf(), opened_source));
    }
    if entries.len() <= 1 {
        return None;
    }

    entries.sort_by(|(a, _), (b, _)| {
        let an = filename_key(a);
        let bn = filename_key(b);
        compare_names(&an, &bn).then_with(|| a.cmp(b))
    });
    Some(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order_puts_img_2_before_img_10() {
        let dir = tempfile::tempdir().unwrap();
        let names = [
            "IMG_10.jpg",
            "IMG_2.jpg",
            "IMG_1.png",
            "notes.pdf",
            ".hidden.jpg",
            "README.md",
        ];
        for name in names {
            std::fs::write(dir.path().join(name), b"stub").unwrap();
        }
        std::fs::create_dir(dir.path().join("subdir.jpg")).unwrap();
        std::os::unix::fs::symlink(
            dir.path().join("IMG_1.png"),
            dir.path().join("IMG_0_link.png"),
        )
        .unwrap();

        let opened = dir.path().join("IMG_2.jpg");
        let found = discover_siblings(&opened, Source::Raster(ImageFormat::Jpeg)).unwrap();
        let ordered: Vec<_> = found
            .iter()
            .map(|(p, _)| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(ordered, vec!["IMG_1.png", "IMG_2.jpg", "IMG_10.jpg"]);
    }

    #[test]
    fn single_image_folder_returns_none() {
        let dir = tempfile::tempdir().unwrap();
        let only = dir.path().join("solo.png");
        std::fs::write(&only, b"stub").unwrap();
        std::fs::write(dir.path().join("doc.pdf"), b"stub").unwrap();
        assert!(discover_siblings(&only, Source::Raster(ImageFormat::Png)).is_none());
    }

    #[test]
    fn fallback_natural_compare_matches_finder_numeric_order() {
        assert_eq!(
            natural_compare_fallback("IMG_2.jpg", "IMG_10.jpg"),
            Ordering::Less
        );
        assert_eq!(
            natural_compare_fallback("photo_02.png", "photo_10.png"),
            Ordering::Less
        );
        assert_eq!(
            natural_compare_fallback("apple.png", "Banana.png"),
            Ordering::Less
        );
    }

    fn write_png(path: &Path, width: u32, height: u32, color: [u8; 4]) {
        let img = ::image::RgbaImage::from_pixel(width, height, ::image::Rgba(color));
        img.save(path).unwrap();
    }

    fn drain_window(
        window: &mut super::super::ImageWindow,
        first: iced::Task<super::super::Message>,
    ) {
        use iced::futures::StreamExt;
        use iced::futures::executor::block_on;
        let mut queue = std::collections::VecDeque::new();
        queue.push_back(first);
        while let Some(task) = queue.pop_front() {
            let Some(mut stream) = iced_runtime::task::into_stream(task) else {
                continue;
            };
            while let Some(action) = block_on(stream.next()) {
                if let iced_runtime::Action::Output(msg) = action {
                    queue.push_back(window.update(msg));
                }
            }
        }
    }

    fn open_folder(path: &Path) -> super::super::ImageWindow {
        let (mut window, open_task) = super::super::ImageWindow::open(vec![(
            path.to_path_buf(),
            Source::Raster(ImageFormat::Png),
        )]);
        let discover = window.discover_folder();
        drain_window(&mut window, iced::Task::batch([open_task, discover]));
        window
    }

    #[test]
    fn single_photo_folder_browsing_keeps_filmstrip_hidden_and_steps_in_finder_order() {
        use iced::keyboard::{Key, Modifiers, key::Named};

        let dir = tempfile::tempdir().unwrap();
        let p1 = dir.path().join("IMG_1.png");
        let p2 = dir.path().join("IMG_2.png");
        let p10 = dir.path().join("IMG_10.png");
        write_png(&p1, 80, 60, [200, 40, 40, 255]);
        write_png(&p2, 90, 60, [40, 200, 40, 255]);
        write_png(&p10, 100, 60, [40, 40, 200, 255]);

        let mut window = open_folder(&p2);

        assert!(window.folder_browsing());
        assert!(
            !window.sidebar_shown(),
            "single-photo folder browse keeps filmstrip closed"
        );
        assert_eq!(window.current_path(), p2);
        // Only the opened photo is visited initially.
        assert_eq!(window.opened_paths().count(), 1);

        // ArrowRight steps IMG_2 -> IMG_10 (Finder numeric order, not lexicographic).
        let step_right = window
            .key(&Key::Named(Named::ArrowRight), Modifiers::empty())
            .unwrap();
        drain_window(&mut window, step_right);
        assert_eq!(window.current_path(), p10);
        assert_eq!(window.shown_image().unwrap().width, 100);

        // At the end, ArrowRight stops instead of wrapping around.
        let at_end = window
            .key(&Key::Named(Named::ArrowRight), Modifiers::empty())
            .unwrap();
        drain_window(&mut window, at_end);
        assert_eq!(window.current_path(), p10);

        // Home jumps cleanly to IMG_1.
        let home = window
            .key(&Key::Named(Named::Home), Modifiers::empty())
            .unwrap();
        drain_window(&mut window, home);
        assert_eq!(window.current_path(), p1);
        assert_eq!(window.shown_image().unwrap().width, 80);
    }

    #[test]
    fn filmstrip_steps_keep_the_tool_without_marking_clean_photos_as_edited() {
        use crate::shortcuts::{Action, ToolKey};
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("1.png");
        let b = dir.path().join("2.png");
        for path in [&a, &b] {
            write_png(path, 100, 60, [90, 100, 120, 255]);
        }
        let mut window = open_folder(&a);
        for action in [Action::Pointer(true), Action::Tool(ToolKey::Pen)] {
            let task = window.shortcut(action).unwrap();
            drain_window(&mut window, task);
            for (direction, path) in [(1, &b), (-1, &a)] {
                let step = window.step_photo(direction);
                drain_window(&mut window, step);
                assert_eq!(window.current_path(), path);
                assert_eq!(window.hand_active(), action == Action::Pointer(true));
                if let Action::Tool(tool) = action {
                    let (_, viewer, _) = window.agent_markup().unwrap();
                    assert_eq!(viewer.unwrap().active_markup_tool(), Some(tool));
                }
                assert!(!window.has_unexported_markup());
            }
        }
    }

    #[test]
    fn a_command_bound_to_a_prefetched_thumbnail_never_rotates_its_replacement() {
        use super::super::{Edit, Message};
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("First.png");
        let b = dir.path().join("Second.png");
        write_png(&a, 80, 60, [20, 40, 200, 255]);
        write_png(&b, 90, 60, [200, 40, 20, 255]);
        let mut window = open_folder(&a);
        let index = window.index_of(&b).unwrap();
        assert!(window.item_decoded(index));
        assert!(!window.opened_paths().any(|path| path == b));
        let fresh = dir.path().join("Replacement.png");
        write_png(&fresh, 45, 18, [30, 150, 60, 255]);
        let expected = std::fs::read(&fresh).unwrap();
        std::fs::rename(fresh, &b).unwrap();
        let edit = window.update(Message::FilmstripEdit(index, Edit::RotateLeft));
        drain_window(&mut window, edit);
        assert!(window.notice_iter().any(|s| s.contains("photo changed")));
        assert_eq!(window.current_path(), a);
        let open = window.update(Message::Select(index));
        drain_window(&mut window, open);
        let shown = window.shown_image().unwrap();
        assert_eq!((shown.width, shown.height), (45, 18));
        let flush = window.flush();
        drain_window(&mut window, flush);
        assert_eq!(std::fs::read(&b).unwrap(), expected);
    }

    #[test]
    fn rotate_during_gif_preparation_reports_the_animation_without_editing() {
        use super::super::{Edit, ImageWindow, Message};
        use crate::shortcuts::Action;
        use ::image::{Frame, Rgba, RgbaImage, codecs::gif::GifEncoder};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("animation.gif");
        let mut bytes = Vec::new();
        let frames =
            [0, 255].map(|red| Frame::new(RgbaImage::from_pixel(4, 2, Rgba([red, 0, 0, 255]))));
        GifEncoder::new(&mut bytes).encode_frames(frames).unwrap();
        std::fs::write(&path, &bytes).unwrap();
        let (mut window, opening) =
            ImageWindow::open(vec![(path.clone(), Source::Raster(ImageFormat::Gif))]);
        assert!(window.can_rotate_or_flip());
        let rotate = window.update(Message::Edit(Edit::RotateRight));
        assert_eq!(window.pending_edits.len(), 1);
        assert!(window.notice.is_none());

        drain_window(&mut window, iced::Task::batch([opening, rotate]));
        assert_eq!(window.shown().unwrap().image.frames.len(), 2);
        assert!(window.pending_edits.is_empty());
        let expected = Some(crate::fl!("image-cannot-edit"));
        assert_eq!(window.notice.take(), expected);
        let rotate = window.shortcut(Action::RotateRight).unwrap();
        drain_window(&mut window, rotate);
        assert_eq!(window.notice, expected);
        assert!(window.shown().unwrap().editor.is_none());
        assert!(!window.has_unsaved_pixel_edits());
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }

    #[test]
    fn rotate_during_open_turns_only_the_opening_photo_once() {
        check_loading_edit(false);
    }

    #[test]
    fn batched_clicks_select_the_thumbnail_then_rotate_only_that_photo() {
        check_batched_clicks(1, 232.0);
    }

    #[test]
    fn batched_clicks_queue_one_turn_for_a_still_loading_thumbnail() {
        check_batched_clicks(2, 320.0);
    }

    fn check_batched_clicks(target: usize, thumbnail_y: f32) {
        use super::super::{Edit, Message};
        use crate::ui::reading::document as bar;
        use ::image::{Rgba, RgbaImage, imageops};
        use iced::advanced::{clipboard, renderer::Headless};
        use iced::{Event, Point, Size, mouse};
        use iced_runtime::user_interface::{Cache, UserInterface};

        let dir = tempfile::tempdir().unwrap();
        let paths = ["00 Prior.png", "01 Next.png", "02 Last.png"].map(|n| dir.path().join(n));
        let originals = [20, 80, 140]
            .map(|blue| RgbaImage::from_fn(90, 60, |x, y| Rgba([x as u8, y as u8, blue, 255])));
        for (image, path) in originals.iter().zip(&paths) {
            image.save(path).unwrap();
        }
        let before = paths.each_ref().map(|path| std::fs::read(path).unwrap());
        let mut window = open_folder(&paths[0]);
        let show = window.update(Message::ToggleSidebar);
        drain_window(&mut window, show);
        let index = window.index_of(&paths[target]).unwrap();
        assert_eq!(window.item_decoded(index), target == 1);

        // One idle cycle at the walkthrough's window size. AppKit reports the
        // position again just before each mouse down and up.
        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            crate::ui::font::TEXT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .unwrap();
        let size = Size::new(900.0, 700.0);
        let mut ui = UserInterface::build(
            window.view_with(None, None, size.width),
            size,
            Cache::default(),
            &mut renderer,
        );
        let mut batch = iced_winit::input::Batch::default();
        // Rotate Right sits just before Markup, Share and More.
        let rotate = Point::new(size.width - bar::END - 3.5 * bar::PITCH, bar::HEIGHT / 2.);
        for position in [Point::new(62.0, thumbnail_y), rotate] {
            let cursor = mouse::Cursor::Available(position);
            for event in [
                mouse::Event::ButtonPressed(mouse::Button::Left),
                mouse::Event::ButtonReleased(mouse::Button::Left),
            ] {
                batch.push(Event::Mouse(mouse::Event::CursorMoved { position }), cursor);
                batch.push(Event::Mouse(event), cursor);
            }
        }
        let mut messages = Vec::new();
        let (_, statuses) = batch.update(
            &mut ui,
            mouse::Cursor::Available(rotate),
            &mut renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        drop(ui);
        assert_eq!(statuses.len(), 8);
        let commands: Vec<_> = messages
            .iter()
            .filter_map(|message| match message {
                Message::SidebarPressed(i) => Some(format!("select {i}")),
                Message::Edit(edit) => Some(format!("{edit:?}")),
                _ => None,
            })
            .collect();
        // Deliver both clicks before the next decode can finish.
        let mut tasks: Vec<_> = messages.into_iter().map(|m| window.update(m)).collect();
        let queued = window.pending_edits.len();
        tasks.push(window.flush());
        drain_window(&mut window, iced::Task::batch(tasks));
        let selected = window.current_path().to_path_buf();
        drop(window);

        let saved = paths
            .each_ref()
            .map(|path| ::image::open(path).unwrap().to_rgba8());
        let changed = (0..3)
            .filter(|&i| std::fs::read(&paths[i]).unwrap() != before[i])
            .collect::<Vec<_>>();
        assert_eq!(
            commands,
            [
                format!("select {index}"),
                format!("{:?}", Edit::RotateRight)
            ],
            "selected {selected:?}, changed {changed:?}, prior turned 180 degrees = {}",
            saved[0] == imageops::rotate180(&originals[0])
        );
        assert_eq!(queued, usize::from(target == 2));
        assert_eq!(selected, paths[target]);
        assert_eq!(changed, [target]);
        assert_eq!(saved[target], imageops::rotate90(&originals[target]));
    }

    #[test]
    fn flip_during_selection_follows_the_photo_even_after_moving_away() {
        check_loading_edit(true);
    }

    fn check_loading_edit(move_away: bool) {
        use super::super::{Edit, ImageWindow, ItemState, Message};
        use ::image::{Rgba, RgbaImage, imageops};

        let dir = tempfile::tempdir().unwrap();
        let paths = ["1.png", "2.png", "3.png"].map(|name| dir.path().join(name));
        let target = if move_away { 2 } else { 0 };
        let original = RgbaImage::from_fn(8, 5, |x, y| Rgba([x as u8 * 20, y as u8 * 30, 90, 255]));
        for path in &paths {
            write_png(path, 12, 9, [30, 60, 90, 255]);
        }
        original.save(&paths[target]).unwrap();
        let before = paths.each_ref().map(|path| std::fs::read(path).unwrap());
        let (mut window, opened) =
            ImageWindow::open(vec![(paths[0].clone(), Source::Raster(ImageFormat::Png))]);
        let discover = window.discover_folder();
        let opening = iced::Task::batch([opened, discover]);
        // Hold back the actual decode response, independent of decoder speed.
        let (loading, edit, expected) = if move_away {
            drain_window(&mut window, opening);
            let index = window.index_of(&paths[target]).unwrap();
            let select = window.update(Message::Select(index));
            (
                select,
                Edit::FlipHorizontal,
                imageops::flip_horizontal(&original),
            )
        } else {
            (opening, Edit::RotateRight, imageops::rotate90(&original))
        };
        let index = window.current;
        assert_eq!(window.current_path(), paths[target]);
        assert!(matches!(window.items[index].state, ItemState::Loading));
        let pressed = window.update(Message::Edit(edit));
        let step = if move_away {
            window.update(Message::Select(0))
        } else {
            iced::Task::none()
        };
        let flush = window.flush();
        drain_window(
            &mut window,
            iced::Task::batch([loading, pressed, step, flush]),
        );
        assert_eq!(window.current_path(), paths[0]);
        let frame = window
            .item_shown(index)
            .and_then(|shown| shown.current_frame());
        drop(window);

        let saved = ::image::open(&paths[target]).unwrap().to_rgba8();
        assert_eq!(saved, expected, "{edit:?} must reach the saved file once");
        let frame = frame.expect("keep the edited photo even after moving away");
        assert_eq!((frame.width, frame.height), expected.dimensions());
        assert_eq!(frame.pixels, *expected.as_raw());
        for (i, path) in paths.iter().enumerate() {
            if i != target {
                assert_eq!(std::fs::read(path).unwrap(), before[i], "{path:?}");
            }
        }
    }

    #[test]
    fn rotating_then_flipping_in_folder_preserves_edit_for_intended_photo_only() {
        use iced::keyboard::{Key, Modifiers, key::Named};

        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("IMG_1.png");
        let b = dir.path().join("IMG_2.png");
        write_png(&a, 120, 60, [200, 50, 50, 255]);
        write_png(&b, 80, 60, [50, 50, 200, 255]);
        let b_before = std::fs::read(&b).unwrap();

        let mut window = open_folder(&a);

        let rotate = window.update(super::super::Message::Edit(super::super::Edit::RotateRight));
        let flip = window
            .key(&Key::Named(Named::ArrowRight), Modifiers::empty())
            .unwrap();
        let flush = window.flush();
        drain_window(&mut window, iced::Task::batch([rotate, flip, flush]));

        assert_eq!(window.current_path(), b);
        assert_eq!(::image::image_dimensions(&a).unwrap(), (60, 120));
        assert_eq!(std::fs::read(&b).unwrap(), b_before);
    }
}
