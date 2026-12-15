//! Wish 287. A failed open still has to draw a readable error. A file
//! recognised by its contents has to make it through real output paths.
use super::*;
use crate::app::{corpus_tests, save_tests};
use prev::preview_helper::{Outcome as Preview, render_from};
use prev_pdf::engine::{Engine, ExportOptions};
use prev_pdf::mupdf_engine::MupdfEngine;
use std::fs;

fn sample(name: &str, bytes: &[u8]) -> (App, PathBuf, Preview) {
    eprintln!("opening {name}");
    let mut app = App::open_with(name, |path| fs::write(path, bytes).unwrap(), held);
    app.frame(TITLE_BAR, Size::new(800., 400.), false);
    let path = app._dir.path().join(name);
    let preview = render_from(&path, &mut &bytes[..], name.rsplit('.').next().unwrap());
    (app, path, preview)
}

fn wait(app: &mut App, mut ready: impl FnMut(&mut App) -> bool) {
    let start = Instant::now();
    loop {
        pump(app);
        if ready(app) {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "timed out: {:?}",
            laid_out_labels(app)
        );
        std::thread::sleep(Duration::from_millis(3));
    }
}

fn rejected(name: &str, bytes: &[u8], heading: &str) {
    let (mut app, path, preview) = sample(name, bytes);
    if bytes.is_empty() {
        assert_eq!(preview, Preview::Empty);
    } else {
        assert!(
            matches!(
                preview,
                Preview::Failed | Preview::Unsupported | Preview::Empty | Preview::TooLarge
            ),
            "{name} produced a preview"
        );
    }
    wait(&mut app, |a| label_bounds(a, heading).is_some());
    let bounds = label_bounds(&mut app, heading).unwrap();
    assert!(
        bounds.width > 0.
            && bounds.height > 0.
            && bounds.y >= 0.
            && bounds.y + bounds.height <= app.size.height
    );
    let theme = app.prev.theme.clone();
    let (width, _, pixels) = render_app_rgba(&mut app, theme);
    let pixel = |x: u32, y: u32| &pixels[((y * width + x) * 4) as usize..][..3];
    let left = (bounds.x * 2.) as u32;
    let top = (bounds.y * 2.) as u32;
    let background = pixel(left, top);
    assert!(
        (top..top + (bounds.height * 2.) as u32).any(|y| (left..left + (bounds.width * 2.) as u32)
            .any(|x| pixel(x, y)
                .iter()
                .zip(background)
                .any(|(a, b)| a.abs_diff(*b) > 60))),
        "{name}: invisible error"
    );
    app.shortcut(Action::Save);
    app.shortcut(Action::Export);
    pump(&mut app);
    assert!(
        label_bounds(&mut app, heading).is_some(),
        "{name}: error lost"
    );
    assert_eq!(fs::read(path).unwrap(), bytes);
}

fn oversized(ext: &str, mut bytes: Vec<u8>) -> Vec<u8> {
    let find = |marker: &[u8]| {
        bytes
            .windows(marker.len())
            .position(|s| s == marker)
            .unwrap()
    };
    match ext {
        "png" => {
            // IHDR with matching CRC for 16,384-square 8-bit RGB.
            bytes[16..24].copy_from_slice(&[0, 0, 64, 0, 0, 0, 64, 0]);
            bytes[29..33].copy_from_slice(&[38, 170, 135, 211]);
        }
        "jpg" => {
            let start = find(&[0xff, 0xc0]) + 5;
            bytes[start..start + 4].fill(0xff);
        }
        "heic" => {
            let start = find(b"ispe") + 8;
            bytes[start..start + 8].fill(0xff);
        }
        "tiff" => {
            assert_eq!(&bytes[..4], b"II*\0");
            let ifd = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
            let entries = u16::from_le_bytes(bytes[ifd..ifd + 2].try_into().unwrap());
            let mut changed = 0;
            for tag in bytes[ifd + 2..]
                .as_chunks_mut::<12>()
                .0
                .iter_mut()
                .take(entries.into())
            {
                if matches!(&tag[..2], [0, 1] | [1, 1]) {
                    tag[8..12].copy_from_slice(&65_535u32.to_le_bytes());
                    changed += 1;
                }
            }
            assert_eq!(changed, 2);
        }
        _ => unreachable!(),
    }
    bytes
}

#[test]
fn corpus_damaged_documents_draw_errors_and_refuse_writes() {
    corpus_tests::isolated(|| {
        let unknown = prev::fl!("app-cannot-open");
        let image = prev::fl!("image-open-failed");
        let pdf = prev::fl!("pdf-open-failed");
        let md = prev::fl!("markdown-read-failed");
        for ext in ["pdf", "svg", "png", "jpg", "tiff", "heic"] {
            rejected(&format!("empty.{ext}"), b"", &unknown);
            rejected(&format!("junk.{ext}"), b"\0\xffbad", &unknown);
        }
        rejected("broken.pdf", b"%PDF-1.7\nnot a document", &pdf);
        rejected("cut.pdf", &save_tests::form_pdf()[..35], &pdf);
        rejected(
            "truncated.svg",
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"><path",
            &image,
        );
        rejected("invalid.svg", b"<svg><g></svg>", &image);
        rejected("invalid.md", b"# heading\xff", &md);
        rejected("cut.md", b"# cut in a UTF-8 sequence \xf0\x9f", &md);
        rejected("notes.jpg", b"# Plain text, no image signature", &unknown);
        for (ext, bytes) in corpus_tests::photos() {
            rejected(&format!("cut.{ext}"), &bytes[..16], &image);
            let mut damaged = bytes[..16].to_vec();
            damaged.extend_from_slice(&[0xff; 128]);
            rejected(&format!("damaged.{ext}"), &damaged, &image);
            rejected(&format!("oversized.{ext}"), &oversized(ext, bytes), &image);
        }
    });
}

#[test]
fn corpus_wrong_extensions_draw_and_export_the_detected_picture() {
    corpus_tests::isolated(|| {
        let mut pictures = corpus_tests::photos();
        pictures.push(("svg", SAMPLE_SVG.to_vec()));
        for (ext, bytes) in pictures {
            let (mut app, path, preview) = sample(&format!("{ext}.pdf"), &bytes);
            let Preview::Picture {
                width,
                height,
                pixels,
                ..
            } = preview
            else {
                panic!("no preview for {ext}");
            };
            assert_eq!(pixels.len(), (width * height * 4) as usize);
            assert!(width > 0 && height > 0);
            let doc = app.doc();
            wait(&mut app, |a| {
                a.prev.images_mut(doc).unwrap().shown_image().is_some()
            });
            let image = app.prev.images_mut(doc).unwrap().shown_image().unwrap();
            let frame = image.pixels.draw(Some(64)).unwrap();
            assert_eq!((frame.width, frame.height), (64, 48));
            let expected = if ext == "svg" {
                [184u8, 87, 59]
            } else {
                [210, 80, 40]
            };
            for (actual, channel) in frame.pixels[4 * (24 * 64 + 32)..].iter().zip(expected) {
                assert!(actual.abs_diff(channel) < 12, "{ext}: wrong colour");
            }
            let target = app._dir.path().join("copy.png");
            app.deliver(vec![
                Message::Image(doc, I::Export),
                Message::Image(doc, I::ExportFormat("png")),
                Message::Image(doc, I::ExportTarget(Ok(Some((target.clone(), vec![]))))),
            ]);
            wait(&mut app, |_| target.is_file());
            let copy = ::image::open(target).unwrap().to_rgb8();
            assert_eq!(
                copy.dimensions(),
                if ext == "svg" { (800, 600) } else { (64, 48) }
            );
            let center = copy.get_pixel(copy.width() / 2, copy.height() / 2);
            for (actual, channel) in center.0.iter().zip(expected) {
                assert!(actual.abs_diff(channel) < 12, "{ext}: wrong export");
            }
            assert_eq!(fs::read(&path).unwrap(), bytes);
            // These three formats can be saved in place, even under a wrong extension.
            if matches!(ext, "jpg" | "png" | "tiff") {
                app.deliver(vec![Message::Image(
                    doc,
                    I::Edit(image_window::Edit::RotateRight),
                )]);
                app.shortcut(Action::Save);
                wait(&mut app, |_| fs::read(&path).unwrap() != bytes);
                let decoded = ::image::load_from_memory(&fs::read(&path).unwrap()).unwrap();
                assert_eq!((decoded.width(), decoded.height()), (48, 64));
            }
        }
    });
}

#[test]
fn corpus_encrypted_pdf_unlocks_and_keeps_the_grade_in_both_files() {
    corpus_tests::isolated(|| {
        let mut pdf = MupdfEngine.open_bytes(&save_tests::form_pdf()).unwrap();
        let bytes = pdf
            .export(&ExportOptions {
                password: Some("test".into()),
                ..Default::default()
            })
            .unwrap();
        let (mut app, path, preview) = sample("encrypted.png", &bytes);
        assert_eq!(preview, Preview::Password);
        wait(&mut app, |a| a.pdf().is_locked());
        let doc = app.doc();
        for password in ["wrong", "test"] {
            app.deliver(vec![
                Message::Pdf(doc, P::PasswordChanged(password.into())),
                Message::Pdf(doc, P::SubmitPassword),
            ]);
            if password == "wrong" {
                wait(&mut app, |a| {
                    label_bounds(a, &prev::fl!("pdf-password-wrong")).is_some()
                });
                assert_eq!(fs::read(&path).unwrap(), bytes);
            }
        }
        wait(&mut app, |a| {
            a.pdf().viewer().is_some_and(|v| v.tile_memory().0 > 0)
        });
        let target = app._dir.path().join("export.pdf");
        app.deliver(vec![Message::Pdf(
            doc,
            P::Edit(prev::pdf::viewer::editing::EditMessage::Agent(Box::new(
                save_tests::note("B+"),
            ))),
        )]);
        app.shortcut(Action::Save);
        wait(&mut app, |_| fs::read(&path).unwrap() != bytes);
        app.shortcut(Action::Export);
        app.deliver(vec![Message::Pdf(
            doc,
            P::Export(pdf_window::ExportMessage::Target(Ok(Some(target.clone())))),
        )]);
        wait(&mut app, |_| target.is_file());
        for file in [&path, &target] {
            let mut reopened = MupdfEngine.open(file).unwrap();
            assert_eq!(reopened.needs_password(), file == &path);
            if file == &path {
                assert!(reopened.authenticate("test"));
            }
            assert!(
                reopened
                    .annotations(0)
                    .unwrap()
                    .iter()
                    .any(|a| a.contents == "B+")
            );
        }
    });
}

#[test]
fn corpus_empty_markdown_and_oversized_diagram_remain_editable() {
    use iced::widget::text_editor::{Action as Editor, Edit};
    corpus_tests::isolated(|| {
        // Empty UTF-8 is a valid new note. Wait for the actual read before
        // typing; its word count is zero both before and after the load.
        let large = format!(
            "# Lab\n\n~~~mermaid\ngraph LR\nA[{}]\n~~~\n",
            "x".repeat(20_001)
        );
        for source in ["", &large] {
            let mut app = App::open("lab.md", |p| fs::write(p, source).unwrap());
            let file = app._dir.path().join("lab.md");
            let doc = app.doc();
            let preview = render_from(&file, &mut source.as_bytes(), "md");
            assert_eq!(
                preview,
                if source.is_empty() {
                    Preview::Empty
                } else {
                    Preview::Unsupported
                }
            );
            app.held = Some(Held::new());
            if !source.is_empty() {
                assert!(
                    laid_out_labels(&mut app)
                        .iter()
                        .any(|(label, _)| label.contains("Diagram is too large")),
                    "missing diagram warning"
                );
            }
            app.deliver(vec![
                Message::Markdown(doc, M::ToggleEdit),
                Message::Markdown(doc, M::EditAction(Editor::Edit(Edit::Insert('!')))),
                Message::Markdown(doc, M::SaveEdit),
            ]);
            wait(&mut app, |a| {
                !a.prev.markdown_mut(doc).unwrap().has_unsaved_edits()
            });
            let saved = fs::read_to_string(&file).unwrap();
            assert_eq!(saved.trim_end(), format!("!{source}").trim_end());
            let target = app._dir.path().join("copy.png");
            app.deliver(vec![
                Message::Markdown(doc, M::ToggleEdit),
                Message::Markdown(doc, M::Export),
                Message::Markdown(doc, M::ExportTarget(Ok(Some(target.clone())))),
            ]);
            wait(&mut app, |_| target.is_file());
            let output = ::image::open(target).unwrap().to_rgb8();
            assert!(output.pixels().any(|p| p.0[0] < 160));
            assert_eq!(fs::read_to_string(file).unwrap(), saved);
        }
    });
}

#[test]
fn corpus_oversized_pages_and_vectors_draw_at_bounded_sizes() {
    use prev_image::encode::SaveFormat;
    corpus_tests::isolated(|| {
        let dir = crate::app::test_folder();
        let file = dir.path().join("huge.pdf");
        pages_of(&file, &[(1_000_000., 750_000.)]);
        let bytes = fs::read(&file).unwrap();
        let (mut app, path, preview) = sample("poster.pdf", &bytes);
        assert!(matches!(preview, Preview::Picture { pages: 1, .. }));
        wait(&mut app, |a| {
            a.pdf().viewer().is_some_and(|v| v.tile_memory().0 > 0)
        });
        let v = app.pdf().viewer().unwrap();
        assert_eq!(v.info.page_sizes[0].width, 1_000_000.);
        assert!(v.tile_memory().0 <= v.tile_memory().1);
        let copy = app._dir.path().join("copy.pdf");
        app.shortcut(Action::Export);
        app.deliver(vec![Message::Pdf(
            app.doc(),
            P::Export(pdf_window::ExportMessage::Target(Ok(Some(copy.clone())))),
        )]);
        wait(&mut app, |_| copy.is_file());
        assert_eq!(
            MupdfEngine.open(&copy).unwrap().page_size(0).unwrap().width,
            1_000_000.
        );
        assert_eq!(fs::read(path).unwrap(), bytes);

        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="1000000" height="750000"><rect width="1000000" height="750000" fill="red"/></svg>"#;
        let (mut app, path, preview) = sample("poster.svg", svg);
        assert!(matches!(preview, Preview::Picture { pages: 0, .. }));
        let doc = app.doc();
        wait(&mut app, |a| {
            a.prev.images_mut(doc).unwrap().shown_image().is_some()
        });
        let copy = app._dir.path().join("poster.png");
        let task = app.prev.images_mut(doc).unwrap().export_to(
            copy.clone(),
            SaveFormat::Png,
            "png",
            Some(0.000128),
        );
        app.absorb(task.map(move |m| Message::Image(doc, m)));
        wait(&mut app, |_| copy.is_file());
        let decoded = ::image::open(copy).unwrap().to_rgb8();
        assert_eq!(decoded.dimensions(), (128, 96));
        assert_eq!(decoded.get_pixel(64, 48).0, [255, 0, 0]);
        assert_eq!(fs::read(path).unwrap(), svg);
    });
}
