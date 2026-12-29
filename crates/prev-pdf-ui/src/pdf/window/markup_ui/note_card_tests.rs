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

#[test]
fn typing_above_the_view_does_not_leave_words_or_controls_on_the_top_edge() {
    use iced::advanced::renderer::{Headless, Style};
    use iced_runtime::user_interface::UserInterface;
    use prev_pdf::geometry::Point;
    let (_dir, mut window) = super::super::tests::open_test_pdf();
    let _ = window.update(Message::Edit(EditMessage::CreateContextText {
        page: 0,
        point: Point::new(30., 30.),
        note: false,
    }));
    let _ = window.update(Message::Edit(EditMessage::TextAction(
        text_editor::Action::Edit(text_editor::Edit::Paste(Arc::new("Grade 92".into()))),
    )));
    let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
        ui::font::TEXT,
        iced::Pixels(14.),
        Some("tiny-skia"),
    ))
    .unwrap();
    let mut draw = |window: &PdfWindow| {
        let mut ui = UserInterface::build(
            window.page_editors(window.viewer().unwrap()).unwrap(),
            iced::Size::new(700., 300.),
            Default::default(),
            &mut renderer,
        );
        ui.draw(
            &mut renderer,
            &Theme::Light,
            &Style {
                text_color: Color::BLACK,
            },
            iced::mouse::Cursor::Unavailable,
        );
        renderer.screenshot(iced::Size::new(1400, 600), 2., Color::WHITE)
    };
    let viewer = window.viewer_mut().unwrap();
    let (x, y) = viewer.layout.to_document(0, Point::new(30., 30.)).unwrap();
    viewer.view.x = x - 60.;
    viewer.view.y = y - 80.;
    let visible = draw(&window);
    assert!(visible.iter().any(|&c| c < 220));
    window.viewer_mut().unwrap().view.y += 500.;
    assert!(draw(&window).iter().all(|&c| c == 255));
    window.viewer_mut().unwrap().view.y -= 500.;
    assert!(visible == draw(&window));
}

#[test]
fn a_size_can_be_typed_with_a_comma() {
    use crate::pdf::window::Customize;
    use favorites::FavoriteEvent as Favorite;
    use prev_store::settings::{FavoriteStyle, MarkupItem};
    for typed in ["12,5", " 12.5 "] {
        assert_eq!(typed_size(typed), Some(12.5));
        for item in [MarkupItem::Pen, MarkupItem::Text] {
            let (_dir, mut window) = super::super::tests::open_test_pdf();
            let _ = window.update(Message::Customize(Customize::Open));
            for event in [
                Favorite::New,
                Favorite::Tool(item),
                Favorite::Name("Half".into()),
                Favorite::Size(typed.into()),
                Favorite::Save,
            ] {
                let _ = window.update(Message::Favorite(event));
            }
            let saved = window.toolbar_favorites.first().map(|f| f.style.clone());
            let size = match saved {
                Some(FavoriteStyle::Pen { width }) => width,
                Some(FavoriteStyle::Text { size, .. }) => size,
                other => panic!("{typed}: {other:?}"),
            };
            assert_eq!(size, 12.5);
        }
    }
    assert_eq!(typed_size("1,2,5"), None);
}

/// Counts the words laid out, which a gap in a card's place has none of.
#[derive(Default)]
struct Built(usize);

impl iced::advanced::widget::Operation for Built {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
        operate(self);
    }

    fn text(&mut self, _: Option<&iced::widget::Id>, _: iced::Rectangle, _: &str) {
        self.0 += 1;
    }
}

#[test]
fn note_cards_keep_the_same_pixels_after_scrolling_expanding_and_filtering() {
    use iced::advanced::renderer::{Headless, Style};
    use iced_runtime::user_interface::UserInterface;
    let (_dir, mut w) = super::super::tests::open_test_pdf();
    w.sidebar = Some(Sidebar::Notes);
    let marks = (0..120)
        .map(|index| {
            let kind = if index % 4 == 0 {
                Kind::Square
            } else {
                Kind::Note
            };
            let mut note = Annotation::new(index.to_string(), kind, Rect::new(0., 0., 24., 24.));
            note.named = true;
            note.contents = format!(
                "Comment {index} {}",
                "Check the units. ".repeat(index % 9 + 1)
            );
            note
        })
        .collect();
    w.replace_notes(0, vec![(0, marks)]);
    w.note_folders.push(prev_store::note_folders::NoteFolder {
        id: 1,
        name: "Lab".into(),
        collapsed: false,
        notes: (0..25).map(|i| i.to_string()).collect(),
    });
    let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
        ui::font::TEXT,
        iced::Pixels(14.),
        Some("tiny-skia"),
    ))
    .unwrap();
    let mut draw = |w: &PdfWindow, width: f32| {
        let mut ui = UserInterface::build(
            w.notes_view(w.viewer().unwrap()),
            iced::Size::new(width, 470.),
            Default::default(),
            &mut renderer,
        );
        let mut scroll = iced::advanced::widget::operation::scrollable::scroll_to(
            w.results.rail.clone(),
            iced::widget::scrollable::AbsoluteOffset {
                x: None,
                y: Some(w.results.rail_y),
            },
        );
        ui.operate(&renderer, &mut scroll);
        let mut built = Built::default();
        ui.operate(&renderer, &mut built);
        ui.draw(
            &mut renderer,
            &Theme::Light,
            &Style {
                text_color: Color::BLACK,
            },
            iced::mouse::Cursor::Unavailable,
        );
        let size = iced::Size::new((width * 2.) as u32, 940);
        (renderer.screenshot(size, 2., Color::WHITE), built.0)
    };
    for (step, y, width) in [
        (0, 0., 270.),
        (1, 1800., 270.),
        (2, 500., 270.),
        (3, 950., 312.),
        (4, 2000., 312.),
        (5, 50000., 312.),
        (6, 600., 312.),
        (7, 600., 312.),
        (8, 600., 312.),
    ] {
        w.results.rail_y = y;
        match step {
            2 => {
                w.expanded_notes.insert((0, "8".into()));
            }
            3 => w.note_filter = super::super::NoteFilter::NotesAndText,
            4 => w.note_folders[0].collapsed = true,
            // A note above the view grows, a card is pressed, one opens.
            6 => {
                let mut notes = w.notes.clone();
                notes[0].1[30].contents = "Check the units. ".repeat(20);
                w.replace_notes(1, notes);
            }
            7 => {
                let pressed = iced::Point::new(100., 300.);
                let _ = w.update(Message::NoteCardPressed(0, "40".into(), pressed));
                assert!(w.note_drag.is_some());
            }
            8 => {
                w.expanded_notes.insert((0, "30".into()));
            }
            _ => {}
        }
        let (actual, built) = draw(&w, width);
        w.results.note_heights.take();
        let (full, all) = draw(&w, width);
        assert!(full.iter().any(|&c| c < 170));
        assert!(actual == full && draw(&w, width).0 == full, "step {step}");
        if step >= 6 {
            assert!(built * 2 < all, "step {step}: {built} of {all} built");
        }
    }
}

#[test]
fn a_long_unbroken_title_stays_inside_its_card() {
    use iced::advanced::renderer::{Headless, Style};
    use iced_runtime::user_interface::UserInterface;
    const WORD: &str = "Sample_Report_4_coastal_field_survey_final_figures_revised.pdf";
    let (_dir, mut w) = super::super::tests::open_test_pdf();
    let _ = w.toggle_bookmark(0);
    w.rename_bookmark(0, WORD, false);
    let mut note = Annotation::new("long", Kind::Note, Rect::new(0., 0., 24., 24.));
    note.subject = Some(WORD.into());
    note.contents = "Check the units.".into();
    w.replace_notes(0, vec![(0, vec![note])]);
    let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
        ui::font::TEXT,
        iced::Pixels(14.),
        Some("tiny-skia"),
    ))
    .unwrap();
    let viewer = w.viewer().unwrap();
    for (name, view) in [
        ("note", w.notes_view(viewer)),
        ("bookmark", w.bookmarks_view(viewer)),
    ] {
        let size = iced::Size::new(230., 200.);
        let mut ui = UserInterface::build(view, size, Default::default(), &mut renderer);
        let style = Style {
            text_color: Color::BLACK,
        };
        let away = iced::mouse::Cursor::Unavailable;
        ui.draw(&mut renderer, &Theme::Light, &style, away);
        let pixels = renderer.screenshot(iced::Size::new(460, 400), 2., Color::WHITE);
        let (below_buttons, card_edge) = (80, 437);
        let ink = |columns: std::ops::Range<usize>| {
            (below_buttons..400)
                .flat_map(|y| columns.clone().map(move |x| (y * 460 + x) * 4))
                .filter(|&i| pixels[i] < 110)
                .count()
        };
        assert!(ink(100..430) > 200, "{name}: the title shows");
        assert_eq!(ink(card_edge..460), 0, "{name}: words past the card's edge");
    }
}

#[test]
fn shift_click_opens_only_the_notes_shown_between_two_cards() {
    use iced::keyboard::Modifiers;
    let (_dir, mut w) = super::super::tests::open_test_pdf();
    let marks = [
        ("loose", Kind::Note),
        ("box", Kind::Square),
        ("filed", Kind::Note),
        ("tucked", Kind::Note),
        ("last", Kind::Note),
    ]
    .map(|(id, kind)| {
        let mut note = Annotation::new(id, kind, Rect::new(0., 0., 24., 24.));
        note.named = true;
        note
    });
    w.replace_notes(0, vec![(0, marks.to_vec())]);
    let folder = |id, collapsed, note: &str| prev_store::note_folders::NoteFolder {
        id,
        name: "Lab".into(),
        collapsed,
        notes: vec![note.into()],
    };
    w.note_folders = vec![folder(1, false, "filed"), folder(2, true, "tucked")];
    w.note_filter = super::super::NoteFilter::NotesAndText;
    for (id, keys) in [("filed", Modifiers::empty()), ("last", Modifiers::SHIFT)] {
        w.modifiers = keys;
        let _ = w.update(Message::ToggleNoteExpanded(0, id.into()));
    }
    let mut open: Vec<_> = w.expanded_notes.iter().map(|(_, id)| id.as_str()).collect();
    open.sort_unstable();
    assert_eq!(open, ["filed", "last", "loose"]);
}

#[test]
fn choosing_the_custom_color_while_replacing_changes_no_slot() {
    let (_dir, mut w) = super::super::tests::open_test_pdf();
    let palette = super::ColorPalette::Note;
    let color = Rgb::from_channels([20, 90, 200]);
    let _ = w.update(Message::OpenColorPicker(palette, color));
    w.color_picker.as_mut().unwrap().1.replace_mode = true;
    let _ = w.update(Message::MarkupSwatchClicked(palette, usize::MAX, color));
    assert!(w.color_prefs.palette_overrides.is_empty());
}
