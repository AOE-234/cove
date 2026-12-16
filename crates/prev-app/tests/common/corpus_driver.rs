// Self-contained samples for opening and closing files. Run in a fresh
// process so a native abort or hang has a deadline, resource counts belong
// only to this test, and a panic on a detached worker also fails the test.
use std::process::Command;
use std::time::{Duration, Instant};

pub(super) fn isolated(run: impl FnOnce()) {
    const KEY: &str = "COVE_ISOLATED_CASE";
    let thread = std::thread::current();
    let test = thread.name().expect("named test");
    if std::env::var(KEY).as_deref() == Ok(test) {
        let hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            hook(info);
            std::process::exit(101);
        }));
        run();
        std::fs::write(std::env::temp_dir().join("finished"), test).unwrap();
        return;
    }
    let temp = crate::app::test_folder();
    let log = temp.path().join("log");
    // A native decoder may echo invalid UTF-8. Keep the reproducing seed
    // readable even when its diagnostic contains arbitrary bytes.
    let diagnostic = || String::from_utf8_lossy(&std::fs::read(&log).unwrap()).into_owned();
    let file = std::fs::File::create(&log).unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        // Only this exact case, even for a manually requested extended run.
        .args(["--exact", test, "--include-ignored", "--nocapture"])
        .env(KEY, test)
        .env("TMPDIR", temp.path())
        .stdout(file.try_clone().unwrap())
        .stderr(file)
        .spawn()
        .unwrap();
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(
                status.success()
                    && std::fs::read_to_string(temp.path().join("finished"))
                        .as_deref()
                        .ok()
                        == Some(test),
                "{test} exited {status}:\n{}",
                diagnostic()
            );
            if std::env::args_os().any(|arg| arg == "--nocapture") {
                eprint!("{}", diagnostic());
            }
            return;
        }
        if start.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            child.wait().unwrap();
            panic!("{test} hung:\n{}", diagnostic());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub(super) fn photos() -> Vec<(&'static str, Vec<u8>)> {
    use ::image::{ImageFormat, Rgb, RgbImage};
    // A solid 64x48 #d25028 rectangle encoded with macOS sips. The app
    // decodes HEIC but intentionally ships no HEIC encoder.
    let mut samples = vec![("heic", include_bytes!("corpus_tests/coral.heic").to_vec())];
    for (ext, format) in [
        ("png", ImageFormat::Png),
        ("jpg", ImageFormat::Jpeg),
        ("tiff", ImageFormat::Tiff),
    ] {
        let mut bytes = std::io::Cursor::new(Vec::new());
        RgbImage::from_pixel(64, 48, Rgb([210, 80, 40]))
            .write_to(&mut bytes, format)
            .unwrap();
        samples.push((ext, bytes.into_inner()));
    }
    samples
}
