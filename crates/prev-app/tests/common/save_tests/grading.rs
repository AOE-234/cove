//! Read the file or its rendered pixels after the real writer runs.
use super::*;
use std::{fs, process::Command};

fn picture(
    svg: bool,
) -> (
    tempfile::TempDir,
    std::path::PathBuf,
    Driver,
    iced::window::Id,
) {
    let (dir, mut p) = png_in_folder(500, 400);
    let mut d = Driver::new();
    let w = if svg {
        p = dir.path().join("test.svg");
        fs::write(&p,"<svg xmlns='http://www.w3.org/2000/svg' width='500' height='400'><rect width='500' height='400' fill='white'/></svg>").unwrap();
        let open = d
            .prev
            .open_images(vec![(p.clone(), prev::image::window::Source::Svg)]);
        d.add(open);
        let w = *d.prev.windows.keys().next().unwrap();
        assert!(d.run_until(LIMIT, |d| {
            d.images(w).is_some_and(|v| v.shown_image().is_some())
        }));
        w
    } else {
        d.open(&p)
    };
    (dir, p, d, w)
}

fn put_grade(d: &mut Driver, w: iced::window::Id, grade: &str, sticky: bool, photo: bool) {
    use iced::widget::text_editor;
    let doc = d.prev.doc(w);
    for edit in [
        EditMessage::CreateContextText {
            page: 0,
            point: prev_pdf::geometry::Point::new(150., 150.),
            note: sticky,
        },
        EditMessage::TextAction(text_editor::Action::Edit(text_editor::Edit::Paste(
            std::sync::Arc::new(grade.into()),
        ))),
    ] {
        if photo {
            d.send_image(
                doc,
                prev::image::window::Message::Markup(0, prev::pdf::window::Message::Edit(edit)),
            );
        } else {
            d.send_edit(doc, edit);
        }
    }
    let v = if photo {
        d.images(w).unwrap().agent_markup().unwrap().1.unwrap()
    } else {
        d.viewer(w)
    };
    assert_eq!(v.edit.text.as_ref().unwrap().content.text(), grade);
}
#[test]
fn open_note_is_saved_without_closing_the_editor() {
    let (_dir, p) = form_in_folder();
    let (mut d, w) = Driver::timed(45).with_file(&p);
    put_grade(&mut d, w, "Grade98", true, false);
    assert!(d.run_until(LIMIT, |d| d.pdf(w).unwrap().share_status().saved > 0));
    assert!(qpdf_whole_file(&p).contains("Grade98"));
    assert!(d.viewer(w).edit.text.is_some());
    d.close_and_wait(w, LIMIT);
    assert!(qpdf_whole_file(&p).contains("Grade98"));
}
#[test]
fn symbols_survive_flattening_text_boxes_and_fields() {
    for grade in [
        "✓✔✕✖✗✘★☆☐☑☒",
        "H₂O CO₂ Ca²⁺ ⅓ ⅔",
        "₀₁₂₃₄₅₆₇₈₉₊₋⁰⁴⁵⁶⁷⁸⁹⁺⁻",
        "营养 ✓ 東京 あ ア 한글",
    ] {
        for field in [false, true] {
            let (dir, p) = form_in_folder();
            let (mut d, w) = Driver::new().with_file(&p);
            if field {
                click_field(&mut d, w, "name");
                type_text(&mut d, w, grade)
            } else {
                put_grade(&mut d, w, grade, false, false);
            }
            let flat = dir.path().join("flat.pdf");
            d.export(w, &[prev::pdf::window::ExportMessage::Flatten(true)], &flat);
            d.quit_and_wait(w, LIMIT);
            for file in [&p, &flat] {
                qpdf_check(file);
            }
            let out = Command::new("pdftotext")
                .arg(&flat)
                .arg("-")
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&out.stdout);
            assert!(fs::metadata(&p).unwrap().len() < 300_000);
            assert_eq!(
                text.split_whitespace().collect::<String>(),
                grade.replace(' ', ""),
                "field={field}"
            );
        }
    }
}
#[test]
fn missing_pdf_folder_is_named() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("drive");
    fs::create_dir(&folder).unwrap();
    let p = folder.join("paper.pdf");
    fs::write(&p, form_pdf()).unwrap();
    let (mut d, w) = Driver::new().with_file(&p);
    click_field(&mut d, w, "name");
    type_text(&mut d, w, "Score");
    fs::rename(folder, dir.path().join("away")).unwrap();
    d.send(prev::app::Message::CloseRequested(w));
    assert!(d.run_until(LIMIT, |d| d.pdf(w).is_some_and(|p| p.save_failed())));
    assert!(d.pdf(w).unwrap().notice().unwrap().contains("folder"));
}
#[test]
fn pending_export_keeps_a_new_file_through_extension_confirmation() {
    use prev::image::window::Message as I;
    for svg in [false, true] {
        let (dir, p, mut d, w) = picture(svg);
        let target = dir.path().join("output.jpg");
        d.export_photo_png(w, &target);
        let incoming = fs::read(&p).unwrap();
        replace_on_disk(&target, &incoming);
        d.send_image(d.prev.doc(w), I::ExportAsIs);
        d.quit_and_wait(w, LIMIT);
        assert!(fs::read(&target).unwrap() == incoming);
    }
}
#[test]
fn missing_markdown_folder_is_named() {
    use iced::widget::text_editor::{Action, Edit};
    use prev::markdown::Message as M;
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("drive");
    fs::create_dir(&folder).unwrap();
    let p = folder.join("work.md");
    fs::write(&p, "# Work").unwrap();
    let mut d = Driver::new();
    let (_, doc) = d.open_markdown(&p, LIMIT);
    d.send_markdown(doc, M::ToggleEdit);
    d.send_markdown(doc, M::EditAction(Action::Edit(Edit::Insert('!'))));
    fs::rename(folder, dir.path().join("away")).unwrap();
    d.send_markdown(doc, M::SaveEdit);
    assert!(d.run_until(LIMIT,|d|matches!(&d.prev.tab(doc).unwrap().content, Content::Document(file) if file.markdown.as_ref().unwrap().save_failed())));
    assert_eq!(
        fs::read_to_string(dir.path().join("away/work.md")).unwrap(),
        "# Work"
    );
    assert!(
        d.prev
            .markdown_mut(doc)
            .unwrap()
            .notice()
            .is_some_and(|n| n.contains("folder"))
    );
}
#[test]
fn photo_and_svg_marks_reach_the_pixels() {
    for svg in [true, false] {
        let (dir, _, mut d, w) = picture(svg);
        d.open_photo_markup(w, None, LIMIT);
        put_grade(&mut d, w, "✓₂⁺", false, true);
        let out = dir.path().join("out.png");
        d.export_photo_png(w, &out);
        d.quit_and_wait(w, LIMIT);
        let pic = ::image::open(&out).unwrap().to_rgb8();
        // The grade was put at 150, 150; an SVG goes out at twice its size.
        let scale = if svg { 2 } else { 1 };
        let marked = pic
            .enumerate_pixels()
            .filter(|(_, _, p)| *p != pic.get_pixel(0, 0))
            .map(|(x, y, _)| (x / scale, y / scale));
        let count = marked.clone().count() as u32;
        assert!(count > 60 * scale, "svg={svg}: {count} pixels");
        for (x, y) in marked {
            assert!(
                (150..180).contains(&x) && (150..170).contains(&y),
                "svg={svg}: {x}, {y}"
            );
        }
    }
}
#[test]
fn only_missing_glyphs_warn() {
    let (_dir, p) = form_in_folder();
    let (mut d, w) = Driver::new().with_file(&p);
    click_field(&mut d, w, "name");
    type_text(&mut d, w, "✓ CO₂");
    assert!(
        !d.pdf(w)
            .unwrap()
            .notice()
            .is_some_and(|n| n.contains("characters"))
    );
    type_text(&mut d, w, "🧪");
    assert!(
        d.pdf(w)
            .unwrap()
            .notice()
            .is_some_and(|n| n.contains("characters"))
    );
}
#[test]
fn text_pasted_as_a_new_box_is_saved_and_warns_like_typed_text() {
    for (pasted, warns) in [("\u{2713} 92", false), ("\u{1F9EA} 92", true)] {
        // Edit > Paste, then Paste from the page's right-click menu.
        let right_click = EditMessage::PasteOnPage {
            page: 0,
            point: prev_pdf::geometry::Point::new(150., 150.),
            clip: Box::new(prev::paste::Clip::Text(pasted.into())),
        };
        for paste in [EditMessage::PasteText(pasted.into(), None), right_click] {
            let (_dir, p) = form_in_folder();
            let (mut d, w) = Driver::timed(45).with_file(&p);
            let doc = d.prev.doc(w);
            d.send_edit(doc, paste);
            assert_eq!(
                d.pdf(w)
                    .unwrap()
                    .notice()
                    .is_some_and(|n| n.contains("characters")),
                warns,
                "{pasted}"
            );
            assert!(d.run_until(LIMIT, |_| qpdf_whole_file(&p).contains("FreeText")));
        }
    }
}
#[test]
fn scan_save_and_combine() {
    use prev::pdf::window::ExportMessage as Export;
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("two.pdf");
    blank_packet(&pdf, 2);
    let scan = dir.path().join("scan.tiff");
    let (mut d, w) = Driver::new().with_file(&pdf);
    d.export(
        w,
        &[
            Export::Format(prev::pdf::export::Format::Tiff),
            Export::Dpi(40.),
        ],
        &scan,
    );
    d.quit_and_wait(w, LIMIT);
    let original = fs::read(&scan).unwrap();
    let packet = prev::pdf::combine::combine_paths(
        std::slice::from_ref(&scan),
        prev_pdf::geometry::Size::new(612., 792.),
    )
    .unwrap();
    let output = dir.path().join("packet.pdf");
    fs::write(&output, packet.bytes).unwrap();
    assert_eq!(qpdf_run(&output, &["--show-npages"]), b"2\n");
    let (mut d, w) = Driver::new().with_file(&scan);
    let doc = d.prev.doc(w);
    d.edit_image(doc, prev::image::window::Edit::RotateRight);
    d.send(prev::app::Message::CloseRequested(w));
    assert!(d.run_until(LIMIT, |d| d.prev.save_state(doc)
        == prev::saving::SaveState::Failed));
    assert!(!d.closed.contains(&w));
    assert!(fs::read(&scan).unwrap() == original);
    let out = dir.path().join("page.png");
    d.send_image(
        doc,
        prev::image::window::Message::Unsaved(prev::pdf::window::UnsavedChoice::Cancel),
    );
    d.export_photo_png(w, &out);
    d.quit_and_wait(w, LIMIT);
    assert_eq!(image_size(&out), (440, 340));
    assert!(fs::read(scan).unwrap() == original);
}
#[test]
fn export_keeps_new_arrival() {
    use prev::pdf::{export::Format, window::ExportMessage as Export};
    for f in [Format::Pdf, Format::Png, Format::Tiff] {
        let (dir, p) = form_in_folder();
        let out = dir.path().join(format!("out.{}", f.extension()));
        let (mut d, w) = Driver::new().with_file(&p);
        let release = d.block_pdf_worker(w, LIMIT);
        d.export(w, &[Export::Format(f), Export::Dpi(40.)], &out);
        let incoming = b"student B";
        replace_on_disk(&out, incoming);
        release();
        d.quit_and_wait(w, LIMIT);
        assert!(fs::read(out).unwrap() == incoming);
    }
}
#[test]
fn changed_source_does_not_supply_another_students_caption() {
    use prev_image::metadata::set_description_and_keywords;
    let (dir, p) = png_in_folder(500, 400);
    let (mut d, w) = Driver::new().with_file(&p);
    d.open_photo_markup(w, None, LIMIT);
    put_grade(&mut d, w, "99", false, true);
    let replacement =
        set_description_and_keywords(fs::read(&p).unwrap(), Some("Other student"), &[]).unwrap();
    replace_on_disk(&p, &replacement);
    let out = dir.path().join("copy.png");
    d.export_photo_png(w, &out);
    d.quit_and_wait(w, LIMIT);
    assert!(fs::read(&p).unwrap() == replacement);
    let copied = fs::read(&out).unwrap();
    assert_ne!(
        prev_image::metadata::read(&copied).description.as_deref(),
        Some("Other student")
    );
    assert!(!copied.windows(13).any(|s| s == b"Other student"));
    assert!(
        ::image::open(&out)
            .unwrap()
            .to_rgb8()
            .pixels()
            .any(|px| px.0 != [200, 30, 30])
    );
}
#[test]
fn undo_removes_an_idle_grade_from_disk_with_the_caret_still_in_place() {
    let (_dir, p) = form_in_folder();
    let (mut d, w) = Driver::timed(40).with_file(&p);
    put_grade(&mut d, w, "Grade98", false, false);
    let orig = d.viewer(w).edit.text.as_ref().unwrap().content.cursor();
    assert!(d.run_until(LIMIT, |d| d.pdf(w).unwrap().share_status().saved > 0));
    assert_eq!(
        orig,
        d.viewer(w).edit.text.as_ref().unwrap().content.cursor()
    );
    assert!(qpdf_whole_file(&p).contains("Grade98"));
    d.send_edit(d.prev.doc(w), EditMessage::Undo);
    assert!(d.run_until(LIMIT, |d| d.pdf(w).unwrap().share_status().saved > 1));
    assert!(!qpdf_whole_file(&p).contains("Grade98"));
    d.close_and_wait(w, LIMIT);
    assert!(!qpdf_whole_file(&p).contains("Grade98"));
}

#[test]
fn svg_save_with_a_sticky_note_keeps_the_draft_until_export_is_confirmed() {
    let (dir, p, mut d, w) = picture(true);
    let before = fs::read(&p).unwrap();
    d.open_photo_markup(w, None, LIMIT);
    put_grade(&mut d, w, "Keep these words", true, true);
    let doc = d.prev.doc(w);
    for action in [
        image_window::Message::Save,
        image_window::Message::QuickExportSvg2x,
    ] {
        d.send_image(doc, action);
        assert!(d.images(w).unwrap().blocks_title_bar_drag());
        d.send_image(doc, image_window::Message::ExportCancel);
    }
    assert!(d.images(w).unwrap().has_unexported_markup());
    assert!(!dir.path().join("test (Marked Up).png").exists());
    assert_eq!(fs::read(&p).unwrap(), before);
}

#[test]
fn sixteen_bit_scan_is_not_reduced_by_rotation() {
    for ext in ["png", "tiff"] {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join(format!("scan.{ext}"));
        ::image::ImageBuffer::from_fn(512, 16, |x, _| {
            ::image::Rgb([(x as u16) * 95, 17845, 21432])
        })
        .save(&p)
        .unwrap();
        let original = fs::read(&p).unwrap();
        let (mut d, w) = Driver::new().with_file(&p);
        let doc = d.prev.doc(w);
        d.edit_image(doc, image_window::Edit::RotateRight);
        d.send(Message::CloseRequested(w));
        assert!(d.run_until(LIMIT, |d| d.prev.save_state(doc) == SaveState::Failed));
        assert!(fs::read(&p).unwrap() == original);
    }
}

#[test]
fn live_field_after_idle_can_be_revised_and_undone() {
    let (_dir, p) = form_in_folder();
    let (mut d, w) = Driver::timed(45).with_file(&p);
    let doc = d.prev.doc(w);
    click_field(&mut d, w, "name");
    for grade in ["A 97", "B 89"] {
        type_text(&mut d, w, grade);
        let generation = d.pdf(w).unwrap().edits();
        assert!(
            d.run_until(LIMIT, |d| d.pdf(w).unwrap().share_status().saved
                >= generation)
        );
        assert_eq!(qpdf_fields(&p)[0].2, grade);
    }
    d.send_edit(doc, EditMessage::CommitField);
    assert!(d.run_until(LIMIT, |d| !d.viewer(w).has_edits_in_flight()));
    d.send_edit(doc, EditMessage::Undo);
    d.close_and_wait(w, LIMIT);
    assert_eq!(qpdf_fields(&p)[0].2, "");
}

#[test]
fn independent_reader_draws_distinct_grades_on_blank_paper() {
    let mut drawings = std::collections::HashSet::new();
    for symbol in "✓✔✕✖✗✘★☆☐☑☒₂⁺⅔营养東あ한".chars() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("blank.pdf");
        blank_packet(&p, 1);
        let (mut d, w) = Driver::new().with_file(&p);
        put_grade(&mut d, w, &symbol.to_string(), false, false);
        d.close_and_wait(w, LIMIT);
        let page = pdftoppm_rgb(&p);
        let ink: Vec<_> = page
            .enumerate_pixels()
            .filter(|(_, _, p)| p.0 != [255; 3])
            .map(|(x, y, p)| (x, y, p.0))
            .collect();
        assert!(
            !ink.is_empty() && drawings.insert(ink),
            "missing or repeated glyph for {symbol}"
        );
    }
}

#[test]
fn idle_grade_preserves_the_digitally_signed_bytes() {
    let signed = include_bytes!("../../../../prev-pdf/tests/common/signed.pdf");
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("signed.pdf");
    fs::write(&p, signed).unwrap();
    let (mut d, w) = Driver::timed(45).with_file(&p);
    put_grade(&mut d, w, "Grade98", false, false);
    assert!(d.run_until(LIMIT, |d| d.pdf(w).unwrap().share_status().saved > 0));
    assert!(
        fs::read(&p).unwrap().starts_with(signed),
        "idle save rewrote the signed revision"
    );
    assert!(qpdf_whole_file(&p).contains("Grade98"));
    d.close_and_wait(w, LIMIT);
    assert!(fs::read(&p).unwrap().starts_with(signed));
    qpdf_check(&p);
}

#[test]
fn idle_grade_keeps_the_original_password() {
    let (_dir, p) = form_in_folder();
    fs::write(&p, protect_pdf(&fs::read(&p).unwrap(), "secret")).unwrap();
    let mut d = Driver::timed(50);
    let w = d.open_locked(&p, "secret");
    click_field(&mut d, w, "name");
    type_text(&mut d, w, "Score95");
    assert!(d.run_until(LIMIT, |d| d.pdf(w).unwrap().share_status().saved > 0));
    assert!(
        String::from_utf8_lossy(&qpdf_run(&p, &["--password=secret", "--show-encryption"]))
            .contains("Supplied password")
    );
    let out = qpdf_run(
        &p,
        &["--password=secret", "--json=2", "--json-key=acroform"],
    );
    assert!(String::from_utf8_lossy(&out).contains("Score95"));
    d.close_and_wait(w, LIMIT);
}

#[test]
fn missing_photo_folder_is_named() {
    let (dir, source) = png_in_folder(140, 80);
    let folder = dir.path().join("drive");
    fs::create_dir(&folder).unwrap();
    let p = folder.join("scan.png");
    fs::rename(&source, &p).unwrap();
    let original = fs::read(&p).unwrap();
    let (mut d, w) = Driver::new().with_file(&p);
    let doc = d.prev.doc(w);
    d.edit_image(doc, image_window::Edit::RotateRight);
    fs::rename(folder, dir.path().join("away")).unwrap();
    d.send(Message::CloseRequested(w));
    assert!(d.run_until(LIMIT, |d| d.prev.save_state(doc) == SaveState::Failed));
    assert!(
        d.images(w)
            .unwrap()
            .notice_iter()
            .any(|text| text.contains("folder")),
        "{:?}",
        d.images(w).unwrap().notices()
    );
    assert_eq!(
        fs::read(dir.path().join("away/scan.png")).unwrap(),
        original
    );
}

#[test]
fn applying_redactions_closes_the_markup_menu() {
    let (_dir, path) = form_in_folder();
    let (mut driver, id) = Driver::new().with_file(&path);
    let doc = driver.prev.doc(id);
    driver.send_pdf(
        doc,
        pdf_window::Message::Overflow(Some(pdf_window::Bar::Markup)),
    );
    assert!(driver.pdf(id).unwrap().overflow_shown());
    driver.send_pdf(doc, pdf_window::Message::ConfirmRedactions(true));
    assert!(!driver.pdf(id).unwrap().overflow_shown());
}
