use crate::common::{assemble_pdf, stream_object};
use crate::harness::render_page;

fn one_page(size: usize, resources: &str, content: &str, others: &[Vec<u8>]) -> Vec<u8> {
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {size} {size}] /Contents 4 0 R \
             /Resources << {resources} >> >>"
        )
        .into_bytes(),
        stream_object("", content.as_bytes()),
    ];
    objects.extend_from_slice(others);
    assemble_pdf(&objects)
}

const WHITE: [u8; 4] = [255; 4];
const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

#[test]
fn reused_forms_keep_the_callers_clip_placement_and_inherited_ink() {
    for ink in ["q /DeviceRGB cs 0 1 0 scn", "q"] {
        let form = format!("{ink} {} Q", "0 0 20 20 re f ".repeat(320));
        let pdf = assemble_pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 60 20] /Contents 4 0 R /Resources << /XObject << /F 5 0 R >> >> >>".to_vec(),
            stream_object("", b"q 1 0 0 rg 0 0 10 20 re W n /F Do Q 0 0 1 rg 1 0 0 1 30 0 cm /F Do"),
            stream_object("/Type /XObject /Subtype /Form /BBox [0 0 20 20]", form.as_bytes()),
        ]);
        let row = render_page(&pdf, 60, 20);
        assert_eq!(row[5], if ink == "q" { RED } else { GREEN });
        assert_eq!(row[15], WHITE);
        assert_eq!(row[35], if ink == "q" { BLUE } else { GREEN });
    }
}

#[test]
fn nested_groups_obey_visibility_and_inherit_both_inks_and_line_width() {
    let pdf = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [7 0 R] /D << /OFF [7 0 R] >> >> >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 90 30] /Contents 4 0 R /Resources << /XObject << /F 5 0 R >> /Properties << /Hide 7 0 R >> >> >>".to_vec(),
        stream_object("", b"/OC /Hide BDC /F Do EMC 1 0 0 1 30 0 cm 1 0 0 rg 0 0 1 RG 6 w /F Do 1 0 0 1 30 0 cm 0 1 0 rg /F Do"),
        stream_object("/Type /XObject /Subtype /Form /BBox [0 0 30 30] /Group << /S /Transparency /I true >> /Resources << /XObject << /G 6 0 R >> >>", &b"/G Do ".repeat(80)),
        stream_object("/Type /XObject /Subtype /Form /BBox [0 0 30 30] /Group << /S /Transparency /I true >> /Resources << >>", b"5 5 20 20 re f 5 5 20 20 re S"),
        b"<< /Type /OCG /Name (hidden) >>".to_vec(),
    ]);
    let mid = &render_page(&pdf, 90, 30)[15 * 90..];
    assert_eq!(mid[15], WHITE);
    assert_eq!(mid[45], RED);
    assert_eq!(mid[33], BLUE);
    assert_eq!(mid[75], GREEN);
}

#[test]
fn disjoint_clips_never_paint_the_gap_or_hand_it_back_as_a_clip() {
    for end in [
        "0 0 30 30 re f",
        "0 0 m 30 0 l 15 30 l h W n 0 0 30 30 re f",
        "0 0 0 1 k 0 0 30 30 re f",
    ] {
        let content =
            format!("q 0 0 10 10 re W n 20 20 10 10 re W n {end} Q 1 0 0 rg 0 0 2 2 re f");
        let pixels = render_page(&one_page(30, "", &content, &[]), 30, 30);
        assert_eq!(pixels[15 * 30 + 15], WHITE, "{end}");
        assert_eq!(pixels[29 * 30], RED);
    }
}

#[test]
fn plain_colors_go_by_the_default_profiles_of_the_page() {
    for (space, profile, ink) in [
        (
            "RGB",
            "CalRGB << /WhitePoint [0.9505 1 1.089] /Matrix [0.4124 0.2126 0.0193 0.3576 0.7152 0.1192 0.1805 0.0722 0.9505] >>",
            "0.5 0.5 0.5 rg",
        ),
        (
            "Gray",
            "CalGray << /WhitePoint [0.9505 1 1.089] >>",
            "0.5 g",
        ),
    ] {
        let resources = format!("/ColorSpace << /Default{space} [/{profile}] >>");
        let mark = format!("{ink} 0 0 20 20 re f");
        let shown = render_page(&one_page(20, &resources, &mark, &[]), 20, 20)[0];
        assert!(shown[0] > 160, "{space} {shown:?}");
    }
}

#[test]
fn a_clip_covering_the_page_can_still_cut_each_pattern_cell() {
    let cell = stream_object(
        "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [-200 0 200 20] /XStep 400 /YStep 20 /Resources << >>",
        b"0 0 300 300 re W n 1 0 0 rg -200 0 400 20 re f",
    );
    let content = "/Pattern cs /C scn 0 0 300 300 re f";
    let page = one_page(300, "/Pattern << /C 5 0 R >>", content, &[cell]);
    let row = &render_page(&page, 300, 300)[150 * 300..];
    assert_eq!(row[100], RED);
    assert_eq!(row[250], WHITE);
}
