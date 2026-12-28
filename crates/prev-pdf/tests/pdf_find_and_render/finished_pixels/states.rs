use super::*;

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
        let doc = PdfDocument::from_static(pdf.leak()).unwrap();
        let page = doc.load_page(0).unwrap();
        for _ in 0..2 {
            let row = drawn(&page);
            let rgb = |x: usize| &row[3 * x..3 * x + 3];
            assert_eq!(rgb(5), if ink == "q" { [255, 0, 0] } else { [0, 255, 0] });
            assert_eq!(rgb(15), [255; 3]);
            assert_eq!(rgb(35), if ink == "q" { [0, 0, 255] } else { [0, 255, 0] });
        }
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
    let doc = PdfDocument::from_bytes(&pdf).unwrap();
    let pixels = drawn(&doc.load_page(0).unwrap());
    let mid = &pixels.as_chunks::<3>().0[15 * 90..];
    assert_eq!(mid[15], [255; 3]);
    assert_eq!(mid[45], [255, 0, 0]);
    assert_eq!(mid[33], [0, 0, 255]);
    assert_eq!(mid[75], [0, 255, 0]);
}

#[test]
fn disjoint_clips_never_paint_the_gap_or_hand_it_back_as_a_clip() {
    for end in [
        "0 0 30 30 re f",
        "0 0 m 30 0 l 15 30 l h W n 0 0 30 30 re f",
        "0 0 0 1 k 0 0 30 30 re f",
    ] {
        let content = format!(
            "{} q 0 0 10 10 re W n 20 20 10 10 re W n {end} Q 1 0 0 rg 0 0 2 2 re f",
            "0 g ".repeat(530_000)
        );
        let doc = one_page(30, "", "", content.as_bytes());
        let pixels = drawn(&doc.load_page(0).unwrap());
        assert_eq!(pixels.as_chunks::<3>().0[15 * 30 + 15], [255; 3], "{end}");
        assert_eq!(pixels.as_chunks::<3>().0[29 * 30], [255, 0, 0]);
    }
}

#[test]
fn long_runs_honor_the_default_rgb_and_gray_profiles() {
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
        let render = |content: &str| {
            let doc = one_page(20, &resources, "", content.as_bytes());
            drawn(&doc.load_page(0).unwrap())
        };
        let reference = render(&mark);
        assert!(reference[0] > 160, "{space} {:?}", &reference[..3]);
        let long = render(&format!("{}{mark}", "1 w ".repeat(530_000)));
        assert_eq!(&long[..3], &reference[..3], "{space}");
    }
}

#[test]
fn a_clip_covering_the_page_can_still_cut_each_pattern_cell() {
    let cell = stream_object(
        "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [-200 0 200 20] /XStep 400 /YStep 20 /Resources << >>",
        b"0 0 300 300 re W n 1 0 0 rg -200 0 400 20 re f",
    );
    let doc = with_shading(
        "/Pattern << /C 6 0 R >>",
        "/S sh 1 g 0 0 300 300 re f /Pattern cs /C scn 0 0 300 300 re f",
        &[cell],
    );
    let image = drawn(&doc.load_page(0).unwrap());
    let row = &image.as_chunks::<3>().0[150 * 300..];
    assert_eq!(row[100], [255, 0, 0]);
    assert_eq!(row[250], [255; 3]);
}
