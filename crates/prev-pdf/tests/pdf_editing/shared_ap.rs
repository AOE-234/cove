use crate::common::{self, assemble_pdf, stream_object};
use crate::harness::{
    cove_fields, display_of, edit_doc, export_handle, insert_doc, markup_of, open_handle,
    qpdf_check, save_handle, set_field,
};
use prev_pdf::engine::{Engine, ExportOptions, Marks};
use prev_pdf::geometry::PixelRect;
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::Edit;
use std::path::Path;
use std::process::Command;

#[test]
fn marks_alike_on_two_pages_stay_two_in_an_export() {
    let dir = tempfile::tempdir().unwrap();
    let page = |marks: u32| {
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Annots {marks} 0 R >>")
            .into_bytes()
    };
    let grade = b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade) /Rect [20 200 120 230] \
/F 4 /DA (/Helv 12 Tf 0 g) >>";
    let remark = b"<< /Type /Annot /Subtype /Text /Rect [20 20 40 40] /Contents (See me) >>";
    let class = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [6 0 R 7 0 R] \
/DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> >> >>"
            .to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec(),
        page(8),
        page(9),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        grade.to_vec(),
        grade.to_vec(),
        b"[6 0 R 10 0 R]".to_vec(),
        b"[7 0 R 11 0 R]".to_vec(),
        remark.to_vec(),
        remark.to_vec(),
    ]);
    let grade_first = |name: &str, bytes: &[u8]| {
        let (handle, _, path) = open_handle(&dir, name, bytes);
        set_field(&handle, 0, "grade", "94");
        let remark = markup_of(&handle, 0).annotations[0].id.clone();
        edit_doc(&handle, 0, Edit::Remove(remark));
        save_handle(&handle, &path);
        let (saved, _, _) = open_handle(&dir, "saved.pdf", &std::fs::read(&path).unwrap());
        [0, 1].map(|page| {
            let grade = cove_fields(&saved, page)[0].1.clone();
            (grade, markup_of(&saved, page).annotations.len())
        })
    };
    let wanted = [("94".to_owned(), 0), (String::new(), 1)];
    let (handle, _, _) = open_handle(&dir, "class.pdf", &class);
    let export = dir.path().join("export.pdf");
    export_handle(&handle, ExportOptions::default(), &export);
    let export = std::fs::read(&export).unwrap();
    assert_eq!(grade_first("original.pdf", &class), wanted, "the original");
    assert_eq!(grade_first("copy.pdf", &export), wanted, "the export");
}

#[test]
fn a_grade_shows_on_its_page_alone_though_two_boxes_share_a_picture() {
    let dir = tempfile::tempdir().unwrap();
    let page = |mark: u32| {
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Annots [{mark} 0 R] >>")
            .into_bytes()
    };
    let grade = |pictures: u32| {
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade) /Rect [20 200 120 230] /F 4 \
/DA (/Helv 12 Tf 0 g) /AP {pictures} 0 R >>"
        )
        .into_bytes()
    };
    for second in [9, 8] {
        let class = assemble_pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [6 0 R 7 0 R] \
/DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> >> >>"
                .to_vec(),
            b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec(),
            page(6),
            page(7),
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
            grade(8),
            grade(second),
            b"<< /N 10 0 R >>".to_vec(),
            b"<< /N 10 0 R >>".to_vec(),
            stream_object("/Type /XObject /Subtype /Form /BBox [0 0 100 30]", b" "),
        ]);
        let (handle, _, _) = open_handle(&dir, "class.pdf", &class);
        let export = dir.path().join("export.pdf");
        export_handle(&handle, ExportOptions::default(), &export);
        let export = std::fs::read(&export).unwrap();
        let other = common::navigation_fixture();
        for (which, bytes) in [("file", &class), ("export", &export), ("insert", &other)] {
            let (handle, _, path) = open_handle(&dir, "graded.pdf", bytes);
            if which == "insert" {
                insert_doc(&handle, 0, class.clone());
            }
            set_field(&handle, 0, "grade", "94");
            save_handle(&handle, &path);
            let (saved, _, _) = open_handle(&dir, "saved.pdf", &std::fs::read(&path).unwrap());
            let shows = [0, 1].map(|page| {
                let place = PixelRect {
                    x: 20,
                    y: 70,
                    width: 100,
                    height: 30,
                };
                let drawn = display_of(&saved, page).render(1.0, place).unwrap();
                drawn.pixels.chunks(4).any(|pixel| pixel[0] < 128)
            });
            assert_eq!(shows, [true, false], "the {which}, second list {second}");
        }
    }
}

/// Two notes with one picture. The first is on a layer that is off: a flat copy
/// must not show it, and must still show the other.
#[test]
fn a_note_on_a_hidden_layer_stays_hidden_in_a_flat_copy() {
    let note = |place: &str| {
        format!("<< /Type /Annot /Subtype /FreeText /F 4 /Contents (Answer) /DA (/Helv 12 Tf 0 g) /AP << /N 5 0 R >> {place} >>").into_bytes()
    };
    for layer in ["10 0 R", "<< /Type /OCMD /OCGs 10 0 R >>"] {
        let form = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 9 0 R /OCProperties << /OCGs [10 0 R] /D << /OFF [10 0 R] /Order [10 0 R] >> >> >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [7 0 R 8 0 R] >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        stream_object(
            "/Type /XObject /Subtype /Form /BBox [0 0 100 20] /Resources << /Font << /Helv 4 0 R >> >>",
            b"BT /Helv 12 Tf 4 6 Td (Answer) Tj ET",
        ),
        b"(Nothing leads here)".to_vec(),
        note(&format!("/Rect [72 700 172 720] /OC {layer}")),
        note("/Rect [72 600 172 620]"),
        b"<< /Type /StructTreeRoot /K << /Type /StructElem /S /Annot /P 9 0 R /Pg 3 0 R /K << /Type /OBJR /Obj 7 0 R >> >> >>".to_vec(),
        b"<< /Type /OCG /Name (Key) >>".to_vec(),
    ]);
        let dir = tempfile::tempdir().unwrap();
        let (handle, _, _) = open_handle(&dir, "slides.pdf", &form);
        let flat = dir.path().join("flat.pdf");
        let options = ExportOptions {
            marks: Marks::Flatten,
            ..ExportOptions::default()
        };
        export_handle(&handle, options, &flat);
        let out = Command::new("pdftotext")
            .arg(&flat)
            .arg("-")
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8(out.stdout).unwrap().trim(),
            "Answer",
            "{layer}"
        );
        let spots = |y: i32| {
            let area = PixelRect {
                x: 72,
                y,
                width: 100,
                height: 20,
            };
            let page = MupdfEngine.open(&flat).unwrap().display(0).unwrap();
            let drawn = page.render(1.0, area).unwrap();
            drawn
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|px| px[0] < 128)
                .count()
        };
        assert_eq!(spots(72), 0, "{layer}");
        assert!(spots(172) > 20);
    }
}

/// The list of fonts and pictures is written in the page tree, for all pages.
#[test]
fn a_flat_copy_keeps_the_words_and_pictures_of_pages_with_one_list() {
    let page = |n: usize| {
        let marks = if n < 3 {
            format!("/Annots [{} 0 R]", 12 + n)
        } else {
            String::new()
        };
        format!(
            "<< /Type /Page /Parent 2 0 R /Contents {} 0 R {marks} >>",
            6 + n
        )
        .into_bytes()
    };
    let content = |n: usize| {
        let words = format!(
            "q 90 0 0 90 20 20 cm /P{n} Do Q BT /F{n} 18 Tf 20 150 Td (Words of page {n}) Tj ET"
        );
        stream_object("", words.as_bytes())
    };
    let picture = |n: u8| {
        let dict = "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceRGB \
/BitsPerComponent 8";
        stream_object(dict, &[n * 60, 90, 200 - n * 60])
    };
    let mark = |y: u32| {
        format!(
            "<< /Type /Annot /Subtype /Stamp /F 4 /Rect [120 {y} 180 {}] /AP << /N 15 0 R >> >>",
            y + 30
        )
        .into_bytes()
    };
    let class = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 3 /MediaBox [0 0 200 200] /Kids [4 0 R 5 0 R 6 0 R] \
/Resources << /Font << /F1 16 0 R /F2 17 0 R /F3 18 0 R >> \
/XObject << /P1 10 0 R /P2 11 0 R /P3 12 0 R >> >> >>"
            .to_vec(),
        b"(Nothing leads here)".to_vec(),
        page(1),
        page(2),
        page(3),
        content(1),
        content(2),
        content(3),
        picture(1),
        picture(2),
        picture(3),
        mark(20),
        mark(60),
        stream_object(
            "/Type /XObject /Subtype /Form /BBox [0 0 60 30]",
            b"1 0 0 rg 5 5 50 20 re f",
        ),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman >>".to_vec(),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, original) = open_handle(&dir, "class.pdf", &class);
    let poppler = |program: &str, path: &Path| {
        let out = Command::new(program)
            .arg(path)
            .args((program == "pdftotext").then_some("-"))
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    };
    let words = poppler("pdftotext", &original);
    for n in 1..=3 {
        let page = format!("Words of page {n}");
        assert!(String::from_utf8_lossy(&words).contains(&page));
    }
    let flat = dir.path().join("flat.pdf");
    for pages in [None, Some(vec![0, 1, 2])] {
        let options = ExportOptions {
            marks: Marks::Flatten,
            pages: pages.clone(),
            ..ExportOptions::default()
        };
        export_handle(&handle, options, &flat);
        qpdf_check(&flat);
        assert!(poppler("pdftotext", &flat) == words, "words, {pages:?}");
        assert!(
            poppler("pdftoppm", &flat) == poppler("pdftoppm", &original),
            "looks, {pages:?}"
        );
        let copy = MupdfEngine.open(&flat).unwrap();
        for page in 0..3 {
            assert!(copy.marks_and_fields(page).unwrap().0.unwrap().is_empty());
        }
    }
    assert!(std::fs::read(&original).unwrap() == class);
}
