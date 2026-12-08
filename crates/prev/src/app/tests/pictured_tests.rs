use super::super::preview_open::{CHECKS, Stage};
use super::*;
use iced::futures::{StreamExt, executor::block_on};
use prev::preview_helper::{Identity, Snapshot};
use sha2::{Digest, Sha256};

fn fixture(name: &str) -> (tempfile::TempDir, Prev, start::preview::Key, Snapshot) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join(name);
    if name.ends_with(".pdf") {
        let bitmap = prev_pdf::engine::Bitmap {
            width: 4,
            height: 4,
            pixels: [10, 20, 30, 255].repeat(16),
        };
        std::fs::write(
            &path,
            prev_pdf::image_page_document(&bitmap, prev_pdf::geometry::Size::new(200., 300.))
                .unwrap(),
        )
        .unwrap();
    } else {
        std::fs::write(&path, PIXEL).unwrap()
    }
    let (mut prev, key) = listing(&path);
    let snap = Snapshot {
        file: key.identity,
        hash: Some(Sha256::digest(std::fs::read(&path).unwrap()).into()),
        folders: vec![Identity::of(
            &std::fs::metadata(path.parent().unwrap()).unwrap(),
        )],
    };
    let _ = prev.previews.want([key.clone()]);
    let _ = prev.previews.made(
        key.clone(),
        Some(key.clone()),
        start::preview::Made::Picture(
            iced::widget::image::Handle::from_rgba(1, 1, vec![10, 20, 30, 255]),
            snap.hash,
            0,
        ),
        true,
    );
    assert!(prev.pictures().of(&prev.recent_files[0]).is_some());
    (dir, prev, key, snap)
}

fn reply(path: &Path, chain: bool, s: Option<Snapshot>) {
    CHECKS.with_borrow_mut(|q| {
        let i = q
            .iter()
            .position(|(p, c, _)| p == path && *c == chain)
            .expect("expected check scheduled");
        q.remove(i).2.send(s).unwrap()
    });
}
fn next(task: Task<Message>, accept: impl Fn(&Message) -> bool) -> Message {
    let mut stream = iced_runtime::task::into_stream(task).unwrap();
    block_on(async {
        while let Some(action) = stream.next().await {
            if let iced_runtime::Action::Output(m) = action
                && accept(&m)
            {
                return m;
            }
        }
        panic!("missing message")
    })
}
fn click(p: &mut Prev, k: &start::preview::Key, s: &Snapshot) -> Task<Message> {
    p.update(Message::StartOpenShown(k.clone(), s.hash))
}
fn after_click(
    p: &mut Prev,
    k: &start::preview::Key,
    s: &Snapshot,
    task: Task<Message>,
) -> Task<Message> {
    reply(&k.path, true, Some(s.clone()));
    let reply = next(task, |m| matches!(m, Message::ClickChecked(..)));
    let before = p.open_batch_id;
    let opened = p.update(reply);
    if p.open_batch_id == before {
        opened
    } else {
        tab_open::finish_probes(p, opened)
    }
}
fn image_loaded(task: Task<Message>) -> Message {
    next(task, |m| {
        matches!(
            m,
            Message::Image(_, image_window::Message::Loaded(0, _, Ok(_)))
        )
    })
}
fn finish(p: &mut Prev, k: &start::preview::Key, s: Option<Snapshot>, task: Task<Message>) {
    reply(&k.path, true, s);
    let m = next(task, |m| {
        matches!(m, Message::OpenChecked(_, Stage::Loaded, _))
    });
    let _ = p.update(m);
}

#[test]
fn one_click_uses_the_tile_loader_and_a_duplicate_does_not_open_another_window() {
    let (_dir, mut p, k, s) = fixture("student.png");
    let first = click(&mut p, &k, &s);
    let _ = click(&mut p, &k, &s);
    assert_eq!(p.checking_clicks.len(), 1);
    assert_eq!(CHECKS.with_borrow(Vec::len), 1);
    let opening = after_click(&mut p, &k, &s, first);
    let msg = image_loaded(opening);
    let id = p.tab_showing(&k.path).unwrap();
    assert!(matches!(&msg,Message::Image(w,image_window::Message::Loaded(0,_,Ok(_))) if *w==id));
    let loaded = p.update(msg);
    finish(&mut p, &k, Some(s), loaded);
    assert!(
        p.tab(id).unwrap().preview_open.is_none() && p.tab(id).unwrap().preview_notice.is_none()
    );
    let _ = p.update(Message::External(External::OpenPaths(vec![k.path.clone()])));
    assert_eq!(p.windows.len(), 2);
    assert!(CHECKS.with_borrow(Vec::is_empty));
}

#[test]
fn a_stale_picture_opens_nothing_and_the_tile_opens_the_replacement() {
    for same_identity in [true, false] {
        let (_dir, mut p, k, s) = fixture("student.png");
        let task = click(&mut p, &k, &s);
        let mut changed = s.clone();
        if same_identity {
            changed.hash.as_mut().unwrap()[0] ^= 1
        } else {
            changed.file.inode += 1
        }
        let recheck = after_click(&mut p, &k, &changed, task);
        let keys = next(recheck, |m| matches!(m, Message::StartRechecked(..)));
        let _ = p.update(keys);
        assert_eq!(p.previews.running(), [(k.clone(), false)]);
        assert!(p.tab_showing(&k.path).is_none());
        assert!(p.previews.tile_revealed(&k.path));
        let probe = p.update(Message::External(External::OpenPaths(vec![k.path.clone()])));
        let opening = tab_open::finish_probes(&mut p, probe);
        let _ = image_loaded(opening);
        let w = p.tab(p.tab_showing(&k.path).unwrap()).unwrap();
        assert!(w.preview_open.is_none() && w.preview_notice.is_none());
        assert!(CHECKS.with_borrow(Vec::is_empty));
    }
}

#[test]
fn two_open_windows_keep_their_checks_after_the_switch_turns_off() {
    let (_dir, mut p, k, a) = fixture("first.png");
    let (_other, _, j, b) = fixture("second.png");
    p.recent_files.push(start::RecentFile {
        modified: None,
        path: j.path.clone(),
        preview: Some(j.clone()),
    });
    let first = click(&mut p, &k, &a);
    let second = click(&mut p, &j, &b);
    let first = after_click(&mut p, &k, &a, first);
    let second = after_click(&mut p, &j, &b, second);
    let (wa, wb) = (
        p.tab_showing(&k.path).unwrap(),
        p.tab_showing(&j.path).unwrap(),
    );
    p.recent_previews = false;
    let _ = p.previews_switched();
    let second = p.update(image_loaded(second));
    let first = p.update(image_loaded(first));
    let mut changed = b;
    changed.folders[0].changed.1 += 1;
    finish(&mut p, &j, Some(changed), second);
    finish(&mut p, &k, Some(a), first);
    assert_eq!(
        p.tab(wb).unwrap().preview_notice,
        Some(prev::fl!("app-changed-while-opening"))
    );
    assert!(p.tab(wa).unwrap().preview_notice.is_none());
    let _ = p.update(Message::NoticeExpired(
        wb,
        prev::fl!("app-changed-while-opening"),
    ));
    assert!(p.tab(wb).unwrap().preview_notice.is_some());
    let _ = p.update(Message::DismissPreviewNotice(wb));
    assert!(p.tab(wb).unwrap().preview_notice.is_none());
}

#[test]
fn open_failure_timeout_and_check_read_failure_report_in_the_bound_window() {
    for how in ["failure", "timeout", "read"] {
        let (_dir, mut p, k, s) = fixture("student.png");
        let task = click(&mut p, &k, &s);
        let opening = after_click(&mut p, &k, &s, task);
        let id = p.tab_showing(&k.path).unwrap();
        match how {
            "failure" => {
                // The image's own load, failing.
                let Message::Image(_, image_window::Message::Loaded(_, load, _)) =
                    image_loaded(opening)
                else {
                    unreachable!()
                };
                let _ = p.update(Message::Image(
                    id,
                    image_window::Message::Loaded(0, load, Err("read failed".into())),
                ));
            }
            "timeout" => {
                let _ = p.update(Message::OpenTimedOut(id));
            }
            _ => {
                let task = p.update(image_loaded(opening));
                finish(&mut p, &k, None, task);
            }
        }
        assert!(p.tab(id).unwrap().preview_notice.is_some(), "{how}");
    }
}

#[test]
fn password_prompt_checks_now_and_waits_for_unlock_before_watching_the_page() {
    use prev_pdf::engine::{Engine, ExportOptions};
    let (_dir, mut p, k, s) = fixture("student.pdf");
    let click = click(&mut p, &k, &s);
    let mut doc = prev_pdf::mupdf_engine::MupdfEngine.open(&k.path).unwrap();
    let encrypted = doc
        .export(&ExportOptions {
            password: Some("fixture".into()),
            reduce: None,
            pages: None,
            flatten: false,
        })
        .unwrap();
    drop(doc);
    std::fs::write(&k.path, encrypted).unwrap();
    let opening = after_click(&mut p, &k, &s, click);
    let id = p.tab_showing(&k.path).unwrap();
    let message = next(opening, |m| {
        matches!(
            m,
            Message::Pdf(
                _,
                pdf_window::Message::Opened(Ok(prev_pdf::worker::Opened::NeedsPassword))
            )
        )
    });
    let task = p.update(message);
    // Supply a successful S2 here to exercise the password-wait state;
    // production sees the actual changed bytes in the separate helper test.
    finish(&mut p, &k, Some(s), task);
    let _ = p.update(Message::OpenTimedOut(id));
    assert!(
        p.tab(id).unwrap().preview_open.is_some() && p.tab(id).unwrap().preview_notice.is_none()
    );
    for (password, ok) in [("wrong", false), ("fixture", true)] {
        let _ = p.update(Message::Pdf(
            id,
            pdf_window::Message::PasswordChanged(password.into()),
        ));
        let auth = p.update(Message::Pdf(id, pdf_window::Message::SubmitPassword));
        let unlocked = next(auth, |m| {
            matches!(m, Message::Pdf(_, pdf_window::Message::Unlocked(_)))
        });
        assert_eq!(
            matches!(
                &unlocked,
                Message::Pdf(_, pdf_window::Message::Unlocked(Ok(Some(_))))
            ),
            ok
        );
        let _ = p.update(unlocked);
    }
    assert!(CHECKS.with_borrow(Vec::is_empty));
}

#[test]
fn switch_off_or_plain_tile_click_never_schedules_a_check() {
    for on in [false, true] {
        let (_dir, mut p, k, _) = fixture("student.png");
        p.recent_previews = on;
        let probe = p.update(Message::External(External::OpenPaths(vec![k.path.clone()])));
        let opening = tab_open::finish_probes(&mut p, probe);
        let msg = image_loaded(opening);
        let _ = p.update(msg);
        let id = p.tab_showing(&k.path).unwrap();
        assert!(p.tab(id).unwrap().preview_open.is_none());
        assert!(CHECKS.with_borrow(Vec::is_empty));
    }
}

#[test]
fn page_zero_draw_starts_one_s3_and_an_in_place_change_is_reported() {
    for (old_zoom, change) in [(false, "hash"), (true, "inode"), (false, "none")] {
        check_first_draw(old_zoom, change);
    }
}

fn check_first_draw(old_zoom: bool, change: &str) {
    use iced::advanced::renderer::Headless;
    use iced::futures::FutureExt;
    use iced_runtime::user_interface::UserInterface;
    use prev::pdf::viewer::PdfMessage;
    let (_dir, mut p, k, s) = fixture("student.pdf");
    let click = click(&mut p, &k, &s);
    let opening = after_click(&mut p, &k, &s, click);
    let id = p.tab_showing(&k.path).unwrap();
    let ready = next(opening, |m| {
        matches!(m, Message::Pdf(_, pdf_window::Message::Opened(Ok(_))))
    });
    let task = p.update(ready);
    reply(&k.path, true, Some(s.clone()));
    let mut stream = iced_runtime::task::into_stream(task).unwrap();
    block_on(async {
        while let Some(a) = stream.next().await {
            if let iced_runtime::Action::Output(m @ Message::OpenChecked(_, Stage::Loaded, true)) =
                a
            {
                let _ = p.update(m);
                return;
            }
        }
        panic!("no S2")
    });
    p.recent_previews = false;
    let _ = p.previews_switched();
    let mut renderer = block_on(iced::Renderer::new(
        ui::font::TEXT,
        iced::Pixels(16.),
        Some("tiny-skia"),
    ))
    .unwrap();
    let mut draw = |app: &Prev| {
        let mut ui = UserInterface::build(
            app.view(app.locate(id).unwrap().0),
            Size::new(800., 700.),
            Default::default(),
            &mut renderer,
        );
        ui.draw(
            &mut renderer,
            &iced::Theme::Light,
            &Default::default(),
            iced::mouse::Cursor::Unavailable,
        );
    };
    let _ = p.update(Message::Pdf(
        id,
        pdf_window::Message::Viewer(PdfMessage::ViewChanged(prev::pdf::layout::Area {
            x: 0.,
            y: 0.,
            width: 800.,
            height: 700.,
        })),
    ));
    draw(&p);
    let poll = |stream: &mut iced::futures::stream::BoxStream<
        '_,
        iced_runtime::Action<Message>,
    >| { while matches!(stream.next().now_or_never(), Some(Some(_))) {} };
    poll(&mut stream);
    assert!(CHECKS.with_borrow(Vec::is_empty), "blank page counted");
    let pixels = iced::widget::image::Handle::from_rgba(1, 1, vec![10, 20, 30, 255]);
    let message = if old_zoom {
        PdfMessage::TileReady(
            prev::pdf::viewer::TileKey {
                page: 0,
                generation: 0,
                scale: 1,
                x: 0,
                y: 0,
            },
            prev_pdf::worker::Ticket::new(),
            Some((pixels, 4)),
        )
    } else {
        PdfMessage::PreviewReady(0, 0, Some(pixels))
    };
    let _ = p.update(Message::Pdf(id, pdf_window::Message::Viewer(message)));
    poll(&mut stream);
    assert!(
        CHECKS.with_borrow(Vec::is_empty),
        "pixels arrived but no draw"
    );
    draw(&p);
    draw(&p);
    poll(&mut stream);
    assert_eq!(CHECKS.with_borrow(Vec::len), 1);
    let mut result = s;
    result.folders.clear(); // S3 only checks the file.
    match change {
        "hash" => result.hash.as_mut().unwrap()[0] ^= 1,
        "inode" => result.file.inode += 1,
        _ => {}
    }
    reply(&k.path, false, Some(result));
    let answer = block_on(async {
        while let Some(a) = stream.next().await {
            if let iced_runtime::Action::Output(m @ Message::OpenChecked(_, Stage::Drawn, _)) = a {
                return m;
            }
        }
        panic!("no S3")
    });
    assert!(matches!(&answer,Message::OpenChecked(_,Stage::Drawn,ok) if *ok==(change=="none")));
    let _ = p.update(answer);
    assert!(p.tab(id).unwrap().preview_open.is_none());
    assert_eq!(
        p.tab(id).unwrap().preview_notice.is_some(),
        change != "none"
    );
}

#[test]
fn reopened_nonzero_page_resolves_first_draw_without_false_toast() {
    use iced::advanced::renderer::Headless;
    use iced::advanced::widget::operation;
    use iced::futures::FutureExt;
    use iced_runtime::user_interface::UserInterface;
    use prev::pdf::viewer::PdfMessage;

    // Build a 10-page PDF where Page 0 is completely off-screen when viewing Page 7.
    let mut objects = vec![b"<< /Type /Catalog /Pages 2 0 R >>".to_vec()];
    let kids = (3..13)
        .map(|n| format!("{n} 0 R"))
        .collect::<Vec<_>>()
        .join(" ");
    objects.push(format!("<< /Type /Pages /Kids [{kids}] /Count 10 >>").into_bytes());
    objects.extend((3..13).map(|_| {
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] >>".to_vec()
    }));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("study-guide.pdf");
    std::fs::write(&path, crate::app::save_tests::fixture::assemble_pdf(&objects)).unwrap();
    let (mut p, k) = listing(&path);
    let s = Snapshot {
        file: k.identity,
        hash: Some(Sha256::digest(std::fs::read(&path).unwrap()).into()),
        folders: vec![Identity::of(
            &std::fs::metadata(path.parent().unwrap()).unwrap(),
        )],
    };
    let _ = p.previews.want([k.clone()]);
    let _ = p.previews.made(
        k.clone(),
        Some(k.clone()),
        start::preview::Made::Picture(
            iced::widget::image::Handle::from_rgba(1, 1, vec![10, 20, 30, 255]),
            s.hash,
            0,
        ),
        true,
    );
    let click = click(&mut p, &k, &s);
    let opening = after_click(&mut p, &k, &s, click);
    let id = p.tab_showing(&k.path).unwrap();
    let ready = next(opening, |m| {
        matches!(m, Message::Pdf(_, pdf_window::Message::Opened(Ok(_))))
    });
    let task = p.update(ready);
    reply(&k.path, true, Some(s.clone()));
    let mut stream = iced_runtime::task::into_stream(task).unwrap();
    block_on(async {
        while let Some(a) = stream.next().await {
            if let iced_runtime::Action::Output(m @ Message::OpenChecked(_, Stage::Loaded, true)) =
                a
            {
                let _ = p.update(m);
                return;
            }
        }
        panic!("no S2")
    });
    p.recent_previews = false;
    let _ = p.previews_switched();

    // Jump to restored Page 7 (index 6) so Page 0 is completely off-screen.
    let _ = p.update(Message::Pdf(
        id,
        pdf_window::Message::Viewer(PdfMessage::GoTo {
            page: 6,
            point: None,
        }),
    ));
    let (target_y, canvas_id) = match &p.tab(id).unwrap().content {
        Content::Document(doc) => {
            let pdf = doc.pdf.as_ref().unwrap();
            (
                pdf.viewer().unwrap().layout.page_area(6).unwrap().y,
                pdf.canvas_id(),
            )
        }
        _ => panic!("expected pdf tab"),
    };
    let _ = p.update(Message::Pdf(
        id,
        pdf_window::Message::Viewer(PdfMessage::ViewChanged(prev::pdf::layout::Area {
            x: 0.,
            y: target_y,
            width: 800.,
            height: 700.,
        })),
    ));
    // Deliver pixels ONLY for Page 6 (Page 0 has zero pixels).
    let pixels = iced::widget::image::Handle::from_rgba(1, 1, vec![10, 20, 30, 255]);
    let _ = p.update(Message::Pdf(
        id,
        pdf_window::Message::Viewer(PdfMessage::PreviewReady(6, 0, Some(pixels))),
    ));

    let mut renderer = block_on(iced::Renderer::new(
        ui::font::TEXT,
        iced::Pixels(16.),
        Some("tiny-skia"),
    ))
    .unwrap();
    let mut ui = UserInterface::build(
        p.view(p.locate(id).unwrap().0),
        Size::new(800., 700.),
        Default::default(),
        &mut renderer,
    );
    // Scroll the canvas scrollable to Page 6 so the draw viewport matches restored Page 6.
    let mut op = operation::scrollable::scroll_to(
        canvas_id,
        operation::scrollable::AbsoluteOffset {
            x: Some(0.0),
            y: Some(target_y),
        },
    );
    ui.operate(&renderer, &mut op);
    ui.draw(
        &mut renderer,
        &iced::Theme::Light,
        &Default::default(),
        iced::mouse::Cursor::Unavailable,
    );
    drop(ui);
    while matches!(stream.next().now_or_never(), Some(Some(_))) {}
    assert_eq!(
        CHECKS.with_borrow(Vec::len),
        1,
        "drawing restored Page 6 must resolve first_draw without timing out into false file-changed toast"
    );
    let mut clean = s;
    clean.folders.clear();
    reply(&k.path, false, Some(clean));
    let answer = block_on(async {
        while let Some(a) = stream.next().await {
            if let iced_runtime::Action::Output(m @ Message::OpenChecked(_, Stage::Drawn, _)) = a {
                return m;
            }
        }
        panic!("no S3 on restored page")
    });
    assert!(matches!(&answer, Message::OpenChecked(_, Stage::Drawn, true)));
    let _ = p.update(answer);
    assert!(
        p.tab(id).unwrap().preview_notice.is_none(),
        "reopening an unchanged PDF at Page 7 must never show the file-changed toast"
    );
}

#[test]
fn pictured_and_tile_activations_send_the_same_open_and_load_messages() {
    use iced_runtime::{Action, window::Action as WindowAction};
    let mut traces = Vec::new();
    for pictured in [false, true] {
        let (_dir, mut app, key, snap) = fixture("grade.png");
        let start = app.start_windows()[0];
        let task = if pictured {
            let s1 = click(&mut app, &key, &snap);
            after_click(&mut app, &key, &snap, s1)
        } else {
            app.recent_previews = false;
            let _ = app.previews_switched();
            let probe = app.update(Message::External(External::OpenPaths(vec![
                key.path.clone(),
            ])));
            tab_open::finish_probes(&mut app, probe)
        };
        let tab = app.tab_showing(&key.path).unwrap();
        let (doc, _) = app.locate(tab).unwrap();
        let mut stream = iced_runtime::task::into_stream(task).unwrap();
        // Acknowledge the ordinary window action without creating a native window.
        let mut trace = block_on(async {
            let mut events = Vec::new();
            while let Some(action) = stream.next().await {
                match action {
                    Action::Window(WindowAction::Open(id, settings, ack)) => {
                        assert_eq!(id, doc);
                        events.push(format!("open {:?} {:?}", settings.size, settings.min_size));
                        ack.send(id).unwrap();
                    }
                    Action::Window(WindowAction::Close(id)) => {
                        assert_eq!(id, start);
                        events.push("close start".into());
                    }
                    Action::Output(Message::WindowOpened(id)) => {
                        assert_eq!(id, doc);
                        events.push("opened".into());
                    }
                    Action::Output(Message::Image(
                        id,
                        image_window::Message::Loaded(index, _, Ok(img)),
                    )) => {
                        assert_eq!(id, tab);
                        events.push(format!("loaded {index} {}x{}", img.width, img.height));
                    }
                    _ => {}
                }
                if events.len() == 4 {
                    break;
                }
            }
            events
        });
        trace.sort();
        assert_eq!(trace.len(), 4);
        traces.push(trace);
    }
    assert_eq!(traces[0], traces[1]);
}

#[test]
fn s2_requires_the_pictured_identity_and_digest_independently() {
    for same_inode in [true, false] {
        let (_dir, mut app, key, before) = fixture("photo.png");
        let first = click(&mut app, &key, &before);
        let opening = after_click(&mut app, &key, &before, first);
        let loaded = app.update(image_loaded(opening));
        let mut after = before;
        if same_inode {
            after.hash.as_mut().unwrap()[0] ^= 1;
        } else {
            after.file.inode += 1;
        }
        finish(&mut app, &key, Some(after), loaded);
        assert!(
            app.tab(app.tab_showing(&key.path).unwrap())
                .unwrap()
                .preview_notice
                .is_some()
        );
    }
}

/// The message about an out-of-date picture must not move the list: a
/// line added above it once put another file under the pointer for the
/// second click, and started a scrolled list again from its top.
#[test]
fn the_stale_message_leaves_every_row_where_it_was() {
    use iced::advanced::renderer::Headless;
    use iced_runtime::user_interface::{Cache, UserInterface};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let mut renderer = block_on(iced::Renderer::new(
        ui::font::TEXT,
        iced::Pixels(16.),
        Some("tiny-skia"),
    ))
    .unwrap();
    let (width, height) = (640., 440.);
    let mut p = bare(true);
    let id = start_window(&mut p);
    p.settings.start_view = prev_store::settings::StartView::List;
    for i in 0..5 {
        let path = root.join(format!("class-{i}.png"));
        std::fs::write(&path, PIXEL).unwrap();
        let k = start::preview::Key::now(&path).unwrap();
        let _ = p.previews.made(
            k.clone(),
            Some(k.clone()),
            start::preview::Made::Picture(
                iced::widget::image::Handle::from_rgba(1, 1, vec![211, 31, 53, 255]),
                None,
                0,
            ),
            true,
        );
        p.recent_files.push(start::RecentFile {
            modified: None,
            path,
            preview: Some(k),
        });
    }
    let selected = p.recent_files[2].path.clone();
    let mut cache = Cache::default();
    // Which file a click at the middle of each line of the window opens.
    let mut hits = |p: &Prev| -> Vec<Option<PathBuf>> {
        let s = match &p.windows[&id].active_tab().content {
            Content::Start(s) => s,
            _ => unreachable!(),
        };
        let mut ui = UserInterface::build(
            p.start_view(id, s),
            Size::new(width, height),
            std::mem::take(&mut cache),
            &mut renderer,
        );
        ui.draw(
            &mut renderer,
            &Theme::Light,
            &Default::default(),
            iced::mouse::Cursor::Unavailable,
        );
        let left = iced::mouse::Button::Left;
        let records = (0..height as i32)
            .map(|y| {
                let mut msgs = Vec::new();
                let _ = ui.update(
                    &[
                        iced::Event::Mouse(iced::mouse::Event::ButtonPressed(left)),
                        iced::Event::Mouse(iced::mouse::Event::ButtonReleased(left)),
                    ],
                    iced::mouse::Cursor::Available(iced::Point::new(width * 0.5, y as f32 + 0.5)),
                    &mut renderer,
                    &mut iced::advanced::clipboard::Null,
                    &mut msgs,
                );
                msgs.into_iter().find_map(|m| match m {
                    Message::StartOpenPicture(origin, k, _) if origin == id => Some(k.path),
                    Message::StartOpen(origin, path) if origin == id => Some(path),
                    _ => None,
                })
            })
            .collect();
        cache = ui.into_cache();
        records
    };
    let before = hits(&p);
    p.previews.reveal_tile(selected.clone());
    assert!(p.previews.tile_revealed(&selected));
    let after = hits(&p);
    let rows = |map: &[Option<PathBuf>], path: &PathBuf| -> Vec<usize> {
        map.iter()
            .enumerate()
            .filter_map(|(y, hit)| (hit.as_ref() == Some(path)).then_some(y))
            .collect()
    };
    assert!(rows(&before, &selected).len() >= 50);
    for file in &p.recent_files {
        assert_eq!(rows(&before, &file.path), rows(&after, &file.path));
    }
}

/// A press on one recent file must never open another. The list can change
/// between mouse-down and mouse-up when a slow read of the recent files
/// lands: the row above goes (Show All) or two rows swap (the short list).
/// Before the press was bound to its file, the release opened whichever
/// file had moved under the pointer.
#[test]
fn a_press_never_opens_the_file_that_moved_under_the_pointer() {
    use iced::advanced::renderer::Headless;
    use iced_runtime::user_interface::{Cache, UserInterface};
    let mut renderer = block_on(iced::Renderer::new(
        ui::font::TEXT,
        iced::Pixels(16.),
        Some("tiny-skia"),
    ))
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let mut files = Vec::new();
    for name in ["A.pdf", "B.pdf", "C.pdf", "D.pdf"] {
        let path = root.join(name);
        std::fs::write(&path, b"temporary fixture").unwrap();
        files.push((path.clone(), std::fs::metadata(&path).unwrap()));
    }
    let left = iced::mouse::Button::Left;
    let press = iced::mouse::Event::ButtonPressed(left);
    let release = iced::mouse::Event::ButtonReleased(left);
    for (all, pictured) in [(true, false), (true, true), (false, false), (false, true)] {
        let case = format!("all={all}, pictured={pictured}");
        let mut app = bare(pictured);
        let id = start_window(&mut app);
        app.settings.start_view = if all {
            prev_store::settings::StartView::List
        } else {
            prev_store::settings::StartView::Grid
        };
        app.recent_reads = 2;
        let _ = app.set_recent_files(files.clone());
        let picture = |app: &mut Prev, shade: u8| {
            let keys: Vec<_> = app
                .recent_files
                .iter()
                .map(|f| f.preview.clone().unwrap())
                .collect();
            for k in keys {
                let _ = app.previews.made(
                    k.clone(),
                    Some(k),
                    start::preview::Made::Picture(
                        iced::widget::image::Handle::from_rgba(1, 1, vec![shade, 11, 19, 255]),
                        Some([shade; 32]),
                        0,
                    ),
                    true,
                );
            }
            assert!(
                app.recent_files
                    .iter()
                    .all(|f| app.pictures().of(f).is_some())
            );
        };
        if pictured {
            picture(&mut app, 7);
        }
        // The files the window asks to open after `events` at height `y`.
        let mut frame = |app: &Prev, cache: &mut Cache, events: &[iced::mouse::Event], y| {
            let Content::Start(start) = &app.windows[&id].active_tab().content else {
                panic!("no start window")
            };
            let mut frame = UserInterface::build(
                app.start_view(id, start),
                Size::new(640., 800.),
                std::mem::take(cache),
                &mut renderer,
            );
            let cursor =
                iced::mouse::Cursor::Available(iced::Point::new(if all { 320. } else { 450. }, y));
            frame.draw(&mut renderer, &Theme::Light, &Default::default(), cursor);
            let mut out = Vec::new();
            let events: Vec<_> = events.iter().cloned().map(iced::Event::Mouse).collect();
            let _ = frame.update(
                &events,
                cursor,
                &mut renderer,
                &mut iced::advanced::clipboard::Null,
                &mut out,
            );
            *cache = frame.into_cache();
            out.into_iter()
                .filter_map(|m| match m {
                    Message::StartOpen(origin, path) if origin == id => Some(path),
                    Message::StartOpenPicture(origin, k, _) if origin == id => Some(k.path),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let (b, c) = (files[1].0.clone(), files[2].0.clone());
        let mut cache = Cache::default();
        // The middle of B's row, found by clicking down the window.
        let ys: Vec<f32> = (0..800)
            .step_by(8)
            .map(|y| y as f32)
            .filter(|y| frame(&app, &mut cache, &[press, release], *y) == [b.clone()])
            .collect();
        assert!(!ys.is_empty(), "{case}: no row opens B");
        let y = ys[ys.len() / 2];

        // An ordinary click across two frames still opens B.
        assert!(frame(&app, &mut cache, &[press], y).is_empty(), "{case}");
        assert_eq!(
            frame(&app, &mut cache, &[release], y),
            std::slice::from_ref(&b),
            "{case}"
        );

        // Press B, the list changes under the pointer, release: nothing.
        assert!(frame(&app, &mut cache, &[press], y).is_empty(), "{case}");
        let changed = if all {
            files[1..].to_vec()
        } else {
            vec![
                files[0].clone(),
                files[2].clone(),
                files[1].clone(),
                files[3].clone(),
            ]
        };
        let _ = app.update(Message::RecentFilesRead(2, Some(changed)));
        assert_eq!(
            frame(&app, &mut cache, &[release], y),
            Vec::<PathBuf>::new(),
            "{case}: the release opened a file the press was not made on"
        );
        // The forgotten press leaves nothing behind: a release alone opens
        // nothing, and a fresh click there opens the file now shown, C.
        assert!(frame(&app, &mut cache, &[release], y).is_empty(), "{case}");
        assert_eq!(
            frame(&app, &mut cache, &[press, release], y),
            std::slice::from_ref(&c),
            "{case}: a fresh click on the row now there"
        );

        // A picture replaced by another picture of the same file during
        // the press: the release opens nothing either.
        if pictured {
            assert!(frame(&app, &mut cache, &[press], y).is_empty(), "{case}");
            picture(&mut app, 9);
            assert!(
                frame(&app, &mut cache, &[release], y).is_empty(),
                "{case}: the release used a picture the press was not made on"
            );
            assert_eq!(frame(&app, &mut cache, &[press, release], y), [c], "{case}");
        }
    }
}
