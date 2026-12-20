use super::*;
use prev_pdf::geometry::Rect;

#[test]
fn sticky_note_row_uses_pdf_color_with_a_coral_fallback() {
    let mut note = Annotation::new("test", Kind::Note, Rect::new(0., 0., 10., 10.));
    note.style.color = Some(SWATCHES[3].0);
    let mut highlight = Annotation::new(
        "highlight",
        Kind::Markup {
            style: TextMarkup::Highlight,
            quads: vec![],
        },
        note.rect,
    );
    highlight.style.color = Some(HIGHLIGHT_COLORS[0].0);
    assert_eq!(note_pin_color(&note), SWATCHES[3].0);
    note.style.color = None;
    assert_eq!(note_pin_color(&note), Rgb::CREAM_CORAL);
    for theme in [Theme::Light, Theme::Dark] {
        assert_eq!(
            note_row_tint(&highlight, &theme),
            to_color(HIGHLIGHT_COLORS[0].0)
        );
    }
}

#[test]
fn collapsed_notes_fit_four_lines_and_taper_the_last_three_words() {
    let width = 192.;
    let chip = 44.;
    let contents = "A complete explanation connects the original observation to the expected result.             The next step is to review the calculations, confirm the units and label the horizontal axis.             Compare each of the values again with the original reading before drawing a conclusion.";
    let (lines, more) = collapsed_note(contents, width, chip, false);
    assert_eq!(lines.len(), 4);
    assert!(more);
    assert!(lines[..3].iter().all(|line| note_width(line) <= width));
    let last = &lines[3];
    assert!(note_width(last) + MORE_GAP + chip <= width);
    let words: Vec<_> = fade_words(last).collect();
    assert!(words.len() >= 3);
    assert_eq!(
        words[words.len() - 3..]
            .iter()
            .map(|(_, alpha)| *alpha)
            .collect::<Vec<_>>(),
        FADE
    );
    assert_eq!(
        fade_words("two words").collect::<Vec<_>>(),
        [("two", 0.48), ("words", 0.28)]
    );
    assert_eq!(
        collapsed_note("One\n  short note", width, chip, false),
        (vec!["One short note".into()], false)
    );
    let (long, overflow) = collapsed_note(&"ñ".repeat(100), width, chip, false);
    assert!(overflow);
    assert_eq!(long[0].chars().count() % 2, 0);
}

#[test]
fn text_run_bar_stays_inside_right_and_top_viewport_edges() {
    let viewport = iced::Size::new(900.0, 700.0);
    let width = 260.;
    let (x, y) = text_run_bar_position(800.0, 560.0, 32.0, width, viewport);
    assert!(x >= TEXT_RUN_BAR_MARGIN);
    assert!(
        x + width <= viewport.width - TEXT_RUN_BAR_MARGIN + 0.01,
        "bar right edge {} exceeds viewport {}",
        x + width,
        viewport.width
    );
    assert!(y > 592.0);
    let (_, above) = text_run_bar_position(720., 650., 32., width, viewport);
    assert!(above + TEXT_RUN_BAR_HEIGHT < 650.);

    let (top_x, top_y) = text_run_bar_position(400.0, 12.0, 32.0, width, viewport);
    assert_eq!(top_x, 270., "centered under the card");
    assert!(
        top_y >= 12.0 + 32.0,
        "bar near top edge should flip below the field, got {top_y}"
    );
    assert!(top_y + TEXT_RUN_BAR_HEIGHT <= viewport.height);
}
