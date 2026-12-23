//! Annotations and form fields written through the engine read back the
//! same in MuPDF, and render in Poppler, so other viewers see them.

use crate::common::{self, assemble_pdf, stream_object};
use crate::harness::{open_doc, render_pixel, reopen_doc};

use std::path::Path;
use std::sync::Arc;

use prev_pdf::annotation::{
    Annotation, Field, FieldKind, Kind, LineEnd, Rgb, StampContent, TextMarkup, TextRun, new_id,
};
use prev_pdf::engine::{Bitmap, Document, Engine};
use prev_pdf::geometry::{PixelRect, Point, Quad, Rect};
use prev_pdf::mupdf_engine::MupdfEngine;

const RED: Rgb = Rgb::new(1.0, 0.0, 0.0);
const BLUE: Rgb = Rgb::new(0.0, 0.0, 1.0);

fn pixel(doc: &dyn Document, x: f32, y: f32) -> [u8; 4] {
    render_pixel(&*doc.display(0).unwrap(), x as i32, y as i32)
}

fn count_pixels(doc: &dyn Document, area: PixelRect, matches: impl Fn([u8; 4]) -> bool) -> usize {
    doc.display(0)
        .unwrap()
        .render(1.0, area)
        .unwrap()
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| matches(**px))
        .count()
}

fn reddish(px: [u8; 4]) -> bool {
    px[0] > 180 && px[1] < 90 && px[2] < 90
}

fn blackish(px: [u8; 4]) -> bool {
    px[0] < 70 && px[1] < 70 && px[2] < 70
}

fn annotation_ids(doc: &dyn Document) -> Vec<String> {
    doc.annotations(0)
        .unwrap()
        .into_iter()
        .map(|a| a.id)
        .collect()
}

fn field<'a>(fields: &'a [Field], name: &str) -> &'a Field {
    fields
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("no field {name}"))
}

fn signature_bitmap() -> Arc<Bitmap> {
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

fn appearance_states(path: &Path) -> Vec<String> {
    let document = mupdf::pdf::PdfDocument::open(path.to_str().unwrap()).unwrap();
    let mut options = mupdf::pdf::PdfWriteOptions::default();
    options.set_decompress(true).set_garbage_level(1);
    let mut bytes = Vec::new();
    document.write_to_with_options(&mut bytes, options).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    text.match_indices("/AS")
        .filter_map(|(index, _)| {
            let rest = text[index + 3..].trim_start().strip_prefix('/')?;
            Some(rest.chars().take_while(|c| c.is_alphanumeric()).collect())
        })
        .collect()
}

fn poppler_text(path: &Path) -> Option<String> {
    let out = std::process::Command::new("pdftotext")
        .arg(path)
        .arg("-")
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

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

        pub(super) fn red_pixels(
            &self,
            x: std::ops::Range<usize>,
            y: std::ops::Range<usize>,
        ) -> usize {
            y.flat_map(|row| x.clone().map(move |col| (col, row)))
                .filter(|&(x, y)| {
                    let [r, g, b] = self.at(x, y);
                    r > 180 && g < 90 && b < 90
                })
                .count()
        }
    }

    pub fn read_ppm(path: &std::path::Path) -> Rgb {
        let bytes = std::fs::read(path).unwrap();
        let (mut fields, mut pos) = (Vec::new(), 0);
        while fields.len() < 4 {
            while bytes[pos].is_ascii_whitespace() {
                pos += 1;
            }
            let start = pos;
            while !bytes[pos].is_ascii_whitespace() {
                pos += 1;
            }
            fields.push(String::from_utf8_lossy(&bytes[start..pos]).into_owned());
        }
        Rgb {
            width: fields[1].parse().unwrap(),
            pixels: bytes[pos + 1..].to_vec(),
        }
    }
}

fn every_kind() -> Vec<Annotation> {
    let line = Quad::from(Rect::new(72.0, 72.0, 300.0, 97.0));
    let markup = |style| {
        Annotation::new(
            new_id(),
            Kind::Markup {
                style,
                quads: vec![line],
            },
            line.bounds(),
        )
    };
    let mut annotations = vec![
        markup(TextMarkup::Highlight),
        markup(TextMarkup::StrikeOut),
        Annotation::new(
            new_id(),
            Kind::Ink(vec![vec![
                Point::new(80.0, 300.0),
                Point::new(120.0, 340.0),
                Point::new(160.0, 300.0),
            ]]),
            Rect::new(80.0, 300.0, 160.0, 340.0),
        ),
        Annotation::new(new_id(), Kind::Square, Rect::new(400., 100., 500., 160.)),
        Annotation::new(new_id(), Kind::Circle, Rect::new(400., 200., 500., 260.)),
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
        Annotation::new(new_id(), Kind::FreeText, Rect::new(72., 700., 300., 740.)),
        Annotation::new(new_id(), Kind::Note, Rect::new(560., 72., 580., 92.)),
    ];
    for a in &mut annotations {
        a.contents = format!("{:?}", std::mem::discriminant(&a.kind));
        a.subject = Some("Test".into());
    }
    annotations[3].style.fill = Some(BLUE);
    annotations[3].style.dashed = true;
    annotations[7].contents = "Hello from prev".into();
    annotations[7].style.font_size = 18.0;
    annotations[7].style.text_color = BLUE;
    annotations
}

#[test]
fn annotations_isolation_round_trip_updates_whole_save_and_undo() {
    let bytes = common::form_fixture();

    // 1. Typing in one copy preserves the other open copy on save and export.
    let (_d1, original) = open_doc(&bytes);
    let (_d2, mut editing) = open_doc(&bytes);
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
    for output in [
        editing.save().unwrap(),
        editing.export(&Default::default()).unwrap(),
    ] {
        let (_d, reopened) = open_doc(&output);
        assert!(
            reopened
                .annotations(0)
                .unwrap()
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
    assert_eq!(
        before,
        original.display(0).unwrap().render(1., area).unwrap()
    );

    // 2. Every annotation kind round-trips through save and reopen.
    let (_d, mut doc) = open_doc(&bytes);
    let written = every_kind();
    for a in &written {
        doc.add_annotation(0, a, None).unwrap();
    }
    let (_d, reopened, _) = reopen_doc(&mut doc);
    let read = reopened.annotations(0).unwrap();
    assert_eq!(read.len(), written.len());
    for expected in &written {
        let found = read.iter().find(|a| a.id == expected.id).unwrap();
        assert_eq!(
            (
                std::mem::discriminant(&found.kind),
                found.contents.as_str(),
                found.subject.as_deref()
            ),
            (
                std::mem::discriminant(&expected.kind),
                expected.contents.as_str(),
                Some("Test")
            )
        );
        if !matches!(expected.kind, Kind::Markup { .. } | Kind::Note) {
            assert_eq!(found.style.color, Some(Rgb::new(0.9, 0.1, 0.1)));
        }
    }
    let square = read.iter().find(|a| a.kind == Kind::Square).unwrap();
    assert!(square.style.fill == Some(BLUE) && square.style.dashed);
    let text = read.iter().find(|a| a.kind == Kind::FreeText).unwrap();
    assert_eq!((text.style.font_size, text.style.text_color), (18.0, BLUE));
    let Kind::Line { endings, .. } = read
        .iter()
        .find(|a| matches!(a.kind, Kind::Line { .. }))
        .unwrap()
        .kind
    else {
        unreachable!()
    };
    assert_eq!(endings.1, LineEnd::ClosedArrow);

    // 3. Move, restyle, undo removal, and whole-file unsigned save (single %%EOF).
    let (_d, mut doc) = open_doc(&bytes);
    assert!(!doc.has_changes());
    let square = Annotation::new(new_id(), Kind::Square, Rect::new(100., 100., 200., 150.));
    doc.add_annotation(0, &square, None).unwrap();
    assert!(doc.has_changes());
    let mut moved = square.translated(50.0, 200.0);
    moved.style.color = Some(BLUE);
    moved.style.line_width = 5.0;
    doc.update_annotation(0, &moved, None).unwrap();
    let found = doc.annotations(0).unwrap().remove(0);
    assert!(
        (found.rect.x0 - 150.0).abs() < 3.0
            && (found.rect.y0 - 300.0).abs() < 3.0
            && found.style.color == Some(BLUE)
            && found.style.line_width == 5.0
    );
    let saved = doc.save().unwrap();
    assert!(!saved.starts_with(&bytes));
    assert_eq!(saved.windows(5).filter(|w| w == b"%%EOF").count(), 1);
    let (_d, mut doc) = open_doc(&bytes);
    let mut circle = Annotation::new(new_id(), Kind::Circle, Rect::new(100., 100., 200., 150.));
    circle.contents = "keep me".into();
    doc.add_annotation(0, &circle, None).unwrap();
    let removed = doc.remove_annotation(0, &circle.id).unwrap();
    assert!(doc.annotations(0).unwrap().is_empty());
    doc.restore_annotation(0, &removed).unwrap();
    let (_d, reopened, _) = reopen_doc(&mut doc);
    let read = reopened.annotations(0).unwrap();
    assert_eq!(
        (read.len(), read[0].id.as_str(), read[0].contents.as_str()),
        (1, circle.id.as_str(), "keep me")
    );
}

#[test]
fn restoring_removed_annotations_and_notes_preserves_order_and_popups() {
    // 1. Drawing order survives single and multi-removal restoration (MuPDF + Poppler).
    let (_d, mut doc) = open_doc(&common::form_fixture());
    let mut white_box =
        Annotation::new("white-box", Kind::Square, Rect::new(100., 100., 260., 200.));
    white_box.style.color = Some(Rgb::new(0.8, 0.8, 0.8));
    white_box.style.fill = Some(Rgb::new(1.0, 1.0, 1.0));
    white_box.style.line_width = 1.0;
    let mut red_check = Annotation::new(
        "red-check",
        Kind::Ink(vec![vec![
            Point::new(140., 150.),
            Point::new(165., 175.),
            Point::new(205., 125.),
        ]]),
        Rect::new(140., 125., 205., 175.),
    );
    red_check.style.color = Some(RED);
    red_check.style.line_width = 4.0;
    doc.add_annotation(0, &white_box, None).unwrap();
    doc.add_annotation(0, &red_check, None).unwrap();

    let area = PixelRect {
        x: 130,
        y: 115,
        width: 85,
        height: 70,
    };
    assert!(count_pixels(doc.as_ref(), area, reddish) > 100);
    let removed = doc.remove_annotation(0, &white_box.id).unwrap();
    doc.restore_annotation(0, &removed).unwrap();
    let (_d, reopened, bytes) = reopen_doc(&mut doc);
    assert_eq!(
        annotation_ids(reopened.as_ref()),
        ["white-box", "red-check"]
    );
    assert!(count_pixels(reopened.as_ref(), area, reddish) > 100);
    if let Some(page) = poppler_render(&bytes) {
        assert!(page.red_pixels(130..215, 115..185) > 100);
    }

    let c = Annotation::new("third", Kind::Circle, Rect::new(300., 100., 340., 140.));
    let d = Annotation::new("fourth", Kind::Circle, Rect::new(360., 100., 400., 140.));
    doc.add_annotation(0, &c, None).unwrap();
    doc.add_annotation(0, &d, None).unwrap();
    let rm2 = doc.remove_annotation(0, "red-check").unwrap();
    let rm4 = doc.remove_annotation(0, "fourth").unwrap();
    let rm1 = doc.remove_annotation(0, "white-box").unwrap();
    for rm in [&rm1, &rm4, &rm2] {
        doc.restore_annotation(0, rm).unwrap();
    }
    let (_d, reopened, _) = reopen_doc(&mut doc);
    assert_eq!(
        annotation_ids(reopened.as_ref()),
        ["white-box", "red-check", "third", "fourth"]
    );

    // 2. Note + Popup pair keeps exact /Annots order across repeat remove/restore and swapped order.
    let annots_summary = |bytes: &[u8]| -> Vec<(i32, String)> {
        let raw = mupdf::pdf::PdfDocument::from_bytes(bytes).unwrap();
        let Some(annots) = raw
            .load_pdf_page(0)
            .unwrap()
            .object()
            .get_dict("Annots")
            .unwrap()
        else {
            return Vec::new();
        };
        (0..annots.len().unwrap() as i32)
            .map(|i| {
                let entry = annots.get_array(i).unwrap().unwrap();
                let subtype = String::from_utf8(
                    entry
                        .get_dict("Subtype")
                        .unwrap()
                        .unwrap()
                        .as_name()
                        .unwrap(),
                )
                .unwrap();
                (entry.as_indirect().unwrap(), subtype)
            })
            .collect()
    };
    let (_d, mut doc) = open_doc(&common::form_fixture());
    let mut note = Annotation::new(
        "note-with-popup",
        Kind::Note,
        Rect::new(100., 120., 114., 134.),
    );
    note.contents = "Score 8/10\nShow units.".into();
    doc.add_annotation(0, &note, None).unwrap();
    let before_bytes = doc.save().unwrap();
    let before = annots_summary(&before_bytes);
    assert!(before.iter().any(|(_, k)| k == "Text") && before.iter().any(|(_, k)| k == "Popup"));
    let mut after_remove = Vec::new();
    for round in 0..2 {
        let rm = doc.remove_annotation(0, "note-with-popup").unwrap();
        let cur = annots_summary(&doc.save().unwrap());
        if round == 0 {
            assert!(cur.iter().all(|(_, k)| k != "Text" && k != "Popup"));
            after_remove = cur;
        } else {
            assert_eq!(cur, after_remove);
        }
        doc.restore_annotation(0, &rm).unwrap();
        assert_eq!(annots_summary(&doc.save().unwrap()), before);
    }

    let raw = mupdf::pdf::PdfDocument::from_bytes(&before_bytes).unwrap();
    {
        let mut annots = raw
            .load_pdf_page(0)
            .unwrap()
            .object()
            .get_dict("Annots")
            .unwrap()
            .unwrap();
        let ti = before.iter().position(|(_, k)| k == "Text").unwrap() as i32;
        let pi = before.iter().position(|(_, k)| k == "Popup").unwrap() as i32;
        let (tr, pr) = (
            annots.get_array(ti).unwrap().unwrap(),
            annots.get_array(pi).unwrap().unwrap(),
        );
        annots.array_put(ti, pr).unwrap();
        annots.array_put(pi, tr).unwrap();
    }
    let mut swapped_bytes = Vec::new();
    raw.write_to(&mut swapped_bytes).unwrap();
    let swapped_before = annots_summary(&swapped_bytes);
    assert_ne!(swapped_before, before);
    let (_d, mut swapped_doc) = open_doc(&swapped_bytes);
    let rm = swapped_doc.remove_annotation(0, "note-with-popup").unwrap();
    swapped_doc.restore_annotation(0, &rm).unwrap();
    assert_eq!(annots_summary(&swapped_doc.save().unwrap()), swapped_before);
}

#[test]
fn stamps_masks_redaction_shading_and_poppler_rendering() {
    let fixture = common::form_fixture();

    // 1. Transparent image stamp survives move and renders in Poppler alongside filled square.
    let (_d, mut doc) = open_doc(&fixture);
    let mut stamp = Annotation::new(new_id(), Kind::Stamp, Rect::new(100., 300., 300., 400.));
    stamp.subject = Some("Signature".into());
    let content = StampContent::Image {
        image: signature_bitmap(),
        round: false,
        border: None,
    };
    doc.add_annotation(0, &stamp, Some(&content)).unwrap();
    let g = pixel(doc.as_ref(), 150., 350.);
    assert!(g[1] > 120 && g[0] < 60 && pixel(doc.as_ref(), 250., 350.) == [255, 255, 255, 255]);
    let mut square = Annotation::new(new_id(), Kind::Square, Rect::new(300., 200., 400., 260.));
    square.style.color = Some(RED);
    square.style.fill = Some(BLUE);
    doc.add_annotation(0, &square, None).unwrap();
    if let Some(page) = poppler_render(&doc.save().unwrap()) {
        let fill = page.at(350, 230);
        let sig = page.at(150, 350);
        assert!(fill[2] > 200 && fill[0] < 60 && sig[1] > 120 && sig[0] < 60);
        assert_eq!(page.at(250, 350), [255, 255, 255]);
    }
    doc.update_annotation(0, &stamp.translated(0., 200.), None)
        .unwrap();
    let (_d, reopened, _) = reopen_doc(&mut doc);
    let g = pixel(reopened.as_ref(), 150., 550.);
    assert!(
        g[1] > 120 && g[0] < 60 && pixel(reopened.as_ref(), 150., 350.) == [255, 255, 255, 255]
    );
    assert!(
        reopened
            .annotations(0)
            .unwrap()
            .iter()
            .any(|a| a.subject.as_deref() == Some("Signature"))
    );

    // 2. Mask stamp darkens outside the hole; redaction mark shades without red border.
    let (_d, mut doc) = open_doc(&fixture);
    let mask = Annotation::new(new_id(), Kind::Stamp, Rect::new(0., 0., 612., 792.));
    doc.add_annotation(
        0,
        &mask,
        Some(&StampContent::Mask {
            hole: Rect::new(100., 100., 300., 200.),
            round: false,
            opacity: 0.5,
        }),
    )
    .unwrap();
    assert_eq!(pixel(doc.as_ref(), 200., 150.), [255, 255, 255, 255]);
    let outside = pixel(doc.as_ref(), 400., 400.);
    assert!(outside[0] > 90 && outside[0] < 160);

    let (_d, mut doc) = open_doc(&fixture);
    let gray = |[r, g, b, _]: [u8; 4]| {
        r.abs_diff(g) <= 2 && r.abs_diff(b) <= 2 && (150..=180).contains(&r)
    };
    let mark = Annotation::new(new_id(), Kind::Redact, Rect::new(100., 100., 300., 200.));
    doc.add_annotation(0, &mark, None).unwrap();
    for (x, y) in [(200., 150.), (101., 150.), (200., 101.)] {
        assert!(gray(pixel(doc.as_ref(), x, y)));
    }
    assert_eq!(pixel(doc.as_ref(), 50., 50.), [255, 255, 255, 255]);
    doc.update_annotation(0, &mark.resized(Rect::new(100., 100., 400., 250.)), None)
        .unwrap();
    let (_d, reopened, _) = reopen_doc(&mut doc);
    for (x, y) in [(350., 225.), (101., 225.)] {
        assert!(gray(pixel(reopened.as_ref(), x, y)));
    }
}

#[test]
fn form_fields_fill_round_trip_and_container_isolation() {
    let (_d, mut doc) = open_doc(&common::form_fixture());
    let fields = doc.fields(0).unwrap();
    assert_eq!(fields.len(), 5);
    let name = field(&fields, "name");
    assert!(matches!(name.kind, FieldKind::Text { .. }) && name.font_size == 12.0);
    let agree = field(&fields, "agree");
    assert_eq!(
        (agree.kind.clone(), agree.on_value.as_deref(), agree.is_on()),
        (FieldKind::Checkbox, Some("Yes"), false)
    );
    let color = field(&fields, "color");
    assert_eq!(
        color.kind,
        FieldKind::Choice {
            options: ["Red", "Green", "Blue"]
                .into_iter()
                .map(|s| prev_pdf::annotation::ChoiceOption {
                    value: s.into(),
                    label: s.into()
                })
                .collect(),
            editable: false,
            combo: true,
        }
    );
    let radios: Vec<&Field> = fields
        .iter()
        .filter(|f| f.kind == FieldKind::Radio)
        .collect();
    assert_eq!(radios.len(), 2);
    let large = radios
        .iter()
        .find(|r| r.on_value.as_deref() == Some("Large"))
        .unwrap();
    for (id, value) in [
        (name.id, "Ada Lovelace"),
        (agree.id, "Yes"),
        (color.id, "Blue"),
        (large.id, "Large"),
    ] {
        doc.set_field(0, id, value).unwrap();
    }
    let (dir, reopened, _) = reopen_doc(&mut doc);
    let fields = reopened.fields(0).unwrap();
    assert_eq!(field(&fields, "name").value, "Ada Lovelace");
    assert!(field(&fields, "agree").is_on() && field(&fields, "color").value == "Blue");
    for (label, expected) in [("Large", true), ("Small", false)] {
        assert_eq!(
            fields
                .iter()
                .find(|f| f.on_value.as_deref() == Some(label))
                .unwrap()
                .is_on(),
            expected
        );
    }
    let states = appearance_states(&dir.path().join("fixture.pdf"));
    assert!(states.contains(&"Large".to_owned()) && !states.contains(&"Small".to_owned()));
    if let Some(text) = poppler_text(&dir.path().join("fixture.pdf")) {
        assert!(text.contains("Ada Lovelace"));
    }

    // Checkbox under container keeps its value to itself.
    let (_d, mut nested) = open_doc(&common::nested_form_fixture());
    let fields = nested.fields(0).unwrap();
    assert_eq!(fields.len(), 3);
    let button = |fs: &[Field], on: &str| {
        fs.iter()
            .find(|f| f.on_value.as_deref() == Some(on))
            .cloned()
            .unwrap()
    };
    nested.set_field(0, button(&fields, "2").id, "2").unwrap();
    let (_d, reopened, _) = reopen_doc(&mut nested);
    let fields = reopened.fields(0).unwrap();
    assert!(button(&fields, "2").is_on() && !button(&fields, "1").is_on());
    assert_eq!(
        fields
            .iter()
            .find(|f| matches!(f.kind, FieldKind::Text { .. }))
            .unwrap()
            .value,
        ""
    );
}

#[test]
fn rich_text_sticky_notes_layers_shared_ink_and_null_slots() {
    let fixture = common::form_fixture();

    // 1. Rich text runs round-trip & draw in MuPDF + Poppler; clearing runs reverts to plain text.
    let (_d, mut doc) = open_doc(&fixture);
    let mut text = Annotation::new(new_id(), Kind::FreeText, Rect::new(72., 400., 540., 470.));
    text.style.color = None;
    text.style.font_size = 36.0;
    text.runs = vec![
        TextRun {
            text: "Black ".into(),
            ..Default::default()
        },
        TextRun {
            text: "RED".into(),
            bold: true,
            color: Some(RED),
            ..Default::default()
        },
    ];
    text.contents = prev_pdf::rich::plain(&text.runs);
    doc.add_annotation(0, &text, None).unwrap();
    let (_d, reopened, bytes) = reopen_doc(&mut doc);
    let found = reopened
        .annotations(0)
        .unwrap()
        .into_iter()
        .find(|a| a.id == text.id)
        .unwrap();
    assert_eq!(
        (found.contents.as_str(), &found.runs),
        ("Black RED", &text.runs)
    );
    let area = PixelRect {
        x: 72,
        y: 400,
        width: 468,
        height: 70,
    };
    assert!(count_pixels(reopened.as_ref(), area, reddish) > 100);
    assert!(count_pixels(reopened.as_ref(), area, blackish) > 100);
    if let Some(page) = poppler_render(&bytes) {
        assert!(page.red_pixels(72..540, 400..470) > 100);
    }
    let mut plain = text.clone();
    plain.runs.clear();
    plain.contents = "Plain now".into();
    doc.update_annotation(0, &plain, None).unwrap();
    let (_d, reopened, _) = reopen_doc(&mut doc);
    let found = reopened
        .annotations(0)
        .unwrap()
        .into_iter()
        .find(|a| a.id == text.id)
        .unwrap();
    assert!(found.contents == "Plain now" && found.runs.is_empty());

    // Acrobat writes rich text in the PDF's own encoding, where a curly quote and dashes
    // are single bytes that mean something else in other encodings.
    let acrobat = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [4 0 R] >>".to_vec(),
        b"<< /Type /Annot /Subtype /FreeText /DA (/Helv 12 Tf 0 g) /Rect [72 600 300 640] \
/Contents (plain) /RC (<body xmlns=\"http://www.w3.org/1999/xhtml\"><p>don\\220t \\204 <b>8\\2059</b></p></body>) >>"
            .to_vec(),
    ]);
    let read = open_doc(&acrobat).1.annotations(0).unwrap().remove(0);
    assert_eq!(read.contents, "don\u{2019}t \u{2014} 8\u{2013}9");

    // 2. Sticky note keeps standard PDF fields and 14 pt coral vector appearance (MuPDF + Poppler).
    let (_d, mut doc) = open_doc(&fixture);
    let mut note = Annotation::new("sample-note", Kind::Note, Rect::new(70., 100., 90., 120.));
    note.author = Some("Reviewer".into());
    note.style.color = Some(Rgb::CREAM_CORAL);
    note.contents = "First version".into();
    doc.add_annotation(0, &note, None).unwrap();
    for contents in ["First version", "Second version\nwith a line break"] {
        if contents != note.contents {
            note.contents = contents.into();
            doc.update_annotation(0, &note, None).unwrap();
        }
        let (_d, read, bytes) = reopen_doc(&mut doc);
        let found = read
            .annotations(0)
            .unwrap()
            .into_iter()
            .find(|a| a.id == note.id)
            .unwrap();
        assert_eq!(
            (
                found.kind,
                found.rect,
                found.contents.as_str(),
                found.author
            ),
            (
                Kind::Note,
                Rect::new(70., 100., 84., 114.),
                contents,
                note.author.clone()
            )
        );
        let raw = mupdf::pdf::PdfDocument::from_bytes(&bytes).unwrap();
        let dict = |o: &mupdf::pdf::PdfObject, k: &str| o.get_dict(k).unwrap().unwrap();
        let obj = raw
            .load_pdf_page(0)
            .unwrap()
            .annotations()
            .find(|a| {
                a.object()
                    .get_dict("NM")
                    .unwrap()
                    .and_then(|id| id.as_string().ok())
                    .as_deref()
                    == Some("sample-note")
            })
            .unwrap()
            .object();
        assert_eq!(dict(&obj, "Subtype").as_name().unwrap(), b"Text");
        assert_eq!(dict(&obj, "T").as_string().unwrap(), "Reviewer");
        assert_eq!(dict(&obj, "Contents").as_string().unwrap(), contents);
        let form = dict(&dict(&obj, "AP"), "N");
        assert_eq!(dict(&form, "Subtype").as_name().unwrap(), b"Form");
        let rect = |k, o: &mupdf::pdf::PdfObject| {
            let a = dict(o, k);
            [0, 1, 2, 3].map(|i| a.get_array(i).unwrap().unwrap().as_float().unwrap())
        };
        let [x0, y0, x1, y1] = rect("Rect", &obj);
        assert_eq!(
            ([x1 - x0, y1 - y0], rect("BBox", &form)),
            ([14., 14.], [0., 0., 14., 14.])
        );
        let stream = String::from_utf8(form.read_stream().unwrap()).unwrap();
        assert!(stream.contains("/Pin gs") && stream.contains("4.75 7.9 m 9.25 7.9 l"));
        assert_eq!(
            dict(
                &dict(&dict(&dict(&form, "Resources"), "ExtGState"), "Pin"),
                "ca"
            )
            .as_float()
            .unwrap(),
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
        let is_coral = |[r, g, b]: [u8; 3]| r.saturating_sub(g) > 50 && g.saturating_sub(b) > 10;
        let px: [u8; 3] = rendered.pixels[(14 * 28 + 7) * 4..][..3]
            .try_into()
            .unwrap();
        assert!(is_coral(px), "MuPDF: {px:?}");
        if let Some(page) = poppler_render(&bytes) {
            assert!(is_coral(page.at(73, 107)));
        }
    }

    // 3. Legacy note on layered page keeps hidden layer hidden.
    let build_layered = |off: &str| {
        assemble_pdf(&[
            format!("<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [6 0 R] /D << /BaseState /ON {off} /Order [6 0 R] >> >> >>").into_bytes(),
            b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 160 160] /Contents 4 0 R /Resources << /Properties << /Answers 6 0 R >> >> /Annots [5 0 R] >>".to_vec(),
            stream_object("", b"0 0 1 rg 18 18 42 40 re f /OC /Answers BDC 1 0 0 rg 18 18 42 40 re f EMC"),
            b"<< /Type /Annot /Subtype /Text /Rect [100 100 114 114] /NM (old) /Contents (Check this) >>".to_vec(),
            b"<< /Type /OCG /Name (Instructor answers) >>".to_vec(),
        ])
    };
    for (off, expected) in [("/OFF [6 0 R]", [0, 0, 255]), ("", [255, 0, 0])] {
        let doc = MupdfEngine.open_bytes(&build_layered(off)).unwrap();
        assert_eq!(
            &render_pixel(&*doc.display(0).unwrap(), 30, 130)[..3],
            &expected
        );
    }

    // 4. Editing ink leaves a shared appearance untouched.
    let ink = |name: &str| {
        format!("<< /Type /Annot /Subtype /Ink /NM ({name}) /Rect [10 10 90 90] /InkList [[12 12 88 88]] /AP << /N 6 0 R >> >>").into_bytes()
    };
    let shared_ink = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Annots [4 0 R 5 0 R] >>".to_vec(),
        ink("one"),
        ink("two"),
        stream_object(
            "/Type /XObject /Subtype /Form /BBox [10 10 90 90]",
            b"12 12 m 88 88 l S\n",
        ),
    ]);
    let (_d, mut doc) = open_doc(&shared_ink);
    let mut first = doc.annotations(0).unwrap().remove(0);
    first.kind = Kind::Ink(vec![vec![Point::new(12., 12.), Point::new(40., 40.)]]);
    doc.update_annotation(0, &first, None).unwrap();
    let pdf = mupdf::pdf::PdfDocument::from_bytes(&doc.save().unwrap()).unwrap();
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

    // 5. Restoring an annotation preserves null slots and a checkbox without an appearance.
    let null_slots = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R] >> >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Annots [4 0 R null 5 0 R] >>"
            .to_vec(),
        b"<< /Type /Annot /Subtype /Square /NM (box) /Rect [10 10 40 40] >>".to_vec(),
        b"<< /Type /Annot /Subtype /Widget /FT /Btn /T (check) /Rect [50 50 70 70] /AS /Off >>"
            .to_vec(),
    ]);
    let (_d, mut doc) = open_doc(&null_slots);
    let rm = doc.remove_annotation(0, "box").unwrap();
    doc.restore_annotation(0, &rm).unwrap();
    doc.set_field(0, 5, "Yes").unwrap();
    let pdf = mupdf::pdf::PdfDocument::from_bytes(&doc.save().unwrap()).unwrap();
    let array = pdf
        .find_page(0)
        .unwrap()
        .get_dict("Annots")
        .unwrap()
        .unwrap();
    assert_eq!(array.len().unwrap(), 3);
    assert!(array.get_array(1).unwrap().is_none());
    assert_eq!(
        array
            .get_array(2)
            .unwrap()
            .unwrap()
            .get_dict("AS")
            .unwrap()
            .unwrap()
            .as_name()
            .unwrap(),
        b"Yes"
    );
}

#[test]
fn narrow_text_wraps_a_long_code_without_changing_its_value() {
    use prev_pdf::{annotation::Font, geometry::Size};
    for styled in [false, true] {
        let (_dir, mut doc) = open_doc(&common::form_fixture());
        let mut mark = Annotation::new(new_id(), Kind::FreeText, Rect::new(80., 400., 143., 418.));
        mark.style.color = None;
        mark.style.font = Font::Courier;
        mark.style.font_size = 14.;
        mark.contents = "ABCDEFGHIJKLMN1234567".into();
        if styled {
            mark.runs = vec![TextRun {
                text: mark.contents.clone(),
                bold: true,
                ..Default::default()
            }];
        }
        mark.rect = mark.fitted_text(Size::new(612., 792.));
        doc.add_annotation(0, &mark, None).unwrap();
        let (dir, reopened, bytes) = reopen_doc(&mut doc);
        let value = reopened
            .annotations(0)
            .unwrap()
            .into_iter()
            .find(|a| a.id == mark.id)
            .unwrap();
        assert_eq!(value.contents, mark.contents);
        assert_eq!(value.runs, mark.runs);
        let path = dir.path().join("codes.pdf");
        std::fs::write(&path, bytes).unwrap();
        let text = poppler_text(&path).unwrap();
        assert!(text.contains("ABCDEFG\nHIJKLMN\n1234567"), "{text:?}");
    }
}

#[test]
fn a_text_box_that_leaves_its_size_to_the_reader_opens_at_the_size_shown() {
    for size in ["0", "-5"] {
        let (_dir, doc) = open_doc(&assemble_pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [4 0 R] >>".to_vec(),
            format!("<< /Type /Annot /Subtype /FreeText /DA (/Helv {size} Tf 0 g) /Contents (Sample) /Rect [72 600 300 640] >>").into_bytes(),
        ]));
        assert_eq!(doc.annotations(0).unwrap()[0].style.font_size, 12.);
    }
}

#[test]
fn lines_break_in_the_saved_page_where_the_editor_breaks_them() {
    use prev_pdf::{NEW_TEXT_WIDTH, annotation::Align, geometry::Size};
    for (text, lines) in [
        (
            "Good work, check your step-by-step calculation.",
            ["Good work, check your step-by-", "step calculation."],
        ),
        (
            "Check your units: kilojoules/kilogram/kelvin.",
            ["Check your units: kilojoules/", "kilogram/kelvin."],
        ),
        (
            "Good work, check the step by step calculation.",
            ["Good work, check the step by", "step calculation."],
        ),
    ] {
        for styled in [false, true] {
            let (_dir, mut doc) = open_doc(&common::form_fixture());
            let mut mark = Annotation::new(
                new_id(),
                Kind::FreeText,
                Rect::new(80., 400., 80. + NEW_TEXT_WIDTH, 400.),
            );
            mark.style.color = None;
            mark.style.font_size = 14.;
            mark.contents = text.into();
            if styled {
                mark.runs = vec![TextRun {
                    text: text.into(),
                    italic: true,
                    ..Default::default()
                }];
            }
            mark.rect = mark.fitted_text(Size::new(612., 792.));
            assert!(
                mark.snug_text().width() > 170. && mark.snug_text().width() < NEW_TEXT_WIDTH,
                "{text}"
            );
            mark.style.align = Align::Right;
            assert_eq!(
                mark.snug_text(),
                mark.rect,
                "words at the right keep the box"
            );
            mark.style.align = Align::Left;
            doc.add_annotation(0, &mark, None).unwrap();
            let (dir, reopened, bytes) = reopen_doc(&mut doc);
            let value = reopened
                .annotations(0)
                .unwrap()
                .into_iter()
                .find(|a| a.id == mark.id)
                .unwrap();
            assert_eq!(value.contents, text);
            assert_eq!(value.runs, mark.runs);
            let path = dir.path().join("lines.pdf");
            std::fs::write(&path, bytes).unwrap();
            let saved = poppler_text(&path).unwrap();
            // Poppler joins a word it finds split by a hyphen at a line's end.
            let shown = lines.join("\n").replace("-\n", "");
            assert!(saved.contains(&shown), "{styled} {saved:?}");
        }
    }
}

/// The PDF names these fonts without holding them, so Windows' own draw them.
#[test]
fn chinese_japanese_and_korean_words_show_on_the_page() {
    for words in ["你好世界", "繁體中文", "こんにちは", "안녕하세요"] {
        let (_dir, mut doc) = open_doc(&common::form_fixture());
        let area = PixelRect {
            x: 300,
            y: 500,
            width: 160,
            height: 30,
        };
        let before = count_pixels(&*doc, area, blackish);
        let mut mark = Annotation::new(new_id(), Kind::FreeText, Rect::new(300., 500., 460., 530.));
        mark.style.color = None;
        mark.style.font_size = 20.;
        mark.contents = words.into();
        doc.add_annotation(0, &mark, None).unwrap();
        let ink = count_pixels(&*doc, area, blackish) - before;
        assert!(ink > 90, "{words}: {ink}");
        // The fonts are many megabytes and stay out of the file.
        assert!(doc.save().unwrap().len() < 20_000);
    }
}

/// Windows' fonts are tens of megabytes, and a file put together from many
/// others can name one again for each page.
#[test]
fn many_asian_fonts_in_one_pdf_share_the_font_files() {
    const PAGES: usize = 30;
    // Characters, encoding, two letters and whether the font has serifs.
    let fonts = [
        ("GB1", "UniGB", "4F60597D", false),
        ("CNS1", "UniCNS", "7E419AD4", false),
        ("Japan1", "UniJIS", "30533093", false),
        ("Japan1", "UniJIS", "30533093", true),
        ("Korea1", "UniKS", "C548B155", false),
        ("Korea1", "UniKS", "C548B155", true),
    ];
    let memory = || -> u64 {
        let me = std::process::id();
        let ps = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command"])
            .arg(format!("[int]((Get-Process -Id {me}).WorkingSet64 / 1024)"))
            .output()
            .unwrap();
        let kilobytes = String::from_utf8(ps.stdout).unwrap();
        kilobytes.trim().parse::<u64>().unwrap() / 1024
    };
    let kids: String = (0..PAGES)
        .map(|page| format!("{} 0 R ", 3 + page * 5))
        .collect();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!("<< /Type /Pages /Kids [{kids}] /Count {PAGES} >>").into_bytes(),
    ];
    for page in 0..PAGES {
        let id = 3 + page * 5;
        let (characters, encoding, letters, serif) = fonts[page % fonts.len()];
        let flags = if serif { 6 } else { 4 };
        objects.extend([
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents {} 0 R \
                 /Resources << /Font << /F1 {} 0 R >> >> >>",
                id + 1,
                id + 2
            )
            .into_bytes(),
            common::stream_object("", format!("BT /F1 40 Tf 20 30 Td <{letters}> Tj ET").as_bytes()),
            format!(
                "<< /Type /Font /Subtype /Type0 /BaseFont /Font{page} \
                 /Encoding /{encoding}-UTF16-H /DescendantFonts [{} 0 R] >>",
                id + 3
            )
            .into_bytes(),
            format!(
                "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /Font{page} /CIDSystemInfo \
                 << /Registry (Adobe) /Ordering ({characters}) /Supplement 1 >> /FontDescriptor {} 0 R >>",
                id + 4
            )
            .into_bytes(),
            format!(
                "<< /Type /FontDescriptor /FontName /Font{page} /Flags {flags} /ItalicAngle 0 \
                 /FontBBox [0 -200 1000 900] /Ascent 900 /Descent -200 /CapHeight 700 /StemV 80 >>"
            )
            .into_bytes(),
        ]);
    }
    let (_dir, doc) = open_doc(&common::assemble_pdf(&objects));
    let before = memory();
    let pages: Vec<_> = (0..PAGES).map(|page| doc.display(page).unwrap()).collect();
    let used = memory().saturating_sub(before);
    let mut thin = Vec::new();
    for (page, font) in pages.iter().zip(fonts.into_iter().cycle()) {
        let area = PixelRect {
            x: 0,
            y: 0,
            width: 200,
            height: 100,
        };
        let drawn = page.render(1.0, area).unwrap();
        let ink = drawn.pixels.as_chunks::<4>().0.iter();
        let ink = ink.filter(|px| blackish(**px)).count();
        println!("{font:?}: {ink} dark pixels");
        if ink <= 200 {
            thin.push(font);
        }
    }
    assert!(thin.is_empty(), "too little ink: {thin:?}");
    assert!(used < 450, "{used} MB");
}

/// Notes made of every kind of break, blank and wide letter, plain and in
/// styled runs cut anywhere: each reads back as typed and leaves ink once the
/// file is saved and opened again.
#[test]
fn any_mix_of_words_and_marks_saves_as_typed() {
    use prev_pdf::{NEW_TEXT_WIDTH, geometry::Size};
    const SYMBOLS: [&str; 5] = ["✓", "✗", "₂", "⁺", "⅔"];
    let long = |c: &str| c.repeat(50);
    let mut notes = vec![
        format!("See https://example.com/{} / 10", long("a")),
        format!("a-{} / 10", long("é")),
        format!("See a-{} / 10", "a".repeat(21)),
        format!("ok\n{}\t/ 5 {}", long("W"), long("-")),
    ];
    // Alone, so that one drawn blank has nothing to hide behind.
    notes.extend(SYMBOLS.map(str::to_owned));
    let pieces = [
        "a",
        "word",
        "step-by-step",
        "é",
        "/",
        " / ",
        " ",
        "  ",
        "-",
        "!",
        " !",
        ")",
        ".",
        "\n",
        "\t",
        "\u{a0}",
        "\u{2014}",
        "\u{2009}",
        "\u{3000}",
        "語",
        "中文",
        "W",
        "i",
        "10",
        "%",
        "(",
        "\u{300}",
        "kilojoules/kilogram",
        "incomprehensibilities",
        "\u{200b}",
        "🙂",
        "✓",
        "✗",
        "₂",
        "⁺",
        "⅔",
    ];
    let mut seed = 326_u64;
    let mut pick = |below: usize| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as usize % below
    };
    for _ in 0..150 {
        notes.push(
            (0..1 + pick(24))
                .map(|_| pieces[pick(pieces.len())].repeat(1 + pick(12) / 8 * 9))
                .collect(),
        );
    }
    let (_dir, mut doc) = open_doc(&common::form_fixture());
    let sheet = Size::new(612., 792.);
    let mut marks = Vec::new();
    for (n, text) in notes.iter().enumerate() {
        let mut mark = Annotation::new(
            new_id(),
            Kind::FreeText,
            Rect::new(80., 100., 80. + NEW_TEXT_WIDTH, 100.),
        );
        mark.style.color = None;
        mark.style.font_size = [10., 14., 24.][n % 3];
        mark.contents = text.clone();
        if n % 2 == 1 {
            let mut rest = text.as_str();
            while let Some(last) = rest.chars().count().checked_sub(1) {
                let cut = rest
                    .char_indices()
                    .nth(pick(last + 1))
                    .map_or(0, |(at, c)| at + c.len_utf8());
                mark.runs.push(TextRun {
                    text: rest[..cut].into(),
                    bold: mark.runs.len().is_multiple_of(2),
                    ..Default::default()
                });
                rest = &rest[cut..];
            }
        }
        mark.rect = mark.fitted_text(Size::new(612., 792.));
        assert!(mark.snug_text().width() <= mark.rect.width());
        doc.insert_blank_page(n, sheet).unwrap();
        doc.add_annotation(n, &mark, None)
            .unwrap_or_else(|error| panic!("{text:?}: {error}"));
        marks.push(mark);
    }
    let (_dir, doc, _) = reopen_doc(&mut doc);
    for (page, mark) in marks.iter().enumerate() {
        let text = &mark.contents;
        assert_eq!(&doc.annotations(page).unwrap()[0].contents, text);
        // No font in the file has the face, and the rest here draw nothing.
        let blank = |c: char| c.is_whitespace() || "\u{300}\u{200b}🙂".contains(c);
        let whole = PixelRect {
            x: 0,
            y: 0,
            width: 612,
            height: 792,
        };
        let picture = doc.display(page).unwrap().render(1., whole).unwrap();
        let ink = picture.pixels.as_chunks::<4>().0.iter().any(|p| p[0] < 200);
        assert!(ink || text.chars().all(blank), "{text:?} is drawn blank");
    }
}

/// Whatever size resizing a note picks for its words, they stay inside it and
/// the saved page ends its lines where Cove does.
#[test]
fn words_sized_to_fill_a_box_save_as_they_were_shown() {
    use prev_pdf::{annotation::Font, geometry::Size};
    let words = "good check your units here power is in watts not volts because \
        incomprehensibilities step-by-step 12.5 kJ/mol I a"
        .split_whitespace()
        .collect::<Vec<_>>();
    let mut seed = 328_u64;
    let mut pick = |below: usize| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as usize % below
    };
    let page = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>".to_vec(),
    ]);
    for n in 0..120 {
        let (_dir, mut doc) = open_doc(&page);
        let mut mark = Annotation::new(new_id(), Kind::FreeText, Rect::default());
        mark.style.color = None;
        mark.style.font = [Font::Helvetica, Font::Times, Font::Courier][n % 3];
        mark.contents = (0..1 + pick(18))
            .map(|_| words[pick(words.len())])
            .collect::<Vec<_>>()
            .join(" ");
        if n % 4 == 1 {
            mark.runs = vec![TextRun {
                text: mark.contents.clone(),
                bold: true,
                ..Default::default()
            }];
        }
        if n % 5 == 2 {
            mark.style.wrap_width = Some(200.);
        }
        mark.rect = mark.fitted_text(Size::new(612., 792.));
        let (width, height) = (60. + pick(440) as f32, 24. + pick(400) as f32);
        let room = Rect::new(40., 40., 40. + width, 40. + height);
        mark.style.font_size = mark.filling_size(|_| room);
        mark.rect = room;
        let text = &mark.contents;
        if mark.style.font_size > 6.1 {
            let kept = mark.fitted_text(Size::new(612., 792.));
            assert!((kept.height() - height).abs() < 0.1, "{text} in {room:?}");
            assert!((kept.width() - width).abs() < 0.1, "{text} in {room:?}");
        }
        let mut lines = vec![String::new()];
        for letter in mark.placed_text() {
            lines.resize(letter.row + 1, String::new());
            lines[letter.row].push(letter.letter);
        }
        doc.add_annotation(0, &mark, None).unwrap();
        let (dir, _, bytes) = reopen_doc(&mut doc);
        let path = dir.path().join("filled.pdf");
        std::fs::write(&path, bytes).unwrap();
        // Poppler joins a word it finds split by a hyphen at a line's end.
        let squeezed = |text: &str| text.replace([' ', '\u{c}'], "").replace("-\n", "");
        let saved = squeezed(poppler_text(&path).unwrap().trim());
        let shown = squeezed(
            &lines
                .iter()
                .map(|l| l.trim())
                .collect::<Vec<_>>()
                .join("\n"),
        );
        assert_eq!(
            saved, shown,
            "{text} at {} in {room:?}",
            mark.style.font_size
        );
    }
}

#[test]
fn editing_an_upright_text_box_clears_old_rotation() {
    let (_dir, mut doc) = open_doc(&assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [4 0 R] >>".to_vec(),
        b"<< /Type /Annot /Subtype /FreeText /Rotate 90 /DA (/Helv 12 Tf 0 g) /Contents (Old) /Rect [72 600 300 640] >>".to_vec(),
    ]));
    let mut mark = doc.annotations(0).unwrap().remove(0);
    mark.contents = "Grade B".into();
    doc.update_annotation(0, &mark, None).unwrap();
    let saved = doc.save().unwrap();
    let raw = mupdf::pdf::PdfDocument::from_bytes(&saved).unwrap();
    let page = raw.load_pdf_page(0).unwrap();
    let object = page.annotations().next().unwrap().object();
    assert_eq!(
        object
            .get_dict("Contents")
            .unwrap()
            .unwrap()
            .as_string()
            .unwrap(),
        "Grade B"
    );
    assert!(object.get_dict("Rotate").unwrap().is_none());
}

#[test]
fn rotated_cropped_ink_keeps_each_stroke_in_page_space() {
    let bytes = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /CropBox [10 20 510 720] /Rotate 90 /Annots [4 0 R] >>".to_vec(),
        b"<< /Type /Annot /Subtype /Ink /Rect [12 30 300 400] /InkList [[13.5 32 23 42] [90 210 110 250 140 270]] >>".to_vec(),
    ]);
    let expected = Kind::Ink(vec![
        vec![Point::new(12., 3.5), Point::new(22., 13.)],
        vec![
            Point::new(190., 80.),
            Point::new(230., 100.),
            Point::new(250., 130.),
        ],
    ]);
    let (_dir, mut doc) = open_doc(&bytes);
    assert_eq!(doc.annotations(0).unwrap()[0].kind, expected);
    let (_copy, reopened) = open_doc(&doc.save().unwrap());
    assert_eq!(reopened.annotations(0).unwrap()[0].kind, expected);
}
