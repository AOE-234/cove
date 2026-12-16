use super::photo_save_help;

#[test]
fn photo_save_help_distinguishes_in_place_save_from_export_copy() {
    assert_eq!(photo_save_help(false), "Save your changes to this file.");
    let export = photo_save_help(true);
    assert!(export.contains("separate copy"), "{export}");
    assert!(export.contains("unchanged"), "{export}");
}
