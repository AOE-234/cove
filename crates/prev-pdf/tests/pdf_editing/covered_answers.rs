use crate::covered_marks::{Parts, look, part, pdf, redact, words};
use crate::harness::{
    cove_fields, open_handle, pdftk_fields, qpdf_whole_file, save_handle, set_field,
};
use prev_pdf::geometry::Rect;
use std::collections::BTreeSet;

#[test]
fn a_covered_answer_leaves_the_other_boxes_of_its_field() {
    let looks = "/AP << /N << /KEPTon @kept@ /Off @kept@ >> /R << /KEPTon @look@ >> /D @look@ >>";
    let cases = [
        ("bare", "/FT /Btn /V /SECRETbare", "", ""),
        (
            "own",
            "/FT /Btn /V /SECRETown",
            "/AP << /N << /SECRETown @look@ >> >>",
            looks,
        ),
        (
            "stale",
            "/FT /Btn /V /SECRETstale",
            "/AS /Off /AP << /N << /SECRETstale @look@ >> >>",
            looks,
        ),
        (
            "nameless",
            "/FT /Btn /V /SECRETnameless",
            "/AP << /N << /Off @look@ >> >>",
            looks,
        ),
        (
            "drawn",
            "/FT /Btn /V (SECRETdrawn)",
            "/AP << /N @look@ >>",
            looks,
        ),
        (
            "spared",
            "/FT /Btn /Ff 49152 /V /KEPTon",
            "/AP << /N << /SECRETno @look@ >> >>",
            "/AP << /N << /KEPTon @kept@ /Off @kept@ >> >>",
        ),
        (
            "typed",
            "/FT /Tx /V (SECRETtyped)",
            "",
            "/AP << /N @look@ /R @look@ /D @look@ >>",
        ),
    ];
    let list = |end: &str| cases.map(|case| format!("@{}{end}@", case.0)).join(" ");
    let mut parts = Parts::new();
    part(
        &mut parts,
        "catalog",
        format!(
            "<< /Type /Catalog /Pages @pages@ /AcroForm << /NeedAppearances true /Fields [{}] /DA (/Helv 9 Tf 0 g) /DR << /Font << /Helv @font@ >> >> >> >>",
            list("")
        ),
    );
    part(
        &mut parts,
        "pages",
        "<< /Type /Pages /Resources << >> /MediaBox [0 0 300 300] /Kids [@one@ @two@] /Count 2 >>",
    );
    for (page, end) in [("one", "under"), ("two", "other")] {
        part(
            &mut parts,
            page,
            format!("<< /Type /Page /Parent @pages@ /Annots [{}] >>", list(end)),
        );
    }
    part(
        &mut parts,
        "font",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    );
    part(&mut parts, "look", look("SECRETlook"));
    part(&mut parts, "kept", look("KEPTlook"));
    for (name, field, under, other) in cases {
        part(
            &mut parts,
            name,
            format!("<< /T ({name}) {field} /Kids [@{name}under@ @{name}other@] >>"),
        );
        for (end, page, entries) in [("under", "one", under), ("other", "two", other)] {
            part(
                &mut parts,
                &format!("{name}{end}"),
                format!(
                    "<< /Type /Annot /Subtype /Widget /F 4 /P @{page}@ /Parent @{name}@ /Rect [50 50 150 70] {entries} >>"
                ),
            );
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "shared.pdf", &pdf(parts));
    redact(&handle, 0, Rect::new(40., 220., 160., 260.));
    save_handle(&handle, &path);
    assert_eq!(words(&qpdf_whole_file(&path), "SECRET"), BTreeSet::new());
    let (again, _, path) = open_handle(&dir, "again.pdf", &std::fs::read(&path).unwrap());
    for (name, value) in cove_fields(&again, 1) {
        let left = if name == "spared" { "KEPTon" } else { "" };
        assert_eq!(value.trim_start_matches("Off"), left, "{name}");
    }
    set_field(&again, 1, "own", "KEPTon");
    set_field(&again, 1, "typed", "typed later");
    save_handle(&again, &path);
    qpdf_whole_file(&path);
    let read = pdftk_fields(&path, true);
    for (name, value) in [
        ("own", "KEPTon"),
        ("typed", "typed later"),
        ("spared", "KEPTon"),
    ] {
        assert!(read.contains(&(name.into(), value.into())), "{read:?}");
    }
}
