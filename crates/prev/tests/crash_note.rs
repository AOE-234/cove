//! A panic leaves a private note, and ends just as it would without one.
//! Each happens in a disposable copy that ends with a code, never a signal.
use std::os::unix::{fs::PermissionsExt, process::ExitStatusExt};
use std::path::Path;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

const SECRET: &str = "Ada Lovelace essay.pdf";

/// How a disposable copy panics, and what its note must say.
const CRASHES: &[(&str, &[&str])] = &[
    ("words", &["thread main", "a fixed reason"]),
    ("quoted", &["message left out"]),
    ("unwrap", &["called `Result::unwrap()` on an `Err` value"]),
    ("boundary", &["byte index 1 is"]),
    ("index", &["the len is 2 but the index is 7"]),
    ("worker", &["thread grader", "a fixed reason"]),
    ("callback", &["a fixed reason", "cannot unwind"]),
];

extern "C" fn mac_callback() {
    panic!("a fixed reason");
}

/// Leaves after the panic Rust aborts on, so macOS files no crash report.
fn leave_before_the_abort() {
    let usual = std::panic::take_hook();
    let earlier = AtomicUsize::new(0);
    std::panic::set_hook(Box::new(move |panic| {
        usual(panic);
        if earlier.fetch_add(1, Ordering::Relaxed) == 1 {
            std::process::exit(9);
        }
    }));
}

fn crash(kind: &str) {
    let name = std::hint::black_box(SECRET);
    match kind {
        "words" => panic!("a fixed reason"),
        "quoted" => panic!("cannot read {name}"),
        "unwrap" => std::hint::black_box(Err::<(), _>(name)).unwrap(),
        "boundary" => drop(std::hint::black_box("é, by Ada Lovelace")[1..].to_owned()),
        "index" => assert_eq!([1, 2][std::hint::black_box(7)], 0),
        "callback" => mac_callback(),
        "many" => {
            for _ in 0..40 {
                let _ = std::panic::catch_unwind(|| panic!("a fixed reason"));
            }
        }
        "worker" => {
            let worker = std::thread::Builder::new().name("grader".into());
            let ended = worker.spawn(|| panic!("a fixed reason")).unwrap().join();
            std::process::exit(if ended.is_err() { 7 } else { 1 });
        }
        _ => unreachable!(),
    }
}

fn run(kind: &str, notes: Option<&Path>) -> Output {
    let mut child = Command::new(std::env::current_exe().unwrap());
    child.env("CRASH", kind).env_remove("RUST_BACKTRACE");
    if let Some(folder) = notes {
        child.env("NOTES", folder);
    }
    let output = child.output().unwrap();
    assert_eq!(output.status.signal(), None, "{kind}");
    output
}

fn main() {
    prev_test_kit::on_main_thread(all);
}

fn all() {
    if let Ok(kind) = std::env::var("CRASH") {
        if kind == "callback" {
            leave_before_the_abort();
        }
        if let Some(folder) = std::env::var_os("NOTES") {
            prev::crash_note::start(Path::new(&folder));
        }
        return crash(&kind);
    }
    for (kind, expected) in CRASHES {
        let folder = prev_test_kit::test_folder();
        let with = run(kind, Some(folder.path()));
        let without = run(kind, None);
        assert_eq!(with.status.code(), without.status.code(), "{kind}");
        assert!(
            !with.stderr.is_empty() && !without.stderr.is_empty(),
            "{kind}"
        );

        let path = folder.path().join(prev::crash_note::FILE);
        let note = std::fs::read_to_string(&path).unwrap();
        for words in *expected {
            assert!(note.contains(words), "{kind}: {note}");
        }
        for private in ["Ada", "essay", "Lovelace", "/"] {
            assert!(!note.contains(private), "{kind}: {note}");
        }
        assert!(
            note.contains(" | crash_note.rs:") || *kind == "callback",
            "{kind}: {note}"
        );
        assert!(note.starts_with("unix 1") && note.contains(prev_app::COMMIT));
        let mode = path.metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    // Only the newest few stay, whatever happens in one run or over many.
    let folder = prev_test_kit::test_folder();
    let path = folder.path().join(prev::crash_note::FILE);
    for _ in 0..3 {
        run("many", Some(folder.path()));
        assert!(std::fs::read_to_string(&path).unwrap().lines().count() <= 16);
    }
    run("index", Some(folder.path()));
    let notes = std::fs::read_to_string(&path).unwrap();
    assert_eq!(notes.lines().count(), 9);
    assert!(notes.lines().last().unwrap().contains("the index is 7"));

    let fresh = folder.path().join("made/for it");
    run("words", Some(&fresh));
    let first = std::fs::read_to_string(fresh.join(prev::crash_note::FILE)).unwrap();
    assert_eq!(first.lines().count(), 1);

    // A folder that cannot hold notes changes nothing.
    let blocked = path.join("beneath a file");
    assert_eq!(
        run("worker", Some(&blocked)).status,
        run("worker", None).status
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), notes);
}
