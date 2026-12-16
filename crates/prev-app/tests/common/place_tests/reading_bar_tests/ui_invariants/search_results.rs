//! Headless Find using the real PDF worker, window, keyboard and scroll widgets.
use super::*;
use pdf_window::Sidebar;

pub(super) fn packet() -> App {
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
        objects.extend((5..25).map(|_| {
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 3 0 R >> >> >>".to_vec()
        }));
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
    assert_eq!(app.viewer().search.current, Some(39));
    assert_eq!(app.pdf().sidebar(), None);
}

pub(super) fn results_list(app: &mut App) -> (Rectangle, Rectangle, Vector) {
    app.scrollers()
        .into_iter()
        .find(|(r, c, _)| r.x < 10. && r.width < 300. && c.height > r.height)
        .unwrap()
}

fn click_page_result(app: &mut App, heading: &str, dy: f32) {
    let label = label_bounds(app, heading).unwrap();
    toolbar_click(app, iced::Point::new(100., label.center_y() + dy));
}

// Supply deterministic recognized text through the viewer's normal OCR
// completion path. No Vision request or secondary page render is needed.
pub(super) fn cached_scan(app: &mut App) {
    let display = iced::futures::executor::block_on(app.viewer().handle.display(14))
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

fn with_sections() -> App {
    let mut app = packet();
    let dest = |name: &str, y| prev_pdf::engine::OutlineItem {
        title: name.to_string(),
        target: Some(prev_pdf::engine::LinkTarget::Page {
            index: 13,
            point: Some(prev_pdf::geometry::Point::new(0., y)),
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
    app.tell_pdf(PdfMessage::GoTo {
        page: 13,
        point: None,
    });
    finish(&mut app);
    app.shortcut(Action::Find);
    type_text_in_app(&mut app, "tide");
    finish(&mut app);
    app
}

#[test]
fn ui_invariant_find_274_enter_arrows_and_sidebar_use_growing_results() {
    use prev_pdf::worker::SearchEvent;
    use scramble_ui::icon::Icon;

    let mut app = packet();
    let doc = app.doc();
    let _ = app.prev.pdf_mut(doc).unwrap().set_live_text_enabled(true);
    app.shortcut(Action::Find);
    app.tell_pdf(PdfMessage::SearchChanged("tide".into()));
    let send = |app: &mut App, event| app.tell_pdf(PdfMessage::SearchEvent(1, event));
    for page in 0..4 {
        let ev = if page % 2 == 0 {
            SearchEvent::NeedsReading { page }
        } else {
            let display = iced::futures::executor::block_on(app.viewer().handle.display(page))
                .unwrap()
                .unwrap();
            SearchEvent::Matches {
                page,
                hits: vec![display.search("tide").unwrap().remove(0)],
            }
        };
        send(&mut app, ev);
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
    assert_eq!(app.viewer().current, 3);
    for (icon, page) in [(Icon::KeyboardArrowUp, 1), (Icon::KeyboardArrowDown, 3)] {
        toolbar_click_label(&mut app, &icon.codepoint().to_string());
        assert_eq!(app.viewer().current, page);
    }
    toolbar_click_label(&mut app, "2 of 2+");
    assert_eq!(app.pdf().sidebar(), Some(Sidebar::Search));
    click_page_result(&mut app, "Page 2", 35.);
    assert_eq!(app.viewer().current, 1);
    assert!(!app.viewer().search.finished);
    send(&mut app, SearchEvent::Finished);
    assert!(app.viewer().search.ocr_scanning.is_some());
    click_page_result(&mut app, "Page 4", 35.);
    assert_eq!(app.viewer().current, 3);
    assert!(label_bounds(&mut app, "2 of 2+").is_some());
    app.tell_pdf(PdfMessage::SearchOcrFinished(1));
    assert!(label_bounds(&mut app, "2 of 2").is_some());
}

#[test]
fn ui_invariant_223_search_sidebar_navigation_and_contrast() {
    use ui::reading as bar;
    use ui::scheme::{CoveTone, contrast_ratio, theme_with_tone};

    // Count opens Search sidebar scrolled to the active page, clicks jump, keys follow.
    let mut app = packet();
    find(&mut app);
    let count = label_bounds(&mut app, "40 of 60").unwrap();
    hover_until_tip(&mut app, count.center());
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
    let viewer = app.viewer();
    assert_eq!(viewer.search.current, Some(41));
    assert_eq!(
        viewer.page_matches(13).map(|(_, c)| c).collect::<Vec<_>>(),
        [false, false, true]
    );
    assert!(label_bounds(&mut app, "42 of 60").is_some());
    app.shortcut(Action::FindNext);
    assert_eq!(app.viewer().search.current, Some(42));
    app.shortcut(Action::FindPrevious);
    assert_eq!(app.viewer().search.current, Some(41));
    for _ in 0..9 {
        app.shortcut(Action::FindNext);
    }
    assert!(results_list(&mut app).2.y > offset.y + 100.);
    app.shortcut(Action::Escape);
    assert_eq!(app.pdf().sidebar(), None);

    // Search result text contrast across Cove light/dark tones and interactive fills.
    for dark in [false, true] {
        for tone in [CoveTone::WarmCream, CoveTone::SoftStone] {
            let t = theme_with_tone("Cove".into(), ui::scheme::COVE_SEED, dark, true, tone);
            let s = ui::Scheme::of(&t);
            assert!(contrast_ratio(bar::paper_hint(&t), s.chrome) >= 4.5);
            for fill in [s.chrome, s.selection, s.hover, s.pressed] {
                assert!(contrast_ratio(bar::title(&t), fill) >= 4.5);
            }
        }
    }

    // Search before typing stays at origin and labels only OCR scan hits.
    let mut scan = packet();
    cached_scan(&mut scan);
    scan.tell_pdf(PdfMessage::GoTo {
        page: 13,
        point: None,
    });
    finish(&mut scan);
    scan.shortcut(Action::ShowAllResults);
    type_text_in_app(&mut scan, "tide");
    finish(&mut scan);
    let (_, content, offset) = results_list(&mut scan);
    assert!(
        (offset.y - 13. * content.height / 20.).abs() < 1.,
        "{offset:?}"
    );
    assert_eq!(content.height, 20. * (20. + 3. * 46.));
    assert_eq!(
        laid_out_labels(&mut scan)
            .iter()
            .filter(|(n, _)| n == "From scan")
            .count(),
        3
    );
    assert_eq!(
        scan.viewer()
            .search
            .matches
            .iter()
            .filter(|(_, h)| h.from_ocr)
            .count(),
        3
    );
}

#[test]
fn ui_invariant_223_search_shortcut_narrow_and_compact_popovers() {
    use super::search_text::{Field, open};

    // Temporary Search sidebar restores prior sidebar without overwriting saved session place.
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
        app.send(Message::Key(
            app.id,
            Key::Character("F".into()),
            Modifiers::COMMAND | Modifiers::SHIFT,
        ));
        assert_eq!(app.pdf().sidebar(), Some(Sidebar::Search));
        assert!(app.pdf().search_focused());
        type_text_in_app(&mut app, "tide");
        finish(&mut app);
        assert_eq!(app.doc(), doc);
        assert_eq!(app.viewer().search.matches.len(), 60);
        assert_eq!(app.pdf().session_place().unwrap().sidebar, saved);
        app.send(Message::Pdf(doc, P::ClearSearch));
        assert_eq!(app.pdf().sidebar(), previous);
        assert!(query(&app).is_empty());
    }
    app.shortcut(Action::ShowAllResults);
    app.deliver(vec![Message::Pdf(doc, P::DismissSearchInput)]);
    assert_eq!(app.pdf().sidebar(), Some(Sidebar::Bookmarks));
    assert!(!markdown_app(1000.).prev.menu_state().show_all_results);

    // Narrow windows open Search results from the count and keep entries clickable.
    for width in [420., 640., 900.] {
        let mut narrow = open(Field::Pdf, width);
        narrow.frame(TITLE_BAR, Size::new(width, 700.), false);
        narrow.shortcut(Action::Find);
        type_text_in_app(&mut narrow, "glycogenesis");
        finish(&mut narrow);
        toolbar_click_label(&mut narrow, "1 of 3");
        finish(&mut narrow);
        assert_eq!(narrow.pdf().sidebar(), Some(Sidebar::Search), "{width}");
        assert!(!narrow.pdf().search_drop_down_open());
        click_page_result(&mut narrow, "Page 2", 45.);
        assert_eq!(narrow.viewer().search.current, Some(1), "{width}");
    }

    // Compact Find steps from the popover into the Search sidebar.
    let mut compact = packet();
    compact.frame(TITLE_BAR, Size::new(420., 700.), false);
    compact.shortcut(Action::ShowAllResults);
    type_text_in_app(&mut compact, "tide");
    finish(&mut compact);
    assert_eq!(compact.pdf().sidebar(), Some(Sidebar::Search));
    let (bounds, _, _) = results_list(&mut compact);
    toolbar_click(
        &mut compact,
        iced::Point::new(90., bounds.y + 20. + 46. * 1.5),
    );
    assert_eq!(compact.pdf().sidebar(), Some(Sidebar::Search));
    assert!(!compact.pdf().search_drop_down_open());
    assert_eq!(compact.viewer().search.current, Some(1));
}

#[test]
fn ui_invariant_ask_context_sections_and_unclipped_restore() {
    // Assistant drafts stay scoped to the originating tab and never send automatically.
    let mut app = packet();
    let first = app.doc();
    app.prev.settings.assistant_mode = prev_store::settings::AssistantMode::SidePanel;
    for text in ["Explain this", "αβ\n心 🧪"] {
        let task = app.prev.deliver_ask(
            first,
            prev::ask::Destination::Panel,
            Ok(prev::ask::Draft::text(text.into())),
        );
        app.absorb(task);
        finish(&mut app);
    }
    let second = super::paired_pdfs::add(&mut app, "Other.pdf", &[(300, 400)]);
    let late = app.prev.deliver_ask(
        first,
        prev::ask::Destination::Panel,
        Ok(prev::ask::Draft::text("Late result".into())),
    );
    app.absorb(late);
    finish(&mut app);
    assert!(app.prev.tab(second).unwrap().assistant.is_none());
    assert_eq!(
        app.prev
            .tab(first)
            .unwrap()
            .assistant
            .as_ref()
            .unwrap()
            .draft_for_test(),
        ("Explain this\n\nαβ\n心 🧪", true)
    );

    // Context search switches from Contents on first query, groups by section, restores on Escape.
    let mut sections = with_sections();
    assert_eq!(sections.pdf().sidebar(), Some(Sidebar::Search));
    assert_eq!(sections.viewer().search.query, "tide");
    let first_h = label_bounds(&mut sections, "Coastal habitats").unwrap();
    let next_h = laid_out_labels(&mut sections)
        .into_iter()
        .filter_map(|(label, b)| (label == "Shorebirds" && b.y > first_h.y).then_some(b))
        .min_by(|a, b| a.y.total_cmp(&b.y))
        .unwrap();
    assert!(
        (next_h.y - first_h.y - 62.).abs() < 0.01,
        "{first_h:?} {next_h:?}"
    );
    sections.shortcut(Action::Escape);
    assert_eq!(sections.pdf().sidebar(), Some(Sidebar::Contents));

    // Walkthrough search restores FitWidth pages with an unclipped left edge.
    let mut walk = packet();
    walk.frame(TITLE_BAR, Size::new(900., 700.), false);
    walk.shortcut(Action::FitWidth);
    walk.prev.places = prev_store::places::Places::new(Some(walk._dir.path().join("places.toml")));
    let first_path = walk.pdf().path().to_owned();
    let place = walk.pdf().session_place().unwrap();
    walk.prev.places.remember(&first_path, place).unwrap();
    let doc = super::paired_pdfs::add_with(&mut walk, "Coastal.pdf", |path| {
        let mut objects = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Count 3 /Kids [5 0 R 6 0 R 7 0 R] >>".to_vec(),
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
            pdf_fixtures::stream_object(
                "",
                b"BT /F 16 Tf 55 750 Td (Materials) Tj 375 -150 Td (station) Tj ET",
            ),
        ];
        objects.extend((0..3).map(|_| {
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F 3 0 R >> >> >>".to_vec()
        }));
        std::fs::write(path, pdf_fixtures::assemble_pdf(&objects)).unwrap();
    });
    walk.shortcut(Action::Thumbnails);
    finish(&mut walk);
    walk.shortcut(Action::Find);
    type_text_in_app(&mut walk, "station");
    finish(&mut walk);
    toolbar_click_label(&mut walk, "1 of 3");
    finish(&mut walk);
    click_page_result(&mut walk, "Page 2", 45.);
    finish(&mut walk);
    assert_eq!(walk.viewer().search.current, Some(1));
    for sidebar in [Sidebar::Search, Sidebar::Thumbnails] {
        if sidebar == Sidebar::Thumbnails {
            walk.deliver(vec![Message::Pdf(doc, P::ClearSearch)]);
            finish(&mut walk);
        }
        assert_eq!(walk.pdf().sidebar(), Some(sidebar));
        let v = walk.viewer();
        assert_eq!(v.current, 1);
        assert_eq!(v.view.x, 0., "{:?} {:?}", v.fit, v.view);
        assert!(v.layout.page_area(1).unwrap().right() <= v.view.width + 0.01);
        assert!(
            walk.scrollers()
                .into_iter()
                .any(|(r, c, o)| r.width > 500. && c.width <= r.width + 0.01 && o.x == 0.)
        );
    }
}
