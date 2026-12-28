//! A clean copy, to send someone the pages without the reader's highlights,
//! notes or markup. None of it, nor any of its words, may be left in the
//! copy, and the open file keeps all of it.

use crate::common::{assemble_pdf, stream_object};
use crate::harness::{
    edit_doc, export_handle, note, open_handle, page_edit, page_text, pdftk_fields,
    qpdf_whole_file, save_handle, set_field,
};

use std::path::Path;
use std::sync::Arc;

use prev_pdf::annotation::{Annotation, Kind, LineEnd, StampContent, TextMarkup, new_id};
use prev_pdf::engine::{Bitmap, Engine, ExportOptions, Marks};
use prev_pdf::geometry::{PixelRect, Point, Rect};
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{Edit, PageEdit};

/// Words only a mark holds: none may be in the copy, in any form.
const OF_MARKS: [&str; 7] = [
    "Client-is-late",
    "Reply-in-hiding",
    "Popup-draft",
    "Attached-notes",
    "Odd-kind-words",
    "Highlighted-comment",
    "Typed-in-a-box",
];
const AUTHOR: &str = "Private-Name";
const PICTURE: &str = "/Subtype /Image";
const PAGE_WORDS: [&str; 3] = ["Public report", "Under a mark", "Second page"];

/// A tagged two-page report as other apps write them: a web link, a link to
/// the next page, a form field, and a note with its popup, a hidden reply, a
/// file attached as a note and a kind of mark Cove does not know, all of
/// which the accessibility tags lead to as well.
fn report() -> Vec<u8> {
    let mark = |kind: &str, words: &str, more: &str| {
        format!("<< /Type /Annot /Subtype /{kind} /Rect [500 700 520 720] /Contents ({words}) /P 3 0 R {more} >>")
            .into_bytes()
    };
    let tag = |number: usize| format!("<< /Type /OBJR /Obj {number} 0 R /Pg 3 0 R >> ");
    assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 16 0 R /MarkInfo << /Marked true >> \
/AcroForm << /Fields [8 0 R] /DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> >> >>"
            .to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 14 0 R /Resources \
<< /Font << /F1 5 0 R >> >> /Annots [6 0 R 7 0 R 8 0 R 9 0 R 10 0 R 11 0 R 12 0 R 13 0 R] >>"
            .to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 15 0 R /Resources \
<< /Font << /F1 5 0 R >> >> >>"
            .to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        b"<< /Type /Annot /Subtype /Link /Rect [72 690 300 720] /Border [0 0 0] \
/A << /S /URI /URI (https://example.org/kept) >> >>"
            .to_vec(),
        b"<< /Type /Annot /Subtype /Link /Rect [72 640 300 670] /Border [0 0 0] \
/Dest [4 0 R /Fit] >>"
            .to_vec(),
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (client) /Rect [72 300 300 324] \
/DA (/Helv 12 Tf 0 g) /P 3 0 R /F 4 >>"
            .to_vec(),
        mark("Text", OF_MARKS[0], "/Popup 10 0 R"),
        mark("Popup", OF_MARKS[2], "/Parent 9 0 R"),
        mark("Text", OF_MARKS[1], "/IRT 9 0 R /F 2"),
        mark(
            "FileAttachment",
            OF_MARKS[3],
            "/FS << /Type /Filespec /F (n.txt) >>",
        ),
        mark("Doodle", OF_MARKS[4], ""),
        stream_object(
            "",
            b"BT /F1 24 Tf 72 700 Td (Public report) Tj ET\n\
BT /F1 24 Tf 72 650 Td (Under a mark) Tj ET\nBT /F1 24 Tf 72 600 Td (SECRET-GONE) Tj ET\n",
        ),
        stream_object("", b"BT /F1 24 Tf 72 700 Td (Second page) Tj ET\n"),
        format!(
            "<< /Type /StructTreeRoot /K << /Type /StructElem /S /Document /P 16 0 R /K [{}] >> >>",
            (6..=13).map(tag).collect::<String>()
        )
        .into_bytes(),
    ])
}

/// Every kind of mark Cove makes, a signature among them.
fn cove_marks() -> Vec<(Annotation, Option<StampContent>)> {
    let area = |row: f32| Rect::new(330., 100. + row * 40., 430., 125. + row * 40.);
    let points = |row: f32| {
        let area = area(row);
        vec![
            Point::new(area.x0, area.y0),
            Point::new(area.x1, area.y0),
            Point::new(area.x1, area.y1),
        ]
    };
    let text = Rect::new(72., 120., 230., 150.);
    let mut kinds: Vec<_> = [
        TextMarkup::Highlight,
        TextMarkup::Underline,
        TextMarkup::StrikeOut,
        TextMarkup::Squiggly,
    ]
    .into_iter()
    .map(|style| {
        let quads = vec![text.into()];
        (Kind::Markup { style, quads }, text)
    })
    .collect();
    kinds.extend([
        (Kind::Ink(vec![points(0.)]), area(0.)),
        (Kind::Square, area(1.)),
        (Kind::Circle, area(2.)),
        (
            Kind::Line {
                start: points(3.)[0],
                end: points(3.)[2],
                endings: (LineEnd::None, LineEnd::OpenArrow),
            },
            area(3.),
        ),
        (Kind::Polygon(points(4.)), area(4.)),
        (Kind::PolyLine(points(5.)), area(5.)),
        (Kind::FreeText, area(6.)),
        (Kind::Note, area(7.)),
        (Kind::Stamp, area(8.)),
        // Not applied yet: the words under it are still there.
        (Kind::Redact, Rect::new(72., 115., 230., 150.)),
    ]);
    kinds
        .into_iter()
        .map(|(kind, rect)| {
            let mut mark = Annotation::new(new_id(), kind.clone(), rect);
            mark.author = Some(AUTHOR.into());
            let mut content = None;
            match kind {
                Kind::Markup { .. } | Kind::Note => mark.contents = OF_MARKS[5].into(),
                Kind::FreeText => mark.contents = OF_MARKS[6].into(),
                Kind::Stamp => {
                    mark.subject = Some("Signature".into());
                    let image = Arc::new(Bitmap {
                        width: 20,
                        height: 10,
                        pixels: [200, 0, 0, 255].repeat(200),
                    });
                    content = Some(StampContent::Image {
                        image,
                        round: false,
                        border: None,
                    });
                }
                _ => {}
            }
            (mark, content)
        })
        .collect()
}

/// The kinds of annotation a page of the file lists, hidden ones too, as they
/// are written in it.
fn kinds(path: &Path, page: i32) -> Vec<String> {
    let bytes = std::fs::read(path).unwrap();
    kinds_in(&mupdf::pdf::PdfDocument::from_bytes(&bytes).unwrap(), page)
}

fn kinds_in(document: &mupdf::pdf::PdfDocument, page: i32) -> Vec<String> {
    let page = document.find_page(page).unwrap();
    let Some(list) = page.get_dict("Annots").unwrap() else {
        return Vec::new();
    };
    (0..list.len().unwrap())
        .map(|index| {
            let annotation = list.get_array(index as i32).unwrap().unwrap();
            let kind = annotation.get_dict("Subtype").unwrap().unwrap();
            String::from_utf8(kind.as_name().unwrap()).unwrap()
        })
        .collect()
}

fn picture(path: &Path, page: usize) -> Vec<u8> {
    let whole = PixelRect {
        x: 0,
        y: 0,
        width: 612,
        height: 792,
    };
    let document = MupdfEngine.open(path).unwrap();
    let shown = document.display(page).unwrap().render(1., whole).unwrap();
    shown.pixels
}

#[test]
fn a_clean_copy_holds_no_mark_and_the_open_file_keeps_every_one() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "report.pdf", &report());
    set_field(&handle, 0, "client", "Ada-Ltd");
    // One redaction is applied, before anything else is marked.
    let secret = Annotation::new(new_id(), Kind::Redact, Rect::new(70., 170., 260., 200.));
    edit_doc(&handle, 0, Edit::Add(secret, None));
    page_edit(&handle, PageEdit::ApplyRedactions);
    // As the pages look before Cove marks them; the clean copy looks like
    // this but for the marks the report came with.
    let plain = dir.path().join("plain.pdf");
    export_handle(&handle, ExportOptions::default(), &plain);
    assert!(!qpdf_whole_file(&plain).contains(PICTURE));
    for (mark, content) in cove_marks() {
        edit_doc(&handle, 0, Edit::Add(mark, content));
    }
    edit_doc(&handle, 1, Edit::Add(note(OF_MARKS[5], 40.), None));
    save_handle(&handle, &path);
    let working = std::fs::read(&path).unwrap();
    let marked = [kinds(&path, 0), kinds(&path, 1)];
    // The report's eight, Cove's fourteen and the popup its note brings.
    assert_eq!(marked[0].len(), 8 + 14 + 1);
    assert_eq!(marked[1], ["Text", "Popup"]);

    let clean = |name: &str, options: ExportOptions| {
        let copy = dir.path().join(name);
        let options = ExportOptions {
            marks: Marks::Remove,
            ..options
        };
        export_handle(&handle, options, &copy);
        copy
    };
    let whole = clean("whole.pdf", ExportOptions::default());
    let one = clean(
        "one.pdf",
        ExportOptions {
            pages: Some(vec![0]),
            ..Default::default()
        },
    );
    for copy in [&whole, &one] {
        let reopened = MupdfEngine.open(copy).unwrap();
        assert!(!reopened.was_repaired());
        assert!(reopened.annotations(0).unwrap().is_empty());
        // Read whole by another program, every stream opened up.
        let written = qpdf_whole_file(copy);
        for words in
            OF_MARKS
                .into_iter()
                .chain([AUTHOR, PICTURE, "SECRET-GONE", "/Redact", "/Highlight"])
        {
            assert!(!written.contains(words), "{}: {words}", copy.display());
        }
        for words in ["https://example.org/kept", "Ada-Ltd"] {
            assert!(written.contains(words), "{}: {words}", copy.display());
        }
        let shown = page_text(&*reopened.display(0).unwrap());
        for words in &PAGE_WORDS[..2] {
            assert!(shown.contains(words), "{shown}");
        }
        assert_eq!(
            pdftk_fields(copy, true),
            [("client".into(), "Ada-Ltd".into())]
        );
    }
    assert_eq!(kinds(&whole, 0), ["Link", "Link", "Widget"]);
    // Page 1 alone has no page 2 to link to.
    assert_eq!(kinds(&one, 0), ["Link", "Widget"]);
    assert!(kinds(&whole, 1).is_empty());
    let reopened = MupdfEngine.open(&whole).unwrap();
    assert!(page_text(&*reopened.display(1).unwrap()).contains(PAGE_WORDS[2]));
    let original = MupdfEngine.open(&path).unwrap();
    assert_eq!(
        format!("{:?}", reopened.links(0).unwrap()),
        format!("{:?}", original.links(0).unwrap())
    );
    // Not a pixel of a mark: page 2 is as before, and page 1 where Cove drew.
    assert!(picture(&whole, 1) == picture(&plain, 1));
    let rows = |picture: Vec<u8>| picture[100 * 612 * 4..].to_vec();
    assert!(rows(picture(&whole, 0)) == rows(picture(&plain, 0)));
    assert!(rows(picture(&path, 0)) != rows(picture(&plain, 0)));

    // The open file is as it was, and still is once it saves again.
    assert!(std::fs::read(&path).unwrap() == working);
    save_handle(&handle, &path);
    assert_eq!([kinds(&path, 0), kinds(&path, 1)], marked);
    let written = qpdf_whole_file(&path);
    for words in OF_MARKS.into_iter().chain([AUTHOR, PICTURE]) {
        assert!(written.contains(words), "the open file lost {words}");
    }
    assert!(!written.contains("SECRET-GONE"));
}

/// A page, its link and three notes, each with a tag that repeats its words.
/// One note is on no page any more; only its tag still leads to it.
#[test]
fn a_clean_copy_loses_the_words_of_the_tags_about_a_mark() {
    let dir = tempfile::tempdir().unwrap();
    let note = |words: &str| {
        format!("<< /Type /Annot /Subtype /Text /Rect [20 20 40 40] /Contents ({words}) >>")
            .into_bytes()
    };
    let words = |of: &str| {
        format!("/Alt ({of}-alt) /ActualText ({of}-actual) /E ({of}-long) /T ({of}-title)")
    };
    let tag = |of: &str, kids: &str| {
        let words = words(of);
        format!("<< /Type /StructElem /S /Annot /P 9 0 R /Pg 3 0 R {words} /K {kids} >>")
            .into_bytes()
    };
    let link = |number: usize| format!("<< /Type /OBJR /Obj {number} 0 R >>");
    let pdf = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 8 0 R /MarkInfo << /Marked true >> >>"
            .to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 14 0 R /StructParents 0 \
/Resources << >> /Annots [4 0 R 5 0 R 6 0 R] >>"
            .to_vec(),
        note("SECRET-one"),
        note("SECRET-two"),
        b"<< /Type /Annot /Subtype /Link /Rect [60 60 90 90] \
/A << /S /URI /URI (https://example.org) >> >>"
            .to_vec(),
        note("SECRET-stray"),
        b"<< /Type /StructTreeRoot /K 9 0 R /ParentTree << /Nums [0 [9 0 R]] >> >>".to_vec(),
        format!(
            "<< /Type /StructElem /S /Sect /P 8 0 R /Pg 3 0 R {} /K [0 10 0 R 11 0 R 12 0 R 13 0 R] >>",
            words("KEEP-part")
        )
        .into_bytes(),
        tag("SECRET-a", &link(4)),
        tag("SECRET-b", &format!("[{} {}]", link(5), link(6))),
        tag("KEEP-link", &link(6)),
        tag("SECRET-c", &format!("[{}]", link(7))),
        stream_object("", b"/Sect << /MCID 0 >> BDC 10 10 50 50 re f EMC"),
    ]);
    let (handle, _, path) = open_handle(&dir, "tagged.pdf", &pdf);
    let copy = dir.path().join("clean.pdf");
    for (password, pages) in [(None, None), (Some("open"), None), (None, Some(vec![0]))] {
        let options = ExportOptions {
            marks: Marks::Remove,
            password: password.map(str::to_owned),
            pages: pages.clone(),
            ..Default::default()
        };
        export_handle(&handle, options, &copy);
        let mut file = mupdf::pdf::PdfDocument::open(copy.to_str().unwrap()).unwrap();
        if let Some(password) = password {
            assert!(file.authenticate(password).unwrap());
        }
        let written: String = (1..file.xref_len().unwrap() as i32)
            .filter_map(|number| file.new_indirect(number, 0).unwrap().resolve().unwrap())
            .map(|object| object.to_string())
            .collect();
        assert!(!written.contains("SECRET"), "{written}");
        if pages.is_none() {
            for of in ["KEEP-part", "KEEP-link"] {
                for word in ["alt", "actual", "long", "title"] {
                    assert!(written.contains(&format!("({of}-{word})")), "{written}");
                }
            }
        }
        assert_eq!(kinds_in(&file, 0), ["Link"]);
    }
    assert!(std::fs::read(&path).unwrap() == pdf);
}
