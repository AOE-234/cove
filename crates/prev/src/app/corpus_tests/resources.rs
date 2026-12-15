//! Process counts are only meaningful in a test run by itself. Keep the
//! same app alive across closes to catch references parked in app state.
use super::*;
use crate::app::{
    save_tests::{Driver, form_pdf},
    *,
};
use iced::widget::image::Handle;
use prev::pdf::{layout, viewer::PdfMessage};

#[derive(Clone, Copy, Debug)]
struct Counts {
    files: usize,
    threads: i32,
}

#[expect(
    unsafe_code,
    reason = "macOS exposes per-process thread and descriptor counts through libproc"
)]
fn counts() -> Counts {
    use std::mem::{MaybeUninit, size_of, size_of_val};
    let mut task = MaybeUninit::<libc::proc_taskinfo>::uninit();
    let mut files = [MaybeUninit::<libc::proc_fdinfo>::uninit(); 2048];
    let pid = std::process::id() as i32;
    // SAFETY: both buffers are writable and sized for the requested flavor.
    // Read task only after an exact-size reply. No descriptor data is read.
    unsafe {
        let size = size_of_val(&task) as i32;
        assert_eq!(
            libc::proc_pidinfo(
                pid,
                libc::PROC_PIDTASKINFO,
                0,
                task.as_mut_ptr().cast(),
                size
            ),
            size
        );
        let capacity = size_of_val(&files) as i32;
        let bytes = libc::proc_pidinfo(
            pid,
            libc::PROC_PIDLISTFDS,
            0,
            files.as_mut_ptr().cast(),
            capacity,
        );
        assert!(bytes > 0 && bytes < capacity);
        let threads = task.assume_init().pti_threadnum;
        assert!(threads > 0);
        Counts {
            files: bytes as usize / size_of::<libc::proc_fdinfo>(),
            threads,
        }
    }
}

const LIMIT: Duration = Duration::from_secs(8);

fn exercise(d: &mut Driver, paths: &[PathBuf]) {
    let mut tiles = Vec::new();
    let mut tabs = Vec::new();
    for path in paths {
        let kind = filetype::detect_path(path).unwrap().unwrap();
        let target = tabs.last().map(|&(w, _)| w);
        let (doc, task) = match kind {
            FileKind::Image(format) => d
                .prev
                .open_images_in(vec![(path.clone(), Source::Raster(format))], target),
            FileKind::Svg => d
                .prev
                .open_images_in(vec![(path.clone(), Source::Svg)], target),
            _ => d.prev.open_file_in(path.clone(), Ok(Some(kind)), target),
        };
        d.add(task);
        let w = d.prev.locate(doc).unwrap().0;
        d.send(Message::Strip(w, tabs::StripMessage::Select(doc)));
        tabs.push((w, doc));
        match kind {
            FileKind::Pdf => {
                assert!(d.run_until(LIMIT, |d| d.pdf(w).unwrap().viewer().is_some()));
                d.send(Message::Pdf(
                    doc,
                    pdf_window::Message::Viewer(PdfMessage::ViewChanged(layout::Area {
                        x: 0.,
                        y: 0.,
                        width: 600.,
                        height: 400.,
                    })),
                ));
                assert!(d.run_until(LIMIT, |d| {
                    let v = d.pdf(w).unwrap().viewer().unwrap();
                    v.tile_memory().0 > 0 && v.page_tiles_ready(0)
                }));
                let v = d.pdf(w).unwrap().viewer().unwrap();
                let page = v.layout.page_area(0).unwrap();
                let visible = layout::visible_tiles(&page, &v.view, v.device_scale);
                assert!(!visible.is_empty());
                for tile in visible {
                    let Handle::Rgba { pixels, .. } = v.tile(&v.tile_key(0, &tile)).unwrap() else {
                        panic!("no decoded tile");
                    };
                    assert!(!pixels.is_empty());
                    tiles.push(pixels.clone());
                    assert!(!pixels.is_unique());
                }
            }
            FileKind::Markdown => assert!(d.run_until(LIMIT, |d| {
                matches!(&d.prev.tab(doc).unwrap().content, Content::Document(x)
                    if x.markdown.as_ref().unwrap().has_content())
            })),
            _ => {
                assert!(d.run_until(LIMIT, |d| d.images(w).unwrap().shown_image().is_some()));
                let frame = d
                    .images(w)
                    .unwrap()
                    .shown_image()
                    .unwrap()
                    .pixels
                    .draw(Some(64))
                    .unwrap();
                assert_eq!(frame.pixels.len(), 64 * 48 * 4);
            }
        }
    }
    // PDF and viewer tabs have separate kinds. Switch through every tab
    // again in reverse order, then close each window normally.
    assert_eq!(d.prev.windows.len(), 2);
    for &(w, doc) in tabs.iter().rev() {
        d.send(Message::Strip(w, tabs::StripMessage::Select(doc)));
        assert_eq!(d.prev.doc(w), doc);
    }
    for w in d.prev.windows.keys().copied().collect::<Vec<_>>() {
        d.send(Message::CloseRequested(w));
        assert!(d.run_until(LIMIT, |d| d.closed.contains(&w)));
    }
    assert!(d.prev.windows.is_empty());
    assert!(!tiles.is_empty());
    assert!(
        d.run_until(LIMIT, |_| tiles.iter().all(bytes::Bytes::is_unique)),
        "a closed viewer still owns drawn pixels"
    );
}

#[test]
fn repeated_tab_switches_and_closes_release_files_threads_and_tiles() {
    isolated(|| {
        let dir = crate::app::test_folder();
        let mut inputs = photos();
        inputs.extend([
            ("svg", br#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="48"><rect width="64" height="48"/></svg>"#.to_vec()),
            ("md", b"# Lab report\n\nGrade: A".to_vec()),
            ("pdf", form_pdf()), ("pdf", form_pdf()),
        ]);
        let paths = inputs
            .into_iter()
            .enumerate()
            .map(|(n, (ext, data))| {
                let path = dir.path().join(format!("document-{n}.{ext}"));
                std::fs::write(&path, data).unwrap();
                path
            })
            .collect::<Vec<_>>();
        let mut driver = Driver::new();
        driver.prev.settings.live_text_ocr = false;
        exercise(&mut driver, &paths);
        // Warm persistent pools and let one polling interval of Markdown's
        // watcher elapse. Keep the lowest count seen at rest for each.
        let mut baseline = counts();
        driver.run_until(Duration::from_secs(1), |_| {
            let now = counts();
            baseline.threads = baseline.threads.min(now.threads);
            baseline.files = baseline.files.min(now.files);
            false
        });
        eprintln!("warm idle: {baseline:?}");
        for _ in 0..4 {
            exercise(&mut driver, &paths);
        }
        let mut observed = counts();
        assert!(
            driver.run_until(LIMIT, |_| {
                observed = counts();
                observed.files <= baseline.files && observed.threads <= baseline.threads
            }),
            "after closes: {observed:?}, baseline: {baseline:?}"
        );
        eprintln!("after 4 cycles: {observed:?}");
    });
}
