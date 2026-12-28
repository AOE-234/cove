//! Fixed damaged inputs. A worker panic, abort or timeout fails the isolated test.
use super::*;
use crate::app::corpus_tests;
use iced::futures::executor::block_on;
use prev::{image::window::Pixels, saving::picture};
use prev_image::{ImageFormat, decode, encode::SaveFormat, svg::Svg};
use prev_pdf::{
    annotation::{Annotation, Kind},
    engine::Engine,
    geometry::{PixelRect, Rect},
    mupdf_engine::MupdfEngine,
    worker::{DocumentHandle, Edit, Opened},
};
use prev_store::atomic::{self, ExportTarget, FileIdentity};
use std::{fs, sync::Arc};

// An error reply is a valid rejection. A dropped reply, unreadable
// "success", or write to the original is always a test failure.
fn pdf(path: &Path, target: &Path) -> bool {
    let (doc, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path.to_owned());
    let opened = block_on(opened).unwrap();
    let locked = matches!(opened, Ok(Opened::NeedsPassword));
    let info = match opened {
        Ok(Opened::Ready(info)) => info,
        Ok(Opened::NeedsPassword) => {
            let Ok(Some(info)) = block_on(doc.authenticate("test".into())).unwrap() else {
                return false;
            };
            info
        }
        Err(_) => return false,
    };
    let Ok(page) = block_on(doc.display(0)).unwrap() else {
        return false;
    };
    let area = PixelRect {
        x: 0,
        y: 0,
        width: 96,
        height: 64,
    };
    let Ok(bitmap) = page.render(0.5, area) else {
        return false;
    };
    assert_eq!(
        bitmap.pixels.len(),
        (bitmap.width * bitmap.height * 4) as usize
    );
    let before = block_on(doc.markup(0)).unwrap();
    let mut note = Annotation::new("trial-note", Kind::Note, Rect::new(10., 10., 35., 35.));
    note.contents = "Checked".into();
    let Ok(edited) = block_on(doc.edit(0, Edit::Add(note, None))).unwrap() else {
        return false;
    };
    let copy = target.to_owned();
    let result = block_on(doc.save(Box::new(move |bytes| {
        atomic::write_create_new(&copy, bytes)
            .map(|_| ())
            .map_err(|e| e.to_string())
    })))
    .unwrap();
    if result.is_err() {
        assert!(!target.exists());
        return false;
    }
    let mut saved = MupdfEngine.open(target).unwrap();
    assert_eq!(saved.needs_password(), locked);
    assert!(!locked || saved.authenticate("test"));
    assert_eq!(saved.page_count().unwrap(), info.page_sizes.len());
    // A broken neighboring annotation can prevent the whole markup
    // list from loading. Also read the new note directly from the page.
    let mut raw = mupdf::pdf::PdfDocument::open(target.to_str().unwrap()).unwrap();
    assert!(!locked || raw.authenticate("test").unwrap());
    let page = raw.load_pdf_page(0).unwrap();
    let has_note = page
        .annotations()
        .any(|a| a.contents().ok().flatten() == Some("Checked"));
    assert!(has_note, "the saved PDF lost the added note");
    match saved.annotations(0) {
        Ok(notes) => assert!(notes.iter().any(|a| a.contents == "Checked")),
        Err(error) => {
            // The 1,506-byte truncation of locked.pdf leaves a dangling
            // annotation. Editing already reports a refresh error. No
            // successful refresh may regress to an error on disk.
            assert!(
                matches!(edited.snapshot, Some(Err(_))),
                "saved markup unreadable: {error}"
            );
            eprintln!(
                "markup readable before edit={}, refresh and reopen failed, raw note retained: {error}",
                before.is_ok()
            );
            return false;
        }
    }
    true
}

fn image(path: &Path, target: &Path, ext: &str) -> bool {
    let pixels = if ext == "svg" {
        let Ok(bytes) = fs::read(path) else {
            return false;
        };
        let Ok(svg) = Svg::parse(&bytes) else {
            return false;
        };
        Pixels::Svg(svg)
    } else {
        let format = if ext == "jpg" {
            ImageFormat::Jpeg
        } else {
            ImageFormat::Heif
        };
        let Ok(photo) = decode::decode_file(path, format) else {
            return false;
        };
        Pixels::Raster(Arc::new(photo.frames.into_iter().next().unwrap()))
    };
    let Ok(frame) = pixels.draw(Some(96)) else {
        return false;
    };
    let revision = picture::Revision::new(FileIdentity::of_path(path).unwrap());
    let chosen = ExportTarget::capture(target.to_owned());
    if picture::export_revision(path, &frame, &chosen, SaveFormat::Png, Some(&revision)).is_err() {
        assert!(!target.exists());
        return false;
    }
    let saved = ::image::open(target).unwrap().to_rgba8();
    assert_eq!(saved.dimensions(), (frame.width, frame.height));
    assert_eq!(saved.into_raw(), frame.pixels);
    true
}

// The Markdown editor saves in place, so open a separate working
// copy. Exercise both the error view and a successful edit + save.
fn markdown(path: &Path) -> bool {
    use iced::widget::text_editor::{Action as Editor, Edit};
    let mut app = App::open_with(
        "trial.md",
        |p| {
            fs::copy(path, p).unwrap();
        },
        held,
    );
    app.frame(TITLE_BAR, Size::new(440., 310.), false);
    let doc = app.doc();
    let heading = prev::fl!("markdown-read-failed");
    damaged_files::wait(&mut app, |a| {
        a.prev.markdown_mut(doc).unwrap().session_file().is_some()
            || label_bounds(a, &heading).is_some()
    });
    let theme = app.prev.theme.clone();
    let _ = render_app_rgba(&mut app, theme);
    let copy = app._dir.path().join("trial.md");
    if label_bounds(&mut app, &heading).is_some() {
        app.shortcut(Action::Save);
        damaged_files::wait(&mut app, |a| a.prev.save_state(doc) == SaveState::Saved);
        assert_eq!(fs::read(copy).unwrap(), fs::read(path).unwrap());
        return false;
    }
    app.deliver(vec![
        Message::Markdown(doc, M::ToggleEdit),
        Message::Markdown(doc, M::EditAction(Editor::Edit(Edit::Insert('!')))),
        Message::Markdown(doc, M::SaveEdit),
    ]);
    damaged_files::wait(&mut app, |a| {
        !a.prev.markdown_mut(doc).unwrap().has_unsaved_edits()
    });
    let source = fs::read_to_string(path).unwrap();
    let saved = fs::read_to_string(copy).unwrap();
    assert_eq!(saved.trim_end(), format!("!{source}").trim_end());
    true
}

fn exercise(name: &str, bytes: &[u8]) -> bool {
    let dir = crate::app::test_folder();
    let path = dir.path().join(name);
    fs::write(&path, bytes).unwrap();
    let id = FileIdentity::of_path(&path).unwrap();
    let saved = match name.rsplit_once('.').unwrap().1 {
        "pdf" => pdf(&path, &dir.path().join("saved.pdf")),
        "md" => markdown(&path),
        ext @ ("jpg" | "heic" | "svg") => image(&path, &dir.path().join("saved.png"), ext),
        "png" => decode::decode_file(&path, ImageFormat::Png).is_ok(),
        _ => unreachable!(),
    };
    id.require_at(&path).unwrap();
    assert_eq!(fs::read(&path).unwrap(), bytes);
    saved
}

#[test]
fn corpus_mutated_documents_open_draw_and_save() {
    corpus_tests::isolated(|| {
        crate::app::save_tests::isolate_stores();
        // Recoverable damage must reach the writer and reopen for every format.
        let cases: &[(&str, &[u8], usize)] = &[
            ("lab.pdf", include_bytes!("documents/lab.pdf"), 749), // field name
            ("locked.pdf", include_bytes!("documents/locked.pdf"), 1984), // annotation colour
            ("lenses.svg", include_bytes!("documents/lenses.svg"), 140), // gradient
            ("east.jpg", include_bytes!("documents/east.jpg"), 2995), // scan data
            ("west.heic", include_bytes!("documents/west.heic"), 210), // light-level metadata
            ("notes.md", include_bytes!("documents/notes.md"), 43), // table
        ];
        for &(name, source, offset) in cases {
            let mut bytes = source.to_vec();
            bytes[offset] ^= 2;
            assert!(exercise(name, &bytes), "{name} did not save and reopen");
        }
    });
}

#[test]
fn truncated_and_invalid_inputs_leave_the_original_intact() {
    corpus_tests::isolated(|| {
        crate::app::save_tests::isolate_stores();
        // Dangling annotation. What could be read of the file may be shown and
        // marked, but never written as if it were the whole file.
        let dir = crate::app::test_folder();
        let [cut, copy] = ["locked.pdf", "saved.pdf"].map(|name| dir.path().join(name));
        let bytes = &include_bytes!("documents/locked.pdf")[..1506];
        fs::write(&cut, bytes).unwrap();
        assert!(!pdf(&cut, &copy));
        assert!(!copy.exists(), "the cut-off file was saved");
        assert_eq!(fs::read(&cut).unwrap(), bytes);
        assert!(!exercise(
            "broken.png",
            &include_bytes!("documents/lab.pdf-cream.png")[..32]
        ));
        assert!(!exercise("broken.svg", b"<svg><path"));
        assert!(!exercise("broken.md", b"# Invalid UTF-8\xff"));
    });
}
