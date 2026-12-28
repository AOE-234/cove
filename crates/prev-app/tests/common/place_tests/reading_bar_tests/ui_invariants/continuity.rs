use super::*;
use prev::pdf::viewer::Zoom;

#[derive(Default)]
struct Boxes(Vec<Rectangle>);

impl Operation for Boxes {
    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
        visit(self);
    }

    fn container(&mut self, _: Option<&iced::widget::Id>, bounds: Rectangle) {
        self.0.push(bounds);
    }
}

fn boxes(app: &mut App) -> Vec<Rectangle> {
    let mut boxes = Boxes::default();
    app.operate(&mut boxes);
    boxes.0
}

fn gaps(app: &mut App, ext: &str) -> [f32; 4] {
    let (_, content, _) = app.scroller();
    let (x, y, w, h, rail) = match ext {
        "pdf" => {
            let p = app.viewer().layout.page_area(0).unwrap();
            (p.x, p.y, p.width, p.height, 8.)
        }
        "md" => {
            let p = boxes(app)
                .into_iter()
                .find(|p| p.width > 400. && p.width < content.width && p.y > content.y)
                .unwrap();
            (p.x - content.x, p.y - content.y, p.width, p.height, 0.)
        }
        _ => {
            let id = app.doc();
            let p = app.prev.images_mut(id).unwrap().placement().unwrap().image;
            (p.x, p.y, p.width, p.height, 0.)
        }
    };
    [x, content.width - rail - x - w, y, content.height - y - h]
}

#[test]
fn ui_invariant_four_readers_center_scale_margins_and_share_cursor_and_search() {
    load_ui_fonts();
    for ext in prev_test_kit::EVERY_READER {
        let mut app = App::open_with(
            &format!("Short.{ext}"),
            |path| match ext {
                "pdf" => pages_of(path, &[(600., 400.)]),
                "png" => {
                    ImageFixture::rgba(path, 600, 400, [120, 100, 90, 255]);
                }
                "svg" => std::fs::write(path, SAMPLE_SVG).unwrap(),
                _ => std::fs::write(path, "a line  \n".repeat(9)).unwrap(),
            },
            held,
        );
        app.frame(TITLE_BAR, Size::new(808., 900.), false);
        finish(&mut app);
        app.shortcut(Action::FolderBar(ui::reading::folder::Mode::Off));
        app.shortcut(Action::Pointer(false));
        finish(&mut app);
        let [_, _, top, bottom] = gaps(&mut app, ext);
        assert!(
            top > 40. && (top - bottom).abs() <= 4.1,
            "{ext} center {top} {bottom}"
        );

        app.frame(TITLE_BAR, Size::new(808., 300.), false);
        let expected = match ext {
            "pdf" => {
                app.tell_pdf(PdfMessage::Zoom(Zoom::To(1.9)));
                [40., 40., 32., 32.]
            }
            "md" => {
                app.send_markdown(M::ContextTextSize(32));
                [80., 80., 56., 64.]
            }
            _ => {
                app.send_image(I::ZoomTo(1520. / if ext == "png" { 600. } else { 400. }));
                [48.; 4]
            }
        };
        finish(&mut app);
        let actual = gaps(&mut app, ext);
        assert!(
            actual
                .iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() < 0.1),
            "{ext} {actual:?}"
        );
        let at = app.scroller().0.center();
        app.pointer = mouse::Cursor::Available(at);
        app.settle(vec![Event::Window(window::Event::Unfocused)]);
        for held in [false, true, false] {
            let keys = if held {
                Modifiers::COMMAND
            } else {
                Modifiers::empty()
            };
            app.settle(vec![
                Event::Keyboard(iced::keyboard::Event::ModifiersChanged(keys)),
                Event::Mouse(mouse::Event::CursorMoved { position: at }),
            ]);
            let cursor = reading_cursor(&mut app);
            assert_ne!(cursor, mouse::Interaction::Grabbing, "{ext}");
            assert_eq!(cursor == mouse::Interaction::Grab, held, "{ext}");
        }
        app.settle(vec![Event::Window(window::Event::Focused)]);
        app.frame(0., Size::new(2400., 700.), true);
        app.shortcut(Action::Find);
        finish(&mut app);
        type_text_in_app(&mut app, "x");
        let input = search_bounds(&mut app);
        assert!(
            boxes(&mut app)
                .iter()
                .any(|p| p.contains(input.center()) && p.height < 40. && p.width == 320.),
            "{ext} search"
        );
    }
}

#[test]
fn ui_invariant_markdown_command_wheel_zooms_during_a_hand_drag() {
    let mut app = markdown_app(900.);
    app.shortcut(Action::Pointer(true));
    let at = app.scroller().0.center();
    app.pointer = mouse::Cursor::Available(at);
    app.settle(vec![Event::Mouse(mouse::Event::ButtonPressed(
        mouse::Button::Left,
    ))]);
    assert_eq!(reading_cursor(&mut app), mouse::Interaction::Grabbing);
    let id = app.doc();
    let size = |a: &mut App| a.prev.markdown_mut(id).unwrap().reading_preferences().0;
    let before = size(&mut app);
    let wheel = Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Lines { x: 0., y: 1. },
    });
    app.settle(vec![wheel.clone()]);
    assert_eq!(size(&mut app), before);
    app.settle(vec![
        Event::Keyboard(iced::keyboard::Event::ModifiersChanged(Modifiers::COMMAND)),
        wheel,
    ]);
    assert!(size(&mut app) > before);
}

#[test]
fn ui_invariant_split_chooser_reveals_the_full_filename_on_hover() {
    let long = "Long folder assignment with a long and distinctive title for the first week of the semester.pdf";
    let mut app = named_fixture(1000., long);
    paired_pdfs::add(&mut app, "second.pdf", &[(400, 600)]);
    app.shortcut(Action::ToggleSplitView);
    toolbar_click_label(&mut app, "+");
    let row = laid_out_labels(&mut app)
        .into_iter()
        .find(|(s, r)| s.starts_with("Long") && r.y > 54. && s.contains('…'))
        .unwrap()
        .1;
    hover_until_tip(&mut app, row.center());
    assert!(label_bounds(&mut app, long).is_some());
}

#[test]
fn ui_invariant_oversized_photo_pdf_opens_whole_and_keeps_actual_size_and_fit() {
    let mut app = App::open_with("scan.pdf", |p| pages_of(p, &[(6000., 8000.)]), held);
    app.frame(TITLE_BAR, Size::new(700., 800.), false);
    finish(&mut app);
    let whole = |app: &App| {
        let v = app.viewer();
        let p = v.layout.page_area(0).unwrap();
        assert!(
            p.x >= 0.
                && p.right() <= v.view.width
                && p.y >= 16.
                && p.bottom() <= v.view.height - 16.,
            "{p:?} in {:?}",
            v.view
        );
    };
    whole(&app);
    app.shortcut(Action::FitWidth);
    let p = app.viewer().layout.page_area(0).unwrap();
    assert!((p.width - 656.9).abs() < 0.01);
    app.shortcut(Action::ActualSize);
    assert_eq!(app.viewer().layout.zoom, 1.);
    app.shortcut(Action::ZoomToFit);
    whole(&app);
}

/// Two fingers moving the page by `dx`, then by `dy`.
fn drag_view(app: &mut App, dx: f32, dy: f32) {
    for (x, y) in [(-dx, 0.), (0., -dy)] {
        app.pointer = mouse::Cursor::Available(app.scroller().0.center());
        app.settle(vec![Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x, y },
        })]);
    }
    app.pointer = mouse::Cursor::Unavailable;
}

pub(super) fn tall_reader(ext: &str) -> App {
    let mut app = App::open_with(
        &format!("Tall.{ext}"),
        |path| match ext {
            "pdf" => pages_of(path, &[(400., 1200.)]),
            "jpg" => ImageFixture::rgb(path, 400, 1200, [100, 120, 90]),
            "png" => {
                ImageFixture::rgba(path, 400, 1200, [100, 120, 90, 255]);
            }
            "svg" => std::fs::write(
                path,
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="1200">
                <rect width="400" height="1200"/></svg>"#,
            )
            .unwrap(),
            _ => std::fs::write(path, "a line  \n".repeat(200)).unwrap(),
        },
        held,
    );
    app.frame(TITLE_BAR, Size::new(808., 600.), false);
    finish(&mut app);
    app.shortcut(Action::FolderBar(ui::reading::folder::Mode::Off));
    app
}

#[test]
fn ui_invariant_fit_width_fills_the_reader_and_space_pages_both_ways() {
    for ext in prev_test_kit::EVERY_READER {
        let mut app = tall_reader(ext);
        if ext != "md" {
            // Markdown reflows.
            app.shortcut(Action::FitWidth);
            finish(&mut app);
            let [left, right, ..] = gaps(&mut app, ext);
            assert!(
                (left - right).abs() <= 1. && left < 30. && right < 30.,
                "{ext} {left} {right}"
            );
        }
        let space = |a: &mut App, keys| {
            a.send(Message::Key(
                a.id,
                keyboard::Key::Named(keyboard::key::Named::Space),
                keys,
            ));
            finish(a);
        };
        let y = app.offset().y;
        space(&mut app, Modifiers::empty());
        assert!(app.offset().y > y + 300., "{ext} {}", app.offset().y);
        space(&mut app, Modifiers::SHIFT);
        assert!((app.offset().y - y).abs() < 1., "{ext}");
    }
}

#[test]
fn ui_invariant_command_wheel_and_hand_work_in_all_readers() {
    for ext in ["pdf", "jpg", "png", "svg", "md"] {
        let mut app = tall_reader(ext);
        let id = app.doc();
        let zoom = |a: &mut App| match ext {
            "pdf" => a.viewer().layout.zoom,
            "md" => a.prev.markdown_mut(id).unwrap().reading_preferences().0 as f32,
            _ => a.prev.images_mut(id).unwrap().zoom(),
        };
        let old = zoom(&mut app);
        app.shortcut(Action::ZoomIn);
        let enlarged = zoom(&mut app);
        assert!(enlarged > old, "{ext}");
        if ext != "md" {
            assert!((enlarged / old - 1.25).abs() < 0.001, "{ext}");
        }
        let at = app.scroller().0.center();
        app.pointer = mouse::Cursor::Available(at);
        app.settle(vec![Event::Window(window::Event::Unfocused)]);
        let pixels = Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0., y: 36. },
        });
        app.settle(vec![
            pixels.clone(),
            Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::COMMAND)),
            pixels,
        ]);
        assert_eq!(
            zoom(&mut app),
            enlarged,
            "{ext} coasting scroll must not zoom"
        );
        assert_eq!(reading_cursor(&mut app), mouse::Interaction::Grab, "{ext}");
        let start_y = app.offset().y;
        app.settle(vec![Event::Mouse(mouse::Event::ButtonPressed(
            mouse::Button::Left,
        ))]);
        assert_eq!(
            reading_cursor(&mut app),
            mouse::Interaction::Grabbing,
            "{ext}"
        );
        move_pointer(&mut app, at - Vector::new(0., 35.));
        assert!(
            (app.offset().y - start_y - 35.).abs() < 1.,
            "{ext}: first drag after blur"
        );
        app.settle(vec![Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Lines { x: 0., y: 1. },
        })]);
        let after = zoom(&mut app);
        assert!(after > enlarged, "{ext}");
        if ext != "md" {
            assert!((after / enlarged - 1.1).abs() < 0.001, "{ext}");
        }
    }
}

#[test]
fn ui_invariant_zoom_crosses_fit_as_if_it_stopped_at_the_edge() {
    use prev::image::canvas::CanvasEvent;
    let mut rng = crate::random::Rng::new(0x0003_7600_0167);
    for ext in ["pdf", "png", "svg"] {
        let mut app = tall_reader(ext);
        let id = app.doc();
        app.shortcut(Action::FitWidth);
        let fit = if ext == "pdf" {
            app.viewer().layout.zoom
        } else {
            app.prev.images_mut(id).unwrap().zoom()
        };
        let mut cross = |start: f32, anchor: (f32, f32)| {
            let factor = 1.25 / start;
            if ext == "pdf" {
                app.tell_pdf(PdfMessage::Zoom(Zoom::To(fit * start)));
                app.tell_pdf(PdfMessage::Zoom(Zoom::By { factor, anchor }));
                app.viewer().view.x
            } else {
                app.send_image(I::ZoomTo(fit * start));
                app.send_image(I::Canvas(CanvasEvent::ZoomBy { factor, anchor }));
                app.prev.images_mut(id).unwrap().view_rect().0
            }
        };
        for (start, anchor) in std::iter::once((0.6, (620., 200.))).chain((0..8).map(|_| {
            (
                0.3 + rng.usize(60) as f32 / 100.,
                (500. + rng.usize(220) as f32, 100. + rng.usize(300) as f32),
            )
        })) {
            let direct = cross(start, anchor);
            let via_fit = cross(1., anchor);
            // PDF leaves half a pixel of room at Fit Width.
            if ext == "pdf" {
                assert!(
                    via_fit > 100. && (via_fit - direct).abs() < 1.,
                    "{start} at {anchor:?}: {direct} vs {via_fit}"
                );
                continue;
            }
            // At 125% the point under the pointer moves by a quarter of
            // its x coordinate. Iced rounds the scroll position to points.
            let expected = anchor.0 / 4.;
            assert!(
                (direct - expected).abs() <= 0.501 && (via_fit - expected).abs() <= 0.501,
                "{ext}: {start} at {anchor:?}, {direct} vs {via_fit}, expected {expected}"
            );
        }
    }
}

#[test]
fn ui_invariant_each_reader_stretches_and_springs_back() {
    use stretch_324::{lift, picture, push, shift};
    use winit::platform::scroll_touch::Touch;
    for ext in prev_test_kit::EVERY_READER {
        let mut app = tall_reader(ext);
        if ext != "md" {
            app.shortcut(Action::FitWidth);
        }
        let mut stage = motion::Stage::new(app, true);
        let bounds = stage.app.scroller().0;
        push(&mut stage, bounds.center(), Touch::Wheel, &[40_000.]);
        stage.rest();
        let rest = picture(&mut stage);
        push(&mut stage, bounds.center(), Touch::Fingers, &[60., 60.]);
        let moved = shift(&rest, &picture(&mut stage), bounds);
        lift(&mut stage);
        stage.rest();
        assert!(moved > 1, "{ext} moved {moved}");
        assert_eq!(shift(&rest, &picture(&mut stage), bounds), 0, "{ext}");
    }
}

#[test]
fn ui_invariant_reopening_a_photo_or_svg_restores_its_own_place_and_filmstrip() {
    use prev_store::places::Places;
    for ext in ["png", "svg"] {
        let mut app = tall_reader(ext);
        let id = app.doc();
        let path = app.prev.images_mut(id).unwrap().current_path().to_owned();
        let disk = app._dir.path().join("places.toml");
        app.prev.places = Places::new(Some(disk.clone()));
        app.send_image(I::ToggleSidebar);
        app.send_image(I::ZoomTo(3.));
        drag_view(&mut app, 55., 160.);
        finish(&mut app);
        let offset = app.offset();
        assert!(offset.y > 100. && offset.x > 10.);
        let _ = app.prev.update(Message::CloseRequested(app.id));
        // Its last window gone, Cove leaves once the place is on disk.
        let _ = app.prev.update(Message::WindowClosed(app.id));
        let mut prev = Prev::with_settings(app.prev.settings.clone(), None, None);
        prev.places = Places::new(Some(disk.clone()));
        assert!(
            prev.places
                .get_or_folder_zoom(&path.with_extension("pdf"))
                .is_none()
        );
        let source = image_window::image_source_by_extension(&path).unwrap();
        let opening = prev.open_images(vec![(path.clone(), source)]);
        let window = *prev.windows.keys().next().unwrap();
        let mut reopened = App::from_window(
            crate::app::test_folder(),
            prev,
            window,
            Size::new(808., 600.),
        );
        held(&mut reopened, opening);
        finish(&mut reopened);
        let id = reopened.doc();
        let image = reopened.prev.images_mut(id).unwrap();
        assert_eq!(image.zoom(), 3., "{ext}");
        assert!(image.sidebar_shown());
        assert_eq!(reopened.offset(), offset, "{ext}");
        reopened.shortcut(Action::HideSidebar);
        reopened.prev.flush_place(id, &path);
        assert!(
            !Places::new(Some(disk.clone()))
                .get(&path)
                .unwrap()
                .filmstrip
        );
        reopened.shortcut(Action::Thumbnails);
        let _ = reopened.prev.clear_start_recents(None);
        let _ = reopened.prev.update(Message::CloseRequested(reopened.id));
        let _ = reopened.prev.update(Message::WindowClosed(reopened.id));
        assert!(Places::new(Some(disk)).get(&path).is_none());
    }
}

#[test]
fn ui_invariant_svg_fills_both_split_panes() {
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="160">
        <rect width="200" height="160" fill="red"/></svg>"#;
    let mut app = svg_with_bytes("Panels.svg", svg, 1100.);
    show_again(&mut app);
    finish(&mut app);
    let picture = reading_image(&mut app, false);
    let mut widths = [0; 2];
    for x in 0..picture.width() {
        let pixel = picture.get_pixel(x, picture.height() / 2);
        if pixel[0] > 220 && pixel[1] < 60 && pixel[2] < 60 {
            widths[usize::from(x >= picture.width() / 2)] += 1;
        }
    }
    assert!(
        widths.iter().all(|&w| w > picture.width() * 4 / 10),
        "{widths:?}"
    );
}

#[test]
fn ui_invariant_filmstrip_step_saves_the_outgoing_picture_only() {
    use prev_store::places::Places;
    let mut app = tall_reader("png");
    let id = app.doc();
    let first = app.prev.images_mut(id).unwrap().current_path().to_owned();
    let next = first.with_file_name("Next.svg");
    std::fs::write(&next, SAMPLE_SVG).unwrap();
    let add = app.prev.with_images(id, |images| {
        images.add_photo(1, next.clone(), image_window::Source::Svg)
    });
    app.absorb(add);
    finish(&mut app);
    let disk = app._dir.path().join("places.toml");
    app.prev.places = Places::new(Some(disk.clone()));
    app.shortcut(Action::HideSidebar);
    app.send_image(I::ZoomTo(3.));
    app.shortcut(Action::NextPage);
    finish(&mut app);
    let image = app.prev.images_mut(id).unwrap();
    assert_eq!(image.current_path(), next);
    assert_eq!(image.scroll_place(), None);
    app.prev.drain_preferences();
    let mut saved = Places::new(Some(disk));
    let place = saved.get(&first).unwrap();
    assert_eq!((place.zoom, place.filmstrip), (3., false));
    assert!(saved.get(&next).is_none());
}

#[test]
fn ui_invariant_375_escape_clears_find_inside_and_outside_pdf() {
    for focused in [true, false] {
        let mut app = search_text::open(search_text::Field::Pdf, 1200.);
        app.shortcut(Action::Find);
        type_text_in_app(&mut app, "glycogenesis");
        finish(&mut app);
        assert!(!app.viewer().search.query.is_empty());
        if !focused {
            let at = app.scroller().0.center();
            toolbar_click(&mut app, at);
            assert!(!app.pdf().search_focused());
            app.shortcut(Action::Escape);
        } else {
            app.settle(vec![named_key(iced::keyboard::key::Named::Escape)]);
        }
        finish(&mut app);
        assert!(app.viewer().search.query.is_empty());
        assert!(!app.pdf().search_focused());
    }
}

#[test]
fn ui_invariant_375_dropdown_follows_actual_tabs_in_all_readers() {
    use search_text::{Field, open_second_tab, search_box, tab_row};
    for mut app in [
        search_text::open(Field::Pdf, 420.),
        markdown_app(420.),
        photo_app(420.),
        svg_app(420.),
    ] {
        app.frame(TITLE_BAR, Size::new(420., 700.), false);
        app.shortcut(Action::Find);
        finish(&mut app);
        let single = search_box(&mut app).unwrap();
        assert!(single.y < 85., "{single:?}");
        app.shortcut(Action::Escape);
        open_second_tab(&mut app, Field::Markdown);
        app.shortcut(Action::Find);
        finish(&mut app);
        let tabs = tab_row(&mut app).unwrap();
        let field = search_box(&mut app).unwrap();
        assert!(field.y >= tabs.y + tabs.height, "{field:?} {tabs:?}");
        type_text_in_app(&mut app, "glycogenesis");
        finish(&mut app);
        let field = search_box(&mut app).unwrap();
        assert!(
            field.width >= search_text::measure("glycogenesis", 12.),
            "{field:?}"
        );
        assert!(field.y >= tabs.y + tabs.height && field.x + field.width <= app.size.width);
    }
}

fn find_notes(width: f32) -> App {
    load_ui_fonts();
    let mut app = App::open_with(
        "Shore.md",
        |p| {
            let mut notes = "# Coast\n\n".to_string();
            for i in 0..100 {
                if [2, 55, 70].contains(&i) {
                    notes.push_str(&format!("Harbor {i} at **tide** today.\n\n"));
                } else {
                    notes.push_str("Waves on the shore.\n\n");
                }
            }
            std::fs::write(p, notes).unwrap();
        },
        held,
    );
    app.frame(TITLE_BAR, Size::new(width, 600.), false);
    finish(&mut app);
    app
}

#[test]
fn ui_invariant_375_markdown_starts_at_viewport_and_falls_back() {
    for (fraction, count) in [(0.4, "2 of 3"), (1., "3 of 3")] {
        let mut app = find_notes(1100.);
        let (view, content, _) = app.scroller();
        wheel_at(&mut app, view.center(), -fraction * content.height);
        let before = app.offset().y;
        assert!(before > 600.);
        app.shortcut(Action::Find);
        type_text_in_app(&mut app, "tide");
        finish(&mut app);
        assert!(
            label_bounds(&mut app, count).is_some(),
            "{fraction} {:?} {before}",
            app.offset()
        );
        assert_eq!(app.offset().y >= before, fraction < 1.);
        assert!(label_bounds(&mut app, "Search Results").is_none());
    }
}

#[test]
fn ui_invariant_385_results_shortcut_count_click_and_back_in_both_text_readers() {
    for pdf in [false, true] {
        let mut app = if pdf {
            search_results::packet()
        } else {
            find_notes(1140.)
        };
        let sidebar = if pdf {
            Action::Thumbnails
        } else {
            Action::Contents
        };
        app.shortcut(sidebar);
        finish(&mut app);
        let previous = app.scroller().0.x;
        assert!(previous > 100.);
        press_char(&mut app, "F", Modifiers::COMMAND | Modifiers::SHIFT);
        finish(&mut app);
        assert!(label_bounds(&mut app, "Search Results").is_some());
        type_text_in_app(&mut app, "tide");
        finish(&mut app);
        let title = label_bounds(&mut app, "Search Results").unwrap();
        let at = iced::Point::new(
            100.,
            title.center_y() + 20. + if pdf { 20. } else { 0. } + 46. * 1.5,
        );
        toolbar_click(&mut app, at);
        finish(&mut app);
        let count = if pdf { "2 of 60" } else { "2 of 3" };
        assert!(label_bounds(&mut app, count).is_some(), "{pdf} {at:?}");
        if !pdf {
            assert!(app.offset().y > 600.);
            app.shortcut(Action::Back);
        } else {
            app.send_pdf(P::CloseResults);
        }
        finish(&mut app);
        assert!(label_bounds(&mut app, "Search Results").is_none());
        assert_eq!(app.scroller().0.x, previous);
        toolbar_click_label(&mut app, count);
        finish(&mut app);
        assert!(label_bounds(&mut app, "Search Results").is_some());
    }
}

#[test]
fn ui_invariant_385_markdown_editor_and_compact_find() {
    for width in [420., 1200.] {
        let mut app = find_notes(width);
        app.shortcut(Action::EditMarkdown);
        app.send_markdown(M::SetEditPane(prev::markdown::edit::EditPane::Source));
        finish(&mut app);
        app.shortcut(Action::ShowAllResults);
        type_text_in_app(&mut app, "tide");
        finish(&mut app);
        assert!(label_bounds(&mut app, "1 of 3").is_some(), "{width}");
        assert!(label_bounds(&mut app, "Search Results").is_some());
        let id = app.doc();
        let title = label_bounds(&mut app, "Search Results").unwrap();
        toolbar_click(
            &mut app,
            iced::Point::new(100., title.center_y() + 20. + 46. * 1.5),
        );
        finish(&mut app);
        assert!(!app.prev.markdown_mut(id).unwrap().has_unsaved_edits());
        // Replacing the selected match only changes the in-memory text.
        type_text_in_app(&mut app, "z");
        finish(&mut app);
        assert!(app.prev.markdown_mut(id).unwrap().has_unsaved_edits());
        app.shortcut(Action::Find);
        finish(&mut app);
        assert!(label_bounds(&mut app, "2 of 2").is_some(), "{width}");
        app.shortcut(Action::Undo);
        assert!(app.prev.markdown_mut(id).unwrap().has_unsaved_edits());
        toolbar_click(&mut app, iced::Point::new(width - 60., 400.));
        finish(&mut app);
        assert!(app.prev.markdown_mut(id).unwrap().has_unsaved_edits());
        app.shortcut(Action::Undo);
        assert!(!app.prev.markdown_mut(id).unwrap().has_unsaved_edits());
    }
}

// Deliver deterministic lines in place of the Mac's recognition output. The
// request itself supplies the file and revision, including for SVG labels.
fn recognized_tides(app: &mut App) {
    recognized_lines(app, &[0.08, 0.55, 0.68]);
}

fn recognized_lines(app: &mut App, positions: &[f32]) {
    let words: Vec<_> = positions.iter().map(|&y| ("tide", 0.4, y)).collect();
    recognized_words(app, &words);
}

/// Words with where each starts, as a share of the picture's width and height.
pub(super) fn recognized_words(app: &mut App, words: &[(&str, f32, f32)]) {
    use iced::futures::{StreamExt, executor::block_on};
    use prev_pdf::{
        geometry::Rect,
        text::{TextChar, TextLayout, TextLine},
    };
    let id = app.doc();
    let task = app.prev.images_mut(id).unwrap().update(I::FocusSearch);
    let mut stream = iced_runtime::task::into_stream(task).unwrap();
    while let Some(action) = block_on(stream.next()) {
        if let iced_runtime::Action::Output(I::Recognized(index, load, generation, _)) = action {
            let lines = words
                .iter()
                .map(|&(word, left, y)| TextLine {
                    bounds: Rect::new(left, y, left + word.len() as f32 * 0.02, y + 0.02),
                    chars: word
                        .chars()
                        .enumerate()
                        .map(|(n, character)| {
                            let x = left + n as f32 * 0.02;
                            TextChar {
                                character,
                                quad: Rect::new(x, y, x + 0.02, y + 0.02).into(),
                            }
                        })
                        .collect(),
                })
                .collect();
            app.send_image(I::Recognized(
                index,
                load,
                generation,
                Ok(std::sync::Arc::new(TextLayout { lines })),
            ));
            return;
        }
    }
    panic!("missing image recognition request");
}

#[test]
fn ui_invariant_375_find_starts_from_scrolled_photo_and_svg() {
    for (name, mut app) in [("png", photo_app(1100.)), ("svg", svg_app(1100.))] {
        app.send_image(I::ZoomTo(12.));
        finish(&mut app);
        recognized_tides(&mut app);
        for (fraction, count) in [(0.4, "2 / 3"), (1., "3 / 3")] {
            let (view, content, _) = app.scroller();
            wheel_at(&mut app, view.center(), 100_000.);
            wheel_at(&mut app, view.center(), -fraction * content.height);
            let before = app.offset().y;
            app.send_image(I::SearchChanged("tide".into()));
            app.settle(vec![]);
            assert!(
                label_bounds(&mut app, count).is_some(),
                "{name} {count} {before} {:?}",
                app.offset()
            );
            assert_eq!(app.offset().y >= before, fraction < 1.);
            app.send_image(I::SearchChanged(String::new()));
        }
    }
}

#[test]
fn ui_invariant_375_tabs_keep_words_counts_and_one_escape() {
    use search_text::{Field, open_second_tab, tab_row};
    for (reader, mut app) in [
        ("pdf", search_text::open(Field::Pdf, 1200.)),
        ("md", find_notes(1200.)),
        ("png", photo_app(1200.)),
        ("svg", svg_app(1200.)),
    ] {
        app.frame(TITLE_BAR, Size::new(1200., 600.), false);
        if matches!(reader, "png" | "svg") {
            recognized_tides(&mut app);
        }
        app.shortcut(Action::Find);
        let (word, count) = match reader {
            "pdf" => ("glycogenesis", "1 of 3"),
            "md" => ("tide", "1 of 3"),
            _ => ("tide", "1 / 3"),
        };
        type_text_in_app(&mut app, word);
        finish(&mut app);
        open_second_tab(&mut app, Field::Markdown);
        let tabs = tab_row(&mut app).unwrap();
        let label = label_bounds(&mut app, count).unwrap_or_else(|| panic!("lost {reader} count"));
        assert!(!tabs.intersects(&label), "{reader}");
        if reader == "pdf" {
            assert_eq!(query(&app), word);
        } else {
            assert!(
                label_bounds(&mut app, word).is_some(),
                "{reader} lost search text"
            );
        }
        app.shortcut(Action::Escape);
        finish(&mut app);
        assert!(label_bounds(&mut app, count).is_none(), "{reader}");
        assert!(label_bounds(&mut app, word).is_none(), "{reader}");
    }
}

#[test]
fn ui_invariant_385_markdown_results_follow_the_scrolled_split_pane() {
    let mut app = find_notes(1450.);
    app.frame(0., Size::new(1450., 700.), true);
    app.send_markdown(M::ToggleSplitOrientation(
        prev_store::settings::SplitOrientation::Vertical,
    ));
    let ticket = app.window().choosing().unwrap().ticket;
    app.send(Message::Choose(ticket, paired::Choice::Again));
    finish(&mut app);
    let pane = |app: &mut App| {
        app.scrollers()
            .into_iter()
            .find(|(view, content, _)| view.x > 650. && content.height > 1000.)
            .unwrap()
    };
    let (view, content, _) = pane(&mut app);
    wheel_at(&mut app, view.center(), -0.25 * content.height);
    let before = pane(&mut app).2.y;
    assert!(before > 600.);
    app.shortcut(Action::ShowAllResults);
    type_text_in_app(&mut app, "tide");
    finish(&mut app);
    assert!(label_bounds(&mut app, "2 of 3").is_some());
    assert!(
        pane(&mut app).2.y > before,
        "{before} {:?}",
        app.scrollers()
    );
    let title = label_bounds(&mut app, "Search Results").unwrap();
    toolbar_click(&mut app, iced::Point::new(100., title.center_y() + 43.));
    finish(&mut app);
    assert!(pane(&mut app).2.y < 300.);
}

#[test]
fn ui_invariant_385_source_find_starts_at_the_visible_line_even_if_caret_stayed_at_the_top() {
    let mut app = find_notes(1200.);
    app.shortcut(Action::EditMarkdown);
    app.send_markdown(M::SetEditPane(prev::markdown::edit::EditPane::Source));
    app.send_markdown(M::EditAction(iced::widget::text_editor::Action::Scroll {
        lines: 70,
    }));
    app.shortcut(Action::ShowAllResults);
    type_text_in_app(&mut app, "tide");
    finish(&mut app);
    assert!(label_bounds(&mut app, "2 of 3").is_some());
}

// Exercise the actual reader overlays. Iced visits a scrollable immediately
// before its children, so sibling menus and the document can scroll separately.
#[derive(Default)]
struct ScrollDepth {
    pending: bool,
    inside: bool,
}

impl Operation for ScrollDepth {
    fn scrollable(
        &mut self,
        _: Option<&iced::widget::Id>,
        bounds: Rectangle,
        _: Rectangle,
        _: Vector,
        _: &mut dyn iced::advanced::widget::operation::Scrollable,
    ) {
        assert!(!self.inside, "nested scroll list at {bounds:?}");
        self.pending = true;
    }

    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
        let parent = self.inside;
        self.inside |= std::mem::take(&mut self.pending);
        visit(self);
        self.inside = parent;
    }
}

fn cards(app: &mut App) -> Vec<Rectangle> {
    let theme = app.prev.theme.clone();
    app.probe(|probe| probe.redraw(Instant::now(), &theme, theme.palette().text));
    let iced::Renderer::Secondary(renderer) = &mut app.renderer else {
        unreachable!()
    };
    // Compare the actual floating shadows. Pills, switches and buttons only
    // cast short contact shadows. Open menus can have siblings beside them.
    renderer
        .layers()
        .iter()
        .flat_map(|l| &l.quads)
        .filter(|(q, _)| q.shadow.blur_radius >= 6.)
        .map(|(q, _)| q.bounds)
        .collect()
}

fn panel(app: &mut App, marker: &str, open: impl Fn(&mut App)) {
    for escape in [false, true] {
        check_panel(app, marker, &open, escape);
    }
}

fn check_panel(app: &mut App, marker: &str, open: impl FnOnce(&mut App), escape: bool) {
    let before = cards(app);
    assert!(
        label_bounds(app, marker).is_none(),
        "already showing {marker}"
    );
    open(app);
    finish(app);
    let at = label_bounds(app, marker)
        .unwrap_or_else(|| panic!("missing {marker} {:?}", words(app)))
        .center();
    assert!(label_bounds(app, "Unlock All").is_none());
    app.operate(&mut ScrollDepth::default());
    let mut surfaces = cards(app);
    surfaces.retain(|r| !before.contains(r));
    assert!(
        surfaces.iter().any(|s| s.contains(at)),
        "{marker} at {at:?} missing its card: {surfaces:?}"
    );
    for (i, surface) in surfaces.iter().enumerate() {
        for other in &surfaces[..i] {
            assert!(
                !surface.is_within(other) && !other.is_within(surface),
                "{marker} nested cards: {surfaces:?}"
            );
        }
    }
    if escape {
        dispatch_real_escape(app);
    } else {
        toolbar_click(app, iced::Point::new(30., app.size.height * 0.6));
    }
    finish(app);
    assert!(
        label_bounds(app, marker).is_none(),
        "{marker} stayed open, escape={escape}"
    );
}

pub(super) fn folder_reader(ext: &str) -> App {
    let mut app = App::open_with(
        &format!("First.{ext}"),
        |path| {
            std::fs::write(path.with_file_name("Second.md"), "# Next").unwrap();
            match ext {
                "pdf" => pages_of(path, &[(600., 400.)]),
                "png" => {
                    ImageFixture::rgba(path, 320, 240, [100, 120, 90, 255]);
                }
                "svg" => std::fs::write(path, SAMPLE_SVG).unwrap(),
                _ => std::fs::write(path, SAMPLE_MD).unwrap(),
            }
        },
        held,
    );
    app.frame(TITLE_BAR, Size::new(1280., 830.), false);
    finish(&mut app);
    app.shortcut(Action::FolderBar(ui::reading::folder::Mode::Always));
    app.shortcut(Action::FolderEdge(ui::reading::folder::Edge::Bottom));
    app
}

fn open_folder_options(app: &mut App) {
    let name = laid_out_labels(app)
        .into_iter()
        .find(|(s, r)| s.starts_with("First") && r.y < TITLE_BAR)
        .unwrap()
        .1;
    toolbar_click(app, name.center());
    if label_bounds(app, "Folder Options").is_none() {
        toolbar_click_label(app, "File 1 of 2");
    }
    if label_bounds(app, "Folder Bar").is_none() {
        toolbar_click_label(app, "Folder Options");
    }
}

fn folder_context(app: &mut App) {
    let count = label_bounds(app, "1 of 2").unwrap();
    context_menus::right_click(app, count.center());
}

fn words(app: &mut App) -> Vec<String> {
    laid_out_labels(app)
        .into_iter()
        .map(|(s, _)| s)
        .filter(|s| s.chars().any(|c| c.is_ascii_alphabetic()))
        .collect()
}

#[test]
fn ui_invariant_folder_options_match_right_click_and_view_folder_bar() {
    for ext in prev_test_kit::EVERY_READER {
        let mut app = folder_reader(ext);
        let [file, count] = ["File", "1 of 2"].map(|s| label_bounds(&mut app, s).unwrap());
        assert!((file.center_y() - count.center_y()).abs() < 0.6, "{ext}");
        open_folder_options(&mut app);
        if label_bounds(&mut app, "Skip Checked Files").is_none() {
            toolbar_click_label(&mut app, "Show Checkmarks");
        }
        toolbar_click_label(&mut app, "Folder Options");
        let settings = [
            &["Folder Bar", "Always", "Position", "Bottom"][..],
            &FOLDER_SWITCHES,
        ]
        .concat();
        for (button, names) in [
            ("Folder Options", settings.as_slice()),
            ("Always", &FOLDER_MODES[..]),
            ("Bottom", &FOLDER_POSITIONS[..]),
        ] {
            assert_choices(&mut app, names, |a| toolbar_click_label(a, button));
            if button != "Folder Options" {
                toolbar_click_label(&mut app, button);
            }
        }
        dispatch_real_escape(&mut app);
        let all = [&FOLDER_MODES[..], &FOLDER_POSITIONS, &FOLDER_SWITCHES].concat();
        assert_choices(&mut app, &all, folder_context);
    }
}

// A closed button may already show the selected item.
fn assert_choices(app: &mut App, expected: &[&str], open: impl FnOnce(&mut App)) {
    let before = words(app);
    open(app);
    let mut added = words(app);
    for word in before {
        if let Some(i) = added.iter().position(|s| *s == word) {
            added.swap_remove(i);
        }
    }
    added.sort();
    let mut names = expected.to_vec();
    names.sort();
    assert_eq!(added, names);
}

#[test]
fn ui_invariant_bar_and_pill_panels_in_every_reader() {
    use prev::pdf::window::laser::Event as Laser;
    for ext in prev_test_kit::EVERY_READER {
        let mut app = folder_reader(ext);
        panel(&mut app, "Show in Finder", open_folder_options);
        panel(&mut app, "Auto-Hide", folder_context);
        // A choice list floats over the existing card. Inspect only the
        // newly opened surface, just as for the side-by-side More submenus.
        for (button, marker) in [("Always", "Off"), ("Bottom", "Right")] {
            for escape in [false, true] {
                if label_bounds(&mut app, "Show in Finder").is_none() {
                    open_folder_options(&mut app);
                }
                check_panel(&mut app, marker, |a| toolbar_click_label(a, button), escape);
            }
        }
        if label_bounds(&mut app, "Show in Finder").is_some() {
            dispatch_real_escape(&mut app);
        }
        panel(&mut app, "Previews", |a| toolbar_click_label(a, "1 of 2"));
        panel(&mut app, "Reading Locks", |a| {
            toolbar_click(a, iced::Point::new(a.size.width - 21., 27.))
        });
        app.shortcut(Action::LaserPointer);
        panel(&mut app, "Turn Off Laser", |a| match ext {
            "pdf" => a.send_pdf(P::Laser(Laser::Button)),
            "md" => a.send_markdown(M::Laser(Laser::Button)),
            _ => a.send_image(I::Laser(Laser::Button)),
        });
        dispatch_real_escape(&mut app);
        app.shortcut(Action::ToggleSplitView);
        finish(&mut app);
        panel(&mut app, "Recent Files", |a| toolbar_click_label(a, "+"));
        panel(&mut app, "Swap Panes", |a| {
            toolbar_click(a, iced::Point::new(105., 27.));
            assert!(label_bounds(a, "Link Scrolling").is_some(), "{ext}");
        });
        app.shortcut(Action::ToggleSplitView);
        app.frame(TITLE_BAR, Size::new(420., 700.), false);
        panel(&mut app, "⌘F", |a| a.shortcut(Action::Find));
        app.frame(TITLE_BAR, Size::new(1280., 830.), false);
        if ext == "md" {
            app.send_markdown(M::LinkClicked("Second.md".into()));
            finish(&mut app);
            panel(&mut app, "First.md — Week 1 Notes", |a| {
                a.send_markdown(M::HistoryMenu(Some(true)))
            });
            app.send_markdown(M::Back);
            finish(&mut app);
            panel(&mut app, "Second.md — Next", |a| {
                a.send_markdown(M::HistoryMenu(Some(false)))
            });
        }
        search_text::open_second_tab(&mut app, search_text::Field::Markdown);
        panel(&mut app, "Open from Finder…", |a| {
            let strip = a.window().strip.bounds.get().unwrap();
            let plus = iced::Point::new(strip.x + strip.width - 20., strip.y + 16.);
            move_pointer(a, plus);
            assert_eq!(a.window().strip.plus_menu, tabs::PlusMenu::Hover);
            toolbar_click(a, plus);
            move_pointer(a, iced::Point::new(200., 400.));
            assert_eq!(a.window().strip.plus_menu, tabs::PlusMenu::Pinned);
        });
    }
}

#[test]
fn ui_invariant_markup_panels() {
    use pdf_window::Menu;
    use prev_store::settings::MarkupItem as Item;
    // Markdown has no markup strip. Picture markup omits PDF-only tools.
    for ext in ["pdf", "png", "svg"] {
        let mut app = folder_reader(ext);
        if ext == "pdf" {
            app.send_pdf(P::ToggleMarkupBar);
        } else {
            app.send_image(I::ToggleMarkup);
        }
        finish(&mut app);
        let send = |app: &mut App, message| {
            if ext == "pdf" {
                app.send_pdf(message);
            } else {
                app.send_image(I::Markup(0, message));
            }
        };
        for (item, menu, label) in [
            (Item::Pen, Menu::PenOptions, "Thickness"),
            (Item::Eraser, Menu::EraserOptions, "Stroke Eraser"),
            (Item::Text, Menu::TextOptions, "Size"),
            (Item::Shape, Menu::Shapes, "Rectangle"),
            (Item::Sign, Menu::Signatures, "Create Signature…"),
            (Item::Highlight, Menu::HighlightOptions, "Style"),
            (Item::Note, Menu::NoteOptions, "New notes use this color."),
            (Item::Redact, Menu::RedactOptions, "Fill after applying"),
        ] {
            if ext != "pdf" && matches!(item, Item::Highlight | Item::Note | Item::Redact) {
                continue;
            }
            panel(&mut app, label, |a| {
                send(
                    a,
                    if matches!(item, Item::Shape | Item::Sign) {
                        P::Menu(Some(menu))
                    } else {
                        P::MarkupOption(item, menu, false)
                    },
                )
            });
        }
        let more = |a: &mut App| send(a, P::Overflow(Some(pdf_window::Bar::Markup)));
        panel(&mut app, "More Shapes & Text", more);
        for (row, marker) in [
            ("More Shapes & Text", "Star"),
            ("Shape style", "Border color"),
            ("Text style", "Helvetica"),
        ] {
            panel(&mut app, marker, |a| {
                if label_bounds(a, "More Shapes & Text").is_none() {
                    more(a);
                }
                if label_bounds(a, row).is_none() {
                    toolbar_click_label(a, "More Shapes & Text");
                }
                toolbar_click_label(a, row);
            });
        }
    }
}

#[test]
fn ui_invariant_bar_and_pill_more_flyouts() {
    for ext in prev_test_kit::EVERY_READER {
        let mut app = folder_reader(ext);
        let mut groups = vec![
            ("Reading Locks", "Lock Zoom"),
            ("Split View", "Side by Side"),
            ("Open File", "Open in New Tab"),
        ];
        match ext {
            "pdf" | "md" => groups.extend([("Page Layout", "Slow"), ("Paper", "Hearth")]),
            _ => groups.extend([
                ("Image Display", "Slow"),
                ("Canvas Backdrop", "Checkerboard"),
            ]),
        }
        if ext == "pdf" {
            groups.push(("Page Tools", "Delete Page"));
        }
        if ext == "png" {
            groups.push(("Image Tools", "Crop"));
        }
        groups.extend([
            ("Open in New Tab", "Open from Finder…"),
            ("Open in New Window", "Open from Finder…"),
        ]);
        for (row, marker) in groups {
            panel(&mut app, marker, |a| {
                if label_bounds(a, "Reading Locks").is_none() {
                    toolbar_click(a, iced::Point::new(a.size.width - 21., 27.));
                }
                if row.starts_with("Open in ") && label_bounds(a, row).is_none() {
                    toolbar_click_label(a, "Open File");
                }
                toolbar_click_label(a, row);
                if row == "Reading Locks" {
                    for lock in ["Lock Horizontal Scroll", "Lock Vertical Scroll"] {
                        assert!(label_bounds(a, lock).is_some(), "{ext} {lock}");
                    }
                }
            });
        }
    }
}

#[test]
fn cleared_photo_and_svg_places_stay_forgotten_on_resize_and_close() {
    use prev_store::places::Places;
    for ext in ["png", "svg"] {
        let mut app = tall_reader(ext);
        let id = app.doc();
        let path = app.prev.images_mut(id).unwrap().current_path().to_owned();
        let disk = app._dir.path().join("places.toml");
        app.prev.places = Places::new(Some(disk.clone()));
        app.send_image(I::ZoomTo(3.));
        drag_view(&mut app, 280., 160.);
        app.prev.flush_place(id, &path);
        assert!(Places::new(Some(disk.clone())).get(&path).unwrap().x > 0.);
        let _ = app.prev.clear_start_recents(None);
        // The wider window clamps the old horizontal offset without user navigation.
        app.frame(TITLE_BAR, Size::new(1500., 600.), false);
        app.prev.flush_place(id, &path);
        assert_eq!(Places::new(Some(disk.clone())).get(&path), None, "{ext}");

        app.send_image(I::ZoomTo(2.));
        app.prev.flush_place(id, &path);
        assert_eq!(Places::new(Some(disk.clone())).get(&path).unwrap().zoom, 2.);
        let _ = app.prev.clear_start_recents(None);
        app.frame(TITLE_BAR, Size::new(808., 600.), false);
        let _ = app.prev.update(Message::CloseRequested(app.id));
        assert_eq!(Places::new(Some(disk)).get(&path), None, "{ext}");
    }
}

#[test]
fn command_hand_reaches_the_window_on_the_input_that_changed_it() {
    use iced_runtime::user_interface::State;
    use iced_winit::input::Batch;
    use mouse::{Button, Event as Mouse, Interaction};
    use winit::window::CursorIcon;
    for ext in ["pdf", "jpg", "png", "svg", "md"] {
        let mut app = tall_reader(ext);
        app.shortcut(Action::Pointer(false));
        let at = app.scroller().0.center();
        move_pointer(&mut app, at);
        let mut previous = Interaction::None;
        let mut icon = CursorIcon::Default;
        let mut deliver = |event: Event, lost_cursor: bool| {
            if lost_cursor {
                // AppKit switched back to the arrow during a drag.
                icon = CursorIcon::Default;
            }
            if let Event::Mouse(Mouse::CursorMoved { position }) = event {
                app.pointer = mouse::Cursor::Available(position);
            } else if event == Event::Mouse(Mouse::CursorLeft) {
                app.pointer = mouse::Cursor::Unavailable;
            }
            let mut batch = Batch::default();
            batch.push(event.clone(), app.pointer);
            let mut messages = vec![];
            iced_winit::input::note_button_events(std::slice::from_ref(&event));
            let State::Updated {
                mouse_interaction, ..
            } = app.probe(|p| p.update(&[event], &mut messages).0)
            else {
                panic!("no cursor for {ext}")
            };
            batch.dispatch_cursor(
                &mut previous,
                mouse_interaction,
                |next| icon = next,
                |_| panic!(),
            );
            app.deliver(messages);
            icon
        };
        let cmd = || Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::COMMAND));
        let press = || Event::Mouse(Mouse::ButtonPressed(Button::Left));
        let moved = || {
            Event::Mouse(Mouse::CursorMoved {
                position: at + Vector::new(1., 5.),
            })
        };
        let normal = |icon| {
            assert!(
                !matches!(icon, CursorIcon::Grab | CursorIcon::Grabbing),
                "{ext}: {icon:?}"
            )
        };
        normal(deliver(Event::Window(window::Event::Unfocused), false));
        assert_eq!(deliver(cmd(), false), CursorIcon::Grab, "{ext}");
        assert_eq!(deliver(press(), false), CursorIcon::Grabbing, "{ext}");
        assert_eq!(deliver(moved(), true), CursorIcon::Grabbing, "{ext}");
        assert_eq!(
            deliver(Event::Mouse(Mouse::ButtonReleased(Button::Left)), false),
            CursorIcon::Grab,
            "{ext}"
        );
        deliver(press(), false);
        normal(deliver(
            Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::empty())),
            false,
        ));
        deliver(Event::Mouse(Mouse::ButtonReleased(Button::Left)), false);
        deliver(cmd(), false);
        deliver(press(), false);
        // The page stays in the hand past the window's edge.
        deliver(Event::Mouse(Mouse::CursorLeft), false);
        assert_eq!(deliver(moved(), false), CursorIcon::Grabbing, "{ext}");
        deliver(Event::Mouse(Mouse::ButtonReleased(Button::Left)), false);
        deliver(cmd(), false);
        assert_eq!(deliver(press(), false), CursorIcon::Grabbing, "{ext}");
        normal(deliver(Event::Window(window::Event::Unfocused), false));
        normal(deliver(moved(), false));
        normal(deliver(press(), false));
        normal(deliver(moved(), false));
        normal(deliver(
            Event::Mouse(Mouse::ButtonReleased(Button::Left)),
            false,
        ));
    }
}

#[test]
fn reading_locks_show_the_same_filled_icon_as_the_active_choice() {
    let theme = cove_theme(false);
    let tint = rgb(ui::reading::active_ink(&theme));
    for ext in prev_test_kit::EVERY_READER {
        let mut app = folder_reader(ext);
        toolbar_click(&mut app, iced::Point::new(1259., 27.));
        toolbar_click_label(&mut app, "Reading Locks");
        for locked in [false, true] {
            let image = image_of(&mut app, &theme);
            let ink = |row: Rectangle| {
                let x = ((row.x - 22.) * 2.).round() as u32;
                let y = (row.center_y() * 2.).round() as u32 - 15;
                (0..900)
                    .filter(|i| {
                        let [r, g, b, _] = image.get_pixel(x + i % 30, y + i / 30).0;
                        rgb_near([r, g, b], tint, 18)
                    })
                    .count()
            };
            let [parent, child] = ["Reading Locks", "Lock Zoom"]
                .map(|label| ink(label_bounds(&mut app, label).unwrap()));
            assert_eq!(child > 200, locked, "{ext}: {child}");
            assert!(parent.abs_diff(child) < 10, "{ext}: {parent} vs {child}");
            toolbar_click_label(&mut app, "Lock Zoom");
        }
    }
}

#[test]
fn filename_popover_steps_to_the_selected_file_in_each_reader() {
    for ext in prev_test_kit::EVERY_READER {
        let mut app = folder_reader(ext);
        open_folder_options(&mut app);
        toolbar_click_label(&mut app, "Second.md");
        finish(&mut app);
        assert!(
            app.prev
                .shown_path(app.doc())
                .unwrap()
                .ends_with("Second.md"),
            "{ext}"
        );
        assert!(label_bounds(&mut app, "Folder Options").is_none());
        assert!(label_bounds(&mut app, "2 of 2").is_some());
    }
}

#[test]
fn generated_pointer_sequences_end_on_release_or_focus_loss() {
    use mouse::{Button, Event as Mouse, Interaction};
    use prev_chrome::page_area::{Gesture, Input, Mode};
    let mut rng = crate::random::Rng::new(0x3453_5135_3364);
    let view = Rectangle::with_size(Size::new(500., 360.));
    let cursor = mouse::Cursor::Available(view.center());
    for text in [false, true] {
        let mut input = Input::default();
        let mut hand = false;
        let mut command = false;
        let mut dragging = false;
        for _ in 0..2048 {
            let event = match rng.usize(8) {
                0 => {
                    command = !command;
                    Event::Keyboard(keyboard::Event::ModifiersChanged(if command {
                        Modifiers::COMMAND
                    } else {
                        Modifiers::empty()
                    }))
                }
                1 => Event::Mouse(Mouse::ButtonPressed(Button::Left)),
                2 => Event::Mouse(Mouse::CursorMoved {
                    position: view.center(),
                }),
                3 => Event::Mouse(Mouse::WheelScrolled {
                    delta: mouse::ScrollDelta::Lines { x: 0., y: 1. },
                }),
                4 => Event::Mouse(Mouse::CursorLeft),
                5 => {
                    command = false;
                    Event::Window(window::Event::Unfocused)
                }
                6 if !dragging => {
                    hand = !hand;
                    Event::Mouse(Mouse::CursorMoved {
                        position: view.center(),
                    })
                }
                _ => Event::Mouse(Mouse::ButtonReleased(Button::Left)),
            };
            let mode = if text {
                Mode::Text
            } else {
                Mode::Scale { locked: false }
            };
            iced_winit::input::note_button_events(std::slice::from_ref(&event));
            let result = input.handle(&event, cursor, view, hand, mode);
            match event {
                Event::Mouse(Mouse::ButtonPressed(_)) => dragging = hand || command,
                Event::Mouse(Mouse::ButtonReleased(_)) | Event::Window(_) => dragging = false,
                Event::Keyboard(_) if !hand && !command => dragging = false,
                Event::Mouse(Mouse::WheelScrolled { .. }) if dragging => {
                    assert!(matches!(result, Gesture::Zoom { .. } | Gesture::Capture))
                }
                _ => {}
            }
            let expected = if dragging {
                Some(Interaction::Grabbing)
            } else {
                (hand || command).then_some(Interaction::Grab)
            };
            assert_eq!(input.cursor(hand, true), expected, "{event:?}");
        }
    }
}

#[test]
fn generated_page_areas_center_fit_and_scale_margins() {
    let mut rng = crate::random::Rng::new(0x0001_6734_3376);
    for ext in prev_test_kit::EVERY_READER {
        for turn in 0..4 {
            let (w, h) = (300 + rng.usize(350), 260 + rng.usize(360));
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}"><rect width="{w}" height="{h}"/></svg>"#
            );
            let mut app = App::open_with(
                &format!("Fit.{ext}"),
                |path| match ext {
                    "pdf" => pages_of(path, &[(w as f32, h as f32)]),
                    "png" => ImageFixture::rgb(path, w as u32, h as u32, [100, 120, 90]),
                    "svg" => std::fs::write(path, &svg).unwrap(),
                    _ => std::fs::write(path, "a line  \n".repeat(1 + rng.usize(8))).unwrap(),
                },
                held,
            );
            app.frame(
                TITLE_BAR,
                Size::new(800. + rng.usize(300) as f32, 850. + rng.usize(200) as f32),
                false,
            );
            finish(&mut app);
            app.shortcut(Action::FolderBar(ui::reading::folder::Mode::Off));
            if ext != "md" {
                for _ in 0..turn {
                    app.shortcut(Action::RotateRight);
                }
                finish(&mut app);
                app.shortcut(Action::ZoomToFit);
            }
            let [l, r, t, b] = gaps(&mut app, ext);
            assert!(
                l >= -0.1
                    && r >= -0.1
                    && t >= -0.1
                    && b >= -0.1
                    && (l - r).abs() <= 1.
                    && (t - b).abs() <= 4.1,
                "{ext} {l} {r} {t} {b}"
            );
            let (view, content, _) = app.scroller();
            assert!(
                content.width <= view.width + 1. && content.height <= view.height + 1.,
                "{ext}: {content:?} in {view:?}"
            );
            if ext == "md" {
                let size = [18, 20, 24, 28, 32][rng.usize(5)];
                app.send_markdown(M::ContextTextSize(size));
                let [left, right, ..] = gaps(&mut app, ext);
                let scale = f32::from(size) / 16.;
                let expected = (40. * scale).max((content.width - 680. * scale) / 2.);
                assert!(
                    (left - expected).abs() < 1. && (left - right).abs() < 1.,
                    "Markdown {size}: {left} {right}, expected {expected}"
                );
            } else {
                app.shortcut(Action::FitWidth);
                let [base, ..] = gaps(&mut app, ext);
                let steps = 1 + rng.usize(4);
                for _ in 0..steps {
                    app.shortcut(Action::ZoomIn);
                }
                let [left, right, ..] = gaps(&mut app, ext);
                assert!(
                    (left - base * 1.25_f32.powi(steps as i32)).abs() < 1.
                        && (left - right).abs() < 1.,
                    "{ext} {base} {steps} {left} {right}"
                );
            }
        }
    }
}

#[test]
fn generated_recognized_lines_start_at_the_view_and_wrap_in_order() {
    let mut rng = crate::random::Rng::new(0x0001_8519_3375);
    for mut app in [photo_app(1100.), svg_app(1100.)] {
        app.send_image(I::ZoomTo(12.));
        finish(&mut app);
        let lines: Vec<_> = (0..9)
            .map(|i| (10 * i + 3 + rng.usize(5)) as f32 / 100.)
            .collect();
        recognized_lines(&mut app, &lines);
        for _ in 0..12 {
            let (view, content, _) = app.scroller();
            wheel_at(&mut app, view.center(), 100_000.);
            wheel_at(
                &mut app,
                view.center(),
                -(rng.usize(100) as f32 / 100.) * content.height,
            );
            let id = app.doc();
            let image = app.prev.images_mut(id).unwrap().placement().unwrap().image;
            let top = app.offset().y;
            let first = lines
                .iter()
                .position(|y| image.y + (y + 0.02) * image.height > top)
                .unwrap_or(lines.len() - 1);
            app.send_image(I::SearchChanged("tide".into()));
            for i in 0..=2 {
                let index = (first + i) % lines.len();
                let count = format!("{} / {}", index + 1, lines.len());
                assert!(
                    label_bounds(&mut app, &count).is_some(),
                    "{count}, top {top}"
                );
                let y = image.y + (lines[index] + 0.01) * image.height - app.offset().y;
                assert!((0.0..=view.height).contains(&y), "{count}: {y}");
                app.send_image(I::StepMatch { previous: false });
            }
            app.send_image(I::SearchChanged(String::new()));
        }
    }
}

#[test]
fn a_wheel_notch_moves_each_reader_fifteen_points_and_split_keeps_the_place() {
    for ext in prev_test_kit::EVERY_READER {
        let mut app = tall_reader(ext);
        if ext != "md" {
            app.shortcut(Action::FitWidth);
        }
        app.wheel_to(420.);
        let start = app.offset().y;
        app.pointer = mouse::Cursor::Available(app.scroller().0.center());
        app.mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Lines { x: 0., y: -1. },
        });
        let after = app.offset().y;
        assert!(
            (after - start - 15.).abs() < 1.,
            "{ext}: {start} to {after}"
        );
        show_again(&mut app);
        finish(&mut app);
        let (pane, _, offset) = laser_bar_drag::scroller_at(&mut app, 0.);
        assert!(offset.y > 0., "{ext}: split jumped to the start");
        app.pointer = mouse::Cursor::Available(pane.center());
        app.mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Lines { x: 0., y: -1. },
        });
        let delta = laser_bar_drag::scroller_at(&mut app, 0.).2.y - offset.y;
        assert!((delta - 15.).abs() < 1., "{ext}: split wheel moved {delta}");
    }
}
