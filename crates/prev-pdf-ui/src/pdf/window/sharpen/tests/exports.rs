use super::*;

#[test]
fn sharpened_export_preserves_the_selected_figure_in_png() {
    let (dir, _, mut w) = open_pdf("edge.pdf", &fixture());
    let original = screen(w.viewer().unwrap(), PaperMode::Original);
    let (id, _) = PdfWindow::image_menu(w.viewer().unwrap(), 0, Point::new(28., 35.)).unwrap();
    let pending = w.image_action(0, id, ImageAction::Sharpen, false);
    drain(&mut w, pending);
    let sharp = screen(w.viewer().unwrap(), PaperMode::Original);
    assert_ne!(original, sharp);
    let path = dir.path().join("copy.png");
    for message in [
        Message::PageAction(PageAction::Export),
        Message::Export(ExportMessage::Format(crate::pdf::export::Format::Png)),
        Message::Export(ExportMessage::Dpi(144.)),
        Message::Export(ExportMessage::Target(Ok(Some(path.clone())))),
    ] {
        let task = w.update(message);
        drain(&mut w, task);
    }
    let out = ::image::open(path).unwrap().into_rgba8();
    assert_eq!(out.dimensions(), (320, 160));
    assert!(out.as_raw() == &sharp[160 * 80 * 4..]);
}
