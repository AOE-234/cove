use std::ops::Range;

use crate::common::{assemble_pdf, stream_object};
use crate::harness::{open_doc, render_page, render_pixel};
use cove_pdf_kernels::test_rng::Rng;

const WHITE: [u8; 3] = [255, 255, 255];
const RED: [u8; 3] = [255, 0, 0];

fn page(resources: &str, content: &str, more: Vec<Vec<u8>>) -> Vec<u8> {
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [5 0 R 6 0 R] /D << /OFF [6 0 R] >> >> >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << {resources} >> >>").into_bytes(),
        stream_object("", content.as_bytes()),
    ];
    objects.extend(more);
    assemble_pdf(&objects)
}

fn colors<const N: usize>(pdf: &[u8], points: [(i32, i32); N]) -> [[u8; 3]; N] {
    let (_dir, document) = open_doc(pdf);
    let display = document.display(0).unwrap();
    points.map(|(x, y)| {
        let [r, g, b, _] = render_pixel(&*display, x, y);
        [r, g, b]
    })
}

#[test]
fn a_list_of_blend_modes_uses_the_first_one_it_knows() {
    let content = "1 1 0 rg 0 0 100 100 re f /B gs 0 1 1 rg 0 0 100 100 re f";
    for (modes, expected) in [
        ("[/Multiply /Screen]", [0, 255, 0]),
        ("[/FromTheFuture /Multiply]", [0, 255, 0]),
        ("[/Compatible /Multiply]", [0, 255, 255]),
        ("[/FromTheFuture]", [0, 255, 255]),
    ] {
        let resources = format!("/ExtGState << /B << /BM {modes} >> >>");
        let pdf = page(&resources, content, vec![]);
        assert_eq!(colors(&pdf, [(50, 50)]), [expected], "{modes}");
    }
}

#[test]
fn content_follows_the_rules_for_its_layers() {
    for (rule, visible) in [
        ("/OCGs [5 0 R 6 0 R]", true),
        ("/OCGs [5 0 R 6 0 R] /P /AnyOn", true),
        ("/OCGs [5 0 R 6 0 R] /P /AllOn", false),
        ("/OCGs [5 0 R 6 0 R] /P /AnyOff", true),
        ("/OCGs [5 0 R 6 0 R] /P /AllOff", false),
        ("/OCGs 5 0 R /P /AllOn", true),
        ("/OCGs 6 0 R /P /AllOff", true),
        ("/OCGs [] /P /AllOn", true),
        ("/OCGs [null 5 0 R] /P /AllOn", true),
        ("/VE [/Not 6 0 R]", true),
        ("/VE [/And 5 0 R [/Not 5 0 R]]", false),
        ("/VE [/Or 6 0 R [/And 5 0 R [/Not 6 0 R]]]", true),
        ("/VE [/Not 5 0 R] /OCGs 5 0 R", false),
    ] {
        let pdf = page(
            "/Properties << /M 7 0 R >>",
            "/OC /M BDC 1 0 0 rg 0 0 100 100 re f EMC",
            vec![
                b"<< /Type /OCG /Name (On) >>".to_vec(),
                b"<< /Type /OCG /Name (Off) >>".to_vec(),
                format!("<< /Type /OCMD {rule} >>").into_bytes(),
            ],
        );
        let expected = if visible { RED } else { WHITE };
        assert_eq!(colors(&pdf, [(50, 50)]), [expected], "{rule}");
    }
}

#[test]
fn a_round_ended_line_that_closes_where_it_starts_is_a_dot() {
    let dots = "1 0 0 RG 20 w 1 J 30 50 m h S 2 J 70 50 m h S 0 J 50 20 m h S";
    assert_eq!(
        colors(&page("", dots, vec![]), [(30, 50), (70, 50), (50, 80)]),
        [RED, WHITE, WHITE]
    );
}

#[test]
fn every_way_of_packing_a_jbig2_scan_gives_the_same_page() {
    let drawn = |data: &[u8]| {
        let picture = "/Type /XObject /Subtype /Image /Width 399 /Height 400 /ColorSpace /DeviceGray \
/BitsPerComponent 1 /Filter /JBIG2Decode";
        let pdf = page(
            "/XObject << /I 5 0 R >>",
            "100 0 0 100 0 0 cm /I Do",
            vec![stream_object(picture, data)],
        );
        let document = mupdf::pdf::PdfDocument::from_bytes(&pdf).unwrap();
        let scale = mupdf::Matrix::new_scale(4., 4.);
        let page = document.load_page(0).unwrap();
        page.to_pixmap(&scale).unwrap().samples().to_vec()
    };
    macro_rules! file {
        ($name:literal) => {
            (
                $name,
                &include_bytes!(concat!("../common/jbig2/", $name, ".jb2"))[..],
            )
        };
    }
    let expected = drawn(file!("base").1);
    assert!(expected.contains(&0) && expected.contains(&255));
    for (name, data) in [
        file!("halftone-refine"),
        file!("refine-page-subrect"),
        file!("refine-refine"),
        file!("refine-template1-tpgron"),
        file!("symbol-context-reuse-refagg"),
        file!("symbol-manyrefs"),
        file!("symbol-symhuffrefineseveral"),
        file!("symbol-textrefine-customat"),
        file!("symbol-texthuffrefinecustomdims"),
    ] {
        assert!(drawn(data) == expected, "{name}");
    }
}

#[test]
fn a_pattern_in_letters_and_stencils_is_as_see_through_as_asked() {
    let pattern = stream_object(
        "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 9 9] /XStep 9 /YStep 9 /Resources << >>",
        b"1 0 0 rg 0 0 9 9 re f",
    );
    let resources = "/Font << /F << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> \
/Pattern << /P 5 0 R >> /ExtGState << /G << /ca 0.5 /CA 0.5 >> >>";
    for (what, content) in [
        ("filled letter", "BT /F 200 Tf (I) Tj ET"),
        ("letter's outline", "BT 1 Tr 30 w /F 200 Tf (I) Tj ET"),
        (
            "stencil",
            "60 0 0 100 0 0 cm BI /W 1 /H 1 /IM true ID \0 EI",
        ),
    ] {
        let content = format!("/G gs /Pattern cs /P scn /Pattern CS /P SCN {content}");
        let [inside, beside] = colors(
            &page(resources, &content, vec![pattern.clone()]),
            [(28, 50), (80, 50)],
        );
        assert_eq!((inside[0], beside), (255, WHITE), "{what}");
        assert!((126..=129).contains(&inside[1]), "{what}: {inside:?}");
    }
}

#[test]
fn two_palettes_made_of_the_same_colors_stay_apart() {
    let resources =
        "/ColorSpace << /A [/Indexed 5 0 R 0 <FF0000>] /B [/Indexed 5 0 R 0 <0000FF>] >>";
    let content = "/A cs 0 sc 0 0 50 100 re f /B cs 0 sc 50 0 50 100 re f";
    let pdf = page(resources, content, vec![b"/DeviceRGB".to_vec()]);
    assert_eq!(colors(&pdf, [(25, 50), (75, 50)]), [RED, [0, 0, 255]]);
}

#[test]
fn a_fax_that_does_not_say_its_depth_is_black_and_white() {
    let fax = stream_object(
        "/Type /XObject /Subtype /Image /Width 8 /Height 8 /ColorSpace /DeviceGray \
/Filter [/CCITTFaxDecode] /DecodeParms [<< /K -1 /Columns 8 /Rows 8 >>]",
        &[0x36, 0xff, 0xff, 0x00, 0x10, 0x01],
    );
    let pdf = page(
        "/XObject << /I 5 0 R >>",
        "100 0 0 100 0 0 cm /I Do",
        vec![fax],
    );
    let black = [0, 0, 0];
    assert_eq!(
        colors(&pdf, [(20, 10), (80, 10), (20, 90), (80, 90)]),
        [WHITE, black, WHITE, black]
    );
}

#[test]
fn the_last_of_very_many_entries_is_found() {
    let many: String = (0..120).map(|i| format!("/A{i:03} 0 ")).collect();
    let pdf = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!("<< /MediaBox [0 0 100 40] /Parent 2 0 R {many} /Rotate 90 >>").into_bytes(),
    ]);
    let (_dir, document) = open_doc(&pdf);
    let size = document.page_size(0).unwrap();
    assert_eq!((size.width, size.height), (40.0, 100.0));
}

#[test]
fn a_repaired_file_shows_the_newest_of_each_object() {
    let mut pdf = b"%PDF-1.7\n".to_vec();
    for (number, body) in [
        (1, b"<< /Type /Catalog /Pages 2 0 R >>".to_vec()),
        (2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec()),
        (
            3,
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R >>".to_vec(),
        ),
        (
            4,
            b"<< /Length 5 0 R >>\nstream\n0 0 1 rg 0 0 100 100 re f\nendstream".to_vec(),
        ),
        (5, b"25".to_vec()),
        (
            4,
            stream_object(
                "/Filter /ASCIIHexDecode",
                b"3120302030207267203020302031303020313030207265206620>",
            ),
        ),
    ] {
        pdf.extend(format!("{number} 0 obj\n").bytes());
        pdf.extend(body);
        pdf.extend(b"\nendobj\n");
    }
    pdf.extend(b"trailer\n<< /Root 1 0 R >>\n");
    assert_eq!(colors(&pdf, [(50, 50)]), [RED]);
}

#[test]
fn calculator_booleans_choose_the_right_color() {
    for (value, expected) in [("true", RED), ("false", [0, 255, 0])] {
        let program = format!("{{ pop {value} {{ 1 0 0 }} {{ 0 1 0 }} ifelse }}");
        let pdf = page(
            "/Shading << /S << /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 100 0] /Function 5 0 R >> >>",
            "/S sh",
            vec![stream_object(
                "/FunctionType 4 /Domain [0 1] /Range [0 1 0 1 0 1]",
                program.as_bytes(),
            )],
        );
        assert_eq!(colors(&pdf, [(50, 50)]), [expected]);
    }
}

#[test]
fn a_drawn_letter_inherits_the_same_gradient_as_a_rectangle() {
    let pdf = page(
        "/Font << /F 5 0 R >> /Pattern << /P << /Type /Pattern /PatternType 2 /Shading 7 0 R >> >>",
        "q q q q q q /Pattern cs /P scn 0 0 100 50 re f BT /F 100 Tf 0 50 Td (a) Tj ET Q Q Q Q Q Q",
        vec![
            b"<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1 1] /FontMatrix [1 0 0 1 0 0] \
              /FirstChar 97 /LastChar 97 /Widths [1] /Encoding << /Differences [97 /a] >> \
              /CharProcs << /a 6 0 R >> /Resources << >> >>"
                .to_vec(),
            stream_object("", b"1 0 d0 0 0 1 0.5 re f"),
            b"<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 100 0] /Function << \
              /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> >>"
                .to_vec(),
        ],
    );
    let [left, right, a, b] = colors(&pdf, [(20, 75), (80, 75), (20, 25), (80, 25)]);
    assert!(left[0] > left[2] && right[2] > right[0]);
    assert_eq!([a, b], [left, right]);
}

/// A page of 200 x 200 that `data` fills as a gray picture.
fn picture_page(width: usize, height: usize, bits: usize, data: &[u8]) -> Vec<u8> {
    let entries = format!(
        "/Type /XObject /Subtype /Image /Width {width} /Height {height} \
/ColorSpace /DeviceGray /BitsPerComponent {bits}"
    );
    page(
        "/XObject << /Picture 5 0 R >>",
        "100 0 0 100 0 0 cm /Picture Do",
        vec![stream_object(&entries, data)],
    )
}

#[test]
fn a_tall_picture_of_one_bit_a_dot_looks_as_it_does_in_gray() {
    for (w, h) in [(1_usize, 9_000_usize), (3, 7_001), (9, 4_096), (40, 700)] {
        let row = w.div_ceil(8);
        // The last of these leaves out rows, and stops inside of one.
        for bytes in [h * row, h * row * 2 / 3] {
            let packed: Vec<u8> = (0..bytes).map(|i| (i * i % 251) as u8).collect();
            let gray: Vec<u8> = packed
                .chunks_exact(row)
                .flat_map(|row| (0..w).map(|x| (row[x / 8] >> (7 - x % 8) & 1) * 255))
                .collect();
            let [thin, thick] = [(1, packed), (8, gray)]
                .map(|(bits, data)| render_page(&picture_page(w, h, bits, &data), 200, 200));
            assert!(thin.iter().any(|c| c[0] != 255));
            assert!(thin == thick, "{w} x {h}, {bytes} bytes");
        }
    }
}

/// A picture enlarged or turned. `channels` are the bytes of each pixel that it takes.
fn enlarged(
    rgb: &[[u8; 3]],
    (w, h): (usize, usize),
    place: &str,
    channels: Range<usize>,
) -> Vec<[u8; 4]> {
    let space = if channels.len() == 3 { "RGB" } else { "Gray" };
    let entries = format!(
        "/Type /XObject /Subtype /Image /Width {w} /Height {h} \
/ColorSpace /Device{space} /BitsPerComponent 8 /Interpolate true"
    );
    let bytes: Vec<u8> = rgb
        .iter()
        .flat_map(|p| &p[channels.clone()])
        .copied()
        .collect();
    let content = format!("{place} cm /Picture Do");
    let picture = stream_object(&entries, &bytes);
    let pdf = page("/XObject << /Picture 5 0 R >>", &content, vec![picture]);
    render_page(&pdf, 100, 100)
}

/// Color pictures are enlarged several bytes at a time, gray ones byte by byte.
#[test]
fn each_channel_of_an_enlarged_picture_looks_as_it_does_by_itself() {
    let mut rng = Rng::new(9);
    for (w, h) in [(1, 1), (2, 3), (3, 2), (7, 5), (40, 30)] {
        let rgb: Vec<[u8; 3]> = (0..w * h)
            .map(|_| rng.next().to_le_bytes()[..3].try_into().unwrap())
            .collect();
        for place in [
            "87 0 0 70.3 6.4 10.7",
            "-130 0 0 -130 116 115",
            "50 37 -30 47 37 7",
            "0 77 57.5 0 13 13",
        ] {
            let all = enlarged(&rgb, (w, h), place, 0..3);
            assert!(all.iter().any(|c| *c != [255; 4]));
            for k in 0..3 {
                let one = enlarged(&rgb, (w, h), place, k..k + 1);
                let same = all.iter().zip(&one).all(|(all, one)| all[k] == one[0]);
                assert!(same, "channel {k} of {w} x {h}, {place}");
            }
        }
    }
}

#[test]
fn a_number_is_the_same_however_it_is_written() {
    let shown = |content: &str| render_page(&page("", content, vec![]), 100, 100);
    let plain =
        shown("0.5 0.25 0 rg 10.5 20.25 50 25 re f 1 0 0 1 -5 -7.5 cm 0 g 70 70 30.125 20 re f ");
    assert!(plain.contains(&[0, 0, 0, 255]) && plain.contains(&[128, 64, 0, 255]));
    for other in [
        "+.5 .25 +0 rg +10.5 20.2500 +50 +025. re f +1 .0 -.0 1. -5. -07.50 cm +.0 g 70 70 +30.125 20 re f ",
        ".5 .25 0 rg 10.50 20.25000000001 50 25 re f 1 0 0 1 -5 -7.5 cm 0 g 70 70 +0030.1250 20. re f",
    ] {
        assert!(shown(other) == plain, "{other}");
    }
    assert!(shown("+.5 .25 +0 rg +10.5 20.2500 +50 +026. re f ") != plain);
}
