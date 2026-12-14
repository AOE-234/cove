//! Replays of the Step 5 saving audit with the expected safe outcomes.

use super::round2::{form_fixture_in_folder, has_text, page_count, student_in_folder};
use super::*;
use prev_pdf::engine::ExportOptions;

const AMPLE: Duration = Duration::from_secs(10);

fn wait(driver: &mut Driver, what: &str, done: impl FnMut(&Driver) -> bool) {
    assert!(driver.run_until(AMPLE, done), "timed out: {what}");
}

fn saved(driver: &Driver, id: window::Id) -> bool {
    driver.pdf(id).unwrap().save_state() == SaveState::Saved
}

fn close(driver: &mut Driver, id: window::Id) {
    driver.send(Message::CloseRequested(id));
    wait(driver, "window closed", |d| d.closed.contains(&id));
}

fn keep_evidence(path: &Path, name: &str) {
    if let Some(directory) = std::env::var_os("STEP6_OUTPUT") {
        std::fs::copy(path, PathBuf::from(directory).join(name)).unwrap();
    }
}

fn external_change_and_recovery(name: &str, save_first: bool, overwrite: bool) {
    use std::io::Write;
    use std::os::unix::fs::MetadataExt;

    let (dir, path) = form_in_folder();
    let mut driver = Driver::timed(15);
    let id = driver.open(&path);
    if save_first {
        driver.edit(id, note("mine first"));
        wait(&mut driver, "my first save", |d| {
            saved(d, id) && notes_on_disk(&path) == ["mine first"]
        });
    }

    let theirs = dir.path().join("incoming.pdf");
    std::fs::write(&theirs, form_pdf()).unwrap();
    let other = driver.open(&theirs);
    driver.edit(other, note("theirs"));
    wait(&mut driver, "their first save", |d| {
        saved(d, other) && notes_on_disk(&theirs) == ["theirs"]
    });
    close(&mut driver, other);
    let bytes = std::fs::read(&theirs).unwrap();
    let before = std::fs::metadata(&path).unwrap();
    if overwrite {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&path)
            .unwrap();
        file.write_all(&bytes).unwrap();
        file.sync_all().unwrap();
    } else {
        std::fs::rename(&theirs, &path).unwrap();
    }
    assert_eq!(
        std::fs::metadata(&path).unwrap().ino() == before.ino(),
        overwrite
    );
    assert_eq!(notes_on_disk(&path), ["theirs"]);

    let newest = if save_first {
        "mine second"
    } else {
        "mine only"
    };
    driver.edit(id, note(newest));
    wait(&mut driver, "autosave reports its outcome", |d| {
        d.pdf(id).unwrap().save_state() == SaveState::Failed
            || std::fs::read(&path).unwrap() != bytes
    });
    assert!(
        std::fs::read(&path).unwrap() == bytes,
        "{name} overwrote the other file"
    );
    assert_eq!(driver.pdf(id).unwrap().save_state(), SaveState::Failed);
    let store = prev_store::versions::VersionStore::default_location().unwrap();
    let versions = store.list(&path);
    assert_eq!(
        versions.len(),
        usize::from(save_first),
        "{name} backed up the wrong file"
    );

    driver.send(Message::CloseRequested(id));
    assert_eq!(driver.pdf(id).unwrap().save_state(), SaveState::Failed);
    assert!(!driver.closed.contains(&id));
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::Unsaved(pdf_window::UnsavedChoice::Export),
    ));
    let recovered = dir.path().join("recovered.pdf");
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::Export(pdf_window::ExportMessage::Target(Ok(Some(
            recovered.clone(),
        )))),
    ));
    wait(&mut driver, "Export a Copy finished", |_| {
        recovered.is_file()
    });
    let mut expected = if save_first {
        vec!["mine first"]
    } else {
        Vec::new()
    };
    expected.push(newest);
    assert_eq!(notes_on_disk(&recovered), expected);
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    keep_evidence(&path, &format!("{name}-other.pdf"));
    keep_evidence(&recovered, &format!("{name}-recovered.pdf"));
}

#[test]
fn a1_replacement_after_first_save_is_left_alone() {
    external_change_and_recovery("a1", true, false);
}

#[test]
fn a1b_replacement_before_first_save_is_left_alone() {
    external_change_and_recovery("a1b", false, false);
}

#[test]
fn a3_in_place_overwrite_is_left_alone() {
    external_change_and_recovery("a3", true, true);
}

#[test]
fn a5_edit_after_each_whole_export_preserves_protection() {
    for (name, choices) in [
        ("plain", vec![]),
        ("password", password_choices("copy")),
        ("flatten", vec![pdf_window::ExportMessage::Flatten(true)]),
        ("reduce", vec![pdf_window::ExportMessage::Reduce(true)]),
    ] {
        let (dir, path) = form_in_folder();
        let locked = MupdfEngine
            .open(&path)
            .unwrap()
            .export(&ExportOptions {
                password: Some("secret".into()),
                ..Default::default()
            })
            .unwrap();
        std::fs::write(&path, locked).unwrap();
        let copy = dir.path().join("copy.pdf");
        let mut driver = Driver::new();
        let id = driver.open_locked(&path, "secret");
        driver.export(id, &choices, &copy);
        wait(&mut driver, "whole export written", |_| copy.is_file());
        driver.edit(id, note("after the export"));
        close(&mut driver, id);
        assert!(MupdfEngine.open(&path).unwrap().needs_password(), "{name}");
        assert_eq!(
            notes_unlocked(&path, Some("secret")),
            Some(vec!["after the export".into()]),
            "{name}"
        );
        keep_evidence(&path, &format!("a5-{name}-original.pdf"));
        keep_evidence(&copy, &format!("a5-{name}-export.pdf"));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn step5_clean_share_after_export_then_replacement() {
    for did_export in [false, true] {
        let (dir, path) = form_in_folder();
        let mut d = Driver::timed(15);
        let id = d.open(&path);
        d.edit(id, note("open student"));
        wait(&mut d, "saved", |d| {
            saved(d, id) && notes_on_disk(&path) == ["open student"]
        });
        if did_export {
            let copy = dir.path().join("copied.pdf");
            d.export(id, &[], &copy);
            wait(&mut d, "export", |_| copy.exists());
            assert_eq!(notes_on_disk(&copy), ["open student"]);
        }
        d.send(Message::WindowFocused(id));
        let share = |d: &mut Driver| {
            let _ = prev::share_macos::take_settled();
            d.send(Message::External(External::SaveForShare));
            wait(d, "Share settled", |d| d.prev.share_wait.is_none());
            prev::share_macos::take_settled()
        };
        if !did_export {
            assert_eq!(share(&mut d), Some(true));
        }
        let theirs = dir.path().join("incoming.pdf");
        std::fs::write(&theirs, form_pdf()).unwrap();
        let other = d.open(&theirs);
        d.edit(other, note("different student"));
        wait(&mut d, "other saved", |d| saved(d, other));
        close(&mut d, other);
        std::fs::rename(&theirs, &path).unwrap();
        d.send(Message::WindowFocused(id));
        assert!(saved(&d, id));
        assert_eq!(share(&mut d), Some(false));
        assert_eq!(notes_on_disk(&path), ["different student"]);
    }
}

#[test]
fn step5_quit_keeps_an_edit_in_an_already_settled_window() {
    use iced::futures::executor::block_on;
    use prev_pdf::worker::flatten;
    use std::sync::mpsc;

    let (dir_a, a) = form_fixture_in_folder();
    let (_dir_b, b) = form_fixture_in_folder();
    let mut d = Driver::new();
    let wa = d.open(&a);
    let wb = d.open(&b);
    d.edit(wb, note("B before Quit"));
    wait(&mut d, "B's edit accepted", |d| {
        d.pdf(wb).unwrap().edits() > 0
    });
    // Hold B's real document queue as a slow export could.
    let (entered, busy) = mpsc::channel();
    let (release, released) = mpsc::channel();
    let hold = d.pdf(wb).unwrap().document().unwrap().export(
        ExportOptions::default(),
        Box::new(move |_| {
            entered.send(()).unwrap();
            released
                .recv_timeout(Duration::from_secs(15))
                .map_err(|e| e.to_string())
        }),
    );
    busy.recv_timeout(AMPLE).unwrap();
    d.quit(wb);
    wait(&mut d, "A settled while B was saving", |d| {
        !d.prev.closing.contains_key(&d.prev.doc(wa))
            && d.pdf(wb).unwrap().save_state() == SaveState::Saving
    });
    d.edit(wa, note("A after Quit began"));
    wait(&mut d, "A's new edit accepted", |d| {
        d.pdf(wa).unwrap().edits() > 0
    });
    let live = dir_a.path().join("live.pdf");
    let target = live.clone();
    flatten(block_on(d.pdf(wa).unwrap().document().unwrap().export(
        ExportOptions::default(),
        Box::new(move |bytes| std::fs::write(target, bytes).map_err(|e| e.to_string())),
    )))
    .unwrap();
    assert_eq!(notes_on_disk(&live), ["A after Quit began"]);
    release.send(()).unwrap();
    flatten(block_on(hold)).unwrap();
    wait(&mut d, "Quit after release", |d| d.exited);
    assert_eq!(notes_on_disk(&b), ["B before Quit"]);
    assert_eq!(
        notes_on_disk(&a),
        notes_on_disk(&live),
        "Quit left an accepted edit unwritten"
    );
    keep_evidence(&a, "quit-a.pdf");
    keep_evidence(&b, "quit-b.pdf");
}

fn select_second_thumbnail(d: &mut Driver, id: window::Id) {
    let open = d.prev.shortcut(d.prev.doc(id), Action::Thumbnails);
    d.add(open);
    d.send(Message::Pdf(
        d.prev.doc(id),
        pdf_window::Message::ThumbnailPressed(1),
    ));
    d.send(Message::Pdf(
        d.prev.doc(id),
        pdf_window::Message::ThumbnailsReleased,
    ));
    assert_eq!(d.pdf(id).unwrap().viewer().unwrap().target_pages(), vec![1]);
}

fn backspace(d: &mut Driver, id: window::Id, modifiers: Modifiers) {
    d.send(Message::Key(
        id,
        Key::Named(keyboard::key::Named::Backspace),
        modifiers,
    ));
}

fn page_command() -> Modifiers {
    if cfg!(target_os = "macos") {
        Modifiers::LOGO
    } else {
        Modifiers::CTRL
    }
}

#[test]
fn step5_find_handoff_keeps_the_selected_sheet() {
    let (_dir, path) = student_in_folder("FOCUS");
    let mut d = Driver::new();
    let id = d.open(&path);
    select_second_thumbnail(&mut d, id);
    let find = d.prev.shortcut(d.prev.doc(id), Action::Find);
    // This key arrives before iced applies Find's widget operations.
    backspace(&mut d, id, Modifiers::default());
    assert!(
        d.pdf(id)
            .unwrap()
            .viewer()
            .unwrap()
            .selected_pages
            .is_empty()
    );
    backspace(&mut d, id, page_command());
    d.add(find);
    close(&mut d, id);
    assert_eq!(page_count(&path, None), Some(3));
    assert!(has_text(&path, "FOCUS STUDENT PAGE 2"));
    keep_evidence(&path, "find-after.pdf");
}

#[test]
fn search_focus_clears_thumbnail_selection() {
    let (_dir, path) = student_in_folder("FOCUS");
    let mut d = Driver::new();
    let id = d.open(&path);
    select_second_thumbnail(&mut d, id);
    d.send(Message::Pdf(
        d.prev.doc(id),
        pdf_window::Message::SearchFocusChanged(true),
    ));
    assert!(
        d.pdf(id)
            .unwrap()
            .viewer()
            .unwrap()
            .selected_pages
            .is_empty()
    );
    backspace(&mut d, id, page_command());
    close(&mut d, id);
    assert_eq!(page_count(&path, None), Some(3));
}

#[test]
fn plain_backspace_on_a_thumbnail_keeps_every_page() {
    let (_dir, path) = student_in_folder("KEY");
    let mut d = Driver::new();
    let id = d.open(&path);
    select_second_thumbnail(&mut d, id);
    backspace(&mut d, id, Modifiers::default());
    close(&mut d, id);
    assert_eq!(page_count(&path, None), Some(3));
}

#[test]
fn command_backspace_deletes_the_selected_thumbnail() {
    let (_dir, path) = student_in_folder("KEY");
    let mut d = Driver::new();
    let id = d.open(&path);
    select_second_thumbnail(&mut d, id);
    backspace(&mut d, id, page_command());
    close(&mut d, id);
    assert_eq!(page_count(&path, None), Some(2));
    assert!(has_text(&path, "KEY STUDENT PAGE 1"));
    assert!(!has_text(&path, "KEY STUDENT PAGE 2"));
    assert!(has_text(&path, "KEY STUDENT PAGE 3"));
    keep_evidence(&path, "command-backspace.pdf");
}

#[test]
fn plain_backspace_deletes_a_selected_annotation() {
    let (_dir, path) = form_in_folder();
    let mut d = Driver::timed(15);
    let id = d.open(&path);
    d.edit(id, note("delete me"));
    wait(&mut d, "note selected and written", |d| {
        d.pdf(id).unwrap().viewer().unwrap().edit.selected.is_some()
            && saved(d, id)
            && notes_on_disk(&path) == ["delete me"]
    });
    backspace(&mut d, id, Modifiers::default());
    close(&mut d, id);
    assert!(notes_on_disk(&path).is_empty());
    assert_eq!(page_count(&path, None), Some(1));
}

#[cfg(target_os = "macos")]
#[test]
fn pdf_autosave_keeps_finder_tags_and_date_created() {
    use std::os::macos::fs::MetadataExt;
    use std::process::Command;

    const TAG: &str = "com.apple.metadata:_kMDItemUserTags";
    // Binary property list with the red Finder tag "Grade".
    const TAG_BYTES: &str = "62706c6973743030a1015747726164650a36080a0000000000000101000000000000000200000000000000000000000000000012";
    let (_dir, path) = form_in_folder();
    let date = || {
        let meta = std::fs::metadata(&path).unwrap();
        (meta.st_birthtime(), meta.st_birthtime_nsec())
    };
    let tag = || {
        let output = Command::new("/usr/bin/xattr")
            .args(["-px", TAG])
            .arg(&path)
            .output()
            .unwrap();
        assert!(output.status.success(), "{:?}", output);
        String::from_utf8(output.stdout)
            .unwrap()
            .split_whitespace()
            .collect::<String>()
            .to_ascii_lowercase()
    };
    let original_date = date();
    assert!(
        Command::new("/usr/bin/SetFile")
            .args(["-d", "02/13/2009 12:00:00"])
            .arg(&path)
            .status()
            .unwrap()
            .success()
    );
    assert!(
        Command::new("/usr/bin/xattr")
            .args(["-wx", TAG, TAG_BYTES])
            .arg(&path)
            .status()
            .unwrap()
            .success()
    );
    let historical = date();
    assert!(historical < original_date);
    assert_eq!(tag(), TAG_BYTES);

    let mut d = Driver::timed(15);
    let id = d.open(&path);
    d.edit(id, note("checked by autosave"));
    wait(&mut d, "autosave completed", |d| {
        saved(d, id) && notes_on_disk(&path) == ["checked by autosave"]
    });
    assert_eq!(date(), historical);
    assert_eq!(tag(), TAG_BYTES);
    keep_evidence(&path, "metadata-autosave.pdf");
}

#[test]
fn step5_photo_mark_export_and_close() {
    use image_window::Message as I;
    use std::os::unix::fs::PermissionsExt;

    let mut results = Vec::new();
    for rotate in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().canonicalize().unwrap().join("grade.png");
        let base = ::image::Rgba([200, 30, 30, 255]);
        ::image::RgbaImage::from_pixel(150, 100, base)
            .save(&path)
            .unwrap();
        let count = || {
            ::image::open(&path)
                .unwrap()
                .to_rgba8()
                .pixels()
                .filter(|p| **p != base)
                .count()
        };
        let old = std::fs::read(&path).unwrap();
        let tag = if rotate { "rotated" } else { "clean" };
        keep_evidence(&path, &format!("photo-{tag}-start.png"));
        let mut d = Driver::new();
        let id = d.open(&path);
        if rotate {
            std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
            d.send(Message::Image(
                d.prev.doc(id),
                I::Edit(image_window::Edit::RotateRight),
            ));
            let failed = d.run_until(AMPLE, |d| {
                d.images(id).unwrap().save_state() == SaveState::Failed
            });
            std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
            assert!(failed, "rotation did not report a genuine failed write");
            assert_eq!(std::fs::read(&path).unwrap(), old);
        }
        d.send(Message::Image(d.prev.doc(id), I::ToggleMarkup));
        wait(&mut d, "markup viewer", |d| {
            d.images(id)
                .unwrap()
                .agent_markup()
                .is_some_and(|(_, viewer, _)| viewer.is_some())
        });
        d.send(Message::Image(
            d.prev.doc(id),
            I::Markup(
                0,
                pdf_window::Message::Edit(EditMessage::Agent(Box::new(note("Grade A")))),
            ),
        ));
        wait(&mut d, "photo markup accepted", |d| {
            d.images(id)
                .unwrap()
                .agent_markup()
                .is_some_and(|(_, viewer, _)| {
                    viewer.is_some_and(|viewer| viewer.edit.selected.is_some())
                })
        });
        d.send(Message::Image(d.prev.doc(id), I::Export));
        d.send(Message::Image(d.prev.doc(id), I::ExportFormat("png")));
        d.send(Message::Image(
            d.prev.doc(id),
            I::ExportTarget(Ok(Some((path.clone(), Vec::new())))),
        ));
        let done = prev::fl!("export-done", path = path.display().to_string());
        wait(&mut d, "marked export completed", |d| {
            d.images(id).unwrap().notices().contains(&done.as_str())
        });
        assert!(count() > 0, "{tag} export had no marked pixels");
        let store = prev_store::versions::VersionStore::default_location().unwrap();
        let kept_original = store
            .list(&path)
            .iter()
            .any(|v| store.contents(&path, v).unwrap() == old);
        keep_evidence(&path, &format!("photo-{tag}-export.png"));
        close(&mut d, id);
        results.push((tag, count(), kept_original));
        assert_eq!(
            image_size(&path),
            if rotate { (100, 150) } else { (150, 100) }
        );
        keep_evidence(&path, &format!("photo-{tag}-close.png"));
    }
    assert!(
        results
            .iter()
            .all(|(_, marked_pixels, kept_original)| *marked_pixels > 0 && *kept_original),
        "photo, marked pixels after Close, original bytes kept: {results:?}"
    );
}
