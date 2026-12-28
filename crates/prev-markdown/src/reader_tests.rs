use super::output::{fitting_scale, picture_renderer};
use super::*;
use iced::keyboard::{Key, Modifiers};

fn open_md(name: &str, source: &str) -> (tempfile::TempDir, PathBuf, MarkdownWindow) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    std::fs::write(&path, source).unwrap();
    let (mut window, _) = MarkdownWindow::open(path.clone());
    let _ = window.update(Message::Loaded(Ok((
        source.to_owned(),
        file_signature(&path).unwrap(),
    ))));
    (dir, path, window)
}

fn typed(text: &str) -> edit::Buffer {
    edit::Buffer::holding(&Arc::new(text.to_owned()))
}

#[test]
fn repeated_find_keeps_counts_and_results_after_query_and_document_changes() {
    let (_dir, path, mut window) = open_md("notes.md", "Tea\n\nCafé and **cafe**\n\n# Tea\n");
    window.results.open = true;
    let check = |window: &MarkdownWindow, query, count| {
        for _ in 0..3 {
            let _ = window.rendered(&Theme::Light, query, &window.found, 800.);
            assert_eq!(window.found.get(), count);
            assert_eq!(window.results.lines.borrow().len(), count);
        }
    };
    check(&window, "cafe", 2);
    check(&window, "tea", 2);
    std::fs::write(&path, "Coffee\n\nTea\n").unwrap();
    let _ = window.update(Message::Loaded(Ok(read_revision(&path).unwrap())));
    check(&window, "tea", 1);
}

#[test]
fn the_reader_draws_every_word() {
    let source = "One\n\n    indented\n\n\ttabbed\n\n<div>\nMy <b>tagged</b>\n</div>\n\n\
        before ![graph](missing.png) after\n\n| a |\n|---|\n| upper<br>lower ![b](c.png) |\n\n\
        - item\n\n      nested\n\n    last\n";
    let (_dir, _, window) = open_md("words.md", source);
    for word in [
        "indented",
        "tabbed",
        "My tagged",
        "before",
        "after",
        "upper lower",
        "item",
        "nested",
        "last",
    ] {
        let _ = window.rendered(&Theme::Light, word, &window.found, 800.);
        assert_eq!(window.found.get(), 1, "{word}");
    }

    // A long indented line wraps, so its end is on the page and on paper.
    let height = |source: &str| {
        let (_dir, _, window) = open_md("long.md", source);
        *window.theme.borrow_mut() = Some(Theme::Light);
        window.picture_layout().unwrap().bounds.height
    };
    let long = "word ".repeat(100);
    assert!(height(&format!("    {long}")) > height("    word") * 2.);
}

#[test]
fn stale_jobs_external_conflict_share_staleness_and_mid_save_leave() {
    use iced::futures::{StreamExt, executor::block_on};

    // 1. Returning to the same path rejects prior file, image, and math jobs.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.md");
    std::fs::write(&path, "first").unwrap();
    let (mut window, _) = MarkdownWindow::open(path.clone());
    let stale = read_revision(&path).unwrap();
    let _ = window.switch_file(dir.path().join("other.md"), ReadingPlace::Link(None));
    let _ = window.switch_file(path.clone(), ReadingPlace::Link(None));
    let _ = window.update(Message::FileLoaded(0, path.clone(), Ok(stale)));
    let picture = Picture::new(
        pictures::Source::Raster(Arc::new(Vec::new()), prev_image::ImageFormat::Png),
        prev_image::decode::Frame {
            width: 2,
            height: 1,
            pixels: vec![0; 8],
            delay: Duration::ZERO,
        },
        2.,
    );
    let _ = window.update(Message::ImageLoaded(0, "diagram.png".into(), Some(picture)));
    let _ = window.update(Message::RichReady(
        0,
        rich::RichKey::math("x", false, 16),
        rich::RichOutput::Failed("old".into()),
    ));
    assert!(window.source.is_empty() && window.images.is_empty() && window.rich.is_empty());
    let generation = window.load_generation;
    let _ = window.update(Message::FileChanged);
    let _ = window.update(Message::FileLoaded(
        generation,
        path.clone(),
        Ok(read_revision(&path).unwrap()),
    ));
    assert!(window.source.is_empty());
    let _ = window.update(Message::FileLoaded(
        window.load_generation,
        path.clone(),
        Ok(read_revision(&path).unwrap()),
    ));
    assert_eq!(window.source.as_str(), "first");

    // 2. Load reply keeps the read revision even after an identical replacement.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.md");
    std::fs::write(&path, "original").unwrap();
    let (mut window, _) = MarkdownWindow::open(path.clone());
    let loaded = block_on(read(path.clone())).unwrap().unwrap();
    let expected = loaded.1.clone();
    prev_store::atomic::write(&path, b"original").unwrap();
    let _ = window.update(Message::FileLoaded(
        window.load_generation,
        path.clone(),
        Ok(loaded),
    ));
    assert_eq!(window.edit.disk_identity.as_ref(), Some(&expected));
    assert!(matches!(
        edit::atomic_save_markdown(
            &path,
            "changed",
            window.edit.disk_identity.as_ref(),
            "original"
        ),
        edit::SaveOutcome::ExternalConflict
    ));
    assert_eq!(std::fs::read(&path).unwrap(), b"original");

    // 3. macOS share checks disk before watcher reports replacement.
    {
        let (_dir, path, window) = open_md("notes.md", "first");
        assert!(window.share_status().permits(true));
        prev_store::atomic::write(&path, b"other student").unwrap();
        // A menu refresh uses only the last known state. The actual
        // action must refuse a replacement, even before the watcher runs.
        assert!(window.held_share_status().permits(true));
        assert!(!window.share_status().permits(true) && window.share_status().stale);
    }

    // 4. Leaving during an in-flight save writes the latest buffer before following a link.
    let (dir, path, mut window) = open_md("first.md", "initial");
    let next = dir.path().join("second.md");
    std::fs::write(&next, "next").unwrap();
    window.edit.content = Some(typed("grade A"));
    let first = window.start_save();
    window.edit.content = Some(typed("grade A+"));
    window.edit.pending_leave = Some(edit::PendingLeave::FollowLink {
        path: next.clone(),
        section: None,
    });
    let _ = window.update(Message::LeaveDecision(LeaveChoice::Save));
    let reply = |task| {
        let mut stream = iced_runtime::task::into_stream(task).unwrap();
        while let Some(action) = block_on(stream.next()) {
            if let iced_runtime::Action::Output(msg @ Message::SaveFinished(_)) = action {
                return msg;
            }
        }
        panic!("missing save response")
    };
    let second = window.update(reply(first));
    assert_eq!(
        (
            window.path(),
            std::fs::read_to_string(&path).unwrap().as_str()
        ),
        (path.as_path(), "grade A")
    );
    assert!(window.edit.finish_leave_after_save && window.edit.pending_leave.is_some());
    let _ = window.update(reply(second));
    assert_eq!(window.path(), next);
    assert_eq!(
        (
            std::fs::read_to_string(&path).unwrap(),
            std::fs::read_to_string(&next).unwrap()
        ),
        ("grade A+".into(), "next".into())
    );
}

#[test]
fn local_targets_image_discovery_scaling_and_inline_math() {
    let doc = Path::new("/notes/readme.md");
    for (href, expected) in [
        ("images/a.png", Some("/notes/images/a.png")),
        ("other.md#section", Some("/notes/other.md")),
        ("file:///tmp/x.md", Some("/tmp/x.md")),
        ("Linked%20Note.md", Some("/notes/Linked Note.md")),
        ("Linked%20Note.md#section", Some("/notes/Linked Note.md")),
        ("caf%C3%A9%20notes.md", Some("/notes/café notes.md")),
        ("file:///tmp/my%20note.md", Some("/tmp/my note.md")),
        ("100%25.md", Some("/notes/100%.md")),
        ("bad%00.md", None),
        ("https://example.org/a.png", None),
        ("mailto:someone@example.org", None),
        ("#heading", None),
    ] {
        assert_eq!(
            local_target(doc, href),
            expected.map(PathBuf::from),
            "{href}"
        );
    }
    let dir = tempfile::tempdir().unwrap();
    let literal = dir.path().join("Raw%20Name.md");
    std::fs::write(&literal, "literal").unwrap();
    assert_eq!(
        local_target(&dir.path().join("index.md"), "Raw%20Name.md"),
        Some(literal)
    );

    assert_eq!(
        (fitting_scale(1000.0, 2.0), fitting_scale(16383.0, 2.0)),
        (2.0, 1.0)
    );
    assert!(fitting_scale(40000.0, 1.0) * 40000.0 <= PICTURE_SIDE);

    let items: Vec<markdown::Item> = markdown::parse(
        "![one](a.png)\n\n> ![two](b.png)\n\n- item\n\n  ![three](c.svg)\n\n\
         | ![four](d.png) | Notes |\n| --- | --- |\n| Lab 1 | ![five](e.png) |\n",
    )
    .collect();
    let mut urls = Vec::new();
    image_urls(&items, &mut urls);
    assert_eq!(urls, ["a.png", "b.png", "c.svg", "d.png", "e.png"]);

    let style = settings(&Theme::Light, 16.).style;
    let plain = |md: &str| -> String {
        markdown::parse(md)
            .filter_map(|item| match item {
                markdown::Item::Paragraph(t) => Some(
                    t.spans(style)
                        .iter()
                        .map(|s| s.text.as_ref())
                        .collect::<String>(),
                ),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    for (src, exp) in [
        ("It costs $5 and $10.", "It costs $5 and $10."),
        ("Price: $5–$10.", "Price: $5–$10."),
        ("Between $5.00/$10.00 today.", "Between $5.00/$10.00 today."),
        (r"Escaped \$5 stays literal.", "Escaped $5 stays literal."),
        ("Spaced $ x $ stays literal.", "Spaced $ x $ stays literal."),
        ("Code `$x$` stays code.", "Code $x$ stays code."),
        (
            "Check $HOME and $PATH first.",
            "Check $HOME and $PATH first.",
        ),
        ("About US$5 and CA$10.", "About US$5 and CA$10."),
        (r"Angle $\alpha + \beta$.", "Angle α + β."),
        (r"Energy $E = mc^2$.", "Energy E = mc²."),
        (r"Term $a_i$ and $x_0$.", "Term aᵢ and x₀."),
    ] {
        assert_eq!(plain(src), exp, "{src}");
    }
}

#[test]
fn link_cursor_find_focus_shift_return_and_rich_exports() {
    use iced::advanced::clipboard;
    use iced::futures::{StreamExt, executor::block_on};
    use iced::keyboard::{self, key};
    use iced::{Event, Point, Size, mouse};
    use iced_runtime::user_interface::{Cache, State, UserInterface};

    // 1. Links show pointing hand and report hover/unhover.
    let (_d, _, window) = open_md(
        "links.md",
        "[a link to somewhere](https://example.org) and plain text after it\n",
    );
    let mut renderer = picture_renderer().unwrap();
    let mut ui = UserInterface::build(
        window.document(&Theme::Light, 800.),
        Size::new(800., 400.),
        Cache::default(),
        &mut renderer,
    );
    let (mut seen, mut messages) = (Vec::new(), Vec::new());
    'rows: for y in (0..240).step_by(3) {
        for x in (0..800).step_by(10) {
            let position = Point::new(x as f32, y as f32);
            if let (
                State::Updated {
                    mouse_interaction, ..
                },
                _,
            ) = ui.update(
                &[Event::Mouse(mouse::Event::CursorMoved { position })],
                mouse::Cursor::Available(position),
                &mut renderer,
                &mut clipboard::Null,
                &mut messages,
            ) {
                seen.push(mouse_interaction);
                if seen.contains(&mouse::Interaction::Alias)
                    && matches!(messages.last(), Some(Message::LinkHovered(_, None)))
                {
                    break 'rows;
                }
            }
        }
    }
    assert!(
        seen.contains(&mouse::Interaction::Alias) && !seen.contains(&mouse::Interaction::Pointer)
    );
    assert!(
        messages
            .iter()
            .any(|m| matches!(m, Message::LinkHovered(_, Some(u)) if u == "https://example.org"))
    );
    assert!(
        messages
            .iter()
            .any(|m| matches!(m, Message::LinkHovered(_, None)))
    );
    assert!(seen.contains(&mouse::Interaction::Text) || seen.contains(&mouse::Interaction::None));

    // 2. Find focuses and selects existing query; Shift+Return searches backwards.
    let operate_find =
        |window: &mut MarkdownWindow, renderer: &mut _, events: &[Event]| -> Vec<Message> {
            let task = window.shortcut(Action::Find).unwrap();
            let mut ui = UserInterface::build(
                window.view(&Theme::Light),
                Size::new(900., 600.),
                Cache::default(),
                renderer,
            );
            let mut stream = iced_runtime::task::into_stream(task).unwrap();
            while let Some(action) = block_on(stream.next()) {
                if let iced_runtime::Action::Widget(mut op) = action {
                    ui.operate(renderer, op.as_mut());
                    let _ = op.finish();
                }
            }
            let mut messages = Vec::new();
            let _ = ui.update(
                events,
                mouse::Cursor::Unavailable,
                renderer,
                &mut clipboard::Null,
                &mut messages,
            );
            messages
        };
    let (_d, _, mut window) = open_md("notes.md", "Some notes about insulin.\n");
    let _ = window.update(Message::SearchChanged("glucose".into()));
    let typed = Event::Keyboard(keyboard::Event::KeyPressed {
        key: Key::Character("x".into()),
        modified_key: Key::Character("x".into()),
        physical_key: key::Physical::Code(key::Code::KeyX),
        location: keyboard::Location::Standard,
        modifiers: Modifiers::empty(),
        text: Some("x".into()),
        repeat: false,
    });
    let ms = operate_find(&mut window, &mut renderer, &[typed]);
    assert!(
        ms.iter()
            .any(|m| matches!(m, Message::SearchChanged(q) if q == "x"))
    );

    let (_d, _, mut window) = open_md("notes.md", "Alpha here.\n\nAlpha there.\n");
    let _ = window.update(Message::SearchChanged("alpha".into()));
    let enter = |modifiers| {
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(key::Named::Enter),
            modified_key: Key::Named(key::Named::Enter),
            physical_key: key::Physical::Code(key::Code::Enter),
            location: keyboard::Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        })
    };
    let mut ms = operate_find(
        &mut window,
        &mut renderer,
        &[
            enter(Modifiers::SHIFT),
            enter(Modifiers::SHIFT | Modifiers::ALT),
            enter(Modifiers::empty()),
        ],
    );
    assert!(matches!(
        ms.as_slice(),
        [
            Message::SearchReturn { previous: true },
            Message::SearchReturn { previous: false },
            Message::SearchReturn { previous: false }
        ]
    ));
    assert_eq!(window.found.get(), 2);
    let _ = window.update(ms.remove(0));
    assert_eq!(window.current, Some(1));
    let _ = window.update(ms.remove(0));
    assert_eq!(window.current, Some(0));

    // 3. Export reopens at announced size without touching source; Mermaid & display math render & match Find.
    let source = "# Review\n\nFirst line\n\n---\n\nLast line\n";
    let (dir, path, mut window) = open_md("review.md", source);
    *window.theme.borrow_mut() = Some(Theme::Light);
    let _ = window.update(Message::Export);
    let _ = window.update(Message::ExportSize("1"));
    let (size, frame) = (window.picture_size(1.), window.draw_picture(1.).unwrap());
    let target = dir.path().join("review.png");
    let task = window.update(Message::ExportTarget(Ok(Some(target.clone()))));
    let Some(iced_runtime::Action::Output(Message::Exported(result))) =
        block_on(iced_runtime::task::into_stream(task).unwrap().next())
    else {
        panic!("expected export result")
    };
    assert_eq!(result.unwrap(), target);
    let image = ::image::open(&target).unwrap().into_rgba8();
    assert_eq!(
        (image.dimensions(), image.as_raw() == &frame.pixels),
        ((size.0 as u32, size.1 as u32), true)
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);

    let rich_src = "# Notes\n\n```mermaid\nflowchart LR\n  Start[Intake] --> Finish[Graded]\n```\n\n$$\n\\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}\n$$\n";
    let (_d, _, mut window) = open_md("study.md", rich_src);
    *window.theme.borrow_mut() = Some(Theme::Light);
    let extra = window.missing_rich_sync(false);
    assert_eq!(extra.len(), 2);
    assert!(
        extra
            .values()
            .all(|o| matches!(o, rich::RichOutput::Ready { .. }))
    );
    let frame = window.draw_picture(1.0).expect("export picture");
    assert!(frame.width > 100 && frame.height > 100);
    assert_eq!(window.printout().expect("printout").1, "study.md");
    for q in ["Intake", "sqrt"] {
        let _ = window.update(Message::SearchChanged(q.into()));
        let _ = window.document(&Theme::Light, 800.0);
        assert_eq!(window.found.get(), 1, "{q}");
    }
}

fn picture(source: &str) -> Vec<u8> {
    let (_dir, _, window) = open_md("notes.md", source);
    *window.theme.borrow_mut() = Some(Theme::Light);
    window.draw_picture(1.).unwrap().pixels.to_vec()
}

#[test]
fn words_between_two_dividers_are_found_and_exported() {
    for mark in ["---", "+++"] {
        let text = |words: &str| format!("Tea\n\n{mark}\n{words} $k^{{-1}}$\n\n{mark}\nRice\n");
        let (_dir, _, mut window) = open_md("notes.md", &text("Beans"));
        for query in ["Beans", "k⁻¹", "Rice"] {
            let _ = window.update(Message::SearchChanged(query.into()));
            let _ = window.document(&Theme::Light, 800.);
            assert_eq!(window.found.get(), 1, "{mark} {query}");
        }
        assert!(picture(&text("Beans")) != picture(&text("Bread")), "{mark}");
    }
}

#[test]
fn a_numbered_checklist_shows_which_boxes_are_ticked() {
    let [plain, open, done] = ["1. Sent", "1. [ ] Sent", "1. [x] Sent"].map(picture);
    assert!(open != done && open != plain);
}

fn shows(source: &str, words: &[&str]) {
    let (_dir, path, mut window) = open_md("notes.md", source);
    for query in words {
        let _ = window.update(Message::SearchChanged((*query).into()));
        let _ = window.document(&Theme::Light, 800.);
        assert_eq!(window.found.get(), 1, "{source:?}: {query}");
    }
    assert_eq!(std::fs::read_to_string(path).unwrap(), source);
}

#[test]
fn words_struck_out_in_html_look_as_they_do_in_markdown() {
    let struck = picture("So ~~four~~ five");
    for source in ["So <del>four</del> five", "<p>So <s>four</s> five</p>"] {
        shows(source, &["So four five"]);
        assert!(picture(source) == struck, "{source:?}");
    }
}

#[test]
fn a_tag_with_a_bare_word_is_hidden_and_a_comparison_is_not() {
    for source in [
        "See <a href=\"x\" download>this</a> file",
        "See <a name>this</a> file",
        "See <p hidden>this</p> file",
    ] {
        shows(source, &["See this file"]);
    }
    shows("so a <b and c> d holds", &["so a <b and c> d holds"]);
}

#[test]
fn a_box_in_html_shows_whether_it_is_ticked() {
    let [done, open] = ["checked", ""].map(|done| format!("<input type=checkbox {done}> Sent"));
    assert!(picture(&done) != picture(&open));
    assert!(picture(&open) != picture("Sent"));
}

#[test]
fn numbers_and_words_read_as_the_note_has_them() {
    for (source, words, misread) in [
        ("10<sup>6</sup> cells", &["10⁶ cells"][..], "106 cells"),
        (
            "| a |\n|---|\n| 10<sup>-3</sup> |",
            &["10⁻³"],
            "| a |\n|---|\n| 10-3 |",
        ),
        ("if x<y and y>z then", &["x<y and y>z"], "if xz then"),
        (
            r"take $3\frac{1}{4}$ cups",
            &["3\u{2009}1⁄4"],
            "take 31⁄4 cups",
        ),
        (r"$\frac{1}{2}^{-2}$ m", &["(1⁄2)⁻²"], "1⁄2⁻² m"),
    ] {
        shows(source, words);
        assert!(picture(source) != picture(misread), "{source:?}");
    }
}

#[test]
fn export_returns_the_edited_equation_to_preview() {
    use iced::futures::{StreamExt, executor::block_on};
    let (_dir, _, mut window) = open_md("grade.md", "Notes");
    *window.theme.borrow_mut() = Some(Theme::Light);
    let _ = window.update(Message::ToggleEdit);
    window.edit.content = Some(typed("$$\nx^2\n$$"));
    let task = window.update(Message::Export);
    let mut stream = iced_runtime::task::into_stream(task).expect("preview render");
    while let Some(action) = block_on(stream.next()) {
        if let iced_runtime::Action::Output(message) = action {
            let _ = window.update(message);
        }
    }
    assert!(matches!(
        window.rich.values().next(),
        Some(rich::RichOutput::Ready { .. })
    ));
}

#[test]
fn a_delayed_equation_does_not_open_export_on_another_file() {
    use iced::futures::{StreamExt, executor::block_on};
    let (dir, _, mut window) = open_md("one.md", "$$\nx^2\n$$\n");
    *window.theme.borrow_mut() = Some(Theme::Light);
    let mut stream = iced_runtime::task::into_stream(window.update(Message::Export)).unwrap();
    let next = dir.path().join("two.md");
    std::fs::write(&next, "Second").unwrap();
    let _ = window.switch_file(next.clone(), ReadingPlace::Link(None));
    let _ = window.update(Message::Loaded(Ok(read_revision(&next).unwrap())));
    let mut late = false;
    while let Some(action) = block_on(stream.next()) {
        if let iced_runtime::Action::Output(message) = action {
            late |= matches!(message, Message::OutputReady { .. });
            let _ = window.update(message);
        }
    }
    assert!(late && !window.export_open());
    assert_eq!(window.source.as_str(), "Second");
    assert!(window.rich.is_empty());
}

#[test]
fn focus_loss_releases_the_markdown_hand_even_before_the_next_view() {
    use iced::{Event, Point, Size, mouse, window};
    use iced_runtime::user_interface::{Cache, State, UserInterface};
    let (_dir, _, mut md) = open_md("focus.md", "An article");
    md.set_modifiers(iced::keyboard::Modifiers::LOGO);
    let mut renderer = picture_renderer().unwrap();
    let mut ui = UserInterface::build(
        md.document(&Theme::Light, 800.),
        Size::new(800., 400.),
        Cache::default(),
        &mut renderer,
    );
    let mut cursor = |events: &[Event]| {
        let (
            State::Updated {
                mouse_interaction, ..
            },
            _,
        ) = ui.update(
            events,
            mouse::Cursor::Available(Point::new(300., 200.)),
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut vec![],
        )
        else {
            panic!()
        };
        mouse_interaction
    };
    assert_eq!(cursor(&[]), mouse::Interaction::Grab);
    assert!(!matches!(
        cursor(&[
            Event::Window(window::Event::Unfocused),
            Event::Window(window::Event::Focused)
        ]),
        mouse::Interaction::Grab | mouse::Interaction::Grabbing
    ));
}

#[test]
fn short_markdown_centers_links_in_each_pane_and_long_notes_start_at_the_top() {
    use iced::{Event, Point, Size, mouse};
    use iced_runtime::user_interface::{Cache, State, UserInterface};
    let mut renderer = picture_renderer().unwrap();
    for lines in [1, 60] {
        let (_dir, _, mut md) = open_md("note.md", &"[Read this note](#target)\n\n".repeat(lines));
        let _ = md.update(Message::ToggleSplitOrientation(
            prev_store::settings::SplitOrientation::Vertical,
        ));
        for height in [400., 700.] {
            let mut ui = UserInterface::build(
                md.view_with(&Theme::Light, None, None, 800.),
                Size::new(800., height),
                Cache::default(),
                &mut renderer,
            );
            for x in [60., 460.] {
                let mut link_at = |y| {
                    let position = Point::new(x, y);
                    let mut moved = || {
                        let event = Event::Mouse(mouse::Event::CursorMoved { position });
                        let at = mouse::Cursor::Available(position);
                        let clip = &mut iced::advanced::clipboard::Null;
                        ui.update(&[event], at, &mut renderer, clip, &mut vec![]).0
                    };
                    // Entering a pane first asks for a new view.
                    let _ = moved();
                    matches!(
                        moved(),
                        State::Updated {
                            mouse_interaction: mouse::Interaction::Alias,
                            ..
                        }
                    )
                };
                let bar = 54.;
                assert_eq!(
                    link_at(bar + 28. + 12.),
                    lines > 1,
                    "{lines} lines, {x}, {height}"
                );
                if lines == 1 {
                    assert!(link_at((height + bar) / 2.), "{x}, {height}");
                }
            }
        }
    }
}

#[test]
fn source_find_uses_unsaved_spelling_and_selects_the_chosen_result() {
    use iced::widget::text_editor::{Action, Edit};
    let (_dir, path, mut md) = open_md("search.md", "A cup of café.\n");
    let _ = md.update(Message::ToggleEdit);
    let _ = md.update(Message::SetEditPane(edit::EditPane::Source));
    let _ = md.update(Message::EditAction(Action::Edit(Edit::Paste(Arc::new(
        "One CAFÉ to go.\n".into(),
    )))));
    let _ = md.update(Message::ShowResults);
    let _ = md.update(Message::SearchChanged("cafe".into()));
    assert_eq!(md.match_count(), 2);
    let _ = md.update(Message::ChooseResult(md.results.generation, 0));
    assert_eq!(md.edit.editor_mut().selection().as_deref(), Some("CAFÉ"));
    let snippet = md.results.lines.borrow()[0].snippet();
    assert_eq!(
        (
            snippet.prefix.as_str(),
            snippet.matched.as_str(),
            snippet.suffix.as_str()
        ),
        ("One ", "CAFÉ", " to go.")
    );
    assert_eq!(std::fs::read_to_string(path).unwrap(), "A cup of café.\n");
}

mod saving;

#[test]
fn typing_inside_a_code_block_keeps_the_colours_below_it() {
    use iced::advanced::text::Highlighter as _;
    let lines = ["# Title", "```", "code", "more", "```", "# After", "[a](b)"];
    let settings = ui::Scheme::of(&Theme::Light);
    let kinds = |h: &mut edit::MarkdownHighlighter, from: usize| -> Vec<String> {
        lines[from..]
            .iter()
            .map(|line| {
                h.highlight_line(line)
                    .map(|(range, kind)| format!("{range:?}{kind:?}"))
                    .collect()
            })
            .collect()
    };
    let mut h = edit::MarkdownHighlighter::new(&settings);
    let first = kinds(&mut h, 0);
    for line in [2, 5, 1, 0] {
        h.change_line(line);
        assert_eq!(kinds(&mut h, line), first[line..], "from line {line}");
    }
    // A change below what was coloured so far goes on from there.
    h.change_line(3);
    h.change_line(6);
    assert_eq!(h.current_line(), 3);
    assert_eq!(kinds(&mut h, 3), first[3..]);
    h.update(&ui::Scheme::of(&Theme::Dark));
    let from = h.current_line();
    assert_eq!(kinds(&mut h, from), first);
}

#[test]
fn a_reload_keeps_the_place_at_the_same_list_table_or_quote() {
    let (_dir, _, mut window) = open_md(
        "notes.md",
        "- tea\n- milk\n\nText\n\n- rice\n- beans\n\n> one\n\nText\n\n> two\n\n\
         | a |\n|---|\n| 1 |\n\n| b |\n|---|\n| 2 |\n",
    );
    let keys: Vec<_> = (0..).map_while(|i| window.item_key(i)).collect();
    let find = |words: &str| keys.iter().position(|key| key.starts_with(words)).unwrap();
    let (rice, two, b) = (find("ricebeans"), find("two"), find("b2"));
    let added = "- new\n\n> new\n\n| new |\n|---|\n| 0 |\n\n";
    let _ = window.update(Message::Loaded(Ok((
        format!("{added}{}", window.source),
        window.edit.disk_identity.clone().unwrap(),
    ))));
    for index in [rice, two, b] {
        let anchor = position::Geometry {
            blocks: vec![Some((0., 0.)); index]
                .into_iter()
                .chain([Some((10., 10.))])
                .collect(),
            y: 12.,
            ..Default::default()
        }
        .anchor()
        .after_reload(Some(&keys[index]), |i| window.item_key(i));
        assert_eq!(anchor.block, Some((index + 3, 0.2)), "{}", keys[index]);
    }
}

#[test]
fn scrolling_measures_the_page_only_when_it_was_laid_out_anew() {
    use iced::futures::{StreamExt, executor::block_on};
    use iced::{Event, Point, Size, mouse};
    use iced_runtime::user_interface::{Cache, UserInterface};
    let (_dir, _, mut md) = open_md("long.md", &"# Part\n\nWords to read.\n\n".repeat(80));
    let mut renderer = picture_renderer().unwrap();
    let mut cache = Cache::default();
    // One turn of the wheel: how often the page was measured, and where
    // it says each block is.
    let mut scroll = |md: &mut MarkdownWindow| {
        let mut messages = Vec::new();
        let mut ui = UserInterface::build(
            md.document(&Theme::Light, 800.),
            Size::new(800., 400.),
            std::mem::take(&mut cache),
            &mut renderer,
        );
        let _ = ui.update(
            &[Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels { x: 0., y: -30. },
            })],
            mouse::Cursor::Available(Point::new(300., 200.)),
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        cache = ui.into_cache();
        let mut measured = 0;
        for message in messages {
            assert!(matches!(message, Message::Scrolled(_)), "{message:?}");
            let task = md.update(message);
            let Some(mut stream) = iced_runtime::task::into_stream(task) else {
                continue;
            };
            let mut operation = match block_on(stream.next()) {
                Some(iced_runtime::Action::Widget(operation)) => operation,
                None => continue,
                Some(_) => panic!("expected a measurement"),
            };
            measured += 1;
            let mut ui = UserInterface::build(
                md.document(&Theme::Light, 800.),
                Size::new(800., 400.),
                std::mem::take(&mut cache),
                &mut renderer,
            );
            ui.operate(&renderer, operation.as_mut());
            cache = ui.into_cache();
            let _ = operation.finish();
            // The measurement's answer ends once nothing can add to it.
            drop(operation);
            while let Some(action) = block_on(stream.next()) {
                if let iced_runtime::Action::Output(message) = action {
                    let _ = md.update(message);
                }
            }
        }
        (measured, md.geometry.y, md.geometry.blocks.clone())
    };
    let (first, y, blocks) = scroll(&mut md);
    assert_eq!((first, y, blocks.len()), (1, 30., 160));
    assert!(blocks.iter().all(Option::is_some));
    assert_eq!(scroll(&mut md), (0, 60., blocks.clone()));
    let _ = md.set_font(24);
    let (again, _, larger) = scroll(&mut md);
    assert_eq!(again, 1);
    assert!(larger[100] > blocks[100]);
    assert_eq!(scroll(&mut md).0, 0);
}

#[test]
fn export_waits_for_an_image_in_the_latest_text() {
    export_linked_picture(false);
    export_linked_picture(true);
}

fn export_linked_picture(replaced: bool) {
    use iced::futures::{StreamExt, executor::block_on};
    let (dir, _, mut window) = open_md("grade.md", "Notes");
    *window.theme.borrow_mut() = Some(Theme::Light);
    let _ = window.update(Message::Export);
    let _ = window.update(Message::ToggleEdit);
    let target = dir.path().join("picture.png");
    ::image::RgbaImage::from_pixel(90, 90, ::image::Rgba([255, 0, 0, 255]))
        .save(dir.path().join("red.png"))
        .unwrap();
    window.edit.content = Some(typed("![block](red.png)"));
    let task = window.update(Message::ExportTarget(Ok(Some(target.clone()))));
    if replaced {
        std::fs::write(&target, b"another file").unwrap();
    }
    let mut tasks = vec![task];
    while let Some(task) = tasks.pop() {
        if let Some(mut stream) = iced_runtime::task::into_stream(task) {
            while let Some(action) = block_on(stream.next()) {
                if let iced_runtime::Action::Output(message) = action {
                    tasks.push(window.update(message));
                }
            }
        }
    }
    if replaced {
        assert_eq!(std::fs::read(target).unwrap(), b"another file");
        assert!(window.notice.is_some());
        return;
    }
    let output = ::image::open(target).unwrap().into_rgb8();
    assert!(
        output
            .pixels()
            .any(|p| p[0] > 245 && p[1] < 10 && p[2] < 10)
    );
}

#[test]
fn local_link_queries_are_not_file_names() {
    assert_eq!(chrome::fit_end("    ", |_| false), "");
    let doc = Path::new("/book/readme.md");
    assert_eq!(
        local_target(doc, "a.png?v=2#figure"),
        Some("/book/a.png".into())
    );
    assert_eq!(local_target(doc, "a%3Fb.png"), Some("/book/a?b.png".into()));
}

/// The note was closed while its save was still on the way, so it asked what
/// to do. Once that save is in and nothing is left to write, it goes.
#[test]
fn a_question_asked_during_a_save_is_answered_when_the_save_lands() {
    use iced::futures::{StreamExt, executor::block_on};
    for typed_more in [false, true] {
        let (dir, path, mut window) = open_md("first.md", "initial");
        let next = dir.path().join("second.md");
        std::fs::write(&next, "next").unwrap();
        window.edit.content = Some(typed("grade A"));
        let saving = window.start_save();
        window.edit.pending_leave = Some(edit::PendingLeave::FollowLink {
            path: next.clone(),
            section: None,
        });
        if typed_more {
            window.edit.content = Some(typed("grade A, late"));
        }
        let mut stream = iced_runtime::task::into_stream(saving).unwrap();
        while let Some(action) = block_on(stream.next()) {
            if let iced_runtime::Action::Output(saved @ Message::SaveFinished(_)) = action {
                let _ = window.update(saved);
            }
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "grade A");
        // Words typed since still need an answer.
        assert_eq!(window.edit.pending_leave.is_some(), typed_more);
        assert_eq!(window.path() == next, !typed_more);
        assert_eq!(window.has_unsaved_edits(), typed_more);
    }
}

#[test]
fn return_leaves_find_alone_behind_a_question_or_a_menu() {
    let (_dir, _, mut window) = open_md("notes.md", "Tea and tea\n");
    let _ = window.update(Message::FocusSearch);
    assert!(window.search_accepts_return());
    window.reading.split_options = true;
    assert!(!window.search_accepts_return());
    window.reading.split_options = false;
    window.laser.options_open = true;
    assert!(!window.search_accepts_return());
    window.laser.options_open = false;
    window.edit.conflict_sheet = true;
    assert!(!window.search_accepts_return());
    window.edit.conflict_sheet = false;
    assert!(window.search_accepts_return());
}

#[test]
fn a_renamed_note_keeps_its_earlier_versions_when_a_link_was_followed_meanwhile() {
    use iced::futures::{StreamExt, executor::block_on};
    use prev_store::versions::VersionStore;
    let (dir, path, mut window) = open_md("first.md", "One");
    let store = VersionStore::default_location().unwrap();
    store.keep(&path).unwrap();
    let _ = window.update(Message::Name(true));
    let _ = window.update(Message::RenameInput("renamed.md".into()));
    let rename = window.update(Message::Rename);
    let next = dir.path().join("second.md");
    std::fs::write(&next, "Two").unwrap();
    let _ = window.switch_file(next.clone(), ReadingPlace::Link(None));
    let mut stream = iced_runtime::task::into_stream(rename).unwrap();
    let told = loop {
        let action = block_on(stream.next()).expect("the rename is answered");
        if let iced_runtime::Action::Output(told @ Message::Renamed(..)) = action {
            break told;
        }
    };
    let _ = window.update(told);
    let renamed = dir.path().join("renamed.md");
    assert_eq!(
        (store.list(&renamed).len(), store.list(&path).len()),
        (1, 0)
    );
    assert_eq!(
        (window.path(), window.notice.as_ref()),
        (next.as_path(), None)
    );
}
