use super::shapes::measure_crowd;
use super::tables::{IN_FILE, IN_STREAM, NOT_USED, check_table, read_table};
use super::*;

#[test]
fn long_repetitions_split_by_a_jump_compile_promptly() {
    let run = "1 add ".repeat(50_000);
    let source = format!("{{ dup 0 gt {{ {run}}} if {run}dup dup }}");
    let start = std::time::Instant::now();
    // SAFETY: one input, three outputs, and a pair of bounds per channel.
    unsafe {
        let range = [0.0, 110_000.0].repeat(3);
        let program = cove_ps4_compile_text(
            source.as_ptr().cast(),
            source.len(),
            1,
            3,
            [-1.0, 1.0].as_ptr(),
            range.as_ptr(),
        );
        assert!(!program.is_null());
        let mut colors = [[0.0; 3]; 2];
        for (input, color) in [-1.0, 1.0].iter().zip(&mut colors) {
            assert_eq!(
                cove_ps4_eval_program_cpu(program, input, color.as_mut_ptr()),
                1
            );
        }
        cove_ps4_free(program);
        assert!(start.elapsed().as_secs_f64() < 1.0);
        let cpu =
            Calculator::new(source.as_bytes(), &[(-1.0, 1.0)], &[(0.0, 110_000.0); 3]).unwrap();
        for (input, color) in [-1.0, 1.0].into_iter().zip(colors) {
            assert_eq!(color.map(f64::from).as_slice(), cpu.eval(&[input]).unwrap());
        }
    }
}

#[test]
fn oversized_shader_leaves_the_pixel_for_the_cpu() {
    let run = "1 add ".repeat(6000);
    let source = format!("{{ pop dup 0 gt {{ {run}}} if {run}16384 div dup dup }}");
    // SAFETY: two inputs, three outputs and a single four-byte pixel.
    unsafe {
        let domain = [-1.0, 1.0, -1.0, 1.0];
        let range = [0.0, 1.0].repeat(3);
        let program = cove_ps4_compile_text(
            source.as_ptr().cast(),
            source.len(),
            2,
            3,
            domain.as_ptr(),
            range.as_ptr(),
        );
        assert!(!program.is_null());
        let mut stats = std::mem::zeroed();
        cove_ps4_get_stats(program, &mut stats);
        assert!(stats.inst_count > 10_000);
        let params = cove_metal_ps4_params_t {
            width: 1,
            height: 1,
            stride_bytes: 4,
            pix_format: COVE_PIX_RGBA8,
            inv_mat: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            ..std::mem::zeroed()
        };
        let mut pixel = [42; 4];
        let result = cove_metal_eval_ps4_shading(program, &raw const params, pixel.as_mut_ptr());
        cove_ps4_free(program);
        assert_eq!(result, 0);
        assert_eq!(pixel, [42; 4]);
    }
    let domain = [(-1.0, 1.0); 2];
    let cpu = Calculator::new(source.as_bytes(), &domain, &[(0.0, 1.0); 3]).unwrap();
    let expected = cpu.eval(&[0.5, 0.5]).unwrap();
    let shading = Shading {
        geometry: Geometry::Plane {
            domain,
            matrix: Matrix::IDENTITY,
        },
        function: Function::Calculator(Box::new(cpu)),
    };
    let painted = shading.paint(&Matrix::IDENTITY, 1, 1).unwrap();
    assert_eq!(painted.inside, [true]);
    assert_eq!(
        painted
            .values
            .iter()
            .copied()
            .map(f64::from)
            .collect::<Vec<_>>(),
        expected
    );
}

const COUNT: usize = 2 * PART + 77;

fn read(rows: &[u8], widths: [i32; 3], set: usize) -> Option<Vec<Entry>> {
    let empty = |i: usize| Entry {
        kind: if i < set { IN_FILE } else { 0 },
        marked: 0,
        generation: 0,
        number: 0,
        offset: 0,
        stream_offset: 0,
        pointers: [0; 2],
    };
    let mut table: Vec<Entry> = (0..COUNT).map(empty).collect();
    // SAFETY: all lengths are right.
    let done = unsafe {
        read_table(
            rows.as_ptr(),
            rows.len(),
            0,
            widths.as_ptr(),
            COUNT as i32,
            table.as_mut_ptr().cast(),
        )
    };
    (done != 0).then_some(table)
}

fn check(table: &[Entry], file_size: i64) -> bool {
    // SAFETY: as above.
    unsafe { check_table(table.as_ptr().cast(), table.len() as i32, file_size) != 0 }
}

#[test]
fn crowds_cover_as_much_as_exact_shapes() {
    const SIZE: usize = 48;
    let mut seed = 7u32;
    let mut random = |most: f64| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f64::from(seed >> 8) / f64::from(1u32 << 24) * most
    };
    let mut path = vec![(4.25, 30.5), (44.5, 30.5), (44.5, 44.25), (4.25, 44.25)];
    for i in 0..24_000 {
        let (x, y, angle) = (
            random(1.0).sqrt() * 60.0 - 6.0,
            random(60.0) - 6.0,
            random(7.0),
        );
        let (long, thin) = (3.0 + random(9.0), if i % 2 == 0 { 0.002 } else { -0.003 });
        let ((dx, dy), (tx, ty)) = (
            (angle.cos() * long, angle.sin() * long),
            (-angle.sin() * thin, angle.cos() * thin),
        );
        path.extend([
            (x, y),
            (x + dx, y + dy),
            (x + dx + tx, y + dy + ty),
            (x + tx, y + ty),
        ]);
    }
    let lines: Vec<Line> = path
        .chunks(4)
        .map(|points| Line {
            points: points.to_vec(),
            closed: true,
        })
        .collect();
    for rule in [Rule::NonZero, Rule::EvenOdd] {
        let parts = [lines[..9].to_vec(), lines[9..].to_vec()];
        let Some(crowd) = measure_crowd(&parts, rule, SIZE, SIZE) else {
            return;
        };
        let again = measure_crowd(&parts, rule, SIZE, SIZE).unwrap();
        assert!(
            crowd == again,
            "repeated drawing changed the coverage for {rule:?}"
        );
        let exact = coverage::fill(
            &lines,
            rule,
            Window {
                x: 0,
                y: 0,
                w: SIZE,
                h: SIZE,
            },
        )
        .unwrap();
        let off: Vec<f32> = crowd
            .iter()
            .zip(&exact)
            .map(|(a, b)| (a - b).abs())
            .collect();
        let (mean, most) = (
            off.iter().sum::<f32>() / off.len() as f32,
            off.iter().fold(0f32, |a, b| a.max(*b)),
        );
        assert!(mean < 0.01 && most < 0.08, "{rule:?} {mean} {most}");
    }
}

#[test]
fn large_tables_are_read_as_they_are_written() {
    let kinds = [1, 2, 0, 9];
    let rows: Vec<u8> = (0..COUNT)
        .flat_map(|i| {
            [
                kinds[i % 4],
                1,
                (i >> 16) as u8,
                (i >> 8) as u8,
                i as u8,
                2,
                i as u8,
            ]
        })
        .collect();
    let table = read(&rows, [1, 4, 2], 3).unwrap();
    for (i, entry) in table.iter().enumerate() {
        let expected = if i < 3 {
            (IN_FILE, 0, 0, 0)
        } else {
            (
                [IN_FILE, IN_STREAM, NOT_USED, 0][i % 4],
                (1 << 24) + i as i64,
                512 + (i % 256) as u16,
                i as i32,
            )
        };
        assert_eq!(
            (entry.kind, entry.offset, entry.generation, entry.number),
            expected,
            "{i}"
        );
    }
    assert!(read(&rows[1..], [1, 4, 2], 0).is_none());
    assert!(read(&rows, [0, 0, 0], 0).is_none());
    assert!(read(&rows, [1, -1, 2], 0).is_none());
    assert!(
        read(&rows, [0, 4, 2], 0)
            .unwrap()
            .iter()
            .all(|e| e.kind == IN_FILE)
    );
}

#[test]
fn impossible_places_in_large_tables_are_noticed() {
    let table = |at: usize, kind: u8, offset: u8| {
        let mut rows: Vec<u8> = (0..COUNT).flat_map(|i| [i.min(2) as u8, 1]).collect();
        rows[2 * at..2 * at + 2].copy_from_slice(&[kind, offset]);
        read(&rows, [1, 1, 0], 0).unwrap()
    };
    let last = COUNT - 1;
    assert!(check(&table(last, 1, 99), 100));
    assert!(!check(&table(last, 1, 100), 100));
    assert!(!check(&table(last, 1, 0), 100));
    assert!(!check(&table(last, 2, 0), 100));
    assert!(!check(&table(last, 2, 7), 100));
    assert!(!check(&table(1, 0, 1), 100));
}

unsafe extern "C" fn gives_up<const DRAWN: bool>(
    _: *const fz_cove_bytes,
    _: i32,
    w: i32,
    h: i32,
    reader: *const fz_cove_reader,
) -> i32 {
    if DRAWN {
        let ink = vec![255_u8; w as usize * h as usize * 4];
        // This also takes all the steps a page has to find out what is hidden.
        let half = [
            &b"1 0 0 rg 0 0 40 40 re f "[..],
            &b"/OC /Off BDC EMC ".repeat(6000),
        ]
        .concat();
        // SAFETY: `pdf-cove-content.c` passes a whole reader, and the page has `w` x `h` pixels.
        unsafe {
            let r = &*reader;
            assert_eq!(r.read.unwrap()(r.reader, half.as_ptr(), half.len()), 1);
            assert_eq!(r.picture.unwrap()(r.reader, ink.as_ptr()), 1);
        }
    }
    0
}

static NEVER_BEGINS: fz_cove_kernels = fz_cove_kernels {
    content: Some(gives_up::<false>),
    ..KERNELS
};

static STOPS_HALFWAY: fz_cove_kernels = fz_cove_kernels {
    content: Some(gives_up::<true>),
    ..KERNELS
};

#[test]
fn a_page_whose_reader_gives_up_is_drawn_from_the_start() {
    let marks = format!(
        "0 0 1 rg 10 10 20 20 re f /OC /Off BDC 0 0 40 40 re f EMC {}",
        "0 g ".repeat(530_000)
    );
    let object = |number: usize, body: &str| format!("{number} 0 obj\n{body}\nendobj\n");
    let inside = |entries: &str| {
        let length = marks.len();
        format!("<< {entries} /Length {length} >>\nstream\n{marks}\nendstream")
    };
    // The contents of the page itself, and of a form on it.
    let form = "/Type /XObject /Subtype /Form /BBox [0 0 40 40]";
    for (contents, more) in [
        (inside(""), "<< >>".into()),
        (
            "<< /Length 6 >>\nstream\n/Fm Do\nendstream".into(),
            inside(form),
        ),
    ] {
        let pdf = [
            "%PDF-1.7\n".to_owned(),
            object(
                1,
                "<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [6 0 R] /D << /OFF [6 0 R] >> >> >>",
            ),
            object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            object(
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Contents 4 0 R /Resources << /XObject << /Fm 5 0 R >> /Properties << /Off 7 0 R >> >> >>",
            ),
            object(4, &contents),
            object(5, &more),
            object(6, "<< /Type /OCG >>"),
            object(
                7,
                &format!("<< /Type /OCMD /OCGs [{}] >>", "6 0 R ".repeat(1000)),
            ),
        ];
        let table = pdf.iter().scan(0, |at, part| {
            *at += part.len();
            Some(format!("{at:010} 00000 n \n"))
        });
        let table: String = table.take(7).collect();
        let start: usize = pdf.iter().map(String::len).sum();
        let end = format!(
            "xref\n0 8\n0000000000 65535 f \n{table}trailer\n<< /Size 8 /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n"
        );
        let bytes = (pdf.concat() + &end).into_bytes().leak();
        let doc = mupdf::pdf::PdfDocument::from_static(bytes).unwrap();
        let page = doc.load_page(0).unwrap();
        for kernels in [&KERNELS, &NEVER_BEGINS, &STOPS_HALFWAY] {
            let area = page.bounds().unwrap().round();
            let whole = mupdf::Matrix::IDENTITY;
            let list = page.to_display_list_for(kernels, &whole, area).unwrap();
            let mut rgb = vec![0; 40 * 40 * 3];
            list.draw_rows(&whole, (0, 0), 40, &mut rgb).unwrap();
            for (i, pixel) in rgb.as_chunks::<3>().0.iter().enumerate() {
                let inside = [i % 40, i / 40].iter().all(|at| (10..30).contains(at));
                assert_eq!(*pixel, if inside { [0, 0, 255] } else { [255; 3] }, "{i}");
            }
        }
    }
}
