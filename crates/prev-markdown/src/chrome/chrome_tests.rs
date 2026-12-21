use super::*;

mod outline_label_tests {
    use super::*;

    fn load_fonts() {
        static FONTS: std::sync::Once = std::sync::Once::new();
        FONTS.call_once(|| {
            let mut system = iced::advanced::graphics::text::font_system()
                .write()
                .unwrap();
            for file in ui::font::files().chain(bar::fonts()) {
                system.load_font(file);
            }
        });
    }

    const HEADINGS: [(&str, u8); 6] = [
        ("Coastal Watershed Survey Lab Notes", 1),
        ("1. Sediment Transport & Shoreline Dynamics", 2),
        ("1.1 Longshore Current Measurement", 3),
        ("2.1 Salt Marsh Accretion and the Sediment Budgets", 3),
        ("3. Groundwater Seepage", 2),
        ("3.1 Beach Cusp Formations", 3),
    ];

    /// Numbered headings keep their own text at every sidebar width: cut only
    /// at the end with one "…", never in the middle, never a bare "…", and
    /// always at least the first word. The cut text fits the row's width.
    #[test]
    fn contents_rows_show_heading_text_cut_only_at_the_end() {
        load_fonts();
        for width in [200., 232., 280.] {
            for (heading, level) in HEADINGS {
                let indent = f32::from(level - 1) * 14. + 10.;
                for font in [ui::font::TEXT, bar::name_font()] {
                    let shown = outline_label(heading, indent, font, width);
                    let first_word = heading.split_whitespace().next().unwrap();
                    assert!(
                        shown.starts_with(first_word),
                        "{width} pt: {heading:?} showed {shown:?}, without its first word"
                    );
                    assert_ne!(shown, "…");
                    assert!(!shown.contains("..."), "{shown:?}");
                    match shown.strip_suffix('…') {
                        None => assert_eq!(shown, heading),
                        Some(head) => {
                            assert!(!head.contains('…'), "{shown:?} cut twice");
                            assert!(
                                heading.starts_with(head),
                                "{width} pt: {shown:?} is not the start of {heading:?}"
                            );
                            let room = width - OUTLINE_ROW_CHROME - indent;
                            assert!(doc::measure(&shown, 13., font) <= room, "{shown:?}");
                        }
                    }
                }
            }
        }
        // A wide list shows the short headings whole.
        let indent = 2. * 14. + 10.;
        assert_eq!(
            outline_label("3.1 Beach Cusp Formations", indent, ui::font::TEXT, 280.),
            "3.1 Beach Cusp Formations"
        );
    }

    #[test]
    fn end_cut_keeps_at_least_one_character() {
        assert_eq!(fit_end("Glycolysis", |s| s.chars().count() <= 1), "G…");
        assert_eq!(fit_end("Glycolysis", |s| s.chars().count() <= 5), "Glyc…");
        assert_eq!(fit_end("  Glycolysis  ", |_| true), "Glycolysis");
        assert_eq!(fit_end("1. Cell Energy", |s| s.chars().count() <= 4), "1.…");
    }
}

#[test]
fn ask_follows_the_highlight_after_either_order_of_markdown_right_click_events() {
    let (mut doc, _) = MarkdownWindow::open("draft.md".into());
    doc.items =
        iced::widget::markdown::parse("# A\n\nVisible paragraph\n\n# B\n\nPrivate tail").collect();
    doc.geometry.blocks = (0..4).map(|i| Some((i as f32 * 100., 80.))).collect();
    doc.geometry.viewport = 185.;
    for word_first in [true, false] {
        for (block, offset, expected) in [(0, 3, "αβ\n心 🧪"), (1, 0, "different"), (1, 11, "word")]
        {
            doc.chrome.selection = Some(Selection {
                block: 0,
                range: 0..12,
                text: "αβ\n心 🧪".into(),
            });
            let word = Message::RightClickWord {
                block,
                offset,
                plain: "different word".into(),
            };
            let click = Message::Context(Some(iced::Point::ORIGIN));
            let events = if word_first {
                [word, click]
            } else {
                [click, word]
            };
            for message in events {
                let _ = doc.update(message);
            }
            assert_eq!(doc.selected_text(), Some(expected));
            assert_eq!(
                doc.take_ask_draft(doc.content_revision).unwrap().text,
                expected
            );
            assert!(doc.take_ask_draft(doc.content_revision).is_none());
        }
    }
}

#[test]
fn ask_never_falls_back_to_the_markdown_viewport() {
    let (mut doc, _) = MarkdownWindow::open("draft.md".into());
    doc.items = iced::widget::markdown::parse("Unselected grades").collect();
    doc.geometry.blocks = vec![Some((0., 100.))];
    doc.geometry.viewport = 185.;
    let _ = doc.update(Message::Context(Some(iced::Point::ORIGIN)));
    assert!(doc.take_ask_draft(doc.content_revision).is_none());
}

#[test]
fn ask_uses_only_the_right_clicked_code_or_diagram_in_either_event_order() {
    for inner_first in [true, false] {
        for (source, hit) in [
            (
                "  if x < 0 { return; }\n",
                Message::CodeContext("  if x < 0 { return; }\n".into()),
            ),
            (
                "graph LR\nA --> B",
                Message::RichContext {
                    source: "graph LR\nA --> B".into(),
                    kind: crate::rich::RichKind::Mermaid,
                    code_index: Some(5),
                },
            ),
        ] {
            let (mut doc, _) = MarkdownWindow::open("draft.md".into());
            let click = Message::Context(Some(iced::Point::ORIGIN));
            for message in if inner_first {
                [hit, click]
            } else {
                [click, hit]
            } {
                let _ = doc.update(message);
            }
            assert_eq!(
                doc.take_ask_draft(doc.content_revision).unwrap().text,
                source
            );
            let _ = doc.update(Message::Context(Some(iced::Point::ORIGIN)));
            assert!(doc.take_ask_draft(doc.content_revision).is_none());
            let _ = doc.update(Message::Context(Some(iced::Point::ORIGIN)));
            let _ = doc.update(Message::CodeContext("stale".into()));
            assert!(doc.take_ask_draft(doc.content_revision + 1).is_none());
        }
    }
}

/// full screen has no window buttons, so
/// the bar keeps only its end room at the left and gives the rest to the
/// name and Search. No tool leaves the bar for it.
#[test]
fn full_screen_drops_the_window_buttons_room_from_the_bar() {
    let bar = |fullscreen| Bar {
        outline: true,
        active_search: false,
        editing: false,
        laser_active: false,
        fullscreen,
    };
    for width in [760., 1040., 1512.] {
        for stepper in [false, true] {
            let at = |fullscreen| layout_with(width, bar(fullscreen), stepper, true);
            let (windowed, full) = (at(false), at(true));
            assert_eq!(
                windowed.fixed - full.fixed,
                doc::leading_room(false) - doc::END,
                "{width} stepper={stepper}"
            );
            // The name and Search share the room between them.
            assert!(
                full.name_width + full.search_width >= windowed.name_width + windowed.search_width,
                "{width} stepper={stepper}"
            );
        }
        // The whole bar: the same tools, and the text size stepper never
        // leaves because of full screen.
        let at = |fullscreen| layout(width, bar(fullscreen), 180., false);
        let (windowed, full) = (at(false), at(true));
        assert!(full.stepper || !windowed.stepper, "{width}");
        assert_eq!(
            (full.pan_inline, full.assistant_inline, full.share_inline),
            (
                windowed.pan_inline,
                windowed.assistant_inline,
                windowed.share_inline
            ),
            "{width}"
        );
    }
}
