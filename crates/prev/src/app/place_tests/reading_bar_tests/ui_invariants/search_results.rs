//! Headless Find using the real PDF worker, window, keyboard and scroll widgets.
use super::*;
use pdf_window::Sidebar;

fn packet() -> App {
    guide(1140.)
}

/// Twenty pages of a field guide.
pub(super) fn guide(width: f32) -> App {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    pdf_fixture_with(width, "Field Guide.pdf", |path| {
        let kids = (5..25)
            .map(|p| format!("{p} 0 R"))
            .collect::<Vec<_>>()
            .join(" ");
        let mut objects = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            format!("<< /Type /Pages /Count 20 /Kids [{kids}] >>").into_bytes(),
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
            pdf_fixtures::stream_object(
                "",
                b"BT /F1 26 Tf 65 714 Td (Coastal habitats) Tj
                /F1 15 Tf 0 -60 Td (The tide carries nutrients into the shallow pools.) Tj
                0 -120 Td (At low tide, shorebirds feed along the salt marsh.) Tj
                0 -300 Td (Record the time of high tide at the harbor.) Tj ET",
            ),
        ];
        objects.extend((5..25).map(|_| b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 3 0 R >> >> >>".to_vec()));
        std::fs::write(path, pdf_fixtures::assemble_pdf(&objects)).unwrap();
    })
}

pub(super) fn find(app: &mut App) {
    app.tell_pdf(PdfMessage::GoTo {
        page: 13,
        point: None,
    });
    finish(app);
    app.shortcut(Action::Find);
    type_text_in_app(app, "tide");
    finish(app);
    assert_eq!(app.pdf().viewer().unwrap().search.current, Some(39));
    assert_eq!(app.pdf().sidebar(), None);
}

pub(super) fn results_list(app: &mut App) -> (Rectangle, Rectangle, Vector) {
    app.scrollers()
        .into_iter()
        .find(|(r, c, _)| r.x < 10. && r.width < 300. && c.height > r.height)
        .unwrap()
}

#[test]
fn ui_invariant_find_274_enter_arrows_and_sidebar_use_growing_results() {
    use prev_pdf::worker::SearchEvent;
    use scramble_ui::icon::Icon;

    let mut app = packet();
    let doc = app.doc();
    let _ = app.prev.pdf_mut(doc).unwrap().set_live_text_enabled(true);
    app.shortcut(Action::Find);
    // Hold the worker queue. Supply just the first few pages of the first query.
    app.tell_pdf(PdfMessage::SearchChanged("tide".into()));
    let send = |app: &mut App, event| app.tell_pdf(PdfMessage::SearchEvent(1, event));
    for page in 0..4 {
        if page % 2 == 0 {
            send(&mut app, SearchEvent::NeedsReading { page });
        } else {
            let display =
                iced::futures::executor::block_on(app.pdf().viewer().unwrap().handle.display(page))
                    .unwrap()
                    .unwrap();
            let hits = vec![display.search("tide").unwrap().remove(0)];
            send(&mut app, SearchEvent::Matches { page, hits });
        }
        send(
            &mut app,
            SearchEvent::Progress {
                searched: page + 1,
                total: 20,
            },
        );
    }
    assert!(label_bounds(&mut app, "1 of 2+").is_some());
    app.settle(vec![named_key(keyboard::key::Named::Enter)]);
    assert_eq!(app.pdf().viewer().unwrap().current, 3);
    toolbar_click_label(&mut app, &Icon::KeyboardArrowUp.codepoint().to_string());
    assert_eq!(app.pdf().viewer().unwrap().current, 1);
    toolbar_click_label(&mut app, &Icon::KeyboardArrowDown.codepoint().to_string());
    assert_eq!(app.pdf().viewer().unwrap().current, 3);
    toolbar_click_label(&mut app, "2 of 2+");
    assert_eq!(app.pdf().sidebar(), Some(Sidebar::Search));
    let click_result = |app: &mut App, heading| {
        let label = label_bounds(app, heading).unwrap();
        toolbar_click(app, iced::Point::new(100., label.center_y() + 35.));
    };
    click_result(&mut app, "Page 2");
    assert_eq!(app.pdf().viewer().unwrap().current, 1);
    assert!(!app.pdf().viewer().unwrap().search.finished);
    send(&mut app, SearchEvent::Finished);
    assert!(app.pdf().viewer().unwrap().search.ocr_scanning.is_some());
    click_result(&mut app, "Page 4");
    assert_eq!(app.pdf().viewer().unwrap().current, 3);
    assert!(label_bounds(&mut app, "2 of 2+").is_some());
    app.tell_pdf(PdfMessage::SearchOcrFinished(1));
    assert!(label_bounds(&mut app, "2 of 2").is_some());
}

#[test]
fn ui_invariant_223_search_from_count_jumps_to_the_chosen_word_and_follows_keys() {
    let mut app = packet();
    find(&mut app);
    let count = label_bounds(&mut app, "40 of 60").unwrap();
    super::premium_audit::hover_until_tip(&mut app, count.center());
    assert!(label_bounds(&mut app, "Show All Results  ⇧⌘F").is_some());
    toolbar_click_label(&mut app, "40 of 60");
    finish(&mut app);
    assert_eq!(app.pdf().sidebar(), Some(Sidebar::Search));
    let (bounds, content, offset) = results_list(&mut app);
    let page = label_bounds(&mut app, "Page 14").unwrap();
    assert!(label_bounds(&mut app, "3 matches").is_some());
    assert!(
        (offset.y - 13. * content.height / 20.).abs() < 1.,
        "{offset:?} {content:?} {page:?}"
    );
    toolbar_click(
        &mut app,
        iced::Point::new(bounds.center_x(), bounds.y + 20. + 46. * 2.5),
    );
    finish(&mut app);
    let viewer = app.pdf().viewer().unwrap();
    assert_eq!(viewer.search.current, Some(41));
    assert_eq!(
        viewer
            .page_matches(13)
            .map(|(_, current)| current)
            .collect::<Vec<_>>(),
        [false, false, true]
    );
    assert!(label_bounds(&mut app, "42 of 60").is_some());
    app.shortcut(Action::FindNext);
    assert_eq!(app.pdf().viewer().unwrap().search.current, Some(42));
    app.shortcut(Action::FindPrevious);
    assert_eq!(app.pdf().viewer().unwrap().search.current, Some(41));
    for _ in 0..9 {
        app.shortcut(Action::FindNext);
    }
    assert!(results_list(&mut app).2.y > offset.y + 100.);
    app.shortcut(Action::Escape);
    assert_eq!(app.pdf().sidebar(), None);
}

#[test]
fn ui_invariant_223_search_shortcut_is_temporary_and_belongs_to_the_filled_pane() {
    let mut app = packet();
    let doc = app.doc();
    app.shortcut(Action::ToggleSplitView);
    for previous in [
        None,
        Some(Sidebar::Thumbnails),
        Some(Sidebar::Contents),
        Some(Sidebar::Notes),
        Some(Sidebar::Bookmarks),
    ] {
        app.deliver(vec![Message::Pdf(doc, P::ShowSidebar(previous))]);
        finish(&mut app);
        let saved = app.pdf().session_place().unwrap().sidebar;
        app.deliver(vec![Message::Key(
            app.id,
            Key::Character("F".into()),
            Modifiers::COMMAND | Modifiers::SHIFT,
        )]);
        app.settle(vec![]);
        assert_eq!(app.pdf().sidebar(), Some(Sidebar::Search));
        assert!(app.pdf().search_focused());
        type_text_in_app(&mut app, "tide");
        finish(&mut app);
        assert_eq!(app.doc(), doc);
        assert_eq!(app.pdf().viewer().unwrap().search.matches.len(), 60);
        assert_eq!(app.pdf().session_place().unwrap().sidebar, saved);
        app.deliver(vec![Message::Pdf(doc, P::ClearSearch)]);
        app.settle(vec![]);
        assert_eq!(app.pdf().sidebar(), previous);
        assert!(query(&app).is_empty());
    }
    app.shortcut(Action::ShowAllResults);
    app.deliver(vec![Message::Pdf(doc, P::DismissSearchInput)]);
    assert_eq!(app.pdf().sidebar(), Some(Sidebar::Bookmarks));
    let md = markdown_app(1000.);
    assert!(!md.prev.menu_state().show_all_results);
}

#[test]
fn ui_invariant_223_search_result_text_contrast() {
    use ui::reading as bar;
    use ui::scheme::{CoveTone, contrast_ratio, theme_with_tone};
    for dark in [false, true] {
        for tone in [CoveTone::WarmCream, CoveTone::SoftStone] {
            let t = theme_with_tone("Cove".into(), ui::scheme::COVE_SEED, dark, true, tone);
            let scheme = ui::Scheme::of(&t);
            assert!(contrast_ratio(bar::paper_hint(&t), scheme.chrome) >= 4.5);
            for fill in [
                scheme.chrome,
                scheme.selection,
                scheme.hover,
                scheme.pressed,
            ] {
                assert!(contrast_ratio(bar::title(&t), fill) >= 4.5);
            }
        }
    }
}

#[test]
fn ui_invariant_223_narrow_search_count_opens_results_and_leaves_them_clickable() {
    use super::search_text::{Field, open};
    for width in [420., 640., 900.] {
        let mut app = open(Field::Pdf, width);
        app.frame(TITLE_BAR, Size::new(width, 700.), false);
        app.shortcut(Action::Find);
        type_text_in_app(&mut app, "glycogenesis");
        finish(&mut app);
        toolbar_click_label(&mut app, "1 of 3");
        finish(&mut app);
        assert_eq!(app.pdf().sidebar(), Some(Sidebar::Search), "{width}");
        assert!(!app.pdf().search_drop_down_open());
        let second = label_bounds(&mut app, "Page 2").unwrap();
        toolbar_click(&mut app, iced::Point::new(100., second.center_y() + 45.));
        assert_eq!(
            app.pdf().viewer().unwrap().search.current,
            Some(1),
            "{width}"
        );
    }
}

// Supply deterministic recognized text through the viewer's normal OCR
// completion path. No Vision request or secondary page render is needed.
fn cached_scan(app: &mut App) {
    let viewer = app.pdf().viewer().unwrap();
    let display = iced::futures::executor::block_on(viewer.handle.display(14))
        .unwrap()
        .unwrap();
    let text = display.text().unwrap();
    app.tell_pdf(PdfMessage::SearchOcrPage {
        generation: 0,
        page: 14,
        read_from: prev::pdf::viewer::SharedDisplay(display),
        text: std::sync::Arc::new(text),
        matches: vec![],
        scanned: 1,
        total: 1,
    });
    app.tell_pdf(PdfMessage::SearchOcrFinished(0));
}

#[test]
fn ui_invariant_223_search_before_typing_stays_at_origin_and_labels_only_scan_hits() {
    let mut app = packet();
    cached_scan(&mut app);
    app.tell_pdf(PdfMessage::GoTo {
        page: 13,
        point: None,
    });
    finish(&mut app);
    app.shortcut(Action::ShowAllResults);
    type_text_in_app(&mut app, "tide");
    finish(&mut app);
    let (_, content, offset) = results_list(&mut app);
    assert!(
        (offset.y - 13. * content.height / 20.).abs() < 1.,
        "{offset:?}"
    );
    assert_eq!(content.height, 20. * (20. + 3. * 46.));
    let labels = laid_out_labels(&mut app);
    assert_eq!(
        labels
            .iter()
            .filter(|(name, _)| name == "From scan")
            .count(),
        3
    );
    assert_eq!(
        app.pdf()
            .viewer()
            .unwrap()
            .search
            .matches
            .iter()
            .filter(|(_, h)| h.from_ocr)
            .count(),
        3
    );
}

#[test]
fn ui_invariant_223_compact_find_can_step_from_the_popover_into_the_sidebar() {
    let mut app = packet();
    app.frame(TITLE_BAR, Size::new(420., 700.), false);
    app.shortcut(Action::ShowAllResults);
    type_text_in_app(&mut app, "tide");
    finish(&mut app);
    assert_eq!(app.pdf().sidebar(), Some(Sidebar::Search));
    let (bounds, _, _) = results_list(&mut app);
    toolbar_click(&mut app, iced::Point::new(90., bounds.y + 20. + 46. * 1.5));
    assert_eq!(app.pdf().sidebar(), Some(Sidebar::Search));
    assert!(!app.pdf().search_drop_down_open());
    assert_eq!(app.pdf().viewer().unwrap().search.current, Some(1));
}

#[test]
fn ui_invariant_ask_stays_in_the_original_tab_and_never_sends() {
    let mut app = packet();
    let first = app.doc();
    app.prev.settings.assistant_mode = prev_store::settings::AssistantMode::SidePanel;
    for text in ["Explain this", "αβ\n心 🧪"] {
        let task = app.prev.deliver_ask(first, prev::ask::Destination::Panel,
            Ok(prev::ask::Draft::text(text.into())));
        app.absorb(task);
        finish(&mut app);
    }
    let second = super::paired_pdfs::add(&mut app, "Other.pdf", &[(300,400)]);
    let late = app.prev.deliver_ask(first, prev::ask::Destination::Panel,
        Ok(prev::ask::Draft::text("Late result".into())));
    app.absorb(late);
    finish(&mut app);
    assert!(app.prev.tab(second).unwrap().assistant.is_none());
    let original = app.prev.tab(first).unwrap().assistant.as_ref().unwrap();
    assert_eq!(original.draft_for_test(), ("Explain this\n\nαβ\n心 🧪", true));
}

fn with_sections() -> App {
    let mut app = packet();
    let dest = |name: &str, y| prev_pdf::engine::OutlineItem {
        title: name.to_string(),
        target: Some(prev_pdf::engine::LinkTarget::Page {
            index: 13, point: Some(prev_pdf::geometry::Point::new(0., y)),
        }),
        children: vec![],
    };
    let mut parent = dest("Coastal habitats", 10.);
    parent.children.push(dest("Shorebirds", 195.));
    let doc = app.doc();
    app.deliver(vec![
        Message::Pdf(doc, P::OutlineLoaded(1, 0, vec![parent])),
        Message::Pdf(doc, P::ShowSidebar(Some(Sidebar::Contents))),
    ]);
    app.tell_pdf(PdfMessage::GoTo { page: 13, point: None });
    finish(&mut app);
    app.shortcut(Action::Find);
    type_text_in_app(&mut app, "tide");
    finish(&mut app);
    app
}

#[test]
fn ui_invariant_context_search_switches_at_the_first_query_and_groups_by_section() {
    let mut app = with_sections();
    assert_eq!(app.pdf().sidebar(), Some(Sidebar::Search));
    assert_eq!(app.pdf().viewer().unwrap().search.query, "tide");
    let first = label_bounds(&mut app, "Coastal habitats").unwrap();
    // The same section title repeats as later pages enter the overscan.
    let next = laid_out_labels(&mut app).into_iter()
        .filter_map(|(label, b)| (label == "Shorebirds" && b.y > first.y).then_some(b))
        .min_by(|a, b| a.y.total_cmp(&b.y)).unwrap();
    assert!((next.y - first.y - 62.).abs() < 0.01, "{first:?} {next:?}");
    app.shortcut(Action::Escape);
    assert_eq!(app.pdf().sidebar(), Some(Sidebar::Contents));
}

pub(super) fn pictures(out: &Path) {
    let mut sections = with_sections();
    let doc = sections.doc();
    for dark in [false, true] {
        let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true);
        let name = if dark { "93-context-sections-dark.png" } else { "93-context-sections-light.png" };
        render_with_theme(&mut sections, theme, out, name);
    }
    sections.prev.settings.assistant_mode = prev_store::settings::AssistantMode::SidePanel;
    let task = sections.prev.compose_ask(doc, prev::ask::Draft::text("Why do shorebirds feed at low tide?".into()));
    sections.absorb(task);
    let task = sections.prev.compose_ask(doc, prev::ask::Draft::text("At low tide, shorebirds feed along the salt marsh.".into()));
    sections.absorb(task);
    finish(&mut sections);
    for dark in [false, true] {
        let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true);
        let name = if dark { "94-ask-draft-dark.png" } else { "94-ask-draft-light.png" };
        render_with_theme(&mut sections, theme, out, name);
    }
    let mut app = packet();
    cached_scan(&mut app);
    find(&mut app);
    toolbar_click_label(&mut app, "40 of 60");
    finish(&mut app);
    assert_eq!(app.pdf().sidebar(), Some(Sidebar::Search));
    app.pointer = mouse::Cursor::Unavailable;
    for (dark, name) in [
        (false, "92-search-results-light.png"),
        (true, "92-search-results-dark.png"),
    ] {
        let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true);
        render_with_theme(&mut app, theme, out, name);
    }
}

#[test]
fn ui_invariant_walkthrough_search_restores_pages_with_unclipped_left_edge() {
    let mut app = packet();
    app.frame(TITLE_BAR, Size::new(900., 700.), false);
    app.shortcut(Action::FitWidth);
    app.prev.places = prev_store::places::Places::new(Some(app._dir.path().join("places.toml")));
    let first = app.pdf().path().to_owned();
    let place = app.pdf().session_place().unwrap();
    app.prev.places.remember(&first, place).unwrap();
    let doc = super::paired_pdfs::add_with(&mut app, "Coastal.pdf", |path| {
        let content = pdf_fixtures::stream_object(
            "",
            b"BT /F 16 Tf 55 750 Td (Materials) Tj 375 -150 Td (station) Tj ET",
        );
        let mut objects = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Count 3 /Kids [5 0 R 6 0 R 7 0 R] >>".to_vec(),
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
            content,
        ];
        objects.extend((0..3).map(|_| b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F 3 0 R >> >> >>".to_vec()));
        std::fs::write(path, pdf_fixtures::assemble_pdf(&objects)).unwrap();
    });
    app.shortcut(Action::Thumbnails);
    finish(&mut app);
    app.shortcut(Action::Find);
    type_text_in_app(&mut app, "station");
    finish(&mut app);
    toolbar_click_label(&mut app, "1 of 3");
    finish(&mut app);
    let second = label_bounds(&mut app, "Page 2").unwrap();
    toolbar_click(&mut app, iced::Point::new(100., second.center_y() + 45.));
    finish(&mut app);
    assert_eq!(app.pdf().viewer().unwrap().search.current, Some(1));
    for sidebar in [Sidebar::Search, Sidebar::Thumbnails] {
        if sidebar == Sidebar::Thumbnails {
            app.deliver(vec![Message::Pdf(doc, P::ClearSearch)]);
            finish(&mut app);
        }
        assert_eq!(app.pdf().sidebar(), Some(sidebar));
        let v = app.pdf().viewer().unwrap();
        assert_eq!(v.current, 1);
        assert_eq!(v.view.x, 0., "{:?} {:?}", v.fit, v.view);
        assert!(v.layout.page_area(1).unwrap().right() <= v.view.width + 0.01);
        assert!(
            app.scrollers()
                .into_iter()
                .any(|(r, c, o)| r.width > 500. && c.width <= r.width + 0.01 && o.x == 0.)
        );
    }
}
