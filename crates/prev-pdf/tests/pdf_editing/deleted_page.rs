//! A deleted page is out of the saved file with all it used, and Undo after the
//! save brings it back whole.

use crate::common::{assemble_pdf, stream_object};
use crate::harness::{
    cove_fields, display_of, export_handle, open_handle, page_edit, qpdf_whole_file, save_handle,
    set_field,
};
use crate::taken_out::{class_file, held, of_pages, picture};
use futures::executor::block_on;
use prev_pdf::engine::{ExportOptions, Marks, RemovedPage};
use prev_pdf::geometry::PixelRect;
use prev_pdf::worker::{DocumentHandle, PageEdit, PageOutcome, flatten};
use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

fn delete(handle: &DocumentHandle, pages: &[usize]) -> Vec<(usize, RemovedPage)> {
    match page_edit(handle, PageEdit::Remove(pages.to_vec())).outcome {
        PageOutcome::Removed(removed) => removed,
        _ => panic!("no pages removed"),
    }
}

fn undo(handle: &DocumentHandle, removed: &[(usize, RemovedPage)]) {
    page_edit(handle, PageEdit::Restore(removed.to_vec()));
}

fn drawn(handle: &DocumentHandle, page: usize) -> Vec<u8> {
    let area = PixelRect {
        x: 0,
        y: 0,
        width: 200,
        height: 200,
    };
    display_of(handle, page).render(1., area).unwrap().pixels
}

fn saved(handle: &DocumentHandle, path: &Path) -> DocumentHandle {
    save_handle(handle, path);
    let bytes = std::fs::read(path).unwrap();
    let dir = tempfile::tempdir().unwrap();
    open_handle(&dir, "again.pdf", &bytes).0
}

fn nameless(class: &[u8], pages: &[usize]) -> Vec<u8> {
    let entry = b"/Type /Page /Parent";
    let mut class = class.to_vec();
    let all: Vec<usize> = (0..class.len())
        .filter(|at| class[*at..].starts_with(entry))
        .collect();
    for page in pages {
        class[all[*page]..all[*page] + 11].fill(b' ');
    }
    class
}

fn locked(bytes: &[u8]) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let [open, shut] = ["open.pdf", "shut.pdf"].map(|name| dir.path().join(name));
    std::fs::write(&open, bytes).unwrap();
    let made = Command::new("qpdf")
        .args(["--encrypt", "", "owner", "256", "--"])
        .args([&open, &shut])
        .status();
    assert!(made.unwrap().success());
    std::fs::read(shut).unwrap()
}

fn unlocked(path: &Path) -> std::path::PathBuf {
    let open = path.with_extension("open.pdf");
    let made = Command::new("qpdf")
        .args(["--password=owner", "--decrypt", "--object-streams=disable"])
        .args([path, &open])
        .status();
    assert!(made.unwrap().success());
    open
}

#[test]
fn a_deleted_page_is_out_of_the_file_and_undo_after_the_save_brings_it_back() {
    let class = class_file();
    for (what, class) in [
        ("plain", class.clone()),
        ("the page has no type", nameless(&class, &[1])),
        ("another has no type", nameless(&class, &[2])),
        ("no page has a type", nameless(&class, &[0, 1, 2])),
        ("protected", locked(&class)),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (handle, _, path) = open_handle(&dir, "class.pdf", &class);
        let elsewhere = tempfile::tempdir().unwrap();
        let (_other, _, twin) = open_handle(&elsewhere, "class.pdf", &class);
        let looks = [0, 1, 2].map(|page| drawn(&handle, page));
        let names = |path: &Path| held(&unlocked(path));

        let removed = delete(&handle, &[1]);
        let copy = dir.path().join("copy.pdf");
        for marks in [Marks::Keep, Marks::Flatten] {
            let options = ExportOptions {
                marks,
                ..Default::default()
            };
            export_handle(&handle, options, &copy);
            let left = names(&copy);
            let second = of_pages(&[2]);
            let logo = BTreeSet::from(["Logo".to_owned()]);
            let of_second: Vec<_> = left.intersection(&second).collect();
            assert_eq!(of_second, logo.iter().collect::<Vec<_>>(), "{what}, copy");
        }
        let after = saved(&handle, &path);
        assert_eq!(names(&path), of_pages(&[1, 3]), "{what}");
        for handle in [&handle, &after] {
            assert!(drawn(handle, 0) == looks[0], "{what}");
            assert!(drawn(handle, 1) == looks[2], "{what}");
            assert_eq!(cove_fields(handle, 1)[0].1, "Answer 3");
        }

        undo(&handle, &removed);
        assert!(drawn(&handle, 1) == looks[1], "{what}, undone");
        let after = saved(&handle, &path);
        assert_eq!(names(&path), of_pages(&[1, 2, 3]), "{what}, undone");
        for (page, look) in looks.iter().enumerate() {
            assert!(drawn(&after, page) == *look, "{what}, undone, {page}");
        }
        assert_eq!(cove_fields(&after, 1)[0].1, "Answer 2");
        let all = qpdf_whole_file(&unlocked(&path));
        assert!(!all.contains("null"), "{what}: a link lost its page");

        delete(&handle, &[1]);
        save_handle(&handle, &path);
        assert_eq!(names(&path), of_pages(&[1, 3]), "{what}, again");
        assert!(std::fs::read(twin).unwrap() == class);
    }
}

#[test]
fn undo_brings_back_nothing_of_a_page_that_stays_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "class.pdf", &class_file());
    let looks = [0, 1, 2].map(|page| drawn(&handle, page));
    let second = delete(&handle, &[1]);
    save_handle(&handle, &path);
    let third = delete(&handle, &[1]);
    save_handle(&handle, &path);
    assert_eq!(held(&path), of_pages(&[1]));

    undo(&handle, &third);
    let after = saved(&handle, &path);
    assert_eq!(held(&path), of_pages(&[1, 3]));
    assert!(drawn(&after, 1) == looks[2]);
    undo(&handle, &second);
    let after = saved(&handle, &path);
    assert_eq!(held(&path), of_pages(&[1, 2, 3]));
    for (page, look) in looks.iter().enumerate() {
        assert!(drawn(&after, page) == *look, "{page}");
    }

    let both = delete(&handle, &[1, 2]);
    save_handle(&handle, &path);
    assert_eq!(held(&path), of_pages(&[1]));
    undo(&handle, &both);
    let after = saved(&handle, &path);
    assert_eq!(held(&path), of_pages(&[1, 2, 3]));
    assert!(drawn(&after, 1) == looks[1] && drawn(&after, 2) == looks[2]);
}

/// Pages 2 and 3 share a grade and a list that page 1 does not have, and lead to
/// each other. Page 1 has a form, packed as `filter` says.
fn pair_file(filter: &str) -> Vec<u8> {
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [7 0 R] /DA (/Helv 12 Tf 0 g) >> >>"
            .to_vec(),
        b"<< /Type /Pages /Count 3 /MediaBox [0 0 200 200] /Kids [3 0 R 10 0 R 20 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << /XObject << /Im1 5 0 R /Odd 8 0 R >> >> >>"
            .to_vec(),
        stream_object("", b"q 90 0 0 90 0 0 cm /Im1 Do Q /Odd Do"),
        picture("Im1", 9),
        b"<< /XObject << /Im2 12 0 R /Im3 22 0 R /Fm2 13 0 R /Fm3 23 0 R >> \
/Font << /Font2 14 0 R /Font3 24 0 R >> \
/Properties << /Note2 << /Who (Note2.) >> /Note3 << /Who (Note3.) >> >> >>"
            .to_vec(),
        b"<< /FT /Tx /T (grade) /V (18) /Who (Grade.) /Kids [15 0 R 25 0 R] >>".to_vec(),
        stream_object(
            &format!("/Type /XObject /Subtype /Form /BBox [0 0 9 9] {filter}"),
            b"",
        ),
    ];
    objects.resize(25, b"null".to_vec());
    for (n, at, other) in [(2, 10, 20), (3, 20, 10)] {
        let content = format!(
            "q 90 0 0 90 0 0 cm /Im{n} Do Q /Fm{n} Do /Span /Note{n} BDC \
BT /Font{n} 20 Tf 10 120 Td (Page {n}) Tj ET EMC"
        );
        let form = format!("/Type /XObject /Subtype /Form /BBox [0 0 200 200] /Who (Fm{n}.)");
        let own = [
            format!(
                "<< /Type /Page /Parent 2 0 R /Contents {} 0 R /Resources 6 0 R /Annots \
[<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] /Dest [{other} 0 R /Fit] >> {} 0 R] >>",
                at + 1,
                at + 5
            )
            .into_bytes(),
            stream_object("", content.as_bytes()),
            picture(&format!("Im{n}"), n * 60),
            stream_object(&form, format!("{n}0 150 9 9 re f").as_bytes()),
            format!("<< /Type /Font /Subtype /Type1 /BaseFont /Courier /Who (Font{n}.) >>")
                .into_bytes(),
            format!(
                "<< /Type /Annot /Subtype /Widget /Parent 7 0 R /P {at} 0 R /Rect [100 0 190 20] >>"
            )
            .into_bytes(),
        ];
        objects.splice(at - 1..at + 5, own);
    }
    assemble_pdf(&objects)
}

#[test]
fn pages_deleted_one_after_the_other_all_come_back() {
    let file = pair_file("");
    let of = |pages: &[u8]| -> BTreeSet<String> {
        let own = ["Im", "Fm", "Font", "Note"];
        let own = own
            .iter()
            .flat_map(|way| pages.iter().map(move |n| format!("{way}{n}")));
        let grade = pages.first().map(|_| "Grade".to_owned());
        own.chain(["Im1".to_owned()]).chain(grade).collect()
    };
    let mut wrong = Vec::new();
    for case in 0..8 {
        let [last_first, save_between, save_undone] = [1, 2, 4].map(|bit| case & bit > 0);
        let what = format!("{last_first} {save_between} {save_undone}");
        let dir = tempfile::tempdir().unwrap();
        let (handle, _, path) = open_handle(&dir, "pair.pdf", &file);
        let looks = [0, 1, 2].map(|page| drawn(&handle, page));
        let mut check = |step: &str, pages: &[u8]| {
            let after = saved(&handle, &path);
            let held = held(&path);
            if held != of(pages) {
                wrong.push(format!("{what}, {step}: {held:?}"));
            }
            for (at, n) in [1].iter().chain(pages).enumerate() {
                if drawn(&after, at) != looks[*n as usize - 1] {
                    wrong.push(format!("{what}, {step}: page {n} looks different"));
                }
                if at > 0 && cove_fields(&after, at) != [("grade".to_owned(), "18".to_owned())] {
                    wrong.push(format!("{what}, {step}: page {n} has no grade"));
                }
            }
        };
        let first = delete(&handle, &[1 + usize::from(last_first)]);
        let stays = if last_first { 2 } else { 3 };
        if save_between {
            check("one deleted", &[stays]);
        }
        let second = delete(&handle, &[1]);
        check("both deleted", &[]);
        undo(&handle, &second);
        if save_undone {
            check("one back", &[stays]);
        }
        let back = block_on(handle.pages(PageEdit::Restore(first)));
        if let Err(error) = flatten(back) {
            wrong.push(format!("{what}: {error}"));
            continue;
        }
        check("both back", &[2, 3]);
        let links = qpdf_whole_file(&path).matches("null").count();
        if links > 0 {
            wrong.push(format!("{what}: a link lost its page"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn pages_come_back_beside_one_that_cannot_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "odd.pdf", &pair_file("/Filter /Fl"));
    let looks = [0, 1, 2].map(|page| drawn(&handle, page));
    let first = delete(&handle, &[1]);
    let second = delete(&handle, &[1]);
    for removed in [second, first] {
        save_handle(&handle, &path);
        undo(&handle, &removed);
    }
    let after = saved(&handle, &path);
    assert!([0, 1, 2].map(|page| drawn(&after, page)) == looks);
}

#[test]
fn what_a_page_that_cannot_be_read_may_use_stays() {
    let mut class = class_file();
    let words = b"/Who (Words3.)";
    let at = class
        .windows(words.len())
        .position(|part| part == words)
        .unwrap();
    class[at..at + words.len()].copy_from_slice(b"/Filter /Fl   ");
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "class.pdf", &class);
    let first = drawn(&handle, 0);
    delete(&handle, &[1]);
    let after = saved(&handle, &path);
    assert!(drawn(&after, 0) == first);
    let mut listed = Command::new("qpdf");
    listed.args(["--qdf", "--object-streams=disable"]);
    let listed = listed.arg(&path).arg("-").output().unwrap().stdout;
    let listed = String::from_utf8_lossy(&listed);
    let held = ["Im2", "Im3", "Tile2", "Stamp2", "Words2"]
        .map(|name| listed.contains(&format!("/Who ({name}.)")));
    assert_eq!(held, [true, true, true, true, false]);
}

fn page(at: usize, annots: &str) -> Vec<u8> {
    format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << >> \
/Contents {at} 0 R {annots} >>"
    )
    .into_bytes()
}

fn tagged() -> Vec<u8> {
    let content = |n: usize| {
        let text = format!("/P << /MCID 0 >> BDC EMC /P << /MCID 1 >> BDC EMC % {n}");
        stream_object("", text.as_bytes())
    };
    let tag = |rest: &str| format!("<< /Type /StructElem /S /P {rest} >>").into_bytes();
    assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 10 0 R /MarkInfo << /Marked true >> >>"
            .to_vec(),
        b"<< /Type /Pages /Count 3 /Kids [3 0 R 4 0 R 5 0 R] >>".to_vec(),
        page(6, ""),
        page(7, "/Annots [9 0 R]"),
        page(8, ""),
        content(1),
        content(2),
        content(3),
        b"<< /Type /Annot /Subtype /Stamp /Rect [0 0 9 9] /Contents (REMARK) >>".to_vec(),
        b"<< /Type /StructTreeRoot /K 11 0 R >>".to_vec(),
        tag("/T (WHOLE) /P 10 0 R /K [12 0 R 13 0 R 14 0 R 15 0 R 16 0 R]"),
        tag("/ActualText (FIRST) /P 11 0 R /Pg 3 0 R /K 0"),
        tag("/ActualText (SECOND) /Alt (PICTURE) /P 11 0 R /Pg 4 0 R /K [0]"),
        tag("/Alt (MARKED) /P 11 0 R /Pg 4 0 R /K [<< /Type /OBJR /Obj 9 0 R >>]"),
        tag(
            "/ActualText (ACROSS) /P 11 0 R /Pg 4 0 R /K [1 << /Type /MCR /Pg 5 0 R \
/MCID 0 >>]",
        ),
        tag("/ActualText (THIRD) /P 11 0 R /Pg 5 0 R /K 1"),
    ])
}

#[test]
fn the_tags_about_a_deleted_page_lose_its_words_until_undo() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "tagged.pdf", &tagged());
    let words = [
        "FIRST", "SECOND", "PICTURE", "MARKED", "REMARK", "ACROSS", "THIRD", "WHOLE",
    ];
    let there = |path: &Path| {
        let all = qpdf_whole_file(path);
        words.map(|word| all.contains(word))
    };
    let removed = delete(&handle, &[1]);
    save_handle(&handle, &path);
    assert_eq!(
        there(&path),
        [true, false, false, false, false, true, true, true]
    );
    undo(&handle, &removed);
    save_handle(&handle, &path);
    assert_eq!(there(&path), [true; 8]);
    let led = |path: &Path| {
        let all = std::fs::read(unlocked(path)).unwrap();
        let all = String::from_utf8_lossy(&all);
        let place = |word: &str| {
            let after = all.split(word).skip(1);
            let numbers = after.map(|rest| rest.split(" 0 R").next().unwrap().to_owned());
            numbers.collect::<Vec<_>>()
        };
        ["/Pg ", "/Obj ", "/K "].map(place)
    };
    let before = dir.path().join("before.pdf");
    std::fs::write(&before, tagged()).unwrap();
    assert_eq!(led(&path), led(&before));
}

fn form(parent: bool, across: bool) -> Vec<u8> {
    let at = |page: usize| {
        if parent {
            format!("/P {page} 0 R")
        } else {
            String::new()
        }
    };
    let kid = |page: usize| {
        format!(
            "<< /Type /Annot /Subtype /Widget /Parent 9 0 R /Rect [0 0 90 20] {} >>",
            at(page)
        )
        .into_bytes()
    };
    let home = if across { 3 } else { 4 };
    let (first, second) = if across {
        ("8 0 R 10 0 R", "11 0 R")
    } else {
        ("8 0 R", "10 0 R 11 0 R")
    };
    assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [8 0 R 9 0 R] \
/DR << /Font << /Helv 12 0 R >> >> /DA (/Helv 12 Tf 0 g) >> >>"
            .to_vec(),
        b"<< /Type /Pages /Count 3 /Kids [3 0 R 4 0 R 5 0 R] >>".to_vec(),
        page(6, &format!("/Annots [{first}]")),
        page(6, &format!("/Annots [{second}]")),
        page(6, ""),
        stream_object("", b""),
        b"null".to_vec(),
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Btn /Ff 65536 /T (clear) /Rect [100 0 190 20] \
{} /A << /S /ResetForm /Fields [9 0 R] >> >>",
            at(3)
        )
        .into_bytes(),
        b"<< /FT /Tx /T (grade) /V (SECRET) /Kids [10 0 R 11 0 R] >>".to_vec(),
        kid(home),
        kid(4),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ])
}

#[test]
fn an_answer_goes_with_its_last_page_and_stays_while_one_shows_it() {
    for parent in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let secret = |path: &Path| qpdf_whole_file(path).contains("SECRET");
        let (handle, _, path) = open_handle(&dir, "form.pdf", &form(parent, false));
        let target = dir.path().join("out.pdf");
        let options = ExportOptions {
            pages: Some(vec![0]),
            ..Default::default()
        };
        export_handle(&handle, options, &target);
        assert!(!secret(&target), "one page, {parent}");
        let copied = flatten(block_on(handle.extract(vec![0]))).unwrap();
        std::fs::write(&target, copied).unwrap();
        assert!(!secret(&target), "copied, {parent}");

        let removed = delete(&handle, &[1]);
        save_handle(&handle, &path);
        assert!(!secret(&path), "deleted, {parent}");
        undo(&handle, &removed);
        let after = saved(&handle, &path);
        assert_eq!(cove_fields(&after, 1)[0].1, "SECRET");
        assert!(!qpdf_whole_file(&path).contains("null"));

        let (handle, _, path) = open_handle(&dir, "both.pdf", &form(parent, true));
        let removed = delete(&handle, &[1]);
        let after = saved(&handle, &path);
        let answer = |handle: &DocumentHandle, page: usize| {
            let fields = cove_fields(handle, page);
            let grade = fields.into_iter().find(|(name, _)| name == "grade");
            grade.unwrap().1
        };
        assert_eq!(answer(&after, 0), "SECRET");
        undo(&handle, &removed);
        set_field(&handle, 0, "grade", "18/20");
        let after = saved(&handle, &path);
        assert_eq!([answer(&after, 0), answer(&after, 1)], ["18/20"; 2]);
    }
}

#[test]
fn a_copied_font_of_small_drawings_keeps_its_letters() {
    let show = b"BT /T 40 Tf 10 10 Td (a) Tj ET";
    let file = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R \
/Resources << /Font << /T << /Type /Font /Subtype /Type3 /FontBBox [0 0 1 1] \
/FontMatrix [1 0 0 1 0 0] /FirstChar 97 /LastChar 97 /Widths [1] \
/Encoding << /Differences [97 /a] >> /CharProcs << /a 5 0 R >> \
/Resources << /XObject << /Used 6 0 R /Spare 7 0 R >> >> >> >> >> >>"
            .to_vec(),
        stream_object("", show),
        stream_object("", b"1 0 d0 /Used Do"),
        picture("Used", 40),
        picture("Spare", 90),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, _) = open_handle(&dir, "font.pdf", &file);
    let copied = flatten(block_on(handle.extract(vec![0]))).unwrap();
    let (copy, _, path) = open_handle(&dir, "copy.pdf", &copied);
    assert!(drawn(&handle, 0) == drawn(&copy, 0));
    assert!(drawn(&copy, 0).iter().any(|shade| *shade != 255));
    assert_eq!(held(&path), BTreeSet::from(["Used".to_owned()]));
}
