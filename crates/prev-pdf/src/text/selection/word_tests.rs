use super::*;

fn picked(line: &str, at: usize) -> Option<String> {
    let chars: Vec<_> = line
        .chars()
        .enumerate()
        .map(|(i, character)| TextChar {
            character,
            quad: Rect::new(i as f32 * 10., 0., i as f32 * 10. + 10., 12.).into(),
        })
        .collect();
    let page = TextLayout {
        lines: vec![TextLine {
            bounds: Rect::new(0., 0., chars.len() as f32 * 10., 12.),
            chars,
        }],
    };
    let word = page.select_word(Point::new(at as f32 * 10. + 2., 6.))?;
    Some(page.text(word))
}

#[test]
fn a_word_keeps_the_apostrophe_inside_it_and_not_the_quotes_around_it() {
    for line in ["I don't know", "I don’t know"] {
        for at in 2..7 {
            assert_eq!(picked(line, at).as_deref(), Some(&line[2..line.len() - 5]));
        }
    }
    assert_eq!(picked("rock'n'roll", 5).as_deref(), Some("rock'n'roll"));
    for quoted in ["'word' by", "‘word’ by"] {
        assert_eq!(picked(quoted, 2).as_deref(), Some("word"));
    }
    assert_eq!(picked("the dogs' bowl", 6).as_deref(), Some("dogs"));
    assert_eq!(picked("the '90s", 6).as_deref(), Some("90s"));
    assert_eq!(picked("a ' b", 2), None);
}
