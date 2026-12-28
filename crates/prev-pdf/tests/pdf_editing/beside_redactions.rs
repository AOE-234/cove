use crate::covered_marks::redact;
use crate::harness::{open_handle, page_text, save_handle};
use crate::redaction_leftovers::{PAGE, document, form, one_page, picture, redacted, stream};
use prev_pdf::engine::{Engine, PageDisplay};
use prev_pdf::geometry::{PixelRect, Rect};
use prev_pdf::mupdf_engine::MupdfEngine;
use std::sync::Arc;

pub(crate) fn rewritten(bytes: &[u8], areas: &[Rect]) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "once.pdf", bytes);
    for area in areas {
        redact(&handle, 0, *area);
    }
    save_handle(&handle, &path);
    std::fs::read(&path).unwrap()
}

fn dots(page: &Arc<dyn PageDisplay>) -> Vec<[u8; 4]> {
    let area = PixelRect {
        x: 0,
        y: 0,
        width: 300,
        height: 300,
    };
    page.render(1., area).unwrap().pixels.as_chunks().0.to_vec()
}

fn changed(old: &[[u8; 4]], new: &[[u8; 4]], marks: &[Rect], beside: f32) -> Option<[usize; 2]> {
    let near = |x: f32, y: f32| {
        marks.iter().any(|mark| {
            x + 1. + beside > mark.x0
                && x - beside < mark.x1
                && y + 1. + beside > mark.y0
                && y - beside < mark.y1
        })
    };
    (0..300 * 300)
        .filter(|at| old[*at] != new[*at])
        .map(|at| [at % 300, at / 300])
        .find(|[x, y]| !near(*x as f32, *y as f32))
}

#[test]
fn a_form_is_redacted_with_all_it_borrows() {
    let list = "/Font << /F1 @letters@ >> /XObject << /Im @picture@ /In @inner@ /Fm @form@ >>";
    let all = format!("/Resources << {list} >>");
    let form_only = "/Resources << /XObject << /In @inner@ >> >>";
    let empty = "/Resources << >>";
    let drawn = "BT /F1 12 Tf 30 200 Td (Student ID: SECRETword passed) Tj ET \
q 90 0 0 90 150 50 cm /Im Do Q";
    let open = |bytes: &[u8]| MupdfEngine.open_bytes(bytes).unwrap().display(0).unwrap();
    for font in ["Courier", "Helvetica", "Times-Roman"] {
        for (outer, inner) in [
            (form("", drawn), form("", "")),
            (form("", "/In Do"), form("", drawn)),
            (form(&all, "/In Do"), form("", drawn)),
            (form(form_only, "/In Do"), form("", drawn)),
            (form(form_only, "/In Do"), form(empty, drawn)),
            (form(empty, drawn), form("", "")),
        ] {
            let bytes = document(
                "",
                "/Kids [@page@] /Count 1",
                &[
                    ("page", format!("<< {PAGE} /Contents @content@ {all} >>")),
                    ("content", stream("", "/Fm Do")),
                    (
                        "letters",
                        format!("<< /Type /Font /Subtype /Type1 /BaseFont /{font} >>"),
                    ),
                    ("picture", picture("\0\x30\x60")),
                    ("form", outer.clone()),
                    ("inner", inner),
                ],
            );
            let before = open(&bytes);
            let word = before.search("SECRETword").unwrap()[0].quads[0].bounds();
            for (mark, text) in [
                (word, "Student ID:  passed"),
                (Rect::new(5., 5., 15., 15.), "Student ID: SECRETword passed"),
            ] {
                let (written, pages) = redacted(&bytes, &[mark]);
                assert_eq!(page_text(&*pages[0]), text, "{font} {outer}");
                assert_eq!(written.contains("SEC"), text.contains("SEC"), "{font}");
                let differs = changed(&dots(&before), &dots(&pages[0]), &[mark], 1.);
                assert_eq!(differs, None, "{font} {outer}");
            }
        }
    }
}

fn blocks(size: usize) -> Vec<u8> {
    let block = |at: usize| at / (size / 4);
    (0..size * size)
        .map(|at| ((block(at % size) + 2 * block(at / size)) % 3) as u8)
        .collect()
}

fn inline(entries: &str, data: &[u8]) -> String {
    let data: String = data.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("BI {entries} /F /AHx ID {data}> EI")
}

const JPEG: &str = "ffd8ffdb0043000302020302020303030304030304050805050404050a070706080c0a0c0c0b\
0a0b0b0d0e12100d0e110e0b0b1016101113141515150c0f171816141812141514ffdb00430103040405040509050509140d\
0b0d1414141414141414141414141414141414141414141414141414141414141414141414141414141414141414141414\
14141414ffc00011080008000803011100021101031101ffc40014000100000000000000000000000000000007ffc4001410\
0100000000000000000000000000000000ffc4001501010100000000000000000000000000000708ffc40014110100000000\
000000000000000000000000ffda000c03010002110311003f002f0bac07ffd9";

#[test]
fn a_picture_in_the_pages_text_stays_as_it_was_beside_a_redaction() {
    let colors = "<FF000000A0000000FF>";
    let shades: String = (0..256)
        .map(|n| format!("{n:02x}{:02x}{:02x}", 255 - n, n / 2))
        .collect();
    let many: Vec<u8> = (0..64 * 64_u32)
        .map(|n| (n.wrapping_mul(2_654_435_761) >> 24) as u8)
        .collect();
    let small = "/W 16 /H 16";
    let table = format!("/CS [/I /RGB 2 {colors}]");
    let gray: Vec<u8> = blocks(16).iter().map(|dot| dot * 100).collect();
    let ring: Vec<u8> = (0..16)
        .flat_map(|y| match y {
            0 | 1 | 14 | 15 => [0, 0],
            _ => [0b0011_0111, 0b1110_1100],
        })
        .collect();
    let jpeg = format!(
        "BI /W 8 /H 8 /BPC 8 /CS /RGB /F [/AHx /DCT] /DP [null << /ColorTransform 0 >>] ID {JPEG}> EI"
    );
    let pictures = [
        inline(
            &format!("/W 64 /H 64 /BPC 8 /CS [/I /RGB 255 <{shades}>]"),
            &many,
        ),
        inline(&format!("{small} /BPC 8 {table}"), &blocks(16)),
        inline(&format!("{small} /BPC 8 {table} /I true"), &blocks(16)),
        inline(&format!("{small} /BPC 8 /ColorSpace /Named"), &blocks(16)),
        inline(&format!("{small} /BPC 8 /CS /Named"), &blocks(16)),
        inline(&format!("{small} /BPC 8 /CS /Measured"), &blocks(16)),
        inline(
            &format!("{small} /BPC 8 /CS [/CalGray << /WhitePoint [0.95 1 1.09] /Gamma 2 >>]"),
            &gray,
        ),
        inline(&format!("{small} /BPC 8 /CS /G"), &gray),
        inline(&format!("{small} /BPC 1 /IM true"), &ring),
        inline(&format!("{small} /BPC 1 /IM true /D [1 0]"), &ring),
        jpeg,
    ];
    let resources = format!(
        "/Font << /F1 @font@ >> /ColorSpace << /Named [/Indexed /DeviceRGB 2 {colors}] \
/Measured [/Indexed [/CalRGB << /WhitePoint [0.95 1 1.09] /Gamma [2 2 2] >>] 2 {colors}] >>"
    );
    for (at, picture) in pictures.iter().enumerate() {
        let content = format!(
            "BT /F1 12 Tf 30 270 Td (SECRETword) Tj ET 0 0.4 0 rg \
q 96 0 0 96 100 100 cm {picture} Q BT /F1 12 Tf 30 30 Td (After) Tj ET"
        );
        let bytes = one_page(&resources, &content);
        let before = MupdfEngine.open_bytes(&bytes).unwrap().display(0).unwrap();
        let old = dots(&before);
        let drawn = (110..190).any(|x| old[150 * 300 + x] != [255; 4]);
        assert!(drawn, "{at}");
        let word = before.search("SECRETword").unwrap()[0].quads[0].bounds();
        let half = Rect::new(90., 90., 148., 210.);
        for (mark, beside) in [(word, 1.), (half, 13.)] {
            let (written, pages) = redacted(&bytes, &[mark]);
            assert_eq!(written.contains("SECRET"), mark == half, "{at}");
            assert_eq!(
                changed(&old, &dots(&pages[0]), &[mark], beside),
                None,
                "{at} {mark:?}"
            );
            let corner = Rect::new(280., 5., 290., 15.);
            let (_, again) = redacted(&rewritten(&bytes, &[mark]), &[corner]);
            assert!(page_text(&*again[0]).ends_with("After"), "{at}");
            let differs = changed(&old, &dots(&again[0]), &[mark, corner], beside);
            assert_eq!(differs, None, "{at} {mark:?}, again");
        }
    }
}

#[test]
fn a_smooth_picture_half_redacted_stays_smooth() {
    let entries = "/Type /XObject /Subtype /Image /Width 12 /Height 1 /ColorSpace /DeviceGray \
/BitsPerComponent 8 /Interpolate true";
    let list = "/XObject << /Im @picture@ >>";
    let bytes = document(
        "",
        "/Kids [@page@] /Count 1",
        &[
            (
                "page",
                format!("<< {PAGE} /Contents @content@ /Resources << {list} >> >>"),
            ),
            ("content", stream("", "q 240 0 0 60 30 100 cm /Im Do Q")),
            (
                "picture",
                stream(entries, "\0\x7f\0\x7f\0\x7f\0\x7f\0\x7f\0\x7f"),
            ),
        ],
    );
    let old = dots(&MupdfEngine.open_bytes(&bytes).unwrap().display(0).unwrap());
    let half = Rect::new(20., 130., 150., 210.);
    let (_, pages) = redacted(&bytes, &[half]);
    assert_eq!(changed(&old, &dots(&pages[0]), &[half], 41.), None);
}

#[test]
fn fonts_and_pictures_with_odd_names_stay_on_a_redacted_page() {
    for name in ["F#281", "F#25", "F#2F1", "F#3C#3E", "F#7F"] {
        let content = format!(
            "BT /F1 12 Tf 30 270 Td (SECRETword) Tj /{name} 12 Tf 0 -40 Td (Beside) Tj ET \
/{name} cs 1 0 0 sc 30 30 50 50 re f"
        );
        let resources = format!(
            "/Font << /F1 @font@ /{name} @font@ >> /ColorSpace << /{name} [/CalRGB << /WhitePoint [0.95 1 1.09] >>] >>"
        );
        let bytes = one_page(&resources, &content);
        let before = MupdfEngine.open_bytes(&bytes).unwrap().display(0).unwrap();
        let word = before.search("SECRETword").unwrap()[0].quads[0].bounds();
        let (written, pages) = redacted(&bytes, &[word]);
        assert!(!written.contains("SECRET"));
        assert_eq!(page_text(&*pages[0]), "Beside", "{name}");
        assert_eq!(
            changed(&dots(&before), &dots(&pages[0]), &[word], 1.),
            None,
            "{name}"
        );
    }
}

#[test]
fn a_picture_in_a_spot_or_lab_color_half_redacted_keeps_its_other_half() {
    let ink = "/DeviceCMYK << /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 1 0.5 0] /N 1 >>";
    let content = "BT /F1 12 Tf 30 270 Td (SECRETword) Tj ET q 240 0 0 60 30 100 cm /Im Do Q";
    for (space, samples) in [
        (
            format!("[/Separation /Spot {ink}]"),
            "\0\x20\x41\x7f\x60\x30",
        ),
        (
            format!("[/DeviceN [/Spot] {ink}]"),
            "\0\x20\x41\x7f\x60\x30",
        ),
        (
            "[/Lab << /WhitePoint [0.95 1 1.09] /Range [-100 100 -100 100] >>]".into(),
            "\x20\x41\x7f\x60\x30\x50\x70\x7f\x7f\x41\x10\x20\x60\x70\x30\x50\x20\x70",
        ),
    ] {
        let entries = format!(
            "/Type /XObject /Subtype /Image /Width 6 /Height 1 /ColorSpace {space} /BitsPerComponent 8"
        );
        let resources = "/Font << /F1 @font@ >> /XObject << /Im @picture@ >>";
        let bytes = document(
            "",
            "/Kids [@page@] /Count 1",
            &[
                (
                    "page",
                    format!("<< {PAGE} /Contents @content@ /Resources << {resources} >> >>"),
                ),
                ("content", stream("", content)),
                ("picture", stream(&entries, samples)),
            ],
        );
        let old = dots(&MupdfEngine.open_bytes(&bytes).unwrap().display(0).unwrap());
        let half = Rect::new(20., 130., 150., 210.);
        let (_, pages) = redacted(&bytes, &[half]);
        assert_eq!(page_text(&*pages[0]), "SECRETword", "{space}");
        assert_eq!(
            changed(&old, &dots(&pages[0]), &[half], 41.),
            None,
            "{space}"
        );
    }
}
