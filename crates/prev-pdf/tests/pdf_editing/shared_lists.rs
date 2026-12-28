use crate::common::stream_object;
use crate::covered_marks::{Parts, look, part, pdf, redact};
use crate::harness::{
    display_of, edit_doc, export_handle, markup_of, note, open_handle, page_text, qpdf_check,
    qpdf_whole_file, save_handle,
};
use futures::executor::block_on;
use prev_pdf::engine::{ExportOptions, Marks};
use prev_pdf::geometry::Rect;
use prev_pdf::worker::{DocumentHandle, Edit, flatten};
use std::path::{Path, PathBuf};
use std::process::Command;

fn two_pages(catalog: &str, pages: [&str; 2], others: &[(&str, String)]) -> Vec<u8> {
    let mut parts = Parts::new();
    part(
        &mut parts,
        "catalog",
        format!("<< /Type /Catalog /Pages @pages@ {catalog} >>"),
    );
    part(
        &mut parts,
        "pages",
        "<< /Type /Pages /Kids [@first@ @second@] /Count 2 >>",
    );
    for ((name, words), page) in [("first", "One"), ("second", "Two")].into_iter().zip(pages) {
        part(
            &mut parts,
            name,
            format!(
                "<< /Type /Page /Parent @pages@ /MediaBox [0 0 300 300] /Contents @{name}words@ {page} >>"
            ),
        );
        let words = format!("BT /Helv 12 Tf 20 280 Td ({words}) Tj ET");
        let words = String::from_utf8(stream_object("", words.as_bytes())).unwrap();
        part(&mut parts, &format!("{name}words"), words);
    }
    part(
        &mut parts,
        "font",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    );
    for (name, body) in others {
        part(&mut parts, name, body.as_str());
    }
    pdf(parts)
}

fn mark(subtype: &str, entries: &str) -> String {
    format!("<< /Type /Annot /Subtype /{subtype} /F 4 {entries} >>")
}

fn notes(handle: &DocumentHandle) -> [Vec<String>; 2] {
    [0, 1].map(|page| {
        let marks = markup_of(handle, page).annotations;
        marks.into_iter().map(|mark| mark.contents).collect()
    })
}

fn links(handle: &DocumentHandle) -> [usize; 2] {
    [0, 1].map(|page| flatten(block_on(handle.links(page))).unwrap().len())
}

fn reopened(handle: &DocumentHandle, path: &Path) -> (tempfile::TempDir, DocumentHandle) {
    save_handle(handle, path);
    qpdf_check(path);
    let dir = tempfile::tempdir().unwrap();
    let (again, _, _) = open_handle(&dir, "again.pdf", &std::fs::read(path).unwrap());
    (dir, again)
}

const RESOURCES: &str = "/Resources << /Font << /Helv @font@ >> >>";
const LINK: &str = "/Rect [100 100 200 120] /A << /S /URI /URI (https://example.org) >>";

fn one_list(link_inside: bool) -> Vec<u8> {
    let link = mark("Link", LINK);
    let listed = if link_inside { link.as_str() } else { "@link@" };
    two_pages(
        "",
        [&format!("/Annots @list@ {RESOURCES}"); 2],
        &[
            ("list", format!("[@early@ {listed} @late@]")),
            (
                "early",
                mark("Text", "/Rect [20 20 40 40] /Contents (early)"),
            ),
            ("late", mark("Text", "/Rect [60 20 80 40] /Contents (late)")),
            ("link", link.clone()),
        ],
    )
}

#[test]
fn a_mark_deleted_on_one_page_stays_on_the_page_that_shares_its_list() {
    for link_inside in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (handle, _, path) = open_handle(&dir, "shared.pdf", &one_list(link_inside));
        let both = ["early", "late"].map(String::from).to_vec();
        let early = markup_of(&handle, 0).annotations[0].id.clone();
        let removed = edit_doc(&handle, 0, Edit::Remove(early)).unwrap();
        for wanted in [vec!["late".to_owned()], both.clone()] {
            if wanted.len() == 2 {
                edit_doc(&handle, 0, Edit::Restore(removed.clone()));
            }
            let (_dir, again) = reopened(&handle, &path);
            assert_eq!(notes(&again), [wanted, both.clone()], "{link_inside}");
            assert_eq!(links(&again), [1, 1], "{link_inside}");
        }
        edit_doc(&handle, 1, Edit::Add(note("new", 200.), None));
        let (_dir, again) = reopened(&handle, &path);
        let [first, second] = notes(&again);
        assert_eq!((first, second.len()), (both, 3), "{link_inside}");
        assert_eq!(links(&again), [1, 1], "{link_inside}");
    }
}

#[test]
fn a_link_redacted_on_one_page_is_gone_from_the_page_that_shares_its_list() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "shared.pdf", &one_list(false));
    redact(&handle, 0, Rect::new(90., 170., 210., 210.));
    let (_dir, again) = reopened(&handle, &path);
    // It is one link, and what was redacted must not stay anywhere in the file.
    assert_eq!(links(&again), [0, 0]);
    assert!(!String::from_utf8_lossy(&std::fs::read(&path).unwrap()).contains("example.org"));
    assert_eq!(notes(&again), [["early", "late"], ["early", "late"]]);
}

#[test]
fn a_border_changed_on_one_mark_stays_as_it_is_on_the_other() {
    for border in ["/BS @border@", "/BS << /W 3 /S /D /D @dash@ >>"] {
        let square = |left: u32| {
            let right = left + 80;
            mark(
                "Square",
                &format!("/Rect [{left} 100 {right} 180] /C [0 0 1] {border}"),
            )
        };
        let bytes = two_pages(
            "",
            [&format!("/Annots [@changed@ @other@] {RESOURCES}"); 2],
            &[
                ("border", "<< /W 3 /S /D /D [6 2] >>".into()),
                ("dash", "[6 2]".into()),
                ("changed", square(20)),
                ("other", square(160)),
            ],
        );
        let dir = tempfile::tempdir().unwrap();
        let (handle, _, path) = open_handle(&dir, "borders.pdf", &bytes);
        let marks = markup_of(&handle, 0).annotations;
        assert_eq!(marks[0].style, marks[1].style);
        let mut thick = marks[0].clone();
        thick.style.line_width = 8.;
        edit_doc(&handle, 0, Edit::Update(thick.clone(), None));
        thick.style.dashed = false;
        edit_doc(&handle, 0, Edit::Update(thick, None));
        let (_dir, again) = reopened(&handle, &path);
        let after = markup_of(&again, 0).annotations;
        assert_eq!(
            (after[0].style.line_width, after[0].style.dashed),
            (8., false)
        );
        assert_eq!(after[1].style, marks[1].style, "{border}");
    }
}

fn stamp(left: u32, entries: &str) -> String {
    let right = left + 100;
    mark(
        "Stamp",
        &format!("/Rect [{left} 100 {right} 120] {entries}"),
    )
}

/// What each page of a flattened copy says, and where that copy is.
fn flat(dir: &tempfile::TempDir, bytes: &[u8]) -> ([String; 2], PathBuf) {
    let (handle, _, path) = open_handle(dir, "marked.pdf", bytes);
    let copy = dir.path().join("flat.pdf");
    let options = ExportOptions {
        marks: Marks::Flatten,
        ..Default::default()
    };
    export_handle(&handle, options, &copy);
    qpdf_check(&copy);
    assert_eq!(std::fs::read(path).unwrap(), bytes);
    let (flat, _, _) = open_handle(dir, "again.pdf", &std::fs::read(&copy).unwrap());
    assert_eq!(notes(&flat), [[""; 0]; 2]);
    let words = |page| page_text(&*display_of(&flat, page)).replace(' ', "");
    ([0, 1].map(words), copy)
}

#[test]
fn a_flat_copy_shows_the_marks_of_one_list_on_every_page_that_has_it() {
    let (early, late) = (
        stamp(20, "/AP << /N @a@ >>"),
        stamp(160, "/AP << /N @b@ >>"),
    );
    let looks = [("a", look("GRADEa")), ("b", look("GRADEb"))];
    for list in ["[@early@ @late@]".to_owned(), format!("[{early} {late}]")] {
        let mut others = looks.to_vec();
        others.extend([
            ("list", list.clone()),
            ("early", early.clone()),
            ("late", late.clone()),
        ]);
        let dir = tempfile::tempdir().unwrap();
        let bytes = two_pages("", [&format!("/Annots @list@ {RESOURCES}"); 2], &others);
        let (shown, _) = flat(&dir, &bytes);
        assert_eq!(shown, ["OneGRADEaGRADEb", "TwoGRADEaGRADEb"], "{list}");
    }
}

#[test]
fn a_page_cut_out_of_a_flat_copy_holds_no_marks_of_the_others() {
    for resources in [
        "/Resources @all@",
        "/Resources << /Font << /Helv @font@ >> /XObject @pictures@ >>",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let page = |note: &str| format!("/Annots [@{note}@] {resources}");
        let bytes = two_pages(
            "",
            [&page("firstnote"), &page("secondnote")],
            &[
                (
                    "all",
                    "<< /Font << /Helv @font@ >> /XObject @pictures@ >>".into(),
                ),
                ("pictures", "<< /Seal @seal@ >>".into()),
                ("seal", look("Seal")),
                ("firstnote", stamp(20, "/AP << /N @a@ >>")),
                ("secondnote", stamp(20, "/AP << /N @b@ >>")),
                ("a", look("GRADEone")),
                ("b", look("GRADEtwo")),
            ],
        );
        let (shown, copy) = flat(&dir, &bytes);
        assert_eq!(shown, ["OneGRADEone", "TwoGRADEtwo"], "{resources}");
        for (page, own, other) in [("1", "GRADEone", "GRADEtwo"), ("2", "GRADEtwo", "GRADEone")] {
            let cut = dir.path().join("cut.pdf");
            let done = Command::new("qpdf")
                .arg(&copy)
                .arg("--remove-unreferenced-resources=no")
                .args(["--pages", ".", page, "--"])
                .arg(&cut)
                .status()
                .unwrap();
            assert!(done.success());
            let inside = qpdf_whole_file(&cut);
            assert!(
                inside.contains(own) && !inside.contains(other),
                "{resources}"
            );
        }
    }
}

#[test]
fn marks_on_two_layers_stay_on_their_own_in_a_flat_copy() {
    let dir = tempfile::tempdir().unwrap();
    let hidden = stamp(20, "/AP << /N @a@ >> /OC @key@");
    let shown = stamp(20, "/AP << /N @b@ >> /OC @seen@");
    let page = |mark: &str| {
        format!("/Annots [{mark}] /Resources << /Font << /Helv @font@ >> /Properties @layers@ >>")
    };
    let bytes = two_pages(
        "/OCProperties << /OCGs [@key@ @seen@] /D << /OFF [@key@] >> >>",
        [&page(&hidden), &page(&shown)],
        &[
            ("layers", "<< /Seen @seen@ >>".into()),
            ("key", "<< /Type /OCG /Name (Key) >>".into()),
            ("seen", "<< /Type /OCG /Name (Seen) >>".into()),
            ("a", look("GRADEhidden")),
            ("b", look("GRADEshown")),
        ],
    );
    let (shown, _) = flat(&dir, &bytes);
    assert_eq!(shown, ["One", "TwoGRADEshown"]);
}
