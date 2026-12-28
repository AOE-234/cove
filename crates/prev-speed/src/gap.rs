#![allow(
    clippy::disallowed_methods,
    reason = "Temporary benchmark fixtures only"
)]
use super::*;
use prev::pdf::export::{Format, write_images};
use prev::pdf::viewer::{PdfMessage, PdfViewer};
use prev_pdf::geometry::Rect;
use prev_pdf::text::{TextChar, TextLayout, TextLine};
use prev_store::atomic::ExportTarget;

pub fn run(dir: &Path) {
    let out = dir.join(format!("exports-{}", std::process::id()));
    std::fs::create_dir(&out).unwrap();
    let tagged = out.join("tagged.pdf");
    std::fs::write(&tagged, textbook(800, 20)).unwrap();
    let (handle, _) = open(&tagged);
    for _ in 0..2 {
        let now = Instant::now();
        flatten(block_on(handle.export(
            Default::default(),
            Box::new(|bytes| {
                assert!(bytes.starts_with(b"%PDF"));
                Ok(())
            }),
        )))
        .unwrap();
        println!("tagged {:.4}", ms(now.elapsed()));
    }
    let (handle, info) = open(&dir.join("packet-300.pdf"));
    let mut viewer = PdfViewer::new(handle.clone(), info, RenderPool::new(2));
    let line =
        "the protein in the membrane brings the cell energy through transport and respiration";
    let text = TextLayout {
        lines: (0..65)
            .map(|i| {
                let y = i as f32 * 10.;
                let chars = line
                    .chars()
                    .enumerate()
                    .map(|(x, character)| {
                        let x = x as f32 * 6.;
                        TextChar {
                            character,
                            quad: Rect::new(x, y, x + 6., y + 9.).into(),
                        }
                    })
                    .collect();
                TextLine {
                    bounds: Rect::new(0., y, 504., y + 9.),
                    chars,
                }
            })
            .collect(),
    };
    for page in 0..300 {
        viewer.ocr_pages.insert(page);
        viewer.texts.insert(page, Arc::new(text.clone()));
    }
    for query in ["warmup", "the", "protein", "xylophone"] {
        let _ = viewer.update(PdfMessage::SearchChanged(String::new()));
        let now = Instant::now();
        let task = viewer.update(PdfMessage::SearchChanged(query.into()));
        let elapsed = ms(now.elapsed());
        let mut events = iced_runtime::task::into_stream(task).unwrap();
        while let Some(action) = block_on(events.next()) {
            if let iced_runtime::Action::Output(message) = action {
                let _ = viewer.update(message);
            }
        }
        let hits = viewer
            .search
            .matches
            .iter()
            .filter(|(_, hit)| hit.from_ocr)
            .count();
        assert_eq!(
            hits,
            match query {
                "the" => 58500,
                "protein" => 19500,
                _ => 0,
            }
        );
        println!("ocr-{query} {elapsed:.5} hits {hits}");
    }
    for (name, file) in [("typed", "packet-300.pdf"), ("scans", "scans-20.pdf")] {
        let (handle, _) = open(&dir.join(file));
        let pages: Vec<_> = (0..16)
            .map(|page| flatten(block_on(handle.display(page))).unwrap())
            .collect();
        for n in [1, 16] {
            for format in [Format::Png, Format::Jpeg, Format::WebP, Format::Tiff] {
                if n == 1 && format != Format::Tiff {
                    continue;
                }
                let target =
                    ExportTarget::capture(out.join(format!("{name}-{n}.{}", format.extension())));
                let now = Instant::now();
                let written = write_images(&target, &pages[..n], format, 200., 90).unwrap();
                println!("{name}-{n}-{format:?} {:.3}", ms(now.elapsed()));
                assert!(
                    written
                        .iter()
                        .all(|path| path.metadata().unwrap().len() > 0)
                );
            }
        }
    }
    find_bench::markdown_find_probe(dir, 5, 80);
}

fn textbook(pages: usize, extra: usize) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets: Vec<usize> = vec![0];
    let per = 2 + extra;
    let first_page = 5;
    let page_obj = |p: usize| first_page + p * per;
    let mut put = |body: String| {
        offsets.push(out.len());
        let id = offsets.len() - 1;
        out.extend_from_slice(format!("{id} 0 obj\n{body}\nendobj\n").as_bytes());
    };
    put(
        "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 4 0 R /MarkInfo << /Marked true >> >>"
            .into(),
    );
    let kids: String = (0..pages)
        .map(|p| format!("{} 0 R ", page_obj(p)))
        .collect();
    put(format!("<< /Type /Pages /Kids [{kids}] /Count {pages} >>"));
    put("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into());
    let tree: String = (0..pages)
        .map(|p| {
            (0..extra)
                .map(move |e| format!("{} 0 R ", page_obj(p) + 2 + e))
                .collect::<String>()
        })
        .collect();
    put(format!("<< /Type /StructTreeRoot /K [{tree}] >>"));
    for p in 0..pages {
        put(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R  >>",
            page_obj(p) + 1
        ));
        let mut s = String::from("BT /F1 11 Tf 72 720 Td 14 TL\n");
        for l in 0..45 {
            s.push_str(&format!("(Page {p} line {l}: the kidney filters plasma and returns most of it to the blood.) Tj T*\n"));
        }
        s.push_str("ET");
        put(format!("<< /Length {} >>\nstream\n{s}\nendstream", s.len()));
        for e in 0..extra {
            put(format!(
                "<< /Type /StructElem /S /P /P 4 0 R /Pg {} 0 R /K {e} /ID (p{p}e{e}) >>",
                page_obj(p)
            ));
        }
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len()).as_bytes());
    for o in &offsets[1..] {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            offsets.len()
        )
        .as_bytes(),
    );
    out
}
