use super::*;
use crate::pdf::test_fixtures::{assemble_pdf, stream_object};
use crate::pdf::window::tests::all_outputs;
use prev_pdf::engine::{Bitmap, ExportOptions};
use prev_pdf::geometry::{Point, Rect};

fn locked_form(rotation: i32) -> Vec<u8> {
    let bytes = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R] /DA (/Helv 16 Tf 0 g) /DR << /Font << /Helv << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >> >> >>".to_vec(),
        b"<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] /MediaBox [0 0 600 720] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /Resources << >> >>".to_vec(),
        format!("<< /Type /Page /Parent 2 0 R /Rotate {rotation} /Contents 6 0 R /Resources << >> /Annots [5 0 R] >>").into_bytes(),
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /P 4 0 R /Rect [40 630 220 660] /F 4 >>".to_vec(),
        stream_object("", b".9 .94 .98 rg 0 0 600 720 re f"),
    ]);
    let mut doc = MupdfEngine.open_bytes(&bytes).unwrap();
    doc.set_field(1, doc.fields(1).unwrap()[0].id, "Sample")
        .unwrap();
    doc.export(&ExportOptions {
        password: Some("test".into()),
        ..Default::default()
    })
    .unwrap()
}

fn open_form(path: &Path, rotation: i32) -> PdfWindow {
    std::fs::write(path, locked_form(rotation)).unwrap();
    let (mut pdf, open) = PdfWindow::open(path.to_path_buf());
    let _ = pdf.set_live_text_enabled(false);
    let _ = pdf.update(test_output(open));
    let _ = pdf.update(Message::PasswordChanged("test".into()));
    let unlocked = test_output(pdf.update(Message::SubmitPassword));
    let _ = pdf.update(unlocked);
    let _ = pdf.update(Message::Viewer(PdfMessage::GoTo {
        page: 1,
        point: None,
    }));
    pdf
}

fn save(pdf: &mut PdfWindow, message: Message) {
    let edit = pdf.update(message);
    let close = pdf.save_everything();
    crate::with_autosave_delay(std::time::Duration::from_millis(15), || {
        settle(pdf, Task::batch([edit, close]))
    });
    assert!(pdf.share_status().permits(true));
}

fn drag(pdf: &mut PdfWindow, from: Point, to: Point) {
    let layout = &pdf.viewer().unwrap().layout;
    let (x, y) = layout.to_document(1, from).unwrap();
    let end = layout.to_document(1, to).unwrap();
    let _ = pdf.update(Message::Viewer(PdfMessage::Press {
        x,
        y,
        clicks: 1,
        link: None,
    }));
    let (x, y) = end;
    let _ = pdf.update(Message::Viewer(PdfMessage::Drag { x, y }));
    save(pdf, Message::Viewer(PdfMessage::Release { x, y }));
}

fn reopened_rect(pdf: &PdfWindow) -> Rect {
    let mut doc = MupdfEngine.open(pdf.path()).unwrap();
    assert!(doc.needs_password() && doc.authenticate("test"));
    assert!(doc.annotations(0).unwrap().is_empty());
    assert_eq!(doc.fields(1).unwrap()[0].value, "Sample");
    let marks = doc.annotations(1).unwrap();
    assert_eq!(marks.len(), 1);
    marks[0].rect
}

fn render_page(file: &Path) -> ::image::RgbImage {
    let out = std::process::Command::new("pdftoppm")
        .args([
            "-upw",
            "test",
            "-f",
            "2",
            "-singlefile",
            "-png",
            "-r",
            "144",
        ])
        .arg(file)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    ::image::load_from_memory(&out.stdout).unwrap().into_rgb8()
}

// Compare the actual ink against the library image at its expected page coordinates.
fn check_ink(file: &Path, rect: Rect, image: &Bitmap) {
    let page = render_page(file);
    let mut ink = 0;
    let mut matches = 0;
    for y in 0..(rect.height() * 2.) as u32 {
        for x in 0..(rect.width() * 2.) as u32 {
            let u = (x as f32 * image.width as f32 / (2. * rect.width())) as u32;
            let v = (y as f32 * image.height as f32 / (2. * rect.height())) as u32;
            let pixel = page.get_pixel(
                (2. * rect.x0).round() as u32 + x,
                (2. * rect.y0).round() as u32 + y,
            );
            assert!(pixel[0] < 245, "opaque white background");
            if image.pixels[((v * image.width + u) * 4 + 3) as usize] > 192 {
                ink += 1;
                matches += usize::from(pixel[0] < 150);
            }
        }
    }
    assert!(
        ink > 100 && matches * 10 > ink * 8,
        "{file:?}: {matches} of {ink} expected ink pixels"
    );
}

#[test]
fn a_typed_name_with_letters_the_handwriting_lacks_is_not_saved() {
    isolate_stores();
    let dir = tempfile::tempdir().unwrap();
    let mut pdf = open_form(&dir.path().join("form.pdf"), 0);
    let mut send = |message| {
        let mut task = pdf.update(message);
        while let Some(message) = all_outputs(task).pop() {
            task = pdf.update(message);
        }
        let error = pdf.signature_dialog.as_ref().map(|d| d.error.clone());
        let known = pdf
            .signatures
            .iter()
            .filter(|s| s.signature.description == "Letters")
            .count();
        (error, known)
    };
    send(Message::NewSignature);
    send(Message::SignatureTab(SignatureTab::Type));
    send(Message::SignatureDescription("Letters".into()));
    send(Message::SignatureText("Ada Иванна".into()));
    let (error, known) = send(Message::SaveSignature);
    let error = error.expect("the window stays").expect("a reason");
    assert!(error.contains("Иван"), "{error}");
    assert_eq!(known, 0);
    send(Message::SignatureText("Zoë Nguyễn".into()));
    assert_eq!(send(Message::SaveSignature), (None, 1));
}

#[test]
fn signatures_on_a_locked_rotated_form_survive_close_share_print_and_export() {
    isolate_stores();
    let dir = tempfile::tempdir().unwrap();
    let scan = dir.path().join("scan.png");
    ::image::RgbImage::from_fn(480, 160, |x, y| {
        ::image::Rgb(if (24..44).contains(&x) || (110..130).contains(&y) {
            [16, 24, 64]
        } else {
            [255; 3]
        })
    })
    .save(&scan)
    .unwrap();
    for (rotation, tab, input) in [
        (
            90,
            SignatureTab::Type,
            Message::SignatureText("Alex Lee".into()),
        ),
        (
            180,
            SignatureTab::Draw,
            Message::SignatureStroke(vec![(8., 45.), (40., 5.), (46., 40.), (120., 45.)]),
        ),
        (
            270,
            SignatureTab::Image,
            Message::SignatureImageChosen(Ok(vec![scan])),
        ),
    ] {
        let path = dir.path().join(format!("form-{rotation}.pdf"));
        let mut pdf = open_form(&path, rotation);
        let name = format!("Sample {rotation}");
        for message in [
            Message::NewSignature,
            Message::SignatureTab(tab),
            input,
            Message::SignatureDescription(name.clone()),
            Message::SaveSignature,
        ] {
            let mut task = pdf.update(message);
            while let Some(message) = all_outputs(task).pop() {
                task = pdf.update(message);
            }
        }
        let index = pdf
            .signatures
            .iter()
            .position(|s| s.signature.description == name)
            .unwrap();
        let image = pdf.signatures[index].bitmap.clone();
        save(&mut pdf, Message::PlaceSignature(index));
        let rect = reopened_rect(&pdf);
        let center = rect.center();
        drag(&mut pdf, center, Point::new(center.x - 36., center.y + 20.));
        let moved = reopened_rect(&pdf);
        assert!((moved.x0 - rect.x0 + 36.).abs() < 0.01);
        let corner = Point::new(moved.x1, moved.y1);
        drag(
            &mut pdf,
            corner,
            Point::new(
                corner.x + 0.2 * moved.width(),
                corner.y + 0.2 * moved.height(),
            ),
        );
        let resized = reopened_rect(&pdf);
        assert!((resized.width() - rect.width() * 1.2).abs() < 0.01);
        save(
            &mut pdf,
            Message::Viewer(PdfMessage::Editing(EditMessage::Undo)),
        );
        assert_eq!(reopened_rect(&pdf), moved);
        save(
            &mut pdf,
            Message::Viewer(PdfMessage::Editing(EditMessage::Redo)),
        );
        let removed = test_output(pdf.update(Message::RemoveSignature(index)));
        let reload = test_output(pdf.update(removed));
        let _ = pdf.update(reload);
        assert!(
            pdf.signatures
                .iter()
                .all(|s| s.signature.description != name)
        );
        let Message::PrintReady(Ok(print), _) = test_output(pdf.print()) else {
            panic!("print copy")
        };
        let mut files = vec![path, print.to_path_buf()];
        for flatten in [false, true] {
            let target = dir.path().join(format!("copy-{flatten}.pdf"));
            let _ = pdf.update(Message::PageAction(PageAction::Export));
            let _ = pdf.update(Message::Export(ExportMessage::Flatten(flatten)));
            let _ = all_outputs(pdf.update(Message::Export(ExportMessage::Target(Ok(Some(
                target.clone(),
            ))))));
            files.push(target);
        }
        for file in files {
            check_ink(&file, resized, &image);
        }
    }
}

/// Typed, kept in the library, read again, placed, saved and reopened.
#[test]
fn typed_names_are_placed_with_letters_of_one_height() {
    let dir = tempfile::tempdir().unwrap();
    let mut widths = Vec::new();
    for (at, name) in ["Ada Lovelace", "jj", "J", "Maximiliane Schmidt"]
        .into_iter()
        .enumerate()
    {
        let mut pdf = open_form(&dir.path().join(format!("typed-{at}.pdf")), 0);
        for message in [
            Message::NewSignature,
            Message::SignatureTab(SignatureTab::Type),
            Message::SignatureText(name.into()),
            Message::SaveSignature,
        ] {
            let mut task = pdf.update(message);
            while let Some(message) = all_outputs(task).pop() {
                task = pdf.update(message);
            }
        }
        let named = |s: &LoadedSignature| s.signature.description == name;
        let index = pdf.signatures.iter().position(named).unwrap();
        let image = pdf.signatures[index].bitmap.clone();
        save(&mut pdf, Message::PlaceSignature(index));
        let rect = reopened_rect(&pdf);
        let points = rect.width() / image.width as f32;
        assert!((rect.height() / image.height as f32 - points).abs() < 0.001);
        widths.push((rect.width(), points));
        if at == 1 {
            // A size a person gives it stays.
            let corner = Point::new(rect.x1, rect.y1);
            let by = Point::new(corner.x + rect.width(), corner.y + rect.height());
            drag(&mut pdf, corner, by);
            assert!((reopened_rect(&pdf).width() - 2. * rect.width()).abs() < 0.1);
        }
        let removed = test_output(pdf.update(Message::RemoveSignature(index)));
        let _ = pdf.update(removed);
    }
    assert!((widths[0].0 - 180.).abs() < 0.2, "{widths:?}");
    assert!(widths[1].0 < 40. && widths[3].0 > 200., "{widths:?}");
    for (_, points) in &widths {
        assert!((points - widths[0].1).abs() < 0.0005, "{widths:?}");
    }
}

#[test]
fn tall_signature_fits_the_page_without_distortion() {
    let (_dir, mut pdf) = crate::pdf::window::tests::open_test_pdf();
    let image = Arc::new(Bitmap {
        width: 10,
        height: 40,
        pixels: vec![0; 1600],
    });
    save(
        &mut pdf,
        Message::Edit(EditMessage::PlaceStamp {
            image,
            subject: "Signature".into(),
            width: None,
        }),
    );
    let rect = MupdfEngine
        .open(pdf.path())
        .unwrap()
        .annotations(0)
        .unwrap()[0]
        .rect;
    assert!(
        rect.y0 >= 0. && rect.y1 <= 300. && (rect.height() - 4. * rect.width()).abs() < 0.01,
        "{rect:?}"
    );
}

#[test]
fn quick_stamps_land_at_the_click_and_keep_their_ink_and_date_after_undo() {
    use crate::pdf::markup::{QuickStamp, Tool};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("marks.pdf");
    let mut pdf = open_form(&path, 90);
    for (stamp, x) in [
        (QuickStamp::Check, 120.),
        (QuickStamp::Cross, 200.),
        (QuickStamp::Date, 320.),
    ] {
        let _ = pdf.update(Message::Edit(EditMessage::SetTool(Tool::Stamp(stamp))));
        let point = Point::new(x, 300.);
        let (x, y) = pdf.viewer().unwrap().layout.to_document(1, point).unwrap();
        let _ = pdf.update(Message::Viewer(PdfMessage::Press {
            x,
            y,
            clicks: 1,
            link: None,
        }));
        save(&mut pdf, Message::Viewer(PdfMessage::Release { x, y }));
        let viewer = pdf.viewer().unwrap();
        assert_eq!(viewer.edit.tool, Tool::Select);
        let (page, mark) = viewer.selected_annotation().unwrap();
        assert_eq!(page, 1);
        let center = mark.rect.center();
        assert!((center.x - point.x).hypot(center.y - point.y) < 0.01);
        assert_eq!(mark.contents, stamp.text());
    }
    let read = || {
        let mut doc = MupdfEngine.open(&path).unwrap();
        assert!(doc.authenticate("test"));
        assert!(doc.annotations(0).unwrap().is_empty());
        doc.annotations(1).unwrap()
    };
    let marks = read();
    assert_eq!(marks.len(), 3);
    let date = &marks[2];
    let center = date.rect.center();
    drag(&mut pdf, center, Point::new(center.x, center.y + 60.));
    let moved = read()[2].rect;
    assert!((moved.y0 - date.rect.y0 - 60.).abs() < 0.01);
    drag(
        &mut pdf,
        Point::new(moved.x1, moved.y1),
        Point::new(moved.x1 + moved.width(), moved.y1 + moved.height()),
    );
    let resized = read();
    assert!((resized[2].rect.width() - 2. * moved.width()).abs() < 0.01);
    assert_eq!(resized[2].contents, date.contents);
    let picture = render_page(&path);
    for mark in &resized {
        let r = mark.rect;
        let ink = ::image::imageops::crop_imm(
            &picture,
            (2. * r.x0) as u32,
            (2. * r.y0) as u32,
            (2. * r.width()) as u32,
            (2. * r.height()) as u32,
        )
        .to_image();
        assert!(
            ink.pixels().filter(|p| p[1] < 180).count() > 100,
            "{:?}",
            mark.contents
        );
    }
    save(&mut pdf, Message::Edit(EditMessage::Undo));
    assert_eq!(read()[2].rect, moved);
    save(&mut pdf, Message::Edit(EditMessage::Undo));
    assert_eq!(read()[2].rect, date.rect);
    save(&mut pdf, Message::Edit(EditMessage::Undo));
    assert_eq!(read().len(), 2);
    save(&mut pdf, Message::Edit(EditMessage::Redo));
    assert_eq!(read()[2].contents, date.contents);
}
