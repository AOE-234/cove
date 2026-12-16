use super::*;
pub(crate) use prev_app::app::tab_open::*;
use std::time::Duration;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::save_tests::Driver;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn open_one(driver: &mut Driver, path: &Path) {
        let task = driver.prev.open_paths(vec![path.to_path_buf()]);
        driver.add(task);
        assert!(driver.run_until(Duration::from_secs(5), |d| d.prev.open_batches.is_empty()));
    }

    #[test]
    fn recents_track_drops_and_opens_without_start_or_disk_rescan() {
        let files = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
        let [first_svg, second_svg] = ["First.svg", "Second.svg"].map(|name| {
            let p = files.path().join(name);
            std::fs::write(&p, br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"><circle cx="12" cy="12" r="9"/></svg>"#).unwrap();
            p.canonicalize().unwrap()
        });
        let mut driver = Driver::new();
        open_one(&mut driver, &first_svg);
        let doc = driver.prev.tab_showing(&first_svg).unwrap();
        let _ = driver.prev.drop_in(
            doc,
            20.,
            100.,
            prev::drag::Action::Copy,
            prev::drag::Dropped::Files(vec![second_svg.clone()]),
            true,
        );
        assert_eq!(
            driver.prev.recent_menu_entries(),
            [
                ("Second.svg".into(), second_svg),
                ("First.svg".into(), first_svg)
            ]
        );

        // Reader recents ignore transient temp files and stale disk scans
        let transient = crate::app::test_folder();
        let write = |p: PathBuf| {
            std::fs::write(&p, b"# Reading\n").unwrap();
            p.canonicalize().unwrap()
        };
        let (first, second, disposable) = (
            write(files.path().join("First.md")),
            write(files.path().join("Second.md")),
            write(transient.path().join("Drag.md")),
        );
        let mut driver = Driver::new();
        let paths = |d: &Driver| -> Vec<_> {
            d.prev
                .recent_menu_entries()
                .into_iter()
                .map(|(_, p)| p)
                .collect()
        };
        let pending = driver.prev.recent_reads;
        driver.prev.recent_slow = true;
        open_one(&mut driver, &first);
        assert!(!driver.prev.start_shown() && paths(&driver) == [first.clone()]);
        open_one(&mut driver, &second);
        assert_eq!(paths(&driver), [second.clone(), first.clone()]);
        let _ = driver
            .prev
            .update(Message::RecentFilesRead(pending, Some(vec![])));
        assert_eq!(paths(&driver), [second.clone(), first.clone()]);
        open_one(&mut driver, &first);
        open_one(&mut driver, &disposable);
        assert_eq!(paths(&driver), [first, second]);
    }

    #[test]
    fn folder_image_ordering_and_reopen_selection() {
        // Reopening a picture shows that picture, not its folder neighbour
        let dir = crate::app::test_folder();
        let (photo, drawing) = (
            dir.path().join("Red photo.png"),
            dir.path().join("Blue drawing.svg"),
        );
        ImageFixture::rgb(&photo, 8, 6, [220, 30, 30]);
        std::fs::write(&drawing, r##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="6"><rect width="8" height="6" fill="#1e50dc"/></svg>"##).unwrap();
        let [photo, drawing] = [photo, drawing].map(|p| std::fs::canonicalize(p).unwrap());
        let mut driver = Driver::new();
        open_one(&mut driver, &photo);
        assert!(driver.run_until(Duration::from_secs(5), |d| {
            d.prev
                .windows
                .keys()
                .next()
                .and_then(|&w| d.images(w))
                .is_some_and(|i| i.folder_browsing() && i.paths().count() == 2)
        }));
        for path in [&drawing, &photo, &drawing, &photo] {
            open_one(&mut driver, path);
            assert_eq!(driver.prev.windows.len(), 1);
            let win = *driver.prev.windows.keys().next().unwrap();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            assert_eq!(
                (
                    driver.prev.title(win),
                    driver.images(win).unwrap().current_path()
                ),
                (name, path.as_path())
            );
        }

        // Shown picture number matches folder sort order ("2 of 2")
        let dir = crate::app::test_folder();
        let (photo, first) = (
            dir.path().join("Red photo.png"),
            dir.path().join("Blue drawing.png"),
        );
        for p in [&photo, &first] {
            ImageFixture::rgb(p, 8, 6, [0, 0, 0]);
        }
        let mut driver = Driver::new();
        let task = driver.prev.open_paths(vec![photo]);
        driver.add(task);
        assert!(driver.run_until(Duration::from_secs(10), |d| {
            d.prev
                .windows
                .keys()
                .next()
                .and_then(|&id| d.images(id))
                .is_some_and(|i| i.folder_browsing() && i.shown_image().is_some())
        }));
        let win = *driver.prev.windows.keys().next().unwrap();
        let images = driver.images(win).unwrap();
        assert!(images.current_path().ends_with("Red photo.png"));
        let shown = images.shown_image().unwrap();
        assert_eq!((shown.index, shown.count), (1, 2));
        assert_eq!(
            images.index_at(shown.index),
            images.index_of(images.current_path())
        );
    }

    static RELEASE_SLOW: AtomicBool = AtomicBool::new(false);

    fn gated(path: &Path) -> std::io::Result<Option<FileKind>> {
        if path.ends_with("slow.pdf") {
            let started = std::time::Instant::now();
            while !RELEASE_SLOW.load(Ordering::Acquire)
                && started.elapsed() < Duration::from_secs(4)
            {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        filetype::detect_path(path)
    }

    #[test]
    fn a_stalled_probe_does_not_stop_fast_files_or_ui_updates_and_tabs_keep_request_order() {
        let dir = crate::app::test_folder();
        let (slow, fast, later, alias) = (
            dir.path().join("slow.pdf"),
            dir.path().join("fast.pdf"),
            dir.path().join("later.pdf"),
            dir.path().join("alias.pdf"),
        );
        let pixel = prev_pdf::engine::Bitmap {
            width: 1,
            height: 1,
            pixels: vec![255; 4],
        };
        let pdf = prev_pdf::image_page_document(&pixel, prev_pdf::geometry::Size::new(200., 300.))
            .unwrap();
        for f in [&slow, &fast, &later] {
            std::fs::write(f, &pdf).unwrap();
        }
        std::os::unix::fs::symlink(&fast, &alias).unwrap();
        let [slow, fast, later] = [slow, fast, later].map(|p| std::fs::canonicalize(p).unwrap());
        let mut driver = Driver::new();
        let task = driver.prev.open_with_probe(
            vec![slow.clone(), fast.clone(), later.clone(), alias],
            OpenFrom::External,
            gated,
        );
        driver.add(task);
        assert!(driver.prev.windows.is_empty());
        driver.send(Message::OpenInTabs(false));
        assert!(!driver.prev.settings.open_in_tabs);
        assert!(driver.run_until(Duration::from_secs(3), |d| {
            d.prev.tab_showing(&fast).is_some() && d.prev.tab_showing(&later).is_some()
        }));
        assert!(driver.prev.tab_showing(&slow).is_none());
        let (fast_doc, later_doc) = (
            driver.prev.tab_showing(&fast).unwrap(),
            driver.prev.tab_showing(&later).unwrap(),
        );
        let (window, _) = driver.prev.locate(fast_doc).unwrap();
        assert_eq!(driver.prev.active(window), Some(fast_doc));
        RELEASE_SLOW.store(true, Ordering::Release);
        assert!(driver.run_until(Duration::from_secs(5), |d| d.prev.open_batches.is_empty()));
        let slow_doc = driver.prev.tab_showing(&slow).unwrap();
        assert_eq!(
            (driver.prev.windows.len(), driver.tabs(window)),
            (1, vec![slow_doc, fast_doc, later_doc])
        );
        assert_eq!(driver.prev.active(window), Some(fast_doc));
    }
}
