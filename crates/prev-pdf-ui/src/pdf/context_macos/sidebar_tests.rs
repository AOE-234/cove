use super::*;
use prev_pdf::annotation::Kind;

#[test]
fn package_a_menus_only_navigate_or_open_editors() {
    let item = |id, label: &str| MenuEntry::item(id, label.to_owned());
    assert_eq!(
        note_entries("23", &Kind::Note, true),
        [
            item(MenuPick::GoToNote, "Go to Page 23"),
            item(MenuPick::EditNote, "Edit Note"),
            item(MenuPick::CopyNote, "Copy"),
        ]
    );
    assert_eq!(
        note_entries("iv", &Kind::FreeText, false),
        [
            item(MenuPick::GoToNote, "Go to Page iv"),
            item(MenuPick::EditNote, "Edit Text")
        ]
    );
    assert_eq!(
        note_entries("3", &Kind::Square, false),
        [item(MenuPick::GoToNote, "Go to Page 3")]
    );
    assert_eq!(
        bookmark_entries(),
        [
            item(MenuPick::RenameBookmark, "Rename Bookmark"),
            item(MenuPick::DeleteBookmark, "Remove Bookmark")
        ]
    );
    assert_eq!(
        toolbar_entries(),
        [item(MenuPick::CustomizeToolbar, "Customize Toolbar")]
    );
    assert_eq!(
        annotation_entries(&Kind::Redact),
        [
            item(MenuPick::ApplyRedactions, "Apply Redactions"),
            MenuEntry::Divider,
            item(MenuPick::DeleteNote, "Delete Redaction"),
        ]
    );
    let thumbs = thumbnail_entries(false, 2, true, Some(1));
    assert!(thumbs.contains(&item(MenuPick::Page(Command::Bookmark), "Add Bookmark")));
    assert!(thumbs.contains(&item(MenuPick::CopyPages, "Copy Pages")));
    assert!(thumbs.contains(&item(MenuPick::PastePages, "Paste Page")));
    let inserting = thumbs
        .iter()
        .find_map(|e| match e {
            MenuEntry::Submenu { items, .. } => Some(items.clone()),
            _ => None,
        })
        .unwrap();
    assert!(inserting.contains(&item(MenuPick::InsertBlank, "Insert Blank Page")));
    assert!(inserting.contains(&item(MenuPick::InsertFile, "Insert from File")));
    assert!(thumbs.contains(&item(MenuPick::ExportPages, "Export")));
    let bookmarked_thumbs = thumbnail_entries(true, 1, true, None);
    assert!(bookmarked_thumbs.contains(&item(
        MenuPick::Page(Command::RemoveBookmark),
        "Remove Bookmark"
    )));
    assert_eq!(Command::Bookmark.label(""), "Add Bookmark");
    assert_eq!(Command::RemoveBookmark.label(""), "Remove Bookmark");
}
