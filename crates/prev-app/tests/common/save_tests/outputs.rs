//! Every way a graded PDF leaves Cove, drawn by a reader that is not Cove:
//! Poppler for PDFs and the Mac's own tiffutil to take a TIFF apart.
use super::*;
use ::image::RgbImage;
use pdf_window::ExportMessage as Export;
use prev::pdf::export::Format;
use std::path::PathBuf;
use std::process::Command;

mod pasting;

fn run(program: &str, args: &[&std::ffi::OsStr]) {
    let out = Command::new(program).args(args).output().unwrap();
    assert!(
        out.status.success(),
        "{program}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn pictures_in(dir: &Path, extension: &str) -> Vec<PathBuf> {
    let mut found: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == extension))
        .collect();
    found.sort();
    found
}

/// The pages of a PDF or TIFF, or the numbered pictures beside `file`.
fn drawn(file: &Path) -> Vec<RgbImage> {
    let dir = prev_test_kit::test_folder();
    let pages = match file.extension().unwrap().to_str().unwrap() {
        "pdf" => {
            let prefix = dir.path().join("page");
            run(
                "pdftoppm",
                &[
                    "-png".as_ref(),
                    "-r".as_ref(),
                    "72".as_ref(),
                    file.as_ref(),
                    prefix.as_ref(),
                ],
            );
            pictures_in(dir.path(), "png")
        }
        "tiff" => {
            let info = Command::new("tiffutil")
                .arg("-info")
                .arg(file)
                .output()
                .unwrap();
            let count = String::from_utf8_lossy(&info.stdout)
                .matches("Directory at")
                .count();
            for page in 0..count {
                let out = dir.path().join(format!("{page}.tiff"));
                run(
                    "tiffutil",
                    &[
                        "-extract".as_ref(),
                        page.to_string().as_ref(),
                        file.as_ref(),
                        "-out".as_ref(),
                        out.as_ref(),
                    ],
                );
            }
            pictures_in(dir.path(), "tiff")
        }
        _ => pictures_in(file.parent().unwrap(), "png"),
    };
    pages
        .iter()
        .map(|page| ::image::open(page).unwrap().to_rgb8())
        .collect()
}

/// Page 1 holds the grade typed in its form field and page 2 the one typed
/// in a text box, each with ink in its own place and none elsewhere.
fn check_graded(what: &str, pages: &[RgbImage]) {
    assert_eq!(pages.len(), 2, "{what}: pages");
    let places = [[72., 68., 300., 92.], [300., 480., 520., 560.]];
    for (page, (picture, [x0, y0, x1, y1])) in pages.iter().zip(places).enumerate() {
        let scale = picture.width() as f32 / 612.;
        let (mut inside, mut outside) = (0, 0);
        for (x, y, pixel) in picture.enumerate_pixels() {
            if pixel.0.iter().any(|c| *c < 128) {
                let (x, y) = (x as f32 / scale, y as f32 / scale);
                if (x0..x1).contains(&x) && (y0..y1).contains(&y) {
                    inside += 1;
                } else {
                    outside += 1;
                }
            }
        }
        assert!(
            inside > 20 && outside == 0,
            "{what}, page {}: {inside} dark points where the grade belongs, {outside} elsewhere",
            page + 1
        );
    }
}

/// A two-page form with both grades typed and the last still being typed.
fn graded() -> (tempfile::TempDir, PathBuf, Driver, iced::window::Id) {
    use iced::widget::text_editor::{Action, Edit};
    let (dir, path) = form_in_folder();
    let mut doc = MupdfEngine.open(&path).unwrap();
    doc.insert_blank_page(1, prev_pdf::geometry::Size::new(612., 792.))
        .unwrap();
    let bytes = doc.copy_whole().unwrap();
    std::fs::write(&path, bytes).unwrap();
    let (mut d, id) = Driver::new().with_file(&path);
    click_field(&mut d, id, "name");
    type_text(&mut d, id, "✓ 92 / 100");
    let doc = d.prev.doc(id);
    d.send_edit(doc, EditMessage::CommitField);
    d.send_edit(
        doc,
        EditMessage::CreateContextText {
            page: 1,
            point: prev_pdf::geometry::Point::new(320., 500.),
            note: false,
        },
    );
    let typed = Edit::Paste(std::sync::Arc::new("✓ 88".into()));
    d.send_edit(doc, EditMessage::TextAction(Action::Edit(typed)));
    assert!(d.viewer(id).edit.text.is_some());
    (dir, path, d, id)
}

#[test]
fn every_output_shows_each_grade_on_its_own_page() {
    let export = |name: &str, choices: &[Export]| {
        let (_dir, _, mut d, id) = graded();
        let out = prev_test_kit::test_folder();
        let copy = out.path().join(name);
        d.export(id, choices, &copy);
        d.quit_and_wait(id, LIMIT);
        check_graded(&format!("{name} {choices:?}"), &drawn(&copy));
    };
    export("copy.pdf", &[]);
    export("flat.pdf", &[Export::Flatten(true)]);
    export(
        "pages.tiff",
        &[Export::Format(Format::Tiff), Export::Dpi(72.)],
    );
    export(
        "pages.png",
        &[Export::Format(Format::Png), Export::Dpi(72.)],
    );

    let (_dir, path, mut d, id) = graded();
    d.close_and_wait(id, LIMIT);
    check_graded("saved", &drawn(&path));

    let (dir, _, mut d, id) = graded();
    d.send_pdf(d.prev.doc(id), pdf_window::Message::Print);
    assert!(d.run_until(LIMIT, |d| !d.printed.is_empty()));
    let printed = dir.path().join("printed.pdf");
    std::fs::write(&printed, &d.printed[0]).unwrap();
    check_graded("printed", &drawn(&printed));
}

/// Combine takes the open document as it stands, the grade being typed
/// included, and keeps every page of every file.
#[test]
fn combine_shows_the_grade_still_being_typed() {
    let (dir, _, mut d, id) = graded();
    let doc = d.prev.doc(id);
    let (commit, bytes) = d.prev.pdf_mut(doc).unwrap().snapshot_for_combine().unwrap();
    d.add(commit.map(move |message| Message::Pdf(doc, message)));
    let open = dir.path().join("open.pdf");
    std::fs::write(&open, iced::futures::executor::block_on(bytes).unwrap()).unwrap();
    let size = prev_pdf::geometry::Size::new(612., 792.);
    let packet = prev::pdf::combine::combine_paths(&[open.clone(), open], size).unwrap();
    let combined = dir.path().join("combined.pdf");
    std::fs::write(&combined, packet.bytes).unwrap();
    let pages = drawn(&combined);
    assert_eq!(pages.len(), 4);
    check_graded("first copy", &pages[..2]);
    check_graded("second copy", &pages[2..]);
}

/// Share was chosen for one photo; if the tab moves on to another before the
/// first is written, nothing is handed over.
#[test]
fn share_hands_over_nothing_once_the_tab_shows_another_photo() {
    for step in [false, true] {
        let dir = prev_test_kit::test_folder();
        let files = ["Ana.png", "Ben.png"].map(|name| {
            let path = dir.path().join(name);
            prev_test_kit::ImageFixture::rgb(&path, 60, 80, [90; 3]);
            let source = image_window::image_source_by_extension(&path).unwrap();
            (path, source)
        });
        let mut d = Driver::new();
        let open = d.prev.open_images(files.to_vec());
        d.add(open);
        let id = *d.prev.windows.keys().next().unwrap();
        assert!(d.run_until(LIMIT, |d| {
            d.images(id).is_some_and(|i| i.shown_image().is_some())
        }));
        d.send(Message::WindowFocused(id));
        let _ = prev::share_macos::take_settled();
        let doc = d.prev.doc(id);
        d.edit_image(doc, image_window::Edit::RotateRight);
        d.send(Message::External(External::SaveForShare));
        if step {
            d.send_image(doc, image_window::Message::Select(1));
            assert!(d.images(id).unwrap().current_path().ends_with("Ben.png"));
        }
        assert!(d.run_until(LIMIT, |d| d.prev.share_wait.is_none()));
        assert_eq!(prev::share_macos::take_settled(), Some(!step));
        assert_eq!(image_size(&files[0].0), (80, 60));
        assert_eq!(image_size(&files[1].0), (60, 80));
    }
}

#[test]
fn combine_names_skipped_pdfs_on_the_result() {
    use crate::app::combine_ui::{CombineDialog, CombineMessage};
    use prev::pdf::combine::probe_entry;

    let (dir, path) = form_in_folder();
    let locked = dir.path().join("Locked.pdf");
    std::fs::write(&locked, protect_pdf(&form_pdf(), "secret")).unwrap();
    let out = dir.path().join("Combined.pdf");
    let (mut d, w) = Driver::new().with_file(&path);
    let source = d.prev.doc(w);
    d.prev.combine_dialog = Some(CombineDialog {
        window: Some(w),
        entries: vec![probe_entry(path), probe_entry(locked)],
        ..Default::default()
    });
    d.send(Message::Combine(CombineMessage::SaveTarget(
        0,
        Ok(Some(out.clone())),
    )));
    assert!(d.run_until(LIMIT, |d| d.prev.tab_showing(&out).is_some()));
    let result = d.prev.tab_showing(&out).unwrap();
    assert_eq!(MupdfEngine.open(&out).unwrap().page_count().unwrap(), 1);
    assert!(d.prev.tab(source).unwrap().notice.is_none());
    assert!(
        d.prev
            .tab(result)
            .unwrap()
            .notice
            .as_ref()
            .is_some_and(|n| n.contains("Locked.pdf"))
    );
}

#[test]
fn image_export_refuses_an_alias_of_the_open_pdf() {
    for format in [Format::Png, Format::Jpeg, Format::Tiff, Format::WebP] {
        let (dir, path) = form_in_folder();
        let alias = dir
            .path()
            .join(path.file_name().unwrap().to_string_lossy().to_uppercase());
        if !alias.exists() {
            std::fs::hard_link(&path, &alias).unwrap();
        }
        let before = std::fs::read(&path).unwrap();
        let (mut d, window) = Driver::new().with_file(&path);
        d.export(window, &[pdf_window::ExportMessage::Format(format)], &alias);
        assert!(!d.pdf(window).unwrap().has_exports_running(), "{format:?}");
        assert!(d.run_until(LIMIT, |d| d.prev.save_state(d.prev.doc(window))
            == SaveState::Saved));
        assert!(std::fs::read(&alias).unwrap() == before, "{format:?}");
        // The dialog stays up and says why, so nothing claims an export.
        assert_eq!(d.pdf(window).unwrap().shown_notice(), None);
        assert_eq!(field_on_disk(&path, "name").value, "");
    }
}

#[test]
fn numbered_image_export_refuses_a_collision_before_writing_any_page() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("grades-2.pdf");
    let bytes = prev_test_kit::place::numbered_packet_bytes(&[(200, 300); 2]);
    std::fs::write(&source, &bytes).unwrap();
    let (mut d, window) = Driver::new().with_file(&source);
    d.export(
        window,
        &[Export::Format(Format::Png)],
        &dir.path().join("grades.pdf"),
    );
    assert!(d.run_until(LIMIT, |d| {
        d.pdf(window)
            .unwrap()
            .shown_notice()
            .is_some_and(|n| n.contains("already exists"))
    }));
    assert!(!dir.path().join("grades-1.pdf").exists());
    assert!(std::fs::read(&source).unwrap() == bytes);
}

#[test]
fn a_drawing_that_names_the_svg_standard_opens_previews_and_combines() {
    let dir = test_folder();
    let path = dir.path().join("figure.svg");
    let standard = r#"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd" [
        <!ENTITY ns_svg "http://www.w3.org/2000/svg">
    ]>"#;
    let square = r#"<svg xmlns="&ns_svg;" width="90" height="90"><rect width="90" height="90" fill="red"/></svg>"#;
    std::fs::write(&path, format!("{standard}\n{square}")).unwrap();
    assert!(super::start::preview::thumbnail(&path).is_some());
    let size = prev_pdf::geometry::Size::new(612., 792.);
    let packet = prev::pdf::combine::combine_paths(std::slice::from_ref(&path), size).unwrap();
    assert_eq!(packet.total_pages, 1);
    let (mut d, id) = Driver::new().with_file(&path);
    assert!(d.run_until(LIMIT, |d| d.images(id).unwrap().shown_image().is_some()));
}

/// A sticky note is drawn where it was put in every copy with pictures of
/// the pages, and Combine keeps it as a note.
#[test]
fn copies_show_a_sticky_note_in_its_place() {
    let check = |what: &str, pages: &[RgbImage]| {
        assert_eq!(pages.len(), 2, "{what}: pages");
        let drawn = |page: &RgbImage| {
            (page.enumerate_pixels())
                .filter(|(_, _, pixel)| pixel.0.iter().any(|c| *c < 200))
                .map(|(x, y, _)| (5..40).contains(&x) && (5..40).contains(&y))
                .collect::<Vec<_>>()
        };
        let note = drawn(&pages[0]);
        assert!(note.len() > 20, "{what}: no note");
        assert!(note.iter().all(|inside| *inside), "{what}: out of place");
        assert!(drawn(&pages[1]).is_empty(), "{what}: a note on page 2");
    };
    let png = [Export::Format(Format::Png), Export::Dpi(72.)];
    for (name, choices) in [
        ("flat.pdf", &[Export::Flatten(true)][..]),
        ("pages.png", &png[..]),
    ] {
        let dir = prev_test_kit::test_folder();
        let path = dir.path().join("essay.pdf");
        blank_packet(&path, 2);
        let (mut d, id) = Driver::new().with_file(&path);
        d.edit(id, note("See me"));
        let out = prev_test_kit::test_folder();
        let copy = out.path().join(name);
        d.export(id, choices, &copy);
        d.quit_and_wait(id, LIMIT);
        check(name, &drawn(&copy));
        assert_eq!(notes_on_disk(&path), ["See me"]);
        let packet = dir.path().join("combined.pdf");
        combine(&[path], None, &packet);
        check("combined", &drawn(&packet));
        assert_eq!(notes_on_disk(&packet), ["See me"]);
    }
}

/// Combines `files` through the sheet, the one at `up` moved up first.
fn combine(files: &[PathBuf], up: Option<usize>, out: &Path) {
    use crate::app::combine_ui::{CombineDialog, CombineMessage};
    let (mut d, window) = Driver::new().with_file(&files[0]);
    let entries = files.iter().cloned().map(prev::pdf::combine::probe_entry);
    d.prev.combine_dialog = Some(CombineDialog {
        window: Some(window),
        entries: entries.collect(),
        ..Default::default()
    });
    if let Some(up) = up {
        d.send(Message::Combine(CombineMessage::MoveUp(up)));
    }
    let target = CombineMessage::SaveTarget(0, Ok(Some(out.to_owned())));
    d.send(Message::Combine(target));
    assert!(d.run_until(LIMIT, |d| d.prev.tab_showing(out).is_some()));
}

/// The pages come in the order the sheet lists, a drawing and a photo each
/// upright on a page of its own between them.
#[test]
fn combine_follows_the_order_listed_with_pictures_between() {
    let dir = prev_test_kit::test_folder();
    let file = |name: &str| dir.path().join(name);
    let files = ["a.pdf", "b.pdf", "drawing.svg", "photo.png"].map(file);
    prev_test_kit::numbered::numbered_packet(&files[0], &[(300, 400), (310, 400)]);
    prev_test_kit::numbered::numbered_packet(&files[1], &[(500, 600)]);
    std::fs::write(
        &files[2],
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="90" height="60"><rect width="90" height="60" fill="red"/><rect width="30" height="20" fill="blue"/></svg>"#,
    )
    .unwrap();
    RgbImage::from_fn(90, 60, |x, y| {
        ::image::Rgb(if x < 30 && y < 20 {
            [0, 0, 255]
        } else {
            [255, 0, 0]
        })
    })
    .save(&files[3])
    .unwrap();
    let out = file("combined.pdf");
    combine(&files, Some(2), &out);

    let pages = drawn(&out);
    let sizes: Vec<_> = pages.iter().map(RgbImage::dimensions).collect();
    assert_eq!(sizes.len(), 5);
    assert_eq!(
        (sizes[0], sizes[1], sizes[3]),
        ((300, 400), (310, 400), (500, 600))
    );
    // Left, top, right and bottom of what `color` covers.
    let place = |page: &RgbImage, color: [u8; 3]| {
        (page.enumerate_pixels())
            .filter(|(_, _, pixel)| pixel.0.iter().zip(color).all(|(a, b)| a.abs_diff(b) < 60))
            .fold(None, |place: Option<[u32; 4]>, (x, y, _)| {
                let [x0, y0, x1, y1] = place.unwrap_or([x, y, x, y]);
                Some([x0.min(x), y0.min(y), x1.max(x), y1.max(y)])
            })
    };
    let (red, blue) = ([255, 0, 0], [0, 0, 255]);
    for page in [0, 1, 3] {
        assert_eq!(place(&pages[page], red), None, "red on page {}", page + 1);
        assert_eq!(place(&pages[page], blue), None, "blue on page {}", page + 1);
    }
    for page in [2, 4] {
        let whole = place(&pages[page], red).expect("the picture");
        let corner = place(&pages[page], blue).expect("its corner");
        let third = |from: usize, to: usize| {
            let (all, part) = (whole[to] - whole[from], corner[to] - corner[from]);
            corner[from].abs_diff(whole[from]) <= 2 && part.abs_diff(all / 3) <= 3
        };
        assert!(
            third(0, 2) && third(1, 3),
            "page {}: {corner:?} in {whole:?}",
            page + 1
        );
    }
}
