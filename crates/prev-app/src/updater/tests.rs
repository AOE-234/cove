use super::*;
use ed25519_dalek::{Signer, SigningKey};
use std::cell::{Cell, RefCell};

const YES: fn() -> bool = || true;

fn signer(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

fn signers() -> Vec<[u8; 32]> {
    [1, 2]
        .map(|seed| signer(seed).verifying_key().to_bytes())
        .to_vec()
}

fn list(new: &[u8]) -> serde_json::Value {
    serde_json::json!({
        "version": "0.15.0", "build": "15.2", "minimum": 17763, "arch": "x64", "tag": "v0.15.0",
        "file": "Cove-0.15.0-x64.Setup.exe", "sha256": digest(new), "channel": "stable",
        "length": new.len(), "expires": now() + 1000,
    })
}

fn old() -> Identity {
    Identity {
        release: Release::new("0.14.9", "14.30"),
        sha256: digest(b"old program"),
    }
}

/// What a check makes of `list`, signed by `seed`, on a server holding `new`.
fn offered(root: &Path, list: &serde_json::Value, seed: u8, new: &[u8]) -> Result<Option<Ticket>> {
    let stage = tempfile::Builder::new()
        .prefix("stage-")
        .tempdir_in(root)
        .unwrap()
        .keep();
    let bytes = serde_json::to_vec(list).unwrap();
    let signature = signer(seed).sign(&bytes).to_bytes();
    prepare(&stage, old(), &signers(), &YES, &|_| {}, &|url, limit| {
        assert!(allowed(url), "{url}");
        let found = match url.rsplit('/').next().unwrap() {
            LIST => bytes.clone(),
            "cove-update-windows.json.sig" => signature.to_vec(),
            _ => new.to_vec(),
        };
        assert!(found.len() as u64 <= limit);
        Ok(found)
    })
}

#[test]
fn only_a_newer_cove_signed_by_us_and_whole_is_offered() {
    let root = tempfile::tempdir().unwrap();
    let new = b"new program";
    let good = list(new);
    let ticket = offered(root.path(), &good, 2, new).unwrap().unwrap();
    assert_eq!(ticket.new.release, Release::new("0.15.0", "15.2"));
    assert_eq!(offered(root.path(), &good, 3, new), Err(Failure::Invalid));
    assert_eq!(
        offered(root.path(), &good, 1, b"bad program"),
        Err(Failure::Invalid)
    );
    for (name, wrong) in [
        ("arch", serde_json::json!("arm64")),
        ("tag", serde_json::json!("v0.15.1")),
        ("file", serde_json::json!("../Cove.exe")),
        ("channel", serde_json::json!("beta")),
        ("expires", serde_json::json!(now() - 1)),
        ("minimum", serde_json::json!(999_999)),
        // A newer version whose build number goes back is a mix-up.
        ("build", serde_json::json!("14.1")),
        ("version", serde_json::json!("0.15")),
    ] {
        let mut list = good.clone();
        list[name] = wrong;
        assert_eq!(
            offered(root.path(), &list, 1, new),
            Err(Failure::Invalid),
            "{name}"
        );
    }
    let mut same = good.clone();
    for (name, value) in [
        ("version", "0.14.9"),
        ("build", "14.30"),
        ("tag", "v0.14.9"),
    ] {
        same[name] = value.into();
    }
    same["file"] = "Cove-0.14.9-x64.Setup.exe".into();
    assert_eq!(offered(root.path(), &same, 1, new), Ok(None));
    std::fs::write(root.path().join("blocked-0.15.0"), "").unwrap();
    assert_eq!(
        offered(root.path(), &good, 1, new),
        Err(Failure::Unavailable)
    );
}

#[test]
fn only_githubs_own_addresses_are_asked() {
    assert!(allowed("https://github.com/AOE-234/cove/releases"));
    assert!(allowed(
        "https://objects.githubusercontent.com/x?y=https://z"
    ));
    for url in [
        "http://github.com/x",
        "https://github.com.example.org/x",
        "https://github.com@example.org/x",
        "https://github.com:444/x",
        "https://example.org/https://github.com/",
        "https://github.com",
    ] {
        assert!(!allowed(url), "{url}");
    }
}

/// A folder with an installed program and a stage ready to replace it.
struct Bench {
    root: tempfile::TempDir,
    program: PathBuf,
    stage: PathBuf,
    ticket: Ticket,
    /// Which version each start found in place, and who it was told to be.
    starts: RefCell<Vec<(String, String)>>,
    runs: Cell<bool>,
}

impl Bench {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let stage = root.path().join("Updates").join("stage-1");
        std::fs::create_dir_all(&stage).unwrap();
        let program = root.path().join("Programs").join("Cove.exe");
        std::fs::create_dir(program.parent().unwrap()).unwrap();
        std::fs::write(&program, "old program").unwrap();
        std::fs::write(stage.join(CANDIDATE), "new program").unwrap();
        std::fs::write(stage.join("relaunch.toml"), "windows").unwrap();
        let new = Release::new("0.15.0", "15.2");
        let new = Identity {
            release: new,
            sha256: digest(b"new program"),
        };
        let ticket = Ticket {
            old: old(),
            new,
            expires: now() + 1000,
        };
        Self {
            root,
            program,
            stage,
            ticket,
            starts: RefCell::default(),
            runs: Cell::new(false),
        }
    }

    fn perform(&self, restart: bool, healthy: bool) -> Result<bool> {
        let launch = self.root.path().join("Updates").join("launch.json");
        Exchange {
            program: &self.program,
            stage: &self.stage,
            ticket: &self.ticket,
            restart,
            enabled: &YES,
            busy: &|| self.runs.get(),
            start: &|| {
                let told: Launch =
                    serde_json::from_slice(&std::fs::read(&launch).unwrap()).unwrap();
                // Starting takes the windows to reopen.
                let _ = std::fs::remove_file(self.stage.join("relaunch.toml"));
                self.starts
                    .borrow_mut()
                    .push((self.installed(), told.version));
            },
            healthy: &|_| healthy,
        }
        .perform()
    }

    fn installed(&self) -> String {
        std::fs::read_to_string(&self.program).unwrap()
    }

    fn starts(&self) -> Vec<(String, String)> {
        self.starts.take()
    }
}

#[test]
fn a_new_cove_takes_the_place_of_the_old_and_starts() {
    let bench = Bench::new();
    assert_eq!(bench.perform(true, true), Ok(true));
    assert_eq!(bench.installed(), "new program");
    assert_eq!(bench.starts(), [("new program".into(), "0.15.0".into())]);
    // After a plain Quit nothing starts by itself.
    let bench = Bench::new();
    assert_eq!(bench.perform(false, false), Ok(true));
    assert_eq!(bench.installed(), "new program");
    assert!(bench.starts().is_empty());
}

#[test]
fn a_new_cove_that_does_not_start_gives_way_to_the_old_one() {
    let bench = Bench::new();
    assert_eq!(bench.perform(true, false), Ok(false));
    assert_eq!(bench.installed(), "old program");
    let starts = bench.starts();
    assert_eq!(starts[0], ("new program".into(), "0.15.0".into()));
    assert_eq!(starts[1], ("old program".into(), "0.14.9".into()));
    // Its windows wait for the old one, and it is not offered again.
    let root = bench.root.path().join("Updates");
    assert!(root.join("blocked-0.15.0").exists());
}

#[test]
fn nothing_is_replaced_that_changed_or_still_runs() {
    let bench = Bench::new();
    bench.runs.set(true);
    assert_eq!(bench.perform(true, true), Err(Failure::Invalid));
    bench.runs.set(false);
    std::fs::write(bench.stage.join(CANDIDATE), "other program").unwrap();
    assert_eq!(bench.perform(true, true), Err(Failure::Invalid));
    std::fs::write(bench.stage.join(CANDIDATE), "new program").unwrap();
    std::fs::write(&bench.program, "reinstalled since").unwrap();
    assert_eq!(bench.perform(true, true), Err(Failure::Invalid));
    assert_eq!(bench.installed(), "reinstalled since");
    assert!(bench.starts().is_empty());
}

#[test]
fn a_program_that_runs_is_known_by_its_file() {
    let folder = tempfile::tempdir().unwrap();
    let program = folder.path().join("Cove.exe");
    let ping = prev_windows::files::system_root().join(r"System32\PING.EXE");
    std::fs::copy(ping, &program).unwrap();
    assert!(!system::running(&program));
    let mut child = std::process::Command::new(&program)
        .args(["-n", "30", "127.0.0.1"])
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    assert!(system::running(&program));
    assert!(!system::running(
        &folder.path().join("other").join("Cove.exe")
    ));
    let process = Process::open(child.id()).unwrap();
    assert!(!process.ended(Duration::ZERO));
    child.kill().unwrap();
    assert!(process.ended(Duration::from_secs(5)));
    let _ = child.wait();
    assert!(!system::running(&program));
}
