use crate::common::{assemble_pdf, stream_object};
use crate::harness::{
    cove_fields, display_of, edit_doc, markup_of, note, open_handle, owned_pairs, page_text,
    pdftk_fields, qpdf_check, save_handle, set_field,
};
use futures::executor::block_on;
use prev_pdf::engine::OutlineItem;
use prev_pdf::geometry::PixelRect;
use prev_pdf::worker::{DocumentHandle, Edit, flatten};

fn outline_of(handle: &DocumentHandle) -> Vec<OutlineItem> {
    flatten(block_on(handle.outline())).unwrap()
}

fn look_at_everything(handle: &DocumentHandle, pages: usize) {
    outline_of(handle);
    for page in 0..pages {
        markup_of(handle, page);
        flatten(block_on(handle.links(page))).unwrap();
        let shown = display_of(handle, page);
        page_text(&*shown);
        let (width, height) = (200, 200);
        let area = PixelRect {
            x: 0,
            y: 0,
            width,
            height,
        };
        shown.render(1.0, area).unwrap();
    }
}

pub(crate) fn writes_on_close(handle: &DocumentHandle) -> bool {
    let (told, written) = std::sync::mpsc::channel();
    let write = move |_: &[u8]| told.send(()).map_err(|error| error.to_string());
    flatten(block_on(handle.save(Box::new(write)))).unwrap();
    written.try_recv().is_ok()
}

fn with_bookmarks(root: &str, one: &str, inner: &str, two: &str) -> Vec<u8> {
    let page = |id: usize| {
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << >> /Contents {id} 0 R >>")
            .into_bytes()
    };
    assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /Outlines 6 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec(),
        page(5),
        page(5),
        stream_object("", b""),
        format!("<< /Type /Outlines /First 7 0 R /Count 3 {root} >>").into_bytes(),
        format!(
            "<< /Title (One) /Dest [3 0 R /Fit] /First 8 0 R /Last 8 0 R /Count 1 /Next 9 0 R {one} >>"
        )
        .into_bytes(),
        format!("<< /Title (Inner) /Dest [4 0 R /Fit] {inner} >>").into_bytes(),
        format!("<< /Title (Two) /A << /S /GoTo /D [4 0 R /Fit] >> {two} >>").into_bytes(),
    ])
}

#[test]
fn a_file_with_a_wrong_bookmark_link_is_not_written_on_close() {
    let dir = tempfile::tempdir().unwrap();
    let (up, own, below) = (
        "/Parent 6 0 R",
        "/Parent 7 0 R",
        "/Parent 6 0 R /Prev 7 0 R",
    );
    let right = with_bookmarks("/Last 9 0 R", up, own, below);
    let (handle, info, _) = open_handle(&dir, "right.pdf", &right);
    look_at_everything(&handle, info.page_sizes.len());
    let expected = outline_of(&handle);
    assert_eq!(expected.len(), 2);
    assert_eq!(expected[0].children.len(), 1);
    let wrong = [
        with_bookmarks("/Last 9 0 R", "/Parent 6 0 R /Prev 7 0 R", own, below),
        with_bookmarks("/Last 9 0 R", "", "", "/Prev 7 0 R"),
        with_bookmarks("/Last 7 0 R", up, "/Parent 9 0 R", "/Parent 6 0 R"),
        with_bookmarks("", up, own, "/Parent 6 0 R /Prev 8 0 R"),
    ];
    for (at, bytes) in wrong.iter().enumerate() {
        let (handle, info, path) = open_handle(&dir, "form.pdf", bytes);
        look_at_everything(&handle, info.page_sizes.len());
        assert_eq!(outline_of(&handle), expected, "{at}");
        assert!(!writes_on_close(&handle), "{at}");
        assert_eq!(&std::fs::read(&path).unwrap(), bytes, "{at}");
        edit_doc(&handle, 1, Edit::Add(note("kept", 40.), None));
        assert!(writes_on_close(&handle), "{at}");
        edit_doc(&handle, 1, Edit::Add(note("too", 80.), None));
        save_handle(&handle, &path);
        qpdf_check(&path);
        let saved = std::fs::read(&path).unwrap();
        let (handle, _, _) = open_handle(&dir, "again.pdf", &saved);
        assert_eq!(outline_of(&handle), expected, "{at}");
        assert_eq!(markup_of(&handle, 1).annotations.len(), 2, "{at}");
    }
}

#[test]
fn bookmarks_that_lead_in_a_circle_are_left_out() {
    let dir = tempfile::tempdir().unwrap();
    for next in ["/Next 7 0 R", "/First 7 0 R", "/Next 9 0 R"] {
        let bytes = with_bookmarks("/Last 9 0 R", "", "", next);
        let (handle, _, path) = open_handle(&dir, "form.pdf", &bytes);
        assert!(flatten(block_on(handle.outline())).is_err(), "{next}");
        assert!(!writes_on_close(&handle), "{next}");
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }
}

fn with_answers() -> Vec<u8> {
    let widget = |rect: &str, extra: &str| {
        format!(
            "<< /Type /Annot /Subtype /Widget /P 3 0 R /F 4 /Rect [{rect}] /DA (/Helv 12 Tf 0 g) {extra} >>"
        )
        .into_bytes()
    };
    assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [6 0 R 7 0 R 13 0 R] \
/DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> >> >>"
            .to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << >> /Contents 4 0 R \
/Annots [6 0 R 8 0 R 9 0 R 13 0 R] >>"
            .to_vec(),
        stream_object("", b""),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        widget("10 160 190 180", "/FT /Tx /T (alone) /V 10 0 R"),
        b"<< /FT /Tx /T (shared) /V 11 0 R /Kids [8 0 R 9 0 R] >>".to_vec(),
        widget("10 120 190 140", "/Parent 7 0 R /AP << /N 12 0 R >>"),
        widget("10 80 190 100", "/Parent 7 0 R /AP << /N 12 0 R >>"),
        stream_object("", b"Ada (91)"),
        stream_object("", b"\xfe\xff\0B\0o\x01\x42"),
        stream_object(
            "/Type /XObject /Subtype /Form /BBox [0 0 180 20]",
            b"0 0 180 20 re f",
        ),
        widget("10 40 190 60", "/FT /Tx /T (word) /V /Named"),
    ])
}

const ANSWERS: [(&str, &str); 4] = [
    ("alone", "Ada (91)"),
    ("shared", "Boł"),
    ("shared", "Boł"),
    ("word", "Named"),
];

#[test]
fn a_form_with_an_answer_kept_as_a_stream_is_not_written_on_close() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = with_answers();
    let (handle, info, path) = open_handle(&dir, "form.pdf", &bytes);
    look_at_everything(&handle, info.page_sizes.len());
    assert_eq!(cove_fields(&handle, 0), owned_pairs(&ANSWERS));
    assert!(!writes_on_close(&handle));
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    edit_doc(&handle, 0, Edit::Add(note("kept", 40.), None));
    save_handle(&handle, &path);
    qpdf_check(&path);
    let saved = std::fs::read(&path).unwrap();
    let (handle, _, _) = open_handle(&dir, "again.pdf", &saved);
    assert_eq!(cove_fields(&handle, 0), owned_pairs(&ANSWERS));
    assert_eq!(markup_of(&handle, 0).annotations.len(), 1);
}

#[test]
fn an_answer_kept_as_a_stream_or_a_name_can_be_changed_and_cleared() {
    let dir = tempfile::tempdir().unwrap();
    for words in ["", "Cy", "Boł"] {
        for name in ["alone", "shared", "word"] {
            let (handle, _, path) = open_handle(&dir, "form.pdf", &with_answers());
            set_field(&handle, 0, name, words);
            save_handle(&handle, &path);
            qpdf_check(&path);
            let mut expected = ANSWERS;
            for answer in expected.iter_mut().filter(|answer| answer.0 == name) {
                answer.1 = words;
            }
            assert_eq!(cove_fields(&handle, 0), owned_pairs(&expected));
            let saved = std::fs::read(&path).unwrap();
            let (handle, _, again) = open_handle(&dir, "again.pdf", &saved);
            let expected = owned_pairs(&expected);
            assert_eq!(cove_fields(&handle, 0), expected, "{name} {words}");
            let other = pdftk_fields(&again, true);
            let read = other.iter().find(|answer| answer.0 == name).unwrap();
            assert_eq!(read.1, words, "{name}");
        }
    }
}
