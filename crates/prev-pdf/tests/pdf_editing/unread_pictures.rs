//! A page is written anew when it is redacted, and what Cove cannot read of it
//! would be lost without a word.

use crate::harness::{
    edit_doc, markup_of, open_handle, page_edit, page_text, qpdf_whole_file, render_pixel,
    save_handle,
};
use crate::redaction_leftovers::{PAGE, document, form, picture, stream};
use futures::executor::block_on;
use prev_pdf::annotation::{Annotation, Kind, new_id};
use prev_pdf::engine::{Engine, Error};
use prev_pdf::geometry::Rect;
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{Edit, PageEdit, flatten};

const PICTURE: &str = "/Type /XObject /Subtype /Image /Width 8 /Height 8 /BitsPerComponent 1 \
/ColorSpace /DeviceGray";

fn two_pages(content: &str) -> Vec<u8> {
    let resources = "/Font << /F1 @font@ >> /XObject << /Scan @scan@ /Photo @photo@ /Good @good@ \
/Around @around@ >>";
    // Five million symbols, more than any scan has.
    let shared = "00000001 00 E0000000 00 01 00000012 0001 004C4B40 004C4B40 0000000000000000";
    let words = "BT /F1 12 Tf 30 270 Td (SECRETword) Tj ET";
    let page = |content: &str| format!("<< {PAGE} /Contents {content} /Resources @list@ >>");
    document(
        "/OCProperties << /OCGs [@layer@] /D << /OFF [@layer@] >> >>",
        "/Kids [@one@ @two@] /Count 2",
        &[
            ("one", page("@first@")),
            ("two", page("@second@")),
            ("list", format!("<< {resources} >>")),
            ("layer", "<< /Type /OCG /Name (Notes) >>".into()),
            ("first", stream("", words)),
            (
                "second",
                stream(
                    "",
                    &format!(
                        "{words} q 90 0 0 90 150 150 cm {content} Q \
q 90 0 0 90 30 50 cm /Good Do Q BT /F1 12 Tf 30 20 Td (After) Tj ET"
                    ),
                ),
            ),
            (
                "scan",
                stream(
                    &format!(
                        "{PICTURE} /Filter /JBIG2Decode /DecodeParms << /JBIG2Globals @shared@ >>"
                    ),
                    "",
                ),
            ),
            ("shared", stream("/Filter /ASCIIHexDecode", shared)),
            (
                "photo",
                stream(&format!("{PICTURE} /Filter /JPXDecode"), "PHOTOdata"),
            ),
            ("good", picture("\0\0\0")),
            ("around", form("", "/Photo Do")),
        ],
    )
}

const UNREAD: [&str; 4] = [
    "/Scan Do",
    "/Photo Do",
    "/Around Do",
    "BI /W 2 /H 1 /BPC 8 /CS /Missing /F /AHx ID 00ff> EI",
];

#[test]
fn a_picture_that_cannot_be_read_is_left_out_and_the_rest_of_the_page_shows() {
    for content in UNREAD {
        let document = MupdfEngine.open_bytes(&two_pages(content)).unwrap();
        let page = document.display(1).unwrap();
        assert_eq!(page_text(&*page), "SECRETwordAfter", "{content}");
        assert_eq!(render_pixel(&*page, 75, 205), [0, 0, 0, 255], "{content}");
    }
}

#[test]
fn a_page_with_something_unread_is_not_redacted_and_nothing_is_lost() {
    let unknown = "huh ".repeat(120);
    for content in UNREAD.into_iter().chain([unknown.as_str()]) {
        let dir = tempfile::tempdir().unwrap();
        let bytes = two_pages(content);
        let (handle, _, path) = open_handle(&dir, "unread.pdf", &bytes);
        let mut marks = [new_id(), new_id()];
        for (page, id) in marks.iter().enumerate() {
            let area = Rect::new(20., 10., 280., 40.);
            let mark = Annotation::new(id.clone(), Kind::Redact, area);
            edit_doc(&handle, page, Edit::Add(mark, None));
        }
        let refused = flatten(block_on(handle.pages(PageEdit::ApplyRedactions))).err();
        assert!(
            matches!(&refused, Some(Error::Engine(said)) if said.contains("page 2")),
            "{content}: {refused:?}"
        );
        for page in [0, 1] {
            assert_eq!(markup_of(&handle, page).annotations.len(), 1, "{content}");
        }
        assert_eq!(std::fs::read(&path).unwrap(), bytes, "{content}");

        edit_doc(&handle, 1, Edit::Remove(std::mem::take(&mut marks[1])));
        page_edit(&handle, PageEdit::ApplyRedactions);
        save_handle(&handle, &path);
        let saved = MupdfEngine.open(&path).unwrap();
        assert_eq!(page_text(&*saved.display(0).unwrap()), "", "{content}");
        let written = qpdf_whole_file(&path);
        assert!(written.contains(content), "{content}");
        assert!(written.contains("PHOTOdata"), "{content}");
    }
}
