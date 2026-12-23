//! Words the tests share.

/// What the Look Up item says for a selection.
pub fn look_up_item(word: Option<&str>) -> String {
    let what = word.map_or_else(String::new, |word| format!(" “{word}”"));
    format!("Look Up{what} on Google")
}
