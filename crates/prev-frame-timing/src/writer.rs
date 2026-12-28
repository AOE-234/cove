use super::Row;
use crossbeam_channel::{Receiver, RecvTimeoutError};
use std::collections::VecDeque;
use std::ffi::CStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

const CAP: usize = 5_000_000;
const BATCH: usize = 128;
const FILE: &str = "scroll-frames-v2.csv";
const FIELDS: &str = "build,session_utc_us,window,seq,last_input_us,previous_submit_us,frame_begin_us,update_start_us,update_end_us,update_total_us,messages,batches,last_batch_messages,layout_end_us,layout_total_us,draw_start_us,draw_end_us,submit_return_us,uploaded_tiles,rgba_bytes,thumbnails,page_bucket,windows,pacing_enabled,tick_us,callback_us,target_us,input_count,pixel_dx,pixel_dy,line_dx,line_dy,pinch_count,magnification_sum";

pub(super) fn run(dir: PathBuf, build: &str, session: u64, rx: Receiver<Row>) {
    // Never serialize arbitrary build metadata from a source archive's BUILD file.
    let build = if valid_build(build.as_bytes()) {
        build
    } else {
        "unknown"
    };
    let header = format!("# prev-frame-v2 build={build}\n{FIELDS}\n");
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
            if writeln!(
                bytes,
                "{build},{session},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
                r.window,
                r.seq,
                r.input,
                r.previous,
                r.begin,
                s.update_start,
                s.update_end,
                s.update_us,
                s.messages,
                s.batches,
                s.last_batch,
                s.layout_end,
                s.layout_us,
                r.draw_start,
                r.draw_end,
                r.submitted,
                r.tiles,
                r.bytes,
                u8::from(r.sidebar),
                r.bucket,
                r.windows,
                u8::from(*super::PACING), r.delivery.tick, r.delivery.callback, r.delivery.target, r.delivery.count,
                r.delivery.pixels[0], r.delivery.pixels[1], r.delivery.lines[0], r.delivery.lines[1],
                r.delivery.pinches, r.delivery.pinch
            )
            .is_err()
            {
                return;
            }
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

const LOCK: &str = "scroll-frames-v2.lock";
const BUILD_LINE: &[u8] = b"# prev-frame-v2 build=";

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

// Both names are single components relative to the already-open directory.
// O_NONBLOCK lets us reject a FIFO without waiting for its other end.
#[expect(
    unsafe_code,
    reason = "Open relative to a trusted directory handle with openat"
)]
fn open_at(dir: &File, name: &CStr, flags: libc::c_int) -> io::Result<File> {
    let flags = flags | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK | libc::O_RDWR;
    // SAFETY: dir and name are live across the call. A successful openat
    // returns a new descriptor owned by the returned File.
    let fd = unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), flags, 0o600 as libc::c_uint) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: fd is the fresh descriptor checked above.
    let file = unsafe { File::from_raw_fd(fd) };
    private_file(&file)?;
    Ok(file)
}

#[expect(
    unsafe_code,
    reason = "Compare the file owner with the effective user ID"
)]
fn private_file(file: &File) -> io::Result<fs::Metadata> {
    let meta = file.metadata()?;
    // SAFETY: geteuid takes no arguments and cannot fail.
    if !meta.is_file()
        || meta.nlink() != 1
        || meta.uid() != unsafe { libc::geteuid() }
        || meta.mode() & 0o077 != 0
    {
        return Err(invalid("expected a private regular file with one link"));
    }
    Ok(meta)
}

fn same_entry(path: &Path, handle: &fs::Metadata) -> io::Result<()> {
    let named = fs::symlink_metadata(path)?;
    if (named.dev(), named.ino()) != (handle.dev(), handle.ino()) {
        return Err(invalid("recording destination changed"));
    }
    Ok(())
}

struct Log {
    path: PathBuf,
    dir: File,
    lock: File,
    file: File,
}

impl Log {
    fn open(path: &Path) -> io::Result<Self> {
        let flags = libc::O_DIRECTORY | libc::O_CLOEXEC | libc::O_NOFOLLOW_ANY;
        let dir = OpenOptions::new()
            .read(true)
            .custom_flags(flags)
            .open(path)?;
        if dir.metadata()?.mode() & 0o222 == 0 {
            return Err(invalid("read-only recording folder"));
        }
        let lock = open_at(&dir, c"scroll-frames-v2.lock", libc::O_CREAT)?;
        lock.try_lock().map_err(io::Error::from)?;
        let file = open_at(&dir, c"scroll-frames-v2.csv", libc::O_CREAT)?;
        // Preserve exclusion even if a non-cooperating process replaces the lock name.
        file.try_lock().map_err(io::Error::from)?;
        Ok(Self {
            path: path.into(),
            dir,
            lock,
            file,
        })
    }

    fn append(&mut self, header: &str, rows: &[u8], cap: usize) -> io::Result<()> {
        let directory = self.dir.metadata()?;
        if directory.mode() & 0o222 == 0 {
            return Err(invalid("read-only recording folder"));
        }
        same_entry(&self.path, &directory)?;
        same_entry(&self.path.join(LOCK), &private_file(&self.lock)?)?;
        let meta = private_file(&self.file)?;
        same_entry(&self.path.join(FILE), &meta)?;
        let reserved = header.len() + rows.len();
        if reserved > cap {
            return Err(invalid("batch exceeds recording capacity"));
        }
        let f = &mut self.file;
        let size = meta.len();
        // Check the full two-line signature before touching an existing file.
        f.rewind()?;
        let mut prefix = Vec::new();
        (&mut *f)
            .take((FIELDS.len() + 80) as u64)
            .read_to_end(&mut prefix)?;
        if size == prefix.len() as u64 && begins_header(&prefix) {
            f.set_len(0)?;
            f.rewind()?;
            f.write_all(header.as_bytes())?;
            f.write_all(rows)?;
            return f.flush();
        }
        let mut lines = prefix.split_inclusive(|b| *b == b'\n');
        let recorded = lines
            .next()
            .and_then(|l| l.strip_prefix(BUILD_LINE))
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

/// The last six fields have signed input deltas and one unsigned pinch count.
/// All other measurement fields contain unsigned decimal integers.
fn valid_row(body: &[u8]) -> bool {
    let mut fields = body.split(|b| *b == b',');
    if !fields.next().is_some_and(valid_build) {
        return false;
    }
    for name in FIELDS.split(',').skip(1) {
        let Some(bytes) = fields.next() else {
            return false;
        };
        let valid = match name {
            "pixel_dx" | "pixel_dy" | "line_dx" | "line_dy" | "magnification_sum" => {
                std::str::from_utf8(bytes)
                    .ok()
                    .and_then(|n| n.parse::<f64>().ok())
                    .is_some_and(f64::is_finite)
            }
            _ => !bytes.is_empty() && bytes.iter().all(u8::is_ascii_digit),
        };
        if !valid {
            return false;
        }
    }
    fields.next().is_none()
}

/// Whether a file has nothing in it yet, or only the beginning of its first two
/// lines: Cove ended or the disk was full while it was being written.
fn begins_header(content: &[u8]) -> bool {
    let Some(rest) = content.strip_prefix(BUILD_LINE) else {
        return BUILD_LINE.starts_with(content);
    };
    match rest.iter().position(|b| *b == b'\n') {
        Some(end) => {
            let fields = &rest[end + 1..];
            valid_build(&rest[..end])
                && (FIELDS.as_bytes().starts_with(fields)
                    || fields.strip_suffix(b"\n") == Some(FIELDS.as_bytes()))
        }
        None => {
            b"unknown".starts_with(rest)
                || valid_build(rest)
                || rest.len() < 7 && rest.iter().all(u8::is_ascii_hexdigit)
        }
    }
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
    fn row(seq: u64) -> Row {
        Row {
            window: Id::unique(),
            delivery: Default::default(),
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
        assert!(logged.starts_with("# prev-frame-v2 build=unknown\n"));
        let mut lines = logged.lines().skip(1);
        assert_eq!(
            lines.next().unwrap().split(',').count(),
            lines.next().unwrap().split(',').count()
        );
    }
    fn header(build: &str) -> String {
        format!("# prev-frame-v2 build={build}\n{FIELDS}\n")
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

    /// Opens the log once no one holds its lock. Another test starting a
    /// program shares this test's open files for a moment (until that
    /// program starts), and with them the lock, so a free lock can read as
    /// busy for a moment on a loaded Mac.
    fn open_when_free(path: &Path) -> Log {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            match Log::open(path) {
                Ok(log) => return log,
                Err(e)
                    if e.kind() == io::ErrorKind::WouldBlock
                        && std::time::Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(e) => panic!("expected the log to open once free, found {e:?}"),
            }
        }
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
        let ino = log.file.metadata().unwrap().ino();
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
            assert_eq!(m.ino(), ino, "expected the original log inode");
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
    fn signed_motion_survives_rotation_without_retaining_malformed_fields() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = Log::open(dir.path()).unwrap();
        let base = data("abc1234", 1);
        let mut fields: Vec<_> = base.trim_end().split(',').collect();
        fields[28] = "-0.125";
        fields[30] = "-2";
        fields[33] = "-0.01";
        let motion = fields.join(",") + "\n";
        log.append(&header("abc1234"), motion.as_bytes(), CAP)
            .unwrap();
        fields[28] = "private";
        log.file
            .write_all((fields.join(",") + "\n").as_bytes())
            .unwrap();
        let latest = data("abc2345", 2);
        log.append(&header("abc2345"), latest.as_bytes(), CAP)
            .unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join(FILE)).unwrap(),
            header("abc2345") + &motion + &latest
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
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&replacement, fs::Permissions::from_mode(0o600)).unwrap();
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
        use std::os::unix::fs::symlink;
        for name in [FILE, LOCK] {
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join("target");
            fs::write(&target, b"original").unwrap();
            symlink(&target, dir.path().join(name)).unwrap();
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
        symlink(target.path(), &linked).unwrap();
        one_batch(&linked);
        assert_eq!(
            fs::read_dir(target.path()).unwrap().count(),
            0,
            "expected no files in linked folder"
        );
    }

    #[test]
    fn missing_and_read_only_directories_stop_the_worker() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        one_batch(&dir.path().join("missing"));
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o500)).unwrap();
        one_batch(dir.path());
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(
            dir.path().read_dir().unwrap().count(),
            0,
            "expected no log, lock or new directory"
        );
    }

    #[test]
    fn write_error_stops_the_worker() {
        const CHILD: &str = "PREV_WRITER_ZERO_FILE_LIMIT_TEST";
        if std::env::var_os(CHILD).is_some() {
            let dir = tempfile::tempdir().unwrap();
            one_batch(dir.path());
            assert_eq!(
                fs::metadata(dir.path().join(FILE)).unwrap().len(),
                0,
                "expected failed header write to leave zero bytes"
            );
            return;
        }
        // The isolated process can create files, but the kernel rejects any
        // nonempty write with EFBIG. Leave the parent test runner unaffected.
        let output = std::process::Command::new("/bin/sh")
            .args(["-c", "trap '' XFSZ && ulimit -f 0 && exec \"$@\"", "sh"])
            .arg(std::env::current_exe().unwrap())
            .args(["--exact", "writer::tests::write_error_stops_the_worker"])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(
            output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "expected one passing limited-process test, found {output:?}"
        );
    }

    #[test]
    fn second_writer_cannot_append_until_first_releases_both_handles() {
        let dir = tempfile::tempdir().unwrap();
        let mut first = open_when_free(dir.path());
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
        let mut next = open_when_free(dir.path());
        next.append(&header("abc1234"), data("abc1234", 2).as_bytes(), CAP)
            .unwrap();
        assert_eq!(
            fs::read_to_string(path).unwrap(),
            header("abc1234") + &data("abc1234", 1) + &data("abc1234", 2),
            "expected two complete rows from successive writers"
        );
    }

    #[test]
    fn an_empty_or_cut_off_recording_starts_again() {
        use std::os::unix::fs::PermissionsExt;
        let whole = header("abc1234");
        let unknown = header("unknown");
        let mut left = vec![&unknown[..25], &unknown[..]];
        left.extend([0, 1, 25, 29, 30, 40, whole.len() - 1].map(|end| &whole[..end]));
        for left in left {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join(FILE);
            fs::write(&path, left).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
            let (tx, rx) = crossbeam_channel::bounded(1);
            tx.try_send(row(1)).unwrap();
            drop(tx);
            run(dir.path().into(), "abc1234", 7, rx);
            let logged = fs::read_to_string(&path).unwrap();
            let rows = logged.strip_prefix(&whole);
            let rows = rows.unwrap_or_else(|| panic!("{left:?} gave {logged:?}"));
            assert_eq!(rows.lines().count(), 1, "{left:?}");
            assert!(valid_row(rows.trim_end().as_bytes()), "{left:?}");
        }
    }

    #[test]
    fn unsafe_existing_logs_are_left_alone() {
        use std::os::unix::fs::PermissionsExt;
        for kind in ["unrelated", "almost", "public", "hardlinked"] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join(FILE);
            let content = match kind {
                "almost" => "# prev-frame-v2 notes".into(),
                "unrelated" => "# prev-frame-v2 build=abc1234\nprivate notes\n".into(),
                _ => header("abc1234"),
            };
            fs::write(&path, &content).unwrap();
            fs::set_permissions(
                &path,
                fs::Permissions::from_mode(if kind == "public" { 0o644 } else { 0o600 }),
            )
            .unwrap();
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
