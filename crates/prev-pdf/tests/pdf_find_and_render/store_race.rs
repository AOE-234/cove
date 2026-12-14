//! PDF cache lifetime and ownership checks. The long close and draw cases
//! and the long edit-and-save case can be run with
//! `cargo test -p prev-pdf --test pdf_find_and_render store_race -- --ignored --nocapture`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use mupdf::pdf::PdfDocument;
use prev_pdf::annotation::{Annotation, Kind, new_id};
use prev_pdf::engine::{Document, Engine};
use prev_pdf::geometry::{PixelRect, Rect};
use prev_pdf::mupdf_engine::MupdfEngine;

fn assemble(objects: &[String]) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes(),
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

const CONTENT: &str = "BT /Helv 12 Tf 72 700 Td (Inline font) Tj /Tim 12 Tf 0 -20 Td (Second) Tj /Cou 12 Tf 0 -20 Td (Third) Tj ET";

/// One page whose text uses inline font dictionaries.
fn inline_font_pdf() -> Vec<u8> {
    let content = CONTENT;
    assemble(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << \
         /Helv << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> \
         /Tim << /Type /Font /Subtype /Type1 /BaseFont /Times-Roman >> \
         /Cou << /Type /Font /Subtype /Type1 /BaseFont /Courier >> >> >> >>"
            .into(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
    ])
}

/// The same page with each font as its own numbered object, as nearly every
/// real PDF writes them (and as MuPDF writes the fonts of typed grades).
fn numbered_font_pdf() -> Vec<u8> {
    let content = CONTENT;
    assemble(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << \
         /Helv 5 0 R /Tim 6 0 R /Cou 7 0 R >> >> >>"
            .into(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>".into(),
    ])
}

#[test]
#[ignore = "long inline-font regression; run by hand"]
fn closing_one_document_while_another_draws_inline_fonts() {
    open_draw_close_on_many_threads(inline_font_pdf());
}

#[test]
#[ignore = "long numbered-font control; run by hand"]
fn closing_one_document_while_another_draws_numbered_fonts() {
    open_draw_close_on_many_threads(numbered_font_pdf());
}

fn open_draw_close_on_many_threads(bytes: Vec<u8>) {
    let seconds = std::env::var("STORE_RACE_SECONDS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(60);
    let threads = std::env::var("STORE_RACE_THREADS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(8);
    run_open_draw_close(bytes, Some(seconds), threads);
}

#[test]
fn short_inline_font_open_draw_close() {
    run_open_draw_close(inline_font_pdf(), None, 2);
}

fn run_open_draw_close(bytes: Vec<u8>, seconds: Option<u64>, threads: usize) {
    let bytes = Arc::new(bytes);
    let stop = Arc::new(AtomicBool::new(false));
    let rounds = Arc::new(AtomicUsize::new(0));
    let workers: Vec<_> = (0..threads)
        .map(|_| {
            let (bytes, stop, rounds) = (bytes.clone(), stop.clone(), rounds.clone());
            std::thread::spawn(move || {
                for _ in 0..if seconds.is_some() { usize::MAX } else { 64 } {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let document = PdfDocument::from_bytes(&bytes).unwrap();
                    let page = document.load_page(0).unwrap();
                    let list = page.to_display_list(true).unwrap();
                    drop(list);
                    drop(page);
                    drop(document);
                    rounds.fetch_add(1, Ordering::Relaxed);
                }
            })
        })
        .collect();
    if let Some(seconds) = seconds {
        std::thread::sleep(Duration::from_secs(seconds));
        stop.store(true, Ordering::Relaxed);
    }
    for worker in workers {
        worker.join().unwrap();
    }
    let rounds = rounds.load(Ordering::Relaxed);
    assert!(rounds > 0);
    if seconds.is_none() {
        assert_eq!(rounds, 64 * threads);
    }
    eprintln!("{rounds} open-draw-close rounds without a crash");
}

/// The inline-font page with a wrong cross-reference offset, so MuPDF must
/// repair it on opening and can then only save it whole.
fn damaged_inline_font_pdf() -> Vec<u8> {
    let bytes = inline_font_pdf();
    let text = String::from_utf8(bytes).unwrap();
    let at = text.rfind("startxref\n").unwrap() + "startxref\n".len();
    let end = at + text[at..].find('\n').unwrap();
    format!("{}9{}", &text[..at], &text[end..]).into_bytes()
}

/// Wish 160: one document is edited and saved, as Cove does for a typed
/// grade, while other threads open, draw and close identical copies that
/// share its inline fonts in MuPDF's cache.
#[test]
#[ignore = "long edit-and-save regression; run by hand"]
fn editing_and_saving_one_copy_while_others_draw_inline_fonts() {
    let seconds = std::env::var("STORE_RACE_SECONDS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(60);
    let threads = std::env::var("STORE_RACE_THREADS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(6);
    run_edit_save_while_drawing(Some(seconds), threads);
}

#[test]
fn short_inline_font_edit_save_while_drawing() {
    run_edit_save_while_drawing(None, 2);
}

const AREA: PixelRect = PixelRect {
    x: 0,
    y: 0,
    width: 306,
    height: 396,
};

fn draw(document: &dyn Document) {
    let display = document.display(0).unwrap();
    display.render(0.5, AREA).unwrap();
}

fn run_edit_save_while_drawing(seconds: Option<u64>, readers: usize) {
    let normal = Arc::new(inline_font_pdf());
    let damaged = damaged_inline_font_pdf();
    assert!(MupdfEngine.open_bytes(&damaged).unwrap().was_repaired());
    let stop = Arc::new(AtomicBool::new(false));
    let draws = Arc::new(AtomicUsize::new(0));
    let workers: Vec<_> = (0..readers)
        .map(|_| {
            let (bytes, stop, draws) = (normal.clone(), stop.clone(), draws.clone());
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let document = MupdfEngine.open_bytes(&bytes).unwrap();
                    draw(document.as_ref());
                    drop(document);
                    draws.fetch_add(1, Ordering::Relaxed);
                }
            })
        })
        .collect();

    let deadline = seconds.map(|s| Instant::now() + Duration::from_secs(s));
    let mut edits = 0usize;
    let mut repaired_edits = 0usize;
    while deadline.map_or(edits < 64, |end| Instant::now() < end) {
        // Every third round starts from the damaged copy: opening repairs
        // it, and its ordinary save is then a whole-file rewrite.
        let repair = edits % 3 == 2;
        let mut document = MupdfEngine
            .open_bytes(if repair { &damaged } else { &normal })
            .unwrap();
        draw(document.as_ref());
        let mut note = Annotation::new(new_id(), Kind::FreeText, Rect::new(72., 130., 270., 165.));
        note.contents = format!("Grade {edits}");
        document.add_annotation(0, &note, None).unwrap();
        draw(document.as_ref());
        let saved = document.save().unwrap();
        draw(document.as_ref());
        let full = document.export(&Default::default()).unwrap();
        draw(document.as_ref());
        for (kind, output) in [("save", saved), ("full export", full)] {
            let reopened = MupdfEngine.open_bytes(&output).unwrap();
            let found = reopened.annotations(0).unwrap();
            assert!(
                found
                    .iter()
                    .any(|n| n.id == note.id && n.contents == note.contents),
                "round {edits} (repaired: {repair}): the {kind} lost {:?}; it holds {:?}",
                note.contents,
                found
                    .iter()
                    .map(|n| (&n.id, &n.contents))
                    .collect::<Vec<_>>()
            );
            draw(reopened.as_ref());
        }
        drop(document);
        edits += 1;
        repaired_edits += usize::from(repair);
    }
    stop.store(true, Ordering::Relaxed);
    for worker in workers {
        worker.join().unwrap();
    }
    let draws = draws.load(Ordering::Relaxed);
    assert!(edits > 0 && draws > 0);
    eprintln!(
        "{edits} edit-save-export rounds ({repaired_edits} from a repaired copy) \
         beside {draws} open-draw-close rounds on {readers} threads without a crash"
    );
}
