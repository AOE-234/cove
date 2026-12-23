use super::Row;
use crossbeam_channel::{Receiver, RecvTimeoutError};
use prev_windows::files::{self, Facts};
use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

const CAP: usize = 5_000_000;
const BATCH: usize = 128;
const FILE: &str = "scroll-frames-v3.csv";
const FIELDS: &str = "build,session_utc_us,window,seq,last_input_us,previous_submit_us,frame_begin_us,update_start_us,update_end_us,update_total_us,messages,batches,last_batch_messages,layout_end_us,layout_total_us,draw_start_us,draw_end_us,submit_return_us,uploaded_tiles,rgba_bytes,thumbnails,page_bucket,windows";

pub(super) fn run(dir: PathBuf, build: &str, session: u64, rx: Receiver<Row>) {
    // Never serialize arbitrary build metadata from a source archive's BUILD file.
    let build = if valid_build(build.as_bytes()) {
        build
    } else {
        "unknown"
    };
    let header = format!("# prev-frame-v3 build={build}\n{FIELDS}\n");
    let mut batch = VecDeque::with_capacity(BATCH);
    let mut log = None;
    while let Ok(first) = rx.recv() {
        batch.push_back(first);
        while batch.len() < BATCH
            && !batch
                .back()
                .is_some_and(|r| r.previous != 0 && r.submitted.saturating_sub(r.previous) > 12_000)
        {
            match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(row) => batch.push_back(row),
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => break,
            }
        }
        let mut bytes = Vec::with_capacity(180 * batch.len());
        for r in batch.drain(..) {
            let s = r.stages;
            let numbers = [
                r.seq,
                r.input,
                r.previous,
                r.begin,
                s.update_start,
                s.update_end,
                s.update_us,
                s.messages as u64,
                s.batches as u64,
                s.last_batch as u64,
                s.layout_end,
                s.layout_us,
                r.draw_start,
                r.draw_end,
                r.submitted,
                r.tiles as u64,
                r.bytes as u64,
                r.sidebar.into(),
                r.bucket.into(),
                r.windows as u64,
            ]
            .map(|number| number.to_string())
            .join(",");
            let _ = writeln!(bytes, "{build},{session},{},{numbers}", r.window);
        }
        let log = match &mut log {
            Some(log) => log,
            slot @ None => match Log::open(&dir) {
                Ok(log) => slot.insert(log),
                Err(_) => return,
            },
        };
        if log.append(&header, &bytes, CAP).is_err() {
            return;
        }
    }
}

const LOCK: &str = "scroll-frames-v3.lock";

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// The folder the log is in. Its own permissions keep other people out.
struct Folder {
    path: PathBuf,
    file: File,
}

fn open_folder(path: &Path) -> io::Result<Folder> {
    let file = files::open_folder(path)?;
    let path = path.to_owned();
    Ok(Folder { path, file })
}

impl Folder {
    fn facts(&self) -> io::Result<Facts> {
        files::facts(&self.file)
    }

    fn open(&self, name: &str, new: bool) -> io::Result<File> {
        use std::os::windows::fs::OpenOptionsExt;
        // Others may read it, rename it and remove it, not write to it.
        const READ_OR_DELETE: u32 = 1 | 4;
        let mut options = File::options();
        files::no_follow(options.read(true).write(true).share_mode(READ_OR_DELETE));
        let file = options.create_new(new).open(self.path.join(name))?;
        private_file(&file)?;
        Ok(file)
    }
}

fn private_file(file: &File) -> io::Result<Facts> {
    let facts = files::facts(file)?;
    if !file.metadata()?.is_file() || facts.links != 1 {
        return Err(invalid("expected a regular file with one link"));
    }
    Ok(facts)
}

fn same_entry(path: &Path, handle: &Facts) -> io::Result<()> {
    let named = files::at(path)?.0;
    if (named.volume, named.id) != (handle.volume, handle.id) {
        return Err(invalid("recording destination changed"));
    }
    Ok(())
}

struct Log {
    path: PathBuf,
    dir: Folder,
    lock: File,
    file: File,
    new: bool,
}

impl Log {
    fn open(path: &Path) -> io::Result<Self> {
        let dir = open_folder(path)?;
        // New when it can be made, else the one already there.
        let open = |name| match dir.open(name, true) {
            Ok(file) => Ok((file, true)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                Ok((dir.open(name, false)?, false))
            }
            Err(e) => Err(e),
        };
        let (lock, _) = open(LOCK)?;
        lock.try_lock().map_err(io::Error::from)?;
        let (file, new) = open(FILE)?;
        Ok(Self {
            path: path.into(),
            dir,
            lock,
            file,
            new,
        })
    }

    fn append(&mut self, header: &str, rows: &[u8], cap: usize) -> io::Result<()> {
        same_entry(&self.path, &self.dir.facts()?)?;
        same_entry(&self.path.join(LOCK), &private_file(&self.lock)?)?;
        let meta = private_file(&self.file)?;
        same_entry(&self.path.join(FILE), &meta)?;
        let reserved = header.len() + rows.len();
        if reserved > cap {
            return Err(invalid("batch exceeds recording capacity"));
        }
        let f = &mut self.file;
        let size = meta.len;
        if self.new && size == 0 {
            self.new = false;
            f.write_all(header.as_bytes())?;
            f.write_all(rows)?;
            return f.flush();
        }
        self.new = false;
        // Check the full two-line signature before touching an existing file.
        f.rewind()?;
        let mut prefix = Vec::new();
        (&mut *f)
            .take((FIELDS.len() + 80) as u64)
            .read_to_end(&mut prefix)?;
        let mut lines = prefix.split_inclusive(|b| *b == b'\n');
        let recorded = lines
            .next()
            .and_then(|l| l.strip_prefix(b"# prev-frame-v3 build="))
            .and_then(|l| l.strip_suffix(b"\n"));
        if !recorded.is_some_and(valid_build)
            || lines.next().and_then(|l| l.strip_suffix(b"\n")) != Some(FIELDS.as_bytes())
        {
            return Err(invalid("unrelated or damaged recording"));
        }
        let mut last = [0];
        f.seek(SeekFrom::End(-1))?;
        f.read_exact(&mut last)?;
        if prefix.starts_with(header.as_bytes())
            && &last == b"\n"
            && size <= (cap - rows.len()) as u64
        {
            f.write_all(rows)?;
            return f.flush();
        }

        let keep = (cap * 3 / 4).min(cap - reserved);
        let offset = size.saturating_sub(keep as u64);
        f.seek(SeekFrom::Start(offset))?;
        let mut tail = Vec::new();
        (&mut *f).take(keep as u64).read_to_end(&mut tail)?;
        let mut rotated = Vec::with_capacity(reserved + tail.len());
        rotated.extend_from_slice(header.as_bytes());
        for line in tail
            .split_inclusive(|b| *b == b'\n')
            .skip(usize::from(offset != 0))
        {
            if let Some(body) = line.strip_suffix(b"\n")
                && valid_row(body)
            {
                rotated.extend_from_slice(line);
            }
        }
        rotated.extend_from_slice(rows);
        f.rewind()?;
        // Truncate first so even an interrupted rewrite has no stale suffix.
        f.set_len(0)?;
        f.write_all(&rotated)?;
        f.flush()
    }
}

/// The build, then a number in every other field.
fn valid_row(body: &[u8]) -> bool {
    let mut fields = body.split(|b| *b == b',');
    fields.next().is_some_and(valid_build)
        && fields.clone().count() == FIELDS.split(',').count() - 1
        && fields.all(|field| !field.is_empty() && field.iter().all(u8::is_ascii_digit))
}

fn valid_build(value: &[u8]) -> bool {
    let hex = value.strip_suffix(b"+").unwrap_or(value);
    value == b"unknown" || ((7..=40).contains(&hex.len()) && hex.iter().all(u8::is_ascii_hexdigit))
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "Only disposable test files")]
mod tests {
    use super::*;
    use crate::Stages;
    use iced_core::window::Id;
    use std::fs;
    fn row(seq: u64) -> Row {
        Row {
            window: Id::unique(),
            seq,
            input: 1,
            previous: 1,
            begin: 2,
            stages: Stages::default(),
            draw_start: 3,
            draw_end: 4,
            submitted: 15000,
            tiles: 1,
            bytes: 1048576,
            sidebar: false,
            bucket: 1,
            windows: 1,
        }
    }
    #[test]
    fn idle_consumer_creates_no_file_and_unknown_build_text_is_absent() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = crossbeam_channel::bounded(1);
        drop(tx);
        run(dir.path().into(), "abc1234", 1, rx);
        assert_eq!(dir.path().read_dir().unwrap().count(), 0);
        let (tx, rx) = crossbeam_channel::bounded(1);
        tx.try_send(row(1)).unwrap();
        drop(tx);
        run(dir.path().into(), "/Student/Private Essay.pdf", 7, rx);
        let logged = fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(!logged.contains("Student"));
        assert!(logged.starts_with("# prev-frame-v3 build=unknown\n"));
        let mut lines = logged.lines().skip(1);
        assert_eq!(
            lines.next().unwrap().split(',').count(),
            lines.next().unwrap().split(',').count()
        );
    }
    #[test]
    fn full_producer_returns_without_waiting_for_disk_or_a_reader() {
        let (tx, rx) = crossbeam_channel::bounded(1);
        tx.try_send(row(1)).unwrap();
        let start = std::time::Instant::now();
        for i in 2..10_002 {
            assert!(tx.try_send(row(i)).unwrap_err().is_full());
        }
        assert!(start.elapsed() < Duration::from_secs(2));
        assert_eq!(rx.try_recv().unwrap().seq, 1);
    }
    fn header(build: &str) -> String {
        format!("# prev-frame-v3 build={build}\n{FIELDS}\n")
    }

    fn data(build: &str, seq: usize) -> String {
        format!(
            "{build},{seq}{}\n",
            ",1".repeat(FIELDS.split(',').count() - 2)
        )
    }

    fn one_batch(path: &Path) {
        let (tx, rx) = crossbeam_channel::bounded(1);
        tx.send(row(1)).unwrap();
        // A stall row triggers an immediate batch. An error must return even
        // while a producer is still connected.
        let path = path.to_owned();
        let worker = std::thread::spawn(move || run(path, "abc1234", 1, rx));
        await_stop(&tx);
        worker.join().unwrap();
    }

    use std::os::windows::fs::{symlink_dir, symlink_file};

    fn id(file: &File) -> u64 {
        prev_windows::files::facts(file).unwrap().id
    }

    fn await_stop(tx: &crossbeam_channel::Sender<Row>) {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            if tx.try_send(row(2)).is_err_and(|e| e.is_disconnected()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!(
            "expected the writer to disconnect within five seconds, found it still accepting batches"
        );
    }

    #[test]
    fn rotation_preserves_newest_complete_rows_and_headers_on_build_change() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let mut log = Log::open(dir.path()).unwrap();
        let number = id(&log.file);
        let directory_time = fs::metadata(dir.path()).unwrap().modified().unwrap();
        for i in 0..500 {
            let build = if i < 250 { "aaa0000" } else { "bbb0000" };
            log.append(&header(build), data(build, i).as_bytes(), 1024)
                .unwrap();
            let m = fs::metadata(&path).unwrap();
            assert!(
                m.len() <= 1024,
                "expected at most 1024 bytes, found {}",
                m.len()
            );
            assert_eq!(
                id(&File::open(&path).unwrap()),
                number,
                "expected the original log file"
            );
        }
        let text = fs::read_to_string(path).unwrap();
        assert!(
            text.starts_with(&header("bbb0000")),
            "expected current header, found {text}"
        );
        assert!(
            text.ends_with(&(data("bbb0000", 498) + &data("bbb0000", 499))),
            "expected newest complete rows, found {text}"
        );
        assert_eq!(
            text.matches(FIELDS).count(),
            1,
            "expected one fields header"
        );
        assert!(
            !text.contains("aaa0000"),
            "expected old rows to expire, found {text}"
        );
        assert_eq!(
            fs::metadata(dir.path()).unwrap().modified().unwrap(),
            directory_time,
            "expected no directory entry changes during rotation"
        );
        assert_eq!(
            dir.path().read_dir().unwrap().count(),
            2,
            "expected just the log and lock"
        );
    }

    #[test]
    fn rotation_keeps_no_row_with_anything_but_numbers() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = Log::open(dir.path()).unwrap();
        let first = data("abc1234", 1);
        log.append(&header("abc1234"), first.as_bytes(), CAP)
            .unwrap();
        let fields: Vec<_> = first.trim_end().split(',').collect();
        for (at, bad) in [(3, "private"), (5, "-1"), (7, ""), (0, "Essay.pdf")] {
            let mut fields = fields.clone();
            fields[at] = bad;
            let row = fields.join(",") + "\n";
            log.file.write_all(row.as_bytes()).unwrap();
        }
        let short = fields[1..].join(",") + "\n";
        log.file.write_all(short.as_bytes()).unwrap();
        let latest = data("abc2345", 2);
        log.append(&header("abc2345"), latest.as_bytes(), CAP)
            .unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join(FILE)).unwrap(),
            header("abc2345") + &first + &latest
        );
    }

    #[test]
    fn production_cap_rotation_drops_inherited_text_and_a_torn_row() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = Log::open(dir.path()).unwrap();
        let header = header("abc1234");
        let recent = data("abc1234", 42);
        let batch = data("abc1234", 43);
        log.append(&header, recent.as_bytes(), CAP).unwrap();
        let tail = format!("\nprivate notes\n{recent}unfinished");
        log.file
            .seek(SeekFrom::Start((CAP - tail.len()) as u64))
            .unwrap();
        log.file.write_all(tail.as_bytes()).unwrap();
        assert_eq!(
            log.file.metadata().unwrap().len(),
            CAP as u64,
            "expected a full 5 MB fixture"
        );
        log.append(&header, batch.as_bytes(), CAP).unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join(FILE)).unwrap(),
            header + &recent + &batch,
            "expected one header and only the newest two complete numeric rows"
        );
    }

    #[test]
    fn replacement_between_batches_survives_and_disconnects_writer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let (tx, rx) = crossbeam_channel::bounded(1);
        let directory = dir.path().to_owned();
        let worker = std::thread::spawn(move || run(directory, "abc1234", 1, rx));
        tx.send(row(1)).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !fs::read_to_string(&path).is_ok_and(|s| s.lines().count() == 3 && s.ends_with('\n'))
        {
            assert!(
                std::time::Instant::now() < deadline,
                "expected a complete first batch, found {:?}",
                fs::read_to_string(&path)
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        let newer = header("abc1234") + &data("abc1234", 99);
        let replacement = dir.path().join("incoming");
        fs::write(&replacement, &newer).unwrap();
        fs::rename(replacement, &path).unwrap();
        await_stop(&tx);
        worker.join().unwrap();
        assert_eq!(
            fs::read(&path).unwrap(),
            newer.as_bytes(),
            "expected replacement bytes to survive"
        );
    }

    #[test]
    fn symbolic_links_at_log_lock_or_directory_leave_targets_untouched() {
        for name in [FILE, LOCK] {
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join("target");
            fs::write(&target, b"original").unwrap();
            symlink_file(&target, dir.path().join(name)).unwrap();
            one_batch(dir.path());
            assert_eq!(
                fs::read(target).unwrap(),
                b"original",
                "expected unchanged target for {name}"
            );
        }
        let dir = tempfile::tempdir().unwrap();
        let linked = dir.path().join("prev");
        let target = tempfile::tempdir().unwrap();
        symlink_dir(target.path(), &linked).unwrap();
        one_batch(&linked);
        assert_eq!(
            fs::read_dir(target.path()).unwrap().count(),
            0,
            "expected no files in linked folder"
        );
    }

    #[test]
    fn a_missing_folder_stops_the_worker() {
        let dir = tempfile::tempdir().unwrap();
        one_batch(&dir.path().join("missing"));
        assert_eq!(
            dir.path().read_dir().unwrap().count(),
            0,
            "expected no log, lock or new directory"
        );
    }

    #[test]
    fn second_writer_cannot_append_until_first_releases_both_handles() {
        let dir = tempfile::tempdir().unwrap();
        let mut first = Log::open(dir.path()).unwrap();
        first
            .append(&header("abc1234"), data("abc1234", 1).as_bytes(), CAP)
            .unwrap();
        let path = dir.path().join(FILE);
        let original = fs::read(&path).unwrap();
        one_batch(dir.path());
        fs::rename(dir.path().join(LOCK), dir.path().join("old-lock")).unwrap();
        one_batch(dir.path());
        assert_eq!(
            fs::read(&path).unwrap(),
            original,
            "expected no second-writer data even after lock replacement"
        );
        let observed = first.append(&header("abc1234"), b"extra", CAP);
        assert!(
            observed.is_err(),
            "expected changed lock to stop first writer, found {observed:?}"
        );
        drop(first);
        let mut next = Log::open(dir.path()).unwrap();
        next.append(&header("abc1234"), data("abc1234", 2).as_bytes(), CAP)
            .unwrap();
        assert_eq!(
            fs::read_to_string(path).unwrap(),
            header("abc1234") + &data("abc1234", 1) + &data("abc1234", 2),
            "expected two complete rows from successive writers"
        );
    }

    #[test]
    fn unsafe_existing_logs_are_left_alone() {
        for kind in ["empty", "unrelated", "hardlinked"] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join(FILE);
            let content = match kind {
                "empty" => String::new(),
                "unrelated" => "# prev-frame-v3 build=abc1234\nprivate notes\n".into(),
                _ => header("abc1234"),
            };
            fs::write(&path, &content).unwrap();
            if kind == "hardlinked" {
                fs::hard_link(&path, dir.path().join("other")).unwrap();
            }
            one_batch(dir.path());
            assert_eq!(
                fs::read(&path).unwrap(),
                content.as_bytes(),
                "expected unchanged {kind} file"
            );
        }
    }

    #[test]
    fn ruby_reader_ignores_an_unterminated_final_row() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let complete = header("abc1234") + &data("abc1234", 1);
        let read = || {
            let output = std::process::Command::new("ruby")
                .arg(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../tools/scroll-frames.rb"
                ))
                .arg(&path)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "expected reader success, found {output:?}"
            );
            String::from_utf8(output.stdout).unwrap()
        };
        fs::write(&path, &complete).unwrap();
        let baseline = read();
        assert!(
            baseline.contains("1 recorded frames"),
            "expected one frame, found {baseline}"
        );
        fs::write(&path, complete + "\"torn").unwrap();
        assert_eq!(
            read(),
            baseline,
            "expected identical output after a malformed final fragment"
        );
    }
}
