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
    mark_pages();
    assert!(!can_paste_markup());
    board.clearContents();
    let unknown = NSString::from_str("com.example.unknown");
    board.setString_forType(ns_string!("x"), &unknown);
    assert!(!can_paste_markup());
}
