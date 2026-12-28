use super::*;

#[test]
fn pages_deep_in_the_tree_are_the_ones_asked_for() {
    const PAGES: usize = 3000;
    let mut rng = Rng::new(8);
    let mut numbers: Vec<usize> = (10..10 + 2 * PAGES).collect();
    for i in (1..numbers.len()).rev() {
        numbers.swap(i, rng.below(i + 1));
    }
    let (nodes, pages) = numbers.split_at(PAGES);
    let mut objects = vec![(1, format!("<< /Type /Catalog /Pages {} 0 R >>", nodes[0]))];
    let mut boxes = Vec::new();
    let (mut size, mut turn) = ((100, 200), 0);
    for i in 0..PAGES {
        let mut own = String::new();
        if i == 0 || rng.below(300) == 0 {
            size = (100 + rng.below(300), 200 + rng.below(300));
            let _ = write!(own, "/MediaBox [0 0 {} {}] ", size.0, size.1);
        }
        if rng.below(500) == 0 {
            turn = 90 * rng.below(4);
            let _ = write!(own, "/Rotate {turn} ");
        }
        if i == 0 {
            own.push_str("/Resources << /ExtGState << /G << /ca 0.5 >> >> >> ");
        } else {
            let _ = write!(own, "/Parent {} 0 R ", nodes[i - 1]);
        }
        let next = nodes
            .get(i + 1)
            .map(|n| format!("{n} 0 R"))
            .unwrap_or_default();
        objects.push((
            nodes[i],
            format!(
                "<< /Type /Pages /Kids [{} 0 R {next}] /Count {} {own}>>",
                pages[i],
                PAGES - i
            ),
        ));
        objects.push((
            pages[i],
            format!("<< /Type /Page /Parent {} 0 R /Contents 2 0 R >>", nodes[i]),
        ));
        boxes.push(if turn % 180 == 0 {
            size
        } else {
            (size.1, size.0)
        });
    }

    let mut pdf = b"%PDF-1.5\n".to_vec();
    let mut table = vec![[0_u8; 6]; 20 + 2 * PAGES];
    let place = |kind: u8, at: usize, index: usize| {
        let at = (at as u32).to_be_bytes();
        [kind, at[1], at[2], at[3], (index >> 8) as u8, index as u8]
    };
    let mut add = |pdf: &mut Vec<u8>, number: usize, body: &[u8]| {
        table[number] = place(1, pdf.len(), 0);
        pdf.extend(format!("{number} 0 obj\n").into_bytes());
        pdf.extend(body);
        pdf.extend(b"\nendobj\n");
    };
    add(&mut pdf, 2, &stream_object("", b"/G gs 0 g 0 0 50 50 re f"));
    let mut homes = Vec::new();
    for (k, part) in objects.chunks(objects.len().div_ceil(6)).enumerate() {
        let (mut front, mut bodies) = (String::new(), String::new());
        for (index, (number, body)) in part.iter().enumerate() {
            let _ = write!(front, "{number} {} ", bodies.len());
            let _ = writeln!(bodies, "{body}");
            homes.push((*number, 3 + k, index));
        }
        let dict = format!("/Type /ObjStm /N {} /First {}", part.len(), front.len());
        add(
            &mut pdf,
            3 + k,
            &stream_object(&dict, (front + &bodies).as_bytes()),
        );
    }
    for (number, home, index) in homes {
        table[number] = place(2, home, index);
    }
    let at = pdf.len();
    table[9] = place(1, at, 0);
    let dict = format!("/Type /XRef /Size {} /W [1 3 2] /Root 1 0 R", table.len());
    pdf.extend(b"9 0 obj\n");
    pdf.extend(stream_object(&dict, table.as_flattened()));
    pdf.extend(format!("\nendobj\nstartxref\n{at}\n%%EOF\n").into_bytes());

    warm_up();
    let doc = PdfDocument::from_static(pdf.leak()).unwrap();
    assert_eq!(doc.page_count().unwrap() as usize, PAGES);
    for i in [0, 1, 40, 700, 1499, 2998, 2999, 3] {
        let page = doc.load_pdf_page(i as i32).unwrap();
        let bounds = page.bounds().unwrap();
        assert_eq!(
            (bounds.width() as usize, bounds.height() as usize),
            boxes[i],
            "page {i}"
        );
        assert!(
            drawn(&page).contains(&127) || drawn(&page).contains(&128),
            "page {i}"
        );
        assert!(!drawn(&page).contains(&0), "page {i}");
    }
}
