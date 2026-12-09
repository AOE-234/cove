//! A document closing on one thread while another thread draws a
//! page whose font is written inline (not as its own numbered object).
//!
//! MuPDF keeps one font cache for the whole program. An inline font is looked
//! up by comparing it with every cached inline font, and that comparison reads
//! the cached font's own document. `pdf_drop_document` frees a document's
//! object table before it takes that document's fonts out of the cache, so a
//! lookup in that gap reads freed memory. Run by hand:
//! `cargo test -p prev-pdf --test store_race -- --ignored --nocapture`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use mupdf::pdf::PdfDocument;

fn assemble(objects: &[String]) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes());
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

/// One page whose text uses fonts written inline, like the markup save
/// tests' `marked.pdf`.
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
#[ignore = "stress probe; crashes the test program until MuPDF is fixed; run by hand"]
fn closing_one_document_while_another_draws_inline_fonts() {
    open_draw_close_on_many_threads(inline_font_pdf());
}

#[test]
#[ignore = "stress probe (control); run by hand"]
fn closing_one_document_while_another_draws_numbered_fonts() {
    open_draw_close_on_many_threads(numbered_font_pdf());
}

fn open_draw_close_on_many_threads(bytes: Vec<u8>) {
    let bytes = Arc::new(bytes);
    let seconds = std::env::var("STORE_RACE_SECONDS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(60);
    let threads = std::env::var("STORE_RACE_THREADS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(8);
    let stop = Arc::new(AtomicBool::new(false));
    let rounds = Arc::new(AtomicUsize::new(0));
    let workers: Vec<_> = (0..threads)
        .map(|_| {
            let (bytes, stop, rounds) = (bytes.clone(), stop.clone(), rounds.clone());
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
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
    let deadline = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
    }
    stop.store(true, Ordering::Relaxed);
    for worker in workers {
        worker.join().unwrap();
    }
    eprintln!("{} open-draw-close rounds without a crash", rounds.load(Ordering::Relaxed));
}
