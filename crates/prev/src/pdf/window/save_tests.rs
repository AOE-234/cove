//! A PDF window writing what it holds before it closes, with the real
//! document thread; the file is read again to check.

use super::tests::test_output;
use super::*;
use crate::pdf::viewer::editing::FieldEdit;
use crate::saving::SaveState;

/// A US Letter page with a text field `name`.
fn form_pdf() -> Vec<u8> {
    let objects: [&[u8]; 5] = [
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] \
/DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> >> >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [4 0 R] >>",
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /Rect [72 700 300 724] \
/DA (/Helv 12 Tf 0 g) /P 3 0 R /F 4 >>",
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// Version history and the rest go to a folder of the tests' own.
pub(in crate::pdf) fn isolate_stores() {
    // Test builds already keep these in a folder of their own (see
    // prev_store::paths::ISOLATED_FOR_TESTS); this undoes any test that
    // pointed them somewhere else.
    prev_store::paths::set_locations(
        prev_store::paths::Locations::defaults().expect("test builds have their own folders"),
    );
}

fn name_field(path: &std::path::Path) -> prev_pdf::annotation::Field {
    MupdfEngine
        .open(path)
        .unwrap()
        .fields(0)
        .unwrap()
        .into_iter()
        .find(|field| field.name == "name")
        .unwrap()
}

/// Hands `pdf` what `task` gives, and what that gives, until the window
/// has nothing left to write or a while has passed.
fn settle(pdf: &mut PdfWindow, task: Task<Message>) {
    use iced::futures::{FutureExt, StreamExt};
    let started = std::time::Instant::now();
    let mut streams: Vec<_> = iced_runtime::task::into_stream(task).into_iter().collect();
    while started.elapsed() < std::time::Duration::from_secs(20) {
        let mut outputs = Vec::new();
        streams.retain_mut(|stream| {
            loop {
                match stream.next().now_or_never() {
                    Some(Some(iced_runtime::Action::Output(message))) => outputs.push(message),
                    Some(Some(_)) => {}
                    Some(None) => return false,
                    None => return true,
                }
            }
        });
        if outputs.is_empty() {
            if pdf.save_state() == SaveState::Saved {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            continue;
        }
        for message in outputs {
            streams.extend(iced_runtime::task::into_stream(pdf.update(message)));
        }
    }
    panic!("the window never finished writing");
}

/// A name typed into a form field, the field still open for typing:
/// closing goes in as an edit and is written, so the file has it.
#[test]
fn a_field_still_being_typed_in_is_written_on_closing() {
    isolate_stores();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("form.pdf");
    std::fs::write(&path, form_pdf()).unwrap();
    let (mut pdf, open) = PdfWindow::open(path.clone());
    let _ = pdf.update(test_output(open));
    let field = name_field(&path);
    pdf.viewer_mut().unwrap().edit.field = Some(FieldEdit {
        page: 0,
        field,
        value: "Mary Jackson".into(),
    });
    // Typing counts as owed, so Share waits and closing writes.
    assert_eq!(pdf.save_state(), SaveState::Owed);
    let task = pdf.save_everything();
    assert!(pdf.viewer().unwrap().edit.field.is_none());
    settle(&mut pdf, task);
    assert_eq!(name_field(&path).value, "Mary Jackson");
}

/// Wish 197: a save that fails inside the PDF library shows plain words,
/// not the library's own ("An FFI function call returned a null ptr");
/// every other reason is named as before.
#[test]
fn a_save_failing_inside_the_pdf_library_is_told_in_plain_words() {
    use prev_pdf::engine::Error;
    let path = Path::new("/Users/someone/Homework 4.pdf");
    let raw = "An FFI function call returned a null ptr";
    let shown = save_failed_notice(path, &Error::Engine(raw.into()));
    assert_eq!(
        shown,
        "Could not save this file because of an internal problem with the PDF. \
         Your changes are still in this window — export a copy to keep them."
    );
    assert!(!shown.contains("FFI") && !shown.contains("null ptr"));
    // A write the system refused still names the reason.
    assert_eq!(
        save_failed_notice(path, &Error::Write("No space left on device".into())),
        "Could not save: No space left on device"
    );
}
