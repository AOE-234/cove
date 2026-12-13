//! Exercise actual scroll widgets. The history stack alone cannot show
//! whether a saved destination came back into view.
use super::*;

#[track_caller]
fn check_position(app: &mut App, expected: f32) {
    let y = app.offset().y;
    assert!(
        (y - expected).abs() < 0.7,
        "expected {expected}, rendered {y}"
    );
}

#[test]
fn ui_invariant_pdf_link_history_returns_to_the_previous_lines_then_the_beginning() {
    let mut app = fixture(1050.);
    app.wheel(-217.);
    let start = app.offset().y;
    assert!(start > 100.);
    for (index, y) in [(4, 200.), (7, 135.)] {
        app.tell_pdf(PdfMessage::FollowLink(prev_pdf::engine::LinkTarget::Page {
            index,
            point: Some(Point::new(0., y)),
        }));
        finish(&mut app);
        assert_eq!(app.pdf().viewer().unwrap().current, index);
    }
    let end = app.offset().y;
    app.shortcut(Action::Back);
    let middle = app.offset().y;
    assert_eq!(app.pdf().viewer().unwrap().current, 4);
    assert!(end > middle && middle > start);
    app.shortcut(Action::Back);
    check_position(&mut app, start);
    toolbar_click(&mut app, iced::Point::new(142., 27.));
    check_position(&mut app, 0.);
    for expected in [start, middle, end] {
        app.shortcut(Action::Forward);
        check_position(&mut app, expected);
    }
}

#[test]
fn ui_invariant_markdown_links_retrace_the_measured_location_and_allow_a_new_branch() {
    load_ui_fonts();
    let mut app = App::open_with(
        "Places.md",
        |path| {
            let lines = (1..=22)
                .map(|i| format!("Notebook entry number {i}.\n\n"))
                .collect::<String>();
            let doc = ["First", "Middle", "Last"]
                .map(|s| format!("# {s}\n\n{lines}"))
                .join("\n\n");
            std::fs::write(path, doc).unwrap();
        },
        held,
    );
    app.frame(TITLE_BAR, Size::new(960., 590.), false);
    finish(&mut app);
    let link = |app: &mut App, hash: &str| {
        let id = app.doc();
        app.deliver(vec![Message::Markdown(id, M::LinkClicked(hash.into()))]);
        finish(app);
    };
    app.wheel(-190.);
    finish(&mut app);
    let start = app.offset().y;
    assert!(start > 100., "the test must begin below the title");
    link(&mut app, "#middle");
    let middle = app.offset().y;
    link(&mut app, "#last");
    let end = app.offset().y;
    assert!(
        end > middle && middle > start,
        "destinations {start}, {middle}, {end}"
    );
    app.shortcut(Action::Back);
    finish(&mut app);
    check_position(&mut app, middle);
    // Re-clicking our own heading and a missing destination change nothing.
    link(&mut app, "#middle");
    link(&mut app, "#missing");
    app.shortcut(Action::Forward);
    finish(&mut app);
    check_position(&mut app, end);
    for expected in [middle, start, 0.] {
        app.shortcut(Action::Back);
        finish(&mut app);
        check_position(&mut app, expected);
    }
    app.shortcut(Action::Forward);
    finish(&mut app);
    check_position(&mut app, start);
    link(&mut app, "#first");
    // A heading link keeps 24 pt of breathing room. The first heading is
    // at 28 pt, while Back without a prior stop reaches exactly 0 above.
    check_position(&mut app, 4.);
    app.shortcut(Action::Forward);
    finish(&mut app);
    check_position(&mut app, 4.);
}

#[test]
fn ui_invariant_markdown_first_click_survives_the_link_hint_appearing() {
    load_ui_fonts();
    let mut app = App::open_with(
        "Reading.md",
        |path| {
            let lines = "Water from the snowfields crosses the valley floor.\n\n".repeat(40);
            std::fs::write(
                path,
                format!("# Watershed\n\n[Go to observations](#observations)\n\n{lines}## Observations\n\n{lines}"),
            )
            .unwrap();
        },
        held,
    );
    app.frame(TITLE_BAR, Size::new(900., 700.), false);
    finish(&mut app);
    // Locate the actual interaction area without depending on a particular font.
    let position = (90..220)
        .step_by(3)
        .find_map(|y| {
            let position = iced::Point::new(160., y as f32);
            app.pointer = mouse::Cursor::Available(position);
            app.pass(&[Event::Mouse(mouse::Event::CursorMoved { position })])
                .iter()
                .any(|m| matches!(m, Message::Markdown(_, M::LinkHovered(_, Some(_)))))
                .then_some(position)
        })
        .expect("link in the first paragraph");
    let away = iced::Point::new(142., 362.);
    app.pointer = mouse::Cursor::Available(away);
    app.mouse(mouse::Event::CursorMoved { position: away });
    // macOS can batch the final movement and press before the next redraw.
    app.pointer = mouse::Cursor::Available(position);
    let down = app.pass(&[
        Event::Mouse(mouse::Event::CursorMoved { position }),
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
    ]);
    assert!(down.iter().any(|message| matches!(
        message,
        Message::Markdown(_, M::LinkHovered(_, Some(link))) if link == "#observations"
    )));
    app.deliver(down);
    app.settle(vec![]);
    let up = app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    assert_eq!(
        up.iter()
            .filter(|message| matches!(
                message,
                Message::Markdown(_, M::LinkClicked(link)) if link == "#observations"
            ))
            .count(),
        1,
        "the first click was lost: {up:?}"
    );
    finish(&mut app);
    assert!(app.offset().y > 700.);
    app.shortcut(Action::Back);
    finish(&mut app);
    check_position(&mut app, 0.);
}

#[test]
fn ui_invariant_markdown_link_destinations_survive_full_screen_and_back() {
    load_ui_fonts();
    let mut app = App::open_with(
        "Watershed.md",
        |path| {
            let lines = "Water from the snowfields crosses the valley.\n\n".repeat(52);
            std::fs::write(
                path,
                format!("# Map\n\n[Field notes](#field-notes)\n\n{lines}## Field notes\n\n{lines}"),
            )
            .unwrap();
        },
        held,
    );
    let small = Size::new(900., 700.);
    let large = Size::new(1920., 1080.);
    app.frame(TITLE_BAR, small, false);
    finish(&mut app);
    app.wheel(-165.);
    finish(&mut app);
    let from = app.offset().y;
    assert!(from > 100.);
    app.deliver(vec![Message::Markdown(
        app.doc(),
        M::LinkClicked("#field-notes".into()),
    )]);
    finish(&mut app);
    let there = app.offset().y;
    assert!(there > 1_200.);
    app.frame(0., large, true);
    finish(&mut app);
    check_position(&mut app, there);
    app.shortcut(Action::Back);
    finish(&mut app);
    check_position(&mut app, from);
    app.frame(TITLE_BAR, small, false);
    finish(&mut app);
    check_position(&mut app, from);
    app.shortcut(Action::Forward);
    finish(&mut app);
    check_position(&mut app, there);
}

fn reflow_notebook() -> App {
    let mut app = App::open_with(
        "Watershed.md",
        |path| {
            let lines = (1..=22)
                .map(|i| {
                    format!("Entry {i} — Water from the snowfields crosses the valley floor.\n\n")
                })
                .collect::<String>();
            let text = [
                "Introduction",
                "Overview",
                "Method",
                "Evidence",
                "Observations",
                "Measurements",
            ]
            .map(|heading| format!("## {heading}\n\n{lines}"))
            .join("\n");
            std::fs::write(path, text).unwrap();
            std::fs::write(
                path.with_file_name("Linked.md"),
                "# Another page\n\nSee the chart.",
            )
            .unwrap();
        },
        held,
    );
    app.frame(TITLE_BAR, Size::new(900., 700.), false);
    finish(&mut app);
    app
}

fn visit(app: &mut App, link: &str) {
    app.deliver(vec![Message::Markdown(
        app.doc(),
        M::LinkClicked(link.into()),
    )]);
    finish(app);
}

fn enlarge(app: &mut App) {
    for _ in 0..3 {
        app.shortcut(Action::ZoomIn);
        finish(app);
    }
}

fn expect_observations(app: &mut App) {
    let mut control = reflow_notebook();
    enlarge(&mut control);
    visit(&mut control, "#observations");
    let expected = control.offset().y;
    let seen = app.offset().y;
    // Compare to a fresh heading jump at this size. Allow the breathing
    // room above the heading to scale by less than one line.
    assert!(
        (expected - seen).abs() < 20.,
        "Observations is at {expected}, landed at {seen}"
    );
    assert!(expected > 4000., "reference must have reached Observations");
    let doc = app.doc();
    let recorded = app.prev.markdown_mut(doc).unwrap().scroll_place();
    assert!(
        (recorded - seen).abs() < 0.7,
        "reader and visible passage disagree"
    );
}

#[test]
fn ui_invariant_back_after_larger_type_returns_to_the_passage_followed() {
    load_ui_fonts();
    let mut app = reflow_notebook();
    visit(&mut app, "#observations");
    let start = app.offset().y;
    visit(&mut app, "#measurements");
    assert!(app.offset().y > start + 500.);
    enlarge(&mut app);
    let enlarged_end = app.offset().y;
    app.shortcut(Action::Back);
    finish(&mut app);
    expect_observations(&mut app);
    app.shortcut(Action::Forward);
    finish(&mut app);
    check_position(&mut app, enlarged_end);
    app.shortcut(Action::Back);
    finish(&mut app);
    app.shortcut(Action::Back);
    finish(&mut app);
    check_position(&mut app, 0.);
}

#[test]
fn ui_invariant_back_from_a_linked_file_after_larger_type_returns_to_the_passage() {
    load_ui_fonts();
    let mut app = reflow_notebook();
    visit(&mut app, "#observations");
    visit(&mut app, "Linked.md");
    let doc = app.doc();
    assert!(
        app.prev
            .markdown_mut(doc)
            .unwrap()
            .path()
            .ends_with("Linked.md")
    );
    enlarge(&mut app);
    app.shortcut(Action::Back);
    finish(&mut app);
    assert!(
        app.prev
            .markdown_mut(doc)
            .unwrap()
            .path()
            .ends_with("Watershed.md")
    );
    expect_observations(&mut app);
}

#[test]
fn ui_invariant_back_to_changed_markdown_does_not_anchor_in_an_unrelated_paragraph() {
    load_ui_fonts();
    let mut app = reflow_notebook();
    visit(&mut app, "#observations");
    let old_y = app.offset().y;
    visit(&mut app, "Linked.md");
    let replacement = "# Other notes\n\n".to_owned() + &"A new paragraph.\n\n".repeat(185);
    let original = app._dir.path().join("Watershed.md");
    let new_file = app._dir.path().join("Incoming.md");
    std::fs::write(&new_file, &replacement).unwrap();
    std::fs::rename(new_file, &original).unwrap();
    enlarge(&mut app);
    app.shortcut(Action::Back);
    finish(&mut app);
    check_position(&mut app, old_y);
    let doc = app.doc();
    assert_eq!(
        app.prev.markdown_mut(doc).unwrap().path(),
        original.canonicalize().unwrap()
    );
    assert_eq!(std::fs::read_to_string(original).unwrap(), replacement);
}

#[cfg(target_os = "macos")]
#[test]
fn ui_invariant_renamed_markdown_keeps_back_and_forward_on_the_same_file() {
    load_ui_fonts();
    let mut app = reflow_notebook();
    let doc = app.doc();
    let old = app.prev.markdown_mut(doc).unwrap().path().to_owned();
    let renamed = old.with_file_name("Survey.md");
    visit(&mut app, "#observations");
    let observed = app.offset().y;
    visit(&mut app, "#measurements");
    let measured = app.offset().y;
    app.shortcut(Action::Back);
    finish(&mut app);
    check_position(&mut app, observed);
    app.deliver(vec![
        Message::Markdown(doc, M::Name(true)),
        Message::Markdown(doc, M::RenameInput("Survey.md".into())),
        Message::Markdown(doc, M::Rename),
    ]);
    let start = Instant::now();
    while app.prev.markdown_mut(doc).unwrap().path() != renamed {
        assert!(start.elapsed() < Duration::from_secs(10));
        finish(&mut app);
    }
    let original = std::fs::read(&renamed).unwrap();
    std::fs::write(&old, "# A different submission\n").unwrap();
    for (action, y) in [
        (Action::Forward, measured),
        (Action::Back, observed),
        (Action::Back, 0.),
    ] {
        app.shortcut(action);
        finish(&mut app);
        assert_eq!(app.prev.markdown_mut(doc).unwrap().path(), renamed);
        check_position(&mut app, y);
    }
    assert_eq!(std::fs::read(renamed).unwrap(), original);
    assert_eq!(
        std::fs::read_to_string(old).unwrap(),
        "# A different submission\n"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn ui_invariant_late_markdown_rename_reply_preserves_the_link_destination() {
    use iced::futures::{StreamExt, executor::block_on};
    load_ui_fonts();
    let mut app = reflow_notebook();
    visit(&mut app, "#observations");
    let old_y = app.offset().y;
    let doc = app.doc();
    let path = app.prev.markdown_mut(doc).unwrap().path().to_owned();
    let revised = path.with_file_name("Survey.md");
    app.deliver(vec![
        Message::Markdown(doc, M::Name(true)),
        Message::Markdown(doc, M::RenameInput("Survey.md".into())),
    ]);
    let rename = app.prev.update(Message::Markdown(doc, M::Rename));
    // Deliver the click first. A slow file coordinator can finish after
    // the reader has already followed the link to another document.
    visit(&mut app, "Linked.md");
    let linked = path.with_file_name("Linked.md");
    assert_eq!(app.prev.markdown_mut(doc).unwrap().path(), linked);
    let mut replies = iced_runtime::task::into_stream(rename).unwrap();
    while let Some(action) = block_on(replies.next()) {
        if let iced_runtime::Action::Output(reply @ Message::Markdown(_, M::Renamed(..))) = action {
            app.deliver(vec![reply]);
            break;
        }
    }
    assert!(revised.is_file());
    assert_eq!(app.prev.markdown_mut(doc).unwrap().path(), linked);
    app.shortcut(Action::Back);
    finish(&mut app);
    assert_eq!(app.prev.markdown_mut(doc).unwrap().path(), revised);
    check_position(&mut app, old_y);
}

/// A link to the same document can spell out its file name. A link to
/// another document must use that document's geometry for the heading.
#[test]
fn ui_invariant_file_links_keep_the_named_section_as_one_back_and_forward_stop() {
    for same in [true, false] {
        let mut app = reflow_notebook();
        let file = if same { "Watershed.md" } else { "Index.md" };
        let folder = app._dir.path();
        let linked_path = folder.join(file);
        if !same {
            std::fs::copy(folder.join("Watershed.md"), &linked_path).unwrap();
        }
        visit(&mut app, "#method");
        let from = app.offset().y;
        visit(&mut app, &format!("{file}#observations"));
        let target = app.offset().y;
        let mut control = reflow_notebook();
        visit(&mut control, "#observations");
        assert!(control.offset().y > from + 500.);
        let id = app.doc();
        assert_eq!(app.prev.markdown_mut(id).unwrap().path(), linked_path);
        assert!(
            (target - control.offset().y).abs() < 0.7,
            "named link to {file} landed at {target} instead of {}",
            control.offset().y
        );
        app.shortcut(Action::Back);
        finish(&mut app);
        check_position(&mut app, from);
        assert!(
            app.prev
                .markdown_mut(id)
                .unwrap()
                .path()
                .ends_with("Watershed.md")
        );
        app.shortcut(Action::Forward);
        finish(&mut app);
        check_position(&mut app, target);
        assert_eq!(app.prev.markdown_mut(id).unwrap().path(), linked_path);
        app.shortcut(Action::Back);
        finish(&mut app);
        app.shortcut(Action::Back);
        finish(&mut app);
        check_position(&mut app, 0.);
    }
}

#[test]
fn ui_invariant_a_link_save_question_keeps_its_destination_and_the_original_grade() {
    use iced::widget::text_editor::{Action as EditAction, Edit};
    use prev::markdown::LeaveChoice;
    let mut app = reflow_notebook();
    let id = app.doc();
    let original = app._dir.path().join("Watershed.md");
    let copy = app._dir.path().join("Index.md");
    let before = std::fs::read_to_string(&original).unwrap();
    std::fs::write(&copy, &before).unwrap();
    app.deliver(vec![
        Message::Markdown(id, M::ToggleEdit),
        Message::Markdown(id, M::EditAction(EditAction::Edit(Edit::Insert('A')))),
    ]);
    app.settle(vec![]);
    for choice in [LeaveChoice::Cancel, LeaveChoice::Save] {
        visit(&mut app, "Index.md#observations");
        assert!(app.prev.markdown_mut(id).unwrap().has_unsaved_edits());
        assert_eq!(app.prev.markdown_mut(id).unwrap().path(), original);
        assert_eq!(std::fs::read_to_string(&original).unwrap(), before);
        app.deliver(vec![Message::Markdown(id, M::LeaveDecision(choice))]);
        finish(&mut app);
        if choice == LeaveChoice::Cancel {
            assert!(app.prev.markdown_mut(id).unwrap().has_unsaved_edits());
            assert_eq!(app.prev.markdown_mut(id).unwrap().path(), original);
        }
    }
    assert_eq!(
        std::fs::read_to_string(&original).unwrap().trim_end(),
        format!("A{before}").trim_end()
    );
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), before);
    assert_eq!(app.prev.markdown_mut(id).unwrap().path(), copy);
    let mut control = reflow_notebook();
    visit(&mut control, "#observations");
    check_position(&mut app, control.offset().y);
}

#[test]
fn ui_invariant_missing_link_fragment_protects_the_previous_forward_stop() {
    let mut app = reflow_notebook();
    visit(&mut app, "#method");
    let from = app.offset().y;
    visit(&mut app, "#observations");
    let to = app.offset().y;
    app.shortcut(Action::Back);
    finish(&mut app);
    visit(&mut app, "Watershed.md#no-such-section");
    check_position(&mut app, from);
    app.shortcut(Action::Forward);
    finish(&mut app);
    check_position(&mut app, to);
    visit(&mut app, "Linked.md#no-such-section");
    check_position(&mut app, 0.);
    app.shortcut(Action::Back);
    finish(&mut app);
    check_position(&mut app, to);
}

#[test]
fn ui_invariant_back_before_a_link_finishes_keeps_the_forward_destination() {
    let mut app = reflow_notebook();
    let id = app.doc();
    let folder = app._dir.path();
    let original = folder.join("Watershed.md");
    let linked = folder.join("Index.md");
    std::fs::copy(&original, &linked).unwrap();
    visit(&mut app, "#method");
    let from = app.offset().y;

    // Hold the load reply, just as if the linked note were on a slow drive.
    let pending = app.prev.update(Message::Markdown(
        id,
        M::LinkClicked("Index.md#observations".into()),
    ));
    assert_eq!(app.prev.markdown_mut(id).unwrap().path(), linked);
    app.deliver(vec![Message::Markdown(id, M::Back)]);
    finish(&mut app);
    app.absorb(pending);
    finish(&mut app);
    assert_eq!(app.prev.markdown_mut(id).unwrap().path(), original);
    check_position(&mut app, from);
    app.shortcut(Action::Forward);
    finish(&mut app);
    let mut control = reflow_notebook();
    visit(&mut control, "#observations");
    assert_eq!(app.prev.markdown_mut(id).unwrap().path(), linked);
    check_position(&mut app, control.offset().y);
}

fn markdown_modifiers(app: &mut App, changes: &[iced::keyboard::Modifiers]) {
    let events = changes
        .iter()
        .map(|&mods| Event::Keyboard(iced::keyboard::Event::ModifiersChanged(mods)))
        .collect::<Vec<_>>();
    // A real batch reaches the rendered widgets and the window's event
    // subscription. pass() by itself only drives the widgets.
    let mut messages = app.pass(&events);
    messages.extend(changes.iter().map(|&mods| Message::Modifiers(app.id, mods)));
    app.deliver(messages);
    finish(app);
}

#[test]
fn ui_invariant_plain_link_after_a_batched_shortcut_stays_in_the_same_tab() {
    use iced::keyboard::Modifiers as Keys;
    let mut app = reflow_notebook();
    let id = app.doc();
    markdown_modifiers(&mut app, &[Keys::COMMAND, Keys::empty()]);
    visit(&mut app, "Linked.md");
    assert_eq!(app.doc(), id, "the Command key was already released");
    assert!(
        app.prev
            .markdown_mut(id)
            .unwrap()
            .path()
            .ends_with("Linked.md")
    );
    app.shortcut(Action::Back);
    finish(&mut app);
    assert!(
        app.prev
            .markdown_mut(id)
            .unwrap()
            .path()
            .ends_with("Watershed.md")
    );
}

#[test]
fn ui_invariant_markdown_releases_pan_when_shift_and_command_change_together() {
    use iced::keyboard::Modifiers as Keys;
    let mut app = reflow_notebook();
    let id = app.doc();
    markdown_modifiers(&mut app, &[Keys::COMMAND]);
    assert!(app.prev.markdown_mut(id).unwrap().is_command_panning());
    markdown_modifiers(&mut app, &[Keys::SHIFT]);
    assert!(!app.prev.markdown_mut(id).unwrap().is_command_panning());
}

#[test]
fn ui_invariant_markdown_leaving_the_tab_ends_command_panning() {
    let mut app = reflow_notebook();
    let id = app.doc();
    markdown_modifiers(&mut app, &[iced::keyboard::Modifiers::COMMAND]);
    assert!(app.prev.markdown_mut(id).unwrap().is_command_panning());
    let task = app.prev.settle_leaving(id);
    app.absorb(task);
    finish(&mut app);
    assert!(!app.prev.markdown_mut(id).unwrap().is_command_panning());
}

#[cfg(target_os = "macos")]
#[test]
fn ui_invariant_markdown_releases_command_on_window_deactivation() {
    let mut app = reflow_notebook();
    let id = app.doc();
    markdown_modifiers(&mut app, &[iced::keyboard::Modifiers::COMMAND]);
    assert!(app.prev.markdown_mut(id).unwrap().is_command_panning());
    app.deliver(vec![Message::WindowUnfocused(app.id)]);
    finish(&mut app);
    assert!(!app.prev.markdown_mut(id).unwrap().is_command_panning());
}

#[test]
fn ui_invariant_markdown_real_command_click_keeps_the_source_note_open() {
    use iced::keyboard::Modifiers as Keys;
    let mut app = reflow_notebook();
    let origin = app.doc();
    for extra in [Keys::ALT, Keys::CTRL] {
        markdown_modifiers(&mut app, &[Keys::COMMAND | extra]);
        assert!(!app.prev.markdown_mut(origin).unwrap().is_command_panning());
    }
    markdown_modifiers(&mut app, &[Keys::COMMAND]);
    assert!(app.prev.markdown_mut(origin).unwrap().is_command_panning());
    visit(&mut app, "Linked.md");
    let target = app.doc();
    assert_ne!(target, origin);
    assert!(
        app.prev
            .markdown_mut(target)
            .unwrap()
            .path()
            .ends_with("Linked.md")
    );
    let original = app.prev.markdown_mut(origin).unwrap();
    assert!(original.path().ends_with("Watershed.md"));
    assert!(!original.is_command_panning());
}
