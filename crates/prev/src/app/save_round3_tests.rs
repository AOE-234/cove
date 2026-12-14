//! The third round on saving: each test is one of the reproductions in
//! "Review of the saving fixes, round 2 (2f5c582)", made part of the
//! suite. Every file is a disposable one in a temporary folder; no window
//! is shown, nothing is printed and nothing is shared.

use super::*;

const AMPLE: Duration = Duration::from_secs(10);

fn in_folder(name: &str, bytes: &[u8]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = std::fs::canonicalize(dir.path()).unwrap().join(name);
    std::fs::write(&path, bytes).unwrap();
    (dir, path)
}

// 2. Print never shows what the window hides.

/// A one-page worksheet whose answer layer (red box and answer) is off.
fn worksheet() -> Vec<u8> {
    fixture::assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [5 0 R] /D << /Name (Student) \
/BaseState /ON /OFF [5 0 R] /Order [5 0 R] >> >> >>"
            .to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 240 200] /Resources << /Font << /F1 6 0 R \
>> /Properties << /Key 5 0 R >> >> /Contents 4 0 R >>"
            .to_vec(),
        fixture::stream_object(
            "",
            b"BT /F1 16 Tf 12 160 Td (Student worksheet) Tj ET\n/OC /Key BDC 1 0 0 rg 20 20 90 \
60 re f BT /F1 16 Tf 12 110 Td (TEACHER ANSWER 42) Tj ET EMC",
        ),
        b"<< /Type /OCG /Name (Answer key) >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ])
}

/// Page 1 of the PDF `bytes` as prev draws it, 240 by 200 pixels.
fn drawn(bytes: &[u8]) -> Vec<u8> {
    let document = MupdfEngine.open_bytes(bytes).unwrap();
    document
        .display(0)
        .unwrap()
        .render(
            1.0,
            prev_pdf::geometry::PixelRect {
                x: 0,
                y: 0,
                width: 240,
                height: 200,
            },
        )
        .unwrap()
        .pixels
}

/// The red pixels in the lower half of a page `drawn`, where the hidden
/// answer is (a grade's note, red too, sits at the top).
fn red(pixels: &[u8]) -> usize {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .skip(240 * 100)
        .filter(|pixel| pixel[0] > 200 && pixel[1] < 64)
        .count()
}

/// The worksheet printed as opened draws exactly as prev shows it, the
/// answer layer hidden; printed after a grade, the answer stays hidden.
#[test]
fn print_keeps_a_hidden_layer_hidden() {
    let original = worksheet();
    assert_eq!(red(&drawn(&original)), 0);
    let (_dir, path) = in_folder("worksheet.pdf", &original);
    let mut driver = Driver::new();
    let id = driver.open(&path);
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::Print,
    ));
    assert!(driver.run_until(AMPLE, |driver| driver.printed.len() == 1));
    let printed = drawn(&driver.printed[0]);
    assert_eq!(red(&printed), 0, "the answer layer printed");
    assert!(
        printed == drawn(&original),
        "the printout differs from the page shown"
    );
    driver.edit(id, note("Grade 10/10"));
    driver.run_for(Duration::from_millis(100));
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::Print,
    ));
    assert!(driver.run_until(AMPLE, |driver| driver.printed.len() == 2));
    assert_eq!(
        red(&drawn(&driver.printed[1])),
        0,
        "the answer layer printed"
    );
}

/// Printing in between edits never changes what is saved: the file opens
/// whole, without repair, with every grade.
#[test]
fn printing_never_changes_what_is_saved() {
    let (_dir, path) = in_folder("original.pdf", &fixture::form_fixture());
    let mut driver = Driver::timed(25);
    let id = driver.open(&path);
    for (round, grade) in ["First grade", "Second grade", "Third grade"]
        .into_iter()
        .enumerate()
    {
        driver.edit(id, note(grade));
        driver.run_for(Duration::from_millis(15));
        driver.send(Message::Pdf(
            driver.prev.doc(id),
            pdf_window::Message::Print,
        ));
        assert!(driver.run_until(AMPLE, |driver| driver.printed.len() == round + 1));
        assert!(driver.run_until(AMPLE, |_| notes_on_disk(&path).len() == round + 1));
    }
    let document = MupdfEngine.open(&path).unwrap();
    assert!(!document.was_repaired(), "the saved file needed repair");
    assert_eq!(document.page_count().unwrap(), 1);
    assert_eq!(
        notes_on_disk(&path),
        ["First grade", "Second grade", "Third grade"]
    );
}

// 3. Share offers a Markdown file as it always did.

#[test]
#[cfg(target_os = "macos")]
fn markdown_share_is_offered_as_before() {
    let (_dir, path) = in_folder("lesson.md", b"# Student worksheet\n");
    let mut driver = Driver::new();
    let before: Vec<window::Id> = driver.prev.windows.keys().copied().collect();
    let opening = driver.prev.open_document(path.clone());
    driver.add(opening);
    let id = *driver
        .prev
        .windows
        .keys()
        .find(|id| !before.contains(id))
        .expect("a new window");
    driver.send(Message::WindowFocused(id));
    driver.run_for(Duration::from_millis(300));
    let _ = prev::share_macos::take_settled();
    driver.send(Message::External(External::SaveForShare));
    driver.run_until(AMPLE, |driver| driver.prev.share_wait.is_none());
    driver.run_for(Duration::from_millis(100));
    assert_eq!(
        prev::share_macos::take_settled(),
        Some(true),
        "the Markdown file was not handed over"
    );
}

// 6. An export never reaches the open file by another spelling.

#[test]
fn export_never_writes_the_original_through_another_spelling() {
    let (dir, path) = in_folder("original.pdf", &fixture::form_fixture());
    let mut driver = Driver::timed(25);
    let id = driver.open(&path);
    // A save fails, so the window writes the original no more.
    assert!(
        std::process::Command::new("chflags")
            .arg("uchg")
            .arg(&path)
            .status()
            .unwrap()
            .success()
    );
    driver.edit(id, note("Grade on locked original"));
    assert!(driver.run_until(AMPLE, |d| {
        d.prev.save_state(d.prev.doc(id)) == SaveState::Failed
    }));
    assert!(
        std::process::Command::new("chflags")
            .arg("nouchg")
            .arg(&path)
            .status()
            .unwrap()
            .success()
    );
    let alias = dir.path().join("other-spelling");
    std::os::unix::fs::symlink(path.parent().unwrap(), &alias).unwrap();
    let before = std::fs::read(&path).unwrap();
    driver.export(id, &password_choices("copy"), &alias.join("original.pdf"));
    driver.run_for(Duration::from_millis(150));
    assert!(
        std::fs::read(&path).unwrap() == before,
        "the original was written through the alias"
    );
    assert!(!MupdfEngine.open(&path).unwrap().needs_password());
}

/// Pages picked out of a document with layers, out of order and more than
/// once (a printout's pages and copies), keep a hidden layer hidden.
#[test]
fn picked_pages_keep_a_hidden_layer_hidden() {
    let original = worksheet();
    for pages in [&[0][..], &[0, 0, 0], &[0, 0]] {
        let picked = prev_pdf::select_pages(&original, pages).unwrap();
        let document = MupdfEngine.open_bytes(&picked).unwrap();
        assert_eq!(document.page_count().unwrap(), pages.len());
        for page in 0..pages.len() {
            let display = document.display(page).unwrap();
            assert!(!display.search("Student worksheet").unwrap().is_empty());
        }
        assert_eq!(red(&drawn(&picked)), 0, "the answer showed for {pages:?}");
    }
}
