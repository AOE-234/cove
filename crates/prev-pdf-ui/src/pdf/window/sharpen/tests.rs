use super::super::tests::{all_outputs, test_output};
use super::*;
use crate::{
    pdf::{
        PaperMode, paper,
        test_fixtures::{assemble_pdf, stream_object},
        viewer::SharedDisplay,
    },
    saving::SaveState,
};
use iced::futures::executor::block_on;
use prev_pdf::geometry::PixelRect;
use prev_pdf::sharpen::Strength;
use sha2::{Digest, Sha256};

/// A click on one of the panel's strengths.
fn choose(strength: Strength) -> Message {
    Message::Sharpen(Step::Panel(panel::Event::Choose(Settings {
        strength,
        ..Settings::default()
    })))
}

/// Follow a task through every message it leads to.
fn settle(w: &mut PdfWindow, task: Task<Message>) {
    let mut queue = vec![task];
    while let Some(task) = queue.pop() {
        for message in all_outputs(task) {
            queue.push(w.update(message));
        }
    }
}

fn drain(w: &mut PdfWindow, task: Task<Message>) {
    for message in all_outputs(task) {
        let _ = w.update(message);
    }
}

fn receive_export(window: &mut PdfWindow, done: Vec<Message>) {
    assert!(
        done.iter()
            .any(|m| matches!(m, Message::Export(ExportMessage::Done(Ok(_))))),
        "{done:?}"
    );
    assert_eq!(window.save_state(), SaveState::Saving);
    for message in done {
        let _ = window.update(message);
    }
    assert!(!window.has_exports_running());
}

fn load_display(v: &mut PdfViewer) -> prev_pdf::geometry::Size {
    let page = flatten(block_on(v.handle.display(0))).unwrap();
    let size = page.size();
    let _ = v.update(PdfMessage::DisplayReady(0, Some(SharedDisplay(page))));
    size
}

fn open_pdf(name: &str, bytes: &[u8]) -> (tempfile::TempDir, PathBuf, PdfWindow) {
    super::super::save_tests::isolate_stores();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    let (mut w, opening) = PdfWindow::open(path.clone());
    let _ = w.update(test_output(opening));
    load_display(w.viewer_mut().unwrap());
    (dir, path, w)
}

fn reopened_screen(path: &Path) -> Vec<u8> {
    let saved = MupdfEngine.open(path).unwrap();
    preview_then_screen(&*saved.display(0).unwrap())
}

#[test]
fn figure_history_is_immediate_and_tracks_the_acknowledged_revision() {
    let bytes = fixture();
    let (dir, path, mut w) = open_pdf("draft.pdf", &bytes);
    let stamp = prev_pdf::worker::FileStamp::of_path(&path).unwrap();
    let (id, _) = PdfWindow::image_menu(w.viewer().unwrap(), 0, Point::new(28., 35.)).unwrap();
    let pending = w.image_action(0, id, ImageAction::Sharpen, false);
    let _ = w.shortcut(Action::Undo).unwrap();
    drain(&mut w, pending);
    assert_eq!(w.save_state(), SaveState::Saved);
    for message in all_outputs(w.save_everything()) {
        assert!(!matches!(message, Message::Saved(..)));
        let _ = w.update(message);
    }
    assert_eq!(prev_pdf::worker::FileStamp::of_path(&path).unwrap(), stamp);
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    let _ = w.shortcut(Action::Redo).unwrap();
    assert!(w.share_status().waits_for_save(true));
    let expected = screen(w.viewer().unwrap(), PaperMode::Original);
    let task = w.save_everything();
    drain(&mut w, task);
    assert_eq!(w.save_state(), SaveState::Saved, "{:?}", w.notice());
    assert!(w.share_status().permits(true));
    assert_eq!(reopened_screen(&path), expected);
    let _ = w.shortcut(Action::Undo).unwrap();
    assert_eq!(w.save_state(), SaveState::Owed);
    let _ = w.shortcut(Action::Redo).unwrap();
    assert_eq!(w.save_state(), SaveState::Saved);
    let _ = w.shortcut(Action::Undo).unwrap();
    let task = w.save_everything();
    drain(&mut w, task);
    assert_eq!(
        reopened_screen(&path),
        screen(w.viewer().unwrap(), PaperMode::Original)
    );
    let _ = w.shortcut(Action::Redo).unwrap();
    let other = dir.path().join("different.pdf");
    std::fs::write(&other, b"external change").unwrap();
    std::fs::rename(&other, &path).unwrap();
    let task = w.save_everything();
    drain(&mut w, task);
    assert_eq!(w.save_state(), SaveState::Failed);
    assert_eq!(std::fs::read(&path).unwrap(), b"external change");
    assert_eq!(screen(w.viewer().unwrap(), PaperMode::Original), expected);
    let recovered = flatten(block_on(w.viewer().unwrap().handle.print_copy())).unwrap();
    assert_eq!(
        preview_then_screen(
            &*MupdfEngine
                .open_bytes(&recovered)
                .unwrap()
                .display(0)
                .unwrap()
        ),
        expected
    );
}

#[test]
fn a_figure_edit_is_visible_in_both_tabs_and_saves_from_either_one() {
    let (_dir, path, mut a) = open_pdf("Figure.pdf", &fixture());
    let (mut b, _) = a.duplicate_tab().unwrap();
    load_display(b.viewer_mut().unwrap());
    let pixels = |tab: &PdfWindow| screen(tab.viewer().unwrap(), PaperMode::Original);
    let sync = |a: &mut PdfWindow, b: &mut PdfWindow| {
        let batch = [a.take_tab_changes().unwrap(), b.take_tab_changes().unwrap()];
        let _ = a.sync_tab_changes(&batch);
        let _ = b.sync_tab_changes(&batch);
    };
    let original = pixels(&a);
    let (id, _) = PdfWindow::image_menu(b.viewer().unwrap(), 0, Point::new(28., 35.)).unwrap();
    let pending = b.image_action(0, id, ImageAction::Sharpen, false);
    sync(&mut a, &mut b);
    let sharpened = pixels(&b);
    assert_ne!(original, sharpened);
    assert_eq!(pixels(&a), sharpened);
    assert_eq!(a.save_state(), SaveState::Saving);
    drain(&mut b, pending);
    sync(&mut a, &mut b);
    assert_eq!(a.save_state(), SaveState::Owed);
    let task = a.save_everything();
    drain(&mut a, task);
    sync(&mut a, &mut b);
    assert_eq!(b.save_state(), SaveState::Saved);
    assert_eq!(reopened_screen(&path), sharpened);
    let _ = a.shortcut(Action::Undo).unwrap();
    sync(&mut a, &mut b);
    assert_eq!(pixels(&b), original);
    let task = b.save_everything();
    drain(&mut b, task);
    sync(&mut a, &mut b);
    assert_eq!(a.save_state(), SaveState::Saved);
    assert_eq!(reopened_screen(&path), original);
}

fn fixture() -> Vec<u8> {
    let data: Vec<u8> = (0..64 * 32)
        .map(|i| [248, 244, 207, 133, 86, 133, 207, 244][i % 8])
        .collect();
    assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 160 80] /Resources << /XObject << /I 4 0 R >> >> /Contents 5 0 R >>".to_vec(),
        stream_object("/Type /XObject /Subtype /Image /Width 64 /Height 32 /ColorSpace /DeviceGray /BitsPerComponent 8",&data),
        stream_object("",b"q 64 0 0 32 8 24 cm /I Do Q q 64 0 0 32 88 24 cm /I Do Q"),
    ])
}
fn screen(v: &PdfViewer, mode: PaperMode) -> Vec<u8> {
    let display = paper::screen_images(v.image_display(0).unwrap(), mode, v.image_edits(0));
    preview_then_screen(&*display)
}

fn preview_then_screen(display: &dyn prev_pdf::engine::PageDisplay) -> Vec<u8> {
    // Match the window's 320px preview in the reopened document.
    // A cold 1× draw can instead use a pre-reduced image, which
    // rounds its gray levels differently. Compare both full grids.
    let render = |scale| {
        display
            .render(
                scale,
                PixelRect {
                    x: 0,
                    y: 0,
                    width: (160. * scale) as u32,
                    height: (80. * scale) as u32,
                },
            )
            .unwrap()
            .pixels
    };
    let preview = render(2.);
    let mut screen = render(1.);
    screen.extend(preview);
    screen
}

/// Exercise the window's actual view and validated-new-file paths on
/// soft-mask-only lettering.
#[test]
fn sharpen_masked_figure_on_each_paper_and_reopen_both_copies() {
    super::super::save_tests::isolate_stores();
    // A click on opaque white padding selects the picture even
    // when all of the lettering is well to the right.
    let mask: Vec<_> = (0..144 * 32)
        .map(|i| {
            if i % 144 < 96 {
                255
            } else {
                [0, 0, 75, 178, 65, 0, 0, 0][i % 8]
            }
        })
        .collect();
    let gray: Vec<_> = (0..144 * 32)
        .map(|i| if i % 144 < 96 { 255 } else { 0 })
        .collect();
    let bytes = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 160 80] /Resources << /XObject << /I 4 0 R >> >> /Contents 5 0 R >>".to_vec(),
        stream_object("/Type /XObject /Subtype /Image /Width 144 /Height 32 /ColorSpace /DeviceGray /BitsPerComponent 8 /SMask 6 0 R",&gray),
        stream_object("",b"q 144 0 0 32 8 24 cm /I Do Q"),
        stream_object("/Type /XObject /Subtype /Image /Width 144 /Height 32 /ColorSpace /DeviceGray /BitsPerComponent 8",&mask),
    ]);
    let point = Point::new(27.5, 35.);
    let (dir, source, mut window) = open_pdf("Sample.pdf", &bytes);
    let v = window.viewer().unwrap();
    let size = v.image_display(0).unwrap().size();
    let (ticket, epoch) = (v.alive.clone(), v.page_map());
    // Check the entire page, independent of the hit point. Bound unusually
    // large inputs and retain only digests across the twelve renders.
    let scale = (prev_pdf::engine::zoom_to_scale(2.) * 2.).min(4608. / size.width.max(size.height));
    let (width, height) = prev_pdf::engine::page_pixels(size, scale);
    let area = PixelRect {
        x: 0,
        y: 0,
        width,
        height,
    };
    let modes = [PaperMode::Original, PaperMode::Night, PaperMode::Hearth];
    let read = |v: &PdfViewer| {
        modes.map(|mode| {
            let page = paper::screen_images(v.image_display(0).unwrap(), mode, v.image_edits(0))
                .render(scale, area)
                .unwrap();
            assert_eq!(&page.pixels[..4], &mode.page());
            Sha256::digest(&page.pixels)
        })
    };
    let original = read(v);
    let (id, _) = PdfWindow::image_menu(v, 0, point).unwrap();
    let (gap, menu) = PdfWindow::image_menu(v, 0, Point::new(111.5, 35.)).unwrap();
    assert_eq!(gap, id);
    assert!(
        menu.picture && !menu.sharpened,
        "offer Sharpen Image in a transparent gap"
    );
    assert!(PdfWindow::image_menu(v, 0, Point::new(155., 35.)).is_none());
    let mut prev = original;
    for name in ["Crisp", "Strong"] {
        let task = if name == "Crisp" {
            window.image_action(0, id, ImageAction::Sharpen, false)
        } else {
            window.update(choose(Strength::Strong))
        };
        drain(&mut window, task);
        let live = read(window.viewer().unwrap());
        for i in 0..3 {
            assert_ne!(live[i], prev[i], "{name} on {:?}", modes[i]);
        }
        let target = dir.path().join(format!("{name}.pdf"));
        let done =
            all_outputs(window.enhanced_target(ticket.clone(), epoch, Ok(Some(target.clone()))));
        receive_export(&mut window, done);
        let saved = MupdfEngine.open(&target).unwrap().display(0).unwrap();
        assert_eq!(
            Sha256::digest(&saved.render(scale, area).unwrap().pixels),
            live[0]
        );
        assert_eq!(std::fs::read(&source).unwrap(), bytes);
        assert_eq!(window.save_state(), SaveState::Owed);
        prev = live;
    }
    let _ = window.image_action(0, id, ImageAction::Restore, false);
    assert_eq!(read(window.viewer().unwrap()), original);
}

#[test]
fn sharpen_view_restore_and_save_copy_leave_close_and_quit_clean() {
    let bytes = fixture();
    let (dir, source, mut window) = open_pdf("Chemistry.pdf", &bytes);
    let v = window.viewer().unwrap();
    let before = screen(v, PaperMode::Original);
    let (a, menu) = PdfWindow::image_menu(v, 0, Point::new(28., 35.)).unwrap();
    let (b, _) = PdfWindow::image_menu(v, 0, Point::new(108., 35.)).unwrap();
    assert!(PdfWindow::image_menu(v, 0, Point::new(81., 35.)).is_none());
    assert!(menu.picture && !menu.sharpened);
    let (ticket, epoch) = (v.alive.clone(), v.page_map());
    let count = |w: &mut PdfWindow, act: &dyn Fn(&mut PdfWindow) -> Task<Message>| {
        let edits = w.viewer().unwrap().edits_sent();
        let task = act(w);
        drain(w, task);
        assert_eq!(w.save_state(), SaveState::Owed);
        assert_eq!(w.viewer().unwrap().edits_sent(), edits + 1);
        assert!(!w.viewer().unwrap().has_edits_in_flight());
    };
    let apply = |w: &mut PdfWindow, id, action| {
        count(w, &|w| w.image_action(0, id, action, false));
    };
    apply(&mut window, a, ImageAction::Sharpen);
    let v = window.viewer().unwrap();
    assert!(window.notice().unwrap().contains("⌘Z"));
    let after = screen(v, PaperMode::Original);
    assert_ne!(before, after);
    for mode in [PaperMode::Night, PaperMode::Hearth] {
        let themed = screen(v, mode);
        let p = |x: usize| (35 * 160 + x) * 4;
        assert_eq!(&themed[p(10)..p(70)], &after[p(10)..p(70)]);
    }
    assert_eq!(std::fs::read(&source).unwrap(), bytes);
    for path in [&source, &dir.path().join("Alias.pdf")] {
        if path != &source {
            std::fs::hard_link(&source, path).unwrap();
        }
        let task = window.enhanced_target(ticket.clone(), epoch, Ok(Some(path.clone())));
        assert!(all_outputs(task).is_empty());
        assert!(window.notice().unwrap().contains("new filename"));
    }
    let target = dir.path().join("Enhanced.pdf");
    let done = all_outputs(window.enhanced_target(ticket.clone(), epoch, Ok(Some(target.clone()))));
    receive_export(&mut window, done);
    assert!(
        reopened_screen(&target) == after,
        "reopened preview or full image differs"
    );
    assert_eq!(window.save_state(), SaveState::Owed);
    let _ = window.toggle_split_view();
    load_display(window.split_viewer.as_mut().unwrap());
    assert_eq!(
        screen(window.split_viewer.as_ref().unwrap(), PaperMode::Original),
        after
    );
    count(&mut window, &|w| w.update(choose(Strength::Strong)));
    assert_eq!(
        screen(window.split_viewer.as_ref().unwrap(), PaperMode::Original),
        screen(window.viewer().unwrap(), PaperMode::Original)
    );
    assert_eq!(
        window.viewer().unwrap().image_edits(0)[0].settings.strength,
        Strength::Strong
    );
    let _ = window.image_action(0, a, ImageAction::Restore, false);
    assert_eq!(
        screen(window.viewer().unwrap(), PaperMode::Original),
        before
    );
    apply(&mut window, a, ImageAction::Sharpen);
    apply(&mut window, b, ImageAction::Sharpen);
    assert!(
        PdfWindow::image_menu(window.viewer().unwrap(), 0, Point::new(28., 35.))
            .unwrap()
            .1
            .multiple
    );
    let _ = window.image_action(0, a, ImageAction::Clear, false);
    assert_eq!(
        screen(window.viewer().unwrap(), PaperMode::Original),
        before
    );
    apply(&mut window, b, ImageAction::Sharpen);
    assert_eq!(window.notice(), Some(SHARPENED_NOTICE));
    let _ = window.shortcut(Action::Undo);
    assert_eq!(window.notice(), None);
    assert_eq!(window.save_state(), SaveState::Saved);
    let closing = all_outputs(window.save_everything());
    assert!(
        closing
            .iter()
            .any(|m| matches!(m, Message::SavedNothing(..)))
    );
    assert!(closing.iter().all(|m| !matches!(m, Message::Saved(..))));
    for m in closing {
        let _ = window.update(m);
    }
    assert_eq!(window.save_state(), SaveState::Saved);
    drop(window);
    assert_eq!(std::fs::read(source).unwrap(), bytes);
}

/// Three pages: a scan cut into two strips, a page of text with a small
/// picture, and a scan in one piece.
fn scans() -> Vec<u8> {
    let stroke = |x: usize| [250_u8, 238, 150, 40, 36, 140, 232, 250][x % 8];
    let half: Vec<u8> = (0..120 * 40).map(|i| stroke(i % 120 + i / 120)).collect();
    let whole: Vec<u8> = (0..120 * 80).map(|i| stroke(i % 120 + i / 120)).collect();
    let image = |w: usize, h: usize, data: &[u8]| {
        stream_object(
            &format!(
                "/Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceGray /BitsPerComponent 8"
            ),
            data,
        )
    };
    let page = |contents: usize| {
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 240 160] /Resources << /Font << /F 6 0 R >> /XObject << /A 7 0 R /B 8 0 R /C 9 0 R >> >> /Contents {contents} 0 R >>").into_bytes()
    };
    // The second half goes on where the first one stops.
    let next: Vec<u8> = (0..120 * 40)
        .map(|i| stroke(i % 120 + i / 120 + 40))
        .collect();
    assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>".to_vec(),
        page(10),
        page(11),
        page(12),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        image(120, 40, &half),
        image(120, 40, &next),
        image(120, 80, &whole),
        stream_object(
            "",
            b"q 240 0 0 80 0 80 cm /A Do Q q 240 0 0 80 0 0 cm /B Do Q",
        ),
        stream_object(
            "",
            b"BT /F 14 Tf 20 120 Td (Typed text) Tj ET q 60 0 0 40 20 20 cm /C Do Q",
        ),
        stream_object("", b"q 240 0 0 160 0 0 cm /C Do Q"),
    ])
}

fn sharpened_pages(w: &PdfWindow) -> Vec<(usize, usize)> {
    (w.viewer().unwrap().enhancements.iter())
        .map(|(page, edits)| (*page, edits.len()))
        .collect()
}

#[test]
fn all_scanned_pages_sharpen_as_one_change_and_strips_join() {
    let (_dir, path, mut w) = open_pdf("Scan.pdf", &scans());
    // One strip was clicked. Its other half belongs to it.
    let (id, _) = PdfWindow::image_menu(w.viewer().unwrap(), 0, Point::new(50., 30.)).unwrap();
    let task = w.image_action(0, id, ImageAction::Sharpen, false);
    settle(&mut w, task);
    assert_eq!(sharpened_pages(&w), [(0, 2)]);
    let _ = w.shortcut(Action::Undo).unwrap();

    let task = w.update(Message::Sharpen(Step::AllScans));
    settle(&mut w, task);
    assert_eq!(
        sharpened_pages(&w),
        [(0, 2), (2, 1)],
        "not the page of text"
    );
    assert_eq!(w.notice(), Some("Sharpened 2 pages. Press ⌘Z to undo."));
    let task = w.save_everything();
    settle(&mut w, task);
    assert_eq!(w.save_state(), SaveState::Saved, "{:?}", w.notice());
    let saved = MupdfEngine.open(&path).unwrap();
    let pixels = |page: usize| {
        let area = PixelRect {
            x: 0,
            y: 0,
            width: 480,
            height: 320,
        };
        saved
            .display(page)
            .unwrap()
            .render(2., area)
            .unwrap()
            .pixels
    };
    // Page 3 holds the same picture in one piece. Away from the outer
    // edges the strips must look exactly like it, also where they meet.
    let (strips, whole) = (pixels(0), pixels(2));
    let worst = (strips.iter().zip(&whole))
        .map(|(a, b)| a.abs_diff(*b))
        .max();
    assert!(worst.unwrap() <= 2, "{worst:?}");

    // One Undo takes both pages back.
    let _ = w.shortcut(Action::Undo).unwrap();
    assert!(sharpened_pages(&w).is_empty());
}

#[test]
fn closing_and_printing_wait_for_every_scanned_page() {
    for stopped in [false, true] {
        let (_dir, path, mut w) = open_pdf("Scan.pdf", &scans());
        let before = reopened_screen(&path);
        assert_eq!(w.save_state(), SaveState::Saved);
        let mut replies = all_outputs(w.update(Message::Sharpen(Step::AllScans)));
        assert_eq!(w.save_state(), SaveState::Saving, "closing waits");
        assert!(w.is_settled(), "a rename need not wait");
        let _ = w.print();
        for _page in 0..3 {
            assert_eq!(w.save_state(), SaveState::Saving);
            assert!(!w.share_status().permits(true));
            assert_eq!(w.leaving.len(), 1, "the print waits");
            assert_eq!(replies.len(), 1);
            let next = if stopped {
                Message::Sharpen(Step::StopScans)
            } else {
                replies.remove(0)
            };
            replies = all_outputs(w.update(next));
            if stopped {
                break;
            }
        }
        assert!(!w.arriving());
        assert!(w.leaving.is_empty());
        let (prints, others): (Vec<_>, Vec<_>) =
            (replies.into_iter()).partition(|reply| matches!(reply, Message::PrintReady(Ok(_), _)));
        assert_eq!(prints.len(), 1, "the print goes on by itself");
        // Not handed on: that would open the window of the Mac for printing.
        drop(prints);
        for reply in others {
            let task = w.update(reply);
            settle(&mut w, task);
        }
        let task = w.save_everything();
        settle(&mut w, task);
        assert_eq!(w.save_state(), SaveState::Saved, "{:?}", w.notice());
        assert_eq!(reopened_screen(&path) == before, stopped);
    }
}

#[test]
fn stopping_the_scans_changes_nothing_and_own_choices_stay() {
    let (_dir, _, mut w) = open_pdf("Scan.pdf", &scans());
    let first = w.update(Message::Sharpen(Step::AllScans));
    let replies = all_outputs(first);
    let _ = w.update(Message::Sharpen(Step::StopScans));
    for reply in replies {
        let task = w.update(reply);
        settle(&mut w, task);
    }
    assert!(sharpened_pages(&w).is_empty());
    assert_eq!(w.save_state(), SaveState::Saved);

    let (id, _) = PdfWindow::image_menu(w.viewer().unwrap(), 0, Point::new(50., 30.)).unwrap();
    let task = w.image_action(0, id, ImageAction::Sharpen, false);
    settle(&mut w, task);
    let task = w.update(choose(Strength::Max));
    settle(&mut w, task);
    let _ = w.update(Message::Overflow(None));
    let task = w.update(Message::Sharpen(Step::AllScans));
    settle(&mut w, task);
    assert_eq!(sharpened_pages(&w), [(0, 2), (2, 1)]);
    let strengths = |page| {
        let edits = w.viewer().unwrap().image_edits(page);
        edits
            .iter()
            .map(|e| e.settings.strength)
            .collect::<Vec<_>>()
    };
    assert_eq!(strengths(0), [Strength::Max; 2]);
    assert_eq!(strengths(2), [Strength::Standard]);
}

#[test]
fn compare_draws_the_original_and_the_file_never_hears_of_it() {
    let (_dir, path, mut w) = open_pdf("Figure.pdf", &fixture());
    let shown = |w: &PdfWindow| {
        let v = w.viewer().unwrap();
        preview_then_screen(&*paper::screen_images(
            v.image_display(0).unwrap(),
            PaperMode::Original,
            v.screen_edits(0),
        ))
    };
    let before = shown(&w);
    let (id, _) = PdfWindow::image_menu(w.viewer().unwrap(), 0, Point::new(28., 35.)).unwrap();
    let task = w.image_action(0, id, ImageAction::Sharpen, false);
    settle(&mut w, task);
    let after = shown(&w);
    assert_ne!(before, after);
    let compare = |on| Message::Sharpen(Step::Panel(panel::Event::Before(on)));
    let changes = w.viewer().unwrap().edits_sent();
    let task = w.update(compare(true));
    settle(&mut w, task);
    assert_eq!(shown(&w), before);
    // Saving meanwhile writes the sharpened picture.
    let task = w.save_everything();
    settle(&mut w, task);
    assert_eq!(reopened_screen(&path), after);
    assert_eq!(w.save_state(), SaveState::Saved);
    let task = w.update(compare(false));
    settle(&mut w, task);
    assert_eq!(shown(&w), after);
    // Closing the panel ends it too, however it closes.
    let task = w.update(compare(true));
    settle(&mut w, task);
    assert_eq!(shown(&w), before);
    let task = w.update(Message::Overflow(None));
    settle(&mut w, task);
    assert_eq!(shown(&w), after);
    assert_eq!(w.viewer().unwrap().edits_sent(), changes);
}

#[test]
fn a_panel_opened_from_the_second_pane_closes_with_it() {
    let (_dir, _, mut w) = open_pdf("Figure.pdf", &fixture());
    let (id, _) = PdfWindow::image_menu(w.viewer().unwrap(), 0, Point::new(28., 35.)).unwrap();
    let _ = w.toggle_split_view();
    load_display(w.split_viewer.as_mut().unwrap());
    let task = w.image_action(0, id, ImageAction::Sharpen, true);
    settle(&mut w, task);
    assert!(w.open_panel().is_some());
    let _ = w.toggle_split_view();
    assert!(w.open_panel().is_none() && w.overflow.is_none());
    // One opened from the first pane stays.
    let task = w.image_action(0, id, ImageAction::Sharpen, false);
    settle(&mut w, task);
    let _ = w.toggle_split_view();
    let _ = w.toggle_split_view();
    assert!(w.open_panel().is_some());
}

#[test]
fn the_last_of_several_quick_choices_wins_and_each_command_opens_one_panel() {
    let (_dir, _, mut w) = open_pdf("Figure.pdf", &fixture());
    // The menu bar, ⋯ and a shortcut mean the page in view.
    let first = w
        .shortcut(Action::Sharpen)
        .expect("a command of this window");
    assert_eq!(sharpened_pages(&w), [(0, 2)], "both pictures on it");
    let slow = all_outputs(first);
    for strength in [Strength::Subtle, Strength::Strong, Strength::Max] {
        let _ = w.update(choose(strength));
    }
    for reply in slow {
        let task = w.update(reply);
        settle(&mut w, task);
    }
    let edits = w.viewer().unwrap().image_edits(0);
    assert!(edits.iter().all(|e| e.settings.strength == Strength::Max));
    // The choices in between never became steps to undo.
    let _ = w.shortcut(Action::Undo).unwrap();
    let edits = w.viewer().unwrap().image_edits(0);
    assert!(
        edits
            .iter()
            .all(|e| e.settings.strength == Strength::Standard)
    );
    let _ = w.shortcut(Action::Undo).unwrap();
    assert!(sharpened_pages(&w).is_empty());

    // A page without pictures says so.
    let text = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 160 80] >>".to_vec(),
    ]);
    let (_dir, _, mut w) = open_pdf("Text.pdf", &text);
    let task = w
        .shortcut(Action::Sharpen)
        .expect("a command of this window");
    settle(&mut w, task);
    assert_eq!(
        w.notice(),
        Some("There is no picture on this page to sharpen.")
    );
    assert_eq!(w.save_state(), SaveState::Saved);
}

/// A sharpened figure is owed to the file like any edit. Rename writes it
/// instead of waiting for a save nobody began.
#[test]
fn rename_writes_a_sharpened_figure_first() {
    let (_dir, path, mut w) = open_pdf("Figure.pdf", &fixture());
    let (id, _) = PdfWindow::image_menu(w.viewer().unwrap(), 0, Point::new(28., 35.)).unwrap();
    let sharpen = w.image_action(0, id, ImageAction::Sharpen, false);
    drain(&mut w, sharpen);
    assert!(!w.is_settled());
    let expected = screen(w.viewer().unwrap(), PaperMode::Original);
    let write = w.write_owed_for_rename();
    drain(&mut w, write);
    assert!(w.is_settled());
    assert_eq!(reopened_screen(&path), expected);
}

mod exports;

#[test]
fn a_strength_chosen_during_the_last_check_is_kept_when_the_panel_closes() {
    let (_dir, _, mut w) = open_pdf("Figure.pdf", &fixture());
    let first = w.shortcut(Action::Sharpen).unwrap();
    let next = w.update(choose(Strength::Max));
    let closed = w.update(Message::Overflow(None));
    assert!(w.open_panel().is_none());
    assert_eq!(w.save_state(), SaveState::Saving);
    settle(&mut w, Task::batch([first, next, closed]));
    let edits = w.viewer().unwrap().image_edits(0);
    assert!(!edits.is_empty());
    assert!(edits.iter().all(|e| e.settings.strength == Strength::Max));
}

#[test]
fn restore_and_undo_also_take_back_a_strength_that_still_waits() {
    for undo in [false, true] {
        let (_dir, _, mut w) = open_pdf("Figure.pdf", &fixture());
        let first = w.shortcut(Action::Sharpen).unwrap();
        let next = w.update(choose(Strength::Max));
        let back = if undo {
            w.shortcut(Action::Undo).unwrap()
        } else {
            w.update(Message::Sharpen(Step::Restore))
        };
        settle(&mut w, Task::batch([first, next, back]));
        assert!(sharpened_pages(&w).is_empty(), "undo: {undo}");
        assert_eq!(w.save_state(), SaveState::Saved);
    }
}

#[test]
fn page_commands_take_the_strength_the_panel_shows() {
    let strengths = |w: &PdfWindow, page| -> Vec<_> {
        let edits = w.viewer().unwrap().image_edits(page).iter();
        edits.map(|e| e.settings.strength).collect()
    };
    let click = |w: &mut PdfWindow, point| {
        let (id, _) = PdfWindow::image_menu(w.viewer().unwrap(), 0, point).unwrap();
        w.image_action(0, id, ImageAction::Sharpen, false)
    };
    let (_dir, _, mut w) = open_pdf("Figure.pdf", &fixture());
    let first = click(&mut w, Point::new(28., 35.));
    let next = w.update(choose(Strength::Max));
    let whole = w.update(Message::Sharpen(Step::WholePage));
    settle(&mut w, Task::batch([first, next, whole]));
    assert_eq!(strengths(&w, 0), [Strength::Max; 2]);

    let (_dir, _, mut w) = open_pdf("Scan.pdf", &scans());
    let first = click(&mut w, Point::new(50., 30.));
    let next = w.update(choose(Strength::Max));
    let all = w.update(Message::Sharpen(Step::AllScans));
    settle(&mut w, Task::batch([first, next, all]));
    assert_eq!(strengths(&w, 0), [Strength::Max; 2]);
    assert_eq!(strengths(&w, 2), [Strength::Max]);
}

#[test]
fn a_page_change_ends_the_run_through_the_scans_and_says_so() {
    for during in [true, false] {
        let (_dir, _, mut w) = open_pdf("Scan.pdf", &scans());
        let run = w.update(Message::Sharpen(Step::AllScans));
        let turn = w.viewer_mut().unwrap().rotate_pages(1);
        let turn = turn.map(Message::Viewer);
        let order = if during { [run, turn] } else { [turn, run] };
        for task in order {
            settle(&mut w, task);
        }
        assert!(w.scans.is_none(), "during: {during}");
        assert!(sharpened_pages(&w).is_empty());
        assert!(w.notice().unwrap().contains("stopped sharpening"));
        let again = w.update(Message::Sharpen(Step::AllScans));
        settle(&mut w, again);
        assert_eq!(sharpened_pages(&w), [(0, 2), (2, 1)]);
    }
}

#[test]
fn a_file_replaced_by_another_program_closes_the_panel_and_ends_the_run() {
    let (dir, path, mut w) = open_pdf("Scan.pdf", &scans());
    let sharpen = w.shortcut(Action::Sharpen).unwrap();
    settle(&mut w, sharpen);
    let save = w.save_everything();
    settle(&mut w, save);
    assert_eq!(w.save_state(), SaveState::Saved);
    assert!(w.open_panel().is_some());
    let run = w.update(Message::Sharpen(Step::AllScans));
    let other = dir.path().join("other.pdf");
    std::fs::write(&other, scans()).unwrap();
    std::fs::rename(&other, &path).unwrap();
    let opened = test_output(w.update(Message::FileChangedOnDisk));
    let _ = w.update(opened);
    assert!(sharpened_pages(&w).is_empty(), "the new file is shown");
    assert!(w.sharpen.is_none() && w.overflow.is_none());
    assert!(w.scans.is_none());
    settle(&mut w, run);
    assert!(sharpened_pages(&w).is_empty());
}

#[test]
fn scans_that_all_failed_are_counted_not_denied() {
    let (_dir, _, mut w) = open_pdf("Scan.pdf", &scans());
    let mut task = w.update(Message::Sharpen(Step::AllScans));
    while let Some(mut message) = all_outputs(task).pop() {
        if let Message::Sharpen(Step::Scanned(.., result)) = &mut message {
            *result = Err("no".into());
        }
        task = w.update(message);
    }
    assert_eq!(w.notice(), Some("Cove couldn’t sharpen 3 pages."));
}

#[test]
fn a_stopped_run_adds_nothing_to_the_next_one() {
    let (_dir, _, mut w) = open_pdf("Scan.pdf", &scans());
    let first = w.update(Message::Sharpen(Step::AllScans));
    let _ = w.update(Message::Sharpen(Step::StopScans));
    let v = w.viewer_mut().unwrap();
    let last = flatten(block_on(v.handle.display(2))).unwrap();
    let _ = v.update(PdfMessage::DisplayReady(2, Some(SharedDisplay(last))));
    let open = w.open_sharpen(2, None, false);
    settle(&mut w, open);
    let strong = w.update(choose(Strength::Max));
    settle(&mut w, strong);
    let second = w.update(Message::Sharpen(Step::AllScans));
    settle(&mut w, first);
    settle(&mut w, second);
    assert_eq!(sharpened_pages(&w), [(0, 2), (2, 1)]);
    let edits = w.viewer().unwrap().image_edits(0);
    assert!(edits.iter().all(|e| e.settings.strength == Strength::Max));
}

#[test]
fn a_page_not_read_yet_is_read_before_anyone_says_it_has_no_picture() {
    super::super::save_tests::isolate_stores();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Figure.pdf");
    std::fs::write(&path, fixture()).unwrap();
    let (mut w, opening) = PdfWindow::open(path);
    let _ = w.update(test_output(opening));
    assert!(w.viewer().unwrap().image_display(0).is_none());
    let sharpen = w.shortcut(Action::Sharpen).unwrap();
    assert_eq!(w.notice(), None);
    assert_eq!(w.save_state(), SaveState::Saving, "closing waits for it");
    settle(&mut w, sharpen);
    assert_eq!(sharpened_pages(&w), [(0, 2)]);
    assert!(w.open_panel().is_some());
    assert!(!w.arriving());
}
