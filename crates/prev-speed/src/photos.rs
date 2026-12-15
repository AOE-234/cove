//! The photo window, headless: the same edits and exports every time
//! through the calls the app makes, so that two builds can be compared
//! byte for byte; and the time to a sharp photo and to every sidebar
//! thumbnail. Only made-up photos are touched, copied into the output
//! folder. Run with HOME (and the XDG folders) pointed somewhere made up:
//! the photo window keeps original versions in its data folder.
//!
//! Only public calls that exist in every build compared are used, so this
//! file also builds against older commits.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use iced::futures::{FutureExt, StreamExt};
use prev::image::canvas::CanvasEvent;
use prev::image::window::{Edit, ImageWindow, Message, Source};
use prev::pdf::viewer::editing::{AgentEdit, EditMessage};
use prev_image::edit::{ColorAdjust, CropRect, Operation};
use prev_image::encode::SaveFormat;
use prev_image::format::ImageFormat;
use prev_pdf::annotation::{Annotation, Kind, Rgb};
use prev_pdf::geometry::Rect;

const VIEW: (f32, f32) = (1728.0, 1070.0);
const DEVICE_SCALE: f32 = 2.0;
/// How long with nothing arriving before a step is taken as finished
/// even though some task has not ended.
const IDLE: Duration = Duration::from_secs(15);

type Streams = iced::futures::stream::SelectAll<
    iced::futures::stream::BoxStream<'static, iced_runtime::Action<Message>>,
>;

/// A window and the tasks it started, run as the app runs them, with the
/// GPU's answers left out.
struct Driver {
    window: ImageWindow,
    streams: Streams,
    started: Instant,
    /// What arrived, and when: (message kind, image, detail, time).
    seen: Vec<(&'static str, usize, String, Duration)>,
}

impl Driver {
    fn open(files: Vec<(PathBuf, Source)>) -> Self {
        let started = Instant::now();
        let (window, task) = ImageWindow::open(files);
        let mut driver = Self {
            window,
            streams: iced::futures::stream::SelectAll::new(),
            started,
            seen: Vec::new(),
        };
        driver.push(task);
        let task = driver.window.set_device_scale(DEVICE_SCALE);
        driver.push(task);
        driver.send(Message::Canvas(CanvasEvent::ViewChanged {
            x: 0.0,
            y: 0.0,
            width: VIEW.0,
            height: VIEW.1,
        }));
        driver
    }

    fn push(&mut self, task: iced::Task<Message>) {
        if let Some(stream) = iced_runtime::task::into_stream(task) {
            self.streams.push(stream);
        }
    }

    fn send(&mut self, message: Message) {
        // Count accepted pixels, not a stale decode or a failed fitted copy.
        #[cfg(feature = "early")]
        let candidate = match &message {
            Message::FittedReady(index, ..)
            | Message::Early(index, ..)
            | Message::Loaded(index, ..)
                if !self.window.has_thumbnail(*index) =>
            {
                Some(*index)
            }
            _ => None,
        };
        let task = self.window.update(message);
        #[cfg(feature = "early")]
        if let Some(index) = candidate
            && self.window.has_thumbnail(index)
        {
            self.seen
                .push(("thumbnail", index, "ok".into(), self.started.elapsed()));
        }
        self.push(task);
    }

    fn note(&mut self, message: &Message) {
        let at = self.started.elapsed();
        let entry = match message {
            #[cfg(not(feature = "early"))]
            Message::Loaded(index, result) => Some(("loaded", *index, ok(result))),
            #[cfg(feature = "early")]
            Message::Loaded(index, _, result) => Some(("loaded", *index, ok(result))),
            #[cfg(not(feature = "early"))]
            Message::LevelReady(index, level, handle) => Some((
                "level",
                *index,
                format!("{level} {}", if handle.is_some() { "ok" } else { "none" }),
            )),
            #[cfg(feature = "early")]
            Message::LevelReady(index, _, _, level, handle) => Some((
                "level",
                *index,
                format!("{level} {}", if handle.is_some() { "ok" } else { "none" }),
            )),
            Message::Saved(index, _, result) => Some(("saved", *index, ok(result))),
            Message::Exported(index, _, result) => Some(("exported", *index, ok(result))),
            Message::MarkupExported(index, _, _, result) => Some(("exported", *index, ok(result))),
            Message::MarkupMade(index, _, result) => Some(("markup", *index, ok(result))),
            #[cfg(feature = "early")]
            Message::Early(index, _, thumbnail, made) => Some((
                if *thumbnail {
                    "early-thumbnail"
                } else {
                    "early"
                },
                *index,
                if made.is_some() { "ok" } else { "none" }.to_owned(),
            )),
            _ => None,
        };
        if let Some((kind, index, detail)) = entry {
            self.seen.push((kind, index, detail, at));
        }
    }

    /// Runs everything under way until nothing is left or nothing has
    /// arrived for [`IDLE`].
    fn settle(&mut self) {
        let mut last = Instant::now();
        loop {
            match self.streams.next().now_or_never() {
                Some(Some(iced_runtime::Action::Output(message))) => {
                    self.note(&message);
                    // An edit's full render is shown once the GPU has it;
                    // with no GPU here, answer as a GPU that took none,
                    // so the window moves on as it would on screen.
                    let shown = match &message {
                        Message::FullRendered(index, load, generation, frame, _) => Some(
                            Message::FullAllocated(*index, *load, *generation, frame.clone(), None),
                        ),
                        _ => None,
                    };
                    self.send(message);
                    if let Some(shown) = shown {
                        self.send(shown);
                    }
                    last = Instant::now();
                }
                // GPU uploads and the like are let go at once: one held
                // waits for an answer forever.
                Some(Some(_)) => last = Instant::now(),
                Some(None) => return,
                None => {
                    if last.elapsed() > IDLE {
                        eprintln!("  (a task still running after {IDLE:?} idle; carrying on)");
                        return;
                    }
                    std::thread::sleep(Duration::from_micros(300));
                }
            }
        }
    }

    fn first(&self, kind: &str, index: usize) -> Option<&(&'static str, usize, String, Duration)> {
        self.seen
            .iter()
            .find(|(k, i, detail, _)| *k == kind && *i == index && detail.starts_with("ok"))
    }
}

fn ok<T, E: std::fmt::Display>(result: &Result<T, E>) -> String {
    match result {
        Ok(_) => "ok".into(),
        Err(error) => format!("error: {error}"),
    }
}

fn source(path: &Path) -> Source {
    let format = match path.extension().and_then(|e| e.to_str()) {
        Some("heic") => ImageFormat::Heif,
        Some("jpg") => ImageFormat::Jpeg,
        other => panic!("not a photo: {other:?}"),
    };
    Source::Raster(format)
}

fn jpeg() -> SaveFormat {
    prev::image::editor::format_for_choice("jpeg", "high").expect("JPEG")
}

fn marked(id: &str, kind: Kind, rect: Rect) -> Annotation {
    let mut annotation = Annotation::new(id, kind, rect);
    annotation.style.color = Some(Rgb::new(0.85, 0.1, 0.1));
    annotation.author = Some("Teacher".into());
    annotation
}

#[derive(Clone, Copy)]
enum Step {
    Turn(u8),
    Crop,
    Colour,
    Markup,
}

/// Each scenario: its name, its edits in order, and the formats exported
/// after them.
const SCENARIOS: &[(&str, &[Step], &[&str])] = &[
    ("plain", &[], &["jpeg", "png"]),
    ("turn-right", &[Step::Turn(1)], &["png"]),
    ("turn-left", &[Step::Turn(3)], &["jpeg"]),
    ("crop", &[Step::Crop], &["jpeg"]),
    ("colour", &[Step::Colour], &["jpeg", "png"]),
    ("markup", &[Step::Markup], &["jpeg", "png"]),
    (
        "all",
        &[Step::Turn(1), Step::Crop, Step::Colour, Step::Markup],
        &["jpeg", "png"],
    ),
];

fn apply(driver: &mut Driver, step: Step) {
    match step {
        Step::Turn(turns) => driver.send(Message::Edit(Edit::Apply(Operation::Rotate(turns)))),
        Step::Crop => {
            let (width, height) = driver.window.edited_size().expect("a size");
            driver.send(Message::Edit(Edit::Apply(Operation::Crop(CropRect {
                x: width / 8,
                y: height / 10,
                width: width / 2,
                height: height / 2,
            }))));
        }
        Step::Colour => driver.send(Message::Edit(Edit::Apply(Operation::Color(ColorAdjust {
            exposure: 0.3,
            contrast: 0.2,
            saturation: 1.2,
            temperature: 0.1,
            sharpness: 0.5,
            ..ColorAdjust::default()
        })))),
        Step::Markup => {
            driver.send(Message::ToggleMarkup);
            driver.settle();
            let mut comment = marked(
                "text-1",
                Kind::FreeText,
                Rect::new(30.0, 90.0, 220.0, 140.0),
            );
            comment.contents = "Good — check the label.".into();
            for annotation in [
                marked("box-1", Kind::Square, Rect::new(20.0, 20.0, 160.0, 80.0)),
                comment,
            ] {
                driver.send(Message::Markup(
                    0,
                    prev::pdf::window::Message::Edit(EditMessage::Agent(Box::new(
                        AgentEdit::Add {
                            page: 0,
                            annotation,
                        },
                    ))),
                ));
                driver.settle();
            }
        }
    }
    driver.settle();
}

/// Every scenario on a fresh copy of every photo in `photos` and of the
/// 12 MP photos in `fixtures`; what was saved in place and exported is
/// written to `out`, and what happened to `out/log.txt`'s neighbour,
/// `out/../<out name>.log`.
pub fn save(photos: &Path, fixtures: &Path, out: &Path) {
    std::fs::create_dir_all(out.join("work")).expect("output folder");
    let mut files: Vec<PathBuf> = std::fs::read_dir(photos)
        .expect("photo fixtures")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| {
            matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("heic" | "jpg")
            )
        })
        .collect();
    // 48 MP photos are shown from a reduced copy, which the photo
    // engine's copy stands for in builds that have it.
    for name in [
        "photo-12mp.heic",
        "photo-12mp.jpg",
        "photo-48mp.heic",
        "photo-48mp.jpg",
    ] {
        files.push(fixtures.join(name));
    }
    files.sort();
    let mut log = String::new();
    let mut failures = 0;
    for file in &files {
        let name = file
            .file_name()
            .expect("name")
            .to_string_lossy()
            .into_owned();
        for (scenario, steps, exports) in SCENARIOS {
            let folder = out.join("work").join(scenario);
            std::fs::create_dir_all(&folder).expect("work folder");
            let working = folder.join(&name);
            std::fs::copy(file, &working).expect("copy photo");
            let mut driver = Driver::open(vec![(working.clone(), source(&working))]);
            driver.settle();
            for step in *steps {
                apply(&mut driver, *step);
            }
            for choice in *exports {
                let format = if *choice == "png" {
                    SaveFormat::Png
                } else {
                    jpeg()
                };
                let extension = if *choice == "png" { "png" } else { "jpg" };
                let target = out.join(format!("{name}-{scenario}-export.{extension}"));
                let task = driver.window.export_to(target, format, choice, None);
                driver.push(task);
                driver.settle();
            }
            // What the autosave wrote over the working copy, if anything.
            std::fs::copy(
                &working,
                out.join(format!("{name}-{scenario}-saved-in-place")),
            )
            .expect("keep the working copy");
            let notes: Vec<String> = driver
                .seen
                .iter()
                .filter(|(kind, ..)| matches!(*kind, "saved" | "exported" | "markup"))
                .map(|(kind, _, detail, _)| format!("{kind} {detail}"))
                .collect();
            let exported = notes.iter().filter(|n| *n == "exported ok").count();
            if exported != exports.len() {
                failures += 1;
            }
            log.push_str(&format!("{name} {scenario}: {}\n", notes.join(", ")));
            // Whether the photo engine's copy took part (stdout only, so
            // the logs of two builds still compare).
            let early: Vec<String> = driver
                .seen
                .iter()
                .filter(|(kind, ..)| kind.starts_with("early") || *kind == "level")
                .map(|(kind, _, detail, _)| format!("{kind} {detail}"))
                .collect();
            println!(
                "{name} {scenario}: {} [{}]",
                notes.join(", "),
                early.join(", ")
            );
        }
    }
    let log_path = out.with_extension("log");
    std::fs::write(&log_path, &log).expect("write log");
    println!(
        "written to {}; {failures} scenario(s) without every export",
        out.display()
    );
}

fn percentile(values: &mut [f64], share: f64) -> f64 {
    if values.is_empty() {
        return f64::NAN;
    }
    values.sort_by(f64::total_cmp);
    values[((values.len() - 1) as f64 * share).round() as usize]
}

/// For each folder in `folders` (named size-format-count), opens every
/// photo in one window, as opening a folder does, and times the first
/// picture, the sharp picture and the last sidebar thumbnail.
pub fn time(folders: &Path, rounds: usize) {
    let mut names: Vec<PathBuf> = std::fs::read_dir(folders)
        .expect("folders")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.is_dir())
        .collect();
    names.sort_by_key(|path| {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let mut parts = name.split('-');
        let size: u32 = parts
            .next()
            .unwrap()
            .trim_end_matches("mp")
            .parse()
            .unwrap_or(0);
        let format = parts.next().unwrap_or("").to_owned();
        let count: u32 = parts.next().unwrap_or("0").parse().unwrap_or(0);
        (format, size, count)
    });
    println!(
        "times from opening, median of {rounds} (lowest–highest); 'sharp' is the photo at full detail for a full-screen window; GPU upload not counted"
    );
    let mut results: BTreeMap<String, HashMap<&str, Vec<f64>>> = BTreeMap::new();
    for round in 0..rounds {
        for folder in &names {
            let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
                .expect("folder")
                .map(|entry| entry.expect("entry").path())
                .collect();
            files.sort();
            let count = files.len();
            let mut driver = Driver::open(
                files
                    .iter()
                    .map(|path| (path.clone(), source(path)))
                    .collect(),
            );
            driver.settle();
            let ms = |at: Duration| at.as_secs_f64() * 1000.0;
            let loaded = driver.first("loaded", 0).map(|e| e.3);
            let early = driver.first("early", 0).map(|e| e.3);
            let sharp = match (loaded, early) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            let first_thumbnail = driver.first("early-thumbnail", 0).map(|e| e.3);
            let first_picture = [sharp, first_thumbnail].into_iter().flatten().min();
            let thumbnails: Option<Vec<Duration>> = (0..count)
                .map(|index| {
                    #[cfg(feature = "early")]
                    let event = "thumbnail";
                    #[cfg(not(feature = "early"))]
                    let event = "loaded";
                    driver.first(event, index).map(|e| e.3)
                })
                .collect();
            let full_decodes = driver
                .seen
                .iter()
                .filter(|(kind, _, detail, _)| *kind == "loaded" && detail == "ok")
                .count();
            let name = folder.file_name().unwrap().to_string_lossy().into_owned();
            let entry = results.entry(name.clone()).or_default();
            if let Some(at) = first_picture {
                entry.entry("first").or_default().push(ms(at));
            }
            if let Some(at) = sharp {
                entry.entry("sharp").or_default().push(ms(at));
            }
            if let Some(all) = thumbnails.and_then(|all| all.into_iter().max()) {
                entry.entry("thumbnails").or_default().push(ms(all));
            }
            entry
                .entry("decodes")
                .or_default()
                .push(full_decodes as f64);
            if let (Some(early), Some(loaded)) = (early, loaded) {
                entry
                    .entry("handover")
                    .or_default()
                    .push(ms(loaded) - ms(early));
            }
            if let Some(loaded) = loaded {
                entry.entry("own").or_default().push(ms(loaded));
            }
            if round == 0 {
                eprintln!("  {name}: done");
            }
        }
    }
    for (name, values) in results {
        let mut line = format!("{name:16}");
        for (key, label) in [
            ("first", "first picture"),
            ("sharp", "sharp"),
            ("thumbnails", "all thumbnails"),
        ] {
            let mut list = values.get(key).cloned().unwrap_or_default();
            line.push_str(&format!(
                "  {label} {:7.0} ms ({:.0}–{:.0})",
                percentile(&mut list.clone(), 0.5),
                percentile(&mut list.clone(), 0.0),
                percentile(&mut list, 1.0)
            ));
        }
        for (key, label) in [("own", "prev's own view"), ("handover", "after the copy")] {
            if let Some(list) = values.get(key) {
                line.push_str(&format!(
                    "  {label} {:6.0} ms",
                    percentile(&mut list.clone(), 0.5)
                ));
            }
        }
        let mut decodes = values.get("decodes").cloned().unwrap_or_default();
        line.push_str(&format!(
            "  full decodes {:.0}",
            percentile(&mut decodes, 0.5)
        ));
        println!("{line}");
    }
}

/// This process's physical footprint in MiB, as the Mac's `footprint`
/// tool reports it. Freed large blocks the allocator keeps for reuse are
/// still counted, so one reading shows the high-water mark; memory kept
/// for good shows as growth from one open to the next.
fn resident_mib() -> f64 {
    let out = std::process::Command::new("footprint")
        .arg(std::process::id().to_string())
        .output()
        .expect("footprint");
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text
        .lines()
        .find(|line| line.contains("Footprint:"))
        .unwrap_or_default();
    let mut words = line
        .split_whitespace()
        .skip_while(|word| !word.ends_with("Footprint:"))
        .skip(1);
    let number: f64 = words
        .next()
        .and_then(|word| word.parse().ok())
        .unwrap_or(0.0);
    match words.next() {
        Some("GB") => number * 1024.0,
        Some("KB") => number / 1024.0,
        _ => number,
    }
}

/// Whether a photo's file contents are let go once both decoders have
/// finished: a small photo padded to 96 MiB of noise, so that its encoded
/// bytes outweigh everything else, is opened and closed ten times. Kept
/// bytes would add 96 MiB (192 with ImageIO's copy) at every open.
pub fn release(dir: &Path) {
    std::fs::create_dir_all(dir).expect("folder");
    println!("at start: {:.0} MiB", resident_mib());
    let path = dir.join("padded-96mib.jpg");
    let mut bytes = Vec::new();
    image::RgbImage::from_fn(1200, 800, |x, y| {
        image::Rgb([(x / 5) as u8, (y / 4) as u8, 90])
    })
    .write_to(
        &mut std::io::Cursor::new(&mut bytes),
        image::ImageFormat::Jpeg,
    )
    .expect("jpeg");
    // Padding that does not compress, as the Mac compresses idle memory.
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    while bytes.len() < 96 * 1024 * 1024 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        bytes.extend_from_slice(&state.to_le_bytes());
    }
    std::fs::write(&path, &bytes).expect("write");
    println!("padded photo made, held: {:.0} MiB", resident_mib());
    drop(bytes);
    let start = resident_mib();
    // Each step alone, its memory let go before the next.
    let read = std::fs::read(&path).expect("read");
    let held = resident_mib();
    drop(read);
    println!(
        "file read alone: {start:.0} → {held:.0} MiB while held, {:.0} MiB after",
        resident_mib()
    );
    #[cfg(target_os = "macos")]
    {
        for _ in 0..3 {
            let read = std::fs::read(&path).expect("read");
            let copy = prev_image::apple::copy(&std::sync::Arc::new(read), |(w, h)| w.max(h));
            assert!(copy.is_some());
            drop(copy);
            println!("Apple copy, all dropped: {:.0} MiB", resident_mib());
        }
    }
    let read = std::fs::read(&path).expect("read");
    let decoded = prev_image::decode::decode(&read, ImageFormat::Jpeg).expect("decode");
    drop(decoded);
    drop(read);
    println!("prev's decode, all dropped: {:.0} MiB", resident_mib());
    let before = resident_mib();
    for round in 1..=30 {
        let mut driver = Driver::open(vec![(path.clone(), source(&path))]);
        driver.settle();
        // Both decoders' threads have ended once the last message is in.
        std::thread::sleep(Duration::from_millis(300));
        let showing = resident_mib();
        let kinds: Vec<&str> = driver.seen.iter().map(|entry| entry.0).collect();
        drop(driver);
        let closed = resident_mib();
        println!(
            "round {round}: before {before:.0} MiB, photo showing {showing:.0} MiB (+{:.0}), window closed {closed:.0} MiB; arrived: {kinds:?}",
            showing - before
        );
    }
}
