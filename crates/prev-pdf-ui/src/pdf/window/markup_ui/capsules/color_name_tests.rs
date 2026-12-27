use super::*;

#[test]
fn a_replaced_color_is_named_by_its_own_code() {
    let (_dir, mut window) = crate::pdf::window::tests::open_test_pdf();
    let mut prefs = super::super::ColorPrefs::default();
    for palette in [ColorPalette::Pen, ColorPalette::Text] {
        let replaced = [("0".to_owned(), "#7B2FF7".to_owned())];
        prefs
            .palette_overrides
            .insert(palette.key().to_owned(), replaced.into_iter().collect());
    }
    window.set_color_prefs(prefs);
    let names = |item| -> Vec<_> {
        let (colors, _) = color_choices(&window, item, window.viewer().unwrap()).unwrap();
        colors.into_iter().map(|(name, _)| name).collect()
    };
    assert_eq!(
        names(Item::PenColor),
        ["#7B2FF7", "Blue", "Green", "Yellow", "Red"]
    );
    assert_eq!(names(Item::TextColor), ["#7B2FF7", "Blue", "Red", "Green"]);
    assert_eq!(names(Item::NoteColor)[0], "Cove Coral");
}
