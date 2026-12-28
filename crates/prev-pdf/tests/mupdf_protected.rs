//! Protected files with an empty part, as other programs write them (see
//! `vendor/PATCHES.md`).

#![allow(clippy::disallowed_methods, reason = "Only disposable test files")]

mod common;
#[path = "common/harness.rs"]
mod harness;

use common::{assemble_pdf, assemble_pdf_with_trailer, stream_object};
use futures::executor::block_on;
use harness::{
    display_of, edit_doc, export_handle, note, open_doc, open_handle, page_text, render_page,
    reopen_doc, save_handle,
};
use prev_pdf::engine::{ExportOptions, Marks};
use prev_pdf::worker::{Edit, flatten};
use std::process::Command;

/// Locks a file so that it opens without a password, with AES. `bits` is for qpdf.
fn locked_with(bytes: &[u8], program: &str, bits: &[&str]) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let [open, shut] = ["open.pdf", "shut.pdf"].map(|name| dir.path().join(name));
    std::fs::write(&open, bytes).unwrap();
    let mut command = Command::new(program);
    if program == "pdftk" {
        command.arg(&open).arg("output").arg(&shut);
        command.args(["owner_pw", "owner", "encrypt_aes128"]);
    } else {
        command.args(["--stream-data=preserve", "--object-streams=disable"]);
        command.args(["--allow-weak-crypto", "--encrypt", "", "owner"]);
        command.args(bits).arg("--");
        command.arg(&open).arg(&shut);
    }
    let done = command.output().expect("run the program");
    assert!(done.status.success(), "{done:?}");
    std::fs::read(&shut).unwrap()
}

fn locked(bytes: &[u8], program: &str) -> Vec<u8> {
    locked_with(bytes, program, &["256"])
}

/// A page whose contents are `parts`, the first of them 5 0 R, with `more` behind.
fn page(parts: &[&[u8]], resources: &str, more: &[Vec<u8>]) -> Vec<u8> {
    let names: String = (0..parts.len())
        .map(|at| format!("{} 0 R ", at + 5))
        .collect();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents [{names}] \
/Resources << /Font << /F1 4 0 R >> {resources} >> >>"
        )
        .into_bytes(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ];
    objects.extend(parts.iter().map(|part| stream_object("", part)));
    objects.extend_from_slice(more);
    assemble_pdf(&objects)
}

fn find(bytes: &[u8], what: &[u8]) -> Option<usize> {
    bytes.windows(what.len()).position(|part| part == what)
}

const TEXT: &[u8] = b"BT /F1 14 Tf 20 50 Td (found) Tj ET";
/// An empty part said to be 32 bytes long, as `pdftk` writes it.
const WRONG: &[u8] = b"/Length 32\n>>\nstream\n\nendstream";

/// The bytes read for the empty part were the objects behind it, and hid the text.
#[test]
fn a_protected_page_shows_its_text_behind_an_empty_part() {
    for (parts, empty, shown) in [
        (&[TEXT][..], false, "found"),
        (&[b"", TEXT], true, "found"),
        (&[TEXT, b"", TEXT], true, "foundfound"),
        (&[b""], true, ""),
    ] {
        let open = page(parts, "", &[]);
        for program in ["pdftk", "qpdf"] {
            let shut = locked(&open, program);
            assert_eq!(
                find(&shut, WRONG).is_some(),
                empty && program == "pdftk",
                "{program}"
            );
            let (_dir, mut document) = open_doc(&shut);
            let text = page_text(&*document.display(0).unwrap());
            assert_eq!(text, shown, "{program}");
            assert!(render_page(&shut, 200, 100) == render_page(&open, 200, 100));

            let (_dir, saved, _) = reopen_doc(&mut document);
            let text = page_text(&*saved.display(0).unwrap());
            assert_eq!(text, shown, "{program}, saved");
        }
    }
}

/// The first 16 bytes of protected data are any bytes at all. Here they are
/// changed, which changes only the upper row of a picture of two.
#[test]
fn protected_data_that_begins_like_its_end_is_still_read() {
    let picture = stream_object(
        "/Type /XObject /Subtype /Image /Width 16 /Height 2 /ColorSpace /DeviceGray \
/BitsPerComponent 8",
        &[[255; 16], [128; 16]].concat(),
    );
    let open = page(
        &[b"q 200 0 0 100 0 0 cm /I Do Q"],
        "/XObject << /I 6 0 R >>",
        &[picture],
    );
    let shut = locked(&open, "pdftk");
    let image = find(&shut, b"/Image").unwrap();
    let start = image + find(&shut[image..], b"stream\n").unwrap() + 7;
    for begin in [
        b"endstream\nendobj",
        b"\nendstream\nendob",
        b"\r\nendstream\nendo",
    ] {
        let mut shut = shut.clone();
        shut[start..start + 16].copy_from_slice(begin);
        // Without its first line a file is mended while it opens.
        for first in [b"%PDF-", b"%----"] {
            shut[..5].copy_from_slice(first);
            let shown = render_page(&shut, 200, 100);
            assert_eq!(shown[95 * 200 + 100], [128, 128, 128, 255]);
        }
    }
}

/// A protected file may leave its contents open. This one gives a wrong length
/// for contents that begin with a word like the end.
#[test]
fn open_contents_in_a_protected_file_keep_a_word_like_their_end() {
    let shut = locked_with(&page(&[TEXT], "", &[]), "qpdf", &["128", "--use-aes=y"]);
    let shut = String::from_utf8_lossy(&shut);
    let after = |mark: &str| shut.split(mark).nth(1).unwrap();
    let id = after("/ID ").split("]").next().unwrap();
    let number = after("/Encrypt ").split(' ').next().unwrap();
    let lock = after(&format!("\n{number} 0 obj\n"));
    let lock = lock.split("\nendobj").next().unwrap();
    assert!(lock.contains("/AESV2") && lock.contains("/StmF /StdCF"));
    let lock = lock.replace("/StmF /StdCF", "/StmF /Identity");

    let mut contents = b"<< /Length 5 >>\nstream\nendstreams ".to_vec();
    contents.extend_from_slice(TEXT);
    contents.extend_from_slice(b"\nendstream");
    let bytes = assemble_pdf_with_trailer(
        &[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 5 0 R \
/Resources << /Font << /F1 4 0 R >> >> >>"
                .to_vec(),
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
            contents,
            lock.into_bytes(),
        ],
        &format!("/Encrypt 6 0 R /ID {id}]"),
    );
    let (_dir, document) = open_doc(&bytes);
    assert!(!document.needs_password());
    assert_eq!(page_text(&*document.display(0).unwrap()), "found");
}

#[test]
fn a_save_and_every_copy_keep_the_text_behind_an_empty_part() {
    let words = "found".repeat(40);
    let lines = "(found) Tj T* ".repeat(40);
    let text = format!("BT /F1 2 Tf 20 95 Td 2 TL {lines}ET");
    let open = page(&[b"", text.as_bytes()], "", &[]);
    for _ in 0..5 {
        let shut = locked(&open, "pdftk");
        assert!(find(&shut, WRONG).is_some());
        let dir = tempfile::tempdir().unwrap();
        let (handle, _, path) = open_handle(&dir, "locked.pdf", &shut);
        edit_doc(&handle, 0, Edit::Add(note("grade", 20.0), None));
        let mut copies = vec![
            flatten(block_on(handle.print_copy())).unwrap(),
            flatten(block_on(handle.extract(vec![0]))).unwrap(),
        ];
        for marks in [Marks::Flatten, Marks::Remove] {
            let target = dir.path().join("copy.pdf");
            let options = ExportOptions {
                marks,
                ..ExportOptions::default()
            };
            export_handle(&handle, options, &target);
            copies.push(std::fs::read(target).unwrap());
        }
        for _ in 0..2 {
            save_handle(&handle, &path);
            copies.push(std::fs::read(&path).unwrap());
            edit_doc(&handle, 0, Edit::Add(note("second", 60.0), None));
        }
        for (at, copy) in copies.iter().enumerate() {
            let (_dir, document) = open_doc(copy);
            let text = page_text(&*document.display(0).unwrap());
            assert_eq!(text, words, "copy {at}");
        }
        assert_eq!(page_text(&*display_of(&handle, 0)), words);
    }
}
