use super::*;

#[test]
fn update_311_launch_proof_is_bound_to_nonce_build_path_and_version() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Updates");
    let stage = Stage::new(&root).unwrap();
    let app = tmp.path().join("ReaderTrial.app");
    let file = stage.dir.join("relaunch.toml");
    let tried = stage.dir.join("relaunch-tried.toml");
    restart::save(&file, vec![]).unwrap();
    let nonce = "4bff208d-0955-409d-aa61-086910b5d721";
    let marker = stage.dir.join(format!("launch-ok-{nonce}"));
    let mut launch = serde_json::json!({"nonce":nonce,"version":"0.0.0","build":BUILD,"folder":stage.dir.file_name().unwrap().to_str(),"restart":true,"path":app,"fallback":{"version":VERSION,"build":BUILD}});
    let mut u = Updates::default();
    u.load(root.clone());
    let write = |body: &serde_json::Value| {
        atomic::write(&root.join("launch.json"), body.to_string().as_bytes()).unwrap()
    };
    write(&launch);
    u.confirm(&app);
    assert!(!marker.exists());
    assert_eq!(u.restore.take(), Some(tried.clone()));
    restart::save(&file, vec![]).unwrap();
    launch["version"] = VERSION.into();
    launch["build"] = "99.99".into();
    write(&launch);
    u.confirm(&app);
    assert!(!marker.exists());
    assert_eq!(u.restore.take(), Some(tried.clone()));
    restart::save(&file, vec![]).unwrap();
    launch["build"] = BUILD.into();
    write(&launch);
    u.confirm(tmp.path());
    assert!(!marker.exists());
    assert!(file.exists());
    u.confirm(&app);
    assert_eq!(u.restore, Some(tried));
    assert!(!file.exists());
    let proof: serde_json::Value =
        serde_json::from_slice(&paths::read_regular(&marker, 1024).unwrap()).unwrap();
    assert_eq!(proof["nonce"], nonce);
    assert_eq!(proof["pid"], std::process::id());
    assert_eq!(proof["version"], VERSION);
    assert_eq!(proof["build"], BUILD);
}

#[test]
fn update_311_offline_and_background_states_have_no_reader_row() {
    let mut u = Updates::default();
    for state in [
        State::Idle,
        State::Current,
        State::Checking,
        State::Downloading("0.14.24".into()),
        State::Offline,
        State::Download,
    ] {
        u.state = state;
        assert!(u.menu().1.is_none());
    }
    assert_eq!(u.menu().0, "Download Update…");
    u.state = State::Offline;
    assert_eq!(u.menu().0, "Check for Updates…");
    u.state = State::Failed;
    assert_eq!(u.menu().1.unwrap().0, "Update Failed");
    u.silent = true;
    assert!(u.menu().1.is_none());
}

#[test]
fn update_319_a_clicked_check_that_finds_no_internet_shows_the_failed_mark() {
    let mut u = Updates {
        enabled: true,
        ..Updates::default()
    };
    for state in [State::Failed, State::Offline] {
        u.state = state;
        let (look, tip) = u.start_button().unwrap();
        assert!(matches!(look, Look::Failed));
        assert_eq!(tip, "Couldn't check. Click to try again");
    }
    u.silent = true;
    assert!(matches!(u.start_button().unwrap().0, Look::Idle));
}

#[test]
fn windows_that_end_cove_are_opened_only_once() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Updates");
    let stage = Stage::new(&root).unwrap();
    let app = tmp.path().join("ReaderTrial.app");
    let [waiting, tried] =
        ["relaunch.toml", "relaunch-tried.toml"].map(|name| stage.dir.join(name));
    let record = serde_json::json!({"nonce":"4bff208d-0955-409d-aa61-086910b5d721",
        "version":VERSION,"build":BUILD,"folder":stage.dir.file_name().unwrap().to_str(),
        "restart":true,"path":app,"fallback":{"version":"0.0.0","build":"0.0"}});
    atomic::write(&root.join("launch.json"), record.to_string().as_bytes()).unwrap();
    let started = || {
        let mut u = Updates::default();
        u.load(root.clone());
        u.confirm(&app);
        u.restore
    };
    restart::save(&waiting, vec![]).unwrap();
    assert_eq!(started(), Some(tried.clone()));
    // Cove ended before they were open. It starts without them.
    assert_eq!(started(), None);
    assert!(!tried.exists());

    // The version before gets a try of its own after the new one failed.
    restart::save(&waiting, vec![]).unwrap();
    assert_eq!(started(), Some(tried.clone()));
    restart::save(&waiting, vec![]).unwrap();
    assert_eq!(started(), Some(tried));
    assert_eq!(started(), None);
}

#[test]
fn only_folders_that_nothing_needs_are_cleared_after_a_day() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Updates");
    restart::prepare(&root).unwrap();
    let day = Duration::from_secs(86400);
    let make = |name: &str, holds: &str, age: Duration| {
        let folder = root.join(name);
        std::fs::create_dir_all(folder.join("unpacked")).unwrap();
        std::fs::write(folder.join(holds), b"kept").unwrap();
        let folder = std::fs::File::open(folder).unwrap();
        folder.set_modified(SystemTime::now() - age).unwrap();
    };
    let folders = [
        ("stage-journal", "recovery.json"),
        ("stage-windows", "relaunch.toml"),
        ("stage-tried", "relaunch-tried.toml"),
        ("stage-started", "update"),
        ("stage-offer", "update"),
        ("another", "update"),
    ];
    for (name, holds) in folders {
        make(name, holds, 40 * day);
    }
    make("stage-left", "update", 2 * day);
    make("stage-new", "update", day / 2);
    let outside = tmp.path().join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, root.join("stage-link")).unwrap();
    let there = || {
        let mut names: Vec<_> = std::fs::read_dir(&root)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| !name.starts_with("launch"))
            .collect();
        names.sort();
        names
    };
    let all = there();
    assert_eq!(all.len(), 9);

    let look = || Stage::check(root.clone(), 0, false, Some(root.join("stage-offer")));
    let note = root.join("launch.json");
    atomic::write(&note, b"{\"folder\":").unwrap();
    assert!(look().is_err(), "a test has no app to look for");
    assert_eq!(there(), all, "an unreadable note keeps everything");

    let record = serde_json::json!({"nonce":"","version":VERSION,"build":BUILD,
        "folder":"stage-started","restart":true,"path":"/","fallback":{"version":"","build":""}});
    atomic::write(&note, record.to_string().as_bytes()).unwrap();
    assert!(look().is_err());
    let left: Vec<_> = all
        .into_iter()
        .filter(|name| name != "stage-left")
        .collect();
    assert_eq!(there(), left);
    assert!(outside.exists());
}
