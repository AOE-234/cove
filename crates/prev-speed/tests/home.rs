#![allow(clippy::disallowed_methods, reason = "Only disposable test files")]
use std::process::{Command, Output};

fn measure(home: &std::path::Path, words: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_prev-speed"))
        .args(words)
        .env("HOME", home)
        .output()
        .unwrap()
}

#[test]
fn a_measurement_never_uses_the_home_folder_it_was_started_with() {
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path().join("home");
    std::fs::create_dir(&home).unwrap();
    let letter = home.join("Letter.txt");
    std::fs::write(&letter, "mine").unwrap();
    let ran = measure(&home, &["startup-sample"]);
    let said = String::from_utf8_lossy(&ran.stderr);
    assert!(ran.status.success(), "{said}");
    assert_eq!(String::from_utf8_lossy(&ran.stdout).trim(), "drawn");
    let left: Vec<_> = home
        .read_dir()
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(left, [letter]);
}

#[test]
fn an_unknown_name_is_an_error() {
    let home = tempfile::tempdir().unwrap();
    let ran = measure(home.path(), &["no-such-measurement"]);
    assert_eq!(ran.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&ran.stderr).contains("usage"));
}
