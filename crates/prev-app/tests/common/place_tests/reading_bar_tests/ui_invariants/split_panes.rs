use super::*;
use prev::pdf::window::PaneAction::Resize;
use prev_store::settings::SplitOrientation;
use ui::resize::Drag;

fn open_beside(app: &mut App, name: &str, first: bool, write: impl FnOnce(&Path)) -> DocId {
    let path = app._dir.path().join(name);
    write(&path);
    if app.window().choosing().is_none() {
        app.shortcut(Action::ToggleSplitView);
    }
    let ticket = app.window().choosing().unwrap().ticket;
    if first {
        app.send(Message::Choose(ticket, paired::Choice::Swap));
    }
    app.send(Message::Choose(
        ticket,
        paired::Choice::Files(Ok(vec![path])),
    ));
    let started = Instant::now();
    while app.window().pair().is_none() {
        assert!(started.elapsed() < Duration::from_secs(30));
        prev_test_kit::reading::pump(app);
    }
    draw_only(app, &reading_theme(false));
    finish(app);
    draw_only(app, &reading_theme(false));
    app.window().pair().unwrap().other(app.doc()).unwrap()
}

#[test]
fn a_pdf_opened_into_a_pane_resizes_with_the_pointer() {
    for orientation in [SplitOrientation::Vertical, SplitOrientation::Horizontal] {
        for first in [false, true] {
            let mut app = named_fixture(1120., "Key.pdf");
            let owner = app.doc();
            let set = pdf_window::Message::SetSplitOrientation(orientation);
            app.send(Message::Pdf(owner, set));
            let write = |path: &Path| numbered_packet(path, &[(530, 720); 4]);
            let other = open_beside(&mut app, "Response.pdf", first, write);
            let size = |app: &App| {
                [owner, other].map(|doc| {
                    let view = super::paired_pdfs::viewer(app, doc).view;
                    match orientation {
                        SplitOrientation::Vertical => view.width,
                        SplitOrientation::Horizontal => view.height,
                    }
                })
            };
            let length: f32 = size(&app).iter().sum();
            let step = length / 10.;
            let mut ratio = |drag| {
                app.send(Message::Pair(app.id, owner, other, Resize(drag)));
                draw_only(&mut app, &reading_theme(false));
                app.settle(vec![]);
                let [a, b] = size(&app);
                (if first { b } else { a }) / (a + b)
            };
            ratio(Drag::Started);
            for (moved, want) in [(step, 0.6), (2. * step, 0.7), (0., 0.5)] {
                let got = ratio(Drag::Moved(moved));
                assert!((got - want).abs() < 0.01, "{first}: {got}, not {want}");
            }
        }
    }
}

#[test]
fn the_pane_beside_shows_why_its_file_was_not_saved() {
    let why = "Couldn’t save edits. The disk is full.";
    for kind in prev_test_kit::EVERY_READER {
        let mut app = named_fixture(1240., "Key.pdf");
        let other = open_beside(
            &mut app,
            &format!("Response.{kind}"),
            false,
            |path| match kind {
                "pdf" => numbered_packet(path, &[(530, 720)]),
                "md" => std::fs::write(path, "Notes").unwrap(),
                "svg" => std::fs::write(path, prev_test_kit::save::DRAWING).unwrap(),
                _ => ImageFixture::rgba(path, 320, 240, [220, 140, 110, 255]),
            },
        );
        let shown = format!("Right pane · {why}");
        assert!(label_bounds(&mut app, &shown).is_none());
        let fail = match kind {
            "pdf" => {
                app.prev
                    .pdf_mut(other)
                    .unwrap()
                    .mark_save_failed_for_rename();
                Message::Pdf(other, pdf_window::Message::Saved(9, 0, Err(why.into())))
            }
            "md" => Message::Markdown(
                other,
                prev::markdown::Message::SaveFinished(prev::markdown::edit::SaveOutcome::Failed(
                    why.into(),
                )),
            ),
            _ => Message::Image(other, image_window::Message::PrintFinished(Err(why.into()))),
        };
        app.send(fail);
        draw_only(&mut app, &reading_theme(false));
        let labels = laid_out_labels(&mut app);
        assert!(
            labels.iter().any(|(text, _)| text == &shown),
            "{kind}: {labels:?}"
        );
        app.prev.expire_notice(other, why);
        assert!(label_bounds(&mut app, &shown).is_none(), "{kind}");
    }
}

fn scrolled(app: &mut App) -> Vec<(Rectangle, f32)> {
    struct Found(Vec<(Rectangle, f32)>);
    impl Operation for Found {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
            operate(self);
        }
        fn scrollable(
            &mut self,
            _: Option<&iced::widget::Id>,
            bounds: Rectangle,
            _: Rectangle,
            offset: iced::Vector,
            _: &mut dyn iced::advanced::widget::operation::Scrollable,
        ) {
            self.0.push((bounds, offset.y));
        }
    }
    let mut found = Found(Vec::new());
    app.operate(&mut found);
    found.0
}

#[test]
fn a_long_settings_menu_opens_clear_of_the_window_buttons() {
    let mut app = start_app(540., false);
    app.frame(TITLE_BAR, Size::new(540., 720.), false);
    app.prev.more_general_options = true;
    let mut app = open_settings_tab(app, settings_view::SettingsTab::General);
    wheel_at(&mut app, iced::Point::new(270., 400.), -5000.);
    let (_, offset) = scrolled(&mut app)[0];
    let button = prev::fl!("settings-input-language-system");
    let button = label_bounds(&mut app, &button).unwrap().center();
    let at = iced::Point::new(button.x, button.y - offset);
    assert!((500. ..650.).contains(&at.y), "{at:?}");
    toolbar_click(&mut app, at);
    app.settle(vec![]);
    let (menu, _) = scrolled(&mut app)[1];
    assert!(menu.y >= 54. && menu.y + menu.height < at.y, "{menu:?}");
    assert!(menu.height > 400., "{menu:?}");
}

fn note_direction(app: &mut App) -> SplitOrientation {
    let doc = app.doc();
    app.prev.markdown_mut(doc).unwrap().split_orientation()
}

fn preview_shows_text(app: &mut App, direction: SplitOrientation) -> bool {
    let image = reading_image(app, false);
    let (scale, wide) = (image.width() as f32 / app.size.width, app.size.width);
    app.scrollers().into_iter().any(|(view, _, _)| {
        let placed = match direction {
            SplitOrientation::Vertical => view.x > 0.4 * wide && view.width < 0.6 * wide,
            SplitOrientation::Horizontal => view.x < 1. && view.width > 0.9 * wide,
        };
        let pixel = |x: f32, y: f32| *image.get_pixel((x * scale) as u32, (y * scale) as u32);
        let paper = pixel(view.x + 4., view.y + 4.);
        let ink = (0..200).any(|down| {
            (4..200).any(|across| pixel(view.x + across as f32, view.y + 4. + down as f32) != paper)
        });
        placed && ink
    })
}

fn press_direction(app: &mut App) -> SplitOrientation {
    let at = label_bounds(app, "Preview").unwrap().center();
    toolbar_click(app, at + iced::Vector::new(53., 0.));
    finish(app);
    note_direction(app)
}

fn edit_in_split(app: &mut App) {
    app.shortcut(Action::EditMarkdown);
    finish(app);
    toolbar_click_label(app, "Split");
    finish(app);
}

#[test]
fn the_note_editor_turns_its_own_split_and_leaves_split_view_alone() {
    use SplitOrientation::{Horizontal, Vertical};
    let mut app = markdown_app(1000.);
    edit_in_split(&mut app);
    assert!(preview_shows_text(&mut app, Vertical));
    for to in [Horizontal, Vertical, Horizontal] {
        assert_eq!(press_direction(&mut app), to);
        assert!(app.window().comparison_state.is_none(), "{to:?}");
        assert!(preview_shows_text(&mut app, to), "{to:?}");
    }
    app.frame(TITLE_BAR, Size::new(800., 700.), false);
    finish(&mut app);
    assert_eq!(
        press_direction(&mut app),
        Horizontal,
        "no button when narrow"
    );
    assert!(label_bounds(&mut app, "Split").is_some());
    assert!(preview_shows_text(&mut app, Horizontal));

    let mut app = markdown_app(1000.);
    app.send_markdown(prev::markdown::Message::ToggleSplitOrientation(Horizontal));
    let write = |path: &Path| std::fs::write(path, "Beside").unwrap();
    open_beside(&mut app, "Beside.md", false, write);
    edit_in_split(&mut app);
    let before = note_direction(&mut app);
    for to in [before.toggled(), before] {
        assert_eq!(press_direction(&mut app), to);
        assert_eq!(app.prev.menu_state().split_active, Some(Horizontal));
    }
}
