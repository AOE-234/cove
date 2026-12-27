use super::*;

#[test]
fn assistant_marks_the_numbered_place_when_an_earlier_one_wraps() {
    use prev_pdf::annotation::Kind;
    use prev_pdf::engine::Engine;
    for (occurrence, tops) in [
        (Some(1), Some(vec![92, 116])),
        (Some(2), Some(vec![292])),
        (Some(3), None),
        (None, Some(vec![92, 116, 292])),
    ] {
        let mut app = App::open_pdf("essay.pdf", |path| {
            let words = "BT /F1 20 Tf 72 684 Td (Final) Tj 0 -24 Td (grade) Tj \
                         0 -176 Td (Final grade) Tj ET";
            let objects = [
                b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
                b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
                b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> >> >>"
                    .to_vec(),
                prev_test_kit::fixture::stream_object("", words.as_bytes()),
                b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
            ];
            let bytes = prev_test_kit::PdfBuilder::V1_7.assemble(&objects);
            std::fs::write(path, bytes).unwrap();
        });
        let doc = app.doc().0;
        let mut wanted = serde_json::json!({"doc": doc, "page": 1, "text": "final grade"});
        if let Some(nth) = occurrence {
            wanted["occurrence"] = nth.into();
        }
        let (task, answer) = ask(&mut app, "highlight", wanted);
        app.load(task);
        let answer = answer.recv_timeout(std::time::Duration::from_secs(5));
        let Some(tops) = tops else {
            let told = answer.unwrap().unwrap_err().message;
            assert!(told.contains("appears 2 times"), "{told}");
            continue;
        };
        let places = if occurrence.is_some() { 1 } else { 2 };
        let told = answer.unwrap().unwrap().to_string();
        assert!(told.contains(&format!("places\\\":{places}")), "{told}");
        let reopened = app.saved_and_reopened();
        let marks = prev_pdf::mupdf_engine::MupdfEngine
            .open(reopened.pdf().path())
            .unwrap()
            .annotations(0)
            .unwrap();
        let [mark] = marks.as_slice() else {
            panic!("one highlight")
        };
        let Kind::Markup { quads, .. } = &mark.kind else {
            panic!("a highlight")
        };
        let found: Vec<f32> = quads.iter().map(|quad| quad.bounds().y0).collect();
        assert_eq!(found.len(), tops.len(), "{occurrence:?}: {found:?}");
        for (found, top) in found.iter().zip(tops) {
            assert!((found - top as f32).abs() < 12., "{occurrence:?}: {found}");
        }
    }
}
