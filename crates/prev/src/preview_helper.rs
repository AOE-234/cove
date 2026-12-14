//! Small previews of recent files, made in a separate, disposable process
//! so no decoder ever runs inside the app that holds a teacher's unsaved
//! work.
//!
//! Recent-row metadata and file reads run in supervised helper processes.
//! The picture helper locks down, opens the file without following links,
//! checks its descriptor against the requested identity and decodes only
//! that descriptor. The stdin mode also accepts an already-open file.
//! The parent bounds time, memory and output and reaps the child. A helper
//! also watches for parent death whenever the operating system lets it run.
//!
//! Only what a file proves about itself is remembered for it: that it is
//! not a kind previewed, needs a password or is empty. Anything else that
//! goes wrong may not happen next time, and can be tried again.

#![allow(unsafe_code)]

use std::ffi::{CString, OsStr, OsString, c_char, c_int};
use std::fs::{File, Metadata};
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use prev_image::ImageFormat;
use prev_pdf::geometry::PixelRect;
use prev_pdf::mupdf_engine::{MupdfEngine, PreviewPage};

use crate::filetype::{self, FileKind};

/// The hidden first argument that makes prev a preview helper.
pub const ARG: &str = "--preview-helper";

/// The cover box, at two pixels per point.
pub const MOST_WIDE: u32 = 344;
pub const MOST_HIGH: u32 = 244;

/// How long the parent waits for a helper before killing it.
pub const TIMEOUT: Duration = Duration::from_secs(5);

/// The most processor time a helper may use, set as its own limit.
const CPU_SECONDS: u64 = 10;

/// The most memory a helper may hold, in bytes, as the parent watches it;
/// one that holds more is killed, and the file keeps its tile.
pub const MOST_MEMORY: u64 = 1536 * 1024 * 1024;

/// How often the parent looks at a running helper.
const POLL: Duration = Duration::from_millis(20);
const TIMEOUT_REASON: &str = "helper timed out";

/// Maximum raster image input for a preview.
pub const MOST_IMAGE_BYTES: u64 = 64 * 1024 * 1024;

/// The most pixels an image may have for a preview, checked from its
/// header before decoding wherever the format allows.
pub const MOST_PIXELS: u64 = 100_000_000;

/// macOS's flag for a file whose contents are in the cloud and not on this
/// Mac (`SF_DATALESS` in `sys/stat.h`).
pub const DATALESS: u32 = 0x4000_0000;

/// The start of every result a helper writes.
const MAGIC: &[u8; 4] = b"PRV2";

/// What a helper made of its input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The preview: straight RGBA, at most [`MOST_WIDE`] by [`MOST_HIGH`].
    Picture {
        width: u32,
        height: u32,
        pixels: Vec<u8>,
        /// Zero for an image, otherwise the document page count.
        pages: u32,
    },
    /// Not a PDF or image a preview is made of.
    Unsupported,
    /// A PDF that needs a password.
    Password,
    /// A PDF without pages, or an empty file.
    Empty,
    /// Too large to read or decode for a preview, or the helper held more
    /// memory than allowed. Worth trying again later.
    TooLarge,
    /// Nothing is known: the file could not be read, the engine or decoder
    /// failed on it, or the helper failed, crashed, was killed, timed out
    /// or said something that makes no sense. Worth trying again later.
    Failed,
}

impl Outcome {
    /// Whether the outcome holds for the file as it is, and is remembered
    /// for it: a picture, or what the file proves about itself (not a kind
    /// previewed, needs a password, empty). Anything else is tried again
    /// later.
    pub fn lasting(&self) -> bool {
        matches!(
            self,
            Self::Picture { .. } | Self::Unsupported | Self::Password | Self::Empty
        )
    }

    fn code(&self) -> u8 {
        match self {
            Self::Picture { .. } => 0,
            Self::Unsupported => 1,
            Self::Password => 2,
            Self::Empty => 3,
            Self::TooLarge => 4,
            Self::Failed => 5,
        }
    }

    /// The framed result a helper writes: the magic, a code, and for a
    /// picture its width, height, page count and pixels.
    pub fn encode(&self) -> Vec<u8> {
        let mut bytes = MAGIC.to_vec();
        bytes.push(self.code());
        if let Self::Picture {
            width,
            height,
            pixels,
            pages,
        } = self
        {
            bytes.extend_from_slice(&width.to_le_bytes());
            bytes.extend_from_slice(&height.to_le_bytes());
            bytes.extend_from_slice(&pages.to_le_bytes());
            bytes.extend_from_slice(pixels);
        }
        bytes
    }

    /// A helper's result read back; anything not exactly a result is a
    /// failure.
    pub fn decode(bytes: &[u8]) -> Self {
        let Some(rest) = bytes.strip_prefix(MAGIC) else {
            return Self::Failed;
        };
        match rest {
            [1] => Self::Unsupported,
            [2] => Self::Password,
            [3] => Self::Empty,
            [4] => Self::TooLarge,
            [0, rest @ ..] if rest.len() >= 12 => {
                let width = u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]);
                let height = u32::from_le_bytes([rest[4], rest[5], rest[6], rest[7]]);
                let pages = u32::from_le_bytes([rest[8], rest[9], rest[10], rest[11]]);
                let pixels = &rest[12..];
                let fits = (1..=MOST_WIDE).contains(&width) && (1..=MOST_HIGH).contains(&height);
                if fits && pixels.len() == (width * height * 4) as usize {
                    Self::Picture {
                        width,
                        height,
                        pixels: pixels.to_vec(),
                        pages,
                    }
                } else {
                    Self::Failed
                }
            }
            _ => Self::Failed,
        }
    }
}

/// The most bytes a result can take.
const MOST_RESULT: usize = MAGIC.len() + 1 + 12 + (MOST_WIDE * MOST_HIGH * 4) as usize;

/// A file as it was when its preview was made, from the open file: its
/// device and inode, length, and when its contents and its details last
/// changed, to the nanosecond.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Identity {
    pub device: u64,
    pub inode: u64,
    pub len: u64,
    pub modified: (i64, i64),
    pub changed: (i64, i64),
}

impl Identity {
    #[cfg(unix)]
    pub fn of(metadata: &Metadata) -> Self {
        use std::os::unix::fs::MetadataExt;
        Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            len: metadata.len(),
            modified: (metadata.mtime(), metadata.mtime_nsec()),
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        }
    }

    /// Off Unix, only the length and times, to the nanosecond.
    #[cfg(not(unix))]
    pub fn of(metadata: &Metadata) -> Self {
        let time = |time: std::io::Result<std::time::SystemTime>| {
            time.ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or((0, 0), |since| {
                    (since.as_secs() as i64, i64::from(since.subsec_nanos()))
                })
        };
        Self {
            device: 0,
            inode: 0,
            len: metadata.len(),
            modified: time(metadata.modified()),
            changed: time(metadata.created()),
        }
    }

    /// The identity of the file now at `path`, if it is a file whose
    /// contents are on this Mac.
    pub fn at(path: &Path) -> Option<Self> {
        let metadata = std::fs::metadata(path).ok()?;
        (metadata.is_file() && is_local(&metadata)).then(|| Self::of(&metadata))
    }
}

pub type Fingerprint = Option<[u8; 32]>;

/// Build-time policy for verifying a click on a pictured recent document.
pub const PREVIEW_OPEN_POLICY: PreviewOpenPolicy = PreviewOpenPolicy::Everyday;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PreviewOpenPolicy {
    Everyday,
    Strict,
    Strictest,
}

impl PreviewOpenPolicy {
    pub const FINGERPRINT_LIMIT: u64 = 16 * 1024 * 1024;

    fn fingerprint(self, len: u64) -> bool {
        self == Self::Strictest && len <= Self::FINGERPRINT_LIMIT
    }

    fn folder(self, mut id: Identity) -> Identity {
        id.len = 0;
        if self == Self::Everyday {
            id.modified = (0, 0);
            id.changed = (0, 0);
        }
        id
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Snapshot {
    pub file: Identity,
    pub hash: Fingerprint,
    pub folders: Vec<Identity>,
}

/// Whether a file's contents are on this Mac, so reading it does not
/// start a download.
pub fn is_local(metadata: &Metadata) -> bool {
    flags(metadata) & DATALESS == 0
}

#[cfg(target_os = "macos")]
fn flags(metadata: &Metadata) -> u32 {
    use std::os::darwin::fs::MetadataExt;
    metadata.st_flags()
}

#[cfg(not(target_os = "macos"))]
fn flags(_metadata: &Metadata) -> u32 {
    0
}

/// The program a preview is made by: prev itself with [`ARG`], or, in
/// tests, something else.
#[derive(Clone, Debug)]
pub struct Helper {
    pub program: PathBuf,
    pub args: Vec<OsString>,
}

impl Helper {
    /// This program as a helper for a file with `extension`.
    pub fn this(extension: &str) -> Option<Self> {
        Some(Self::of(std::env::current_exe().ok()?, extension))
    }

    /// `program` as a helper for a file with `extension`.
    pub fn of(program: PathBuf, extension: &str) -> Self {
        Self {
            program,
            args: vec![ARG.into(), extension.into()],
        }
    }
}

/// Places to stop in [`preview`], for tests that change the file system
/// at the worst moment.
#[derive(Default)]
pub struct Hooks<'a> {
    /// Once the file is open, before the helper starts.
    pub opened: Option<&'a mut dyn FnMut()>,
    /// Once the helper is done, before the path is looked at again.
    pub done: Option<&'a mut dyn FnMut()>,
}

/// What [`preview`] found: the identity of the file it opened, if it got
/// that far, and the outcome.
#[derive(Debug)]
pub struct Made {
    pub identity: Option<Identity>,
    pub outcome: Outcome,
    /// Bounded supervisor or helper diagnostics for a failed job.
    pub detail: Option<String>,
}

/// Makes the preview of the file at `path` with `helper`, on this thread,
/// which it first sets to refuse downloads from the cloud. The file is
/// opened once, for reading; its identity comes from the open file; the
/// helper reads only that open file. The outcome counts only if the path
/// still names that same file once the helper is done; otherwise it is a
/// failure. The job's [`TIMEOUT`] starts before its first look at the
/// file. `cancel` stops it at any time: it is checked before the file is
/// opened and before the helper starts, and while the helper runs.
pub fn preview(path: &Path, helper: &Helper, cancel: &AtomicBool, hooks: Hooks<'_>) -> Made {
    preview_with_limits(path, helper, cancel, hooks, TIMEOUT, MOST_MEMORY)
}

#[doc(hidden)]
pub fn preview_with_limits(
    path: &Path,
    helper: &Helper,
    cancel: &AtomicBool,
    hooks: Hooks<'_>,
    timeout: Duration,
    memory: u64,
) -> Made {
    let started = Instant::now();
    let failed = |identity| Made {
        identity,
        outcome: Outcome::Failed,
        detail: Some("preview input unavailable, changed, or cancelled".into()),
    };
    if !refuse_downloads() {
        return failed(None);
    }
    match std::fs::metadata(path) {
        Ok(metadata) if metadata.is_file() && is_local(&metadata) => {}
        _ => return failed(None),
    }
    if cancel.load(Ordering::Relaxed) {
        return failed(None);
    }
    let Ok(file) = File::open(path) else {
        return failed(None);
    };
    let Ok(metadata) = file.metadata() else {
        return failed(None);
    };
    if !metadata.is_file() || !is_local(&metadata) {
        return failed(None);
    }
    let identity = Identity::of(&metadata);
    if let Some(opened) = hooks.opened {
        opened();
    }
    if cancel.load(Ordering::Relaxed) || started.elapsed() > timeout {
        return failed(Some(identity));
    }
    let result = run_until(helper, file, cancel, started + timeout, memory);
    if let Some(done) = hooks.done {
        done();
    }
    // The picture is of the file opened; it is that of the file at the
    // path only if the path still names it.
    if Identity::at(path) != Some(identity) {
        return failed(Some(identity));
    }
    Made {
        identity: Some(identity),
        detail: result.as_ref().err().cloned(),
        outcome: result.unwrap_or(Outcome::Failed),
    }
}

/// Runs `helper` with `file` as its standard input, and gives what it
/// made: a failure when it cannot start, takes longer than [`TIMEOUT`],
/// holds more than [`MOST_MEMORY`], is cancelled, crashes or says
/// something that makes no sense. The helper has ended when this returns.
pub fn run(helper: &Helper, file: File, cancel: &AtomicBool) -> Outcome {
    run_until(helper, file, cancel, Instant::now() + TIMEOUT, MOST_MEMORY)
        .unwrap_or(Outcome::Failed)
}

/// [`run`], with the helper killed at `deadline`.
fn run_until(
    helper: &Helper,
    file: File,
    cancel: &AtomicBool,
    deadline: Instant,
    max_memory: u64,
) -> Result<Outcome, String> {
    let Captured {
        status,
        bytes,
        errors,
    } = capture(
        helper,
        Stdio::from(file),
        cancel,
        deadline,
        max_memory,
        MOST_RESULT,
    )?;
    decode_picture(status, &bytes, &errors)
}

fn decode_picture(
    status: Result<Option<std::process::ExitStatus>, String>,
    bytes: &[u8],
    errors: &[u8],
) -> Result<Outcome, String> {
    let result = status.and_then(|status| {
        let Some(status) = status else {
            return Ok(Outcome::TooLarge);
        };
        if !status.success() {
            return Err(format!("helper {status}"));
        }
        let result = Outcome::decode(bytes);
        if result == Outcome::Failed {
            return Err(format!(
                "helper returned a failure or invalid frame ({} bytes)",
                bytes.len()
            ));
        }
        Ok(result)
    });
    result.map_err(|reason| {
        if errors.is_empty() {
            reason
        } else {
            format!("{reason}: {}", String::from_utf8_lossy(errors).trim())
        }
    })
}

struct Captured {
    status: Result<Option<std::process::ExitStatus>, String>,
    bytes: Vec<u8>,
    errors: Vec<u8>,
}

fn capture(
    helper: &Helper,
    input: Stdio,
    cancel: &AtomicBool,
    deadline: Instant,
    max_memory: u64,
    limit: usize,
) -> Result<Captured, String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("cancelled".into());
    }
    let mut command = Command::new(&helper.program);
    command
        .args(&helper.args)
        .stdin(input)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env_clear()
        .current_dir("/");
    let mut child = command.spawn().map_err(|e| format!("start helper: {e}"))?;
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let read = |mut pipe: Box<dyn Read + Send>, limit: usize| {
        std::thread::Builder::new()
            .name("prev-preview-read".into())
            .spawn(move || {
                let mut bytes = Vec::new();
                pipe.by_ref().take(limit as u64).read_to_end(&mut bytes)?;
                Ok::<_, std::io::Error>(bytes)
            })
    };
    let (output, errors) = match (
        read(Box::new(stdout), limit + 1),
        read(Box::new(stderr), 4096),
    ) {
        (Ok(out), Ok(err)) => (out, err),
        _ => {
            end(&mut child);
            return Err("could not start helper pipe readers".into());
        }
    };
    let status = supervise(&mut child, cancel, deadline, max_memory, resident_bytes);
    if !matches!(status, Ok(Some(_))) {
        end(&mut child);
    }
    let bytes = output
        .join()
        .map_err(|_| "helper output reader stopped")?
        .map_err(|e| e.to_string())?;
    let errors = errors
        .join()
        .map_err(|_| "helper error reader stopped")?
        .map_err(|e| e.to_string())?;
    Ok(Captured {
        status,
        bytes,
        errors,
    })
}

// A Darwin task can disappear before waitpid reports its exit. Allow a short,
// bounded interval for that exit to arrive. No result from a still-running,
// unmeasurable child is accepted.
fn supervise(
    child: &mut Child,
    cancel: &AtomicBool,
    deadline: Instant,
    max_memory: u64,
    mut memory: impl FnMut(u32) -> Option<u64>,
) -> Result<Option<std::process::ExitStatus>, String> {
    let mut missing_since = None;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        if Instant::now() >= deadline {
            return Err(TIMEOUT_REASON.into());
        }
        if let Some(status) = child
            .try_wait()
            .map_err(|e| format!("wait for helper: {e}"))?
        {
            return Ok(Some(status));
        }
        match memory(child.id()) {
            Some(bytes) if bytes > max_memory => return Ok(None),
            Some(_) => missing_since = None,
            None if missing_since.get_or_insert_with(Instant::now).elapsed()
                >= Duration::from_millis(100) =>
            {
                return Err("helper memory remained unavailable".into());
            }
            None => {}
        }
        std::thread::sleep(POLL);
    }
}

/// Kills `child` and waits for it, so no helper is left behind.
fn end(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// How much memory the process `pid` holds, in bytes.
#[cfg(target_os = "macos")]
fn resident_bytes(pid: u32) -> Option<u64> {
    // `struct proc_taskinfo` from the macOS SDK's `sys/proc_info.h`.
    #[repr(C)]
    #[derive(Default)]
    struct TaskInfo {
        virtual_size: u64,
        resident_size: u64,
        total_user: u64,
        total_system: u64,
        threads_user: u64,
        threads_system: u64,
        policy: i32,
        faults: i32,
        pageins: i32,
        cow_faults: i32,
        messages_sent: i32,
        messages_received: i32,
        syscalls_mach: i32,
        syscalls_unix: i32,
        csw: i32,
        threadnum: i32,
        numrunning: i32,
        priority: i32,
    }
    const PROC_PIDTASKINFO: c_int = 4;
    unsafe extern "C" {
        fn proc_pidinfo(
            pid: c_int,
            flavor: c_int,
            arg: u64,
            buffer: *mut std::ffi::c_void,
            size: c_int,
        ) -> c_int;
    }
    let mut info = TaskInfo::default();
    let size = std::mem::size_of::<TaskInfo>() as c_int;
    // SAFETY: the buffer is a `proc_taskinfo` of the size given, written
    // by the kernel for a process of ours.
    let written = unsafe {
        proc_pidinfo(
            pid as c_int,
            PROC_PIDTASKINFO,
            0,
            (&raw mut info).cast(),
            size,
        )
    };
    (written == size).then_some(info.resident_size)
}

/// Not measured off macOS, where helpers never decode (see
/// [`lock_down`]).
#[cfg(not(target_os = "macos"))]
fn resident_bytes(_pid: u32) -> Option<u64> {
    Some(0)
}

/// Asks macOS to refuse, on this thread, to download any file whose
/// contents are in the cloud: reading one fails instead (Apple's technote
/// TN3150). Gives whether it took.
#[cfg(target_os = "macos")]
pub fn refuse_downloads() -> bool {
    read_policy(1)
}

#[cfg(target_os = "macos")]
fn read_policy(scope: c_int) -> bool {
    const IOPOL_TYPE_VFS_ATIME_UPDATES: c_int = 2;
    // From the macOS SDK's `sys/resource.h`.
    const IOPOL_TYPE_VFS_MATERIALIZE_DATALESS_FILES: c_int = 3;
    const IOPOL_MATERIALIZE_DATALESS_FILES_OFF: c_int = 1;
    unsafe extern "C" {
        fn setiopolicy_np(iotype: c_int, scope: c_int, policy: c_int) -> c_int;
    }
    // Darwin sys/resource.h: scope 1 is this worker thread; scope 0 is
    // the disposable decoder process, including threads it creates.
    unsafe {
        setiopolicy_np(IOPOL_TYPE_VFS_ATIME_UPDATES, scope, 1) == 0
            && setiopolicy_np(
                IOPOL_TYPE_VFS_MATERIALIZE_DATALESS_FILES,
                scope,
                IOPOL_MATERIALIZE_DATALESS_FILES_OFF,
            ) == 0
    }
}

#[cfg(not(target_os = "macos"))]
pub fn refuse_downloads() -> bool {
    true
}

#[cfg(target_os = "macos")]
mod files;
#[cfg(target_os = "macos")]
pub use files::{
    certified_picture, inspect_paths, inspect_paths_with_timeout, picture_at, snapshot_at,
};

/// The helper: called first thing in `main` when the first argument is
/// [`ARG`], before anything else prev does. Locks itself down, makes the
/// preview of its standard input, writes the result to its standard output
/// and gives the exit code.
pub fn helper_main(args: &[OsString]) -> i32 {
    end_with_parent();
    #[cfg(target_os = "macos")]
    let safe_reads = read_policy(0);
    #[cfg(not(target_os = "macos"))]
    let safe_reads = false;
    let locked = safe_reads && lock_down();
    #[cfg(target_os = "macos")]
    if locked && let Some(code) = files::serve(args) {
        return code;
    }
    let outcome = if locked {
        let extension = args.first().and_then(|arg| arg.to_str()).unwrap_or("");
        render_from(
            Path::new("/dev/fd/0"),
            &mut std::io::stdin().lock(),
            extension,
        )
    } else {
        // Never decode without the lock.
        Outcome::Failed
    };
    let mut stdout = std::io::stdout().lock();
    if stdout.write_all(&outcome.encode()).is_err() || stdout.flush().is_err() {
        return 1;
    }
    0
}

/// Limits this process: at most [`CPU_SECONDS`] of processor time, no
/// file written at all — by the system's sandbox, refusing every write to
/// the file system, and by a file size limit of zero — and no core dump.
/// Gives whether every limit and the sandbox took; if any did not, the
/// helper decodes nothing.
#[cfg(unix)]
pub fn lock_down() -> bool {
    set_limit(RLIMIT_CPU, CPU_SECONDS)
        && set_limit(RLIMIT_FSIZE, 0)
        && set_limit(RLIMIT_CORE, 0)
        && sandbox()
}

/// How often the helper looks whether the app that started it is still
/// there.
#[cfg(unix)]
const PARENT_CHECK: Duration = Duration::from_millis(200);

/// Ends the helper as soon as the app that started it is gone, whatever
/// the helper is doing (reading a file that never ends, decoding, or
/// blocked while the watcher can run): a thread compares the parent's process id with the one the
/// helper started with, a few times a second. A helper whose parent is
/// already gone, adopted by the system's first process, ends at once.
#[cfg(unix)]
fn end_with_parent() {
    unsafe extern "C" {
        fn getppid() -> c_int;
        fn _exit(status: c_int) -> !;
    }
    // SAFETY: takes nothing, gives the parent's process id.
    let parent = unsafe { getppid() };
    if parent <= 1 {
        // SAFETY: ends this process at once, as the parent is gone.
        unsafe { _exit(1) };
    }
    let watcher = std::thread::Builder::new()
        .name("prev-preview-parent".into())
        .spawn(move || {
            loop {
                std::thread::sleep(PARENT_CHECK);
                // SAFETY: as above.
                if unsafe { getppid() } != parent {
                    // SAFETY: ends this process at once, without running
                    // anything more of it: the parent that would read its
                    // result is gone.
                    unsafe { _exit(1) };
                }
            }
        });
    if watcher.is_err() {
        // SAFETY: as above; a helper that cannot watch its parent does not
        // run.
        unsafe { _exit(1) };
    }
}

#[cfg(not(unix))]
fn end_with_parent() {}

/// Off Unix there is no lock, so nothing is ever decoded.
#[cfg(not(unix))]
pub fn lock_down() -> bool {
    false
}

// From the macOS SDK's `sys/resource.h`.
#[cfg(unix)]
const RLIMIT_CPU: c_int = 0;
#[cfg(unix)]
const RLIMIT_FSIZE: c_int = 1;
#[cfg(unix)]
const RLIMIT_CORE: c_int = 4;

/// Sets resource `which` to at most `limit`, both its soft and hard
/// limits, so it cannot be raised again.
#[cfg(unix)]
fn set_limit(which: c_int, limit: u64) -> bool {
    #[repr(C)]
    struct Rlimit {
        current: u64,
        most: u64,
    }
    unsafe extern "C" {
        fn setrlimit(resource: c_int, limit: *const Rlimit) -> c_int;
    }
    let limit = Rlimit {
        current: limit,
        most: limit,
    };
    // SAFETY: a `struct rlimit` (two 64-bit `rlim_t`s on macOS), read only.
    unsafe { setrlimit(which, &limit) == 0 }
}

/// The sandbox the helper runs in: anything but writing to the file
/// system, using the network, or starting other programs.
///
/// The SDK's `sandbox.h` declares `sandbox_init(const char *profile,
/// uint64_t flags, char **errorbuf)`. Its named profiles (flag
/// `SANDBOX_NAMED`, such as `kSBXProfileNoWrite`, still exported by
/// `libsystem_sandbox`) end the calling process with SIGKILL on macOS 27,
/// as `sandbox-exec -n no-write` does; a profile given as text (flags 0),
/// as `sandbox-exec -p` uses, is applied.
const PROFILE: &str = "(version 1) (allow default) (deny file-write*) (deny network*) \
                       (deny process-fork) (deny process-exec)";

#[cfg(target_os = "macos")]
fn sandbox() -> bool {
    unsafe extern "C" {
        fn sandbox_init(profile: *const c_char, flags: u64, errorbuf: *mut *mut c_char) -> c_int;
        fn sandbox_free_error(errorbuf: *mut c_char);
    }
    let Ok(profile) = CString::new(PROFILE) else {
        return false;
    };
    let mut error: *mut c_char = std::ptr::null_mut();
    // SAFETY: a NUL-terminated profile; the error, if any, is freed with
    // the function made for it.
    let result = unsafe { sandbox_init(profile.as_ptr(), 0, &raw mut error) };
    if !error.is_null() {
        // SAFETY: allocated by `sandbox_init` and not used after.
        unsafe { sandbox_free_error(error) };
    }
    result == 0
}

#[cfg(all(unix, not(target_os = "macos")))]
fn sandbox() -> bool {
    false
}

/// The preview of a file read from `reader`, which the PDF engine can
/// reach as `engine_path`: the same open file. `extension` is a hint for
/// formats without a signature.
pub fn render_from(engine_path: &Path, reader: &mut dyn Read, extension: &str) -> Outcome {
    let mut header = Vec::new();
    if reader
        .take(filetype::SNIFF_LEN as u64)
        .read_to_end(&mut header)
        .is_err()
    {
        return Outcome::Failed;
    }
    if header.is_empty() {
        return Outcome::Empty;
    }
    let extension = (!extension.is_empty()).then_some(extension);
    match filetype::detect(&header, extension) {
        Some(FileKind::Pdf) => first_page(engine_path),
        Some(FileKind::Image(format)) => {
            let mut bytes = header;
            let rest = (MOST_IMAGE_BYTES + 1).saturating_sub(bytes.len() as u64);
            if reader.take(rest).read_to_end(&mut bytes).is_err() {
                return Outcome::Failed;
            }
            if bytes.len() as u64 > MOST_IMAGE_BYTES {
                return Outcome::TooLarge;
            }
            image(&bytes, format)
        }
        Some(FileKind::Svg) => {
            let mut bytes = header;
            let rest = (MOST_SVG_BYTES + 1).saturating_sub(bytes.len() as u64);
            if reader.take(rest).read_to_end(&mut bytes).is_err() {
                return Outcome::Failed;
            }
            svg(&bytes)
        }
        _ => Outcome::Unsupported,
    }
}

/// The SVG viewer's dark backdrop, for light marks on a clear canvas.
const SVG_DARK_BACKDROP: [u8; 3] = [0x14, 0x15, 0x17];

/// The largest SVG or SVGZ file a preview is drawn for.
pub const MOST_SVG_BYTES: u64 = 16 * 1024 * 1024;

/// An SVG drawing, fitted to the preview's bounds on a clear background so
/// Start can show it on its own paper, as the filmstrip does. Pictures the
/// drawing links to by name are not read.
fn svg(bytes: &[u8]) -> Outcome {
    if bytes.len() as u64 > MOST_SVG_BYTES {
        return Outcome::TooLarge;
    }
    let Ok(drawing) = prev_image::svg::Svg::parse_isolated(bytes) else {
        return Outcome::Failed;
    };
    let (width, height) = drawing.size();
    let Some((wide, high, _)) = fitted(width, height) else {
        return Outcome::Failed;
    };
    // Light marks on a clear canvas get the viewer's dark backdrop, as the
    // viewer would show them; anything else stays clear, for the paper.
    let backing = drawing
        .ink()
        .is_some_and(|ink| ink.wants_dark_backdrop())
        .then_some(SVG_DARK_BACKDROP);
    match drawing.render_exact(wide, high, backing) {
        Ok(frame) => picture(frame.width, frame.height, frame.pixels, 0),
        Err(_) => Outcome::Failed,
    }
}

/// A PDF's first page, drawn by the engine from `path`.
/// The engine failing to open, count, lay out or draw it is a failure,
/// tried again later, not something the file is known to be.
fn first_page(path: &Path) -> Outcome {
    let (page, pages) = match MupdfEngine::preview_first_page(path) {
        Ok(PreviewPage::Password) => return Outcome::Password,
        Ok(PreviewPage::Empty) => return Outcome::Empty,
        Ok(PreviewPage::Page(page, pages)) => (page, pages),
        Err(_) => return Outcome::Failed,
    };
    let size = page.size();
    let Some((width, height, scale)) = fitted(size.width, size.height) else {
        return Outcome::Failed;
    };
    match page.render(
        scale,
        PixelRect {
            x: 0,
            y: 0,
            width,
            height,
        },
    ) {
        Ok(bitmap) => picture(
            bitmap.width,
            bitmap.height,
            bitmap.pixels,
            u32::try_from(pages).unwrap_or(u32::MAX),
        ),
        Err(_) => Outcome::Failed,
    }
}

/// The size in pixels of a picture `width` by `height` made as large as
/// fits in the preview's bounds, keeping its shape, and the scale that
/// takes it there.
pub fn fitted(width: f32, height: f32) -> Option<(u32, u32, f32)> {
    if !(width > 0.0 && height > 0.0) {
        return None;
    }
    let scale = (MOST_WIDE as f32 / width).min(MOST_HIGH as f32 / height);
    let side = |length: f32, most: u32| ((length * scale).round() as u32).clamp(1, most);
    Some((side(width, MOST_WIDE), side(height, MOST_HIGH), scale))
}

/// A picture, made smaller to fit the preview's bounds if it does not.
fn picture(width: u32, height: u32, pixels: Vec<u8>, pages: u32) -> Outcome {
    let Some(full) = ::image::RgbaImage::from_raw(width, height, pixels) else {
        return Outcome::Failed;
    };
    let small = if width <= MOST_WIDE && height <= MOST_HIGH {
        full
    } else {
        let Some((wide, high, _)) = fitted(width as f32, height as f32) else {
            return Outcome::Failed;
        };
        ::image::imageops::thumbnail(&full, wide, high)
    };
    Outcome::Picture {
        width: small.width(),
        height: small.height(),
        pixels: small.into_raw(),
        pages,
    }
}

/// The image crate's name for `format`, for the formats it decodes.
fn crate_format(format: ImageFormat) -> Option<::image::ImageFormat> {
    Some(match format {
        ImageFormat::Png => ::image::ImageFormat::Png,
        ImageFormat::Jpeg => ::image::ImageFormat::Jpeg,
        ImageFormat::Gif => ::image::ImageFormat::Gif,
        ImageFormat::WebP => ::image::ImageFormat::WebP,
        ImageFormat::Bmp => ::image::ImageFormat::Bmp,
        ImageFormat::Ico => ::image::ImageFormat::Ico,
        ImageFormat::Tiff => ::image::ImageFormat::Tiff,
        ImageFormat::Tga => ::image::ImageFormat::Tga,
        ImageFormat::Pnm => ::image::ImageFormat::Pnm,
        ImageFormat::Qoi => ::image::ImageFormat::Qoi,
        ImageFormat::Hdr => ::image::ImageFormat::Hdr,
        ImageFormat::OpenExr => ::image::ImageFormat::OpenExr,
        ImageFormat::Avif | ImageFormat::Heif | ImageFormat::Jpeg2000 | ImageFormat::Raw => {
            return None;
        }
    })
}

/// An image held in `bytes`. Formats the image crate reads have their size
/// read from the header first, and only the first frame of an animation is
/// decoded; HEIF, AVIF, JPEG 2000 and camera RAW files are decoded whole by
/// prev's image code and checked after. Only a decoder saying it does not
/// handle the image's kind is lasting; any other error is a failure.
fn image(bytes: &[u8], format: ImageFormat) -> Outcome {
    use ::image::ImageDecoder;
    let Some(crate_format) = crate_format(format) else {
        return match prev_image::decode::decode(bytes, format) {
            Ok(decoded) => {
                let Some(frame) = decoded.frames.into_iter().next() else {
                    return Outcome::Empty;
                };
                if u64::from(frame.width) * u64::from(frame.height) > MOST_PIXELS {
                    return Outcome::TooLarge;
                }
                picture(frame.width, frame.height, frame.pixels, 0)
            }
            Err(_) => Outcome::Failed,
        };
    };
    let mut decoder =
        match ::image::ImageReader::with_format(Cursor::new(bytes), crate_format).into_decoder() {
            Ok(decoder) => decoder,
            Err(error) => return decode_error(&error),
        };
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MOST_PIXELS
        || decoder.total_bytes() > MOST_PIXELS * 16
    {
        return Outcome::TooLarge;
    }
    let orientation = decoder
        .orientation()
        .unwrap_or(::image::metadata::Orientation::NoTransforms);
    let mut full = match ::image::DynamicImage::from_decoder(decoder) {
        Ok(full) => full,
        Err(error) => return decode_error(&error),
    };
    full.apply_orientation(orientation);
    let full = full.into_rgba8();
    let (width, height) = full.dimensions();
    picture(width, height, full.into_raw(), 0)
}

/// What an error of the image crate's decoders comes to: a kind of image
/// it does not handle is lasting; anything else, such as damage or a read
/// that failed, is a failure.
fn decode_error(error: &::image::ImageError) -> Outcome {
    match error {
        ::image::ImageError::Unsupported(_) => Outcome::Unsupported,
        _ => Outcome::Failed,
    }
}

/// Whether the helper's argument list asks for the helper: its first
/// argument is [`ARG`].
pub fn asked(first: Option<&OsStr>) -> bool {
    first == Some(OsStr::new(ARG))
}

/// Shared between the parent's preview thread and the app, to stop the
/// helper of a preview no longer wanted.
pub type Cancel = Arc<AtomicBool>;

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn results_read_back_exactly_or_fail() {
        let picture = Outcome::Picture {
            width: 2,
            height: 3,
            pixels: vec![7; 24],
            pages: 3,
        };
        for outcome in [
            picture.clone(),
            Outcome::Unsupported,
            Outcome::Password,
            Outcome::Empty,
            Outcome::TooLarge,
            Outcome::Failed,
        ] {
            assert_eq!(Outcome::decode(&outcome.encode()), outcome);
        }
        let mut long = picture.encode();
        long.push(0);
        let mut short = picture.encode();
        short.pop();
        let mut wide = Outcome::Picture {
            width: MOST_WIDE + 1,
            height: 1,
            pixels: vec![0; (MOST_WIDE as usize + 1) * 4],
            pages: 0,
        }
        .encode();
        for garbage in [
            b"".to_vec(),
            b"PRV".to_vec(),
            b"PRV2".to_vec(),
            b"PRV2\x09".to_vec(),
            b"PRV2\x01\x00".to_vec(),
            b"hello".to_vec(),
            long,
            short,
            std::mem::take(&mut wide),
        ] {
            assert_eq!(Outcome::decode(&garbage), Outcome::Failed, "{garbage:?}");
        }
        assert!(!Outcome::Failed.lasting() && !Outcome::TooLarge.lasting());
        assert!(Outcome::Unsupported.lasting());
        assert!(Outcome::Password.lasting() && Outcome::Empty.lasting());
    }

    /// Runs this test binary again as a child that runs only `test`, with
    /// `PREV_LOCK_PROBE` set to `value`; gives how it ended and what it
    /// printed.
    fn child(test: &str, value: &Path) -> (std::process::ExitStatus, String) {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([test, "--exact", "--nocapture", "--test-threads=1"])
            .env("PREV_LOCK_PROBE", value)
            .stderr(Stdio::null())
            .output()
            .unwrap();
        (
            output.status,
            String::from_utf8_lossy(&output.stdout).into_owned(),
        )
    }

    #[cfg(unix)]
    #[test]
    fn missing_memory_sample_can_precede_a_successful_exit() {
        // The child cannot exit until the first missing sample. This exercises
        // the interval between proc_pidinfo losing the task and waitpid seeing it.
        let (input, release) = std::io::pipe().unwrap();
        let mut release = Some(release);
        let mut child = Command::new("/bin/cat")
            .stdin(input)
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let result = supervise(
            &mut child,
            &AtomicBool::new(false),
            Instant::now() + TIMEOUT,
            MOST_MEMORY,
            |_| {
                drop(release.take());
                None
            },
        );
        if !matches!(result, Ok(Some(_))) {
            end(&mut child);
        }
        assert!(result.unwrap().unwrap().success());
    }

    /// In the child of `the_helper_cannot_write_files`: locks down, then
    /// tries to write.
    #[test]
    fn lock_probe() {
        let Some(dir) = std::env::var_os("PREV_LOCK_PROBE") else {
            return;
        };
        let dir = PathBuf::from(dir);
        assert!(lock_down(), "the sandbox did not take");
        let existing = dir.join("existing.txt");
        assert!(File::create(dir.join("new.txt")).is_err());
        assert!(
            std::fs::OpenOptions::new()
                .append(true)
                .open(&existing)
                .is_err()
        );
        assert!(std::fs::remove_file(&existing).is_err());
        assert!(std::fs::create_dir(dir.join("folder")).is_err());
        assert!(std::fs::rename(&existing, dir.join("moved.txt")).is_err());
        assert!(File::create(std::env::temp_dir().join("prev-lock-probe.txt")).is_err());
        // Reading is still allowed, and so is writing to its output.
        assert_eq!(std::fs::read_to_string(&existing).unwrap(), "grade");
        assert!(std::io::stdout().write_all(b"ok\n").is_ok());
        // It cannot start another program either.
        assert!(
            std::process::Command::new("/usr/bin/true")
                .status()
                .is_err()
        );
    }

    /// The sandbox the helper locks itself in refuses every write to the
    /// file system, while reading and its output still work.
    #[test]
    fn the_helper_cannot_write_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("existing.txt"), "grade").unwrap();
        let (status, printed) = child("preview_helper::tests::lock_probe", dir.path());
        assert!(status.success(), "{printed}");
        // The probe ran, and printed past the sandbox.
        assert!(
            printed.contains("ok\n") && printed.contains("1 passed"),
            "{printed}"
        );
        let mut names: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        assert_eq!(names, ["existing.txt"]);
        assert_eq!(
            std::fs::read_to_string(dir.path().join("existing.txt")).unwrap(),
            "grade"
        );
        assert!(!std::env::temp_dir().join("prev-lock-probe.txt").exists());
    }

    /// In the child of `processor_time_is_limited`.
    #[test]
    fn cpu_probe() {
        if std::env::var_os("PREV_LOCK_PROBE").is_none() {
            return;
        }
        assert!(set_limit(RLIMIT_CPU, 1));
        let start = Instant::now();
        let mut spin = 0u64;
        while start.elapsed() < Duration::from_secs(10) {
            spin = std::hint::black_box(spin.wrapping_add(1));
        }
    }

    /// The processor time limit really ends a helper that spins: the
    /// child is killed after a second of it, long before it would end.
    #[test]
    fn processor_time_is_limited() {
        use std::os::unix::process::ExitStatusExt;
        let start = Instant::now();
        let (status, _) = child("preview_helper::tests::cpu_probe", Path::new("1"));
        // SIGXCPU, from the kernel.
        assert_eq!(status.signal(), Some(24));
        assert!(start.elapsed() < Duration::from_secs(8));
    }
}
