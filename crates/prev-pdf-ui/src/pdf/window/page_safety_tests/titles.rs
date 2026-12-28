use super::*;

const HEADINGS: [&str; 3] = ["Cell walls", "Enzymes", "Glucose test"];

/// Pages that each begin with their own heading.
fn headed() -> (tempfile::TempDir, PdfWindow) {
    super::super::save_tests::isolate_stores();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("headed.pdf");
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [4 0 R 6 0 R 8 0 R] /Count 3 >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ];
    for (at, heading) in HEADINGS.iter().enumerate() {
        let contents = 5 + 2 * at;
        objects.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents {contents} 0 R /Resources << /Font << /F1 3 0 R >> >> >>").into_bytes());
        let words = format!("BT /F1 20 Tf 40 200 Td ({heading}) Tj ET");
        objects.push(stream_object("", words.as_bytes()));
    }
    std::fs::write(&path, assemble_pdf(&objects)).unwrap();
    let (mut window, opening) = PdfWindow::open(path);
    deliver(&mut window, opening);
    (dir, window)
}

fn bookmarked(window: &PdfWindow) -> Vec<(usize, String)> {
    let rows = window.bookmarks();
    rows.iter().map(|b| (b.page, b.title.clone())).collect()
}

/// The last page is bookmarked and moved to the front before its heading
/// has been read.
#[test]
fn a_bookmark_moved_while_its_heading_is_read_still_gets_that_heading() {
    for outline_loaded in [true, false] {
        for read_before_the_move_is_shown in [false, true] {
            let (_dir, mut window) = headed();
            window.outline_loaded = outline_loaded;
            window.viewer_mut().unwrap().texts.clear();
            let reading = window.toggle_bookmark(2);
            assert_eq!(bookmarked(&window), [(2, String::new())]);

            let moving = window.viewer_mut().unwrap().move_pages(&[2], 0);
            let mut moving = window.viewer_task(moving);
            let mut reading = Some(reading);
            if read_before_the_move_is_shown {
                let moved = super::super::tests::all_outputs(moving);
                let read = super::super::tests::all_outputs(reading.take().unwrap());
                let shown = read.into_iter().chain(moved);
                moving = Task::batch(shown.map(|message| window.update(message)));
            }
            deliver_until(&mut window, moving, |window| {
                window.bookmarks().iter().all(|b| !b.title.is_empty())
            });
            let expected = [(0, HEADINGS[2].to_owned())];
            assert_eq!(bookmarked(&window), expected);

            // The first answer, now about another page, changes nothing.
            deliver(&mut window, reading.unwrap_or_else(Task::none));
            assert_eq!(bookmarked(&window), expected);
        }
    }
}
