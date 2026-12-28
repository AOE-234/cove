use super::*;

#[test]
fn pending_export_keeps_a_new_file_through_extension_confirmation() {
    use prev::image::window::Message as I;
    for (svg, scope) in [
        (false, "quit"),
        (true, "quit"),
        (false, "window"),
        (false, "tab"),
    ] {
        let (dir, p, mut d, w) = picture(svg);
        let target = dir.path().join("output.jpg");
        if scope == "tab" {
            add_other_tab(&mut d, w, dir.path());
        }
        d.export_photo_png(w, &target);
        let mut view =
            prev_test_kit::AppHarness::from_window(dir, d.prev, w, Size::new(980., 740.));
        let confirm = prev::fl!("image-save-as-is");
        assert!(prev_test_kit::reading::label_bounds(&mut view, &confirm).is_some());
        d.prev = view.prev;
        let incoming = fs::read(&p).unwrap();
        replace_on_disk(&target, &incoming);
        d.send_image(d.prev.doc(w), I::ExportAsIs);
        failed_export(&mut d, w, scope);
        let notices = d.images(w).unwrap().notices();
        assert!(
            notices.iter().any(|n| n.contains("Could not export")),
            "{notices:?}"
        );
        assert!(fs::read(&target).unwrap() == incoming);
        quit_and_check_exit(&mut d, w);
    }
}

#[test]
fn export_keeps_new_arrival() {
    use prev::pdf::{export::Format, window::ExportMessage as Export};
    for (f, scope) in [
        (Format::Pdf, "quit"),
        (Format::Png, "quit"),
        (Format::Tiff, "quit"),
        (Format::Pdf, "tab"),
        (Format::Png, "window"),
    ] {
        let (dir, p) = form_in_folder();
        let out = dir.path().join(format!("out.{}", f.extension()));
        let (mut d, w) = Driver::new().with_file(&p);
        if scope == "tab" {
            add_other_tab(&mut d, w, dir.path());
        }
        let release = d.block_pdf_worker(w, LIMIT);
        d.export(w, &[Export::Format(f), Export::Dpi(40.)], &out);
        let incoming = b"student B";
        replace_on_disk(&out, incoming);
        release();
        failed_export(&mut d, w, scope);
        let notice = d.pdf(w).unwrap().notice().unwrap();
        assert!(notice.contains("Could not export"), "{notice}");
        assert!(fs::read(out).unwrap() == incoming);
        quit_and_check_exit(&mut d, w);
    }
}

#[test]
fn quit_waits_for_markdown_pictures_and_copies() {
    use prev::markdown::Message as M;
    for copy in [false, true] {
        let dir = test_folder();
        let path = dir.path().join("Notes.md");
        let out = dir.path().join(if copy { "Copy.md" } else { "Notes.png" });
        let text = "# Final grade\n\n![diagram](figure.png)\n";
        ImageFixture::rgba(dir.path().join("figure.png"), 50, 50, [240, 10, 30, 255]);
        fs::write(&path, text).unwrap();
        let mut d = Driver::new();
        let (w, doc) = d.open_markdown(&path, LIMIT);
        if copy {
            d.send_markdown(doc, M::SaveAsCopyChosen(Ok(Some(out.clone()))));
        } else {
            drop(d.prev.view(w));
            d.send_markdown(doc, M::Export);
            // The window opens once the note's pictures are read.
            assert!(d.run_until(LIMIT, |d| super::closing::markdown(d, doc).export_open()));
            d.send_markdown(doc, M::ExportTarget(Ok(Some(out.clone()))));
        }
        assert_eq!(d.prev.save_state(doc), SaveState::Saving);
        quit_and_check_exit(&mut d, w);
        if copy {
            assert_eq!(fs::read_to_string(out).unwrap(), text);
        } else {
            let picture = ::image::open(out).unwrap().into_rgb8();
            assert!(
                picture
                    .pixels()
                    .any(|pixel| pixel[0] > 220 && pixel[1] < 40 && pixel[2] < 60)
            );
        }
    }
}

fn failed_export(d: &mut Driver, w: window::Id, scope: &str) {
    let doc = d.prev.doc(w);
    assert_eq!(d.prev.save_state(doc), SaveState::Saving);
    match scope {
        "quit" => d.send(Message::Perform(w, Action::Quit)),
        "tab" => d.send(Message::Strip(w, tabs::StripMessage::Close(doc))),
        "window" => d.send(Message::CloseRequested(w)),
        _ => unreachable!(),
    }
    assert!(d.prev.closing.contains_key(&doc));
    assert!(d.run_until(LIMIT, |d| !d.prev.closing.contains_key(&doc)));
    assert!(!d.exited && d.closed.is_empty() && !d.prev.quit_in_progress());
    assert_eq!(d.prev.doc(w), doc);
}

fn add_other_tab(d: &mut Driver, w: window::Id, dir: &Path) {
    let doc = d.prev.doc(w);
    let other = dir.join("Other.md");
    fs::write(&other, "Other").unwrap();
    let (_, open) = d
        .prev
        .open_file_in(other, Ok(Some(FileKind::Markdown)), Some(w));
    d.add(open);
    d.send(Message::Strip(w, tabs::StripMessage::Select(doc)));
    assert_eq!(d.tabs(w).len(), 2);
}

#[test]
fn a_failed_markdown_copy_keeps_the_note_open() {
    use prev::markdown::Message as M;
    let dir = test_folder();
    let note = dir.path().join("Notes.md");
    fs::write(&note, "Grade 91").unwrap();
    let mut d = Driver::new();
    let (w, doc) = d.open_markdown(&note, LIMIT);
    let target = dir.path().join("gone/Copy.md");
    d.send_markdown(doc, M::SaveAsCopyChosen(Ok(Some(target.clone()))));
    failed_export(&mut d, w, "quit");
    let notice = d.prev.markdown_mut(doc).unwrap().notice();
    assert!(notice.is_some_and(|notice| notice.starts_with("No such file")));
    assert!(!target.exists());
    quit_and_check_exit(&mut d, w);
    assert_eq!(fs::read_to_string(note).unwrap(), "Grade 91");
}

fn quit_and_check_exit(d: &mut Driver, w: window::Id) {
    d.send(Message::Perform(w, Action::Quit));
    assert!(d.run_until(LIMIT, |d| d.exited));
}

#[test]
fn a_photo_or_note_replaced_by_another_app_is_not_shared() {
    for kind in prev_test_kit::EVERY_READER
        .into_iter()
        .filter(|ext| *ext != "pdf")
    {
        for replaced in [false, true] {
            let (dir, mut path) = png_in_folder(40, 20);
            let mut d = Driver::new();
            let id = if kind == "md" {
                path = dir.path().join("essay.md");
                std::fs::write(&path, "# Essay").unwrap();
                d.open_markdown(&path, LIMIT).0
            } else {
                if kind == "svg" {
                    path = dir.path().join("graph.svg");
                    std::fs::write(&path, prev_test_kit::save::DRAWING).unwrap();
                }
                d.open(&path)
            };
            d.send(Message::WindowFocused(id));
            let _ = prev::share_macos::take_settled();
            if replaced {
                replace_on_disk(&path, b"another student's work");
            }
            d.send(Message::External(External::SaveForShare));
            assert!(d.run_until(LIMIT, |d| d.prev.share_wait.is_none()));
            assert_eq!(prev::share_macos::take_settled(), Some(!replaced));
        }
    }
}

#[test]
fn mixed_split_saves_each_grade_to_its_own_file() {
    use iced::widget::text_editor::{Action as Input, Edit as Text};
    use prev::markdown::Message as Md;
    for svg in [false, true] {
        let (dir, pdf) = form_in_folder();
        let (mut d, w) = Driver::new().with_file(&pdf);
        let a = d.prev.doc(w);
        let peer = dir.path().join(if svg { "peer.svg" } else { "peer.md" });
        fs::write(&peer, if svg { DRAWING } else { "essay" }).unwrap();
        d.send(Message::WindowFocused(w));
        d.send(Message::External(External::OpenPaths(vec![peer.clone()])));
        assert!(d.run_until(LIMIT, |d| d.prev.open_batches.is_empty()));
        let b = d.prev.doc(w);
        assert_ne!(a, b);
        assert!(d.run_until(LIMIT, |d| {
            let Content::Document(r) = &d.prev.tab(b).unwrap().content else {
                return false;
            };
            r.markdown.as_ref().is_some_and(|m| m.has_content())
                || r.images.as_ref().is_some_and(|i| i.shown_image().is_some())
        }));
        d.send(Message::Strip(w, tabs::StripMessage::Select(a)));
        assert!(d.run_until(LIMIT, |d| d.pdf(w).unwrap().viewer().is_some()));
        d.send(Message::External(External::Menu(Action::ToggleSplitView)));
        let ticket = d.prev.windows[&w].choosing().unwrap().ticket;
        d.send(Message::Choose(ticket, paired::Choice::Tab(b)));
        assert_eq!(d.prev.windows[&w].pair().unwrap().other(a), Some(b));
        click_field(&mut d, w, "name");
        d.send_edit(a, EditMessage::FieldInput("Grade A".into()));
        d.send(Message::Perform(w, Action::Save));
        d.send(Message::Pair(w, a, b, pdf_window::PaneAction::Activate));
        assert_eq!(d.prev.doc(w), b);
        let out = dir.path().join("graded.png");
        if svg {
            d.open_photo_markup(w, None, LIMIT);
            put_grade(&mut d, w, "B", false, true);
            d.export_photo_png(w, &out);
        } else {
            d.send_markdown(b, Md::ToggleEdit);
            d.send_markdown(b, Md::EditAction(Input::Edit(Text::Insert('B'))));
            d.send(Message::Perform(w, Action::Save));
        }
        assert!(d.run_until(LIMIT, |d| {
            [a, b]
                .iter()
                .all(|&id| d.prev.save_state(id) == SaveState::Saved)
        }));
        assert_eq!(field_on_disk(&pdf, "name").value, "Grade A");
        if svg {
            assert_eq!(fs::read_to_string(peer).unwrap(), DRAWING);
            let picture = ::image::open(out).unwrap().to_rgb8();
            assert!(
                picture
                    .enumerate_pixels()
                    .any(|(x, y, p)| (300..360).contains(&x)
                        && (300..350).contains(&y)
                        && p != picture.get_pixel(0, 0))
            );
        } else {
            assert_eq!(fs::read_to_string(peer).unwrap(), "Bessay");
        }
    }
}
