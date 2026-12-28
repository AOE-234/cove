use super::*;

/// A page with one form, `marks`, that may use the objects from 7 on. It holds 80 groups as well, so that `MuPDF` alone
/// would be slow and a kernel draws it.
fn form_of(marks: &str, resources: &str, others: &[Vec<u8>]) -> PdfDocument {
    let mut form = marks.to_owned();
    for i in 0..80 {
        let _ = writeln!(
            form,
            "q 1 0 0 1 {} {} cm /Group Do Q",
            i % 40 * 6,
            i / 40 * 6
        );
    }
    let sized = |side: usize, more: &str| {
        format!("/Type /XObject /Subtype /Form /BBox [0 0 {side} {side}] {more}")
    };
    let group = "/Group << /S /Transparency /I true >>";
    let own = format!("/Resources << /XObject << /Group 6 0 R /Lines 7 0 R >> {resources} >>");
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents 4 0 R /Resources << /XObject << /Fm 5 0 R >> >> >>".to_vec(),
        stream_object("", b"/Fm Do"),
        stream_object(&sized(300, &own), form.as_bytes()),
        stream_object(&sized(5, group), b"0.9 0.5 0.1 rg 0 0 4 4 re f"),
    ];
    objects.extend_from_slice(others);
    PdfDocument::from_static(assemble_pdf(&objects).leak()).unwrap()
}

fn lines(dash: &str) -> Vec<u8> {
    let mut lines = format!("0.8 0.1 0.2 RG 6 w {dash} 0 d\n");
    for y in (5..250).step_by(10) {
        let _ = writeln!(lines, "0 {y} m 250 {y} l S");
    }
    stream_object(
        "/Type /XObject /Subtype /Form /BBox [0 0 250 250]",
        lines.as_bytes(),
    )
}

fn cell(side: usize, marks: &str, resources: &str) -> Vec<u8> {
    let dict = format!(
        "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 {side} {side}] /XStep {side} /YStep {side} /Resources << {resources} >>"
    );
    stream_object(&dict, marks.as_bytes())
}

#[test]
fn a_form_shows_its_dashes_at_every_size() {
    for sizes in [[0.001, 1.0], [1.0, 0.001], [0.5, 1.0]] {
        let [a, b] = sizes.map(|s| format!("q {s} 0 0 {s} 20 30 cm /Lines Do Q\n"));
        let doc = form_of(&(a + &b), "", &[lines("[8 6]")]);
        let off = apart(&doc, 0..300);
        assert!(off < 1.0, "{sizes:?}: {off}");
    }
}

/// `MuPDF` draws the first. The second is too deep for it, and exact, which `MuPDF`'s cells are not.
#[test]
fn a_pattern_in_a_pattern_keeps_its_dashes() {
    let dashes = cell(25, "0.1 0.2 0.6 RG 4 w [6 6] 0 d 0 12 m 25 12 l S", "");
    let around = |side: usize, object: usize| {
        let marks = format!(
            "0.95 0.9 0.8 rg 0 0 {side} {side} re f /Pattern cs /In scn 5 5 {0} {0} re f",
            side - 10
        );
        cell(side, &marks, &format!("/Pattern << /In {object} 0 R >>"))
    };
    for (cells, limit) in [
        (vec![around(100, 9), dashes.clone()], 1.0),
        (vec![around(150, 9), around(75, 10), dashes], 4.0),
    ] {
        let mut objects = vec![lines("[2 1.5]")];
        objects.extend_from_slice(&cells);
        let page = "/Pattern cs /Out scn 0 0 300 300 re f\n";
        let off = apart(
            &form_of(page, "/Pattern << /Out 8 0 R >>", &objects),
            0..300,
        );
        assert!(off < limit, "{} cells: {off}", cells.len());
    }
}

#[test]
fn a_mask_keeps_its_dashes() {
    let doc = form_of(
        "q /Masked gs 0.1 0.3 0.7 rg 0 0 300 300 re f Q\n",
        "/ExtGState << /Masked << /SMask << /S /Alpha /G 8 0 R >> >> >>",
        &[
            lines("[2 1.5]"),
            stream_object(
                "/Type /XObject /Subtype /Form /BBox [0 0 300 300] /Group << /S /Transparency /I true >>",
                b"6 w [9 5] 0 d 20 60 m 280 60 l 20 150 m 280 150 l 20 200 m 280 260 l S",
            ),
        ],
    );
    let off = apart(&doc, 0..300);
    assert!(off < 1.0, "{off}");
}
