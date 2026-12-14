//! Annotations and form fields written through the engine read back the
//! same in MuPDF, and render in Poppler, so other viewers see them.

use crate::common;

use std::path::Path;
use std::sync::Arc;

use prev_pdf::annotation::{
    Annotation, Field, FieldKind, Kind, LineEnd, Rgb, StampContent, TextMarkup, TextRun, new_id,
};
use prev_pdf::engine::{Bitmap, Document, Engine};
use prev_pdf::geometry::{PixelRect, Point, Quad, Rect};
use prev_pdf::mupdf_engine::MupdfEngine;

fn open(bytes: &[u8]) -> (tempfile::TempDir, Box<dyn Document>) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.pdf");
    std::fs::write(&path, bytes).unwrap();
    let document = MupdfEngine.open(&path).unwrap();
    (dir, document)
}

fn reopen(document: &mut Box<dyn Document>) -> (tempfile::TempDir, Box<dyn Document>, Vec<u8>) {
    let bytes = document.save().unwrap();
    let (dir, reopened) = open(&bytes);
    (dir, reopened, bytes)
}

#[test]
fn typing_in_one_copy_preserves_the_other_open_copy() {
    let bytes = common::form_fixture();
    let (_original_dir, original) = open(&bytes);
    let (_editing_dir, mut editing) = open(&bytes);
    let area = PixelRect {
        x: 50,
        y: 60,
        width: 290,
        height: 100,
    };
    let before = original.display(0).unwrap().render(1., area).unwrap();
    let mut note = Annotation::new(new_id(), Kind::FreeText, Rect::new(72., 130., 270., 165.));
    note.contents = "Reviewed this page".into();
    editing.add_annotation(0, &note, None).unwrap();

    let saved = editing.save().unwrap();
    let full = editing.export(&Default::default()).unwrap();
    for output in [saved, full] {
        let (_dir, reopened) = open(&output);
        let notes = reopened.annotations(0).unwrap();
        assert!(
            notes
                .iter()
                .any(|n| n.id == note.id && n.contents == note.contents)
        );
    }
    assert!(
        original
            .annotations(0)
            .unwrap()
            .iter()
            .all(|n| n.id != note.id)
    );
    let after = original.display(0).unwrap().render(1., area).unwrap();
    assert_eq!(before, after);
}

const RED: Rgb = Rgb::new(1.0, 0.0, 0.0);
const BLUE: Rgb = Rgb::new(0.0, 0.0, 1.0);

fn every_kind() -> Vec<Annotation> {
    let line = Quad::from(Rect::new(72.0, 72.0, 300.0, 97.0));
    let mut annotations = vec![
        Annotation::new(
            new_id(),
            Kind::Markup {
                style: TextMarkup::Highlight,
                quads: vec![line],
            },
            line.bounds(),
        ),
        Annotation::new(
            new_id(),
            Kind::Markup {
                style: TextMarkup::StrikeOut,
                quads: vec![line],
            },
            line.bounds(),
        ),
        Annotation::new(
            new_id(),
            Kind::Ink(vec![vec![
                Point::new(80.0, 300.0),
                Point::new(120.0, 340.0),
                Point::new(160.0, 300.0),
            ]]),
            Rect::new(80.0, 300.0, 160.0, 340.0),
        ),
        Annotation::new(
            new_id(),
            Kind::Square,
            Rect::new(400.0, 100.0, 500.0, 160.0),
        ),
        Annotation::new(
            new_id(),
            Kind::Circle,
            Rect::new(400.0, 200.0, 500.0, 260.0),
        ),
        Annotation::new(
            new_id(),
            Kind::Line {
                start: Point::new(400.0, 300.0),
                end: Point::new(500.0, 340.0),
                endings: (LineEnd::None, LineEnd::ClosedArrow),
            },
            Rect::new(400.0, 300.0, 500.0, 340.0),
        ),
        Annotation::new(
            new_id(),
            Kind::Polygon(vec![
                Point::new(420.0, 600.0),
                Point::new(480.0, 600.0),
                Point::new(450.0, 650.0),
            ]),
            Rect::new(420.0, 600.0, 480.0, 650.0),
        ),
        Annotation::new(
            new_id(),
            Kind::FreeText,
            Rect::new(72.0, 700.0, 300.0, 740.0),
        ),
        Annotation::new(new_id(), Kind::Note, Rect::new(560.0, 72.0, 580.0, 92.0)),
    ];
    for annotation in &mut annotations {
        annotation.contents = format!("{:?}", std::mem::discriminant(&annotation.kind));
        annotation.subject = Some("Test".into());
    }
    annotations[3].style.fill = Some(BLUE);
    annotations[3].style.dashed = true;
    annotations[7].contents = "Hello from prev".into();
    annotations[7].style.font_size = 18.0;
    annotations[7].style.text_color = BLUE;
    annotations
}

#[test]
fn every_kind_round_trips() {
    let (_dir, mut document) = open(&common::form_fixture());
    let written = every_kind();
    for annotation in &written {
        document.add_annotation(0, annotation, None).unwrap();
    }
    let (_dir, reopened, _) = reopen(&mut document);
    let read = reopened.annotations(0).unwrap();
    assert_eq!(read.len(), written.len());
    for expected in &written {
        let found = read
            .iter()
            .find(|annotation| annotation.id == expected.id)
            .unwrap_or_else(|| panic!("{:?} missing", expected.kind));
        assert_eq!(
            std::mem::discriminant(&found.kind),
            std::mem::discriminant(&expected.kind)
        );
        assert_eq!(found.contents, expected.contents);
        assert_eq!(found.subject.as_deref(), Some("Test"));
        if !matches!(expected.kind, Kind::Markup { .. } | Kind::Note) {
            assert_eq!(found.style.color, Some(Rgb::new(0.9, 0.1, 0.1)));
        }
    }
    let square = read.iter().find(|a| a.kind == Kind::Square).unwrap();
    assert_eq!(square.style.fill, Some(BLUE));
    assert!(square.style.dashed);
    let text = read.iter().find(|a| a.kind == Kind::FreeText).unwrap();
    assert_eq!(text.style.font_size, 18.0);
    assert_eq!(text.style.text_color, BLUE);
    let line = read
        .iter()
        .find(|a| matches!(a.kind, Kind::Line { .. }))
        .unwrap();
    let Kind::Line { endings, .. } = line.kind else {
        unreachable!()
    };
    assert_eq!(endings.1, LineEnd::ClosedArrow);
}

#[test]
fn updates_move_and_restyle() {
    let (_dir, mut document) = open(&common::form_fixture());
    let square = Annotation::new(
        new_id(),
        Kind::Square,
        Rect::new(100.0, 100.0, 200.0, 150.0),
    );
    document.add_annotation(0, &square, None).unwrap();
    let mut moved = square.translated(50.0, 200.0);
    moved.style.color = Some(BLUE);
    moved.style.line_width = 5.0;
    document.update_annotation(0, &moved, None).unwrap();
    let read = document.annotations(0).unwrap();
    let found = read.iter().find(|a| a.id == square.id).unwrap();
    let close = |a: f32, b: f32| (a - b).abs() < 3.0;
    assert!(
        close(found.rect.x0, 150.0) && close(found.rect.y0, 300.0),
        "{:?}",
        found.rect
    );
    assert_eq!(found.style.color, Some(BLUE));
    assert_eq!(found.style.line_width, 5.0);
}

#[test]
fn removal_can_be_undone_exactly() {
    let (_dir, mut document) = open(&common::form_fixture());
    let mut circle = Annotation::new(
        new_id(),
        Kind::Circle,
        Rect::new(100.0, 100.0, 200.0, 150.0),
    );
    circle.contents = "keep me".into();
    document.add_annotation(0, &circle, None).unwrap();
    let removed = document.remove_annotation(0, &circle.id).unwrap();
    assert!(document.annotations(0).unwrap().is_empty());
    document.restore_annotation(0, &removed).unwrap();
    let (_dir, reopened, _) = reopen(&mut document);
    let read = reopened.annotations(0).unwrap();
    assert_eq!(read.len(), 1);
    assert_eq!(read[0].id, circle.id);
    assert_eq!(read[0].contents, "keep me");
}

#[test]
fn restoring_removed_annotation_preserves_drawing_order() {
    let (_dir, mut document) = open(&common::form_fixture());
    let mut white_box = Annotation::new(
        "white-box",
        Kind::Square,
        Rect::new(100.0, 100.0, 260.0, 200.0),
    );
    white_box.style.color = Some(Rgb::new(0.8, 0.8, 0.8));
    white_box.style.fill = Some(Rgb::new(1.0, 1.0, 1.0));
    white_box.style.line_width = 1.0;

    let mut red_check = Annotation::new(
        "red-check",
        Kind::Ink(vec![vec![
            Point::new(140.0, 150.0),
            Point::new(165.0, 175.0),
            Point::new(205.0, 125.0),
        ]]),
        Rect::new(140.0, 125.0, 205.0, 175.0),
    );
    red_check.style.color = Some(RED);
    red_check.style.line_width = 4.0;

    document.add_annotation(0, &white_box, None).unwrap();
    document.add_annotation(0, &red_check, None).unwrap();

    let area = PixelRect {
        x: 130,
        y: 115,
        width: 85,
        height: 70,
    };
    let is_red = |px: [u8; 4]| px[0] > 180 && px[1] < 90 && px[2] < 90;
    let before_red = count_pixels(document.as_ref(), area, is_red);
    assert!(before_red > 100, "red check before erase: {before_red}");

    let removed = document.remove_annotation(0, &white_box.id).unwrap();
    document.restore_annotation(0, &removed).unwrap();

    let (_dir, reopened, bytes) = reopen(&mut document);
    let ids: Vec<_> = reopened
        .annotations(0)
        .unwrap()
        .into_iter()
        .map(|a| a.id)
        .collect();
    assert_eq!(ids, vec!["white-box", "red-check"]);

    let after_red = count_pixels(reopened.as_ref(), area, is_red);
    assert!(
        after_red > 100,
        "red check hidden after restore: {after_red} (was {before_red})"
    );
    if let Some(page) = poppler_render(&bytes) {
        let poppler_red = (115..185)
            .flat_map(|y| (130..215).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let [r, g, b] = page.at(x, y);
                r > 180 && g < 90 && b < 90
            })
            .count();
        assert!(
            poppler_red > 100,
            "red check hidden in Poppler after restore: {poppler_red}"
        );
    }

    // Multiple removals restored in reverse order keep every position intact.
    let c = Annotation::new("third", Kind::Circle, Rect::new(300.0, 100.0, 340.0, 140.0));
    let d = Annotation::new(
        "fourth",
        Kind::Circle,
        Rect::new(360.0, 100.0, 400.0, 140.0),
    );
    document.add_annotation(0, &c, None).unwrap();
    document.add_annotation(0, &d, None).unwrap();
    let rm_second = document.remove_annotation(0, "red-check").unwrap();
    let rm_fourth = document.remove_annotation(0, "fourth").unwrap();
    let rm_first = document.remove_annotation(0, "white-box").unwrap();
    document.restore_annotation(0, &rm_first).unwrap();
    document.restore_annotation(0, &rm_fourth).unwrap();
    document.restore_annotation(0, &rm_second).unwrap();
    let (_dir, reopened, _) = reopen(&mut document);
    let ids: Vec<_> = reopened
        .annotations(0)
        .unwrap()
        .into_iter()
        .map(|a| a.id)
        .collect();
    assert_eq!(ids, vec!["white-box", "red-check", "third", "fourth"]);
}

#[test]
fn restoring_removed_note_restores_its_popup_in_order() {
    let annots_summary = |bytes: &[u8]| -> Vec<(i32, String)> {
        let raw = mupdf::pdf::PdfDocument::from_bytes(bytes).unwrap();
        let page = raw.load_pdf_page(0).unwrap();
        let Some(annots) = page.object().get_dict("Annots").unwrap() else {
            return Vec::new();
        };
        let count = annots.len().unwrap();
        (0..count as i32)
            .map(|i| {
                let entry = annots.get_array(i).unwrap().unwrap();
                let xref = entry.as_indirect().unwrap();
                let subtype = String::from_utf8(
                    entry
                        .get_dict("Subtype")
                        .unwrap()
                        .unwrap()
                        .as_name()
                        .unwrap(),
                )
                .unwrap();
                (xref, subtype)
            })
            .collect()
    };

    let (_dir, mut document) = open(&common::form_fixture());
    let mut note = Annotation::new(
        "note-with-popup",
        Kind::Note,
        Rect::new(100.0, 120.0, 114.0, 134.0),
    );
    note.contents = "Score 8/10\nShow units.".into();
    document.add_annotation(0, &note, None).unwrap();

    let before_bytes = document.save().unwrap();
    let before = annots_summary(&before_bytes);
    assert!(
        before.iter().any(|(_, kind)| kind == "Text")
            && before.iter().any(|(_, kind)| kind == "Popup"),
        "expected Text and Popup in /Annots: {before:?}"
    );

    let removed = document.remove_annotation(0, "note-with-popup").unwrap();
    let after_remove = annots_summary(&document.save().unwrap());
    assert!(
        after_remove
            .iter()
            .all(|(_, kind)| kind != "Text" && kind != "Popup"),
        "expected Text and Popup removed: {after_remove:?}"
    );

    document.restore_annotation(0, &removed).unwrap();
    let after_restore = annots_summary(&document.save().unwrap());
    assert_eq!(after_restore, before);

    // Repeat removal + restoration to confirm Redo -> Undo stays exact.
    let removed_again = document.remove_annotation(0, "note-with-popup").unwrap();
    assert_eq!(annots_summary(&document.save().unwrap()), after_remove);
    document.restore_annotation(0, &removed_again).unwrap();
    assert_eq!(annots_summary(&document.save().unwrap()), before);

    // Also test a page where the Popup entry precedes its parent Text entry.
    let raw = mupdf::pdf::PdfDocument::from_bytes(&before_bytes).unwrap();
    {
        let page = raw.load_pdf_page(0).unwrap();
        let mut annots = page.object().get_dict("Annots").unwrap().unwrap();
        let text_idx = before.iter().position(|(_, k)| k == "Text").unwrap() as i32;
        let popup_idx = before.iter().position(|(_, k)| k == "Popup").unwrap() as i32;
        let text_ref = annots.get_array(text_idx).unwrap().unwrap();
        let popup_ref = annots.get_array(popup_idx).unwrap().unwrap();
        annots.array_put(text_idx, popup_ref).unwrap();
        annots.array_put(popup_idx, text_ref).unwrap();
    }
    let mut swapped_bytes = Vec::new();
    raw.write_to(&mut swapped_bytes).unwrap();
    let swapped_before = annots_summary(&swapped_bytes);
    assert_ne!(swapped_before, before);
    let (_dir, mut swapped_doc) = open(&swapped_bytes);
    let removed_swapped = swapped_doc.remove_annotation(0, "note-with-popup").unwrap();
    swapped_doc.restore_annotation(0, &removed_swapped).unwrap();
    assert_eq!(annots_summary(&swapped_doc.save().unwrap()), swapped_before);
}

fn signature_bitmap() -> Arc<Bitmap> {
    // Opaque green on the left half, transparent on the right.
    let (width, height) = (40, 20);
    let mut pixels = Vec::new();
    for _ in 0..height {
        for x in 0..width {
            pixels.extend_from_slice(if x < width / 2 {
                &[0, 160, 0, 255]
            } else {
                &[0, 0, 0, 0]
            });
        }
    }
    Arc::new(Bitmap {
        width,
        height,
        pixels,
    })
}

fn pixel(document: &dyn Document, x: f32, y: f32) -> [u8; 4] {
    let display = document.display(0).unwrap();
    let bitmap = display
        .render(
            1.0,
            PixelRect {
                x: x as i32,
                y: y as i32,
                width: 1,
                height: 1,
            },
        )
        .unwrap();
    bitmap.pixels[..4].try_into().unwrap()
}

#[test]
fn image_stamps_keep_transparency_and_survive_moves() {
    let (_dir, mut document) = open(&common::form_fixture());
    let mut stamp = Annotation::new(new_id(), Kind::Stamp, Rect::new(100.0, 300.0, 300.0, 400.0));
    stamp.subject = Some("Signature".into());
    let content = StampContent::Image {
        image: signature_bitmap(),
        round: false,
        border: None,
    };
    document.add_annotation(0, &stamp, Some(&content)).unwrap();
    let green = pixel(document.as_ref(), 150.0, 350.0);
    assert!(
        green[1] > 120 && green[0] < 60,
        "opaque half drawn: {green:?}"
    );
    assert_eq!(pixel(document.as_ref(), 250.0, 350.0), [255, 255, 255, 255]);

    let moved = stamp.translated(0.0, 200.0);
    document.update_annotation(0, &moved, None).unwrap();
    let (_dir, reopened, _) = reopen(&mut document);
    let green = pixel(reopened.as_ref(), 150.0, 550.0);
    assert!(
        green[1] > 120 && green[0] < 60,
        "appearance kept after a move: {green:?}"
    );
    assert_eq!(pixel(reopened.as_ref(), 150.0, 350.0), [255, 255, 255, 255]);
    let read = reopened.annotations(0).unwrap();
    assert_eq!(read[0].subject.as_deref(), Some("Signature"));
}

#[test]
fn masks_darken_all_but_the_hole() {
    let (_dir, mut document) = open(&common::form_fixture());
    let page = Rect::new(0.0, 0.0, 612.0, 792.0);
    let hole = Rect::new(100.0, 100.0, 300.0, 200.0);
    let mask = Annotation::new(new_id(), Kind::Stamp, page);
    let content = StampContent::Mask {
        hole,
        round: false,
        opacity: 0.5,
    };
    document.add_annotation(0, &mask, Some(&content)).unwrap();
    let inside = pixel(document.as_ref(), 200.0, 150.0);
    let outside = pixel(document.as_ref(), 400.0, 400.0);
    assert_eq!(inside, [255, 255, 255, 255]);
    assert!(
        outside[0] < 160 && outside[0] > 90,
        "half dark: {outside:?}"
    );
}

#[test]
fn redaction_marks_shade_without_an_outline() {
    let (_dir, mut document) = open(&common::form_fixture());
    let gray = |pixel: [u8; 4]| {
        let [red, green, blue, _] = pixel;
        red.abs_diff(green) <= 2 && red.abs_diff(blue) <= 2 && (150..=180).contains(&red)
    };
    let mark = Annotation::new(
        new_id(),
        Kind::Redact,
        Rect::new(100.0, 100.0, 300.0, 200.0),
    );
    document.add_annotation(0, &mark, None).unwrap();
    for (x, y) in [(200.0, 150.0), (101.0, 150.0), (200.0, 101.0)] {
        let shade = pixel(document.as_ref(), x, y);
        assert!(
            gray(shade),
            "shaded, with no red line, at {x}, {y}: {shade:?}"
        );
    }
    assert_eq!(pixel(document.as_ref(), 50.0, 50.0), [255, 255, 255, 255]);

    let resized = mark.resized(Rect::new(100.0, 100.0, 400.0, 250.0));
    document.update_annotation(0, &resized, None).unwrap();
    let (_dir, reopened, _) = reopen(&mut document);
    for (x, y) in [(350.0, 225.0), (101.0, 225.0)] {
        let shade = pixel(reopened.as_ref(), x, y);
        assert!(gray(shade), "kept after a resize at {x}, {y}: {shade:?}");
    }
}

fn field<'a>(fields: &'a [Field], name: &str) -> &'a Field {
    fields
        .iter()
        .find(|field| field.name == name)
        .unwrap_or_else(|| panic!("no field {name}"))
}

#[test]
fn form_fields_fill_and_round_trip() {
    let (_dir, mut document) = open(&common::form_fixture());
    let fields = document.fields(0).unwrap();
    assert_eq!(fields.len(), 5, "{fields:#?}");
    let name = field(&fields, "name");
    assert!(matches!(name.kind, FieldKind::Text { .. }));
    assert_eq!(name.font_size, 12.0);
    let agree = field(&fields, "agree");
    assert_eq!(agree.kind, FieldKind::Checkbox);
    assert_eq!(agree.on_value.as_deref(), Some("Yes"));
    assert!(!agree.is_on());
    let color = field(&fields, "color");
    assert_eq!(
        color.kind,
        FieldKind::Choice {
            options: vec!["Red".into(), "Green".into(), "Blue".into()],
            combo: true
        }
    );
    let radios: Vec<&Field> = fields
        .iter()
        .filter(|f| f.kind == FieldKind::Radio)
        .collect();
    assert_eq!(radios.len(), 2);
    let large = radios
        .iter()
        .find(|radio| radio.on_value.as_deref() == Some("Large"))
        .unwrap();

    let (name_id, agree_id, color_id, large_id) = (name.id, agree.id, color.id, large.id);
    document.set_field(0, name_id, "Ada Lovelace").unwrap();
    document.set_field(0, agree_id, "Yes").unwrap();
    document.set_field(0, color_id, "Blue").unwrap();
    document.set_field(0, large_id, "Large").unwrap();

    let (dir, reopened, _) = reopen(&mut document);
    let fields = reopened.fields(0).unwrap();
    assert_eq!(field(&fields, "name").value, "Ada Lovelace");
    assert!(field(&fields, "agree").is_on());
    assert_eq!(field(&fields, "color").value, "Blue");
    let large = fields
        .iter()
        .find(|f| f.on_value.as_deref() == Some("Large"))
        .unwrap();
    assert!(large.is_on());
    let small = fields
        .iter()
        .find(|f| f.on_value.as_deref() == Some("Small"))
        .unwrap();
    assert!(!small.is_on());
    // Only the chosen radio button shows as on.
    let states = appearance_states(&dir.path().join("fixture.pdf"));
    assert!(states.contains(&"Large".to_owned()), "{states:?}");
    assert!(!states.contains(&"Small".to_owned()), "{states:?}");

    // Poppler sees the filled text.
    if let Some(text) = poppler_text(&dir.path().join("fixture.pdf")) {
        assert!(text.contains("Ada Lovelace"), "{text}");
    }
}

#[test]
fn a_checkbox_under_a_container_keeps_its_value_to_itself() {
    // A box that is a field of its own, under a node that only groups the
    // page's fields: its value goes on it, not on the node, which every
    // field under it would inherit.
    let (_dir, mut document) = open(&common::nested_form_fixture());
    let fields = document.fields(0).unwrap();
    assert_eq!(fields.len(), 3, "{fields:#?}");
    let button = |fields: &[Field], on: &str| {
        fields
            .iter()
            .find(|field| field.on_value.as_deref() == Some(on))
            .cloned()
            .unwrap()
    };
    let no = button(&fields, "2");
    document.set_field(0, no.id, "2").unwrap();

    let (_dir, reopened, _) = reopen(&mut document);
    let fields = reopened.fields(0).unwrap();
    assert!(button(&fields, "2").is_on());
    assert!(!button(&fields, "1").is_on());
    let first = fields
        .iter()
        .find(|field| matches!(field.kind, FieldKind::Text { .. }))
        .unwrap();
    assert_eq!(first.value, "", "the text field took the box's value");
}

/// Every `/AS` entry in the file, uncompressed by MuPDF first.
fn appearance_states(path: &Path) -> Vec<String> {
    let document = mupdf::pdf::PdfDocument::open(path.to_str().unwrap()).unwrap();
    let mut options = mupdf::pdf::PdfWriteOptions::default();
    options.set_decompress(true).set_garbage_level(1);
    let mut bytes = Vec::new();
    document.write_to_with_options(&mut bytes, options).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    // "/AS /Large" or "/AS/Large": keep the name that follows.
    text.match_indices("/AS")
        .filter_map(|(index, _)| {
            let rest = text[index + 3..].trim_start().strip_prefix('/')?;
            let name: String = rest.chars().take_while(|c| c.is_alphanumeric()).collect();
            Some(name)
        })
        .collect()
}

/// Text Poppler extracts, or `None` when Poppler is not installed.
fn poppler_text(path: &Path) -> Option<String> {
    let output = std::process::Command::new("pdftotext")
        .arg(path)
        .arg("-")
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Renders page one with Poppler at 72 dpi; `None` when not installed.
fn poppler_render(bytes: &[u8]) -> Option<image_rgb::Rgb> {
    let dir = tempfile::tempdir().ok()?;
    let path = dir.path().join("in.pdf");
    std::fs::write(&path, bytes).ok()?;
    let out = dir.path().join("out");
    let status = std::process::Command::new("pdftoppm")
        .args(["-r", "72", "-singlefile"])
        .arg(&path)
        .arg(&out)
        .status()
        .ok()?;
    status
        .success()
        .then(|| image_rgb::read_ppm(&dir.path().join("out.ppm")))
}

/// Just enough PPM reading for the Poppler checks.
mod image_rgb {
    pub struct Rgb {
        pub width: usize,
        pub pixels: Vec<u8>,
    }

    impl Rgb {
        pub fn at(&self, x: usize, y: usize) -> [u8; 3] {
            let offset = (y * self.width + x) * 3;
            self.pixels[offset..offset + 3].try_into().unwrap()
        }
    }

    pub fn read_ppm(path: &std::path::Path) -> Rgb {
        let bytes = std::fs::read(path).unwrap();
        // "P6\n<width> <height>\n255\n" then the pixels.
        let mut fields = Vec::new();
        let mut position = 0;
        while fields.len() < 4 {
            while bytes[position].is_ascii_whitespace() {
                position += 1;
            }
            let start = position;
            while !bytes[position].is_ascii_whitespace() {
                position += 1;
            }
            fields.push(String::from_utf8_lossy(&bytes[start..position]).into_owned());
        }
        Rgb {
            width: fields[1].parse().unwrap(),
            pixels: bytes[position + 1..].to_vec(),
        }
    }
}

#[test]
fn poppler_draws_prev_annotations() {
    let (_dir, mut document) = open(&common::form_fixture());
    let mut square = Annotation::new(
        new_id(),
        Kind::Square,
        Rect::new(300.0, 200.0, 400.0, 260.0),
    );
    square.style.color = Some(RED);
    square.style.fill = Some(BLUE);
    document.add_annotation(0, &square, None).unwrap();
    let mut stamp = Annotation::new(new_id(), Kind::Stamp, Rect::new(100.0, 300.0, 300.0, 400.0));
    stamp.subject = Some("Signature".into());
    let content = StampContent::Image {
        image: signature_bitmap(),
        round: false,
        border: None,
    };
    document.add_annotation(0, &stamp, Some(&content)).unwrap();
    let bytes = document.save().unwrap();
    let Some(page) = poppler_render(&bytes) else {
        eprintln!("pdftoppm not installed; skipping the Poppler check");
        return;
    };
    let fill = page.at(350, 230);
    assert!(fill[2] > 200 && fill[0] < 60, "square fill: {fill:?}");
    let signature = page.at(150, 350);
    assert!(
        signature[1] > 120 && signature[0] < 60,
        "signature: {signature:?}"
    );
    assert_eq!(page.at(250, 350), [255, 255, 255], "transparent half");
}

/// Saving an unsigned file writes it whole, in one revision, rather than
/// appending to the original: an appended save would keep earlier copies
/// of what changed, such as a grade typed over (wish 181: "searching the
/// saved file's bytes finds only the new grade"). Signed files are still
/// appended to; see `no_old_copies.rs`.
#[test]
fn saving_writes_an_unsigned_file_whole() {
    let original = common::form_fixture();
    let (_dir, mut document) = open(&original);
    assert!(!document.has_changes());
    let note = Annotation::new(new_id(), Kind::Note, Rect::new(10.0, 10.0, 30.0, 30.0));
    document.add_annotation(0, &note, None).unwrap();
    assert!(document.has_changes());
    let bytes = document.save().unwrap();
    assert!(!bytes.starts_with(&original));
    let revisions = bytes.windows(5).filter(|window| window == b"%%EOF").count();
    assert_eq!(revisions, 1);
    let (_dir, reopened) = open(&bytes);
    assert_eq!(reopened.annotations(0).unwrap()[0].id, note.id);
}

/// Counts the pixels of `area`, rendered at 1x, that `matches` picks.
fn count_pixels(
    document: &dyn Document,
    area: PixelRect,
    matches: impl Fn([u8; 4]) -> bool,
) -> usize {
    let display = document.display(0).unwrap();
    let bitmap = display.render(1.0, area).unwrap();
    bitmap
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| matches(**pixel))
        .count()
}

fn reddish(pixel: [u8; 4]) -> bool {
    pixel[0] > 180 && pixel[1] < 90 && pixel[2] < 90
}

fn blackish(pixel: [u8; 4]) -> bool {
    pixel[0] < 70 && pixel[1] < 70 && pixel[2] < 70
}

#[test]
fn rich_text_boxes_keep_and_draw_their_runs() {
    let (_dir, mut document) = open(&common::form_fixture());
    let mut text = Annotation::new(
        new_id(),
        Kind::FreeText,
        Rect::new(72.0, 400.0, 540.0, 470.0),
    );
    text.style.color = None;
    text.style.font_size = 36.0;
    text.runs = vec![
        TextRun {
            text: "Black ".into(),
            ..TextRun::default()
        },
        TextRun {
            text: "RED".into(),
            bold: true,
            color: Some(RED),
            ..TextRun::default()
        },
    ];
    text.contents = prev_pdf::rich::plain(&text.runs);
    document.add_annotation(0, &text, None).unwrap();
    let (_dir, reopened, bytes) = reopen(&mut document);
    let read = reopened.annotations(0).unwrap();
    let found = read
        .iter()
        .find(|annotation| annotation.id == text.id)
        .unwrap();
    assert_eq!(found.contents, "Black RED");
    assert_eq!(found.runs, text.runs);

    let area = PixelRect {
        x: 72,
        y: 400,
        width: 468,
        height: 70,
    };
    let red = count_pixels(reopened.as_ref(), area, reddish);
    let black = count_pixels(reopened.as_ref(), area, blackish);
    assert!(red > 100, "red pixels: {red}");
    assert!(black > 100, "black pixels: {black}");

    if let Some(page) = poppler_render(&bytes) {
        let red = (400..470)
            .flat_map(|y| (72..540).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let [r, g, b] = page.at(x, y);
                r > 180 && g < 90 && b < 90
            })
            .count();
        assert!(red > 100, "red pixels in Poppler: {red}");
    }
}

#[test]
fn plain_text_boxes_drop_old_rich_text() {
    let (_dir, mut document) = open(&common::form_fixture());
    let mut text = Annotation::new(
        new_id(),
        Kind::FreeText,
        Rect::new(72.0, 400.0, 540.0, 470.0),
    );
    text.runs = vec![TextRun {
        text: "Styled".into(),
        italic: true,
        ..TextRun::default()
    }];
    text.contents = "Styled".into();
    document.add_annotation(0, &text, None).unwrap();
    // The runs taken away: the box is plain text again.
    let mut plain = text.clone();
    plain.runs.clear();
    plain.contents = "Plain now".into();
    document.update_annotation(0, &plain, None).unwrap();
    let (_dir, reopened, _) = reopen(&mut document);
    let found = reopened
        .annotations(0)
        .unwrap()
        .into_iter()
        .find(|annotation| annotation.id == text.id)
        .unwrap();
    assert_eq!(found.contents, "Plain now");
    assert!(found.runs.is_empty());
}

#[test]
fn sticky_note_keeps_standard_fields_and_a_fourteen_point_vector_appearance() {
    let (_dir, mut document) = open(&common::form_fixture());
    let mut note = Annotation::new(
        "sample-note",
        Kind::Note,
        Rect::new(70.0, 100.0, 90.0, 120.0),
    );
    note.author = Some("Reviewer".into());
    note.style.color = Some(Rgb::CREAM_CORAL);
    note.contents = "First version".into();
    document.add_annotation(0, &note, None).unwrap();
    for contents in ["First version", "Second version\nwith a line break"] {
        if contents != note.contents {
            note.contents = contents.into();
            document.update_annotation(0, &note, None).unwrap();
        }
        let (_dir, read, bytes) = reopen(&mut document);
        let found = read
            .annotations(0)
            .unwrap()
            .into_iter()
            .find(|a| a.id == note.id)
            .unwrap();
        assert_eq!(found.kind, Kind::Note);
        assert_eq!(found.rect, Rect::new(70.0, 100.0, 84.0, 114.0));
        assert_eq!(found.contents, contents);
        assert_eq!(found.author, note.author);
        // Examine the actual PDF objects as well as the engine's readback.
        let raw = mupdf::pdf::PdfDocument::from_bytes(&bytes).unwrap();
        let page = raw.load_pdf_page(0).unwrap();
        let field =
            |object: &mupdf::pdf::PdfObject, key: &str| object.get_dict(key).unwrap().unwrap();
        let annot = page
            .annotations()
            .find(|a| {
                a.object()
                    .get_dict("NM")
                    .unwrap()
                    .and_then(|id| id.as_string().ok())
                    .as_deref()
                    == Some("sample-note")
            })
            .unwrap();
        let obj = annot.object();
        assert_eq!(field(&obj, "Subtype").as_name().unwrap(), b"Text");
        assert_eq!(field(&obj, "T").as_string().unwrap(), "Reviewer");
        assert_eq!(field(&obj, "Contents").as_string().unwrap(), contents);
        let form = field(&field(&obj, "AP"), "N");
        assert_eq!(field(&form, "Subtype").as_name().unwrap(), b"Form");
        let rect = |name, object: &mupdf::pdf::PdfObject| {
            let array = field(object, name);
            [0, 1, 2, 3].map(|i| array.get_array(i).unwrap().unwrap().as_float().unwrap())
        };
        let [x0, y0, x1, y1] = rect("Rect", &obj);
        assert_eq!([x1 - x0, y1 - y0], [14., 14.]);
        assert_eq!(rect("BBox", &form), [0., 0., 14., 14.]);
        let stream = String::from_utf8(form.read_stream().unwrap()).unwrap();
        assert!(stream.contains("/Pin gs") && stream.contains("4.75 7.9 m 9.25 7.9 l"));
        let states = field(&field(&form, "Resources"), "ExtGState");
        assert_eq!(
            field(&field(&states, "Pin"), "ca").as_float().unwrap(),
            0.92
        );
        let rendered = read
            .display(0)
            .unwrap()
            .render(
                2.,
                PixelRect {
                    x: 140,
                    y: 200,
                    width: 28,
                    height: 28,
                },
            )
            .unwrap();
        let is_coral = |[red, green, blue]: [u8; 3]| {
            red.saturating_sub(green) > 50 && green.saturating_sub(blue) > 10
        };
        // Sample left of the cream lines, which cover the center at 72 dpi.
        let pixel = &rendered.pixels[(14 * 28 + 7) * 4..][..3];
        assert!(is_coral(pixel.try_into().unwrap()), "MuPDF: {pixel:?}");
        if let Some(page) = poppler_render(&bytes) {
            let pixel = page.at(73, 107);
            assert!(is_coral(pixel), "Poppler: {pixel:?}");
        }
    }
}

#[test]
fn legacy_note_on_layered_page_keeps_hidden_layer_hidden() {
    let build = |off: &str| {
        common::assemble_pdf(&[
            format!(
                "<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [6 0 R] /D << /BaseState /ON {off} /Order [6 0 R] >> >> >>"
            )
            .into_bytes(),
            b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 160 160] /Contents 4 0 R /Resources << /Properties << /Answers 6 0 R >> >> /Annots [5 0 R] >>".to_vec(),
            common::stream_object(
                "",
                b"0 0 1 rg 18 18 42 40 re f /OC /Answers BDC 1 0 0 rg 18 18 42 40 re f EMC",
            ),
            b"<< /Type /Annot /Subtype /Text /Rect [100 100 114 114] /NM (old) /Contents (Check this) >>".to_vec(),
            b"<< /Type /OCG /Name (Instructor answers) >>".to_vec(),
        ])
    };
    let probe = PixelRect {
        x: 30,
        y: 130,
        width: 1,
        height: 1,
    };

    let hidden = MupdfEngine.open_bytes(&build("/OFF [6 0 R]")).unwrap();
    let hidden_pixel = hidden.display(0).unwrap().render(1., probe).unwrap();
    assert_eq!(&hidden_pixel.pixels[..3], &[0, 0, 255]);

    let shown = MupdfEngine.open_bytes(&build("")).unwrap();
    let shown_pixel = shown.display(0).unwrap().render(1., probe).unwrap();
    assert_eq!(&shown_pixel.pixels[..3], &[255, 0, 0]);
}

#[test]
fn editing_ink_leaves_a_shared_appearance_untouched() {
    let ink = |name: &str| {
        format!("<< /Type /Annot /Subtype /Ink /NM ({name}) /Rect [10 10 90 90] /InkList [[12 12 88 88]] /AP << /N 6 0 R >> >>").into_bytes()
    };
    let bytes = common::assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Annots [4 0 R 5 0 R] >>".to_vec(),
        ink("one"),
        ink("two"),
        common::stream_object(
            "/Type /XObject /Subtype /Form /BBox [10 10 90 90]",
            b"12 12 m 88 88 l S\n",
        ),
    ]);
    let (_dir, mut doc) = open(&bytes);
    let mut first = doc.annotations(0).unwrap().remove(0);
    first.kind = Kind::Ink(vec![vec![Point::new(12., 12.), Point::new(40., 40.)]]);
    doc.update_annotation(0, &first, None).unwrap();
    let saved = doc.save().unwrap();
    let pdf = mupdf::pdf::PdfDocument::from_bytes(&saved).unwrap();
    let normal = |id| {
        pdf.new_indirect(id, 0)
            .unwrap()
            .get_dict("AP")
            .unwrap()
            .unwrap()
            .get_dict("N")
            .unwrap()
            .unwrap()
    };
    assert_ne!(
        normal(4).as_indirect().unwrap(),
        normal(5).as_indirect().unwrap()
    );
    assert_eq!(normal(5).read_stream().unwrap(), b"12 12 m 88 88 l S\n");
}

#[test]
fn restoring_an_annotation_preserves_null_slots_and_a_checkbox_without_an_appearance() {
    let bytes = common::assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R] >> >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Annots [4 0 R null 5 0 R] >>"
            .to_vec(),
        b"<< /Type /Annot /Subtype /Square /NM (box) /Rect [10 10 40 40] >>".to_vec(),
        b"<< /Type /Annot /Subtype /Widget /FT /Btn /T (check) /Rect [50 50 70 70] /AS /Off >>"
            .to_vec(),
    ]);
    let (_dir, mut doc) = open(&bytes);
    let removed = doc.remove_annotation(0, "box").unwrap();
    doc.restore_annotation(0, &removed).unwrap();
    doc.set_field(0, 5, "Yes").unwrap();
    let saved = doc.save().unwrap();
    let pdf = mupdf::pdf::PdfDocument::from_bytes(&saved).unwrap();
    let array = pdf
        .find_page(0)
        .unwrap()
        .get_dict("Annots")
        .unwrap()
        .unwrap();
    assert_eq!(array.len().unwrap(), 3);
    assert!(array.get_array(1).unwrap().is_none());
    let check = array.get_array(2).unwrap().unwrap();
    assert_eq!(
        check.get_dict("AS").unwrap().unwrap().as_name().unwrap(),
        b"Yes"
    );
}
