//! Pages of a file whose pages share one resource list, taken out of it.

use crate::common::{assemble_pdf, stream_object};
use crate::harness::{
    display_of, edit_doc, export_handle, in_time, insert_doc, markup_of, open_handle, page_edit,
    page_text, qpdf_whole_file, render_page, render_pixel, save_handle,
};
use crate::redaction_leftovers::{PAGE, document, form, stream};
use futures::executor::block_on;
use prev_pdf::annotation::{Annotation, Kind, new_id};
use prev_pdf::engine::{Engine, ExportOptions, Marks, Reduce};
use prev_pdf::geometry::Rect;
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{DocumentHandle, Edit, PageEdit, flatten};
use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

/// The pictures that page `n` shows, each by a way of its own.
const WAYS: [&str; 7] = ["Im", "Deep", "Tile", "Glyph", "Soft", "Stamp", "Icon"];

pub fn picture(name: &str, color: u8) -> Vec<u8> {
    let dict = format!(
        "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceRGB \
/BitsPerComponent 8 /Who ({name}.)"
    );
    stream_object(&dict, &[color, 90, 200 - color])
}

/// Three pages with a list of everything any of them shows, which their forms,
/// patterns, letters and fields share too. Pages 1 and 3 also share a logo.
pub fn class_file() -> Vec<u8> {
    let mut objects = vec![b"null".to_vec(); 90];
    let mut lists = [const { String::new() }; 5];
    for n in 1..=3 {
        let own = |at: usize| n * 20 + at;
        let mut put = |at: usize, object: Vec<u8>| objects[own(at) - 1] = object;
        let form = "/Type /XObject /Subtype /Form /BBox [0 0 40 40]";
        let show = |name: &str| format!("q 40 0 0 40 0 0 cm /{name}{n} Do Q").into_bytes();
        for (at, way) in WAYS.iter().enumerate() {
            put(at, picture(&format!("{way}{n}"), (n * 20 + at * 9) as u8));
            lists[0] += &format!("/{way}{n} {} 0 R ", own(at));
        }
        let logo = if n == 2 {
            ""
        } else {
            "q 20 0 0 20 170 170 cm /Logo Do Q"
        };
        let content = format!(
            "q 40 0 0 40 0 0 cm /Im{n} Do Q q 1 0 0 1 50 0 cm /Fm{n} Do Q /Pattern cs /Pat{n} scn \
100 0 40 40 re f BT /Type{n} 40 Tf 150 0 Td (a) Tj ET q /Dim{n} gs 0 0 1 rg 0 0 40 90 re f Q {logo} \
/Span /Note{n} BDC BT /Helv 12 Tf 10 180 Td (Words of page {n}) Tj ET EMC"
        );
        put(
            7,
            stream_object(&format!("/Who (Words{n}.)"), content.as_bytes()),
        );
        put(
            8,
            stream_object(&format!("{form} /Resources 5 0 R"), &show("Deep")),
        );
        let tile = "/PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 40 40] /XStep 40 \
/YStep 40 /Resources 5 0 R";
        put(9, stream_object(tile, &show("Tile")));
        let letters = format!(
            "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1 1] /FontMatrix [1 0 0 1 0 0] \
/FirstChar 97 /LastChar 97 /Widths [1] /Encoding << /Differences [97 /a] >> \
/CharProcs << /a {} 0 R >> /Resources 5 0 R >>",
            own(11)
        );
        put(
            11,
            stream_object("", format!("1 0 d0 /Glyph{n} Do").as_bytes()),
        );
        let group = format!("{form} /Group << /S /Transparency /CS /DeviceRGB >>");
        put(12, stream_object(&group, &show("Soft")));
        put(13, stream_object(form, &show("Stamp")));
        put(14, stream_object(form, &show("Icon")));
        let mark = format!("<< /Type /Annot /F 4 /P {} 0 R /AP << /N", own(17));
        put(
            15,
            format!(
                "{mark} {} 0 R >> /Subtype /Stamp /Rect [0 100 40 140] >>",
                own(13)
            )
            .into_bytes(),
        );
        put(
            16,
            format!(
                "{mark} {} 0 R >> /Subtype /Widget /FT /Tx /T (answer{n}) /V (Answer {n}) \
/DA (/Letters{n} 12 Tf 0 g) /Rect [50 100 90 140] \
/A << /S /GoTo /D [{} 0 R /Fit] >> >>",
                own(14),
                n % 3 * 20 + 37
            )
            .into_bytes(),
        );
        put(
            17,
            format!(
                "<< /Type /Page /Parent 2 0 R /Resources 5 0 R \
/Contents {} 0 R /Annots [{} 0 R {} 0 R] >>",
                own(7),
                own(15),
                own(16)
            )
            .into_bytes(),
        );
        put(
            18,
            format!("<< /Type /Font /Subtype /Type1 /BaseFont /Courier /Who (Letters{n}.) >>")
                .into_bytes(),
        );
        lists[0] += &format!("/Fm{n} {} 0 R ", own(8));
        lists[1] += &format!("/Pat{n} {} 0 R ", own(9));
        // A font can also be written out in the list.
        let letters = if n == 3 {
            letters
        } else {
            put(10, letters.into_bytes());
            format!("{} 0 R", own(10))
        };
        lists[2] += &format!("/Type{n} {letters} /Letters{n} {} 0 R ", own(18));
        lists[4] += &format!("/Note{n} << /Lang (en) /Who (Note{n}.) >> ");
        lists[3] += &format!(
            "/Dim{n} << /SMask << /S /Luminosity /G {} 0 R >> >> ",
            own(12)
        );
    }
    objects[0] = b"<< /Type /Catalog /Pages 2 0 R \
/AcroForm << /Fields [36 0 R 56 0 R 76 0 R] /DR 5 0 R /DA (/Helv 12 Tf 0 g) >> >>"
        .to_vec();
    objects[1] =
        b"<< /Type /Pages /Count 3 /MediaBox [0 0 200 200] /Kids [37 0 R 57 0 R 77 0 R] >>"
            .to_vec();
    objects[2] = picture("Logo", 99);
    objects[3] = b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec();
    objects[4] = format!(
        "<< /XObject << /Logo 3 0 R {} >> /Pattern << {} >> /Font << /Helv 4 0 R {} >> \
/ExtGState << {} >> /Properties << {} >> >>",
        lists[0], lists[1], lists[2], lists[3], lists[4]
    )
    .into_bytes();
    assemble_pdf(&objects)
}

/// Everything with a name for the test, as qpdf lists the file.
pub fn held(path: &Path) -> BTreeSet<String> {
    let all = qpdf_whole_file(path);
    let names = all.split("/Who (").skip(1);
    names
        .map(|name| name.split('.').next().unwrap().to_owned())
        .collect()
}

pub fn of_pages(pages: &[usize]) -> BTreeSet<String> {
    let all = WAYS.iter().chain(&["Letters", "Words", "Note"]);
    let own = pages
        .iter()
        .flat_map(|n| all.clone().map(move |way| format!("{way}{n}")));
    own.chain(["Logo".to_owned()]).collect()
}

fn page_of(bytes: &[u8], page: usize) -> Vec<[u8; 4]> {
    render_page(&prev_pdf::select_pages(bytes, &[page]).unwrap(), 200, 200)
}

#[test]
fn a_page_taken_out_leaves_the_pictures_of_other_pages_behind() {
    let dir = tempfile::tempdir().unwrap();
    let class = class_file();
    let (handle, _, source) = open_handle(&dir, "class.pdf", &class);
    let shown = [0, 1, 2].map(|page| {
        let area = prev_pdf::geometry::PixelRect {
            x: 0,
            y: 0,
            width: 200,
            height: 200,
        };
        let drawn = display_of(&handle, page).render(1., area).unwrap();
        drawn.pixels.as_chunks().0.to_vec()
    });
    // Each way shows something of its own, or the test would miss it.
    assert!(shown[0] != shown[1] && shown[0] != shown[2]);
    let target = dir.path().join("out.pdf");
    let export = |pages: &[usize], marks, reduce| {
        let pages = Some(pages.to_vec());
        export_handle(
            &handle,
            ExportOptions {
                pages,
                marks,
                reduce,
                ..Default::default()
            },
            &target,
        );
        (held(&target), std::fs::read(&target).unwrap())
    };

    let mut wrong = Vec::new();
    let mut check = |what: &str, held: BTreeSet<String>, wanted: BTreeSet<String>| {
        if held != wanted {
            wrong.push(format!("{what}: {held:?}"));
        }
    };
    let (names, one) = export(&[0], Marks::Keep, None);
    check("one page", names, of_pages(&[1]));
    assert!(page_of(&one, 0) == shown[0]);
    let (opened, _, _) = open_handle(&dir, "one.pdf", &one);
    assert!(page_text(&*display_of(&opened, 0)).contains("Words of page 1"));
    let markup = markup_of(&opened, 0);
    assert_eq!(
        (markup.annotations.len(), markup.fields[0].value.as_str()),
        (1, "Answer 1")
    );

    let (names, two) = export(&[2, 0], Marks::Keep, None);
    check("two pages", names, of_pages(&[1, 3]));
    assert!(page_of(&two, 0) == shown[2] && page_of(&two, 1) == shown[0]);
    let (names, small) = export(&[1], Marks::Keep, Some(Reduce::DEFAULT));
    let mut second = of_pages(&[2]);
    second.remove("Logo");
    check("smaller", names, second.clone());
    assert!(page_of(&small, 0) == shown[1]);
    let (names, flat) = export(&[0], Marks::Flatten, None);
    let mut drawn = of_pages(&[1]);
    drawn.remove("Letters1");
    check("flat", names, drawn);
    assert!(page_of(&flat, 0) == shown[0]);
    let (names, _) = export(&[1], Marks::Remove, None);
    let mut clean = second.clone();
    clean.remove("Stamp2");
    check("clean", names, clean);

    // Copy Pages and a page dragged to another window go the same way.
    let copied = flatten(block_on(handle.extract(vec![1]))).unwrap();
    std::fs::write(&target, &copied).unwrap();
    check("copied", held(&target), second.clone());
    let plain = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << >> >>".to_vec(),
    ]);
    let (other, _, path) = open_handle(&dir, "other.pdf", &plain);
    insert_doc(&other, 1, copied);
    save_handle(&other, &path);
    check("pasted", held(&path), second);
    assert!(page_of(&std::fs::read(&path).unwrap(), 1) == shown[1]);

    let locked = dir.path().join("locked.pdf");
    let made = Command::new("qpdf")
        .args(["--encrypt", "", "owner", "256", "--"])
        .args([&source, &locked])
        .status();
    assert!(made.unwrap().success());
    let (handle, _, _) = open_handle(&dir, "locked.pdf", &std::fs::read(&locked).unwrap());
    let pages = Some(vec![0]);
    export_handle(
        &handle,
        ExportOptions {
            pages,
            ..Default::default()
        },
        &target,
    );
    check("from a protected file", held(&target), of_pages(&[1]));
    assert!(page_of(&std::fs::read(&target).unwrap(), 0) == shown[0]);

    // Pages that do not say they are pages.
    for nameless in [&[0][..], &[1], &[0, 1, 2]] {
        let mut class = class.clone();
        let entry = b"/Type /Page /Parent";
        let pages = (0..class.len()).filter(|at| class[*at..].starts_with(entry));
        for at in nameless
            .iter()
            .map(|page| pages.clone().nth(*page).unwrap())
            .collect::<Vec<_>>()
        {
            class[at..at + 11].fill(b' ');
        }
        let copy = prev_pdf::select_pages(&class, &[0]).unwrap();
        std::fs::write(&target, &copy).unwrap();
        check("nameless", held(&target), of_pages(&[1]));
        assert!(page_of(&copy, 0) == shown[0]);
    }

    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(std::fs::read(&source).unwrap() == class);
}

fn color(n: usize) -> [u8; 3] {
    [(n % 256) as u8, (n / 256) as u8 * 100, 200]
}

/// Pages that share one list of all their pictures, which are not in the order
/// of their names, after some objects nothing uses.
fn scans(count: usize) -> Vec<u8> {
    let kids: String = (0..count)
        .map(|at| format!("{} 0 R ", 10 + at * 3))
        .collect();
    let list: String = (1..=count)
        .rev()
        .map(|n| format!("/Im{n} {} 0 R ", 9 + n * 3))
        .collect();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!(
            "<< /Type /Pages /Count {count} /MediaBox [0 0 20 20] /Resources 3 0 R /Kids [{kids}] >>"
        )
        .into_bytes(),
        format!("<< /XObject << {list} >> >>").into_bytes(),
    ];
    objects.extend(vec![b"(unused)".to_vec(); 6]);
    for n in 1..=count {
        let content = format!("q 20 0 0 20 0 0 cm /Im{n} Do Q");
        let dict = format!(
            "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceRGB \
/BitsPerComponent 8 /Who (Im{n}.)"
        );
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /Contents {} 0 R >>",
                8 + n * 3
            )
            .into_bytes(),
        );
        objects.push(stream_object("", content.as_bytes()));
        objects.push(stream_object(&dict, &color(n)));
    }
    assemble_pdf(&objects)
}

/// What is wrong in a file whose pages should show the scans `wanted`, 0 for a
/// black one: pages with another picture, and pictures too many or too few.
fn mixed_up(what: &str, path: &Path, wanted: &[usize]) -> Vec<String> {
    let shown = MupdfEngine.open(path).unwrap();
    assert_eq!(shown.page_count().unwrap(), wanted.len(), "{what}");
    let mut wrong = Vec::new();
    for (page, n) in wanted.iter().enumerate() {
        let seen = render_pixel(&*shown.display(page).unwrap(), 10, 10);
        let color = if *n > 0 { color(*n) } else { [0; 3] };
        if seen[..3] != color {
            wrong.push(format!("{what}: page {page} shows {seen:?}, not scan {n}"));
        }
    }
    let scans = wanted.iter().filter(|n| **n > 0);
    let names: BTreeSet<_> = scans.map(|n| format!("Im{n}")).collect();
    let held = held(path);
    if held != names {
        wrong.push(format!("{what}: {} of {}", held.len(), names.len()));
    }
    wrong
}

/// MuPDF puts a list in the order of its names on adding to more than 100, so
/// one of 101 can still be in another: as it came, less a picture, or with a
/// mark drawn in.
#[test]
fn every_page_keeps_its_own_picture_in_a_long_list() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("out.pdf");
    let mut wrong = Vec::new();
    for (what, count, kind, marks) in [
        ("as it came", 101, None, Marks::Keep),
        ("redacted", 102, Some(Kind::Redact), Marks::Keep),
        ("flat", 100, Some(Kind::Square), Marks::Flatten),
    ] {
        let (handle, _, _) = open_handle(&dir, "scans.pdf", &scans(count));
        let mut wanted: Vec<_> = (1..=count).collect();
        if let Some(kind) = kind {
            let redact = kind == Kind::Redact;
            let mark = Annotation::new(new_id(), kind, Rect::new(0., 0., 20., 20.));
            edit_doc(&handle, 0, Edit::Add(mark, None));
            if redact {
                page_edit(&handle, PageEdit::ApplyRedactions);
                wanted[0] = 0;
            }
        }
        let options = ExportOptions {
            marks,
            ..Default::default()
        };
        export_handle(&handle, options, &target);
        wrong.extend(mixed_up(what, &target, &wanted));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Nor does a list keep that order once an entry is taken out.
#[test]
fn every_page_keeps_its_own_picture_when_a_long_list_loses_entries() {
    let dir = tempfile::tempdir().unwrap();
    let file = scans(300);
    let target = dir.path().join("out.pdf");
    let mut wrong = Vec::new();
    let export = |handle: &DocumentHandle, pages: Option<Vec<usize>>| {
        let options = ExportOptions {
            pages,
            ..Default::default()
        };
        export_handle(handle, options, &target);
    };
    let (handle, _, _) = open_handle(&dir, "scans.pdf", &file);
    for (first, last) in [
        (1, 150),
        (2, 200),
        (101, 250),
        (2, 101),
        (2, 102),
        (2, 103),
        (2, 300),
    ] {
        export(&handle, Some((first - 1..last).collect()));
        let wanted: Vec<_> = (first..=last).collect();
        wrong.extend(mixed_up(&format!("{first} to {last}"), &target, &wanted));
    }

    let copied = flatten(block_on(handle.extract((1..200).collect()))).unwrap();
    let (other, _, path) = open_handle(
        &dir,
        "other.pdf",
        &prev_pdf::select_pages(&file, &[0]).unwrap(),
    );
    insert_doc(&other, 1, copied);
    save_handle(&other, &path);
    let wanted: Vec<_> = (1..=200).collect();
    wrong.extend(mixed_up("pasted", &path, &wanted));
    export(&other, None);
    wrong.extend(mixed_up("pasted, exported", &target, &wanted));

    let all: Vec<_> = (2..=300).collect();
    page_edit(&handle, PageEdit::Remove(vec![0]));
    export(&handle, Some((0..199).collect()));
    wrong.extend(mixed_up("deleted, exported", &target, &all[..199]));

    let (handle, _, path) = open_handle(&dir, "marked.pdf", &file);
    let mark = Annotation::new(new_id(), Kind::Redact, Rect::new(0., 0., 20., 20.));
    edit_doc(&handle, 0, Edit::Add(mark, None));
    page_edit(&handle, PageEdit::ApplyRedactions);
    // The first page is black now, so look at the others.
    page_edit(&handle, PageEdit::Remove(vec![0]));
    save_handle(&handle, &path);
    wrong.extend(mixed_up("redacted, saved", &path, &all));
    export(&handle, None);
    wrong.extend(mixed_up("redacted, exported", &target, &all));
    export(&handle, Some((0..199).collect()));
    wrong.extend(mixed_up("redacted, some exported", &target, &all[..199]));

    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Neither without its pictures nor with those of other pages.
#[test]
fn a_page_whose_content_cannot_be_read_is_not_taken_out() {
    // Packed twice, 100 MB of nothing are too few bytes for MuPDF to believe it.
    let packed = mupdf::Image::deflate(&vec![b' '; 101 << 20]).unwrap();
    let packed = mupdf::Image::deflate(&packed).unwrap();
    let file = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Contents 4 0 R \
/Resources << /XObject << /Im 5 0 R >> >> >>"
            .to_vec(),
        stream_object("/Filter [/FlateDecode /FlateDecode]", &packed),
        picture("Im", 9),
    ]);
    assert!(prev_pdf::select_pages(&file, &[0]).is_err());
}

#[test]
fn a_drawing_with_a_size_like_a_page_comes_along() {
    let form = "/Subtype /Form /BBox [0 0 200 200] /MediaBox [0 0 200 200]";
    let file = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R \
/Resources << /XObject << /Fm 5 0 R >> >> >>"
            .to_vec(),
        stream_object("", b"/Fm Do"),
        stream_object(form, b"0 0 99 99 re f"),
    ]);
    let shown = render_page(&file, 200, 200);
    assert!(shown.contains(&[0, 0, 0, 255]));
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, _) = open_handle(&dir, "form.pdf", &file);
    let target = dir.path().join("out.pdf");
    let pages = Some(vec![0]);
    let options = ExportOptions {
        pages,
        ..Default::default()
    };
    export_handle(&handle, options, &target);
    let out = std::fs::read(target).unwrap();
    assert!(render_page(&out, 200, 200) == shown);
    assert!(page_of(&file, 0) == shown);
}

/// A form without a list looks a name up in the page's, where the entry can be
/// written out instead of naming an object.
#[test]
fn a_form_that_borrows_a_written_out_entry_ends_a_redaction() {
    let form = "/Type /XObject /Subtype /Form /BBox [0 0 40 40]";
    let file = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Contents 5 0 R \
/Resources << /XObject << /Im 6 0 R >> >> /Annots [7 0 R] >>"
            .to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Contents 8 0 R \
/Resources << /XObject << /Fm 9 0 R >> /Properties << /Tag << /MCID 0 >> >> >> >>"
            .to_vec(),
        stream_object("", b"q 40 0 0 40 0 0 cm /Im Do Q"),
        picture("Im", 9),
        b"<< /Type /Annot /Subtype /Redact /Rect [0 0 40 40] >>".to_vec(),
        stream_object("", b"/Fm Do"),
        stream_object(form, b"/P /Tag BDC 0 0 9 9 re f EMC"),
    ]);
    in_time(move || {
        let dir = tempfile::tempdir().unwrap();
        let (handle, _, _) = open_handle(&dir, "marked.pdf", &file);
        page_edit(&handle, PageEdit::ApplyRedactions);
    });
}

#[test]
fn an_entry_without_a_number_that_uses_itself_is_followed_once() {
    // A font by its look, in a list that its own letter uses.
    let odd = "<< /Subtype /Type3 /CharProcs << /a @letter@ >> /Resources @list@ >>";
    for part in ["Font", "Properties"] {
        let bytes = document(
            "",
            "/Kids [@one@ @two@] /Count 2",
            &[
                (
                    "one",
                    format!(
                        "<< {PAGE} /Resources << /XObject << /Fm @form@ >> >> /Contents @content@ >>"
                    ),
                ),
                ("two", format!("<< {PAGE} /Resources << >> >>")),
                ("content", stream("", "/Fm Do")),
                ("form", form("/Resources @list@", "/Odd gs 0 0 9 9 re f")),
                ("list", format!("<< /{part} << /Odd {odd} >> >>")),
                ("letter", stream("", "1 0 d0 /Odd gs")),
            ],
        );
        in_time(move || {
            let dir = tempfile::tempdir().unwrap();
            let (handle, _, path) = open_handle(&dir, "circle.pdf", &bytes);
            let one = dir.path().join("one.pdf");
            let options = ExportOptions {
                pages: Some(vec![0]),
                ..Default::default()
            };
            export_handle(&handle, options, &one);
            let mark = Annotation::new(new_id(), Kind::Redact, Rect::new(0., 0., 300., 300.));
            edit_doc(&handle, 0, Edit::Add(mark, None));
            page_edit(&handle, PageEdit::ApplyRedactions);
            save_handle(&handle, &path);
            assert!(!qpdf_whole_file(&path).contains("0 0 9 9 re"), "{part}");
        });
    }
}
