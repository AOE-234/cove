use super::*;

#[test]
fn cove_05_pkg_b_share_distinguishes_web_wrappers_and_normal_apps() {
    for (bundle, kind) in [
        ("com.google.Chrome.app.gmail", AppKind::Web),
        ("com.apple.Safari.WebApp.calendar", AppKind::Web),
        ("com.google.Chrome", AppKind::Browser),
        ("com.apple.Safari", AppKind::Browser),
        ("com.openai.chat", AppKind::Ordinary),
    ] {
        assert_eq!(bundle_kind(bundle), kind, "{bundle}");
    }
}

/// Each system service keeps its own name in the reader's order and hidden
/// list, whichever of the others this Mac offers.
#[test]
fn a_system_service_goes_by_its_own_name() {
    let offered = preferred_services();
    for (id, service) in &offered {
        assert_eq!(service_id(service), *id);
    }
    let ids: Vec<_> = customizer_entries(&[], &["messages".into(), "mail".into()])
        .into_iter()
        .map(|entry| entry.id)
        .collect();
    assert_eq!(ids, ["messages", "mail", "airdrop"]);
    assert!(
        offered
            .iter()
            .all(|(id, _)| ids.iter().any(|entry| entry == id))
    );
}

#[test]
fn share_requires_an_existing_file_with_all_acknowledged_edits_saved() {
    let clean = ShareStatus {
        edited: 3,
        saved: 3,
        draft: false,
        stale: false,
    };
    assert!(clean.permits(true));
    assert!(!clean.permits(false));
    assert!(
        !ShareStatus {
            draft: true,
            ..clean
        }
        .permits(true)
    );
    // A PDF redaction or image edit advances the edit generation. The saved
    // generation stays behind during the delay, during the write and on error.
    let unsaved = ShareStatus { edited: 4, ..clean };
    assert!(!unsaved.permits(true));
    assert!(
        ShareStatus {
            saved: 4,
            ..unsaved
        }
        .permits(true)
    );
    // After an export that may leave the file without its edits, the
    // window's file stays unshared, saved generations or not.
    assert!(
        !ShareStatus {
            stale: true,
            ..clean
        }
        .permits(true)
    );
}

/// The native menu asks [`front_file`] for the file each time it fills
/// and again when a service is chosen; that check holds the key
/// window, the file and the window's status together.
#[test]
fn the_front_file_needs_the_key_window_the_file_and_a_permitting_status() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("graded.pdf");
    std::fs::write(&path, "sample").unwrap();
    let clean = ShareStatus::default();
    let document = |status| Some((7, path.clone(), status));
    assert_eq!(
        front_file(7, document(clean).as_ref()),
        Some(path.as_path())
    );
    assert_eq!(front_file(8, document(clean).as_ref()), None);
    assert_eq!(front_file(7, None), None);
    for status in [
        ShareStatus { edited: 1, ..clean },
        ShareStatus {
            draft: true,
            ..clean
        },
        ShareStatus {
            stale: true,
            ..clean
        },
    ] {
        assert!(!status.permits(true));
        assert_eq!(front_file(7, document(status).as_ref()), None);
    }
    let missing = Some((7, dir.path().join("gone.pdf"), clean));
    assert_eq!(front_file(7, missing.as_ref()), None);
}

/// Edits the window can write itself leave the services listed;
/// choosing one then waits for the write, and the file is handed over
/// only once [`front_file`] permits it. Text not applied, markup and
/// the export latch keep Share off as before.
#[test]
fn share_lists_services_for_edits_the_window_writes_first() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("form.pdf");
    std::fs::write(&path, "sample").unwrap();
    let clean = ShareStatus::default();
    let document = |status| Some((7, path.clone(), status));
    let unsaved = ShareStatus {
        edited: 2,
        saved: 1,
        ..clean
    };
    assert!(unsaved.waits_for_save(true));
    assert!(!unsaved.waits_for_save(false));
    assert_eq!(
        listed_file(7, document(unsaved).as_ref()),
        Some(path.as_path())
    );
    assert_eq!(front_file(7, document(unsaved).as_ref()), None);
    assert_eq!(listed_file(8, document(unsaved).as_ref()), None);
    // Written: listed, and handed over.
    let written = ShareStatus {
        saved: 2,
        ..unsaved
    };
    assert_eq!(
        front_file(7, document(written).as_ref()),
        Some(path.as_path())
    );
    for status in [
        ShareStatus {
            draft: true,
            ..unsaved
        },
        ShareStatus {
            stale: true,
            ..unsaved
        },
        ShareStatus {
            stale: true,
            ..clean
        },
    ] {
        assert!(!status.waits_for_save(true));
        assert_eq!(listed_file(7, document(status).as_ref()), None);
    }
    let missing = Some((7, dir.path().join("gone.pdf"), unsaved));
    assert_eq!(listed_file(7, missing.as_ref()), None);
}

#[test]
fn the_only_shared_item_is_the_local_file_url() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Notes #1 — 50%.md");
    std::fs::write(&path, "sample").unwrap();
    let url = file_url(&path).unwrap();
    let items = attachment(&url);
    assert_eq!(items.count(), 1);
    let file = items.objectAtIndex(0).downcast::<NSURL>().unwrap();
    assert!(file.isFileURL());
    assert_eq!(file.path().unwrap().to_string(), path.to_string_lossy());
}
