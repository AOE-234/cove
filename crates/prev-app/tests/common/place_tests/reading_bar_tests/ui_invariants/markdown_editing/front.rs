use super::*;

const CLOSED: &str = "This note begins with hidden document information";
const OPEN: &str = "Document information";
const NOTE: &str = "---\ntitle: Lab 4\n---\n# Titration\n\nBring goggles.\n";

#[test]
fn a_click_on_the_quiet_line_shows_and_hides_what_a_note_begins_with() {
    for size in SIZES {
        let mut app = open(NOTE, size);
        app.pointer = mouse::Cursor::Unavailable;
        let theme = cove_theme(false);
        let closed = image_of(&mut app, &theme);
        for (from, to) in [(CLOSED, OPEN), (OPEN, CLOSED)] {
            toolbar_click_label(&mut app, from);
            finish(&mut app);
            assert!(label_bounds(&mut app, to).is_some(), "{size:?}: {to}");
            assert!(label_bounds(&mut app, from).is_none(), "{size:?}: {from}");
            app.pointer = mouse::Cursor::Unavailable;
            assert_eq!(image_of(&mut app, &theme) == closed, to == CLOSED);
        }
        let id = app.doc();
        let note = app.prev.markdown_mut(id).unwrap();
        assert!(!note.has_unsaved_edits());
        assert_eq!(std::fs::read_to_string(note.path()).unwrap(), NOTE);
    }
    let mut app = open("# Titration\n", SIZES[1]);
    assert!(label_bounds(&mut app, CLOSED).is_none());
}
