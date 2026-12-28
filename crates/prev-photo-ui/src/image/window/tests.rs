use super::*;
use prev_image::metadata::{ColorSpace, FlashMode, Label, Value};
use prev_pdf::text::{TextChar, TextLayout, TextLine};

pub(super) const PNG: Source = Source::Raster(prev_image::ImageFormat::Png);

pub(super) fn write_png(
    dir: &tempfile::TempDir,
    name: &str,
    w: u32,
    h: u32,
    rgba: [u8; 4],
) -> PathBuf {
    let path = dir.path().join(name);
    image::RgbaImage::from_pixel(w, h, image::Rgba(rgba))
        .save(&path)
        .unwrap();
    path
}

pub(super) fn load_item(win: &mut ImageWindow, index: usize) {
    let path = win.items[index].path.clone();
    let source = win.items[index].source;
    let _ = win.update(Message::Loaded(
        index,
        win.items[index].load,
        load(&path, source),
    ));
}

pub(super) fn open_loaded(entries: Vec<(PathBuf, Source)>) -> ImageWindow {
    let count = entries.len();
    let (mut win, _) = ImageWindow::open(entries);
    for index in 0..count {
        load_item(&mut win, index);
    }
    win
}

#[test]
fn the_photo_chosen_does_not_wait_for_one_read_ahead() {
    let dir = tempfile::tempdir().unwrap();
    let entries = (0..6)
        .map(|n| (write_png(&dir, &format!("{n}.png"), 8, 8, [9; 4]), PNG))
        .collect();
    let (mut win, _) = ImageWindow::open(entries);
    load_item(&mut win, 0);
    for item in &mut win.items[1..] {
        item.state = ItemState::Waiting;
    }
    win.items[1].state = ItemState::Loading;
    let loading = |win: &ImageWindow| -> Vec<usize> {
        (0..win.items.len())
            .filter(|&index| matches!(win.items[index].state, ItemState::Loading))
            .collect()
    };
    let _ = win.load_next();
    assert_eq!(loading(&win), [1]);
    let _ = win.update(Message::Select(4));
    assert_eq!(loading(&win), [1, 4]);
    // Going on quickly never starts a third.
    let _ = win.update(Message::Select(3));
    assert_eq!(loading(&win), [1, 4]);
    load_item(&mut win, 4);
    assert_eq!(loading(&win), [1, 3]);
}

#[test]
fn words_camera_values() {
    assert_eq!(meta_label(Label::ExposureTime), "Exposure time");
    assert_eq!(meta_value(&Value::Seconds("1/200".into())), "1/200 s");
    assert_eq!(meta_value(&Value::Orientation(6)), "Rotated 90° clockwise");
    assert_eq!(meta_value(&Value::Orientation(9)), "Unknown (9)");
    let flash = |fired, mode, red_eye| {
        meta_value(&Value::Flash {
            fired,
            mode,
            red_eye,
        })
    };
    assert_eq!(flash(true, FlashMode::Auto, false), "Fired, auto");
    assert_eq!(flash(false, FlashMode::Unknown, false), "Did not fire");
    assert_eq!(
        flash(true, FlashMode::On, true),
        "Fired, forced on, red-eye reduction"
    );
    assert_eq!(meta_value(&Value::ColorSpace(ColorSpace::Srgb)), "sRGB");
    assert_eq!(
        meta_value(&Value::ColorSpace(ColorSpace::Other(7))),
        "Other (7)"
    );
}

#[test]
fn photo_sharpen_is_undoable_and_leaves_the_color_controls_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_png(&dir, "test.png", 8, 8, [150, 160, 170, 255]);
    let mut win = open_loaded(vec![(path, PNG)]);
    let _ = win.update(Message::OpenSharpen);
    assert!(win.is_sharpened() && win.sharpen_view().is_some());
    assert_eq!(win.color, ColorAdjust::default());
    assert!(!win.item_matches_clean_disk_file(0));
    let _ = win.update(Message::Edit(Edit::Undo));
    assert!(!win.is_sharpened() && !win.edited());
    assert!(win.item_matches_clean_disk_file(0));
    let stack = |win: &ImageWindow| win.shown().unwrap().editor.as_ref().unwrap().stack.clone();
    assert!(stack(&win).is_empty());
    let _ = win.update(Message::Edit(Edit::Redo));
    assert!(win.is_sharpened());

    // Opening the panel again shows the choice made and changes nothing.
    let _ = win.update(Message::CloseOverflow);
    assert!(win.sharpen_view().is_none());
    let before = stack(&win).operations().to_vec();
    let _ = win.update(Message::OpenSharpen);
    assert!(win.sharpen_view().is_some());
    assert_eq!(stack(&win).operations(), before);
}

#[test]
fn a_photo_save_failure_does_not_follow_the_selection_or_clear_on_a_neighbors_save() {
    let dir = tempfile::tempdir().unwrap();
    let paths = ["first.png", "second.png"].map(|name| write_png(&dir, name, 40, 20, [0, 0, 0, 0]));
    let mut window = open_loaded(paths.into_iter().map(|p| (p, PNG)).collect());
    let _ = window.update(Message::Edit(Edit::RotateRight));
    let _ = window.update(Message::Saved(0, 1, Err("locked".into())));
    let _ = window.select(1);
    assert!(window.can_live_reload_current());
    assert!(window.item_clean_under_markup(1));
    let _ = window.update(Message::Saved(1, 1, Ok(())));
    assert_eq!(window.save_state(), crate::saving::SaveState::Failed);
}

#[test]
fn trash_refuses_a_replacement_after_the_photo_was_checked() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("photo.png");
    std::fs::write(&path, b"first").unwrap();
    let identity = prev_store::atomic::FileIdentity::of_path(&path).unwrap();
    prev_store::atomic::write(&path, b"replacement").unwrap();
    assert!(trash_file(&path, Some(&identity)).is_err());
    assert!(trash_file(&path, None).is_err());
    assert_eq!(std::fs::read(path).unwrap(), b"replacement");
}

#[test]
fn next_and_previous_fit_the_destination_after_zooming_and_scrolling() {
    let dir = tempfile::tempdir().unwrap();
    let a = write_png(&dir, "a.png", 300, 600, [255; 4]);
    let b = write_png(&dir, "b.png", 600, 300, [100; 4]);
    let mut win = open_loaded(vec![(a.clone(), PNG), (b.clone(), PNG)]);
    for (step, path) in [(1, b), (-1, a)] {
        let _ = win.restore_session_view(4., 200., 300.);
        let _ = win.update(Message::Canvas(CanvasEvent::ViewChanged {
            x: 200.,
            y: 300.,
            width: 348.,
            height: 348.,
        }));
        let _ = win.step_photo(step);
        assert_eq!(win.current_path(), path);
        assert_eq!(win.zoom(), 0.5);
        assert_eq!(win.view_rect(), (0., 0., 348., 348.));
    }
}

#[path = "covered_tests.rs"]
mod covered_tests;

#[test]
fn photo_trash_respects_safety_guards() {
    let dir = tempfile::tempdir().unwrap();
    let p1 = write_png(&dir, "cove-unit-a.png", 4, 4, [255, 0, 0, 255]);
    let p2 = write_png(&dir, "cove-unit-b.png", 4, 4, [0, 255, 0, 255]);
    let (mut win, _) = ImageWindow::open(vec![(p1, PNG), (p2.clone(), PNG)]);
    let _ = win.select(1);
    assert_eq!(win.current_path(), p2);

    // 1. Unloaded photo MUST refuse Trash (never act on previous last_shown frame).
    let _ = win.update(Message::TrashCurrent);
    assert!(p2.exists(), "unloaded photo must not be trashed");
    assert_eq!(win.order.len(), 2);

    // Decode p2 cleanly so it is live on screen with verified disk revision.
    load_item(&mut win, 1);
    assert!(win.item_matches_clean_disk_file(1));

    // 2. Unsaved metadata caption (even with Inspector panel closed!) MUST block Trash & file URL.
    win.panel = None;
    win.inspector = Some(Inspector {
        index: 1,
        details: Details::default(),
        writable_xmp: true,
        versions: Vec::new(),
        keywords: String::new(),
        description: "Unsaved student caption".into(),
        saving: None,
        save_failed: false,
    });
    assert!(!win.item_matches_clean_disk_file(1));
    let _ = win.update(Message::TrashCurrent);
    assert!(p2.exists(), "a caption must block Trash");
    win.inspector = None;

    // 3. Unexported GIF rotation (unwritable format) MUST block Trash & file URL.
    let gif_path = write_png(&dir, "cove-unit.gif", 4, 4, [20, 40, 60, 255]);
    let mut gif_win = open_loaded(vec![(
        gif_path.clone(),
        Source::Raster(prev_image::ImageFormat::Gif),
    )]);
    assert!(gif_win.item_matches_clean_disk_file(0));
    let _ = gif_win.update(Message::Edit(Edit::RotateRight));
    assert!(
        !gif_win.item_matches_clean_disk_file(0),
        "GIF rotation must block Trash and file-url copy"
    );
    let _ = gif_win.update(Message::TrashCurrent);
    assert!(gif_path.exists(), "unexported GIF edit must not be trashed");

    // 3b. Exporting that rotated GIF to a separate PNG still leaves the
    // original GIF unrotated on disk — Copy Image, Title Drag, and Trash
    // must still refuse to hand off or delete the mismatched original.
    let generation = gif_win
        .item_shown(0)
        .and_then(|s| s.editor.as_ref())
        .map(|e| e.generation);
    let exported_png = dir.path().join("cove-unit-exported.png");
    gif_win.exported(0, generation, Ok(exported_png));
    assert!(
        !gif_win.item_matches_clean_disk_file(0),
        "GIF exported to another path must still NOT match the original disk file"
    );
    let _ = gif_win.update(Message::TrashCurrent);
    assert!(
        gif_path.exists(),
        "original GIF must not be trashed while edited pixels are shown"
    );

    // 4. External file replacement MUST block Trash & file URL copy.
    let replacement = write_png(&dir, "cove-unit-b-replacement.png", 4, 4, [0, 0, 255, 255]);
    std::fs::rename(&replacement, &p2).unwrap();
    assert!(
        !win.item_matches_clean_disk_file(1),
        "replaced file must fail clean-disk check"
    );
    let _ = win.update(Message::TrashCurrent);
    assert!(p2.exists(), "replaced file must never be trashed");

    // The test Trash receives only the rechecked file.
    {
        load_item(&mut win, 1);
        assert!(win.item_matches_clean_disk_file(1));
        let _ = win.update(Message::TrashCurrent);
        assert!(!p2.exists(), "clean photo must move to Trash");
        assert_eq!(win.order.len(), 1);
        assert_eq!(win.current, 0);
        assert!(!win.has_multiple());
        let exact_trashed = win
            .last_trashed_path
            .take()
            .expect("the test Trash must return the moved file");
        assert!(exact_trashed.exists(), "file must exist in Trash");
        std::fs::remove_file(&exact_trashed).unwrap();
    }
}

/// A picture moved to Trash and put back at its old
/// path is no longer this tab's, so opening it again opens it afresh
/// instead of selecting the gone item.
#[test]
fn a_picture_put_back_from_trash_is_no_longer_claimed_by_its_old_tab() {
    let dir = tempfile::tempdir().unwrap();
    let gone = write_png(&dir, "Gone.png", 4, 3, [90, 50, 70, 255]);
    let kept = write_png(&dir, "Kept.png", 4, 3, [90, 50, 70, 255]);
    let (mut win, _) = ImageWindow::open(vec![(gone.clone(), PNG), (kept.clone(), PNG)]);
    load_item(&mut win, 0);
    assert_eq!(win.index_of(&gone), Some(0));
    let _ = win.update(Message::TrashCurrent);
    let trashed = win.last_trashed_path.take().expect("moved to Trash");
    assert_eq!(win.notice.as_deref(), Some("Moved “Gone.png” to the Trash"));
    std::fs::rename(&trashed, &gone).unwrap();

    assert!(!win.opened_paths().any(|path| path == gone));
    assert_eq!(win.index_of(&gone), None);
    assert_eq!(win.current_path(), kept);
    assert_eq!(win.paths().collect::<Vec<_>>(), [kept.as_path()]);
    // Choosing the gone item directly is refused, not a crash.
    let _ = win.update(Message::Select(0));
    assert_eq!(win.current_path(), kept);
    let shown = win.shown_image();
    assert!(shown.is_none_or(|image| image.index == 0 && image.count == 1));

    // The other route: a neighbour renamed to the gone picture's name.
    std::fs::remove_file(&gone).unwrap();
    std::fs::rename(&kept, &gone).unwrap();
    assert!(!win.opened_paths().any(|path| path == gone));
    assert_eq!(win.index_of(&gone), None);
}

#[test]
fn photo_and_svg_split_view_laser_and_live_file_watch_reload_safety() {
    use prev_store::settings::{LaserTrailDuration, SplitOrientation};
    let dir = tempfile::tempdir().unwrap();

    // 1. Raster PNG: Split View (Vertical + Horizontal + resize + independent zoom),
    //    Laser Pointer (toggle, Trail/Dot, duration, Escape, zero edit dirtying),
    //    and Live File-Watch Reload (clean reloads, dirty/dialog strictly blocked).
    let png_path = write_png(&dir, "sample-photo.png", 32, 24, [180, 90, 60, 255]);
    let mut win = open_loaded(vec![(png_path.clone(), PNG)]);
    assert_eq!(win.items[0].size, Some((32, 24)));

    // Split View Vertical -> Horizontal -> resize -> independent split zoom -> close
    assert!(!win.split_view_active());
    let _ = win.update(Message::ToggleSplitOrientation(SplitOrientation::Vertical));
    assert!(win.split_view_active());
    assert_eq!(win.split_orientation(), SplitOrientation::Vertical);
    let _ = win.update(Message::SetSplitOrientation(SplitOrientation::Horizontal));
    assert_eq!(win.split_orientation(), SplitOrientation::Horizontal);
    win.split_bounds.set(iced::Rectangle::new(
        iced::Point::ORIGIN,
        iced::Size::new(800.0, 600.0),
    ));
    let _ = win.update(Message::SplitResized(Drag::Started));
    let _ = win.update(Message::SplitResized(Drag::Moved(60.0)));
    let _ = win.update(Message::SplitResized(Drag::Ended));
    assert!((win.split_ratio - 0.6).abs() < 0.01);
    let _ = win.update(Message::SplitCanvas(CanvasEvent::ZoomBy {
        factor: 2.0,
        anchor: (100.0, 100.0),
    }));
    assert!(matches!(win.split_pane.as_ref().unwrap().fit, Fit::Zoom(_)));
    let _ = win.update(Message::ToggleSplitOrientation(
        SplitOrientation::Horizontal,
    ));
    assert!(
        !win.split_view_active(),
        "choosing this layout again closes it"
    );
    let _ = win.update(Message::ToggleSplitView);
    assert!(win.split_view_active());
    let _ = win.update(Message::ToggleSplitView);
    assert!(!win.split_view_active());

    // Laser Pointer works cleanly without marking the photo edited
    assert!(!win.laser_active());
    let _ = win.shortcut(Action::LaserPointer);
    assert!(win.laser_active());
    let _ = win.update(Message::Laser(laser::Event::SetDuration(
        LaserTrailDuration::Long,
    )));
    assert_eq!(win.laser.duration, LaserTrailDuration::Long);
    assert!(!win.edited(), "Laser Pointer must never dirty a photo");
    let _ = win.shortcut(Action::Escape);
    assert!(!win.laser_active());

    // Clean external replacement triggers live reload and updates dimensions cleanly
    let replacement = write_png(&dir, "sample-photo-v2.png", 64, 40, [40, 120, 180, 255]);
    std::fs::rename(&replacement, &png_path).unwrap();
    assert!(win.can_live_reload_current());
    let reload_task = win.update(Message::FileChangedOnDisk);
    assert!(win.live_reload_in_flight.is_some());
    drop(reload_task);
    let previous_load = win.items[0].load;
    let old_handle = Handle::from_rgba(1, 1, vec![0; 4]);
    win.last_shown = Some((old_handle.clone(), (1, 1)));
    win.items[0].fitted_failed = Some((previous_load, None));
    win.items[0].fitted = Some(Fitted {
        handle: old_handle,
        allocation: None,
        target_px: 1,
        revision: None,
    });
    let reloaded = load(&png_path, PNG);
    let _ = win.update(Message::LiveReloaded(
        0,
        win.live_reload_generation,
        reloaded,
    ));
    assert!(win.live_reload_in_flight.is_none());
    assert_eq!(win.items[0].size, Some((64, 40)));
    assert!(
        win.last_shown.is_none()
            && win.items[0].fitted.is_none()
            && win.items[0].fitted_failed.is_none()
    );
    win.shown_mut(0).unwrap().preview_running = true;
    win.shown_mut(0).unwrap().frames_pending.insert(3);
    let _ = win.update(Message::PreviewRendered(0, previous_load, 0, None));
    let _ = win.update(Message::FrameAllocated(0, previous_load, 3, None));
    let old = Arc::new(Frame {
        width: 1,
        height: 1,
        pixels: vec![0; 4],
        delay: Duration::ZERO,
    });
    let _ = win.update(Message::FullRendered(
        0,
        previous_load,
        0,
        old.clone(),
        frame_handle(&old),
        frame_handle(&old),
    ));
    let _ = win.update(Message::FullAllocated(
        0,
        previous_load,
        0,
        old.clone(),
        frame_handle(&old),
        None,
    ));
    assert!(win.shown().unwrap().preview_running);
    assert!(win.shown().unwrap().frames_pending.contains(&3));
    assert_eq!(win.shown().unwrap().image.width, 64);
    assert!(win.shown().unwrap().edited.is_none());
    let failed = win.update(Message::PreviewRendered(0, win.items[0].load, 0, None));
    assert!(!win.shown().unwrap().preview_running);
    if let Some(mut stream) = iced_runtime::task::into_stream(failed) {
        use iced::futures::StreamExt;
        assert!(iced::futures::executor::block_on(stream.next()).is_none());
    }

    // Dirty rotation or crop mode or Export dialog strictly blocks live reload
    let _ = win.update(Message::Edit(Edit::RotateRight));
    assert!(
        !win.can_live_reload_current(),
        "dirty pixel edit must strictly block live file-watch reload"
    );

    // 2. Vector SVG: Split View, Laser Pointer, Clean Live Reload, and Disk Mismatch Safety
    let svg_path = dir.path().join("diagram.svg");
    std::fs::write(
        &svg_path,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="80"><rect width="120" height="80" fill="#c45334"/></svg>"##,
    )
    .unwrap();
    let mut svg_win = open_loaded(vec![(svg_path.clone(), Source::Svg)]);
    assert!(svg_win.is_svg());
    assert!(svg_win.item_matches_clean_disk_file(0));
    let _ = svg_win.update(Message::ToggleSplitOrientation(
        SplitOrientation::Horizontal,
    ));
    assert!(svg_win.split_view_active());
    assert_eq!(svg_win.split_orientation(), SplitOrientation::Horizontal);
    let _ = svg_win.split_canvas_event(CanvasEvent::ViewChanged {
        x: 0.,
        y: 0.,
        width: 400.,
        height: 300.,
    });
    let before = svg_win.shown().unwrap().render_pending.unwrap();
    let _ = svg_win.split_canvas_event(CanvasEvent::ZoomBy {
        factor: 8.,
        anchor: (100., 80.),
    });
    assert!(svg_win.shown().unwrap().render_pending.unwrap() > before);
    let _ = svg_win.shortcut(Action::LaserPointer);
    assert!(svg_win.laser_active());

    // Replace SVG on disk -> live reload updates dimensions seamlessly
    let svg_v2 = dir.path().join("diagram-v2.svg");
    std::fs::write(
        &svg_v2,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="240" height="160"><circle cx="120" cy="80" r="60" fill="#2a5865"/></svg>"##,
    )
    .unwrap();
    std::fs::rename(&svg_v2, &svg_path).unwrap();
    assert!(!svg_win.item_matches_clean_disk_file(0));
    assert!(svg_win.can_live_reload_current());
    let _ = svg_win.update(Message::FileChangedOnDisk);
    assert!(svg_win.live_reload_in_flight.is_some());
    let svg_reloaded = load(&svg_path, Source::Svg);
    let _ = svg_win.update(Message::LiveReloaded(
        0,
        svg_win.live_reload_generation,
        svg_reloaded,
    ));
    assert_eq!(svg_win.items[0].size, Some((240, 160)));
    assert!(svg_win.item_matches_clean_disk_file(0));

    // 3. Opening the native Export picker must defer background live reload
    //    so a disk replacement while Save is open cannot invalidate `item.load`
    //    and silently drop the accepted ExportTargetFor response.
    let load_before_export = svg_win.items[0].load;
    let _ = svg_win.update(Message::Export);
    assert!(svg_win.export_dialog_open());
    let _ = svg_win.update(Message::ExportChoose);
    assert_eq!(svg_win.export_picker_open, 1);
    assert!(
        !svg_win.can_live_reload_current(),
        "open native Export save picker must defer live reload"
    );
    let svg_v3 = dir.path().join("diagram-v3.svg");
    std::fs::write(
        &svg_v3,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="200"><rect width="300" height="200" fill="#222222"/></svg>"##,
    )
    .unwrap();
    std::fs::rename(&svg_v3, &svg_path).unwrap();
    let _ = svg_win.update(Message::FileChangedOnDisk);
    assert!(
        svg_win.live_reload_in_flight.is_none(),
        "watch tick must not start live reload while native Export picker is open"
    );
    assert_eq!(svg_win.items[0].load, load_before_export);
    let out_png = dir.path().join("exported-from-svg.png");
    let export_task = svg_win.update(Message::ExportTargetFor(
        0,
        load_before_export,
        Ok(Some(out_png)),
    ));
    assert_eq!(svg_win.export_picker_open, 0);
    assert_eq!(
        svg_win.exports_running, 1,
        "accepted Save from native picker must start the export task"
    );
    assert!(
        !svg_win.can_live_reload_current(),
        "in-flight export must keep deferring live reload until completion"
    );
    assert_eq!(svg_win.save_state(), crate::saving::SaveState::Saving);
    drop(export_task);
    let _ = svg_win.update(Message::Exported(
        0,
        None,
        Ok(dir.path().join("exported-from-svg.png")),
    ));
    assert_eq!(svg_win.exports_running, 0);
    assert_eq!(svg_win.save_state(), crate::saving::SaveState::Saved);
    assert!(
        svg_win.can_live_reload_current(),
        "live reload must resume cleanly once Export finishes"
    );
}

#[test]
fn inspector_flush_preserves_later_typing_and_failed_drafts() {
    use crate::saving::SaveState;
    use iced::futures::{StreamExt, executor::block_on};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("photo.jpg");
    image::RgbImage::new(20, 20).save(&path).unwrap();
    let mut win = open_loaded(vec![(
        path.clone(),
        Source::Raster(prev_image::ImageFormat::Jpeg),
    )]);
    let _ = win.update(Message::InspectorLoaded(
        0,
        Details::default(),
        true,
        vec![],
    ));
    let _ = win.update(Message::DescriptionChanged("First".into()));
    let _ = win.update(Message::KeywordsChanged("graded, student".into()));
    let finish = |win: &mut ImageWindow, task| {
        let mut stream = iced_runtime::task::into_stream(task).unwrap();
        while let Some(action) = block_on(stream.next()) {
            if let iced_runtime::Action::Output(msg) = action {
                let _ = win.update(msg);
            }
        }
    };
    assert_eq!(win.save_state(), SaveState::Owed);
    let first = win.flush();
    assert_eq!(win.save_state(), SaveState::Saving);
    let _ = win.update(Message::DescriptionChanged("Second".into()));
    finish(&mut win, first);
    assert_eq!(win.save_state(), SaveState::Owed);
    let second = win.flush();
    finish(&mut win, second);
    assert_eq!(win.save_state(), SaveState::Saved);
    let details = prev_image::metadata::read(&std::fs::read(&path).unwrap());
    assert_eq!(details.description.as_deref(), Some("Second"));
    assert_eq!(details.keywords, ["graded", "student"]);
    let _ = win.update(Message::DescriptionChanged("Keep this".into()));
    let replacement = dir.path().join("new.jpg");
    image::RgbImage::new(10, 10).save(&replacement).unwrap();
    std::fs::rename(replacement, &path).unwrap();
    let failed = win.flush();
    finish(&mut win, failed);
    assert_eq!(win.save_state(), SaveState::Failed);
    assert_eq!(win.inspector.unwrap().description, "Keep this");
    assert_eq!(image::image_dimensions(path).unwrap(), (10, 10));
}

#[test]
fn photo_side_margins_scale_past_fit_in_both_panes() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_png(&dir, "photo.png", 800, 400, [0, 0, 0, 255]);
    let mut win = open_loaded(vec![(path, PNG)]);
    win.view = (0., 0., 848., 600.);
    win.split_pane = Some(SplitImagePane::new(848., 600.));
    for (fit, gap) in [
        (Fit::Fit, 24.),
        (Fit::Width, 24.),
        (Fit::Zoom(0.5), 224.),
        (Fit::Zoom(2.), 48.),
        (Fit::Zoom(4.), 96.),
    ] {
        win.fit = fit;
        win.split_pane.as_mut().unwrap().fit = fit;
        for p in [win.placement().unwrap(), win.split_placement().unwrap()] {
            assert!((p.image.x - gap).abs() < 0.001);
            if p.image.height > 600. {
                assert_eq!(p.image.y, gap);
                assert_eq!(p.content.1 - p.image.height, 2. * gap);
            }
            assert!((p.content.0 - p.image.width - 2. * gap).abs() < 0.001);
        }
    }
}

#[test]
fn command_delete_never_requests_trash_while_opening_markup() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_png(&dir, "grade.png", 120, 80, [255; 4]);
    let mut win = open_loaded(vec![(path, PNG)]);
    let delete = |w: &mut ImageWindow| {
        let task = w
            .key(&Key::Named(Named::Backspace), Modifiers::LOGO)
            .unwrap();
        iced_runtime::task::into_stream(task).is_some()
    };
    assert!(delete(&mut win));
    let _ = win.update(Message::ToggleMarkup);
    assert!(win.is_marking_up());
    assert!(!delete(&mut win));
}

#[test]
fn short_photos_and_svg_center_at_fit_and_smaller_zoom_in_both_panes() {
    let dir = tempfile::tempdir().unwrap();
    let photo = write_png(&dir, "photo.png", 120, 80, [255; 4]);
    let svg = dir.path().join("art.svg");
    std::fs::write(&svg, r#"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="80"><rect width="20" height="10"/></svg>"#).unwrap();
    for entry in [(photo, PNG), (svg, Source::Svg)] {
        let mut win = open_loaded(vec![entry]);
        win.view = (0., 0., 800., 600.);
        win.split_pane = Some(SplitImagePane::new(400., 300.));
        for fit in [Fit::Fit, Fit::Zoom(0.5)] {
            win.fit = fit;
            win.split_pane.as_mut().unwrap().fit = fit;
            let main = win.placement().unwrap().image;
            let other = win.split_placement().unwrap().image;
            assert_eq!(main.y + main.height / 2., 300.);
            assert_eq!(other.y + other.height / 2., 150.);
            assert_eq!(
                other.width, main.width,
                "small icon uses the same integer fit in both panes"
            );
        }
    }
}

///  macOS sometimes cannot read a picture's words. Say so in
/// plain words, never "No matches", and read again when Find is next used.
#[test]
fn a_photo_whose_words_could_not_be_read_says_so_and_find_asks_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_png(&dir, "scan.png", 40, 30, [255; 4]);
    let mut win = open_loaded(vec![(path, PNG)]);
    let load = win.items[0].load;
    let answer = |win: &mut ImageWindow, result| {
        let _ = win.update(Message::Recognized(0, load, 0, result));
    };
    let _ = win.update(Message::FocusSearch);
    let _ = win.update(Message::SearchChanged("grade".into()));
    let searching = win.search_status();
    let raw = "The operation couldn’t be completed. (TextRecognition.CRImageReaderError error 1.)";
    answer(&mut win, Err(raw.into()));
    let failed = win.search_status();
    assert!(failed != searching && failed != Some(crate::fl!("reading-no-matches")));
    let notice = win.notice.clone().unwrap();
    assert!(notice.contains("Find again") && !notice.contains("Error"));
    // Nothing is asked again until the reader uses Find.
    let _ = win.update(Message::Tips(false));
    assert_eq!(win.search_status(), failed);

    let _ = win.update(Message::StepMatch { previous: false });
    assert_eq!(win.search_status(), searching);
    let quad = prev_pdf::geometry::Rect::new(0.1, 0.1, 0.2, 0.2);
    let chars = "grade".chars().map(|character| TextChar {
        character,
        quad: quad.into(),
    });
    let line = TextLine {
        bounds: quad,
        chars: chars.collect(),
    };
    answer(&mut win, Ok(Arc::new(TextLayout { lines: vec![line] })));
    assert_eq!(win.search_status().as_deref(), Some("1 / 1"));
    assert_eq!(win.notice, None);
}

mod save_state_tests;
mod sheet_tests;

/// Runs `task` to its end and hands every answer to the window, with what
/// those answers lead to.
fn run(win: &mut ImageWindow, task: Task<Message>) {
    use iced::futures::{StreamExt, executor::block_on};
    let mut tasks = vec![task];
    while let Some(task) = tasks.pop() {
        let Some(mut stream) = iced_runtime::task::into_stream(task) else {
            continue;
        };
        while let Some(action) = block_on(stream.next()) {
            if let iced_runtime::Action::Output(message) = action {
                tasks.push(win.update(message));
            }
        }
    }
}

pub(super) fn outputs(task: Task<Message>) -> Vec<Message> {
    use iced::futures::{StreamExt, executor::block_on};
    let Some(stream) = iced_runtime::task::into_stream(task) else {
        return Vec::new();
    };
    block_on(stream.collect::<Vec<_>>())
        .into_iter()
        .filter_map(|action| match action {
            iced_runtime::Action::Output(message) => Some(message),
            _ => None,
        })
        .collect()
}

fn captioned(win: &mut ImageWindow, description: &str) {
    let ready = Message::InspectorLoaded(win.current, Details::default(), true, vec![]);
    let _ = win.update(ready);
    let _ = win.update(Message::DescriptionChanged(description.into()));
}

#[test]
fn a_typed_caption_is_saved_before_the_next_photo_shows() {
    let dir = tempfile::tempdir().unwrap();
    let paths = ["first.png", "second.png"].map(|n| write_png(&dir, n, 20, 20, [90; 4]));
    let caption = |path: &Path| {
        let file = std::fs::read(path).unwrap();
        prev_image::metadata::read(&file).description
    };
    let mut win = open_loaded(paths.iter().map(|p| (p.clone(), PNG)).collect());
    captioned(&mut win, "Resubmit by Friday");
    let step = win.step_photo(1);
    assert_eq!(win.current, 0, "the photo waits for its caption");
    run(&mut win, step);
    assert_eq!(win.current, 1);
    assert_eq!(caption(&paths[0]).as_deref(), Some("Resubmit by Friday"));
    assert_eq!(caption(&paths[1]), None);

    // One that cannot be saved stays, with its photo.
    let mut win = open_loaded(paths.iter().map(|p| (p.clone(), PNG)).collect());
    captioned(&mut win, "Keep this");
    let other = write_png(&dir, "other.png", 9, 9, [30; 4]);
    std::fs::rename(other, &paths[0]).unwrap();
    let step = win.step_photo(1);
    run(&mut win, step);
    assert_eq!(win.current, 0);
    assert_eq!(win.inspector.as_ref().unwrap().description, "Keep this");
    assert!(win.notice.is_some());
    assert_eq!(caption(&paths[0]), None);
}

/// The first photo's file has just been put back to an older version.
pub(super) fn restored(win: &mut ImageWindow) -> Task<Message> {
    let load = win.items[0].load;
    win.restoring = Some((0, load));
    win.update(Message::VersionRestored(0, load, Ok(())))
}

#[test]
fn markup_made_of_a_photo_never_opens_on_the_version_it_went_back_to() {
    use iced::futures::{StreamExt, executor::block_on};
    let dir = tempfile::tempdir().unwrap();
    let path = write_png(&dir, "essay.png", 60, 40, [200; 4]);
    for reverted in [false, true] {
        let mut win = open_loaded(vec![(path.clone(), PNG)]);
        let making = win.update(Message::ToggleMarkup);
        let mut making = iced_runtime::task::into_stream(making).unwrap();
        let made = loop {
            let action = block_on(making.next()).expect("the markup's page");
            if let iced_runtime::Action::Output(made @ Message::MarkupMade(..)) = action {
                break made;
            }
        };
        if reverted {
            let _ = restored(&mut win);
            load_item(&mut win, 0);
        }
        let _ = win.update(made);
        assert_eq!(win.items[0].markup.is_some(), !reverted);
        assert_eq!(win.is_marking_up(), !reverted);
    }
}

#[test]
fn escape_leaves_crop_and_laser_before_an_earlier_search() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_png(&dir, "scan.png", 60, 40, [255; 4]);
    let mut win = open_loaded(vec![(path, PNG)]);
    let _ = win.update(Message::FocusSearch);
    let _ = win.update(Message::SearchChanged("grade".into()));
    win.chrome.search.focused = false;
    let _ = win.update(Message::StartCrop);
    assert!(win.cropping);
    let _ = win.shortcut(Action::Escape);
    assert!(!win.cropping);
    assert_eq!(win.chrome.search.query, "grade");
    let _ = win.shortcut(Action::LaserPointer);
    assert!(win.laser.active);
    let _ = win.shortcut(Action::Escape);
    assert!(!win.laser.active);
    assert_eq!(win.chrome.search.query, "grade");
    let _ = win.shortcut(Action::Escape);
    assert!(win.chrome.search.query.is_empty());
}

#[test]
fn home_and_end_do_nothing_once_the_last_photo_is_gone() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_png(&dir, "last.png", 20, 20, [255; 4]);
    let mut win = open_loaded(vec![(path, PNG)]);
    win.order.clear();
    for action in [
        Action::FirstPage,
        Action::LastPage,
        Action::NextPage,
        Action::PreviousPage,
    ] {
        let _ = win.shortcut(action);
        assert_eq!(win.current, 0);
    }
}

#[test]
fn find_steps_down_a_tall_photo_without_leaving_fit_width() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_png(&dir, "scan.png", 100, 1000, [255; 4]);
    let mut win = open_loaded(vec![(path, PNG)]);
    win.view = (0., 0., 400., 300.);
    win.fit = Fit::Width;
    let line = |y| {
        let bounds = prev_pdf::geometry::Rect::new(0.1, y, 0.9, y + 0.01);
        TextLine {
            bounds,
            chars: "grade"
                .chars()
                .map(|character| TextChar {
                    character,
                    quad: bounds.into(),
                })
                .collect(),
        }
    };
    let text = TextLayout {
        lines: vec![line(0.1), line(0.8)],
    };
    let _ = win.update(Message::SearchChanged("grade".into()));
    let load = win.items[0].load;
    let _ = win.update(Message::Recognized(0, load, 0, Ok(Arc::new(text))));
    let _ = win.update(Message::StepMatch { previous: false });
    assert!(win.fit == Fit::Width && win.view.1 > 2000.);
}

#[test]
fn export_starts_from_each_pictures_own_size() {
    let dir = tempfile::tempdir().unwrap();
    let svg = |name: &str, width, height| {
        let path = dir.path().join(name);
        let art = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}"><rect width="9" height="9"/></svg>"#
        );
        std::fs::write(&path, art).unwrap();
        (path, Source::Svg)
    };
    let mut win = open_loaded(vec![svg("icon.svg", 64, 64), svg("chart.svg", 1200, 800)]);
    let size = |win: &mut ImageWindow| {
        let _ = win.export();
        let choice = win.export_choice.as_ref().unwrap();
        (choice.custom_width.clone(), choice.custom_height.clone())
    };
    assert_eq!(size(&mut win), ("128".into(), "128".into()));
    let _ = win.step_photo(1);
    assert_eq!(size(&mut win), ("2400".into(), "1600".into()));
}

#[test]
fn a_drop_in_a_narrow_window_lands_on_the_sidebar_only_while_it_shows() {
    let dir = tempfile::tempdir().unwrap();
    let paths = ["a.png", "b.png"].map(|name| (write_png(&dir, name, 9, 9, [90; 4]), PNG));
    let mut win = open_loaded(paths.to_vec());
    win.sidebar = true;
    assert!(win.drops_on_sidebar(60.));
    win.chrome.narrow.set(true);
    assert!(!win.drops_on_sidebar(60.));
    win.sidebar = false;
    win.chrome.filmstrip_overlay = true;
    assert!(win.drops_on_sidebar(60.) && !win.drops_on_sidebar(200.));
}

#[test]
fn going_back_to_an_older_version_starts_the_color_controls_over() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_png(&dir, "essay.png", 60, 40, [200; 4]);
    let mut win = open_loaded(vec![(path, PNG)]);
    let old = Handle::from_rgba(1, 1, vec![0; 4]);
    win.last_shown = Some((old, (60, 40)));
    win.color.exposure = 0.4;
    win.items[0].fitted_failed = Some((0, None));
    let _ = restored(&mut win);
    assert_eq!(win.color, ColorAdjust::default());
    assert!(win.last_shown.is_none() && win.items[0].fitted_failed.is_none());
}

#[test]
fn quick_print_pressed_twice_opens_one_panel() {
    let dir = tempfile::tempdir().unwrap();
    let svg = dir.path().join("b.svg");
    let art = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"/>"#;
    std::fs::write(&svg, art).unwrap();
    let png = write_png(&dir, "a.png", 40, 30, [9, 9, 9, 255]);
    let mut win = open_loaded(vec![(png, PNG), (svg, Source::Svg)]);
    // only: PDFs and Markdown notes have a test of their own.
    for photo in ["PNG", "SVG"] {
        let first = win.update(Message::Print);
        assert!(first.units() > 0, "{photo}");
        assert_eq!(win.update(Message::Print).units(), 0, "{photo}");
        drop(first);
        assert!(win.update(Message::Print).units() > 0, "{photo}");
        let _ = win.step_photo(1);
    }
}
