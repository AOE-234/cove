#![allow(dead_code)]

use crate::common::{assemble_pdf, stream_object};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use futures::executor::block_on;
use prev_pdf::annotation::{Annotation, Kind, Removed, new_id};
use prev_pdf::engine::{Document, Engine, ExportOptions, PageDisplay};
use prev_pdf::geometry::{PixelRect, Rect};
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{
    DocumentHandle, DocumentInfo, Edit, Opened, PageEdit, PageMarkup, Restructured, flatten,
};

/// One student's graded form: a page headed with `student` and a text field
/// `grade` holding `grade`, optionally grouped under container `page1`.
pub fn graded_form(student: &str, grade: &str, nested: bool) -> Vec<u8> {
    let content = format!("BT /F1 24 Tf 72 700 Td ({student}) Tj ET\n");
    let (fields, parent, container) = if nested {
        (
            "[7 0 R]",
            " /Parent 7 0 R",
            b"<< /T (page1) /Kids [6 0 R] >>".to_vec(),
        )
    } else {
        ("[6 0 R]", "", b"<< >>".to_vec())
    };
    assemble_pdf(&[
        format!(
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields {fields} \
/DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> >> >>"
        )
        .into_bytes(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> >> /Annots [6 0 R] >>"
            .to_vec(),
        stream_object("", content.as_bytes()),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade) /V ({grade}){parent} \
/Rect [400 700 520 730] /DA (/Helv 16 Tf 0 g) /P 3 0 R /F 4 /AP << /N 8 0 R >> >>"
        )
        .into_bytes(),
        container,
        stream_object(
            "/Type /XObject /Subtype /Form /BBox [0 0 120 30] \
/Resources << /Font << /Helv 5 0 R >> >>",
            format!("/Tx BMC BT /Helv 16 Tf 2 8 Td ({grade}) Tj ET EMC").as_bytes(),
        ),
    ])
}

pub fn open_handle(
    dir: &tempfile::TempDir,
    name: &str,
    bytes: &[u8],
) -> (DocumentHandle, DocumentInfo, PathBuf) {
    let path = dir.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path.clone());
    match flatten(block_on(opened)).unwrap() {
        Opened::Ready(info) => (handle, info, path),
        Opened::NeedsPassword => panic!("fixture is not encrypted"),
    }
}

pub fn save_handle(handle: &DocumentHandle, path: &Path) {
    let target = path.to_owned();
    flatten(block_on(handle.save(Box::new(move |bytes| {
        std::fs::write(&target, bytes).map_err(|error| error.to_string())
    }))))
    .unwrap();
}

pub fn edit_doc(handle: &DocumentHandle, page: usize, change: Edit) -> Option<Removed> {
    flatten(block_on(handle.edit(page, change)))
        .unwrap()
        .removed
}

pub fn page_edit(handle: &DocumentHandle, edit: PageEdit) -> Restructured {
    flatten(block_on(handle.pages(edit))).unwrap()
}

pub fn insert_doc(handle: &DocumentHandle, at: usize, bytes: Vec<u8>) {
    page_edit(
        handle,
        PageEdit::Insert {
            at,
            bytes: Arc::new(bytes),
        },
    );
}

pub fn cove_fields(handle: &DocumentHandle, page: usize) -> Vec<(String, String)> {
    flatten(block_on(handle.markup(page)))
        .unwrap()
        .fields
        .into_iter()
        .map(|field| (field.name, field.value))
        .collect()
}

pub fn set_field(handle: &DocumentHandle, page: usize, name: &str, value: &str) {
    let id = flatten(block_on(handle.markup(page)))
        .unwrap()
        .fields
        .into_iter()
        .find(|field| field.name == name)
        .unwrap_or_else(|| panic!("no field {name} on page {page}"))
        .id;
    edit_doc(
        handle,
        page,
        Edit::SetField {
            id,
            value: value.into(),
        },
    );
}

pub fn qpdf_check(path: &Path) {
    let check = Command::new("qpdf")
        .arg("--check")
        .arg(path)
        .output()
        .expect("run qpdf");
    assert!(
        check.status.success(),
        "qpdf --check {}: {}{}",
        path.display(),
        String::from_utf8_lossy(&check.stdout),
        String::from_utf8_lossy(&check.stderr)
    );
}

/// The saved file, verified sound by `qpdf --check`, uncompressed by qpdf
/// followed by the raw file bytes as written.
pub fn qpdf_whole_file(path: &Path) -> String {
    qpdf_check(path);
    let out = Command::new("qpdf")
        .args([
            "--qdf",
            "--object-streams=disable",
            "--stream-data=uncompress",
            "--decode-level=all",
        ])
        .arg(path)
        .arg("-")
        .output()
        .expect("run qpdf");
    assert!(
        out.status.success(),
        "qpdf --qdf: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&std::fs::read(path).unwrap()));
    text
}

pub fn pdftk_fields(path: &Path, terminal_only: bool) -> Vec<(String, String)> {
    let out = Command::new("pdftk")
        .arg(path)
        .args(["dump_data_fields_utf8"])
        .output()
        .expect("run pdftk");
    assert!(
        out.status.success(),
        "pdftk could not read {}: {}",
        path.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout)
        .unwrap()
        .split("---")
        .filter_map(|block| {
            let mut name = None;
            let mut value = String::new();
            let mut terminal = false;
            for line in block.lines() {
                if let Some(rest) = line.strip_prefix("FieldName: ") {
                    name = Some(rest.to_owned());
                } else if let Some(rest) = line.strip_prefix("FieldValue: ") {
                    value = rest.to_owned();
                } else if line.starts_with("FieldType: ") {
                    terminal = true;
                }
            }
            name.filter(|_| !terminal_only || terminal)
                .map(|name| (name, value))
        })
        .collect()
}

pub fn note(words: &str, y: f32) -> Annotation {
    let mut note = Annotation::new(new_id(), Kind::Note, Rect::new(40.0, y, 60.0, y + 20.0));
    note.contents = words.into();
    note
}

pub fn owned_pairs(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect()
}

pub fn open_doc(bytes: &[u8]) -> (tempfile::TempDir, Box<dyn Document>) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.pdf");
    std::fs::write(&path, bytes).unwrap();
    let doc = MupdfEngine.open(&path).unwrap();
    (dir, doc)
}

pub fn reopen_doc(doc: &mut Box<dyn Document>) -> (tempfile::TempDir, Box<dyn Document>, Vec<u8>) {
    let bytes = doc.save().unwrap();
    let (dir, reopened) = open_doc(&bytes);
    (dir, reopened, bytes)
}

pub fn display_of(handle: &DocumentHandle, page: usize) -> Arc<dyn PageDisplay> {
    flatten(block_on(handle.display(page))).unwrap()
}

pub fn markup_of(handle: &DocumentHandle, page: usize) -> PageMarkup {
    flatten(block_on(handle.markup(page))).unwrap()
}

pub fn export_handle(handle: &DocumentHandle, options: ExportOptions, target: &Path) {
    let dest = target.to_owned();
    flatten(block_on(handle.export(
        options,
        Box::new(move |bytes| std::fs::write(&dest, bytes).map_err(|e| e.to_string())),
    )))
    .unwrap();
}

pub fn in_time<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    let (done, wait) = mpsc::channel();
    std::thread::spawn(move || done.send(work()));
    wait.recv_timeout(Duration::from_secs(30))
        .expect("ends in time")
}

#[allow(unsafe_code, reason = "Asks macOS how much memory was in use")]
pub fn most_memory_so_far() -> i64 {
    unsafe extern "C" {
        fn getrusage(who: i32, usage: *mut [i64; 18]) -> i32;
    }
    let mut usage = [0; 18];
    // SAFETY: macOS writes 18 numbers of 64 bits. The fifth is the most memory.
    assert_eq!(unsafe { getrusage(0, &raw mut usage) }, 0);
    usage[4]
}

/// How many MB `show` takes for each file, in a process of its own: macOS takes its
/// time to free what the one before held. `test` is the test that calls this.
pub fn megabytes_for(
    test: &str,
    files: impl FnOnce() -> Vec<Vec<u8>>,
    show: fn(usize, &[u8]),
) -> Vec<i64> {
    if let Ok(file) = std::env::var("SHOW_FILE") {
        let bytes = std::fs::read(&file).unwrap();
        let which = std::env::var("SHOW_WHICH").unwrap().parse().unwrap();
        // As much stack as Cove's own threads have, for deeply nested files.
        let show = move || {
            let before = most_memory_so_far();
            show(which, &bytes);
            println!("\nMB {}", (most_memory_so_far() - before) >> 20);
        };
        let thread = std::thread::Builder::new().stack_size(16 << 20);
        thread.spawn(show).unwrap().join().unwrap();
        return vec![];
    }
    let dir = tempfile::tempdir().unwrap();
    let run = |(which, bytes): (usize, Vec<u8>)| {
        let file = dir.path().join(which.to_string());
        std::fs::write(&file, bytes).unwrap();
        let run = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", test, "--nocapture"])
            .env("SHOW_FILE", &file)
            .env("SHOW_WHICH", which.to_string())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&run.stdout);
        let error = String::from_utf8_lossy(&run.stderr);
        assert!(run.status.success(), "file {which}: {said}{error}");
        let taken = said.lines().find_map(|line| line.strip_prefix("MB "));
        taken.unwrap().parse().unwrap()
    };
    files().into_iter().enumerate().map(run).collect()
}

pub fn render_page(bytes: &[u8], width: u32, height: u32) -> Vec<[u8; 4]> {
    let (_dir, document) = open_doc(bytes);
    let area = PixelRect {
        x: 0,
        y: 0,
        width,
        height,
    };
    let drawn = document.display(0).unwrap().render(1.0, area).unwrap();
    drawn.pixels.as_chunks().0.to_vec()
}

pub fn render_pixel(display: &dyn PageDisplay, x: i32, y: i32) -> [u8; 4] {
    display
        .render(
            1.0,
            PixelRect {
                x,
                y,
                width: 1,
                height: 1,
            },
        )
        .unwrap()
        .pixels[..4]
        .try_into()
        .unwrap()
}

pub fn page_text(display: &dyn PageDisplay) -> String {
    display
        .text()
        .unwrap()
        .lines
        .iter()
        .flat_map(|line| line.chars.iter().map(|c| c.character))
        .collect()
}

/// The words on `page`, as MuPDF reads them, a line each.
pub fn page_words(page: &mupdf::Page) -> String {
    let text = page.to_text_page().unwrap();
    let mut words = String::new();
    for block in text.blocks() {
        for line in block.lines() {
            words.extend(line.chars().filter_map(|char| char.char()));
            words.push('\n');
        }
    }
    words
}

/// How many pixels wide and high the first picture of a page is.
pub fn picture_size(document: &mupdf::pdf::PdfDocument, page: i32) -> [i32; 2] {
    let picture = document.load_pdf_page(page).unwrap().images().unwrap()[0];
    let picture = document.new_indirect(picture, 0).unwrap();
    ["Width", "Height"].map(|key| picture.get_dict(key).unwrap().unwrap().as_int().unwrap())
}
