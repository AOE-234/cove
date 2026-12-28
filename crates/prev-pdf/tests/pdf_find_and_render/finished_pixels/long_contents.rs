use super::*;

/// Contents from here on are read by a kernel instead of MuPDF.
const LONG: usize = 2 << 20;

fn noise(length: usize) -> Vec<u8> {
    let mut rng = Rng::new(7);
    let mut line = vec![b'%'];
    line.extend((0..length).map(|_| b' ' + rng.below(90) as u8));
    line.push(b'\n');
    line
}

/// The file has the page's contents twice, an old one and a new one, and its table is damaged.
#[test]
fn a_page_mended_while_it_is_read_looks_the_same_the_next_time() {
    let mut old = noise(3 << 20);
    old.extend(b"1 0 0 rg 0 0 30 30 re f");
    let packed = Image::deflate(&old).unwrap();
    assert!(packed.len() > LONG, "{}", packed.len());
    let mut first = b"<< /Filter /FlateDecode /Length 6 0 R >>\nstream\n".to_vec();
    first.extend_from_slice(&packed);
    first.extend(b"\nendstream");
    let mut again = b"<< >>\nendobj\n4 0 obj\n".to_vec();
    again.extend(stream_object("", b"0 1 0 rg 0 0 30 30 re f"));
    let mut pdf = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 30 30] /Contents 4 0 R >>".to_vec(),
        first,
        again,
        packed.len().to_string().into_bytes(),
    ]);
    let table = pdf.windows(6).rposition(|w| w == b"xref\n0").unwrap();
    // The entry of object 6: behind a line of 9 bytes and six of 20.
    pdf[table + 9 + 6 * 20 - 1..][..10].copy_from_slice(b"0000000011");
    let doc = PdfDocument::from_static(pdf.leak()).unwrap();
    let page = doc.load_page(0).unwrap();
    let first = drawn(&page);
    assert!(first == drawn(&page), "{:?}", &first[..3]);
    assert_eq!(first[..3], [0, 255, 0]);
}

/// Unlike [`one_page`], with contents of any length, which small squares fill up.
fn long_page(marks: &str) -> PdfDocument {
    let mut content = marks.to_owned();
    for i in 0.. {
        if content.len() > LONG + 1000 {
            break;
        }
        let _ = writeln!(
            content,
            "0.2 0.4 0.8 rg {} {} 3 3 re f",
            i % 75 * 4,
            i / 75 % 5 * 4
        );
    }
    one_page(300, "", "", content.as_bytes())
}

#[test]
fn a_clip_that_leaves_the_page_does_not_empty_it() {
    for clip in [
        "150 280 m 290 -40 l 10 -40 l",
        "150 340 m 290 20 l 10 20 l",
        "150 340 m 290 -40 l 10 -40 l",
    ] {
        let doc = long_page(&format!(
            "q {clip} h W n 1 0.8 0.3 rg 0 0 300 300 re f 0.7 0.1 0.1 rg 100 40 100 90 re f Q\n"
        ));
        let off = apart(&doc, 0..300);
        assert!(off < 1.0, "{clip}: {off}");
    }
}

fn ascii85(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for group in bytes.chunks(4) {
        let mut four = [0; 4];
        four[..group.len()].copy_from_slice(group);
        let n = u32::from_be_bytes(four);
        let digits =
            [85 * 85 * 85 * 85, 85 * 85 * 85, 85 * 85, 85, 1].map(|d| (n / d % 85) as u8 + b'!');
        out.extend_from_slice(&digits[..=group.len()]);
    }
    out.extend(b"~>");
    out
}

fn hex(bytes: &[u8]) -> Vec<u8> {
    let digits = b"0123456789abcdef";
    let pairs = bytes
        .iter()
        .flat_map(|b| [digits[usize::from(b >> 4)], digits[usize::from(b & 15)]]);
    pairs.chain(*b">").collect()
}

/// `MuPDF` draws these lines much too dark, so a page it reads would not be the same.
#[test]
fn long_contents_look_the_same_whatever_their_filters() {
    let mut plain = noise(3 << 20);
    for i in 0..600 {
        let _ = std::io::Write::write_fmt(
            &mut plain,
            format_args!("0.02 w 0 {0} m 300 {0} l S\n", f64::from(i) * 0.5),
        );
    }
    let flate = Image::deflate(&plain).unwrap();
    assert!(flate.len() > LONG, "{}", flate.len());
    let same = drawn(
        &one_page(300, "", "/Filter /FlateDecode", &flate)
            .load_page(0)
            .unwrap(),
    );
    for (dict, bytes) in [
        ("", plain.clone()),
        ("/Filter [/FlateDecode]", flate.clone()),
        ("/Filter [/ASCII85Decode /FlateDecode]", ascii85(&flate)),
        ("/Filter [/AHx /Fl]", hex(&flate)),
        ("/Filter /ASCIIHexDecode", hex(&plain)),
        (
            "/Filter [/ASCII85Decode /FlateDecode] /DecodeParms [null << /Predictor 1 >>]",
            ascii85(&flate),
        ),
        (
            "/Filter [/ASCIIHexDecode /ASCII85Decode /FlateDecode]",
            hex(&ascii85(&flate)),
        ),
    ] {
        let doc = one_page(300, "", dict, &bytes);
        assert!(drawn(&doc.load_page(0).unwrap()) == same, "{dict}");
    }
}

/// Each part is on rows of its own, so that what one lacks cannot hide in the others.
#[test]
fn long_contents_show_thin_marks_as_dark_as_mupdf() {
    let rows = |mark: &dyn Fn(f64) -> String| -> String {
        (3..30).map(|i| mark(f64::from(i) * 10.0)).collect()
    };
    let again = |mark: &str, times: usize| mark.repeat(times);
    for (name, marks) in [
        (
            "there and back",
            rows(&|y| format!("20 {y} m 280 {} l h S\n", y + y % 40.0 / 10.0)),
        ),
        (
            "one path",
            rows(&|y| again(&format!("20 {y} m 280 {y} l "), 8) + "S\n"),
        ),
        (
            "partly the same",
            rows(&|y| format!("20 {y} m 200 {y} l 280 {y} m 90 {y} l 100 {y} m 250 {y} l S\n")),
        ),
        (
            "bars beside each other",
            rows(&|y| format!("20 {y} 80 5 re 100 {y} 80 5 re 180 {y} 80 5 re S\n")),
        ),
        (
            "thin bars",
            rows(&|y| again(&format!("20 {} 260 0.06 re f\n", y + 0.47), 8)),
        ),
        (
            "leaning bars",
            rows(&|y| {
                again(
                    &format!(
                        "20 {y} m 280 {} l 280 {} l 20 {} l h f\n",
                        y + 4.0,
                        y + 4.1,
                        y + 0.1
                    ),
                    2,
                )
            }),
        ),
        (
            "painted again",
            rows(&|y| again(&format!("20 {y} m 280 {y} l S\n"), 4)),
        ),
    ] {
        let off = apart(&long_page(&format!("0.4 w {marks}")), 0..270);
        assert!(off < 2.0, "{name}: {off}");
    }
}

#[test]
fn a_line_that_ends_far_away_is_only_a_line() {
    let far = "999999999";
    let doc = long_page(&format!(
        "{far} 0 0 {far} 0 0 cm 0.0000000004 w 0 0 m {far} {far} l S {far} -{far} m -{far} {far} l S {far} {far} m 0 0 l h S 0 0 m 0 {far} {far} 0 {far} {far} c S\n"
    ));
    let off = apart(&doc, 0..270);
    assert!(off < 1.0, "{off}");
}
