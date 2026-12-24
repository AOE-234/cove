use crate::common::{self, assemble_pdf, stream_object};
use crate::harness::{
    cove_fields, display_of, edit_doc, export_handle, insert_doc, markup_of, open_handle,
    save_handle, set_field,
};
use prev_pdf::engine::ExportOptions;
use prev_pdf::geometry::PixelRect;
use prev_pdf::worker::Edit;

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
