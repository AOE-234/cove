//! Cove 0.5 Package A, through the real widget tree and isolated stores.

use super::*;
use ::image::GenericImageView;
use pdf_window::{ContextTarget, Message as Pdf, Sidebar};
use prev_pdf::annotation::{Annotation, Kind, Rgb};
use prev_pdf::engine::Engine;
use prev_store::settings::{AssistantMode, ColorChoice};
use settings_view::SettingsTab;

const NOTE_A: &str = "Explain how the observed changes relate to the initial measurements. Then compare the second set of readings and show the calculations used to justify each step. Include the units for the final measurement and label all three axes.";
const NOTE_B: &str = "Good use of the evidence. Show the full calculation on the next line and make the comparison with the starting value explicit. State why the upper bound changes, then give the final value and check it against the original observation.";
const BOOKMARK: &str = "Coastal Survey Field Guide — Chapter 21: Shoreline Profiles, Salinity, and Tide Charts, including calibration and field examples";

fn send(app: &mut App, message: Pdf) {
    app.deliver(vec![Message::Pdf(app.doc(), message)]);
    app.settle(vec![]);
}

fn marked_packet(path: &Path) {
    numbered_packet(path, &[(612, 792); 12]);
    let mut pdf = prev_pdf::mupdf_engine::MupdfEngine.open(path).unwrap();
    for (page, id, contents) in [(0, "note-a", NOTE_A), (2, "note-b", NOTE_B)] {
        let mut note = Annotation::new(id, Kind::Note, Rect::new(80., 114., 104., 138.));
        note.style.color = Some(Rgb::new(0.93, 0.16, 0.14));
        note.contents = contents.into();
        pdf.add_annotation(page, &note, None).unwrap();
    }
    std::fs::write(path, pdf.save().unwrap()).unwrap();
}

pub(super) fn notes() -> App {
    let mut app = App::open_with("Coastal Survey Guide.pdf", marked_packet, |app, task| {
        app.held = Some(Held::new());
        app.absorb(task);
    });
    app.frame(TITLE_BAR, Size::new(960., 700.), false);
    finish(&mut app);
    send(&mut app, Pdf::ShowSidebar(Some(Sidebar::Notes)));
    finish(&mut app);
    app
}

#[test]
fn cove_05_color_modes_choose_the_seed_and_preserve_the_reading_paper() {
    let mut app = App::open_pdf("Color check.pdf", five_pages);
    app.prev.settings_path = Some(app._dir.path().join("settings.toml"));
    app.prev.settings.appearance = Appearance::Dark;
    app.prev.system_accent = Some(Color::from_rgb8(0, 120, 212));
    app.prev.refresh_theme();
    let scheme = |app: &App| ui::Scheme::of(&app.prev.theme);
    assert_eq!(scheme(&app).chrome.into_rgba8(), [37, 34, 32, 255]);
    let cove_dark_primary = scheme(&app).primary.into_rgba8();
    let paper = ui::reading::paper(&app.prev.theme).background;
    app.deliver(vec![Message::ColorChoiceSelected(ColorChoice::System)]);
    assert_ne!(scheme(&app).primary.into_rgba8(), cove_dark_primary);
    // System Accent keeps neutral graphite surfaces (never tinted with the blue accent).
    assert_eq!(scheme(&app).chrome.into_rgba8(), [34, 35, 38, 255]);
    assert_ne!(ui::reading::paper(&app.prev.theme).background, paper);
    app.deliver(vec![
        Message::AppearanceSelected(Appearance::Light),
        Message::ColorChoiceSelected(ColorChoice::Custom),
        Message::AccentPicked("#43A047".to_owned()),
    ]);
    let accent = scheme(&app).primary;
    assert!(accent.g > accent.r && accent.g > accent.b);
    app.deliver(vec![Message::ColorChoiceSelected(ColorChoice::Cove)]);
    assert_eq!(
        scheme(&app).outline_variant.into_rgba8(),
        [226, 221, 213, 255]
    );
}

#[test]
fn cove_05_heading_hover_covers_both_lines_and_selects_the_number() {
    load_toolbar_picture_fonts();
    let mut app = fixture(900.);
    let name = label_bounds(&mut app, "Coastal survey.pdf").unwrap();
    let page = label_bounds(&mut app, "Page").unwrap();
    let suffix = label_bounds(&mut app, "of 12").unwrap();
    for dark in [false, true] {
        app.pointer = mouse::Cursor::Unavailable;
        app.mouse(mouse::Event::CursorLeft);
        let rest = reading_image(&mut app, dark);
        move_pointer(&mut app, page.center());
        let hover = reading_image(&mut app, dark);
        move_pointer(&mut app, name.center());
        let name_hover = reading_image(&mut app, dark);
        let x = (name.x * 2.).round() as u32 - 4;
        for y in [name.center_y(), page.center_y()] {
            let y = (y * 2.).round() as u32;
            assert_ne!(hover.get_pixel(x, y), rest.get_pixel(x, y));
            assert_eq!(hover.get_pixel(x, y), name_hover.get_pixel(x, y));
        }
        assert_eq!(label_bounds(&mut app, "Coastal survey.pdf"), Some(name));
        assert_eq!(label_bounds(&mut app, "Page"), Some(page));
    }
    let messages = click_at(&mut app, suffix.center_x(), suffix.center_y());
    assert!(
        matches!(messages.as_slice(), [Pdf::PageInputFocused]),
        "{messages:?}"
    );
    send(&mut app, Pdf::PageInputFocused);
    app.settle(vec![typed("3"), named_key(keyboard::key::Named::Enter)]);
    assert_eq!(
        app.pdf().viewer().unwrap().current,
        2,
        "the page field selected the old value"
    );
}

#[test]
fn cove_05_note_card_expands_in_place_and_its_page_link_navigates() {
    let mut app = notes();
    let before = app.pdf().viewer().unwrap().view;
    let link = label_bounds(&mut app, "Page 3").unwrap();
    let collapsed = label_bounds(&mut app, "more").unwrap();
    let messages = click_at(&mut app, collapsed.center_x(), collapsed.center_y());
    assert!(
        matches!(messages.as_slice(), [Pdf::NoteCardPressed(2, id, _), Pdf::NoteCardReleased(2, released)] if id == "note-b" && released == id),
        "{messages:?}"
    );
    for message in messages {
        send(&mut app, message);
    }
    let expanded = label_bounds(&mut app, NOTE_B).unwrap();
    assert!(expanded.height > 72.);
    assert!(label_bounds(&mut app, "Page 3").unwrap().y > link.y);
    assert_eq!(app.pdf().viewer().unwrap().view, before);
    assert!(
        matches!(click_label(&mut app, "Page 3").as_slice(), [Pdf::ShowAnnotation(2, id)] if id == "note-b")
    );
    send(&mut app, Pdf::ShowAnnotation(2, "note-b".to_owned()));
    assert_eq!(app.pdf().viewer().unwrap().current, 2);

    // The pencil reaches the existing on-page editor using the original ID.
    send(&mut app, Pdf::EditSidebarNote(0, "note-a".to_owned()));
    finish(&mut app);
    let edit = app.pdf().viewer().unwrap().edit.text.as_ref().unwrap();
    assert_eq!(edit.page, 0);
    assert_eq!(edit.annotation.id, "note-a");
    assert_eq!(edit.content.text().trim_end(), NOTE_A);
}

#[test]
fn cove_05_secondary_presses_stay_on_the_clicked_widget() {
    let mut app = notes();
    let card = label_bounds(&mut app, "Page 1").unwrap().center();
    app.pointer = mouse::Cursor::Available(card);
    for button in [mouse::Button::Right, mouse::Button::Left] {
        if button == mouse::Button::Left {
            let _ = app.pass(&[Event::Keyboard(keyboard::Event::ModifiersChanged(
                Modifiers::CTRL,
            ))]);
        }
        let out = app.pass(&[
            Event::Mouse(mouse::Event::ButtonPressed(button)),
            Event::Mouse(mouse::Event::ButtonReleased(button)),
        ]);
        assert!(
            matches!(out.as_slice(), [Message::Pdf(_, Pdf::SidebarContext(ContextTarget::Note(0, id)))] if id == "note-a"),
            "{out:?}"
        );
    }
    let _ = app.pass(&[Event::Keyboard(keyboard::Event::ModifiersChanged(
        Modifiers::empty(),
    ))]);
    let name = label_bounds(&mut app, "Coastal Survey Guide.pdf")
        .unwrap()
        .center();
    app.pointer = mouse::Cursor::Available(name);
    let out = app.pass(&[Event::Mouse(mouse::Event::ButtonPressed(
        mouse::Button::Right,
    ))]);
    assert!(
        matches!(
            out.as_slice(),
            [Message::Pdf(_, Pdf::SidebarContext(ContextTarget::Toolbar))]
        ),
        "{out:?}"
    );
}

#[test]
#[ignore = "writes the Cove 0.5 Package A Retina previews to COVE_05_PACKAGE_A_PREVIEWS"]
fn cove_05_package_a_retina_previews() {
    let out = PathBuf::from(std::env::var_os("COVE_05_PACKAGE_A_PREVIEWS").unwrap());
    std::fs::create_dir_all(&out).unwrap();
    load_toolbar_picture_fonts();
    ui::motion::set_reduced(true);
    let save = |app: &mut App, dark, name: &str| {
        let mode = if dark { "dark" } else { "light" };
        reading_image(app, dark)
            .save(out.join(format!("{name}-{mode}.png")))
            .unwrap();
    };

    let mut normal = fixture(1160.);
    send(&mut normal, Pdf::ShowSidebar(Some(Sidebar::Thumbnails)));
    finish(&mut normal);
    for dark in [false, true] {
        let sidebar = reading_image(&mut normal, dark);
        normal
            .prev
            .windows
            .get_mut(&normal.id)
            .unwrap()
            .settings_open = true;
        normal.prev.settings_tab = SettingsTab::Appearance;
        let settings = reading_image(&mut normal, dark);
        normal
            .prev
            .windows
            .get_mut(&normal.id)
            .unwrap()
            .settings_open = false;
        let sidebar = ::image::imageops::crop_imm(&sidebar, 0, 0, 528, sidebar.height());
        let settings = ::image::imageops::crop_imm(
            &settings,
            530,
            0,
            settings.width() - 530,
            settings.height(),
        );
        let mut combined =
            ::image::RgbaImage::new(sidebar.width() + settings.width(), sidebar.height());
        ::image::imageops::replace(&mut combined, &sidebar.to_image(), 0, 0);
        ::image::imageops::replace(
            &mut combined,
            &settings.to_image(),
            i64::from(sidebar.width()),
            0,
        );
        let mode = if dark { "dark" } else { "light" };
        combined
            .save(out.join(format!("theme-{mode}-harmony.png")))
            .unwrap();
    }
    normal
        .prev
        .windows
        .get_mut(&normal.id)
        .unwrap()
        .settings_open = true;
    normal.prev.settings_tab = SettingsTab::Assistant;
    normal.prev.settings.assistant_mode = AssistantMode::ExternalApp;
    for dark in [false, true] {
        save(&mut normal, dark, "settings-assistant");
    }

    // The Inspector leaves the compact toolbar visible at 640 points.
    let mut search = fixture(640.);
    send(&mut search, Pdf::ToggleInspector);
    finish(&mut search);
    search.shortcut(Action::Find);
    assert!(search.pdf().search_focused());
    let fields = text_inputs(&mut search);
    assert!(
        fields
            .iter()
            .any(|bounds| bounds.y > 55. && bounds.width > 200.),
        "{fields:?}"
    );
    for dark in [false, true] {
        save(&mut search, dark, "compact-search");
    }

    let mut heading = fixture(900.);
    let title = label_bounds(&mut heading, "Coastal survey.pdf")
        .unwrap()
        .center();
    move_pointer(&mut heading, title);
    for dark in [false, true] {
        save(&mut heading, dark, "title-hover");
    }

    let mut bookmarks = fixture(950.);
    send(&mut bookmarks, Pdf::ToggleBookmark(0));
    send(&mut bookmarks, Pdf::RenameBookmark(0));
    send(
        &mut bookmarks,
        Pdf::BookmarkTitleChanged(BOOKMARK.to_owned()),
    );
    send(&mut bookmarks, Pdf::SaveBookmarkTitle);
    send(&mut bookmarks, Pdf::ShowSidebar(Some(Sidebar::Bookmarks)));
    let title = label_bounds(&mut bookmarks, BOOKMARK).unwrap();
    assert!(title.height > 36., "{title:?}");
    move_pointer(&mut bookmarks, title.center());
    for dark in [false, true] {
        save(&mut bookmarks, dark, "bookmarks-full");
    }

    let mut notes = notes();
    send(&mut notes, Pdf::ToggleNoteExpanded(2, "note-b".to_owned()));
    assert!(label_bounds(&mut notes, "more").is_some());
    assert!(label_bounds(&mut notes, NOTE_B).is_some());
    for dark in [false, true] {
        save(&mut notes, dark, "notes-cards");
    }

    let mut drag = fixture(950.);
    send(&mut drag, Pdf::ShowSidebar(Some(Sidebar::Thumbnails)));
    send(&mut drag, Pdf::ThumbnailPressed(1));
    send(&mut drag, Pdf::ThumbnailsReleased);
    drag.deliver(vec![Message::Modifiers(drag.id, Modifiers::SHIFT)]);
    send(&mut drag, Pdf::ThumbnailPressed(3));
    send(&mut drag, Pdf::ThumbnailsReleased);
    drag.deliver(vec![Message::Modifiers(drag.id, Modifiers::empty())]);
    send(
        &mut drag,
        Pdf::ThumbnailsViewportMoved(iced::Point::new(120., 200.)),
    );
    send(&mut drag, Pdf::ThumbnailPressed(1));
    send(
        &mut drag,
        Pdf::ThumbnailsViewportMoved(iced::Point::new(156., 340.)),
    );
    send(
        &mut drag,
        Pdf::ThumbnailsMoved(iced::Point::new(156., 460.)),
    );
    finish(&mut drag);
    drag.pointer = mouse::Cursor::Available(iced::Point::new(156., 450.));
    for dark in [false, true] {
        save(&mut drag, dark, "sidebar-drag-ghost");
    }
    drag.shortcut(Action::Escape);
    assert!(!drag.pdf().wants_release());
}

#[test]
fn cove_05_opening_notes_without_typing_leaves_trailing_newlines_untouched() {
    use iced::widget::text_editor::{Action as TextAction, Edit as TextEditAction};
    use prev::pdf::viewer::editing::EditMessage;

    let mut app = App::open_with(
        "Graded packet.pdf",
        |path| {
            numbered_packet(path, &[(612, 792); 4]);
            let mut pdf = prev_pdf::mupdf_engine::MupdfEngine.open(path).unwrap();
            for (page, id, contents) in [(0, "n1", "Grade A\n"), (1, "n2", "Grade B")] {
                let mut note = Annotation::new(id, Kind::Note, Rect::new(80., 114., 104., 138.));
                note.contents = contents.into();
                pdf.add_annotation(page, &note, None).unwrap();
            }
            std::fs::write(path, pdf.save().unwrap()).unwrap();
        },
        |app, task| {
            app.held = Some(Held::new());
            app.absorb(task);
        },
    );
    app.frame(TITLE_BAR, Size::new(960., 700.), false);
    finish(&mut app);
    send(&mut app, Pdf::ShowSidebar(Some(Sidebar::Notes)));
    finish(&mut app);

    assert_eq!(app.pdf().edits(), 0);
    send(&mut app, Pdf::EditSidebarNote(0, "n1".to_owned()));
    finish(&mut app);
    assert_eq!(app.pdf().edits(), 0);

    // Switching straight to note 2 without typing must not rewrite note 1.
    send(&mut app, Pdf::EditSidebarNote(1, "n2".to_owned()));
    finish(&mut app);
    assert_eq!(app.pdf().edits(), 0);

    // Deliberate typing in note 2 still commits cleanly.
    send(
        &mut app,
        Pdf::Edit(EditMessage::TextAction(TextAction::Edit(
            TextEditAction::Insert('+'),
        ))),
    );
    send(&mut app, Pdf::Edit(EditMessage::CommitText));
    finish(&mut app);
    assert_eq!(app.pdf().edits(), 1);

    let check_path = app._dir.path().join("reopened.pdf");
    let out = check_path.clone();
    iced::futures::executor::block_on(app.pdf().viewer().unwrap().handle.save(Box::new(
        move |bytes| std::fs::write(&out, bytes).map_err(|e| e.to_string()),
    )))
    .unwrap()
    .unwrap();
    let saved = prev_pdf::mupdf_engine::MupdfEngine
        .open(&check_path)
        .unwrap();
    let n1 = saved
        .annotations(0)
        .unwrap()
        .into_iter()
        .find(|a| a.id == "n1")
        .unwrap();
    let n2 = saved
        .annotations(1)
        .unwrap()
        .into_iter()
        .find(|a| a.id == "n2")
        .unwrap();
    assert_eq!(n1.contents, "Grade A\n");
    assert_eq!(n2.contents, "+Grade B");
}
