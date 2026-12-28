use super::*;

const SIZE: usize = 40;

fn shaded(function: &str) -> Vec<u8> {
    let pdf = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Contents 4 0 R /Resources << /Shading << /S \
          << /ShadingType 1 /ColorSpace /DeviceRGB /Matrix [40 0 0 40 0 0] /Function 5 0 R >> >> >> >>"
            .to_vec(),
        stream_object("", b"/S sh"),
        stream_object(
            "/FunctionType 4 /Domain [0 1 0 1] /Range [0 1 0 1 0 1]",
            function.as_bytes(),
        ),
    ]);
    let doc = PdfDocument::from_static(pdf.leak()).unwrap();
    drawn(&doc.load_page(0).unwrap())
}

fn assert_gray(function: &str, want: impl Fn(f64, f64) -> f64) {
    let pixels = shaded(function);
    assert_eq!(pixels.len(), SIZE * SIZE * 3);
    for (i, pixel) in pixels.as_chunks::<3>().0.iter().enumerate() {
        let x = ((i % SIZE) as f64 + 0.5) / SIZE as f64;
        let y = 1.0 - ((i / SIZE) as f64 + 0.5) / SIZE as f64;
        let want = want(x, y) * 255.0;
        assert!(
            pixel.iter().all(|v| (f64::from(*v) - want).abs() < 1.5),
            "{x} {y}: {pixel:?} for {want}"
        );
    }
}

#[test]
fn both_branches_may_leave_many_values() {
    warm_up();
    for more in [3, 31, 32, 39, 60] {
        let (dup, pop) = ("dup ".repeat(more), "pop ".repeat(more));
        let function = format!("{{ 0.5 gt {{ cvi {dup}}} {{ {dup}}} ifelse {pop}dup dup }}");
        assert_gray(&function, |x, y| if y > 0.5 { 0.0 } else { x });
    }
}

#[test]
fn one_branch_may_change_many_values() {
    warm_up();
    for many in [4, 31, 32] {
        let steps: String = (0..many)
            .map(|i| match i {
                0 => format!("{} index cvr ", many - 1),
                1 => format!("{} index cvi ", many - 1),
                _ => format!("{} index 0.5 add ", many - 1),
            })
            .collect();
        let function = format!(
            "{{ exch cvi exch {}dup 0.5 gt {{ {steps}{} {many} roll {}}} if dup dup }}",
            "dup ".repeat(many - 2),
            2 * many,
            "pop ".repeat(many)
        );
        assert_gray(&function, |_, y| if y > 0.5 { 1.0 } else { y });
    }
}
