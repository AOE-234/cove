use crate::common::stream_object;
use crate::covered_marks::{Parts, part, pdf, redact, words};
use crate::harness::{
    edit_doc, open_handle, page_edit, qpdf_whole_file, render_pixel, save_handle,
};
use prev_pdf::annotation::{Annotation, Kind, Rgb, new_id};
use prev_pdf::engine::{Engine, PageDisplay};
use prev_pdf::geometry::Rect;
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{Edit, PageEdit};
use std::collections::BTreeSet;
use std::sync::Arc;

pub(crate) const PAGE: &str = "/Type /Page /Parent @pages@ /MediaBox [0 0 300 300]";

pub(crate) fn stream(entries: &str, content: &str) -> String {
    String::from_utf8(stream_object(entries, content.as_bytes())).unwrap()
}

pub(crate) fn picture(samples: &str) -> String {
    let entries = format!(
        "/Type /XObject /Subtype /Image /Width {} /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8",
        samples.len()
    );
    stream(&entries, samples)
}

pub(crate) fn form(entries: &str, content: &str) -> String {
    let entries = format!("/Type /XObject /Subtype /Form /BBox [0 0 300 300] {entries}");
    stream(&entries, content)
}

pub(crate) fn document(catalog: &str, pages: &str, objects: &[(&str, String)]) -> Vec<u8> {
    let mut parts = Parts::new();
    part(
        &mut parts,
        "catalog",
        format!("<< /Type /Catalog /Pages @pages@ {catalog} >>"),
    );
    part(&mut parts, "pages", format!("<< /Type /Pages {pages} >>"));
    part(
        &mut parts,
        "font",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    );
    for (name, body) in objects {
        part(&mut parts, name, body.as_str());
    }
    pdf(parts)
}

pub(crate) fn redacted(bytes: &[u8], areas: &[Rect]) -> (String, Vec<Arc<dyn PageDisplay>>) {
    let dir = tempfile::tempdir().unwrap();
    let (handle, info, path) = open_handle(&dir, "leftovers.pdf", bytes);
    for area in areas {
        let mark = Annotation::new(new_id(), Kind::Redact, *area);
        edit_doc(&handle, 0, Edit::Add(mark, None));
    }
    page_edit(&handle, PageEdit::ApplyRedactions);
    save_handle(&handle, &path);
    let written = qpdf_whole_file(&path);
    let saved = MupdfEngine.open(&path).unwrap();
    let pages = (0..info.page_sizes.len())
        .map(|page| saved.display(page).unwrap())
        .collect();
    (written, pages)
}

fn pixel(page: &Arc<dyn PageDisplay>, x: i32, y: i32) -> [u8; 3] {
    render_pixel(&**page, x, y)[..3].try_into().unwrap()
}

pub(crate) fn one_page(resources: &str, content: &str) -> Vec<u8> {
    document(
        "",
        "/Kids [@page@] /Count 1",
        &[
            (
                "page",
                format!("<< {PAGE} /Contents @content@ /Resources << {resources} >> >>"),
            ),
            ("content", stream("", content)),
        ],
    )
}

#[test]
fn a_drawing_under_a_larger_mark_goes_though_a_smaller_one_touches_it_first() {
    let small = Rect::new(120., 140., 140., 160.);
    let large = Rect::new(90., 90., 260., 210.);
    let bytes = one_page("", "123.25 156.75 m 223.25 156.75 l 223.25 190.5 l h f");
    for areas in [[small, large], [large, small]] {
        let (written, _) = redacted(&bytes, &areas);
        assert!(!written.contains("123.25"), "{areas:?}");
    }
}

#[test]
fn what_a_redacted_page_drew_goes_from_the_list_it_shares_with_other_pages() {
    let list = "/Font << /F1 @font@ >> /XObject << /Secret @secret@ /Both @both@ /Kept @kept@ \
/Words @words@ /Plain @plain@ /Inner @inner@ /Deep @deep@ /Bare @bare@ >> \
/Properties << /Named << /ActualText (SECRETtag) >> /Other << /ActualText (KEPTtag) >> >>";
    let direct = format!("/Resources << {list} >>");
    // A page that does not say it is one counts too.
    let nameless = PAGE.strip_prefix("/Type /Page").unwrap();
    for (above, own, one, two) in [
        (direct.as_str(), "", PAGE, PAGE),
        ("", "/Resources @list@", PAGE, PAGE),
        (&direct, "", PAGE, nameless),
        (&direct, "", nameless, PAGE),
    ] {
        let objects = [
            (
                "one",
                format!("<< {one} {own} /Contents [@first@ @second@] >>"),
            ),
            ("two", format!("<< {two} {own} /Contents @other@ >>")),
            ("list", format!("<< {list} >>")),
            (
                "first",
                stream("", "q 100 0 0 100 0 0 cm /Secret Do /Both Do Q /Words Do"),
            ),
            (
                "second",
                stream("", "/Plain Do /Span /Named BDC 0 0 9 9 re f EMC"),
            ),
            (
                "other",
                stream(
                    "",
                    "q 100 0 0 100 0 0 cm /Both Do Q /Bare Do /Span /Other BDC 0 0 9 9 re f EMC",
                ),
            ),
            ("secret", picture("SECRETpixels")),
            ("both", picture("\0KEPTboth")),
            ("kept", picture("\0KEPTpixels")),
            (
                "words",
                form(
                    "/Resources << /Font << /F1 @font@ >> >>",
                    "BT /F1 9 Tf 20 20 Td (SECRETform) Tj ET",
                ),
            ),
            ("plain", form("", "q 50 0 0 50 0 0 cm /Inner Do /Deep Do Q")),
            ("inner", picture("SECRETinner")),
            ("deep", picture("SECRETdeep")),
            ("bare", form("", "q 100 0 0 100 150 150 cm /Kept Do Q")),
        ];
        let pages = format!("/Kids [@one@ @two@] /Count 2 {above}");
        let bytes = document("", &pages, &objects);
        let (written, shown) = redacted(&bytes, &[Rect::new(0., 0., 300., 300.)]);
        assert_eq!(
            words(&written, "SECRET"),
            BTreeSet::new(),
            "{own} {one} {two}"
        );
        for kept in ["KEPTboth", "KEPTpixels", "KEPTtag"] {
            assert!(written.contains(kept), "{own} {two} {kept}");
        }
        assert_eq!(pixel(&shown[0], 150, 150), [0; 3], "{own}");
        for (x, y) in [(5, 250), (155, 100)] {
            assert!(pixel(&shown[1], x, y)[0] < 40, "{own} {x}");
        }
    }
}

#[test]
fn private_copies_of_a_redacted_page_go_and_another_pages_stay() {
    let private = |who: &str| {
        format!(
            "/PieceInfo << /App << /Private ({who}piece) >> >> /Metadata << /Words ({who}meta) >>"
        )
    };
    let page = |who: &str, rest: &str| {
        let private = private(who);
        format!("<< {PAGE} {private} /Thumb << /Words ({who}thumb) >> {rest} >>")
    };
    let objects = [
        (
            "one",
            page(
                "SECRET",
                "/Resources << /XObject << /Fm @drawn@ >> >> /Contents @first@",
            ),
        ),
        ("two", page("KEPT", "/Resources << >>")),
        ("first", stream("", "/Fm Do")),
        ("drawn", form(&private("SECRET"), "0 0 200 200 re f")),
    ];
    let bytes = document(
        "/PieceInfo << /App << /Private (SECRETcatalog) >> >>",
        "/Kids [@one@ @two@] /Count 2",
        &objects,
    );
    let (written, _) = redacted(&bytes, &[Rect::new(10., 10., 60., 60.)]);
    assert_eq!(words(&written, "SECRET"), BTreeSet::new());
    let kept = ["KEPTmeta", "KEPTpiece", "KEPTthumb"].map(String::from);
    assert_eq!(words(&written, "KEPT"), kept.into());
}

#[test]
fn another_apps_overlay_gives_way_to_a_black_box_and_coves_color_stays() {
    let foreign = "<< /Type /Annot /Subtype /Redact /Rect [50 50 150 150] /RO @overlay@ >>";
    let objects = [
        (
            "page",
            format!("<< {PAGE} /Contents @content@ /Annots [@foreign@] >>"),
        ),
        ("content", stream("", "0 0 1 rg 0 0 300 300 re f")),
        ("foreign", foreign.into()),
        ("overlay", form("", "")),
    ];
    let bytes = document("", "/Kids [@page@] /Count 1", &objects);
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "overlay.pdf", &bytes);
    let mut mark = Annotation::new(new_id(), Kind::Redact, Rect::new(200., 200., 250., 250.));
    mark.style.fill = Some(Rgb {
        red: 0.,
        green: 1.,
        blue: 0.,
    });
    edit_doc(&handle, 0, Edit::Add(mark, None));
    page_edit(&handle, PageEdit::ApplyRedactions);
    save_handle(&handle, &path);
    let shown = MupdfEngine.open(&path).unwrap().display(0).unwrap();
    assert_eq!(pixel(&shown, 100, 200), [0, 0, 0]);
    assert_eq!(pixel(&shown, 225, 225), [0, 255, 0]);
}

#[test]
fn a_colored_area_beside_a_mark_keeps_its_color_in_a_new_color_space() {
    let space = "[/CalRGB << /WhitePoint [0.9505 1 1.089] >>]";
    let resources = format!("/ColorSpace << /Cs1 {space} /Cs2 {space} >>");
    let boxes = "0.5 g 0 0 300 300 re f /Cs1 cs 1 1 1 sc 20 20 50 50 re f \
/Cs2 cs 1 1 1 sc 100 20 50 50 re f /Cs1 cs 180 20 50 50 re f";
    let lines = "8 w /Cs1 CS 1 1 1 SC 20 100 m 70 100 l S /Cs2 CS 1 1 1 SC 100 100 m 150 100 l S";
    let bytes = one_page(&resources, &format!("{boxes} {lines}"));
    let (_, shown) = redacted(&bytes, &[Rect::new(200., 10., 290., 60.)]);
    for (x, y, expected) in [
        (45, 255, [255; 3]),
        (125, 255, [255; 3]),
        (205, 255, [0; 3]),
        (45, 200, [255; 3]),
        (125, 200, [255; 3]),
    ] {
        assert_eq!(pixel(&shown[0], x, y), expected, "{x} {y}");
    }
}

#[test]
fn a_covered_shape_that_crops_still_hides_what_it_cropped() {
    let content = "1 0 0 rg q 50 50 50 50 re W f 0 0 1 rg 0 60 300 30 re f Q \
0 1 0 rg 200 200 50 50 re f 200 100 50 50 re f";
    let (written, shown) = redacted(&one_page("", content), &[Rect::new(40., 190., 110., 260.)]);
    assert!(!written.contains("50 50 50 50 re"));
    for (x, y, expected) in [
        (75, 225, [0; 3]),
        (200, 225, [255; 3]),
        (225, 75, [0, 255, 0]),
        (225, 175, [0, 255, 0]),
    ] {
        assert_eq!(pixel(&shown[0], x, y), expected, "{x} {y}");
    }
}

fn tagged(parent: &str, tag: &str, content: &str) -> Vec<u8> {
    let beside = "/Figure << /MCID 1 >> BDC 250 250 20 20 re f EMC";
    let content = format!("/Figure << /MCID 0 >> BDC {content} EMC {beside}");
    let page = "/StructParents 0 /Resources << /Font << /F1 @font@ >> >> /Contents @content@";
    document(
        "/StructTreeRoot @tree@ /MarkInfo << /Marked true >>",
        "/Kids [@page@] /Count 1",
        &[
            ("page", format!("<< {PAGE} {page} >>")),
            ("content", stream("", &content)),
            (
                "tree",
                "<< /Type /StructTreeRoot /K [@tag@ @other@] /ParentTree << /Nums [0 [@tag@ @other@]] >> >>"
                    .into(),
            ),
            (
                "tag",
                format!("<< /S /Figure /P {parent} /Pg @page@ /K 0 {tag} >>"),
            ),
            ("other", "<< /S /Figure /P @tree@ /Pg @page@ /K 1 /Alt (KEPTalt) >>".into()),
        ],
    )
}

#[test]
fn a_covered_drawings_description_goes_with_it() {
    let tag = "/Alt (SECRETalt) /ActualText (SECRETactual)";
    let mark = Rect::new(40., 190., 110., 260.);
    for content in [
        "50 50 50 50 re f",
        "q 50 50 50 50 re W f BT /F1 9 Tf 200 200 Td (SECRETalt) Tj ET Q",
    ] {
        let (written, _) = redacted(&tagged("@tree@", tag, content), &[mark]);
        assert_eq!(words(&written, "SECRET"), BTreeSet::new(), "{content}");
        assert!(written.contains("KEPTalt"));
    }
    let beside = tagged("@tree@", "/Alt (KEPTfigure)", "150 50 50 50 re f");
    assert!(redacted(&beside, &[mark]).0.contains("KEPTfigure"));
}

#[test]
fn page_words_under_a_tag_without_a_parent_are_redacted() {
    let content = "BT /F1 9 Tf 50 60 Td (SECRETword) Tj ET";
    let bytes = tagged("99 0 R", "/ActualText (SECRETword)", content);
    let (written, _) = redacted(&bytes, &[Rect::new(40., 190., 110., 260.)]);
    assert_eq!(words(&written, "SECRET"), BTreeSet::new());
}

#[test]
fn a_covered_ticks_value_goes_however_its_text_is_written() {
    let field = "/FT /Btn /T (shared) /V <FEFF0059> /Kids [@covered@ @beside@]";
    let widget = "/Type /Annot /Subtype /Widget /F 4 /P @page@ /Parent @field@";
    let looks = "/AP << /N << /Y @look@ /Off @look@ >> >>";
    let objects = [
        (
            "page",
            format!("<< {PAGE} /Resources << >> /Annots [@covered@ @beside@] >>"),
        ),
        ("field", format!("<< {field} >>")),
        (
            "covered",
            format!("<< {widget} /Rect [50 50 70 70] {looks} >>"),
        ),
        (
            "beside",
            format!("<< {widget} /Rect [50 200 70 220] {looks} >>"),
        ),
        ("look", form("", "0 0 9 9 re f")),
    ];
    let bytes = document(
        "/AcroForm << /Fields [@field@] >>",
        "/Kids [@page@] /Count 1",
        &objects,
    );
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "tick.pdf", &bytes);
    redact(&handle, 0, Rect::new(40., 220., 80., 260.));
    save_handle(&handle, &path);
    let written = qpdf_whole_file(&path);
    assert!(written.contains("(shared)") && !written.contains("/V "));
}
