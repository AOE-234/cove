//! Tagged files say again, for screen readers, what is on a page, and lead to
//! the forms and pictures that show it. None of it may outlive a redaction.

use crate::covered_marks::words;
use crate::harness::{edit_doc, open_handle, page_edit, page_text, qpdf_whole_file, save_handle};
use crate::redaction_leftovers::{PAGE, document, form, picture, stream};
use futures::executor::block_on;
use mupdf::pdf::{PdfDocument, PdfObject};
use prev_pdf::annotation::{Annotation, Kind, new_id};
use prev_pdf::engine::Engine;
use prev_pdf::geometry::Rect;
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{Edit, PageEdit, flatten};
use std::collections::BTreeSet;

const WHOLE: Rect = Rect::new(0., 0., 300., 300.);

struct Saved {
    bytes: Vec<u8>,
    /// All of it, unpacked.
    written: String,
    pages: Vec<String>,
}

fn redacted(bytes: &[u8], area: Rect) -> Saved {
    let dir = tempfile::tempdir().unwrap();
    let (handle, info, path) = open_handle(&dir, "tagged.pdf", bytes);
    let mark = Annotation::new(new_id(), Kind::Redact, area);
    edit_doc(&handle, 0, Edit::Add(mark, None));
    page_edit(&handle, PageEdit::ApplyRedactions);
    save_handle(&handle, &path);
    let saved = MupdfEngine.open(&path).unwrap();
    Saved {
        bytes: std::fs::read(&path).unwrap(),
        written: qpdf_whole_file(&path),
        pages: (0..info.page_sizes.len())
            .map(|page| page_text(&*saved.display(page).unwrap()))
            .collect(),
    }
}

fn line(mark: u32, words: &str, y: u32) -> String {
    format!("/P << /MCID {mark} >> BDC BT /F1 9 Tf 50 {y} Td ({words}) Tj ET EMC\n")
}

fn entry(object: &PdfObject, key: &str) -> Option<PdfObject> {
    object.get_dict(key).unwrap()
}

/// What a screen reader comes to, in order: each tag, and the number of its
/// content on a page or in a form.
fn reading_order(bytes: &[u8]) -> Vec<String> {
    let document = PdfDocument::from_bytes(bytes).unwrap();
    let pages: Vec<i32> = (0..document.page_count().unwrap())
        .map(|page| document.find_page(page).unwrap().as_indirect().unwrap())
        .collect();
    let tree = entry(&document.catalog().unwrap(), "StructTreeRoot").unwrap();
    let mut stack = vec![(entry(&tree, "K").unwrap(), None)];
    let mut order = Vec::new();
    while let Some((item, page)) = stack.pop() {
        let own = entry(&item, "Pg").map(|page| page.as_indirect().unwrap());
        let page = own.or(page);
        let at = pages.iter().position(|number| Some(*number) == page);
        if item.is_array().unwrap() {
            for index in (0..item.len().unwrap()).rev() {
                stack.push((item.get_array(index as i32).unwrap().unwrap(), page));
            }
        } else if item.is_int().unwrap() {
            order.push(format!("{at:?} {item}"));
        } else if let Some(mark) = entry(&item, "MCID") {
            let form = entry(&item, "Stm").map(|form| form.read_stream().unwrap());
            let number = format!("/MCID {mark}");
            let found = form.map(|content| String::from_utf8_lossy(&content).contains(&number));
            order.push(format!("{at:?} {mark}, in its form: {found:?}"));
        } else {
            order.extend(entry(&item, "S").map(|kind| kind.to_string()));
            stack.extend(entry(&item, "K").map(|inner| (inner, page)));
        }
    }
    order
}

const IN_FORM: &str = "<< /Type /MCR /Pg @one@ /MCID 0 /Stm @form@ >>";

/// Two pages. The first draws a form and a picture, and `kid` is what the tag
/// about them holds.
fn drawn(kid: &str, numbered: bool, second: &str) -> Vec<u8> {
    let own = "/Resources << /Font << /F1 @font@ >> >>";
    let number = if numbered { "/StructParents 7" } else { "" };
    let list = "/Resources << /XObject << /Fm @form@ /Im @picture@ >> >>";
    let tag = "/S /Figure /P @tree@ /Pg @one@ /Alt (SECRETalt) /ActualText (SECRETactual) \
/E (SECRETlong) /T (SECRETtitle)";
    let tree = "/K @tag@ /ParentTree << /Nums [7 [@tag@]] >>";
    document(
        "/StructTreeRoot @tree@ /MarkInfo << /Marked true >>",
        "/Kids [@one@ @two@] /Count 2",
        &[
            ("one", format!("<< {PAGE} {list} /Contents @first@ >>")),
            ("two", format!("<< {PAGE} {list} /Contents @second@ >>")),
            ("first", stream("", "/Fm Do q 90 0 0 90 0 0 cm /Im Do Q")),
            ("second", stream("", second)),
            (
                "form",
                form(&format!("{number} {own}"), &line(0, "SECRETform", 200)),
            ),
            ("picture", picture("SECRETpicture")),
            ("tree", format!("<< /Type /StructTreeRoot {tree} >>")),
            ("tag", format!("<< {tag} /K {kid} >>")),
        ],
    )
}

#[test]
fn a_form_or_picture_that_only_a_tag_still_leads_to_goes() {
    for (kid, numbered) in [
        (IN_FORM, true),
        (&*format!("[{IN_FORM}]"), true),
        (IN_FORM, false),
        ("[<< /Type /OBJR /Obj @form@ >>]", true),
        ("<< /Type /OBJR /Pg @one@ /Obj @picture@ >>", false),
    ] {
        let saved = redacted(&drawn(kid, numbered, ""), WHOLE);
        assert_eq!(words(&saved.written, "SECRET"), BTreeSet::new(), "{kid}");
        if kid.contains("MCID") && !numbered {
            // The number of what was in the form is not one of the page.
            assert_eq!(reading_order(&saved.bytes), ["/Figure"]);
        }
    }
}

#[test]
fn a_form_that_another_page_draws_too_stays() {
    let saved = redacted(&drawn(IN_FORM, true, "/Fm Do"), WHOLE);
    assert_eq!(saved.pages[0].trim(), "");
    assert!(saved.pages[1].contains("SECRETform"));
    assert!(!saved.written.contains("SECRETpicture"));
}

#[test]
fn a_tag_leads_to_the_redacted_copy_of_its_form() {
    let bytes = drawn(IN_FORM, true, "");
    let saved = redacted(&bytes, Rect::new(200., 250., 290., 290.));
    let order = reading_order(&saved.bytes);
    assert_eq!(order, ["/Figure", "Some(0) 0, in its form: Some(true)"]);
    assert_eq!(order, reading_order(&bytes));
    assert!(saved.pages[0].contains("SECRETform"));
}

/// The words of a tag, all of its four kinds.
fn told(words: &str) -> String {
    format!("/ActualText ({words}one) /Alt ({words}two) /E ({words}three) /T ({words}four)")
}

/// Two pages of tagged lines, `list` being what the tag tree says of them.
fn described(list: &str) -> Vec<u8> {
    let list = list.replace(
        "RIGHT",
        "<< /Nums [0 [@upper@ @lower@ @both@ @deep@] 1 [@other@ @both@]] >>",
    );
    let page = "/Resources << /Font << /F1 @font@ >> >>";
    let first = [
        line(0, "SECRETupper", 200),
        line(1, "lower", 100),
        line(2, "SECRETboth", 190),
        line(3, "SECRETdeep", 195),
    ];
    let tag =
        |around: &str, rest: &str| format!("<< /Type /StructElem /S /P /P {around} {rest} >>");
    let titled = |rest: &str| format!("{rest} {}", told("SECRET"));
    document(
        "/StructTreeRoot @tree@ /MarkInfo << /Marked true >>",
        "/Kids [@one@ @two@] /Count 2",
        &[
            (
                "one",
                format!("<< {PAGE} /StructParents 0 {page} /Contents @first@ >>"),
            ),
            (
                "two",
                format!("<< {PAGE} /StructParents 1 {page} /Contents @second@ >>"),
            ),
            ("first", stream("", &first.concat())),
            (
                "second",
                stream("", &(line(0, "other", 200) + &line(1, "both", 100))),
            ),
            (
                "tree",
                format!(
                    "<< /Type /StructTreeRoot /K [@near@ @far@] /RoleMap << /Mine /P >> \
/ClassMap << /Wide << /O /Layout /Width 200 >> >> /IDTree << /Names [(first) @upper@] >> {list} >>"
                ),
            ),
            // The page of a tag is often said only around it, as is a title.
            (
                "near",
                tag(
                    "@tree@",
                    &titled("/Pg @one@ /K [@upper@ @lower@ @both@ @part@ @empty@ @nowhere@]"),
                ),
            ),
            ("upper", tag("@near@", &titled("/ID (first) /C /Wide /K 0"))),
            (
                "lower",
                tag("@near@", &format!("/K [1] {}", told("KEPTlower"))),
            ),
            (
                "both",
                tag(
                    "@near@",
                    &titled("/K [2 << /Type /MCR /Pg @two@ /MCID 1 >>]"),
                ),
            ),
            ("part", tag("@near@", &titled("/K [@deep@]"))),
            ("deep", tag("@part@", &titled("/Pg @one@ /K 3"))),
            ("empty", tag("@near@", &titled("/K []"))),
            ("nowhere", tag("@near@", &titled("/Pg 99 0 R"))),
            (
                "far",
                tag(
                    "@tree@",
                    &format!("/Pg @two@ /K [@other@ @blank@] {}", told("KEPTfar")),
                ),
            ),
            (
                "other",
                tag("@far@", &format!("/K 0 {}", told("KEPTother"))),
            ),
            ("blank", tag("@far@", &told("KEPTblank"))),
        ],
    )
}

/// The tag tree's own lists, and the number of the first page in one of them.
fn lists(bytes: &[u8]) -> [Option<String>; 5] {
    let document = PdfDocument::from_bytes(bytes).unwrap();
    let tree = entry(&document.catalog().unwrap(), "StructTreeRoot").unwrap();
    let page = document.find_page(0).unwrap();
    [
        "RoleMap",
        "ClassMap",
        "IDTree",
        "ParentTree",
        "StructParents",
    ]
    .map(|key| {
        let holder = if key == "StructParents" { &page } else { &tree };
        let list = entry(holder, key).filter(|list| !list.is_null().unwrap());
        list.map(|list| list.to_string())
    })
}

#[test]
fn words_of_redacted_content_go_from_tags_that_no_list_leads_to() {
    let tags = ["lower", "far", "other", "blank"];
    let kept = |names: &[&str]| -> BTreeSet<String> {
        let each = names.iter().map(|name| told(&format!("KEPT{name}")));
        words(&each.collect::<String>(), "KEPT")
    };
    for list in [
        "/ParentTree RIGHT",
        "",
        "/ParentTree 99 0 R",
        "/ParentTree << /Nums [0 [null @lower@ null null]] >>",
        "/ParentTree << /Nums [0 [@lower@ @upper@ @lower@ @other@]] >>",
        "/ParentTree << /Kids [<< /Limits [5 9] /Nums [0 [@upper@ @lower@ @both@ @deep@]] >>] >>",
    ] {
        let bytes = described(list);
        for (area, left) in [
            (Rect::new(0., 80., 300., 120.), &tags[..]),
            (WHOLE, &tags[1..]),
        ] {
            let saved = redacted(&bytes, area);
            assert_eq!(words(&saved.written, "SECRET"), BTreeSet::new(), "{list}");
            assert_eq!(words(&saved.written, "KEPT"), kept(left), "{list} {area:?}");
            assert_eq!(reading_order(&saved.bytes), reading_order(&bytes), "{list}");
            assert_eq!(lists(&saved.bytes), lists(&bytes), "{list}");
            assert_eq!(saved.pages[0].contains("lower"), area != WHOLE);
            assert!(saved.pages[1].contains("other") && saved.pages[1].contains("both"));
        }
    }
}

#[test]
fn words_go_from_the_tags_of_content_in_a_form_or_in_a_tag_inside_another() {
    let own = "/Resources << /Font << /F1 @font@ >> >>";
    let tag = |name: &str| format!("/S /P /Pg @page@ {}", told(&format!("SECRET{name}")));
    let page = format!("{PAGE} /StructParents 0 /Resources << /XObject << /Fm @form@ >> >>");
    let tree = "/Type /StructTreeRoot /K @around@ /ParentTree << /Nums [0 [@tag@ @tag@]] >>";
    let bytes = document(
        "/StructTreeRoot @tree@ /MarkInfo << /Marked true >>",
        "/Kids [@page@] /Count 1",
        &[
            ("page", format!("<< {page} /Contents @content@ >>")),
            ("content", stream("", "/Fm Do")),
            // It does not say that its content has tags.
            (
                "form",
                form(
                    own,
                    &(line(0, "SECRETform", 200) + &line(1, "SECRETform", 190)),
                ),
            ),
            ("tree", format!("<< {tree} >>")),
            // One tag is written inside the other, and the last has no way up.
            (
                "around",
                format!(
                    "<< {} /P @tree@ /K << {} /P @around@ /K @tag@ >> >>",
                    tag("around"),
                    tag("inside")
                ),
            ),
            ("tag", format!("<< {} /K [0 1] >>", tag("last"))),
        ],
    );
    for area in [Rect::new(0., 80., 300., 120.), WHOLE] {
        assert_eq!(
            words(&redacted(&bytes, area).written, "SECRET"),
            BTreeSet::new()
        );
    }
}

#[test]
fn a_tag_with_a_wrong_place_in_the_table_is_never_saved_with_its_words() {
    let whole = drawn(IN_FORM, true, "");
    let text = String::from_utf8_lossy(&whole);
    let number = |words: &str| -> usize {
        let before = &text[..text.find(words).unwrap()];
        let head = before[..before.rfind(" 0 obj").unwrap()].lines().last();
        head.unwrap().parse().unwrap()
    };
    let mut lines: Vec<&[u8]> = whole.split_inclusive(|byte| *byte == b'\n').collect();
    let table = lines.iter().position(|line| *line == b"xref\n").unwrap();
    lines[table + 2 + number("SECRETalt")] = lines[table + 2 + number("/Helvetica")];
    let bytes = lines.concat();

    let dir = tempfile::tempdir().unwrap();
    let (handle, info, path) = open_handle(&dir, "tagged.pdf", &bytes);
    assert!(!info.repaired);
    let mark = Annotation::new(new_id(), Kind::Redact, WHOLE);
    edit_doc(&handle, 0, Edit::Add(mark, None));
    let applied = flatten(block_on(handle.pages(PageEdit::ApplyRedactions)));
    assert!(applied.is_err(), "says redacted");
    let target = path.clone();
    let saved = flatten(block_on(handle.save(Box::new(move |bytes| {
        std::fs::write(&target, bytes).map_err(|error| error.to_string())
    }))));
    assert!(saved.is_err(), "says saved");
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

/// Content in a form is counted on its own, so some on the page around it can
/// have the same number, and the tags of both say only that number.
#[test]
fn a_form_with_a_number_of_the_page_leaves_no_words_in_either_tag() {
    let lists = "/Resources << /Font << /F1 @font@ >> /XObject << /Fm @drawn@ /In @form@ >> >>";
    let tag = |name: &str, page: &str, mark: &str| {
        let told = told(name);
        format!("<< /Type /StructElem /S /P /P @tree@ /Pg {page} /K {mark} {told} >>")
    };
    let sample = |kids: &str, inside: &str, list: &str, numbers: [&str; 2], page: &str| {
        let [first, second] = numbers;
        let words = line(0, "PAGEtext", 200) + "/Fm Do";
        document(
            "/StructTreeRoot @tree@ /MarkInfo << /Marked true >>",
            "/Kids [@one@ @two@] /Count 2",
            &[
                (
                    "one",
                    format!("<< {PAGE} {first} {lists} /Contents @content@ >>"),
                ),
                ("two", format!("<< {PAGE} {lists} /Contents @other@ >>")),
                ("content", stream("", &words)),
                ("other", stream("", "/Fm Do")),
                ("drawn", form(&format!("{second} {lists}"), inside)),
                (
                    "form",
                    form(
                        &format!("/StructParents 1 {lists}"),
                        &line(0, "FORMtext", 100),
                    ),
                ),
                (
                    "tree",
                    format!("<< /Type /StructTreeRoot /K [{kids}] {list} >>"),
                ),
                ("page", tag("PAGE", "@one@", "0")),
                ("inside", tag("FORM", page, "[0]")),
            ],
        )
    };
    let numbered = ["/StructParents 0", "/StructParents 1"];
    let right = "/ParentTree << /Nums [0 [@page@] 1 [@inside@]] >>";
    let levels = "/ParentTree << /Kids [<< /Limits [0 0] /Nums [0 [@page@]] >> \
<< /Limits [1 1] /Nums [1 [@inside@]] >>] >>";
    let half = "/ParentTree << /Nums [0 [@page@]] >>";
    let twice = "/ParentTree << /Nums [0 [@page@] 0 [@inside@]] >>";
    let direct = &*line(0, "FORMtext", 100);
    let on_page = Rect::new(0., 80., 300., 120.);
    let in_form = Rect::new(0., 180., 300., 220.);
    for kids in ["@inside@ @page@", "@page@ @inside@"] {
        // Whether a tag keeps its words when the other's content is redacted.
        for (inside, list, numbers, page, kept) in [
            (direct, right, numbered, "@one@", [true, false]),
            (direct, levels, numbered, "@one@", [true, false]),
            (
                "/In Do",
                right,
                ["/StructParents 0", ""],
                "@one@",
                [true, false],
            ),
            // The form is on both pages, and its tag names the other.
            (direct, right, numbered, "@two@", [true, true]),
            (direct, half, numbered, "@one@", [true, false]),
            (
                direct,
                half,
                ["/StructParents 0", ""],
                "@one@",
                [true, false],
            ),
            // Nothing says which of the two a tag is about.
            (direct, "", numbered, "@one@", [false, false]),
            (direct, "", ["", ""], "@one@", [false, false]),
            (
                direct,
                twice,
                ["/StructParents 0"; 2],
                "@one@",
                [false, false],
            ),
        ] {
            let bytes = sample(kids, inside, list, numbers, page);
            for (area, gone) in [(on_page, "PAGE"), (in_form, "FORM")] {
                let saved = redacted(&bytes, area);
                for (name, kept) in ["PAGE", "FORM"].into_iter().zip(kept) {
                    let case =
                        format!("{name}, {gone} redacted: {kids} {inside} {list} {numbers:?}");
                    let left = words(&saved.written, name);
                    let left = left.iter().any(|word| !word.ends_with("text"));
                    assert!(!left || name != gone, "left of {case}");
                    assert_eq!(left, kept && name != gone, "{case}");
                    assert_eq!(saved.pages[0].contains(name), name != gone, "{case}");
                }
            }
        }
    }
}

/// A piece that shows nothing, or that a redaction cannot take out, says what
/// it was in its tag all the same.
#[test]
fn all_tags_of_a_page_redacted_as_a_whole_lose_their_words() {
    let shade = "/Shading << /Sh << /ShadingType 2 /ColorSpace /DeviceGray /Coords [0 0 300 0] \
/Function << /FunctionType 2 /Domain [0 1] /C0 [1] /C1 [0] /N 1 >> >> >>";
    let tag = |page: &str, mark: u32, name: &str| {
        let told = told(name);
        format!("<< /Type /StructElem /S /P /P @tree@ /Pg {page} /K {mark} {told} >>")
    };
    let content = "/P << /MCID 0 >> BDC EMC /P << /MCID 1 >> BDC /Sh sh EMC";
    let page = format!("<< {PAGE} /Resources << {shade} >> /Contents @content@ >>");
    let bytes = document(
        "/StructTreeRoot @tree@ /MarkInfo << /Marked true >>",
        "/Kids [@one@ @two@] /Count 2",
        &[
            ("one", page.clone()),
            ("two", page),
            ("content", stream("", content)),
            (
                "tree",
                "<< /Type /StructTreeRoot /K [@empty@ @shade@ @other@] >>".into(),
            ),
            ("empty", tag("@one@", 0, "ONEempty")),
            ("shade", tag("@one@", 1, "ONEshade")),
            ("other", tag("@two@", 0, "TWOempty")),
        ],
    );
    for (area, left) in [
        (WHOLE, 0),
        (Rect::new(0., 0., 300., 297.), 8),
        (Rect::new(3., 0., 300., 300.), 8),
    ] {
        let written = redacted(&bytes, area).written;
        assert_eq!(words(&written, "ONE").len(), left, "{area:?}");
        assert_eq!(words(&written, "TWO").len(), 4, "{area:?}");
    }
}
