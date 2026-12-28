//! A tagged PDF repeats its words outside the page, for screen readers and
//! for copying. Words that are redacted must be gone from those places too.

use crate::common::{assemble_pdf, stream_object};
use crate::harness::{edit_doc, open_handle, page_edit, page_text, qpdf_whole_file, save_handle};
use prev_pdf::annotation::{Annotation, Kind, new_id};
use prev_pdf::engine::Engine;
use prev_pdf::geometry::Rect;
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{Edit, PageEdit, PageOutcome};

/// One line of the page: its content, and the entries of its tag.
struct Line {
    content: &'static str,
    tag: &'static str,
}

/// What is typed at the left edge is redacted; what is 228 points further
/// right is not.
const LINES: [Line; 8] = [
    // The whole tag goes, so nothing of it is written to the page.
    Line {
        content: "(SECRETA) Tj",
        tag: "/ActualText (SECRETA) /E (SECRETA long)",
    },
    Line {
        content: "(SECRETB) Tj 228 0 Td (keptwords) Tj",
        tag: "/ActualText (SECRETB keptwords)",
    },
    // One description matches the letters and the other does not.
    Line {
        content: "(SECRETC) Tj",
        tag: "/Alt (Portrait) /ActualText (SECRETC)",
    },
    // The words the tag gives go on past the letters shown.
    Line {
        content: "(SEC) Tj 228 0 Td (shown) Tj",
        tag: "/ActualText (SECRETD)",
    },
    // Tags with the words in the page itself, and in its resources.
    Line {
        content: "/Span << /ActualText (SECRETE) >> BDC (SECRETE) Tj 228 0 Td (end) Tj EMC",
        tag: "",
    },
    Line {
        content: "/Span /Named BDC (SECRETF) Tj 228 0 Td (end) Tj EMC",
        tag: "",
    },
    // The letters are in a form drawn inside the tag.
    Line {
        content: "ET /Fm Do BT",
        tag: "/ActualText (SECRETG)",
    },
    Line {
        content: "228 0 Td (untouched) Tj",
        tag: "/ActualText (still described)",
    },
];

fn tagged() -> Vec<u8> {
    const FIRST_TAG: usize = 11;
    let mut content = String::new();
    let mut tags = Vec::new();
    let mut references = String::new();
    for (index, line) in LINES.iter().enumerate() {
        let y = 700 - 50 * index;
        content.push_str(&format!(
            "/P << /MCID {index} >> BDC BT /F1 14 Tf 72 {y} Td {} ET EMC\n",
            line.content
        ));
        tags.push(
            format!(
                "<< /Type /StructElem /S /Span /P 8 0 R /Pg 3 0 R /K {index} {} >>",
                line.tag
            )
            .into_bytes(),
        );
        references.push_str(&format!("{} 0 R ", FIRST_TAG + index));
    }
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 7 0 R /MarkInfo << /Marked true >> >>"
            .to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /StructParents 0 \
/Resources << /Font << /F1 5 0 R >> /XObject << /Fm 6 0 R >> \
/Properties << /Named 10 0 R >> >> >>"
            .to_vec(),
        stream_object("", content.as_bytes()),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        stream_object(
            "/Type /XObject /Subtype /Form /BBox [0 0 612 792] \
/Resources << /Font << /F1 5 0 R >> >>",
            b"BT /F1 14 Tf 72 400 Td (SECRETG) Tj ET",
        ),
        b"<< /Type /StructTreeRoot /K 8 0 R /ParentTree 9 0 R >>".to_vec(),
        // The paragraph around every line repeats one of them.
        format!(
            "<< /Type /StructElem /S /P /P 7 0 R /K [{references}] \
/ActualText (All of SECRETH) /T (SECRETH) >>"
        )
        .into_bytes(),
        format!("<< /Nums [0 [{references}]] >>").into_bytes(),
        b"<< /ActualText (SECRETF) >>".to_vec(),
    ];
    objects.extend(tags);
    assemble_pdf(&objects)
}

#[test]
fn redacted_words_are_gone_from_every_tag_of_the_saved_file() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "tagged.pdf", &tagged());
    let left_column = Annotation::new(new_id(), Kind::Redact, Rect::new(60., 60., 280., 480.));
    edit_doc(&handle, 0, Edit::Add(left_column, None));
    page_edit(&handle, PageEdit::ApplyRedactions);
    save_handle(&handle, &path);

    let written = qpdf_whole_file(&path);
    let left: Vec<&str> = [
        "SECRETA", "SECRETB", "SECRETC", "SECRETD", "RETD", "SECRETE", "SECRETF", "SECRETG",
        "SECRETH",
    ]
    .into_iter()
    .filter(|words| written.contains(words))
    .collect();
    assert!(left.is_empty(), "still in the saved file: {left:?}");
    // What stays on the page stays described.
    for words in ["/ActualText ( keptwords)", "/ActualText (still described)"] {
        assert!(written.contains(words), "no {words} in {written}");
    }

    let shown = page_text(&*MupdfEngine.open(&path).unwrap().display(0).unwrap());
    assert!(!shown.contains("SEC"), "{shown}");
    for words in ["keptwords", "shown", "end", "still described"] {
        assert!(shown.contains(words), "{shown}");
    }
}

#[test]
fn redaction_removes_the_words_that_stand_in_for_letters() {
    let pdf = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /MarkInfo << /Marked true >> /StructTreeRoot 6 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /StructParents 0 \
/Resources << /Font << /F1 5 0 R >> /Properties << /MC0 << /ActualText (SECRET-2) >> >> >> >>"
            .to_vec(),
        stream_object(
            "",
            b"BT /F1 18 Tf 72 700 Td (Visible text) Tj ET\n\
/Span << /ActualText (SECRET-1) /Alt (SECRET-1) /E (SECRET-1) >> BDC BT /F1 18 Tf 72 640 Td (SECRET-1) Tj ET EMC\n\
/Span /MC0 BDC BT /F1 18 Tf 72 620 Td (SECRET-2) Tj ET EMC\n\
/P << /MCID 0 >> BDC BT /F1 18 Tf 72 600 Td (SECRET-3) Tj ET EMC\n",
        ),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        b"<< /Type /StructTreeRoot /K 7 0 R /ParentTree << /Nums [0 [7 0 R]] >> >>".to_vec(),
        b"<< /Type /StructElem /S /P /P 6 0 R /Pg 3 0 R /K 0 /ActualText (SECRET-3) >>".to_vec(),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "tagged.pdf", &pdf);
    edit_doc(
        &handle,
        0,
        Edit::Add(
            Annotation::new(new_id(), Kind::Redact, Rect::new(60., 130., 300., 200.)),
            None,
        ),
    );
    assert_eq!(
        page_edit(&handle, PageEdit::ApplyRedactions).outcome,
        PageOutcome::Redacted(1)
    );
    save_handle(&handle, &path);
    let written = qpdf_whole_file(&path);
    assert!(!written.contains("SECRET"), "{written}");
    assert!(written.contains("Visible text"));
}
