//! Updates: finding a newer Cove on GitHub, checking that it is ours, and
//! putting it in the place of the installed one once that has closed. A
//! signed list says what the newest version is and what its file holds,
//! only GitHub's own servers are asked, and a new version that does not
//! start gives way to the one before it.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use prev_store::atomic;
use prev_store::paths::read_regular;
use prev_windows::http::{Event, Session};
use prev_windows::system::{self, Process};
use serde::{Deserialize, Serialize};

use crate::install;

const RELEASES: &str = "https://github.com/AOE-234/cove/releases";
const HOSTS: [&str; 3] = [
    "github.com",
    "release-assets.githubusercontent.com",
    "objects.githubusercontent.com",
];
const LIST: &str = "cove-update-windows.json";
const MOST: u64 = 256 << 20;
/// The new program in a stage's folder, and the copy of this one that puts
/// it in place.
const CANDIDATE: &str = "Cove candidate.exe";
const HELPER: &str = "update.exe";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Invalid,
    Offline,
    Disabled,
    /// Cove was never installed here, or this version did not start before.
    Unavailable,
}

impl From<io::Error> for Failure {
    fn from(_: io::Error) -> Self {
        Self::Invalid
    }
}

type Result<T> = std::result::Result<T, Failure>;

fn require(fine: bool) -> Result<()> {
    fine.then_some(()).ok_or(Failure::Invalid)
}

fn numbers<const N: usize>(text: &str) -> Result<[u32; N]> {
    let parts: Vec<u32> = text
        .split('.')
        .map(|part| part.parse().ok().filter(|n: &u32| n.to_string() == part))
        .collect::<Option<_>>()
        .ok_or(Failure::Invalid)?;
    parts.try_into().map_err(|_| Failure::Invalid)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub version: String,
    pub build: String,
}

impl Release {
    pub fn new(version: &str, build: &str) -> Self {
        Self {
            version: version.into(),
            build: build.into(),
        }
    }

    /// Both the version and the build number have to be older.
    fn precedes(&self, other: &Self) -> Result<bool> {
        let versions = (numbers::<3>(&self.version)?, numbers::<3>(&other.version)?);
        let builds = (numbers::<2>(&self.build)?, numbers::<2>(&other.build)?);
        Ok(versions.0 < versions.1 && builds.0 < builds.1)
    }
}

#[derive(Debug, Deserialize)]
struct Manifest {
    version: String,
    build: String,
    /// The oldest Windows it runs on, as its build number.
    minimum: u32,
    arch: String,
    tag: String,
    file: String,
    sha256: String,
    channel: String,
    length: u64,
    expires: u64,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(u64::MAX, |time| time.as_secs())
}

impl Manifest {
    fn verified(bytes: &[u8], signature: &[u8], keys: &[[u8; 32]]) -> Result<Self> {
        let signature =
            ed25519_dalek::Signature::from_slice(signature).map_err(|_| Failure::Invalid)?;
        require(keys.iter().any(|key| {
            ed25519_dalek::VerifyingKey::from_bytes(key)
                .is_ok_and(|key| key.verify_strict(bytes, &signature).is_ok())
        }))?;
        serde_json::from_slice(bytes).map_err(|_| Failure::Invalid)
    }

    fn release(&self) -> Release {
        Release::new(&self.version, &self.build)
    }

    fn validate(&self) -> Result<()> {
        numbers::<3>(&self.version)?;
        require(
            self.channel == "stable"
                && self.arch == "x64"
                && self.tag == format!("v{}", self.version)
                && self.file == format!("Cove-{}-x64.Setup.exe", self.version)
                && self.expires > now()
                && (1..=MOST).contains(&self.length)
                && system::windows_build() >= self.minimum,
        )
    }
}

fn digest(bytes: &[u8]) -> String {
    use std::fmt::Write;
    system::sha256(bytes)
        .iter()
        .fold(String::new(), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        })
}

/// One program file: which Cove it is and exactly what it holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Identity {
    release: Release,
    sha256: String,
}

fn holds(program: &Path, wanted: &Identity) -> bool {
    read_regular(program, MOST).is_ok_and(|bytes| digest(&bytes) == wanted.sha256)
}

/// What one update replaces with what.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Ticket {
    old: Identity,
    new: Identity,
    expires: u64,
}

fn allowed(url: &str) -> bool {
    url.strip_prefix("https://")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(host, _)| HOSTS.contains(&host))
}

/// One bounded download. Only redirects within GitHub are followed, and
/// nothing about the reader is sent.
fn fetch(url: &str, limit: u64, enabled: &dyn Fn() -> bool) -> Result<Vec<u8>> {
    let session = Session::new().ok_or(Failure::Offline)?;
    let deadline = Instant::now() + Duration::from_secs(300);
    let mut url = url.to_owned();
    for _ in 0..5 {
        require(allowed(&url))?;
        let (heard, events) = mpsc::channel();
        let _call = session
            .start(
                &url,
                &[("User-Agent", "Cove")],
                None,
                Duration::from_secs(30),
                move |event| {
                    let _ = heard.send(event);
                },
            )
            .ok_or(Failure::Offline)?;
        let mut bytes = Vec::new();
        url = loop {
            if !enabled() {
                return Err(Failure::Disabled);
            }
            if Instant::now() > deadline {
                return Err(Failure::Offline);
            }
            match events.recv_timeout(Duration::from_millis(250)) {
                Ok(Event::Status(200, _)) => {}
                Ok(Event::Status(301 | 302 | 303 | 307 | 308, Some(next))) => break next,
                Ok(Event::Bytes(part)) => {
                    require((bytes.len() + part.len()) as u64 <= limit)?;
                    bytes.extend(part);
                }
                Ok(Event::End) => return Ok(bytes),
                Ok(Event::Status(..) | Event::Failed)
                | Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(Failure::Offline);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        };
    }
    Err(Failure::Invalid)
}

/// The two keys a list may be signed with, as the build was given them.
fn keys(text: &str) -> Result<Vec<[u8; 32]>> {
    let keys: Vec<[u8; 32]> = text
        .split(',')
        .filter_map(|key| BASE64.decode(key).ok()?.try_into().ok())
        .collect();
    require(keys.len() == 2 && keys[0] != keys[1])?;
    Ok(keys)
}

/// Looks for a newer Cove and gets it ready in `stage`. Gives its version
/// and what [`hand_off`] needs, or nothing when this is the newest.
pub fn check(
    stage: &Path,
    running: &Release,
    signers: &str,
    enabled: &dyn Fn() -> bool,
    downloading: &dyn Fn(&str),
) -> Result<Option<(String, String)>> {
    let keys = keys(signers)?;
    let program = install::installed().ok_or(Failure::Unavailable)?;
    // The program is taken as it is on the disk now, which an update that
    // waits for this one to close may already have changed.
    let own = read_regular(&program, MOST)?;
    if system::metered() {
        return Err(Failure::Offline);
    }
    let old = Identity {
        release: running.clone(),
        sha256: digest(&own),
    };
    let get = |url: &str, limit| fetch(url, limit, enabled);
    let Some(ticket) = prepare(stage, old, &keys, enabled, downloading, &get)? else {
        return Ok(None);
    };
    atomic::write_create_new(&stage.join(HELPER), &own)?;
    let version = ticket.new.release.version.clone();
    let ticket = serde_json::to_vec(&ticket).map_err(|_| Failure::Invalid)?;
    Ok(Some((version, BASE64.encode(ticket))))
}

fn prepare(
    stage: &Path,
    old: Identity,
    keys: &[[u8; 32]],
    enabled: &dyn Fn() -> bool,
    downloading: &dyn Fn(&str),
    fetch: &dyn Fn(&str, u64) -> Result<Vec<u8>>,
) -> Result<Option<Ticket>> {
    let latest = format!("{RELEASES}/latest/download/{LIST}");
    let list = fetch(&latest, 8192)?;
    let signature = fetch(&format!("{latest}.sig"), 64)?;
    let list = Manifest::verified(&list, &signature, keys)?;
    list.validate()?;
    let release = list.release();
    if release == old.release || release.precedes(&old.release)? {
        return Ok(None);
    }
    require(old.release.precedes(&release)?)?;
    let root = stage.parent().ok_or(Failure::Invalid)?;
    if root.join(blocked(&release)).exists() {
        return Err(Failure::Unavailable);
    }
    downloading(&release.version);
    let bytes = fetch(
        &format!("{RELEASES}/download/{}/{}", list.tag, list.file),
        list.length,
    )?;
    let new = Identity {
        release,
        sha256: digest(&bytes),
    };
    require(bytes.len() as u64 == list.length && new.sha256 == list.sha256)?;
    atomic::write_create_new(&stage.join(CANDIDATE), &bytes)?;
    if !enabled() {
        return Err(Failure::Disabled);
    }
    Ok(Some(Ticket {
        old,
        new,
        expires: list.expires,
    }))
}

fn blocked(release: &Release) -> String {
    format!("blocked-{}", release.version)
}

/// Starts the program that waits for this one to close and then puts the
/// new one in its place.
pub fn hand_off(stage: &Path, ticket: &str, restart: bool) -> io::Result<()> {
    let program =
        install::installed().ok_or_else(|| io::Error::other("Cove is not installed here"))?;
    let decoded: Ticket = BASE64
        .decode(ticket)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .ok_or_else(|| io::Error::other("No update to install"))?;
    let helper = stage.join(HELPER);
    if !holds(&helper, &decoded.old) {
        return Err(io::Error::other("Changed update helper"));
    }
    std::process::Command::new(helper)
        .arg("--update")
        .arg(program)
        .arg(stage)
        .arg(std::process::id().to_string())
        .arg(ticket)
        .arg(if restart { "restart" } else { "quit" })
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(drop)
}

/// What the next Cove to start finds: who it should be, and how to say that
/// it did. `app/updates.rs` reads it.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Launch {
    nonce: String,
    version: String,
    build: String,
    path: PathBuf,
    folder: String,
    restart: bool,
    fallback: Release,
}

#[derive(Deserialize)]
struct Confirmation {
    nonce: String,
    version: String,
    build: String,
    pid: u32,
}

/// Whether the Cove just started said that it did, and still runs.
fn healthy(launch: &Launch, stage: &Path, wait: Duration, grace: Duration) -> bool {
    let end = Instant::now() + wait;
    loop {
        let said = read_regular(&stage.join(format!("launch-ok-{}", launch.nonce)), 8192)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Confirmation>(&bytes).ok());
        if let Some(said) = said
            && (&said.nonce, &said.version, &said.build)
                == (&launch.nonce, &launch.version, &launch.build)
        {
            let process = Process::open(said.pid);
            std::thread::sleep(grace);
            let runs = process.is_some_and(|process| {
                !process.ended(Duration::ZERO)
                    && process
                        .program()
                        .is_some_and(|program| prev_windows::files::same(&program, &launch.path))
            });
            return runs || stage.join(format!("clean-{}", launch.nonce)).exists();
        }
        if Instant::now() > end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The parts of the machine an exchange touches, so that a test can stand in
/// for them.
struct Exchange<'a> {
    program: &'a Path,
    stage: &'a Path,
    ticket: &'a Ticket,
    restart: bool,
    enabled: &'a dyn Fn() -> bool,
    busy: &'a dyn Fn() -> bool,
    start: &'a dyn Fn(),
    healthy: &'a dyn Fn(&Launch) -> bool,
}

impl Exchange<'_> {
    fn expect(&self, target: &Release) -> Result<Launch> {
        let Ticket { old, new, .. } = self.ticket;
        let launch = Launch {
            nonce: system::unique(),
            version: target.version.clone(),
            build: target.build.clone(),
            path: self.program.to_owned(),
            folder: self
                .stage
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            restart: self.restart,
            fallback: if *target == new.release {
                &old.release
            } else {
                &new.release
            }
            .clone(),
        };
        let text = serde_json::to_vec(&launch).map_err(|_| Failure::Invalid)?;
        atomic::write(&self.root()?.join("launch.json"), &text)?;
        Ok(launch)
    }

    fn root(&self) -> Result<&Path> {
        self.stage.parent().ok_or(Failure::Invalid)
    }

    /// True when the new program is in place and, if it was started, runs.
    fn perform(&self) -> Result<bool> {
        let Ticket { old, new, expires } = self.ticket;
        let candidate = self.stage.join(CANDIDATE);
        require((self.enabled)() && !(self.busy)())?;
        require(holds(self.program, old) && holds(&candidate, new))?;
        require(old.release.precedes(&new.release)? && *expires > now())?;
        let launch = self.expect(&new.release)?;
        let before = match install::swap(&candidate, self.program) {
            Ok(before) => before.ok_or(Failure::Invalid)?,
            Err(error) => {
                if self.restart {
                    self.expect(&old.release)?;
                    (self.start)();
                }
                return Err(error.into());
            }
        };
        if !self.restart {
            return Ok(true);
        }
        let session = self.stage.join("relaunch.toml");
        let windows = read_regular(&session, 1 << 20).ok();
        (self.start)();
        if (self.healthy)(&launch) {
            return Ok(true);
        }
        // One that is slow but runs keeps its place.
        require(holds(self.program, new) && holds(&before, old) && !(self.busy)())?;
        atomic::write(&self.root()?.join(blocked(&new.release)), b"")?;
        if let Some(windows) = windows.filter(|_| !session.exists()) {
            atomic::write_create_new(&session, &windows)?;
        }
        self.expect(&old.release)?;
        install::swap(&before, self.program)?;
        (self.start)();
        Ok(false)
    }
}

/// Whether the reader lets Cove look for updates.
pub fn enabled(root: &Path) -> bool {
    match read_regular(&root.join("automatic"), 3) {
        Ok(value) => value == b"on",
        Err(error) => error.kind() == io::ErrorKind::NotFound,
    }
}

/// `--update PROGRAM STAGE PID TICKET restart|quit`, as [`hand_off`] starts it.
pub fn run(words: &[std::ffi::OsString]) -> Result<()> {
    let [program, stage, pid, ticket, how] = words else {
        return Err(Failure::Invalid);
    };
    let (program, stage) = (Path::new(program), Path::new(stage));
    let pid: u32 = pid
        .to_str()
        .and_then(|pid| pid.parse().ok())
        .ok_or(Failure::Invalid)?;
    // Held from the start, so its number cannot come to mean another program.
    let cove = Process::open(pid);
    let ticket: Ticket = ticket
        .to_str()
        .and_then(|text| BASE64.decode(text).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .ok_or(Failure::Invalid)?;
    let root = stage.parent().ok_or(Failure::Invalid)?;
    let _lock = prev_store::catalog_lock(&root.join("install"))?;
    require(install::program().is_ok_and(|usual| prev_windows::files::same(&usual, program)))?;
    require(cove.is_none_or(|cove| cove.ended(Duration::from_secs(60))))?;
    let done = Exchange {
        program,
        stage,
        ticket: &ticket,
        restart: how == "restart",
        enabled: &|| enabled(root),
        busy: &|| system::running(program),
        start: &|| {
            let _ = std::process::Command::new(program).spawn();
        },
        healthy: &|launch| {
            healthy(
                launch,
                stage,
                Duration::from_secs(10),
                Duration::from_secs(3),
            )
        },
    }
    .perform();
    // The new program writes its own version into Settings' list of apps.
    if done == Ok(true) {
        let _ = std::process::Command::new(program)
            .arg("--install")
            .status();
    }
    done.map(drop)
}

fn stages(root: &Path) -> impl Iterator<Item = PathBuf> {
    std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            entry.file_name().to_string_lossy().starts_with("stage-")
                && entry.file_type().is_ok_and(|kind| kind.is_dir())
        })
        .map(|entry| entry.path())
}

/// Whether an update is being put in place right now.
pub fn at_work() -> bool {
    prev_store::paths::state_dir().is_some_and(|root| {
        stages(&root.join("Updates")).any(|stage| system::running(&stage.join(HELPER)))
    })
}

/// Removes the stages of earlier updates, once nothing in them is wanted. A
/// stage with windows still to reopen, or whose helper still runs, stays.
/// Only the one running Cove calls this, before it makes a stage of its own.
#[expect(
    clippy::disallowed_methods,
    reason = "Removes Cove's own finished downloads"
)]
pub fn tidy(root: &Path) {
    for stage in stages(root) {
        if !stage.join("relaunch.toml").exists() && !system::running(&stage.join(HELPER)) {
            for name in [CANDIDATE, HELPER] {
                let _ = std::fs::remove_file(stage.join(name));
            }
            for left in std::fs::read_dir(&stage).into_iter().flatten().flatten() {
                let name = left.file_name();
                let name = name.to_string_lossy();
                if name.starts_with("launch-ok-") || name.starts_with("clean-") {
                    let _ = std::fs::remove_file(left.path());
                }
            }
            let _ = std::fs::remove_dir(&stage);
        }
    }
}

#[cfg(test)]
#[path = "updater/tests.rs"]
mod tests;
