//! Ordinary saving and exporting, with no failure anywhere, written to a
//! folder for comparing what two builds of prev write. Runs only when
//! asked: `PREV_COMPARE_DIR=<folder> cargo test ... write_ordinary_outputs
//! -- --ignored`. Inputs are made once, in `<folder>/../inputs`, so two
//! builds start from the very same bytes; notes have fixed ids.
//!
//! It uses only what both the reviewed build and its successor have.

use super::*;
use prev_pdf::engine::ExportOptions;

const AMPLE: Duration = Duration::from_secs(15);

fn fixed_note(id: &str, page: usize, text: &str) -> AgentEdit {
    let mut annotation = Annotation::new(id.to_owned(), Kind::Note, Rect::new(10., 10., 35., 35.));
    annotation.contents = text.into();
    AgentEdit::Add { page, annotation }
}

fn student(name: &str) -> Vec<u8> {
    let content = |page: usize| {
        let mut stream = vec![b' '; 8 * 1024];
        stream.extend_from_slice(
            format!("\nBT /F1 18 Tf 50 400 Td ({name} STUDENT PAGE {page}) Tj ET\n").as_bytes(),
        );
        fixture::stream_object("", &stream)
    };
    let page = |contents: usize| {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {contents} 0 R \
/Resources << /Font << /F1 6 0 R >> >> >>"
        )
        .into_bytes()
    };
    fixture::assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 3 /Kids [3 0 R 4 0 R 5 0 R] >>".to_vec(),
        page(7),
        page(8),
        page(9),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        content(1),
        content(2),
        content(3),
    ])
}

fn picture(width: u32, height: u32, format: ::image::ImageFormat) -> Vec<u8> {
    let image = ::image::RgbImage::from_fn(width, height, |x, y| {
        ::image::Rgb([(x * 5) as u8, (y * 9) as u8, ((x + y) * 3) as u8])
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    image.write_to(&mut bytes, format).unwrap();
    bytes.into_inner()
}

struct Cases {
    out: PathBuf,
}

impl Cases {
    /// A folder for case `name` with `file` in it, holding `bytes`.
    fn case(&self, name: &str, file: &str, bytes: &[u8]) -> PathBuf {
        let dir = self.out.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = std::fs::canonicalize(dir).unwrap();
        let path = dir.join(file);
        std::fs::write(&path, bytes).unwrap();
        path
    }
}

fn close(driver: &mut Driver, id: window::Id) {
    driver.send(Message::CloseRequested(id));
    assert!(driver.run_until(AMPLE, |driver| driver.closed.contains(&id)));
    driver.run_for(Duration::from_millis(200));
}

fn pdf_export(
    driver: &mut Driver,
    id: window::Id,
    choices: &[pdf_window::ExportMessage],
    to: &Path,
) {
    driver.export(id, choices, to);
    assert!(
        driver.run_until(AMPLE, |_| to.is_file()),
        "{}",
        to.display()
    );
    driver.run_for(Duration::from_millis(2000));
}

fn image_edit(driver: &mut Driver, id: window::Id, edit: image_window::Edit) {
    driver.send(Message::Image(
        driver.prev.doc(id),
        image_window::Message::Edit(edit),
    ));
}

#[test]
#[ignore]
fn write_ordinary_outputs() {
    let Some(out) = std::env::var_os("PREV_COMPARE_DIR").map(PathBuf::from) else {
        return;
    };
    let inputs = out.parent().unwrap().join("inputs");
    std::fs::create_dir_all(&inputs).unwrap();
    let input = |name: &str, make: &dyn Fn() -> Vec<u8>| -> Vec<u8> {
        let path = inputs.join(name);
        if !path.exists() {
            std::fs::write(&path, make()).unwrap();
        }
        std::fs::read(&path).unwrap()
    };
    let form = input("form.pdf", &fixture::form_fixture);
    let protected = input("protected.pdf", &|| {
        MupdfEngine
            .open(&inputs.join("form.pdf"))
            .unwrap()
            .export(&ExportOptions {
                password: Some("secret".into()),
                ..Default::default()
            })
            .unwrap()
    });
    let pages = input("student.pdf", &|| student("OLD"));
    let png = input("photo.png", &|| picture(40, 20, ::image::ImageFormat::Png));
    let jpeg = input("photo.jpg", &|| picture(48, 32, ::image::ImageFormat::Jpeg));
    let cases = Cases { out };

    // PDF: edits written by the autosave, by closing and by quitting.
    {
        let path = cases.case("pdf-autosave", "original.pdf", &form);
        let mut driver = Driver::new();
        let id = driver.open(&path);
        driver.edit(id, fixed_note("compare-1", 0, "Grade B"));
        driver.edit(id, fill(&path, "Ada Lovelace"));
        driver.send(Message::Pdf(
            driver.prev.doc(id),
            pdf_window::Message::PageAction(pdf_window::PageAction::RotateRight),
        ));
        driver.run_for(Duration::from_millis(2500));
        driver.edit(id, fixed_note("compare-2", 0, "Grade B+"));
        driver.run_for(Duration::from_millis(2500));
        close(&mut driver, id);
    }
    {
        let path = cases.case("pdf-close", "original.pdf", &form);
        let mut driver = Driver::new();
        let id = driver.open(&path);
        driver.edit(id, fixed_note("compare-1", 0, "Grade A"));
        driver.edit(
            id,
            AgentEdit::Field {
                page: 0,
                field: Box::new(field_on_disk(&path, "agree")),
                value: "Yes".into(),
            },
        );
        close(&mut driver, id);
    }
    {
        let path = cases.case("pdf-quit", "original.pdf", &form);
        let mut driver = Driver::new();
        let id = driver.open(&path);
        driver.edit(id, fixed_note("compare-1", 0, "Grade C"));
        driver.quit(id);
        assert!(driver.run_until(AMPLE, |driver| driver.exited));
    }
    {
        let path = cases.case("pdf-pages", "original.pdf", &pages);
        let mut driver = Driver::new();
        let id = driver.open(&path);
        driver.edit(id, fixed_note("compare-1", 2, "Page three grade"));
        driver.send(Message::Pdf(
            driver.prev.doc(id),
            pdf_window::Message::PageAction(pdf_window::PageAction::RotateLeft),
        ));
        close(&mut driver, id);
    }
    {
        let path = cases.case("pdf-redact", "original.pdf", &pages);
        let mut driver = Driver::new();
        let id = driver.open(&path);
        let redact = Annotation::new(
            "compare-redact".to_owned(),
            Kind::Redact,
            Rect::new(40., 370., 400., 420.),
        );
        driver.edit(
            id,
            AgentEdit::Add {
                page: 0,
                annotation: redact,
            },
        );
        driver.run_for(Duration::from_millis(300));
        driver.send(Message::Pdf(
            driver.prev.doc(id),
            pdf_window::Message::ApplyRedactions,
        ));
        driver.run_for(Duration::from_millis(500));
        close(&mut driver, id);
    }
    {
        let path = cases.case("pdf-protected", "original.pdf", &protected);
        let mut driver = Driver::new();
        let id = driver.open_locked(&path, "secret");
        driver.edit(id, fixed_note("compare-1", 0, "Protected grade"));
        close(&mut driver, id);
    }
    // PDF exports right after an edit, each of every kind.
    let exports: [(&str, Vec<pdf_window::ExportMessage>, &str); 6] = [
        ("plain", vec![], "copy.pdf"),
        (
            "flatten",
            vec![pdf_window::ExportMessage::Flatten(true)],
            "copy.pdf",
        ),
        (
            "reduce",
            vec![pdf_window::ExportMessage::Reduce(true)],
            "copy.pdf",
        ),
        (
            "selected",
            vec![pdf_window::ExportMessage::SelectedOnly(true)],
            "copy.pdf",
        ),
        (
            "png",
            vec![pdf_window::ExportMessage::Format(
                prev::pdf::export::Format::Png,
            )],
            "copy.png",
        ),
        (
            "password",
            vec![
                pdf_window::ExportMessage::Encrypt(true),
                pdf_window::ExportMessage::Password("copy".into()),
                pdf_window::ExportMessage::Confirm("copy".into()),
            ],
            "copy.pdf",
        ),
    ];
    for (name, choices, copy) in &exports {
        for (source, bytes) in [("form", &form), ("protected", &protected)] {
            let path = cases.case(&format!("export-{name}-{source}"), "original.pdf", bytes);
            let mut driver = Driver::new();
            let id = if source == "protected" {
                driver.open_locked(&path, "secret")
            } else {
                driver.open(&path)
            };
            driver.edit(id, fixed_note("compare-1", 0, "Exported grade"));
            pdf_export(&mut driver, id, choices, &path.with_file_name(copy));
            driver.edit(id, fixed_note("compare-2", 0, "Later grade"));
            close(&mut driver, id);
        }
    }
    // Images: turned, coloured, cropped, captioned, exported.
    for (name, file, bytes) in [("png", "photo.png", &png), ("jpeg", "photo.jpg", &jpeg)] {
        {
            let path = cases.case(&format!("image-rotate-{name}"), file, bytes);
            let mut driver = Driver::new();
            let id = driver.open(&path);
            image_edit(&mut driver, id, image_window::Edit::RotateRight);
            driver.run_for(Duration::from_millis(2500));
            image_edit(&mut driver, id, image_window::Edit::FlipHorizontal);
            close(&mut driver, id);
        }
        {
            let path = cases.case(&format!("image-colour-{name}"), file, bytes);
            let mut driver = Driver::new();
            let id = driver.open(&path);
            image_edit(
                &mut driver,
                id,
                image_window::Edit::Color(prev_image::edit::ColorAdjust {
                    exposure: 0.4,
                    ..Default::default()
                }),
            );
            image_edit(&mut driver, id, image_window::Edit::ColorCommitted);
            driver.run_for(Duration::from_millis(2500));
            close(&mut driver, id);
        }
        {
            let path = cases.case(&format!("image-caption-{name}"), file, bytes);
            let mut driver = Driver::new();
            let id = driver.open(&path);
            driver.send(Message::Image(
                driver.prev.doc(id),
                image_window::Message::TogglePanel(image_window::Panel::Inspector),
            ));
            driver.run_for(Duration::from_millis(300));
            driver.send(Message::Image(
                driver.prev.doc(id),
                image_window::Message::DescriptionChanged("Compare caption".into()),
            ));
            driver.send(Message::Image(
                driver.prev.doc(id),
                image_window::Message::SaveMetadata,
            ));
            driver.run_for(Duration::from_millis(800));
            close(&mut driver, id);
        }
        for format in ["png", "jpeg"] {
            let path = cases.case(&format!("image-export-{name}-to-{format}"), file, bytes);
            let copy = path.with_file_name(format!("copy.{format}"));
            let mut driver = Driver::new();
            let id = driver.open(&path);
            image_edit(&mut driver, id, image_window::Edit::RotateLeft);
            driver.run_for(Duration::from_millis(300));
            driver.send(Message::Image(
                driver.prev.doc(id),
                image_window::Message::Export,
            ));
            driver.send(Message::Image(
                driver.prev.doc(id),
                image_window::Message::ExportFormat(format),
            ));
            driver.send(Message::Image(
                driver.prev.doc(id),
                image_window::Message::ExportTarget(Ok(Some((copy.clone(), Vec::new())))),
            ));
            assert!(driver.run_until(AMPLE, |_| copy.is_file()));
            driver.run_for(Duration::from_millis(300));
            close(&mut driver, id);
        }
    }
}
