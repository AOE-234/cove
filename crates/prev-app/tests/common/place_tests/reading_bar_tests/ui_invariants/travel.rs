//! Scroll-widget link history, Markdown reflow anchoring, rename-with-history,
//! leave-save prompt, and Command-click/pan modifier state.
use super::*;

#[track_caller]
fn check_position(app: &mut App, expected: f32) {
    let y = app.offset().y;
    assert!(
        (y - expected).abs() < 0.7,
        "expected {expected}, rendered {y}"
    );
}

fn step_history(app: &mut App, action: Action, expected: f32) {
    app.shortcut(action);
    finish(app);
    // Cross-file Back/Forward loads the target Markdown file asynchronously
    // before restoring its scroll offset; wait for that load under CPU contention.
    let started = Instant::now();
    while (app.offset().y - expected).abs() >= 0.7 && started.elapsed() < Duration::from_secs(10) {
        finish(app);
    }
    check_position(app, expected);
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

fn md_path(app: &mut App, doc: DocId) -> PathBuf {
    app.prev.markdown_mut(doc).unwrap().path().to_owned()
}

fn reflow_notebook() -> App {
    let mut app = App::open_with(
        "Watershed.md",
        |path| {
            let lines: String = (1..=22)
                .map(|i| {
                    format!("Entry {i} — Water from the snowfields crosses the valley floor.\n\n")
                })
                .collect();
            let text = [
                "Introduction",
                "Overview",
                "Method",
                "Evidence",
                "Observations",
                "Measurements",
            ]
            .map(|h| format!("## {h}\n\n{lines}"))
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

fn expect_observations(app: &mut App) {
    let mut control = reflow_notebook();
    enlarge(&mut control);
    visit(&mut control, "#observations");
    let (expected, seen) = (control.offset().y, app.offset().y);
    assert!(
        expected > 4000. && (expected - seen).abs() < 20.,
        "Observations at {expected}, landed at {seen}"
    );
    let doc = app.doc();
    let recorded = app.prev.markdown_mut(doc).unwrap().scroll_place();
    assert!(
        (recorded - seen).abs() < 0.7,
        "reader and visible passage disagree"
    );
}

fn markdown_modifiers(app: &mut App, changes: &[iced::keyboard::Modifiers]) {
    let events: Vec<_> = changes
        .iter()
        .map(|&mods| Event::Keyboard(iced::keyboard::Event::ModifiersChanged(mods)))
        .collect();
    let mut messages = app.pass(&events);
    messages.extend(changes.iter().map(|&mods| Message::Modifiers(app.id, mods)));
    app.deliver(messages);
    finish(app);
}

#[test]
fn ui_invariant_pdf_and_markdown_link_history_first_click_and_fullscreen() {
    load_ui_fonts();

    // 1. PDF link history retraces previous lines, then Back button reaches top.
    let mut pdf = fixture(1050.);
    pdf.wheel(-217.);
    let start = pdf.offset().y;
    assert!(start > 100.);
    for (index, y) in [(4, 200.), (7, 135.)] {
        pdf.tell_pdf(PdfMessage::FollowLink(prev_pdf::engine::LinkTarget::Page {
            index,
            point: Some(Point::new(0., y)),
        }));
        finish(&mut pdf);
        assert_eq!(pdf.viewer().current, index);
    }
    let end = pdf.offset().y;
    pdf.shortcut(Action::Back);
    let middle = pdf.offset().y;
    assert!(pdf.viewer().current == 4 && end > middle && middle > start);
    pdf.shortcut(Action::Back);
    check_position(&mut pdf, start);
    toolbar_click(&mut pdf, iced::Point::new(142., 27.));
    check_position(&mut pdf, 0.);
    for expected in [start, middle, end] {
        pdf.shortcut(Action::Forward);
        check_position(&mut pdf, expected);
    }

    // 2. Markdown heading links retrace, ignore self/missing links, and branch cleanly.
    let mut places = App::open_with(
        "Places.md",
        |path| {
            let lines: String = (1..=22)
                .map(|i| format!("Notebook entry number {i}.\n\n"))
                .collect();
            let doc = ["First", "Middle", "Last"]
                .map(|s| format!("# {s}\n\n{lines}"))
                .join("\n\n");
            std::fs::write(path, doc).unwrap();
        },
        held,
    );
    places.frame(TITLE_BAR, Size::new(960., 590.), false);
    finish(&mut places);
    places.wheel(-190.);
    finish(&mut places);
    let start = places.offset().y;
    assert!(start > 100.);
    visit(&mut places, "#middle");
    let middle = places.offset().y;
    visit(&mut places, "#last");
    let end = places.offset().y;
    assert!(end > middle && middle > start);
    step_history(&mut places, Action::Back, middle);
    visit(&mut places, "#middle");
    visit(&mut places, "#missing");
    step_history(&mut places, Action::Forward, end);
    for y in [middle, start, 0.] {
        step_history(&mut places, Action::Back, y);
    }
    step_history(&mut places, Action::Forward, start);
    visit(&mut places, "#first");
    check_position(&mut places, 4.);
    step_history(&mut places, Action::Forward, 4.);

    // 3. First click survives link hint appearing in batched move+press.
    let mut click_md = App::open_with(
        "Reading.md",
        |path| {
            let lines = "Water from the snowfields crosses the valley floor.\n\n".repeat(40);
            std::fs::write(path, format!("# Watershed\n\n[Go to observations](#observations)\n\n{lines}## Observations\n\n{lines}")).unwrap();
        },
        held,
    );
    click_md.frame(TITLE_BAR, Size::new(900., 700.), false);
    finish(&mut click_md);
    let pos = (90..220)
        .step_by(3)
        .find_map(|y| {
            let p = iced::Point::new(160., y as f32);
            click_md.pointer = mouse::Cursor::Available(p);
            click_md
                .pass(&[Event::Mouse(mouse::Event::CursorMoved { position: p })])
                .iter()
                .any(|m| matches!(m, Message::Markdown(_, M::LinkHovered(_, Some(_)))))
                .then_some(p)
        })
        .expect("link in first paragraph");
    move_pointer(&mut click_md, iced::Point::new(142., 362.));
    click_md.pointer = mouse::Cursor::Available(pos);
    let down = click_md.pass(&[
        Event::Mouse(mouse::Event::CursorMoved { position: pos }),
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
    ]);
    assert!(down.iter().any(
        |m| matches!(m, Message::Markdown(_, M::LinkHovered(_, Some(l))) if l == "#observations")
    ));
    click_md.deliver(down);
    click_md.settle(vec![]);
    let up = click_md.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    assert_eq!(
        up.iter()
            .filter(
                |m| matches!(m, Message::Markdown(_, M::LinkClicked(l)) if l == "#observations")
            )
            .count(),
        1
    );
    finish(&mut click_md);
    assert!(click_md.offset().y > 700.);
    step_history(&mut click_md, Action::Back, 0.);

    // 4. Link destinations survive entering and leaving full screen.
    let mut fs = App::open_with(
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
    let (small, large) = (Size::new(900., 700.), Size::new(1920., 1080.));
    fs.frame(TITLE_BAR, small, false);
    finish(&mut fs);
    fs.wheel(-165.);
    finish(&mut fs);
    let from = fs.offset().y;
    assert!(from > 100.);
    visit(&mut fs, "#field-notes");
    let there = fs.offset().y;
    assert!(there > 1_200.);
    fs.frame(0., large, true);
    finish(&mut fs);
    check_position(&mut fs, there);
    step_history(&mut fs, Action::Back, from);
    fs.frame(TITLE_BAR, small, false);
    finish(&mut fs);
    check_position(&mut fs, from);
    step_history(&mut fs, Action::Forward, there);
}

#[test]
fn ui_invariant_markdown_reflow_changed_file_file_links_and_pending_back() {
    load_ui_fonts();

    // 1. Back after larger type re-anchors to passage (same file & from linked file).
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
    step_history(&mut app, Action::Forward, enlarged_end);
    app.shortcut(Action::Back);
    finish(&mut app);
    step_history(&mut app, Action::Back, 0.);

    let mut app = reflow_notebook();
    let doc = app.doc();
    visit(&mut app, "#observations");
    visit(&mut app, "Linked.md");
    assert!(md_path(&mut app, doc).ends_with("Linked.md"));
    enlarge(&mut app);
    app.shortcut(Action::Back);
    finish(&mut app);
    assert!(md_path(&mut app, doc).ends_with("Watershed.md"));
    expect_observations(&mut app);

    // 2. Back to externally replaced file falls back to old offset without clobbering disk.
    let mut app = reflow_notebook();
    let doc = app.doc();
    visit(&mut app, "#observations");
    let old_y = app.offset().y;
    visit(&mut app, "Linked.md");
    let replacement = "# Other notes\n\n".to_owned() + &"A new paragraph.\n\n".repeat(185);
    let original = app._dir.path().join("Watershed.md");
    let incoming = app._dir.path().join("Incoming.md");
    std::fs::write(&incoming, &replacement).unwrap();
    std::fs::rename(incoming, &original).unwrap();
    enlarge(&mut app);
    step_history(&mut app, Action::Back, old_y);
    assert_eq!(md_path(&mut app, doc), original.canonicalize().unwrap());
    assert_eq!(std::fs::read_to_string(original).unwrap(), replacement);

    // 3. Explicit same-file and cross-file named section links.
    let mut control = reflow_notebook();
    visit(&mut control, "#observations");
    let obs_y = control.offset().y;
    for same in [true, false] {
        let mut app = reflow_notebook();
        let file = if same { "Watershed.md" } else { "Index.md" };
        let linked_path = app._dir.path().join(file);
        if !same {
            std::fs::copy(app._dir.path().join("Watershed.md"), &linked_path).unwrap();
        }
        visit(&mut app, "#method");
        let from = app.offset().y;
        visit(&mut app, &format!("{file}#observations"));
        let target = app.offset().y;
        assert!(obs_y > from + 500. && (target - obs_y).abs() < 0.7);
        let id = app.doc();
        assert_eq!(md_path(&mut app, id), linked_path);
        step_history(&mut app, Action::Back, from);
        assert!(md_path(&mut app, id).ends_with("Watershed.md"));
        step_history(&mut app, Action::Forward, target);
        assert_eq!(md_path(&mut app, id), linked_path);
        app.shortcut(Action::Back);
        finish(&mut app);
        step_history(&mut app, Action::Back, 0.);
    }

    // 4. Missing link fragment preserves forward stop.
    let mut app = reflow_notebook();
    visit(&mut app, "#method");
    let from = app.offset().y;
    visit(&mut app, "#observations");
    let to = app.offset().y;
    app.shortcut(Action::Back);
    finish(&mut app);
    visit(&mut app, "Watershed.md#no-such-section");
    check_position(&mut app, from);
    step_history(&mut app, Action::Forward, to);
    visit(&mut app, "Linked.md#no-such-section");
    check_position(&mut app, 0.);
    step_history(&mut app, Action::Back, to);

    // 5. Back before slow linked-file load finishes keeps Forward destination.
    let mut app = reflow_notebook();
    let id = app.doc();
    let original = app._dir.path().join("Watershed.md");
    let linked = app._dir.path().join("Index.md");
    std::fs::copy(&original, &linked).unwrap();
    visit(&mut app, "#method");
    let from = app.offset().y;
    let pending = app.prev.update(Message::Markdown(
        id,
        M::LinkClicked("Index.md#observations".into()),
    ));
    assert_eq!(md_path(&mut app, id), linked);
    app.deliver(vec![Message::Markdown(id, M::Back)]);
    finish(&mut app);
    app.absorb(pending);
    finish(&mut app);
    assert_eq!(md_path(&mut app, id), original);
    check_position(&mut app, from);
    step_history(&mut app, Action::Forward, obs_y);
    assert_eq!(md_path(&mut app, id), linked);
}

#[test]
fn ui_invariant_renamed_markdown_and_late_rename_reply_keep_history() {
    use iced::futures::{StreamExt, executor::block_on};
    load_ui_fonts();

    // 1. Renamed markdown keeps Back/Forward on the renamed file even if old path is replaced.
    let mut app = reflow_notebook();
    let doc = app.doc();
    let old = md_path(&mut app, doc);
    let renamed = old.with_file_name("Survey.md");
    visit(&mut app, "#observations");
    let observed = app.offset().y;
    visit(&mut app, "#measurements");
    let measured = app.offset().y;
    step_history(&mut app, Action::Back, observed);
    app.deliver(vec![
        Message::Markdown(doc, M::Name(true)),
        Message::Markdown(doc, M::RenameInput("Survey.md".into())),
        Message::Markdown(doc, M::Rename),
    ]);
    let start = Instant::now();
    while md_path(&mut app, doc) != renamed {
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
        step_history(&mut app, action, y);
        assert_eq!(md_path(&mut app, doc), renamed);
    }
    assert_eq!(std::fs::read(renamed).unwrap(), original);
    assert_eq!(
        std::fs::read_to_string(old).unwrap(),
        "# A different submission\n"
    );

    // 2. Late rename reply after navigating away updates the Back history entry.
    let mut app = reflow_notebook();
    visit(&mut app, "#observations");
    let old_y = app.offset().y;
    let doc = app.doc();
    let path = md_path(&mut app, doc);
    let (revised, linked) = (
        path.with_file_name("Survey.md"),
        path.with_file_name("Linked.md"),
    );
    app.deliver(vec![
        Message::Markdown(doc, M::Name(true)),
        Message::Markdown(doc, M::RenameInput("Survey.md".into())),
    ]);
    let rename = app.prev.update(Message::Markdown(doc, M::Rename));
    visit(&mut app, "Linked.md");
    assert_eq!(md_path(&mut app, doc), linked);
    let mut replies = iced_runtime::task::into_stream(rename).unwrap();
    while let Some(action) = block_on(replies.next()) {
        if let iced_runtime::Action::Output(reply @ Message::Markdown(_, M::Renamed(..))) = action {
            app.deliver(vec![reply]);
            break;
        }
    }
    assert!(revised.is_file() && md_path(&mut app, doc) == linked);
    step_history(&mut app, Action::Back, old_y);
    assert_eq!(md_path(&mut app, doc), revised);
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
        assert_eq!(md_path(&mut app, id), original);
        assert_eq!(std::fs::read_to_string(&original).unwrap(), before);
        app.deliver(vec![Message::Markdown(id, M::LeaveDecision(choice))]);
        finish(&mut app);
        // The link opens only after the save has finished writing; a quiet
        // moment under load can come first.
        let started = std::time::Instant::now();
        while choice == LeaveChoice::Save
            && (md_path(&mut app, id) != copy || app.prev.markdown_mut(id).unwrap().is_saving())
        {
            assert!(started.elapsed().as_secs() < 30, "the save never finished");
            finish(&mut app);
        }
        if choice == LeaveChoice::Cancel {
            assert!(
                app.prev.markdown_mut(id).unwrap().has_unsaved_edits()
                    && md_path(&mut app, id) == original
            );
        }
    }
    assert_eq!(
        std::fs::read_to_string(&original).unwrap().trim_end(),
        format!("A{before}").trim_end()
    );
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), before);
    assert_eq!(md_path(&mut app, id), copy);
    let mut control = reflow_notebook();
    visit(&mut control, "#observations");
    check_position(&mut app, control.offset().y);
}

#[test]
fn ui_invariant_markdown_command_panning_and_click_modifiers() {
    use iced::keyboard::Modifiers as Keys;
    let mut app = reflow_notebook();
    let id = app.doc();

    // Plain link after batched Command press+release stays in same tab.
    markdown_modifiers(&mut app, &[Keys::COMMAND, Keys::empty()]);
    visit(&mut app, "Linked.md");
    assert!(app.doc() == id && md_path(&mut app, id).ends_with("Linked.md"));
    app.shortcut(Action::Back);
    finish(&mut app);
    assert!(md_path(&mut app, id).ends_with("Watershed.md"));

    // Command panning ends on Shift replacement, tab leave, and macOS window unfocus.
    markdown_modifiers(&mut app, &[Keys::COMMAND]);
    assert!(app.prev.markdown_mut(id).unwrap().is_command_panning());
    markdown_modifiers(&mut app, &[Keys::SHIFT]);
    assert!(!app.prev.markdown_mut(id).unwrap().is_command_panning());

    markdown_modifiers(&mut app, &[Keys::COMMAND]);
    assert!(app.prev.markdown_mut(id).unwrap().is_command_panning());
    let task = app.prev.settle_leaving(id);
    app.absorb(task);
    finish(&mut app);
    assert!(!app.prev.markdown_mut(id).unwrap().is_command_panning());

    {
        markdown_modifiers(&mut app, &[Keys::COMMAND]);
        assert!(app.prev.markdown_mut(id).unwrap().is_command_panning());
        app.deliver(vec![Message::WindowUnfocused(app.id)]);
        finish(&mut app);
        assert!(!app.prev.markdown_mut(id).unwrap().is_command_panning());
    }

    // Extra Alt/Ctrl modifiers suppress command-panning; plain Command+click opens new tab.
    for extra in [Keys::ALT, Keys::CTRL] {
        markdown_modifiers(&mut app, &[Keys::COMMAND | extra]);
        assert!(!app.prev.markdown_mut(id).unwrap().is_command_panning());
    }
    markdown_modifiers(&mut app, &[Keys::COMMAND]);
    assert!(app.prev.markdown_mut(id).unwrap().is_command_panning());
    visit(&mut app, "Linked.md");
    let target = app.doc();
    assert!(target != id && md_path(&mut app, target).ends_with("Linked.md"));
    let orig = app.prev.markdown_mut(id).unwrap();
    assert!(orig.path().ends_with("Watershed.md") && !orig.is_command_panning());
}
