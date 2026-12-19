//! One disposable file per process. Use the actual open paths, including
//! Markdown's load reply, without drawing or timing subsequent GPU work.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use iced::futures::{StreamExt, executor::block_on};
use prev::image::window::{ImageWindow, Message as ImageMessage, Source};
use prev::markdown::{MarkdownWindow, Message};
use prev_image::ImageFormat;
use prev_pdf::engine::Engine;
use prev_pdf::mupdf_engine::MupdfEngine;

#[expect(
    unsafe_code,
    reason = "Read macOS malloc zone statistics for open sampling"
)]
fn malloc_in_use() -> usize {
    // SAFETY: Null zone queries aggregate malloc statistics across all zones.
    unsafe {
        let mut stats = std::mem::MaybeUninit::<libc::malloc_statistics_t>::uninit();
        libc::malloc_zone_statistics(std::ptr::null_mut(), stats.as_mut_ptr());
        let stats = stats.assume_init();
        stats.size_in_use
    }
}

fn sample<T>(open: impl FnOnce() -> T) {
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let sampler = scope.spawn(|| {
            let mut peak = 0;
            while !done.load(Ordering::Relaxed) {
                peak = peak.max(malloc_in_use());
                std::thread::sleep(Duration::from_micros(200));
            }
            peak
        });
        let before = malloc_in_use();
        let start = Instant::now();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(open));
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        let after = malloc_in_use();
        done.store(true, Ordering::Relaxed);
        let peak = sampler.join().unwrap().max(after);
        let held = result.unwrap();
        let delta = |n: usize| n.saturating_sub(before) as f64 / 1048576.0;
        println!("{ms:.3} {:.2} {:.2}", delta(peak), delta(after));
        drop(held);
    });
}

pub fn run(path: PathBuf) {
    match path.extension().and_then(|s| s.to_str()).unwrap() {
        "pdf" => sample(|| MupdfEngine.open_with_stamp(&path).unwrap()),
        "md" => sample(|| {
            let (mut window, task) = MarkdownWindow::open(path);
            let mut stream = iced_runtime::task::into_stream(task).unwrap();
            while let Some(action) = block_on(stream.next()) {
                if let iced_runtime::Action::Output(msg @ Message::FileLoaded(..)) = action {
                    let _ = window.update(msg);
                    assert!(window.has_content());
                    return window;
                }
            }
            panic!("missing Markdown load reply")
        }),
        ext => {
            let source = match ext {
                "png" => Source::Raster(ImageFormat::Png),
                "jpg" => Source::Raster(ImageFormat::Jpeg),
                "heic" => Source::Raster(ImageFormat::Heif),
                "svg" => Source::Svg,
                "dng" => Source::Raster(ImageFormat::Raw),
                _ => panic!("unsupported fixture"),
            };
            sample(|| {
                let (mut window, task) = ImageWindow::open(vec![(path, source)]);
                let mut stream = iced_runtime::task::into_stream(task).unwrap();
                while let Some(action) = block_on(stream.next()) {
                    if let iced_runtime::Action::Output(msg) = action {
                        let loaded = matches!(msg, ImageMessage::Loaded(..));
                        if let ImageMessage::Loaded(_, _, Err(err)) = &msg {
                            panic!("{err}");
                        }
                        let _ = window.update(msg);
                        if loaded {
                            return window;
                        }
                    }
                }
                panic!("missing image load reply")
            });
        }
    }
}
