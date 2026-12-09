use super::*;

const LINES: &str = "<< /Type /Annot /Subtype /Highlight /NM (three-lines) /Rect [46 225 296 350] /QuadPoints [46.125 350 296 350 46.125 329 296 329 46 298 296 298 46 277 296 277 46.375 246 296 246 46.375 225 296 225] /C [1 .85 .16] /CA .8 /T (Instructor) /Contents (Review these lines.) /CreationDate (D:20200101090000Z) /M (D:20200102090000Z) /Popup 6 0 R >>";
const POPUP: &str = "<< /Type /Annot /Subtype /Popup /NM (comment) /Rect [300 277 330 318] /Parent 5 0 R /Open false >>";
const WORDS: &[u8] = b"BT /Helv 15 Tf 47 380 Td (Reading exercise) Tj /Helv 12 Tf 0 -44 Td (First line: identify the claim.) Tj 0 -52 Td (Second line: check the evidence.) Tj 0 -52 Td (Third line: explain the conclusion.) Tj ET";

fn sample(subtype: &str) -> (tempfile::TempDir, PathBuf) {
    fixture_with_content(&[&LINES.replace("/Highlight", subtype), POPUP], WORDS)
}

fn setting(driver: &mut Driver, id: window::Id, value: ToolSetting) {
    edit(driver, id, EditMessage::ToolSetting(value, false));
}

fn quads(annotation: &Annotation) -> &[prev_pdf::geometry::Quad] {
    match &annotation.kind {
        Kind::Markup { quads, .. } => quads,
        _ => panic!("expected a text markup"),
    }
}

fn verify_trim(original: &Annotation, trimmed: &Annotation) {
    let old = quads(original);
    let next = quads(trimmed);
    assert_eq!(next.len(), 4);
    assert_eq!([next[0], next[3]], [old[0], old[2]]);
    assert_eq!(next[1].ul, old[1].ul);
    assert_eq!(next[2].lr, old[1].lr);
    assert!(next[1].ur.x < 185. && next[2].ul.x > 190.);
    assert_eq!(trimmed.id, original.id);
    assert_eq!(trimmed.author, original.author);
    assert_eq!(trimmed.contents, original.contents);
    assert_eq!(trimmed.style, original.style);
    for q in next {
        for point in [q.ul, q.ur, q.ll, q.lr] {
            assert!(trimmed.rect.contains(point));
        }
    }
}

/// These independent PDF utilities are optional for portable test runs.
fn verify_external_readers(path: &Path) {
    use std::process::Command;
    if let Ok(check) = Command::new("qpdf").arg("--check").arg(path).output() {
        assert!(
            check.status.success(),
            "{}",
            String::from_utf8_lossy(&check.stderr)
        );
    }
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().join("page");
    if let Ok(render) = Command::new("pdftoppm")
        .args(["-png", "-singlefile", "-r", "144"])
        .arg(path)
        .arg(&prefix)
        .output()
    {
        assert!(
            render.status.success(),
            "{}",
            String::from_utf8_lossy(&render.stderr)
        );
        let page = ::image::open(prefix.with_extension("png"))
            .unwrap()
            .to_rgb8();
        // Samples lie above the letter shapes, inside the original yellow band.
        for (x, y) in [
            (100, 125),
            (220, 125),
            (85, 75),
            (85, 180),
            (48, 73),
            (48, 177),
        ] {
            let [red, green, blue] = page.get_pixel(2 * x, 2 * y).0;
            assert!(red > 220 && green > 175 && blue < 120);
        }
        // A highlight that never had an appearance is drawn exactly at its
        // pieces: no rounded ends spill past the quads into the margin.
        for (x, y) in [(44, 73), (44, 177)] {
            assert_eq!(page.get_pixel(2 * x, 2 * y).0, [255; 3], "end at {x}, {y}");
        }
        for x in 177..205 {
            assert_eq!(
                page.get_pixel(2 * x, 250).0,
                [255; 3],
                "surviving ink at {x}"
            );
        }
    }
}

fn verify_pdf_dictionary(path: &Path, original_path: &Path) {
    let pdf = PdfDocument::open(path.to_str().unwrap()).unwrap();
    let original = PdfDocument::open(original_path.to_str().unwrap()).unwrap();
    let page = pdf.load_pdf_page(0).unwrap();
    let before_page = original.load_pdf_page(0).unwrap();
    let object = page.annotations().next().unwrap().object();
    let before = before_page.annotations().next().unwrap().object();
    for key in ["NM", "T", "Contents", "CreationDate", "C", "CA", "Popup"] {
        assert_eq!(
            object.get_dict(key).unwrap().unwrap().to_string(),
            before.get_dict(key).unwrap().unwrap().to_string(),
            "{key}"
        );
    }
    assert_ne!(
        object.get_dict("M").unwrap().unwrap().as_string().unwrap(),
        "D:20200102090000Z"
    );
    let coords = object.get_dict("QuadPoints").unwrap().unwrap();
    let old = before.get_dict("QuadPoints").unwrap().unwrap();
    for (new, prior) in (0..8).zip(0..8).chain((24..32).zip(16..24)) {
        assert_eq!(
            coords.get_array(new).unwrap().unwrap().to_string(),
            old.get_array(prior).unwrap().unwrap().to_string()
        );
    }
    let rect = object.get_dict("Rect").unwrap().unwrap();
    let [left, bottom, right, top] =
        [0, 1, 2, 3].map(|i| rect.get_array(i).unwrap().unwrap().as_float().unwrap());
    assert!((36. ..=46.).contains(&left) && (296. ..=306.).contains(&right));
    assert_eq!([bottom, top], [225., 350.]);
    let popup = object.get_dict("Popup").unwrap().unwrap();
    assert_eq!(
        popup
            .get_dict("Parent")
            .unwrap()
            .unwrap()
            .as_indirect()
            .unwrap(),
        5
    );
    let form = object
        .get_dict("AP")
        .unwrap()
        .unwrap()
        .get_dict("N")
        .unwrap()
        .unwrap();
    assert!(form.is_stream().unwrap());
    assert!(!form.read_stream().unwrap().is_empty());
}

#[test]
fn text_eraser_switch_protects_all_styles_and_each_mode_edits_the_saved_pdf() {
    for subtype in ["/Highlight", "/Underline", "/StrikeOut", "/Squiggly"] {
        let (_dir, path) = sample(subtype);
        let original = MupdfEngine
            .open(&path)
            .unwrap()
            .annotations(0)
            .unwrap()
            .remove(0);
        let bytes = std::fs::read(&path).unwrap();
        let baseline = _dir.path().join("baseline.pdf");
        std::fs::write(&baseline, &bytes).unwrap();
        let mut driver = Driver::new();
        let id = setup(&mut driver, &path, "three-lines");
        let snapshot = |path: &Path, name: &str| {
            if subtype == "/Highlight" {
                evidence(path, name);
            }
        };
        snapshot(&path, "before.pdf");
        eraser(&mut driver, id, CircleSize::Medium);
        for mode in [EraserMode::Circle, EraserMode::Object] {
            setting(&mut driver, id, ToolSetting::EraserMode(mode));
            sweep(&mut driver, id, (184., 128.), (197., 142.), true);
            let viewer = driver.pdf(id).unwrap().viewer().unwrap();
            assert!(viewer.edit.lift.is_none());
            assert!(!viewer.edit.history.can_undo());
        }
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        snapshot(&path, "switch-off.pdf");
        setting(&mut driver, id, ToolSetting::EraseHighlights(true));
        setting(&mut driver, id, ToolSetting::EraserMode(EraserMode::Circle));
        sweep(&mut driver, id, (184., 128.), (197., 142.), false);
        // This save driver declines GPU allocations. The visual audit waits for
        // the real uploaded background and checks the live survivor geometry.
        assert!(driver.pdf(id).unwrap().viewer().unwrap().circle_erasing());
        let (x, y) = point(&driver, id, 197., 142.);
        view(&mut driver, id, PdfMessage::Release { x, y });
        written(&mut driver, id, &path, |marks| {
            marks.first().is_some_and(|a| quads(a).len() == 4)
        });
        let new = MupdfEngine
            .open(&path)
            .unwrap()
            .annotations(0)
            .unwrap()
            .remove(0);
        verify_trim(&original, &new);
        verify_pdf_dictionary(&path, &baseline);
        if subtype == "/Highlight" {
            verify_external_readers(&path);
        }
        snapshot(&path, "circle-on.pdf");
        edit(&mut driver, id, EditMessage::Undo);
        written(&mut driver, id, &path, |marks| {
            marks[0].kind == original.kind
        });
        edit(&mut driver, id, EditMessage::Redo);
        written(&mut driver, id, &path, |marks| marks[0].kind == new.kind);
        setting(&mut driver, id, ToolSetting::EraserMode(EraserMode::Object));
        click(&mut driver, id, 90., 80.);
        written(&mut driver, id, &path, |marks| marks.is_empty());
        snapshot(&path, "object-on.pdf");
        edit(&mut driver, id, EditMessage::Undo);
        written(&mut driver, id, &path, |marks| {
            marks.first().is_some_and(|a| a.kind == new.kind)
        });
    }
}

#[test]
fn text_eraser_delivers_the_trim_through_close_quit_export_and_share() {
    let mut commands = vec!["close", "quit", "export"];
    if cfg!(target_os = "macos") {
        commands.push("share");
    }
    for command in commands {
        let (dir, path) = sample("/Highlight");
        let other = dir.path().join("other.pdf");
        std::fs::copy(&path, &other).unwrap();
        let untouched = std::fs::read(&other).unwrap();
        let original = MupdfEngine
            .open(&path)
            .unwrap()
            .annotations(0)
            .unwrap()
            .remove(0);
        let mut driver = Driver::new();
        let _other = driver.open(&other);
        let id = setup(&mut driver, &path, "three-lines");
        driver.send(Message::WindowFocused(id));
        eraser(&mut driver, id, CircleSize::Medium);
        setting(&mut driver, id, ToolSetting::EraseHighlights(true));
        sweep(
            &mut driver,
            id,
            (184., 128.),
            (197., 142.),
            command != "close",
        );
        let copy = dir.path().join("export.pdf");
        match command {
            "close" => driver.send(Message::CloseRequested(id)),
            "quit" => driver.quit(id),
            "export" => driver.export(id, &[], &copy),
            #[cfg(target_os = "macos")]
            "share" => driver.send(Message::External(External::SaveForShare)),
            _ => unreachable!(),
        }
        assert!(
            driver.run_until(WAIT, |d| match command {
                "close" => d.closed.contains(&id),
                "quit" => d.exited,
                "export" => copy.is_file(),
                "share" => d.prev.share_wait.is_none(),
                _ => unreachable!(),
            }),
            "{command}"
        );
        verify_trim(
            &original,
            &MupdfEngine.open(&path).unwrap().annotations(0).unwrap()[0],
        );
        if command == "export" {
            verify_trim(
                &original,
                &MupdfEngine.open(&copy).unwrap().annotations(0).unwrap()[0],
            );
            evidence(&copy, "export.pdf");
        }
        assert_eq!(std::fs::read(other).unwrap(), untouched);
    }
}

#[test]
fn text_eraser_one_fast_swipe_revisits_overlapping_marks_and_undo_restores_both() {
    let second = HIGHLIGHT.replace("(highlight)", "(second)");
    let (_dir, path) = fixture(&[HIGHLIGHT, &second]);
    let original = MupdfEngine.open(&path).unwrap().annotations(0).unwrap();
    let mut driver = Driver::new();
    let id = setup(&mut driver, &path, "highlight");
    eraser(&mut driver, id, CircleSize::Small);
    setting(&mut driver, id, ToolSetting::EraseHighlights(true));
    // No worker replies between pointer events. The first sample hits both
    // annotations, then the sweep extends the cut to their far ends.
    sweep(&mut driver, id, (78., 139.), (126., 139.), true);
    written(&mut driver, id, &path, |marks| marks.is_empty());
    evidence(&path, "circle-fully-erased.pdf");
    edit(&mut driver, id, EditMessage::Undo);
    written(&mut driver, id, &path, |marks| marks == original);
    edit(&mut driver, id, EditMessage::Redo);
    written(&mut driver, id, &path, |marks| marks.is_empty());
}

#[test]
fn text_eraser_switch_reaches_another_window_and_a_restarted_app() {
    let (dir, path) = sample("/Highlight");
    let other = dir.path().join("other.pdf");
    std::fs::copy(&path, &other).unwrap();
    let prefs = dir.path().join("settings.toml");
    let mut driver = Driver::new();
    driver.prev.settings_path = Some(prefs.clone());
    let first = driver.open(&path);
    let second = driver.open(&other);
    setting(&mut driver, first, ToolSetting::EraseHighlights(true));
    assert!(driver.run_until(WAIT, |d| {
        d.pdf(second)
            .unwrap()
            .viewer()
            .unwrap()
            .edit
            .tools
            .erase_highlights
    }));
    let loaded = Settings::load_from(&prefs).unwrap();
    let mut restarted = Driver::new();
    restarted.prev = Prev::with_settings(loaded, Some(prefs), None, None);
    let reopened = restarted.open(&path);
    assert!(
        restarted
            .pdf(reopened)
            .unwrap()
            .viewer()
            .unwrap()
            .edit
            .tools
            .erase_highlights
    );
}
