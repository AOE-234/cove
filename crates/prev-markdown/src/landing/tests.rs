use super::*;

#[test]
fn every_block_on_the_page_is_found_in_the_source() {
    let text = "---\ntitle: a\n---\n# One\n\nWords ![](a.png) after\n\n- a\n\n- b\n\n***\n\n$$x$$\n\n| a |\n|---|\n| b |\n\n<div>\nhtml\n</div>\n\n```rust\nfn a() {}\n```\n\n    indented\n\n[a]: b.md\n\nLast\n";
    let blocks = iced::widget::markdown::parse(text).count();
    let sources: Vec<_> = (0..blocks)
        .map(|index| &text[block_source(text, index).unwrap()])
        .collect();
    assert_eq!(sources[0].trim(), "# One");
    assert_eq!(sources[blocks - 1].trim(), "Last");
    assert!(sources.is_sorted_by_key(|source| source.as_ptr()));
    assert_eq!(block_source(text, blocks), None);
}

#[test]
fn a_block_between_dividers_is_found_in_the_source() {
    let text = "+++\ntitle = 1\n+++\n# One\n\n+++\nb\n+++\n\n---\nc\n\n---\nLast\n";
    let blocks = iced::widget::markdown::parse(text).count();
    let last = block_source(text, blocks - 1).unwrap();
    assert_eq!(text[last].trim(), "Last");
    assert_eq!(text[block_source(text, 1).unwrap()].trim(), "+++\nb\n+++");
    assert_eq!(block_source(text, blocks), None);
}
