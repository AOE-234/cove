use super::*;
use image_window::{CloseChoice, Message as I};

fn locked_and_other(driver: &mut Driver, dir: &Path) -> (window::Id, DocId, [PathBuf; 2]) {
    let paths = ["1.png", "2.png"].map(|name| dir.join(name));
    for path in &paths {
        ::image::RgbImage::new(40, 20).save(path).unwrap();
    }
    driver.send(Message::External(External::OpenPaths(paths.to_vec())));
    assert!(driver.run_until(LIMIT, |d| d.prev.open_batches.is_empty()));
    let doc = driver.prev.tab_showing(&paths[0]).unwrap();
    assert_eq!(driver.prev.tab_showing(&paths[1]), Some(doc));
    let window = driver.prev.locate(doc).unwrap().0;
    driver.send_image(doc, I::Select(0));
    assert!(driver.run_until(LIMIT, |d| {
        let images = d.images(window).unwrap();
        images.current_path() == paths[0] && images.is_current_ready()
    }));
    (window, doc, paths)
}

fn asked(driver: &Driver, window: window::Id) -> bool {
    driver.images(window).unwrap().blocks_split_command(false)
}

#[test]
fn close_without_saving_drops_only_the_locked_photos_edit() {
    for described in [false, true] {
        let dir = crate::app::test_folder();
        let mut driver = Driver::new();
        let (window, doc, paths) = locked_and_other(&mut driver, dir.path());
        let lock = FinderLock::lock(&paths[0]);
        driver.edit_image(doc, image_window::Edit::RotateRight);
        assert!(driver.run_until(LIMIT, |d| d.prev.save_state(doc) == SaveState::Failed));
        driver.send_image(doc, I::Select(1));
        assert!(driver.run_until(LIMIT, |d| {
            let images = d.images(window).unwrap();
            images.current_path() == paths[1] && images.is_current_ready()
        }));
        if described {
            driver.send_image(doc, I::InspectorLoaded(1, Default::default(), true, vec![]));
            driver.send_image(doc, I::DescriptionChanged("Resubmit".into()));
        } else {
            driver.edit_image(doc, image_window::Edit::RotateRight);
        }
        driver.send(Message::CloseRequested(window));
        assert!(driver.run_until(LIMIT, |d| asked(d, window)));
        driver.send_image(doc, I::Unsaved(pdf_window::UnsavedChoice::Discard));
        assert!(driver.run_until(LIMIT, |d| d.closed.contains(&window)));
        drop(lock);
        assert_eq!(image_size(&paths[0]), (40, 20));
        if described {
            let saved = prev_image::metadata::read(&std::fs::read(&paths[1]).unwrap());
            assert_eq!(saved.description.as_deref(), Some("Resubmit"));
        } else {
            assert_eq!(image_size(&paths[1]), (20, 40));
        }
    }
}

#[test]
fn closing_during_an_export_asks_only_if_it_fails() {
    for fails in [false, true] {
        let (dir, path) = png_in_folder(100, 100);
        let (mut driver, window) = Driver::new().with_file(&path);
        let doc = driver.prev.doc(window);
        driver.open_photo_markup(window, Some("Grade B"), LIMIT);
        let folder = dir.path().join("missing");
        let target = if fails { &folder } else { dir.path() }.join("copy.png");
        driver.export_photo_png(window, &target);
        driver.send(Message::CloseRequested(window));
        assert!(driver.prev.close_prompts.is_empty(), "fails: {fails}");
        if fails {
            assert!(driver.run_until(LIMIT, |d| d.prev.closing.is_empty()));
            assert!(!driver.closed.contains(&window) && !target.exists());
            assert!(driver.images(window).unwrap().has_unexported_markup());
            driver.send(Message::CloseRequested(window));
            assert!(!driver.prev.close_prompts.is_empty());
            driver.send_image(doc, I::Close(CloseChoice::Discard));
        }
        assert!(driver.run_until(LIMIT, |d| d.closed.contains(&window)));
        assert_eq!(target.exists(), !fails);
    }
}
