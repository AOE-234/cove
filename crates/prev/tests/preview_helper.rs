//! The recent files' preview helper, run as prev runs it: the built prev
//! program started with its hidden helper argument and an open file as its
//! standard input. Nothing here starts prev's interface: the helper is
//! handled before anything else in `main`.

#![cfg(target_os = "macos")]

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant, SystemTime};

use prev::preview_helper::{self, Helper, Hooks, Identity, Outcome};

#[path = "preview_helper/open_checks.rs"]
mod open_checks;

const PREV: &str = env!("CARGO_BIN_EXE_prev");

/// One test at a time starts helpers, so each can see that none of its
/// own is left running.
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

/// An outcome's kind, without its pixels.
fn kind(outcome: &Outcome) -> String {
    match outcome {
        Outcome::Picture { width, height, .. } => format!("Picture {width}x{height}"),
        other => format!("{other:?}"),
    }
}

fn helper(path: &Path) -> Helper {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    Helper::of(PathBuf::from(PREV), &extension)
}

fn preview(path: &Path) -> preview_helper::Made {
    let path = std::fs::canonicalize(path).unwrap();
    let identity = Identity::at(&path);
    let result = preview_helper::picture_at(
        Path::new(PREV),
        &path,
        identity.unwrap(),
        &AtomicBool::new(false),
    );
    preview_helper::Made {
        identity,
        detail: result.as_ref().err().cloned(),
        outcome: result.unwrap_or(Outcome::Failed),
    }
}

/// A one page PDF of a single colour, `red` in its red channel.
fn pdf(path: &Path, red: u8) {
    let bitmap = prev_pdf::engine::Bitmap {
        width: 4,
        height: 4,
        pixels: [red, 40, 60, 255].repeat(16),
    };
    std::fs::write(
        path,
        prev_pdf::image_page_document(&bitmap, prev_pdf::geometry::Size::new(200.0, 300.0))
            .unwrap(),
    )
    .unwrap();
}

/// The red channel of the middle of a picture.
fn red(outcome: &Outcome) -> u8 {
    match outcome {
        Outcome::Picture {
            width,
            height,
            pixels,
            ..
        } => pixels[((height / 2 * width + width / 2) * 4) as usize],
        other => panic!("not a picture: {}", kind(other)),
    }
}

/// Our direct child processes whose command line holds `text`. Other test
/// executables can run the same timeout and memory fixtures concurrently.
fn running(text: &str) -> String {
    let output = Command::new("/usr/bin/pgrep")
        .args(["-P", &std::process::id().to_string(), "-fl", "--", text])
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn pdfs_and_images_get_their_previews() {
    let _serial = one_at_a_time();
    let dir = tempfile::tempdir().unwrap();
    let page = dir.path().join("graded.pdf");
    pdf(&page, 200);
    let made = preview(&page);
    assert_eq!(made.identity, Identity::at(&page));
    let Outcome::Picture {
        width,
        height,
        pages,
        ..
    } = made.outcome
    else {
        panic!("{}", kind(&made.outcome))
    };
    assert_eq!((width, height, pages), (163, 244, 1));
    assert!(red(&made.outcome) > 190);
    let photo = dir.path().join("photo.jpg");
    ::image::RgbImage::from_pixel(400, 300, ::image::Rgb([20, 120, 220]))
        .save(&photo)
        .unwrap();
    let made = preview(&photo);
    let Outcome::Picture {
        width,
        height,
        pages,
        ..
    } = made.outcome
    else {
        panic!("{}", kind(&made.outcome))
    };
    assert_eq!((width, height, pages), (325, 244, 0));
    // An image named as a PDF is still shown as the image it is.
    let named = dir.path().join("scan.pdf");
    std::fs::copy(&photo, &named).unwrap();
    assert!(matches!(preview(&named).outcome, Outcome::Picture { .. }));
}

/// A HEIC photo, as a phone takes them, when the system's HEIF library is
/// there to decode it.
#[test]
fn heic_photos_get_their_previews() {
    let _serial = one_at_a_time();
    let dir = tempfile::tempdir().unwrap();
    let png = dir.path().join("photo.png");
    ::image::RgbImage::from_pixel(640, 480, ::image::Rgb([200, 30, 30]))
        .save(&png)
        .unwrap();
    let heic = dir.path().join("photo.heic");
    let converted = Command::new("/usr/bin/sips")
        .args(["-s", "format", "heic"])
        .arg(&png)
        .arg("--out")
        .arg(&heic)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(converted.success());
    let made = preview(&heic);
    let Outcome::Picture { width, height, .. } = &made.outcome else {
        panic!("{}", kind(&made.outcome))
    };
    assert_eq!((*width, *height), (325, 244));
    assert!(red(&made.outcome) > 150);
}

/// The reviewer's experiment: once prev has opened a student's PDF, its
/// folder is swapped for another student's folder while the helper runs,
/// and swapped back before the last look. The picture, and the identity it
/// is kept under, are the first student's.
#[test]
fn a_folder_swapped_while_the_helper_runs_cannot_change_the_picture() {
    let _serial = one_at_a_time();
    let dir = tempfile::tempdir().unwrap();
    let class = dir.path().join("class");
    let other = dir.path().join("other");
    let aside = dir.path().join("aside");
    std::fs::create_dir(&class).unwrap();
    std::fs::create_dir(&other).unwrap();
    let path = class.join("submission.pdf");
    pdf(&path, 11);
    pdf(&other.join("submission.pdf"), 244);
    let original = Identity::at(&path).unwrap();
    let mut swap = || {
        std::fs::rename(&class, &aside).unwrap();
        std::fs::rename(&other, &class).unwrap();
    };
    let mut back = || {
        std::fs::rename(&class, &other).unwrap();
        std::fs::rename(&aside, &class).unwrap();
    };
    let made = preview_helper::preview(
        &path,
        &helper(&path),
        &AtomicBool::new(false),
        Hooks {
            opened: Some(&mut swap),
            done: Some(&mut back),
        },
    );
    assert_eq!(made.identity, Some(original));
    assert_eq!(red(&made.outcome), 11);
    // Not swapped back: the path names another file once the helper is
    // done, so the picture, though of the first file, counts for nothing.
    let mut swap = || {
        std::fs::rename(&class, &aside).unwrap();
        std::fs::rename(&other, &class).unwrap();
    };
    let made = preview_helper::preview(
        &path,
        &helper(&path),
        &AtomicBool::new(false),
        Hooks {
            opened: Some(&mut swap),
            done: None,
        },
    );
    assert_eq!(made.identity, Some(original));
    assert_eq!(made.outcome, Outcome::Failed);
}

/// The same with a symbolic link retargeted to another student's file and
/// back.
#[test]
fn a_link_retargeted_while_the_helper_runs_cannot_change_the_picture() {
    let _serial = one_at_a_time();
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("first.pdf");
    let second = dir.path().join("second.pdf");
    pdf(&first, 11);
    pdf(&second, 244);
    let link = dir.path().join("submission.pdf");
    std::os::unix::fs::symlink(&first, &link).unwrap();
    let original = Identity::at(&first).unwrap();
    let retarget = |to: &Path| {
        let new = dir.path().join("new-link");
        std::os::unix::fs::symlink(to, &new).unwrap();
        std::fs::rename(&new, &link).unwrap();
    };
    let made = preview_helper::preview(
        &link,
        &helper(&link),
        &AtomicBool::new(false),
        Hooks {
            opened: Some(&mut || retarget(&second)),
            done: Some(&mut || retarget(&first)),
        },
    );
    assert_eq!(made.identity, Some(original));
    assert_eq!(red(&made.outcome), 11);
}

/// Whatever the file holds, the helper gives a result of the right kind,
/// and no helper is left running.
#[test]
fn damaged_and_strange_files_give_the_right_result() {
    let _serial = one_at_a_time();
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, bytes: &[u8]| {
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    };
    let whole = dir.path().join("whole.pdf");
    pdf(&whole, 100);
    let bytes = std::fs::read(&whole).unwrap();
    let truncated = write("truncated.pdf", &bytes[..bytes.len() / 3]);
    let empty = write("empty.pdf", b"");
    let mut seed = 0x2545_f491_u32;
    let random: Vec<u8> = (0..20_000)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as u8
        })
        .collect();
    let noise = write("noise.pdf", &random);
    let noise_png = write("noise.png", &random);
    // A real PNG whose header claims 100,000 by 100,000 pixels.
    let mut png = Vec::new();
    ::image::GrayImage::new(16, 16)
        .write_to(&mut Cursor::new(&mut png), ::image::ImageFormat::Png)
        .unwrap();
    png[16..24].copy_from_slice(&[0, 1, 0x86, 0xA0, 0, 1, 0x86, 0xA0]);
    let check = crc32(&png[12..29]).to_be_bytes();
    png[29..33].copy_from_slice(&check);
    let huge = write("huge.png", &png);
    // A password-protected PDF, written as prev's engine writes one.
    let locked = dir.path().join("locked.pdf");
    pdf(&locked, 100);
    let mut document =
        prev_pdf::engine::Engine::open(&prev_pdf::mupdf_engine::MupdfEngine, &locked).unwrap();
    let encrypted = document.export(&prev_pdf::engine::ExportOptions {
        password: Some("secret".into()),
        reduce: None,
        pages: None,
        flatten: false,
    });
    drop(document);
    let locked_ok = match encrypted {
        Ok(bytes) => {
            std::fs::write(&locked, bytes).unwrap();
            true
        }
        Err(_) => false,
    };
    // The PDF engine repairs what it can of a cut PDF, as when the file
    // is opened; if it cannot, that is tried again later.
    let made = preview(&truncated);
    assert!(
        matches!(made.outcome, Outcome::Picture { .. } | Outcome::Failed),
        "{}",
        kind(&made.outcome)
    );
    let cases = [
        (empty, Outcome::Empty),
        (noise, Outcome::Unsupported),
        (noise_png, Outcome::Unsupported),
        (huge, Outcome::TooLarge),
    ];
    for (path, expected) in cases {
        let made = preview(&path);
        assert_eq!(kind(&made.outcome), kind(&expected), "{}", path.display());
        // Only what the file proves about itself lasts; too large to
        // decode is tried again later.
        assert_eq!(made.outcome.lasting(), expected != Outcome::TooLarge);
    }
    assert!(locked_ok, "the engine wrote no locked PDF");
    let locked = preview(&locked);
    assert_eq!(locked.outcome, Outcome::Password, "{:?}", locked.detail);
    assert_eq!(running(PREV), "");
}

/// A helper that runs past the time limit is killed, and one that crashes
/// or says nothing sensible fails; all can be tried again, and none is
/// left running. Stand-ins for the helper are used, as prev's own helper
/// has no way to be made to hang.
#[test]
fn helpers_that_hang_crash_or_babble_fail_and_are_gone() {
    let _serial = one_at_a_time();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("graded.pdf");
    pdf(&path, 100);
    let stand_in = |program: &str, args: &[&str]| Helper {
        program: PathBuf::from(program),
        args: args.iter().map(Into::into).collect(),
    };
    let run = |helper: &Helper| {
        preview_helper::preview(&path, helper, &AtomicBool::new(false), Hooks::default()).outcome
    };
    let start = Instant::now();
    assert_eq!(run(&stand_in("/bin/sleep", &["31.4159"])), Outcome::Failed);
    let took = start.elapsed();
    assert!(
        took >= preview_helper::TIMEOUT && took < preview_helper::TIMEOUT + Duration::from_secs(2),
        "{took:?}"
    );
    assert_eq!(running("sleep 31.4159"), "");
    // Crashes.
    assert_eq!(
        run(&stand_in("/bin/sh", &["-c", "kill -SEGV $$"])),
        Outcome::Failed
    );
    // Says something that is no result, or too much.
    assert_eq!(run(&stand_in("/bin/echo", &["PRV2"])), Outcome::Failed);
    assert_eq!(run(&stand_in("/usr/bin/yes", &["PRV2"])), Outcome::Failed);
    assert_eq!(running("/usr/bin/yes PRV2"), "");
    // Holds too much memory: killed, and the file keeps its tile.
    let start = Instant::now();
    assert_eq!(
        run(&stand_in(
            "/usr/bin/python3",
            &[
                "-c",
                "import time; x = bytearray(1700 * 1024 * 1024); time.sleep(30)  # prev-memory-probe"
            ]
        )),
        Outcome::TooLarge
    );
    assert!(start.elapsed() < preview_helper::TIMEOUT);
    assert_eq!(running("prev-memory-probe"), "");
    assert!(!Outcome::Failed.lasting());
    // Stopped when no longer wanted, at once.
    let cancel = AtomicBool::new(true);
    let start = Instant::now();
    let made = preview_helper::preview(
        &path,
        &stand_in("/bin/sleep", &["27.1828"]),
        &cancel,
        Hooks::default(),
    );
    assert_eq!(made.outcome, Outcome::Failed);
    assert!(start.elapsed() < Duration::from_secs(1));
    assert_eq!(running("sleep 27.1828"), "");
}

/// Each file's bytes, times, inode, extended attributes and flags.
fn state(path: &Path) -> (Vec<u8>, SystemTime, u64, i64, String, u32) {
    use std::os::darwin::fs::MetadataExt;
    use std::os::unix::fs::MetadataExt as _;
    let metadata = std::fs::symlink_metadata(path).unwrap();
    let xattrs = Command::new("/usr/bin/xattr")
        .args(["-l"])
        .arg(path)
        .output()
        .unwrap();
    (
        std::fs::read(path).unwrap(),
        metadata.modified().unwrap(),
        metadata.ino(),
        metadata.mode() as i64,
        String::from_utf8_lossy(&xattrs.stdout).into_owned(),
        metadata.st_flags(),
    )
}

/// The names in `dir`, sorted.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

/// Making previews reads the files and nothing more: their bytes, times,
/// inodes, extended attributes and flags stay as they were, nothing
/// appears beside them or in the temporary folder, and no version is kept.
#[test]
fn previews_only_read_their_files() {
    let _serial = one_at_a_time();
    // Run the entire operation in a fresh process with its own temp directory.
    // Inspect every entry there, including dotfiles.
    if std::env::var_os("PREV_PRIVATE_TEMP_TEST").is_none() {
        let dir = tempfile::tempdir().unwrap();
        let result = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "previews_only_read_their_files", "--nocapture"])
            .env("TMPDIR", dir.path())
            .env("PREV_PRIVATE_TEMP_TEST", "1")
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        return;
    }

    let dir = tempfile::tempdir().unwrap();
    let page = dir.path().join("graded.pdf");
    pdf(&page, 200);
    let photo = dir.path().join("photo.png");
    ::image::RgbaImage::from_pixel(400, 300, ::image::Rgba([20, 120, 220, 255]))
        .save(&photo)
        .unwrap();
    let past = SystemTime::now() - Duration::from_secs(3600);
    for path in [&page, &photo] {
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(past)
            .unwrap();
        let tagged = Command::new("/usr/bin/xattr")
            .args(["-w", "org.example.grade", "B+"])
            .arg(path)
            .status()
            .unwrap();
        assert!(tagged.success());
    }
    let before: Vec<_> = [&page, &photo].iter().map(|path| state(path)).collect();
    let accessed = |path: &Path| std::fs::metadata(path).unwrap().accessed().unwrap();
    let old = SystemTime::UNIX_EPOCH + Duration::from_secs(86400);
    let mut stamps = Vec::new();
    for path in [&page, &photo] {
        std::fs::File::open(path)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_accessed(old))
            .unwrap();
        assert_eq!(accessed(path), old);
        stamps.push({
            use std::os::unix::fs::MetadataExt;
            let m = std::fs::metadata(path).unwrap();
            (m.ctime(), m.ctime_nsec())
        });
    }
    let temp = std::env::temp_dir();
    let temp_before = names(&temp);
    let store = prev_store::versions::VersionStore::default_location();
    let versions = |path: &Path| store.as_ref().map(|store| store.list(path).len());
    let kept_before = (versions(&page), versions(&photo));

    // Production clears the child environment. Give only this fixture's
    // helper the same isolated system-temp location as its parent.
    use std::os::unix::fs::PermissionsExt;
    let launcher = dir.path().join("fixture-helper");
    let real = dir.path().join("prev-helper-executable");
    std::os::unix::fs::symlink(PREV, &real).unwrap();
    std::fs::write(&launcher, "#!/bin/sh\nbase=${0%/*}\nexport TMPDIR=${base%/*}\nexec \"$base/prev-helper-executable\" \"$@\"\n").unwrap();
    std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o700)).unwrap();
    let beside = names(dir.path());
    let preview = |path: &Path| {
        let path = path.canonicalize().unwrap();
        preview_helper::picture_at(
            &launcher,
            &path,
            Identity::at(&path).unwrap(),
            &AtomicBool::new(false),
        )
        .unwrap()
    };

    assert!(matches!(preview(&page), Outcome::Picture { .. }));
    assert!(matches!(preview(&photo), Outcome::Picture { .. }));

    for (path, stamp) in [&page, &photo].into_iter().zip(stamps) {
        assert_eq!(accessed(path), old, "preview changed access time");
        assert_eq!(
            {
                use std::os::unix::fs::MetadataExt;
                let m = std::fs::metadata(path).unwrap();
                (m.ctime(), m.ctime_nsec())
            },
            stamp
        );
    }
    let after: Vec<_> = [&page, &photo].iter().map(|path| state(path)).collect();
    assert_eq!(after, before);
    assert_eq!(names(dir.path()), beside);
    assert_eq!(names(&temp), temp_before);
    assert_eq!((versions(&page), versions(&photo)), kept_before);
}

/// Everything under `dir`, with each entry's size and modification time.
fn listing(dir: &Path) -> Vec<(PathBuf, u64, Option<SystemTime>)> {
    let mut found = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            let Ok(metadata) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if metadata.is_dir() {
                stack.push(path.clone());
            }
            found.push((path, metadata.len(), metadata.modified().ok()));
        }
    }
    found.sort();
    found
}

/// Run as prev runs it, with nothing on its standard input, the helper
/// exits at once with the one result for an empty file and says nothing
/// else: it never starts the interface, claims prev's single instance or
/// touches prev's own folders.
#[test]
fn the_helper_starts_nothing_of_prev() {
    let _serial = one_at_a_time();
    let folders: Vec<PathBuf> = [
        prev_store::paths::config_dir(),
        prev_store::paths::data_dir(),
        prev_store::paths::state_dir(),
        prev_store::paths::cache_dir(),
        prev_store::paths::runtime_dir(),
    ]
    .into_iter()
    .flatten()
    .collect();
    let before: Vec<_> = folders.iter().map(|folder| listing(folder)).collect();
    // First launch of a freshly linked ~286 MB debug binary incurs a one-time
    // macOS AMFI/syspolicyd CDHash scan (~2.4 s wall time) on the new inode;
    // verify the cold launch still exits cleanly without touching prev's folders,
    // then verify a warm invocation completes well under 2 seconds (~15 ms).
    let cold_start = Instant::now();
    let output = Command::new(PREV)
        .args([preview_helper::ARG, "pdf"])
        .stdin(Stdio::null())
        .env_clear()
        .current_dir("/")
        .output()
        .unwrap();
    assert!(cold_start.elapsed() < Duration::from_secs(10));
    assert!(output.status.success());
    assert_eq!(output.stdout, Outcome::Empty.encode());
    assert!(output.stderr.is_empty(), "{:?}", output.stderr);
    let after: Vec<_> = folders.iter().map(|folder| listing(folder)).collect();
    assert_eq!(after, before);
    assert_eq!(running(&format!("{PREV} {}", preview_helper::ARG)), "");

    let warm_start = Instant::now();
    let warm = Command::new(PREV)
        .args([preview_helper::ARG, "pdf"])
        .stdin(Stdio::null())
        .env_clear()
        .current_dir("/")
        .output()
        .unwrap();
    assert!(warm_start.elapsed() < Duration::from_secs(2));
    assert!(warm.status.success());
    assert_eq!(warm.stdout, Outcome::Empty.encode());
    assert!(warm.stderr.is_empty(), "{:?}", warm.stderr);
}

/// The CRC-32 PNG chunks end with.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// The most memory this process, or the largest helper it has started,
/// has held, in bytes.
#[allow(unsafe_code)]
fn peak(children: bool) -> u64 {
    #[repr(C)]
    struct Rusage {
        times: [i64; 4],
        maxrss: i64,
        rest: [i64; 13],
    }
    unsafe extern "C" {
        fn getrusage(who: i32, usage: *mut Rusage) -> i32;
    }
    let mut usage = Rusage {
        times: [0; 4],
        maxrss: 0,
        rest: [0; 13],
    };
    // SAFETY: a `struct rusage`, written by the kernel.
    unsafe { getrusage(if children { -1 } else { 0 }, &raw mut usage) };
    usage.maxrss as u64
}

/// Makes previews of the files in `PREV_MEASURE_DIR` through the real
/// path, one at a time, and prints the peak memory of this process (the
/// app's side) and of the largest helper, and each file's access time
/// before and after.
#[test]
#[ignore = "measures; run by hand"]
fn measure_previews() {
    let Some(dir) = std::env::var_os("PREV_MEASURE_DIR") else {
        return;
    };
    let only = std::env::var("PREV_MEASURE_ONLY").ok();
    let access = |path: &Path| {
        use std::os::unix::fs::MetadataExt;
        let metadata = std::fs::metadata(path).unwrap();
        (metadata.atime(), metadata.atime_nsec())
    };
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| only.as_deref().is_none_or(|only| path.ends_with(only)))
        .collect();
    paths.sort();
    let parent_before = peak(false);
    for path in &paths {
        let before = access(path);
        let start = Instant::now();
        let made = preview(path);
        println!(
            "{}: {} in {:?}; access time {:?} -> {:?}; largest helper so far {} MiB",
            path.file_name().unwrap().to_string_lossy(),
            kind(&made.outcome),
            start.elapsed(),
            before,
            access(path),
            peak(true) / (1024 * 1024)
        );
    }
    println!(
        "this process: {} MiB before, {} MiB after",
        parent_before / (1024 * 1024),
        peak(false) / (1024 * 1024)
    );
}

/// Whether the process `pid` is still there.
fn alive(pid: &str) -> bool {
    Command::new("/bin/kill")
        .args(["-0", pid])
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success()
}

/// Hold the child's input open through parent death. A stopped child's
/// watcher cannot execute until it resumes. Signal only our fixture PID.
#[test]
fn a_helper_ends_after_parent_death_as_soon_as_it_can_run() {
    let _serial = one_at_a_time();
    for suspend in [false, true] {
        let (input, held) = std::io::pipe().unwrap();
        let script = if suspend {
            r#"exec 3<&0; "$0" --preview-helper png <&3 >/dev/null 2>&1 & child=$!; i=0; while [ "$(/bin/ps -p "$child" -o comm=)" != "$0" ]; do i=$((i+1)); if [ "$i" -gt 100 ]; then kill -KILL "$child"; wait "$child"; exit 1; fi; sleep 0.02; done; kill -STOP "$child"; echo "$child""#
        } else {
            r#"exec 3<&0; "$0" --preview-helper png <&3 >/dev/null 2>&1 & echo $!; sleep 0.5"#
        };
        let output = Command::new("/bin/sh")
            .args(["-c", script, PREV])
            .stdin(input)
            .stderr(Stdio::null())
            .output()
            .unwrap();
        let pid = String::from_utf8(output.stdout).unwrap().trim().to_owned();
        assert!(pid.parse::<u32>().is_ok(), "{pid:?}");
        if suspend {
            assert!(alive(&pid));
            assert!(
                Command::new("/bin/kill")
                    .args(["-CONT", &pid])
                    .status()
                    .unwrap()
                    .success()
            );
        }
        let start = Instant::now();
        while alive(&pid) && start.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let left = alive(&pid);
        if left {
            let _ = Command::new("/bin/kill").args(["-9", &pid]).status();
        }
        drop(held);
        assert!(!left, "fixture child persisted after it could run");
    }
}

/// A helper that cannot set its limits decodes nothing: here its parent
/// set a lower processor time limit than the helper's, which the helper
/// cannot raise. Without it, the same helper makes the picture.
#[test]
fn a_helper_that_cannot_set_its_limits_decodes_nothing() {
    let _serial = one_at_a_time();
    let dir = tempfile::tempdir().unwrap();
    let photo = dir.path().join("photo.jpg");
    ::image::RgbImage::from_pixel(400, 300, ::image::Rgb([20, 120, 220]))
        .save(&photo)
        .unwrap();
    let helped = |script: &str| {
        let output = Command::new("/bin/sh")
            .args(["-c", script, PREV])
            .stdin(std::fs::File::open(&photo).unwrap())
            .stderr(Stdio::null())
            .output()
            .unwrap();
        Outcome::decode(&output.stdout)
    };
    // Twenty seconds allows the helper's ten; five does not.
    assert_eq!(
        kind(&helped(r#"ulimit -t 20 && exec "$0" --preview-helper jpg"#)),
        "Picture 325x244"
    );
    assert_eq!(
        helped(r#"ulimit -t 5 && exec "$0" --preview-helper jpg"#),
        Outcome::Failed
    );
}

/// A job no longer wanted, or out of time, before its helper starts never
/// starts it, and one no longer wanted before the file is opened never
/// opens it. The job's time counts from its first look at the file.
#[test]
fn a_job_stopped_or_late_before_its_helper_starts_starts_none() {
    let _serial = one_at_a_time();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("graded.pdf");
    pdf(&path, 100);
    let marker = dir.path().join("started");
    // A stand-in that leaves a mark if it ever starts.
    let stand_in = Helper {
        program: PathBuf::from("/usr/bin/touch"),
        args: vec![marker.clone().into()],
    };
    let mut opened = false;
    let made = preview_helper::preview(
        &path,
        &stand_in,
        &AtomicBool::new(true),
        Hooks {
            opened: Some(&mut || opened = true),
            done: None,
        },
    );
    assert_eq!(made.outcome, Outcome::Failed);
    assert!(!opened && made.identity.is_none());
    assert!(!marker.exists());

    let cancel = AtomicBool::new(false);
    let made = preview_helper::preview(
        &path,
        &stand_in,
        &cancel,
        Hooks {
            opened: Some(&mut || cancel.store(true, std::sync::atomic::Ordering::Relaxed)),
            done: None,
        },
    );
    assert_eq!(made.outcome, Outcome::Failed);
    assert!(!marker.exists());

    let start = Instant::now();
    let made = preview_helper::preview(
        &path,
        &stand_in,
        &AtomicBool::new(false),
        Hooks {
            opened: Some(&mut || {
                std::thread::sleep(preview_helper::TIMEOUT + Duration::from_millis(100))
            }),
            done: None,
        },
    );
    assert_eq!(made.outcome, Outcome::Failed);
    assert!(!marker.exists());
    assert!(start.elapsed() < preview_helper::TIMEOUT + Duration::from_secs(1));

    // Otherwise the stand-in starts.
    let made = preview_helper::preview(&path, &stand_in, &AtomicBool::new(false), Hooks::default());
    assert_eq!(made.outcome, Outcome::Failed);
    assert!(marker.exists());
}

#[test]
fn start_window_jobs_use_the_requested_file_and_preserve_its_times() {
    let _serial = one_at_a_time();
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let path = root.join("student.pdf");
    pdf(&path, 200);
    let old = SystemTime::UNIX_EPOCH + Duration::from_secs(86400);
    std::fs::File::open(&path)
        .unwrap()
        .set_times(std::fs::FileTimes::new().set_accessed(old))
        .unwrap();
    let expected = Identity::at(&path).unwrap();
    let cancel = AtomicBool::new(false);
    let program = Path::new(PREV);
    assert_eq!(
        preview_helper::inspect_paths(program, std::slice::from_ref(&path), &cancel),
        [Some(expected)]
    );
    let made = preview_helper::picture_at(program, &path, expected, &cancel).unwrap();
    assert!(red(&made) > 190);
    assert_eq!(std::fs::metadata(&path).unwrap().accessed().unwrap(), old);
    for chain in [true, false] {
        let s = preview_helper::snapshot_at(program, &path, chain).unwrap();
        assert_eq!(s.file, expected);
        assert_eq!(s.folders.is_empty(), !chain);
        assert_eq!(std::fs::metadata(&path).unwrap().accessed().unwrap(), old);
    }
    assert_eq!(Identity::at(&path), Some(expected));
    let link = root.join("link.pdf");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    assert_eq!(
        preview_helper::inspect_paths(program, std::slice::from_ref(&link), &cancel),
        [None]
    );
    assert!(preview_helper::picture_at(program, &link, expected, &cancel).is_err());
    pdf(&path, 11);
    assert!(preview_helper::picture_at(program, &path, expected, &cancel).is_err());
}

#[test]
fn a_stalled_row_check_keeps_its_prefix_and_checks_the_following_row() {
    use std::os::unix::fs::PermissionsExt;
    let _serial = one_at_a_time();
    let dir = tempfile::tempdir().unwrap();
    let stub = dir.path().join("metadata-fixture");
    let id = Identity::of(&std::fs::metadata(dir.path()).unwrap());
    let record = serde_json::to_string(&Some(id)).unwrap();
    let script = format!(
        r#"#!/bin/sh
[ "$#" = 2 ] || exit 1
first=$(/usr/bin/tr '\000' '\n' | /usr/bin/head -n 1)
printf '%s\n' '{record}'
if [ "$first" = first ]; then exec /bin/sleep 15; fi
"#
    );
    std::fs::write(&stub, script).unwrap();
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o700)).unwrap();
    let rows = ["first", "slow", "last"].map(PathBuf::from);
    assert_eq!(
        preview_helper::inspect_paths(&stub, &rows, &AtomicBool::new(false)),
        [Some(id), None, Some(id)]
    );
}

/// Start shows an SVG as the drawing it is: the helper draws it fitted to the
/// preview's bounds, clear where the drawing is clear so Start can put it on
/// its paper, and light marks on a clear canvas on the viewer's dark backdrop.
#[test]
fn svg_drawings_get_their_previews() {
    let _serial = one_at_a_time();
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, bytes: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    };
    let diagram = write(
        "pathway.svg",
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="200">
            <circle cx="200" cy="100" r="60" fill="#b8573b"/></svg>"##,
    );
    let made = preview(&diagram);
    let Outcome::Picture {
        width,
        height,
        pages,
        ref pixels,
    } = made.outcome
    else {
        panic!("{}", kind(&made.outcome))
    };
    assert_eq!((width, height, pages), (344, 172, 0));
    assert_eq!(pixels[3], 0, "the corner is clear, for Start's paper");
    assert!(red(&made.outcome) > 150, "the drawing is in the middle");

    let icon = write(
        "white-icon.svg",
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
            <circle cx="50" cy="50" r="20" fill="#ffffff"/></svg>"##,
    );
    let Outcome::Picture { ref pixels, .. } = preview(&icon).outcome else {
        panic!("white icon gave no picture")
    };
    assert_eq!(&pixels[..4], &[0x14, 0x15, 0x17, 255], "light ink on the dark backdrop");

    let linked = write(
        "linked.svg",
        &format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="40" height="40"><image width="40" height="40" xlink:href="{}"/></svg>"#,
            diagram.display()
        ),
    );
    // A drawing that only links to another file draws nothing of it.
    match preview(&linked).outcome {
        Outcome::Picture { ref pixels, .. } => assert!(
            pixels.chunks_exact(4).all(|pixel| pixel[3] == 0),
            "a linked picture was read"
        ),
        Outcome::Failed => {}
        other => panic!("{}", kind(&other)),
    }
    assert_eq!(running(PREV), "");
}
