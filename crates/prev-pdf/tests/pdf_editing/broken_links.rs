use crate::covered_marks::{Parts, look, part, pdf, redact, words};
use crate::harness::{cove_fields, edit_doc, note, open_handle, qpdf_whole_file, save_handle};
use prev_pdf::geometry::Rect;
use prev_pdf::worker::{DocumentHandle, Edit};
use std::collections::BTreeSet;
use std::path::PathBuf;

const COVERED: &str = "/Type /Annot /Subtype /Widget /F 4 /P @page@ /Rect [50 50 150 70]";
const BESIDE: &str = "/Type /Annot /Subtype /Widget /F 4 /P @page@ /Rect [50 200 150 220]";
fn redacted(
    catalog: &str,
    boxes: &str,
    objects: &[(&str, String)],
) -> (tempfile::TempDir, DocumentHandle, PathBuf, String) {
    let mut parts = Parts::new();
    let form = "/DA (/Helv 9 Tf 0 g) /DR << /Font << /Helv @font@ >> >>";
    part(
        &mut parts,
        "catalog",
        format!(
            "<< /Type /Catalog /Pages @pages@ /AcroForm << /SigFlags 3 {form} /Fields [{boxes}] >> {catalog} >>"
        ),
    );
    part(
        &mut parts,
        "pages",
        "<< /Type /Pages /Resources << >> /MediaBox [0 0 300 300] /Kids [@page@] /Count 1 >>",
    );
    part(
        &mut parts,
        "page",
        format!("<< /Type /Page /Parent @pages@ /Annots [{boxes}] >>"),
    );
    part(
        &mut parts,
        "font",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    );
    part(&mut parts, "look", look("SECRETlook"));
    for (name, body) in objects {
        part(&mut parts, name, body.as_str());
    }
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "broken.pdf", &pdf(parts));
    redact(&handle, 0, Rect::new(40., 220., 160., 260.));
    save_handle(&handle, &path);
    let written = qpdf_whole_file(&path);
    assert_eq!(words(&written, "SECRET"), BTreeSet::new());
    let (saved, _, _) = open_handle(&dir, "read-back.pdf", &std::fs::read(&path).unwrap());
    assert_eq!(cove_fields(&saved, 0), cove_fields(&handle, 0));
    (dir, handle, path, written)
}

#[test]
fn a_covered_fields_tag_is_emptied_under_a_missing_parent() {
    for parent in ["99 0 R", "(no tag)"] {
        let objects = [
            (
                "covered",
                format!("<< {COVERED} /FT /Tx /T (SECRETname) /V (SECRETvalue) >>"),
            ),
            (
                "tree",
                "<< /Type /StructTreeRoot /K [@tag@ @other@] >>".into(),
            ),
            (
                "tag",
                format!(
                    "<< /S /Form /P {parent} /Alt (SECRETalt) /K << /Type /OBJR /Obj @covered@ >> >>"
                ),
            ),
            (
                "other",
                "<< /S /P /P @tree@ /Alt (KEPTalt) /K << /Type /OBJR /Obj @beside@ >> >>".into(),
            ),
            ("beside", format!("<< {BESIDE} /FT /Tx /T (beside) >>")),
        ];
        let (.., written) = redacted("/StructTreeRoot @tree@", "@covered@ @beside@", &objects);
        assert!(written.contains("KEPTalt"), "{parent}");
    }
}

#[test]
fn a_look_that_is_not_there_is_dropped_from_the_other_boxes_of_a_field() {
    for look in ["99 0 R", "(no look)"] {
        for kind in ["/Tx /V (SECRETvalue)", "/Btn /V /SECRETvalue"] {
            let objects = [
                (
                    "field",
                    format!("<< /FT {kind} /T (shared) /Kids [@covered@ @beside@] >>"),
                ),
                (
                    "covered",
                    format!(
                        "<< {COVERED} /Parent @field@ /AS /SECRETvalue /AP << /N << /SECRETvalue @look@ >> >> >>"
                    ),
                ),
                (
                    "beside",
                    format!("<< {BESIDE} /Parent @field@ /AP {look} >>"),
                ),
            ];
            let (_dir, handle, _, written) = redacted("", "@covered@ @beside@", &objects);
            assert!(!written.contains(look), "{kind} {look}");
            let value = &cove_fields(&handle, 0)[0].1;
            assert!(["", "Off"].contains(&value.as_str()), "{kind} {look}");
        }
    }
}

#[test]
fn a_covered_signature_leaves_the_catalog_and_another_stays() {
    let signature = |who: &str| {
        format!(
            "<< /Type /Sig /Filter /Adobe.PPKLite /Name ({who}name) /ContactInfo ({who}contact) /Cert ({who}cert) >>"
        )
    };
    for (listed, stays) in [
        ("/DocMDP @sign@", false),
        ("/DocMDP @sign@ /UR3 @sign@", false),
        ("/DocMDP @sign@ /UR3 @other@", true),
        ("/DocMDP @other@", true),
    ] {
        let beside = if stays { "/V @other@" } else { "" };
        let objects = [
            (
                "covered",
                format!("<< {COVERED} /FT /Sig /T (SECRETbox) /V @sign@ >>"),
            ),
            (
                "beside",
                format!("<< {BESIDE} /FT /Sig /T (KEPTbox) {beside} >>"),
            ),
            ("sign", signature("SECRET")),
            ("other", signature("KEPT")),
        ];
        let permits = format!("/Perms << {listed} >>");
        let (_dir, handle, path, written) = redacted(&permits, "@covered@ @beside@", &objects);
        assert_eq!(written.contains("/Perms"), stays, "{listed}");
        for words in ["KEPTname", "KEPTcontact", "KEPTcert"] {
            assert_eq!(written.contains(words), stays, "{listed} {words}");
        }
        edit_doc(&handle, 0, Edit::Add(note("Later", 10.), None));
        save_handle(&handle, &path);
        let raw = std::fs::read(&path).unwrap();
        let ends = String::from_utf8_lossy(&raw).matches("startxref").count();
        assert_eq!(ends, if stays { 2 } else { 1 }, "{listed}");
    }
}
