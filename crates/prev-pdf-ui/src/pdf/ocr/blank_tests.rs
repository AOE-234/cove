use super::macos::is_effectively_blank;

#[test]
fn a_narrow_column_of_text_is_not_a_blank_page() {
    const WIDTH: usize = 620;
    let mut page = vec![255_u8; WIDTH * 40 * 4];
    assert!(is_effectively_blank(&page));
    for row in 10..30 {
        for column in 1..30 {
            let at = (row * WIDTH + column) * 4;
            page[at..at + 3].fill(0);
        }
    }
    assert!(!is_effectively_blank(&page));
    assert!(is_effectively_blank(&[]));
}
