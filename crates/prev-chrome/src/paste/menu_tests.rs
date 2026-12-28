use super::*;
use objc2_foundation::{NSString, ns_string};

#[test]
fn the_menu_offers_paste_for_text_and_pictures_only() {
    let board = test_board();
    board.clearContents();
    assert!(!can_paste_markup());
    board.setString_forType(
        ns_string!("Good work"),
        ns_string!("public.utf8-plain-text"),
    );
    assert!(can_paste_markup());
    copy_image(&Bitmap {
        width: 1,
        height: 1,
        pixels: vec![255; 4],
    })
    .unwrap();
    assert!(can_paste_markup());
    mark_pages().unwrap();
    assert!(!can_paste_markup());
    assert!(matches!(read(), Ok(Clip::Pages)));
    board.clearContents();
    let unknown = NSString::from_str("com.example.unknown");
    board.setString_forType(ns_string!("x"), &unknown);
    assert!(!can_paste_markup());
}

/// Finder's copy brings the file's icon along, which macOS offers as a
/// picture too; a picture Cove copies brings its file along.
#[test]
fn only_files_copied_as_files_are_taken_for_files() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path().canonicalize().unwrap();
    let paths = ["Omar's essay #1.pdf", "Leaf.png"].map(|name| dir.join(name));
    for path in &paths {
        std::fs::write(path, "x").unwrap();
    }
    copy_test_files(&[&paths[0], &paths[1]]);
    let offered = test_board().types().unwrap();
    assert!(offered.iter().any(|kind| kind.to_string() == "public.tiff"));
    let copied = copied_files().unwrap();
    assert_eq!(copied.paths(), paths);
    std::fs::rename(&paths[1], dir.join("Moved.png")).unwrap();
    assert_eq!(copied.paths()[1], dir.join("Moved.png"));
    // What is copied after Paste was chosen does not change what it found.
    copy_test_files(&[&paths[0]]);
    assert_eq!(copied.paths().len(), 2);
    test_board().clearContents();
    assert_eq!(copied.paths()[1], dir.join("Moved.png"));

    let pixel = png_bytes(1, 1, &[255; 4]).unwrap();
    copy_png(Some(&paths[0]), &pixel, CopyTurn::begin()).unwrap();
    assert!(copied_files().is_none());
    copy_test_files(&[&paths[0]]);
    mark_pages().unwrap();
    assert!(copied_files().is_none());
    let board = test_board();
    board.clearContents();
    board.setString_forType(ns_string!("94"), ns_string!("public.utf8-plain-text"));
    assert!(copied_files().is_none());
}
