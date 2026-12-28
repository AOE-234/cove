//! The same field appears on pages 1 and 31, within the worker's 48-page cache.
use super::jumps::prepare;
use super::*;
use crate::pdf::test_fixtures::assemble_pdf;
use crate::pdf::viewer::editing::AgentEdit;
use iced::futures::executor::block_on;
use prev_pdf::engine::Engine;
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::flatten;

fn packet() -> Vec<u8> {
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [43 0 R] /DA (/Helv 120 Tf 1 0 0 rg) /DR << /Font << /Helv << /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >> >> >> >> >>".to_vec(),
        Vec::new(),
    ];
    let mut kids = String::new();
    for id in 3..=42 {
        kids.push_str(&format!("{id} 0 R "));
        let widgets = match id {
            3 => "/Annots [44 0 R]",
            33 => "/Annots [45 0 R]",
            _ => "",
        };
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Resources << >> {widgets} >>"
            )
            .into_bytes(),
        );
    }
    objects[1] = format!("<< /Type /Pages /Kids [{kids}] /Count 40 >>").into_bytes();
    objects.push(b"<< /FT /Tx /T (name) /V () /Kids [44 0 R 45 0 R] >>".to_vec());
    for reference in ["/P 3 0 R", ""] {
        objects.push(format!(
            "<< /Type /Annot /Subtype /Widget /F 4 /Parent 43 0 R {reference} /Rect [20 300 580 500] >>"
        ).into_bytes());
    }
    assemble_pdf(&objects)
}

#[test]
fn repeated_field_reaches_both_exported_pictures_and_print_pages() {
    let mut h = Harness::with_document(WINDOW, packet());
    for zoom in [4., 1.] {
        let task = h
            .pdf
            .update(Message::Viewer(PdfMessage::Zoom(Zoom::To(zoom))));
        prepare(&mut h, task);
    }
    let task = h.pdf.shortcut(Action::ToggleSplitView).unwrap();
    prepare(&mut h, task);
    let task = h.pdf.update(Message::SplitViewer(PdfMessage::GoTo {
        page: 30,
        point: None,
    }));
    prepare(&mut h, task);
    h.drawn();
    let images = |h: &Harness| {
        [h.viewer(), h.pdf.split_viewer.as_ref().unwrap()]
            .map(|pane| pane.drawn_pictures.borrow().clone())
    };
    let before = images(&h);
    assert!(before.iter().all(|ids| !ids.is_empty()));
    let unrelated = h.viewer().page_preview(29).unwrap().id();
    let old = h.viewer().page_preview(30).unwrap().id();
    let field = flatten(block_on(h.viewer().handle.markup(0)))
        .unwrap()
        .fields
        .remove(0);
    let edit = AgentEdit::Field {
        page: 0,
        field: Box::new(field),
        value: "MMMM".into(),
    };
    let task = h
        .pdf
        .update(Message::Viewer(PdfMessage::Editing(EditMessage::Agent(
            Box::new(edit),
        ))));
    let redraw = h.pdf.update(test_output(task));
    h.drawn();
    assert_eq!(images(&h), before, "blank or changed tiles before redraw");
    assert_eq!(h.viewer().page_preview(29).unwrap().id(), unrelated);
    prepare(&mut h, redraw);
    h.drawn();
    for (old, new) in before.iter().zip(images(&h)) {
        assert!(new.iter().any(|id| !old.contains(id)), "no fresh tiles");
    }
    assert!(h.viewer().page_preview(30).is_none_or(|p| p.id() != old));
    let target = h._dir.path().join("out.png");
    for message in [
        Message::PageAction(PageAction::Export),
        Message::Export(ExportMessage::Format(crate::pdf::export::Format::Png)),
        Message::Export(ExportMessage::Dpi(40.)),
        Message::Export(ExportMessage::Target(Ok(Some(target)))),
    ] {
        let task = h.pdf.update(message);
        prepare(&mut h, task);
    }
    let Message::PrintReady(Ok(file), _) = test_output(h.pdf.print()) else {
        panic!("expected the private print copy");
    };
    let print = MupdfEngine.open(&file).unwrap();
    for page in [1, 31] {
        assert_eq!(print.fields(page - 1).unwrap()[0].value, "MMMM");
        let png = ::image::open(h._dir.path().join(format!("out-{page:02}.png")))
            .unwrap()
            .to_rgb8();
        let ink = png
            .pixels()
            .filter(|p| p[0] > 150 && p[1] < 110 && p[2] < 110)
            .count();
        assert!(
            ink > 1000,
            "name missing from page {page}: {ink} red pixels"
        );
    }
}
